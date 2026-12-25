export const methods = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'] as const
export const bodyTypes = ['none', 'json', 'form_data', 'x_www_form_urlencoded', 'raw', 'binary'] as const
export const authTypes = ['none', 'basic', 'bearer', 'api_key', 'o_auth2', 'o_auth1', 'aws_sig_v4', 'hawk'] as const
export const configTabs = ['params', 'headers', 'body', 'auth', 'scripts', 'settings'] as const

export type HttpMethod = (typeof methods)[number]
export type BodyType = (typeof bodyTypes)[number]
export type AuthType = (typeof authTypes)[number]
export type KeyValue = { key: string; value: string; enabled: boolean }

export type RestDraft = {
  tabId: string
  requestId: string | null
  collectionId: string | null
  name: string
  method: HttpMethod
  url: string
  headers: KeyValue[]
  params: KeyValue[]
  bodyType: BodyType
  body: string
  uploadFields: string[]
  authType: AuthType
  authUsername: string
  authPassword: string
  authToken: string
  authApiKey: string
  authKeyName: string
  authKeyIn: 'header' | 'query'
  oauth2AccessToken: string
  oauth2TokenType: string
  oauth2RefreshToken: string
  oauth1ConsumerKey: string
  oauth1ConsumerSecret: string
  oauth1Token: string
  oauth1TokenSecret: string
  awsAccessKeyId: string
  awsSecretAccessKey: string
  awsRegion: string
  awsService: string
  hawkId: string
  hawkKey: string
  hawkAlgorithm: string
  settingsTimeoutMs: number | null
  settingsConnectTimeoutMs: number | null
  settingsFollowRedirects: boolean
  settingsVerifySsl: boolean
  settingsProxyUrl: string
  settingsUseCookieJar: boolean
  preRequestScript: string
  testScript: string
  configTab: (typeof configTabs)[number]
  dirty: boolean
}

export function createRestDraft(tabId: string): RestDraft {
  return {
    tabId,
    requestId: null,
    collectionId: null,
    name: 'Untitled Request',
    method: 'GET',
    url: '',
    headers: [],
    params: [],
    bodyType: 'none',
    body: '',
    uploadFields: [],
    authType: 'none',
    authUsername: '',
    authPassword: '',
    authToken: '',
    authApiKey: '',
    authKeyName: '',
    authKeyIn: 'header',
    oauth2AccessToken: '',
    oauth2TokenType: 'Bearer',
    oauth2RefreshToken: '',
    oauth1ConsumerKey: '',
    oauth1ConsumerSecret: '',
    oauth1Token: '',
    oauth1TokenSecret: '',
    awsAccessKeyId: '',
    awsSecretAccessKey: '',
    awsRegion: 'us-east-1',
    awsService: 'execute-api',
    hawkId: '',
    hawkKey: '',
    hawkAlgorithm: 'sha256',
    settingsTimeoutMs: 120000,
    settingsConnectTimeoutMs: 30000,
    settingsFollowRedirects: true,
    settingsVerifySsl: true,
    settingsProxyUrl: '',
    settingsUseCookieJar: false,
    preRequestScript: '',
    testScript: '',
    configTab: 'params',
    dirty: false,
  }
}

export const REST_DRAFT_STORAGE_KEY = '900api.rest-drafts'
const draftKeys = Object.keys(createRestDraft('')) as (keyof RestDraft)[]

type RestDraftSession = {
  tabs: RestDraft[]
  activeTabId: string
  welcomeDismissed: boolean
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function isRow(value: unknown): value is KeyValue {
  return isRecord(value) && typeof value.key === 'string' &&
    typeof value.value === 'string' && typeof value.enabled === 'boolean'
}

const enumFields = {
  method: methods,
  bodyType: bodyTypes,
  authType: authTypes,
  authKeyIn: ['header', 'query'],
  configTab: configTabs,
} satisfies Partial<Record<keyof RestDraft, readonly string[]>>

function isDraftField(key: keyof RestDraft, value: unknown, fallback: unknown): boolean {
  if (key in enumFields) {
    const choices: readonly unknown[] = enumFields[key as keyof typeof enumFields]
    return choices.includes(value)
  }
  switch (key) {
    case 'tabId':
      return typeof value === 'string' && value.length > 0
    case 'requestId':
    case 'collectionId':
      return value === null || typeof value === 'string'
    case 'settingsTimeoutMs':
    case 'settingsConnectTimeoutMs':
      return value === null || (typeof value === 'number' && Number.isFinite(value))
    case 'uploadFields':
      return Array.isArray(value) && value.length <= 8 && value.every((field) => typeof field === 'string')
    case 'headers':
    case 'params':
      return Array.isArray(value) && value.every(isRow)
    default:
      return typeof value === typeof fallback
  }
}

/** Copy only request fields. Runtime response, environment and attempt state have no storage representation. */
export function restDraftFields(draft: RestDraft): RestDraft {
  const fields = Object.fromEntries(draftKeys.map((key) => [key, draft[key]])) as RestDraft
  const copyRows = (rows: KeyValue[]) => rows.map(({ key, value, enabled }) => ({ key, value, enabled }))
  return { ...fields, uploadFields: [...fields.uploadFields], headers: copyRows(fields.headers), params: copyRows(fields.params) }
}

export function serializeRestDrafts(session: RestDraftSession): string {
  return JSON.stringify({
    version: 1,
    activeTabId: session.activeTabId,
    welcomeDismissed: session.welcomeDismissed,
    tabs: session.tabs.map(restDraftFields),
  })
}

export function restoreRestDrafts(raw: string | null): { session: RestDraftSession | null; invalid: boolean } {
  if (raw === null) return { session: null, invalid: false }
  try {
    const data: unknown = JSON.parse(raw)
    if (!isRecord(data) || data.version !== 1 || !Array.isArray(data.tabs)) {
      return { session: null, invalid: true }
    }
    const ids = new Set<string>()
    const defaults = createRestDraft('')
    const tabs: RestDraft[] = []
    for (const tab of data.tabs as unknown[]) {
      if (isRecord(tab) && tab.uploadFields === undefined) tab.uploadFields = []
      if (!isRecord(tab) || !draftKeys.every((key) => isDraftField(key, tab[key], defaults[key]))) continue
      const draft = restDraftFields(tab as RestDraft)
      if (ids.has(draft.tabId)) continue
      ids.add(draft.tabId)
      tabs.push(draft)
    }
    if (tabs.length === 0) return { session: null, invalid: true }
    const activeTab = tabs.find((tab) => tab.tabId === data.activeTabId)
    if (activeTab && data.tabs.length === 1 && data.welcomeDismissed === false &&
        JSON.stringify(activeTab) === JSON.stringify(createRestDraft(activeTab.tabId))) {
      return { session: null, invalid: false }
    }
    return {
      session: {
        tabs,
        activeTabId: activeTab?.tabId ?? tabs[0].tabId,
        welcomeDismissed: true,
      },
      invalid: tabs.length !== data.tabs.length || !activeTab || typeof data.welcomeDismissed !== 'boolean',
    }
  } catch {
    return { session: null, invalid: true }
  }
}
