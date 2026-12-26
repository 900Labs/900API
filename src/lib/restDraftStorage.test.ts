import { describe, expect, it } from 'vitest'
import { createRestDraft, restoreRestDrafts, serializeRestDrafts, persistRestDraftSnapshot, type RestDraft } from './restDraftStorage'

describe('REST draft recovery', () => {
  it('round-trips an active unsaved draft and edits to a saved request', () => {
    const savedEdit: RestDraft = {
      ...createRestDraft('saved-edit'),
      requestId: 'request-1',
      collectionId: 'collection-1',
      name: '',
      url: '{{baseUrl}}/users',
      authType: 'bearer',
      authToken: '{{apiToken}}',
      configTab: 'auth',
      dirty: true,
    }
    const unsaved: RestDraft = {
      ...createRestDraft('unsaved'),
      method: 'PATCH',
      url: '/partial',
      headers: [{ key: 'X-Enabled', value: 'yes', enabled: false }],
      bodyType: 'json',
      body: '{"partial":',
      settingsTimeoutMs: null,
      settingsConnectTimeoutMs: 3700,
      preRequestScript: 'var target =',
      dirty: true,
    }
    const session = { tabs: [savedEdit, unsaved], activeTabId: unsaved.tabId, welcomeDismissed: true }

    expect(restoreRestDrafts(serializeRestDrafts(session))).toEqual({ session, invalid: false })
  })

  it('filters custom API keys in query, fragment and rows including on legacy recovery', () => {
    const draft = { ...createRestDraft('custom'), authType: 'api_key', authKeyName: 'X-Vendor',
      url: 'https://example.com/?x-vendor=literal#access_token=literal',
      headers: [{ key: 'X-Vendor', value: 'literal', enabled: true }] }
    const raw = JSON.stringify({ version: 1, tabs: [draft], activeTabId: 'custom', welcomeDismissed: true })
    const restored = restoreRestDrafts(raw).session!.tabs[0]
    expect(restored.headers[0].value).toBe('')
    expect(restored.url).toBe('https://example.com/?x-vendor=#access_token=')
  })

  it('omits literal credentials while preserving variable references and nonsecret data without mutating live state', () => {
    const draft: RestDraft = { ...createRestDraft('sensitive'), dirty: true,
      authType: 'basic', authUsername: 'alice', authPassword: 'literal-' + 'password', authToken: '{{token}}',
      oauth1ConsumerSecret: 'literal-oauth', awsSecretAccessKey: 'literal-aws', hawkKey: 'literal-hawk',
      url: 'https://alice:pass@example.com/path?api_key=literal-query&token={{token}}&page=2',
      settingsProxyUrl: 'http://user:pass@example.com:8080',
      headers: [{ key: 'Authorization', value: 'Bearer secret', enabled: true }, { key: 'X-Api-Key', value: '{{key}}', enabled: true }, { key: 'Accept', value: 'application/json', enabled: true }],
      params: [{ key: 'client_secret', value: 'secret-param', enabled: true }, { key: 'page', value: '3', enabled: true }],
    }
    const raw = serializeRestDrafts({ tabs: [draft], activeTabId: draft.tabId, welcomeDismissed: true })
    for (const secret of ['alice', 'literal-password', 'literal-oauth', 'literal-aws', 'literal-hawk', 'literal-query', 'Bearer secret', 'secret-param', 'user:pass']) expect(raw).not.toContain(secret)
    const saved = restoreRestDrafts(raw).session!.tabs[0]
    expect(saved.authToken).toBe('{{token}}')
    expect(saved.headers[1].value).toBe('{{key}}')
    expect(saved.headers[2].value).toBe('application/json')
    expect(saved.url).toBe('https://example.com/path?api_key=&token={{token}}&page=2')
    expect(saved.params[1].value).toBe('3')
    expect(draft.authPassword).toBe('literal-password')
    expect(draft.headers[0].value).toBe('Bearer secret')
  })

  it('sanitizes older drafts on read and removes incompatible upload placeholders', () => {
    const draft = { ...createRestDraft('legacy'), authPassword: 'legacy-' + 'secret', bodyType: 'json', uploadFields: ['phantom'] }
    const raw = JSON.stringify({ version: 1, tabs: [draft], activeTabId: draft.tabId, welcomeDismissed: true })
    const restored = restoreRestDrafts(raw).session!.tabs[0]
    expect(restored.authPassword).toBe('')
    expect(restored.uploadFields).toEqual([])
  })

  it('limits binary recovery to one empty file placeholder', () => {
    const draft = { ...createRestDraft('binary'), bodyType: 'binary' as const, uploadFields: ['first', 'second'] }
    const raw = serializeRestDrafts({ tabs: [draft], activeTabId: draft.tabId, welcomeDismissed: true })
    expect(restoreRestDrafts(raw).session?.tabs[0].uploadFields).toEqual([''])
  })

  it('retains a complete reference but omits mixed literal credentials', () => {
    const draft = { ...createRestDraft('refs'), authPassword: 'prefix-' + '{{secret}}', settingsProxyUrl: 'http://{{user}}:{{pass}}@example.com', headers: [{ key: 'Cookie', value: 'session={{token}}', enabled: true }] }
    const saved = restoreRestDrafts(serializeRestDrafts({ tabs: [draft], activeTabId: draft.tabId, welcomeDismissed: true })).session!.tabs[0]
    expect(saved.authPassword).toBe('')
    expect(saved.headers[0].value).toBe('')
    expect(saved.settingsProxyUrl).toBe('http://{{user}}:{{pass}}@example.com')
  })

  it('invalidates an older snapshot after a write failure and reports blocked removal', () => {
    const setItem = () => { throw Error('quota') }
    const removed: string[] = []
    const storage = { setItem, removeItem: (key: string) => removed.push(key) } as unknown as Storage
    expect(persistRestDraftSnapshot(storage, 'new')).toEqual({ saved: false, invalidated: true })
    expect(removed).toEqual(['900api.rest-drafts'])
    expect(persistRestDraftSnapshot({ setItem, removeItem: () => { throw Error('blocked') } } as unknown as Storage, 'new')).toEqual({ saved: false, invalidated: false })
  })

  it('preserves an unrecognized API key location for correction', () => {
    const draft = { ...createRestDraft('invalid-location'), authKeyIn: 'invalid-location' }
    const raw = serializeRestDrafts({ tabs: [draft], activeTabId: draft.tabId, welcomeDismissed: true })
    expect(restoreRestDrafts(raw).session?.tabs[0].authKeyIn).toBe('invalid-location')
  })

  it('keeps responses, runtime status and environment state out of storage', () => {
    const draft = createRestDraft('a')
    const runtimeDraft = {
      ...draft,
      response: { status: 201, body: 'response content' },
      responseSearch: 'response search',
      scriptExecutionMessage: 'script output',
      error: 'network error',
      loading: true,
      activeEnvVars: [{ key: 'token', value: 'environment secret', enabled: true }],
    }
    const options = { activeTabId: draft.tabId, welcomeDismissed: false }

    expect(serializeRestDrafts({ ...options, tabs: [runtimeDraft] }))
      .toBe(serializeRestDrafts({ ...options, tabs: [draft] }))
  })

  it('stores upload placeholders without runtime file details and restores legacy drafts', () => {
    const draft = { ...createRestDraft('files'), bodyType: 'form_data' as const, uploadFields: ['avatar'], token: 'secret-token', nameOnDisk: 'private.png' }
    const raw = serializeRestDrafts({ tabs: [draft], activeTabId: 'files', welcomeDismissed: true })
    expect(raw).not.toContain('secret-token')
    expect(raw).not.toContain('private.png')
    expect(restoreRestDrafts(raw).session?.tabs[0].uploadFields).toEqual(['avatar'])
    const legacy = JSON.parse(raw)
    delete legacy.tabs[0].uploadFields
    expect(restoreRestDrafts(JSON.stringify(legacy)).session?.tabs[0].uploadFields).toEqual([])
  })

  it('restores valid tabs when another tab, the active id, or a duplicate is invalid', () => {
    const draft = createRestDraft('valid')
    const raw = JSON.stringify({
      version: 1,
      activeTabId: 'invalid',
      welcomeDismissed: true,
      tabs: [
        { ...draft, tabId: 'invalid', headers: [{ key: 'x', value: 42, enabled: true }] },
        { ...draft, tabId: 'wrong-enum', method: 'invalid' },
        { ...draft, response: { body: 'unexpected payload' }, loading: true },
        { ...draft, name: 'duplicate' },
      ],
    })

    expect(restoreRestDrafts(raw)).toEqual({
      session: { tabs: [draft], activeTabId: draft.tabId, welcomeDismissed: true },
      invalid: true,
    })
  })

  it.each(['{invalid', 'null', '{"version":2,"tabs":[]}', '{"version":1,"tabs":[{}]}'])(
    'reports invalid data for %s',
    (raw) => expect(restoreRestDrafts(raw)).toEqual({ session: null, invalid: true }),
  )

  it('allows the welcome screen for a stored untouched initial tab', () => {
    const draft = createRestDraft('initial')
    const session = { tabs: [draft], activeTabId: draft.tabId, welcomeDismissed: false }

    expect(restoreRestDrafts(serializeRestDrafts(session))).toEqual({ session: null, invalid: false })
  })

  it('treats a missing record as a first launch', () => {
    expect(restoreRestDrafts(null)).toEqual({ session: null, invalid: false })
  })
})
