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
  authKeyIn: string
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

// A complete variable reference is safe to retain; mixed literal/reference values are not.
export function safeCredentialValue(value: string): string {
  return /^\{\{[^{}]+\}\}$/.test(value.trim()) ? value : ''
}

export function isSensitiveCredentialKey(key: string, apiKeyName = ''): boolean {
  if (apiKeyName.trim() && key.trim().toLowerCase() === apiKeyName.trim().toLowerCase()) return true
  const normalized = key.toLowerCase().replace(/[^a-z0-9]/g, '')
  return ['key', 'code', 'sig', 'jwt', 'clientassertion'].includes(normalized) || /auth|cookie|token|secret|password|passwd|apikey|accesskey|privatekey|credential|signature|session|bearer|subscriptionkey/.test(normalized)
}

export function sanitizeCredentialUrl(url: string, apiKeyName = ''): string {
  const authoritySafe = url.replace(/(\/\/)([^/?#]*@)/, (_match, prefix: string, authority: string) => {
    const userinfo = authority.slice(0, -1)
    const safe = userinfo.split(':').map(safeCredentialValue).join(':')
    return safe.replace(/:/g, '') ? `${prefix}${safe}@` : prefix
  })
  return authoritySafe.replace(/([?&#])([^=&#]+)=([^&#]*)/g, (match, separator: string, key: string, value: string) => {
    let decoded = key
    try { decoded = decodeURIComponent(key.replace(/\+/g, ' ')) } catch { /* use the original key */ }
    return isSensitiveCredentialKey(decoded, apiKeyName) ? `${separator}${key}=${safeCredentialValue(value)}` : match
  })
}

const credentialFields = [
  'authUsername', 'authPassword', 'authToken', 'authApiKey', 'oauth2AccessToken',
  'oauth2RefreshToken', 'oauth1ConsumerKey', 'oauth1ConsumerSecret', 'oauth1Token',
  'oauth1TokenSecret', 'awsAccessKeyId', 'awsSecretAccessKey', 'hawkId', 'hawkKey',
] as const satisfies readonly (keyof RestDraft)[]

export function sanitizeRestDraft(draft: RestDraft): RestDraft {
  const result = restDraftFields(draft)
  for (const key of credentialFields) result[key] = safeCredentialValue(result[key])
  const keyName = result.authType === 'api_key' ? result.authKeyName : ''
  result.headers = result.headers.map(row => ({ ...row, value: isSensitiveCredentialKey(row.key, keyName) ? safeCredentialValue(row.value) : row.value }))
  result.params = result.params.map(row => ({ ...row, value: isSensitiveCredentialKey(row.key, keyName) ? safeCredentialValue(row.value) : row.value }))
  result.url = sanitizeCredentialUrl(result.url, keyName)
  result.settingsProxyUrl = sanitizeCredentialUrl(result.settingsProxyUrl)
  // Placeholders apply only to upload-capable body types and binary has at most one.
  if (result.bodyType !== 'binary' && result.bodyType !== 'form_data') result.uploadFields = []
  else if (result.bodyType === 'binary') result.uploadFields = result.uploadFields.slice(0, 1).map(() => '')
  return result
}

export function persistRestDraftSnapshot(storage: Storage, snapshot: string): { saved: boolean; invalidated: boolean } {
  try {
    storage.setItem(REST_DRAFT_STORAGE_KEY, snapshot)
    return { saved: true, invalidated: true }
  } catch {
    try { storage.removeItem(REST_DRAFT_STORAGE_KEY); return { saved: false, invalidated: true } }
    catch { return { saved: false, invalidated: false } }
  }
}

export function serializeRestDrafts(session: RestDraftSession): string {
  return JSON.stringify({
    version: 1,
    activeTabId: session.activeTabId,
    welcomeDismissed: session.welcomeDismissed,
    tabs: session.tabs.map(sanitizeRestDraft),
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
      const draft = sanitizeRestDraft(tab as RestDraft)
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
