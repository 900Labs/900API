import { describe, expect, it } from 'vitest'
import { createRestDraft, restoreRestDrafts, serializeRestDrafts, type RestDraft } from './restDraftStorage'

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
