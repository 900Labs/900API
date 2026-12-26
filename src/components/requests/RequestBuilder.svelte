<script lang="ts">
  import { tick } from 'svelte'
  import { isPrivateSession, privateSession as privateSessionStore } from '../../lib/privacy'
  import { SvelteMap } from 'svelte/reactivity'
  import { authTypes, bodyTypes, configTabs, createRestDraft, methods, REST_DRAFT_STORAGE_KEY, restDraftFields, restoreRestDrafts, serializeRestDrafts, persistRestDraftSnapshot, isSensitiveCredentialKey, type AuthType, type BodyType, type HttpMethod, type KeyValue, type RestDraft } from '../../lib/restDraftStorage'
  import Welcome from '../workspace/Welcome.svelte'
  import { t } from '../../lib/i18n'
  import { invoke } from '../../lib/tauri'
  import { buildCurl } from '../../lib/curlExport'
  import {
    Code2,
    Copy,
    Download,
    Eye,
    FileCode2,
    FileText,
    ListChecks,
    LoaderCircle,
    Plus,
    Save,
    Search,
    Send,
    Trash2,
    Upload,
    X,
  } from '@lucide/svelte'
  import { activeEnvironmentStore, loadRequestStore, requestSelection, type SavedRequestData } from '../../lib/stores'

  type CodeLanguage = 'curl' | 'fetch' | 'python' | 'go'
  type ResponseTab = 'body' | 'headers' | 'examples' | 'compare'
  type ResponseBodyMode = 'formatted' | 'raw' | 'preview'

  type AuthConfig = {
    auth_type: AuthType
    username: string
    password: string
    token: string
    api_key: string
    api_key_name: string
    api_key_in: string
    oauth2_access_token: string
    oauth2_token_type: string
    oauth2_refresh_token: string
    oauth1_consumer_key: string
    oauth1_consumer_secret: string
    oauth1_token: string
    oauth1_token_secret: string
    aws_access_key_id: string
    aws_secret_access_key: string
    aws_region: string
    aws_service: string
    hawk_id: string
    hawk_key: string
    hawk_algorithm: string
  }

  type RequestConfig = {
    method: HttpMethod
    url: string
    headers: KeyValue[]
    params: KeyValue[]
    body_type: BodyType
    body: string
    auth: AuthConfig
    settings: RequestSettings
  }

  type RequestSettings = {
    timeout_ms: number
    connect_timeout_ms: number
    follow_redirects: boolean
    verify_ssl: boolean
    proxy_url: string
    use_cookie_jar: boolean
  }

  type ResponseData = {
    status: number
    status_text: string
    headers: Record<string, string>
    body: string
    time_ms: number
    size_bytes: number
  } | null

  type ResponseExample = {
    id: string
    request_id: string
    name: string
    status: number
    status_text: string
    headers: string
    body: string
    time_ms: number
    size_bytes: number
    created_at: string
  }

  type ScriptOutput = {
    logs: string[]
    test_results: { name: string; passed: boolean; message: string }[]
    error: string | null
  }

  type Collection = {
    id: string
    name: string
    parent_id?: string | null
    sort_order?: number
  }

  type HistoryEntry = {
    id: string
    method: string
    url: string
    status: number
    time_ms: number
    size_bytes: number
    request_snapshot: string
    created_at: string
  }

  type RequestDraft = RestDraft & {
    responseTab: ResponseTab
    responseBodyMode: ResponseBodyMode
    responseSearch: string
    responseCompareExampleId: string
    response: ResponseData
    error: string | null
    loading: boolean
    scriptExecutionMessage: string | null
  }

  let { embedded = false, emptyCollections = false, onImport = () => {}, onSettings, getRestViewGeneration = () => 0 }: { embedded?: boolean; emptyCollections?: boolean; onImport?: () => void; onSettings?: () => void; getRestViewGeneration?: () => number } = $props()
  type UploadRow = { id: string; field: string; token?: string; name?: string; size?: number }
  type PickedUpload = { token: string; name: string; size: number }
  const uploads = new SvelteMap<string, UploadRow[]>()
  let uploadMessage = $state<string | null>(null)
  const maxUploadBytes = 16 * 1024 * 1024
  let pickerGeneration = 0
  let pendingPicker = $state<{ tabId: string; generation: number } | null>(null)

  function invalidatePicker() {
    pickerGeneration++
    pendingPicker = null
  }

  function releaseUpload(token?: string) {
    if (token) void invoke('release_upload_file', { token }).catch(() => {})
  }

  function clearUploads(tabId: string) {
    invalidatePicker()
    for (const row of uploads.get(tabId) ?? []) releaseUpload(row.token)
    uploads.delete(tabId)
  }

  function removeUpload(rowId: string) {
    invalidatePicker()
    const rows = activeUploads
    const row = rows.find((item) => item.id === rowId)
    releaseUpload(row?.token)
    uploads.set(activeRequestTabId, rows.filter((item) => item.id !== rowId))
    uploadMessage = null
    markDirty()
  }

  async function pickUpload(rowId?: string) {
    const tabId = activeRequestTabId
    const mode = bodyType
    invalidatePicker()
    const generation = pickerGeneration
    if (!rowId && activeUploads.length >= (mode === 'binary' ? 1 : 8)) {
      uploadMessage = $t('rest.uploadLimit')
      return
    }
    uploadMessage = null
    pendingPicker = { tabId, generation }
    try {
      const file = await invoke<PickedUpload | null>('choose_upload_file')
      if (!file) return
      if (generation !== pickerGeneration || tabId !== activeRequestTabId || bodyType !== mode || (rowId && !activeUploads.some((row) => row.id === rowId))) {
        releaseUpload(file.token)
        return
      }
      const previous = activeUploads.find((row) => row.id === rowId)
      const size = activeUploads.reduce((total, row) => total + (row.id === rowId ? 0 : row.size ?? 0), 0) + file.size
      if (size > maxUploadBytes) {
        releaseUpload(file.token)
        uploadMessage = $t('rest.uploadSize')
        return
      }
      const row = { id: rowId ?? newId(), field: previous?.field ?? '', ...file }
      uploads.set(tabId, previous
        ? activeUploads.map((item) => item.id === rowId ? row : item)
        : [...activeUploads, row])
      releaseUpload(previous?.token)
      markDirty()
    } catch (e) {
      if (generation === pickerGeneration && tabId === activeRequestTabId) {
        uploadMessage = `${$t('rest.chooseFileError')} ${String(e)}`
      }
    } finally {
      if (pendingPicker?.tabId === tabId && pendingPicker.generation === generation) pendingPicker = null
    }
  }

  function renameFileField(id: string, field: string) {
    uploads.set(activeRequestTabId, activeUploads.map((row) => row.id === id ? { ...row, field } : row))
    uploadMessage = null
    markDirty()
  }

  function guardUploadExport(): boolean {
    if (!activeUploads.length && bodyType !== 'binary') return false
    configTab = 'body'
    uploadMessage = bodyType === 'binary'
      ? $t('rest.binarySaveGuard')
      : $t('rest.fileSaveGuard')
    return true
  }

  let welcomeDismissed = $state(false)
  let requestUrlInput = $state<HTMLInputElement>()
  let sendButton = $state<HTMLButtonElement>()

  const responseTabs: ResponseTab[] = ['body', 'headers', 'examples', 'compare']
  const responseBodyModes: ResponseBodyMode[] = ['formatted', 'raw', 'preview']
  const codeLanguages: { value: CodeLanguage; label: string }[] = [
    { value: 'curl', label: 'cURL' },
    { value: 'fetch', label: 'JavaScript fetch' },
    { value: 'python', label: 'Python requests' },
    { value: 'go', label: 'Go net/http' },
  ]
  const preRequestScriptPlaceholder = 'var target = api900.response.status;'
  const testScriptPlaceholder = "if (api900.response.status !== 200) { throw new Error('Expected 200'); }"

  const methodColors: Record<HttpMethod, string> = {
    GET: 'text-success',
    POST: 'text-warning',
    PUT: 'text-accent-hover',
    PATCH: 'text-accent-hover',
    DELETE: 'text-error',
    HEAD: 'text-text-muted',
    OPTIONS: 'text-text-muted',
  }

  function newId(): string {
    if (typeof crypto !== 'undefined' && crypto.randomUUID) return crypto.randomUUID()
    return `${Date.now()}-${Math.random().toString(16).slice(2)}`
  }

  function defaultAuthConfig(): AuthConfig {
    return {
      auth_type: 'none',
      username: '',
      password: '',
      token: '',
      api_key: '',
      api_key_name: '',
      api_key_in: 'header',
      oauth2_access_token: '',
      oauth2_token_type: 'Bearer',
      oauth2_refresh_token: '',
      oauth1_consumer_key: '',
      oauth1_consumer_secret: '',
      oauth1_token: '',
      oauth1_token_secret: '',
      aws_access_key_id: '',
      aws_secret_access_key: '',
      aws_region: 'us-east-1',
      aws_service: 'execute-api',
      hawk_id: '',
      hawk_key: '',
      hawk_algorithm: 'sha256',
    }
  }

  function defaultRequestSettings(): RequestSettings {
    return {
      timeout_ms: 120000,
      connect_timeout_ms: 30000,
      follow_redirects: true,
      verify_ssl: true,
      proxy_url: '',
      use_cookie_jar: false,
    }
  }

  function createBlankDraft(collectionId: string | null = null): RequestDraft {
    return { ...createRestDraft(newId()), ...emptyResponse, collectionId, name: $t('save.untitled') }
  }

  const emptyResponse = {
    responseTab: 'body' as const,
    responseBodyMode: 'formatted' as const,
    responseSearch: '',
    responseCompareExampleId: '',
    response: null,
    error: null,
    loading: false,
    scriptExecutionMessage: null,
  }

  const initialDraft = createBlankDraft()
  let requestTabs = $state<RequestDraft[]>([initialDraft])
  let activeRequestTabId = $state(initialDraft.tabId)
  let saveDialogGeneration = 0
  function setActiveRequestTab(tabId: string) {
    if (activeRequestTabId !== tabId) saveDialogGeneration++
    activeRequestTabId = tabId
  }
  let activeUploads = $derived(uploads.get(activeRequestTabId) ?? [])

  let method = $state<HttpMethod>(initialDraft.method)
  let url = $state(initialDraft.url)
  let headers = $state<KeyValue[]>([])
  let params = $state<KeyValue[]>([])
  let bodyType = $state<RequestConfig['body_type']>('none')
  let body = $state('')
  let bodyFields = $state<KeyValue[]>([])
  let authType = $state<AuthType>('none')
  let authUsername = $state('')
  let authPassword = $state('')
  let authToken = $state('')
  let authApiKey = $state('')
  let authKeyName = $state('')
  let authKeyIn = $state<string>('header')
  let oauth2AccessToken = $state('')
  let oauth2TokenType = $state('Bearer')
  let oauth2RefreshToken = $state('')
  let oauth1ConsumerKey = $state('')
  let oauth1ConsumerSecret = $state('')
  let oauth1Token = $state('')
  let oauth1TokenSecret = $state('')
  let awsAccessKeyId = $state('')
  let awsSecretAccessKey = $state('')
  let awsRegion = $state('us-east-1')
  let awsService = $state('execute-api')
  let hawkId = $state('')
  let hawkKey = $state('')
  let hawkAlgorithm = $state('sha256')
  let settingsTimeoutMs = $state<number | undefined>(120000)
  let settingsConnectTimeoutMs = $state<number | undefined>(30000)
  let settingsFollowRedirects = $state(true)
  let settingsVerifySsl = $state(true)
  let settingsProxyUrl = $state('')
  let settingsUseCookieJar = $state(false)
  let preRequestScript = $state('')
  let testScript = $state('')
  let configTab = $state<RequestDraft['configTab']>('params')
  let responseTab = $state<ResponseTab>('body')
  let responseBodyMode = $state<ResponseBodyMode>('formatted')
  let responseSearch = $state('')
  let responseCompareExampleId = $state('')
  let response = $state<ResponseData>(null)
  let loading = $state(false)
  let error = $state<string | null>(null)
  let currentRequestId = $state<string | null>(null)
  let currentCollectionId = $state<string | null>(null)
  let currentDirty = $state(false)
  let showSaveDialog = $state(false)
  let saveDialog = $state<HTMLDialogElement>()
  let saveName = $state(initialDraft.name)
  let dialogName = $state('')
  let saveCollectionId = $state('')
  let newCollectionName = $state('')
  let missingSaveDestination = $derived(!currentRequestId && !saveCollectionId && !newCollectionName.trim())
  let savingRequest = $state(false)
  let saveError = $state<string | null>(null)
  const saveNotices = new SvelteMap<string, string>()
  let collections = $state<Collection[]>([])
  let activeEnvVars = $state<{ key: string; value: string; enabled: boolean }[]>([])
  let showImportCurlDialog = $state(false)
  let curlInput = $state('')
  let importCurlError = $state<string | null>(null)
  let curlError = $state<string | null>(null)
  let showCodeDialog = $state(false)
  let codeLanguage = $state<CodeLanguage>('curl')
  let responseExamples = $state<ResponseExample[]>([])
  let responseExamplesLoading = $state(false)
  let responseExamplesGeneration = 0
  let responseExamplesError = $state<string | null>(null)
  let showSaveExampleDialog = $state(false)
  let responseExampleName = $state('')
  let responseActionMessage = $state<string | null>(null)
  let scriptExecutionMessage = $state<string | null>(null)

  let envSuggestions = $derived(Array.from(new Set(
    activeEnvVars
      .filter((variable) => variable.enabled && variable.key.trim())
      .map((variable) => `{{${variable.key.trim()}}}`),
  )))

  function markDirty() {
    currentDirty = true
  }

  function asHttpMethod(value: string): HttpMethod {
    return methods.includes(value as HttpMethod) ? (value as HttpMethod) : 'GET'
  }

  function asBodyType(value: string | undefined): RequestConfig['body_type'] {
    return bodyTypes.includes(value as RequestConfig['body_type']) ? (value as RequestConfig['body_type']) : 'none'
  }

  function asAuthType(value: string | undefined): AuthType {
    return authTypes.includes(value as AuthType) ? (value as AuthType) : 'none'
  }

  function cloneRows(rows: KeyValue[]): KeyValue[] {
    return rows.map((row) => ({ ...row }))
  }

  function normalizeRows(value: unknown): KeyValue[] {
    if (!Array.isArray(value)) return []
    return value
      .filter((row): row is Partial<KeyValue> => typeof row === 'object' && row !== null)
      .map((row) => ({
        key: typeof row.key === 'string' ? row.key : '',
        value: typeof row.value === 'string' ? row.value : '',
        enabled: typeof row.enabled === 'boolean' ? row.enabled : true,
      }))
  }

  function parseBodyFields(value: string): KeyValue[] {
    if (!value.trim()) return []
    try {
      return normalizeRows(JSON.parse(value))
    } catch {
      return []
    }
  }

  function selectBodyType(nextType: RequestConfig['body_type']) {
    if (bodyType !== nextType) {
      clearUploads(activeRequestTabId)
      uploadMessage = null
    }
    bodyType = nextType
    if (nextType === 'form_data' || nextType === 'x_www_form_urlencoded') {
      bodyFields = parseBodyFields(body)
      body = JSON.stringify(bodyFields)
    }
    markDirty()
  }

  function syncBodyFields() {
    body = JSON.stringify(bodyFields)
    markDirty()
  }

  function addBodyField() {
    bodyFields = [...bodyFields, { key: '', value: '', enabled: true }]
    syncBodyFields()
  }

  function removeBodyField(index: number) {
    bodyFields = bodyFields.filter((_, rowIndex) => rowIndex !== index)
    syncBodyFields()
  }

  function normalizeAuthConfig(value: unknown): AuthConfig {
    const source = typeof value === 'object' && value !== null ? (value as Partial<AuthConfig>) : {}
    const defaults = defaultAuthConfig()
    return {
      ...defaults,
      ...source,
      auth_type: asAuthType(source.auth_type),
      api_key_in: typeof source.api_key_in === 'string' ? source.api_key_in : 'header',
      oauth2_token_type: source.oauth2_token_type || defaults.oauth2_token_type,
      aws_region: source.aws_region || defaults.aws_region,
      aws_service: source.aws_service || defaults.aws_service,
      hawk_algorithm: source.hawk_algorithm || defaults.hawk_algorithm,
    }
  }

  function normalizeRequestSettings(value: unknown): RequestSettings {
    const source = typeof value === 'object' && value !== null ? (value as Partial<RequestSettings>) : {}
    const defaults = defaultRequestSettings()
    const timeout = Number(source.timeout_ms ?? defaults.timeout_ms)
    const connectTimeout = Number(source.connect_timeout_ms ?? defaults.connect_timeout_ms)
    return {
      timeout_ms: Number.isFinite(timeout) && timeout > 0 ? timeout : defaults.timeout_ms,
      connect_timeout_ms: Number.isFinite(connectTimeout) && connectTimeout > 0 ? connectTimeout : defaults.connect_timeout_ms,
      follow_redirects: typeof source.follow_redirects === 'boolean' ? source.follow_redirects : defaults.follow_redirects,
      verify_ssl: typeof source.verify_ssl === 'boolean' ? source.verify_ssl : defaults.verify_ssl,
      proxy_url: typeof source.proxy_url === 'string' ? source.proxy_url : defaults.proxy_url,
      use_cookie_jar: typeof source.use_cookie_jar === 'boolean' ? source.use_cookie_jar : defaults.use_cookie_jar,
    }
  }

  function snapshotCurrentRequest(): RestDraft {
    return {
      tabId: activeRequestTabId,
      requestId: currentRequestId,
      collectionId: currentCollectionId,
      name: saveName,
      method,
      url,
      headers: cloneRows(headers),
      params: cloneRows(params),
      bodyType,
      body,
      uploadFields: activeUploads.map((row) => row.field),
      authType,
      authUsername,
      authPassword,
      authToken,
      authApiKey,
      authKeyName,
      authKeyIn,
      oauth2AccessToken,
      oauth2TokenType,
      oauth2RefreshToken,
      oauth1ConsumerKey,
      oauth1ConsumerSecret,
      oauth1Token,
      oauth1TokenSecret,
      awsAccessKeyId,
      awsSecretAccessKey,
      awsRegion,
      awsService,
      hawkId,
      hawkKey,
      hawkAlgorithm,
      settingsTimeoutMs: settingsTimeoutMs ?? null,
      settingsConnectTimeoutMs: settingsConnectTimeoutMs ?? null,
      settingsFollowRedirects,
      settingsVerifySsl,
      settingsProxyUrl,
      settingsUseCookieJar,
      preRequestScript,
      testScript,
      configTab,
      dirty: currentDirty,
    }
  }

  function snapshotCurrentDraft(): RequestDraft {
    return {
      ...snapshotCurrentRequest(),
      responseTab,
      responseBodyMode,
      responseSearch,
      responseCompareExampleId,
      response,
      error,
      loading,
      scriptExecutionMessage,
    }
  }

  function persistActiveDraft() {
    const index = requestTabs.findIndex((tab) => tab.tabId === activeRequestTabId)
    if (index === -1) return
    requestTabs[index] = snapshotCurrentDraft()
    requestTabs = requestTabs
  }

  function applyDraft(draft: RequestDraft) {
    invalidatePicker()
    if (!uploads.has(draft.tabId) && draft.uploadFields.length) {
      uploads.set(draft.tabId, draft.uploadFields.map((field) => ({ id: newId(), field })))
    }
    uploadMessage = null
    currentRequestId = draft.requestId
    currentCollectionId = draft.collectionId
    saveName = draft.name
    method = draft.method
    url = draft.url
    headers = cloneRows(draft.headers)
    params = cloneRows(draft.params)
    bodyType = draft.bodyType
    body = draft.body
    bodyFields = parseBodyFields(draft.body)
    authType = draft.authType
    authUsername = draft.authUsername
    authPassword = draft.authPassword
    authToken = draft.authToken
    authApiKey = draft.authApiKey
    authKeyName = draft.authKeyName
    authKeyIn = draft.authKeyIn
    oauth2AccessToken = draft.oauth2AccessToken
    oauth2TokenType = draft.oauth2TokenType
    oauth2RefreshToken = draft.oauth2RefreshToken
    oauth1ConsumerKey = draft.oauth1ConsumerKey
    oauth1ConsumerSecret = draft.oauth1ConsumerSecret
    oauth1Token = draft.oauth1Token
    oauth1TokenSecret = draft.oauth1TokenSecret
    awsAccessKeyId = draft.awsAccessKeyId
    awsSecretAccessKey = draft.awsSecretAccessKey
    awsRegion = draft.awsRegion
    awsService = draft.awsService
    hawkId = draft.hawkId
    hawkKey = draft.hawkKey
    hawkAlgorithm = draft.hawkAlgorithm
    settingsTimeoutMs = draft.settingsTimeoutMs ?? undefined
    settingsConnectTimeoutMs = draft.settingsConnectTimeoutMs ?? undefined
    settingsFollowRedirects = draft.settingsFollowRedirects
    settingsVerifySsl = draft.settingsVerifySsl
    settingsProxyUrl = draft.settingsProxyUrl
    settingsUseCookieJar = draft.settingsUseCookieJar
    preRequestScript = draft.preRequestScript
    testScript = draft.testScript
    configTab = draft.configTab
    responseTab = draft.responseTab
    responseBodyMode = draft.responseBodyMode
    responseSearch = draft.responseSearch
    responseCompareExampleId = draft.responseCompareExampleId
    response = draft.response
    error = draft.error
    loading = draft.loading
    scriptExecutionMessage = draft.scriptExecutionMessage
    currentDirty = draft.dirty
    responseExamplesGeneration++
    responseExamples = []
    responseExamplesLoading = false
    responseExamplesError = null
    showSaveExampleDialog = false
    responseActionMessage = null
    if (responseTab === 'examples' || responseTab === 'compare') void loadResponseExamples()
  }

  function switchRequestTab(tabId: string) {
    if (tabId === activeRequestTabId) return
    persistActiveDraft()
    const next = requestTabs.find((tab) => tab.tabId === tabId)
    if (!next) return
    setActiveRequestTab(tabId)
    applyDraft(next)
  }

  function newRequestTab(collectionId: string | null = null) {
    persistActiveDraft()
    const draft = createBlankDraft(collectionId)
    requestTabs = [...requestTabs, draft]
    setActiveRequestTab(draft.tabId)
    applyDraft(draft)
  }

  async function openLocalExample() {
    const replaceInitial = !welcomeDismissed && requestTabs.length === 1 && activeRequestTabId === initialDraft.tabId && !snapshotCurrentDraft().dirty
    welcomeDismissed = true
    persistActiveDraft()
    const draft = createBlankDraft()
    draft.name = $t('save.localExample')
    draft.url = '900api://local-example/hello'
    draft.dirty = true
    requestTabs = replaceInitial ? [draft] : [...requestTabs, draft]
    setActiveRequestTab(draft.tabId)
    applyDraft(draft)
    await tick()
    if (activeRequestTabId === draft.tabId) sendButton?.focus()
  }

  async function startFirstRequest() {
    if (activeRequestTabId === initialDraft.tabId && !currentRequestId && !currentDirty && saveName === initialDraft.name) {
      saveName = $t('save.untitled')
    }
    welcomeDismissed = true
    await tick()
    requestUrlInput?.focus()
  }

  function duplicateActiveTab() {
    persistActiveDraft()
    const clone = {
      ...snapshotCurrentDraft(),
      tabId: newId(),
      requestId: null,
      name: `${saveName || $t('save.untitled')} Copy`,
      dirty: true,
      response: null,
      responseBodyMode,
      responseSearch: '',
      responseCompareExampleId: '',
      error: null,
      loading: false,
      scriptExecutionMessage: null,
    }
    requestTabs = [...requestTabs, clone]
    setActiveRequestTab(clone.tabId)
    applyDraft(clone)
  }

  let discardDialog: HTMLDialogElement
  let pendingDiscard = $state<RequestDraft | null>(null)

  function closeRequestTab(tabId: string = activeRequestTabId) {
    const tab = requestTabs.find((entry) => entry.tabId === tabId)
    if (!tab || showSaveDialog || discardDialog.open) return
    if (tabDirty(tab)) {
      pendingDiscard = tab
      discardDialog.showModal()
      return
    }
    removeRequestTab(tabId)
  }

  function discardRequestTab() {
    if (pendingDiscard) removeRequestTab(pendingDiscard.tabId)
    discardDialog.close()
  }

  function removeRequestTab(tabId: string) {
    cancelAttempt(tabId)
    clearUploads(tabId)
    saveNotices.delete(tabId)
    if (requestTabs.length === 1) {
      const draft = createBlankDraft()
      requestTabs = [draft]
      setActiveRequestTab(draft.tabId)
      applyDraft(draft)
      return
    }

    const index = requestTabs.findIndex((tab) => tab.tabId === tabId)
    if (index === -1) return
    requestTabs = requestTabs.filter((tab) => tab.tabId !== tabId)
    if (tabId === activeRequestTabId) {
      const next = requestTabs[Math.max(0, index - 1)]
      setActiveRequestTab(next.tabId)
      applyDraft(next)
    }
  }

  function tabTitle(tab: RequestDraft): string {
    if (tab.tabId === activeRequestTabId) {
      return saveName.trim() || shortUrl(url) || $t('save.untitled')
    }
    return tab.name.trim() || shortUrl(tab.url) || $t('save.untitled')
  }

  function tabMethod(tab: RequestDraft): HttpMethod {
    return tab.tabId === activeRequestTabId ? method : tab.method
  }

  function tabDirty(tab: RequestDraft): boolean {
    return tab.tabId === activeRequestTabId ? currentDirty : tab.dirty
  }

  function shortUrl(value: string): string {
    if (!value.trim()) return ''
    try {
      const parsed = new URL(value)
      return `${parsed.host}${parsed.pathname === '/' ? '' : parsed.pathname}`
    } catch {
      return value
    }
  }

  function addParam() {
    params = [...params, { key: '', value: '', enabled: true }]
    markDirty()
  }

  function addHeader() {
    headers = [...headers, { key: '', value: '', enabled: true }]
    markDirty()
  }

  function removeParam(index: number) {
    params = params.filter((_, i) => i !== index)
    markDirty()
  }

  function removeHeader(index: number) {
    headers = headers.filter((_, i) => i !== index)
    markDirty()
  }

  function buildAuthConfig(): AuthConfig {
    return {
      auth_type: authType,
      username: authUsername,
      password: authPassword,
      token: authToken,
      api_key: authApiKey,
      api_key_name: authKeyName,
      api_key_in: authKeyIn,
      oauth2_access_token: oauth2AccessToken,
      oauth2_token_type: oauth2TokenType,
      oauth2_refresh_token: oauth2RefreshToken,
      oauth1_consumer_key: oauth1ConsumerKey,
      oauth1_consumer_secret: oauth1ConsumerSecret,
      oauth1_token: oauth1Token,
      oauth1_token_secret: oauth1TokenSecret,
      aws_access_key_id: awsAccessKeyId,
      aws_secret_access_key: awsSecretAccessKey,
      aws_region: awsRegion,
      aws_service: awsService,
      hawk_id: hawkId,
      hawk_key: hawkKey,
      hawk_algorithm: hawkAlgorithm,
    }
  }

  function buildRequestSettings(): RequestSettings {
    return {
      timeout_ms: Math.max(1, Math.min(600000, Number(settingsTimeoutMs) || 120000)),
      connect_timeout_ms: Math.max(1, Math.min(Number(settingsTimeoutMs) || 120000, Number(settingsConnectTimeoutMs) || 30000)),
      follow_redirects: settingsFollowRedirects,
      verify_ssl: settingsVerifySsl,
      proxy_url: settingsProxyUrl.trim(),
      use_cookie_jar: settingsUseCookieJar,
    }
  }

  function buildCurrentRequestConfig(): RequestConfig {
    return {
      method,
      url,
      headers: headers.filter((h) => h.enabled && h.key.trim() !== ''),
      params: params.filter((p) => p.enabled && p.key.trim() !== ''),
      body_type: bodyType === 'binary' ? 'none' : bodyType,
      body: bodyType === 'binary' ? '' : body,
      auth: buildAuthConfig(),
      settings: buildRequestSettings(),
    }
  }

  async function runWorkbenchScript(
    label: string,
    script: string,
    responseBody = '',
    responseStatus = 0,
    responseHeaders = '{}',
  ) {
    if (!script.trim()) return
    const output = await invoke<ScriptOutput>('run_test_script', {
      script,
      responseBody,
      responseStatus,
      responseHeaders,
    })
    if (output.error) throw new Error(`${label} script failed: ${output.error}`)

    const failure = output.test_results.find((result) => !result.passed)
    if (failure) {
      throw new Error(`${label} script failed: ${failure.name}: ${failure.message}`)
    }
  }

  // Each attempt belongs to its original tab, even while another tab is selected.
  const attempts = new Map<string, { id: string; cancelled: boolean }>()

  function updateAttempt(tabId: string, attempt: { id: string; cancelled: boolean }, patch: Partial<RequestDraft>) {
    if (attempt.cancelled || attempts.get(tabId) !== attempt) return
    const index = requestTabs.findIndex((tab) => tab.tabId === tabId)
    if (index < 0) return
    if (activeRequestTabId === tabId) {
      if ('response' in patch) response = patch.response ?? null
      if ('error' in patch) error = patch.error ?? null
      if ('loading' in patch) loading = patch.loading ?? false
      if ('scriptExecutionMessage' in patch) scriptExecutionMessage = patch.scriptExecutionMessage ?? null
      if (patch.response && responseBodyMode === 'preview' && !contentTypeFromHeaders(patch.response.headers).includes('html')) responseBodyMode = 'formatted'
      persistActiveDraft()
    } else {
      requestTabs[index] = { ...requestTabs[index], ...patch }
      if (patch.response && requestTabs[index].responseBodyMode === 'preview' && !contentTypeFromHeaders(patch.response.headers).includes('html')) requestTabs[index].responseBodyMode = 'formatted'
    }
  }

  function cancelAttempt(tabId: string) {
    const attempt = attempts.get(tabId)
    if (!attempt) return
    // Invalidate immediately; IPC cancellation may complete later.
    updateAttempt(tabId, attempt, { loading: false, response: null, error: $t('request.cancelled'), scriptExecutionMessage: null })
    attempt.cancelled = true
    attempts.delete(tabId)
    void invoke('cancel_rest_request', { requestId: attempt.id }).catch(() => {})
  }

  function guardApiKeyLocation(): boolean {
    if (authType !== 'api_key' || authKeyIn === 'header' || authKeyIn === 'query') return false
    configTab = 'auth'
    error = 'Choose Header or Query Param for the API key before sending, saving, or generating code.'
    return true
  }

  async function sendRequest() {
    if (loading || !url.trim() || showSaveDialog || guardApiKeyLocation()) return
    const tabId = activeRequestTabId
    const rows = activeUploads
    if (pendingPicker?.tabId === tabId) { configTab = 'body'; return }
    if (bodyType === 'binary' && !rows.length) uploadMessage = $t('rest.addBinaryFirst')
    else if (rows.some((row) => !row.token)) uploadMessage = $t('rest.reattachAll')
    else if (bodyType === 'form_data' && rows.some((row) => !row.field.trim())) uploadMessage = $t('rest.fileFieldRequired')
    else uploadMessage = null
    if (uploadMessage) {
      configTab = 'body'
      return
    }
    const upload = rows.length ? {
      mode: bodyType === 'binary' ? 'binary' : 'multipart',
      files: rows.map((row) => ({ token: row.token, field: bodyType === 'binary' ? '' : row.field.trim() })),
    } : undefined
    const attempt = { id: newId(), cancelled: false }
    attempts.set(tabId, attempt)
    // Capture every input before any asynchronous work can switch tabs or edit values.
    const config = buildCurrentRequestConfig()
    const privateSession = isPrivateSession()
    if (privateSession) config.settings.use_cookie_jar = false
    config.headers = cloneRows(config.headers)
    config.params = cloneRows(config.params)
    const environmentVariables = cloneRows(activeEnvVars)
    const preScript = preRequestScript
    const postScript = testScript
    responseActionMessage = null
    updateAttempt(tabId, attempt, { loading: true, error: null, response: null, scriptExecutionMessage: null })
    let sent = false
    try {
      await invoke('prepare_rest_request', { requestId: attempt.id })
      if (attempt.cancelled) return
      await runWorkbenchScript('Pre-request', preScript)
      if (attempt.cancelled) return
      sent = true
      const result = await invoke<ResponseData>('send_request', {
        config,
        environmentVariables: environmentVariables.length > 0 ? environmentVariables : undefined,
        requestId: attempt.id,
        privateSession,
        ...(upload ? { upload } : {}),
      })
      if (!privateSession && !upload) window.dispatchEvent(new CustomEvent('900api:history-changed'))
      if (attempt.cancelled) return
      updateAttempt(tabId, attempt, { response: result })
      if (result) {
        await runWorkbenchScript('Test', postScript, result.body, result.status, JSON.stringify(result.headers))
        if (attempt.cancelled) return
        if (preScript.trim() || postScript.trim()) {
          updateAttempt(tabId, attempt, { scriptExecutionMessage: 'Scripts completed in the Rust sandbox.' })
        }
      }
    } catch (e) {
      updateAttempt(tabId, attempt, { error: String(e) })
    } finally {
      // Also releases a registration that completed after the first cancel.
      if (!sent) void invoke('cancel_rest_request', { requestId: attempt.id }).catch(() => {})
      updateAttempt(tabId, attempt, { loading: false })
      if (attempts.get(tabId) === attempt) attempts.delete(tabId)
    }
  }

  function formatJson(str: string): string {
    try {
      return JSON.stringify(JSON.parse(str), null, 2)
    } catch {
      return str
    }
  }

  function formatSize(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  }

  function getContentType(): string {
    if (!response) return 'text'
    const ct = contentTypeFromHeaders(response.headers)
    if (ct.includes('json')) return 'json'
    if (ct.includes('xml')) return 'xml'
    if (ct.includes('html')) return 'html'
    if (ct.includes('text')) return 'text'
    return 'text'
  }

  function contentTypeFromHeaders(headersRecord: Record<string, string>): string {
    const match = Object.entries(headersRecord).find(([key]) => key.toLowerCase() === 'content-type')
    return match?.[1] ?? ''
  }

  function contentTypeHeader(): string {
    if (!response) return ''
    return contentTypeFromHeaders(response.headers)
  }

  function getFormattedBody(): string {
    if (!response) return ''
    return formatResponseBody(response.body, response.headers)
  }

  function formatResponseBody(responseBody: string, headersRecord: Record<string, string>): string {
    const ct = contentTypeFromHeaders(headersRecord)
    if (ct.includes('json')) return formatJson(responseBody)
    if (ct.includes('xml') || ct.includes('html')) return responseBody.replace(/></g, '>\n<')
    return responseBody
  }

  function getVisibleResponseBody(): string {
    if (!response) return ''
    if (responseBodyMode === 'raw') return response.body
    return getFormattedBody()
  }

  function responseCanPreview(): boolean {
    return getContentType() === 'html'
  }

  function responseBodyParts(): { text: string; match: boolean }[] {
    const bodyText = getVisibleResponseBody()
    const needle = responseSearch.trim()
    if (!needle) return [{ text: bodyText, match: false }]

    const lowerBody = bodyText.toLowerCase()
    const lowerNeedle = needle.toLowerCase()
    const parts: { text: string; match: boolean }[] = []
    let cursor = 0
    let next = lowerBody.indexOf(lowerNeedle)

    while (next !== -1) {
      if (next > cursor) parts.push({ text: bodyText.slice(cursor, next), match: false })
      parts.push({ text: bodyText.slice(next, next + needle.length), match: true })
      cursor = next + needle.length
      next = lowerBody.indexOf(lowerNeedle, cursor)
    }

    if (cursor < bodyText.length) parts.push({ text: bodyText.slice(cursor), match: false })
    return parts
  }

  function responseMatchCount(): number {
    const needle = responseSearch.trim()
    if (!needle) return 0
    const lowerBody = getVisibleResponseBody().toLowerCase()
    const lowerNeedle = needle.toLowerCase()
    let count = 0
    let cursor = lowerBody.indexOf(lowerNeedle)
    while (cursor !== -1) {
      count += 1
      cursor = lowerBody.indexOf(lowerNeedle, cursor + lowerNeedle.length)
    }
    return count
  }

  function copyResponse() {
    if (!response) return
    navigator.clipboard.writeText(response.body).catch((e) => console.error('[900api] clipboard write failed:', e))
    responseActionMessage = $t('rest.copied')
  }

  function responseFileExtension(): string {
    const ct = getContentType()
    if (ct === 'json') return 'json'
    if (ct === 'html') return 'html'
    if (ct === 'xml') return 'xml'
    return 'txt'
  }

  async function downloadResponse() {
    if (!response) return
    responseActionMessage = null
    try {
      const extension = responseFileExtension()
      const path = await invoke<string | null>('save_text_export', {
        kind: extension === 'txt' ? 'response_text' : `response_${extension}`,
        suggestedName: `response-${response.status}.${extension}`,
        content: response.body,
      })
      if (!path) return
      responseActionMessage = $t('rest.exported')
    } catch (e) {
      responseActionMessage = String(e)
    }
  }

  function openSaveExampleDialog() {
    responseActionMessage = null
    if (!response) return
    if (!currentRequestId) {
      responseActionMessage = $t('rest.saveBeforeExamples')
      return
    }
    responseExampleName = `${response.status} ${response.status_text || 'Response'}`
    showSaveExampleDialog = true
  }

  async function loadResponseExamples() {
    const generation = ++responseExamplesGeneration
    const tabId = activeRequestTabId
    const requestId = currentRequestId
    if (!requestId) {
      responseExamples = []
      responseCompareExampleId = ''
      responseExamplesLoading = false
      return
    }
    responseExamplesLoading = true
    responseExamplesError = null
    const current = () => generation === responseExamplesGeneration && tabId === activeRequestTabId && requestId === currentRequestId
    try {
      const examples = await invoke<ResponseExample[]>('list_response_examples', { requestId })
      if (!current()) return
      responseExamples = examples
      if (!examples.some((example) => example.id === responseCompareExampleId)) {
        responseCompareExampleId = examples[0]?.id ?? ''
      }
    } catch (e) {
      if (current()) responseExamplesError = String(e)
    } finally {
      if (current()) responseExamplesLoading = false
    }
  }

  function showResponseTab(tab: ResponseTab) {
    responseTab = tab
    if (tab === 'examples' || tab === 'compare') loadResponseExamples()
    persistActiveDraft()
  }

  async function saveResponseExample() {
    if (!response || !currentRequestId || !responseExampleName.trim()) return
    const tabId = activeRequestTabId
    const requestId = currentRequestId
    const generation = ++responseExamplesGeneration
    responseExamplesLoading = false
    responseExamplesError = null
    const current = () => generation === responseExamplesGeneration && tabId === activeRequestTabId && requestId === currentRequestId
    try {
      const saved = await invoke<ResponseExample>('create_response_example', {
        requestId, name: responseExampleName.trim(), response,
      })
      if (!current()) {
        if (tabId === activeRequestTabId && requestId === currentRequestId) void loadResponseExamples()
        return
      }
      responseExamples = [saved, ...responseExamples.filter((example) => example.id !== saved.id)]
      responseCompareExampleId = saved.id
      responseTab = 'examples'
      showSaveExampleDialog = false
      responseActionMessage = $t('rest.exampleSaved')
    } catch (e) {
      if (current()) responseExamplesError = String(e)
    }
  }

  async function deleteResponseExample(id: string) {
    const tabId = activeRequestTabId
    const requestId = currentRequestId
    const generation = ++responseExamplesGeneration
    responseExamplesLoading = false
    responseExamplesError = null
    const current = () => generation === responseExamplesGeneration && tabId === activeRequestTabId && requestId === currentRequestId
    try {
      await invoke('delete_response_example', { id })
      if (!current()) {
        if (tabId === activeRequestTabId && requestId === currentRequestId) void loadResponseExamples()
        return
      }
      responseExamples = responseExamples.filter((example) => example.id !== id)
      if (responseCompareExampleId === id) responseCompareExampleId = responseExamples[0]?.id ?? ''
    } catch (e) {
      if (current()) responseExamplesError = String(e)
    }
  }

  function parseExampleHeaders(example: ResponseExample): Record<string, string> {
    try {
      const parsed = JSON.parse(example.headers || '{}')
      return typeof parsed === 'object' && parsed !== null ? parsed : {}
    } catch {
      return {}
    }
  }

  function loadExampleAsResponse(example: ResponseExample) {
    response = {
      status: example.status,
      status_text: example.status_text,
      headers: parseExampleHeaders(example),
      body: example.body,
      time_ms: example.time_ms,
      size_bytes: example.size_bytes,
    }
    responseTab = 'body'
    responseSearch = ''
    persistActiveDraft()
  }

  function exampleSummary(example: ResponseExample): string {
    const statusDelta = response ? example.status - response.status : 0
    const sizeDelta = response ? example.size_bytes - response.size_bytes : 0
    if (!response) return `${example.time_ms} ms · ${formatSize(example.size_bytes)}`
    const statusText = statusDelta === 0 ? 'same status' : `${statusDelta > 0 ? '+' : ''}${statusDelta} status`
    const sizeText = sizeDelta === 0 ? 'same size' : `${sizeDelta > 0 ? '+' : '-'}${formatSize(Math.abs(sizeDelta))}`
    return `${statusText} · ${sizeText}`
  }

  function selectedCompareExample(): ResponseExample | null {
    return responseExamples.find((example) => example.id === responseCompareExampleId) ?? responseExamples[0] ?? null
  }

  function normalizedHeaderEntries(headersRecord: Record<string, string>): Map<string, { key: string; value: string }> {
    return new Map(Object.entries(headersRecord).map(([key, value]) => [key.toLowerCase(), { key, value }]))
  }

  function compareHeaderRows(example: ResponseExample): { key: string; expected: string; actual: string; kind: 'added' | 'removed' | 'changed' }[] {
    if (!response) return []
    const expected = normalizedHeaderEntries(parseExampleHeaders(example))
    const actual = normalizedHeaderEntries(response.headers)
    const keys = Array.from(new Set([...expected.keys(), ...actual.keys()])).sort()
    return keys
      .map((key) => {
        const expectedHeader = expected.get(key)
        const actualHeader = actual.get(key)
        if (!expectedHeader && actualHeader) {
          return { key: actualHeader.key, expected: '', actual: actualHeader.value, kind: 'added' as const }
        }
        if (expectedHeader && !actualHeader) {
          return { key: expectedHeader.key, expected: expectedHeader.value, actual: '', kind: 'removed' as const }
        }
        if (expectedHeader && actualHeader && expectedHeader.value !== actualHeader.value) {
          return { key: expectedHeader.key, expected: expectedHeader.value, actual: actualHeader.value, kind: 'changed' as const }
        }
        return null
      })
      .filter((row): row is { key: string; expected: string; actual: string; kind: 'added' | 'removed' | 'changed' } => row !== null)
  }

  function compareBodyRows(example: ResponseExample): { line: number; expected: string; actual: string; kind: 'added' | 'removed' | 'changed' }[] {
    if (!response) return []
    const expectedLines = formatResponseBody(example.body, parseExampleHeaders(example)).split(/\r?\n/)
    const actualLines = formatResponseBody(response.body, response.headers).split(/\r?\n/)
    const rowCount = Math.max(expectedLines.length, actualLines.length)
    const rows: { line: number; expected: string; actual: string; kind: 'added' | 'removed' | 'changed' }[] = []
    for (let index = 0; index < rowCount; index += 1) {
      const expected = expectedLines[index]
      const actual = actualLines[index]
      if (expected === actual) continue
      rows.push({
        line: index + 1,
        expected: expected ?? '',
        actual: actual ?? '',
        kind: expected === undefined ? 'added' : actual === undefined ? 'removed' : 'changed',
      })
      if (rows.length >= 200) break
    }
    return rows
  }

  function compareSummary(example: ResponseExample): { statusMatches: boolean; bodyMatches: boolean; headerDiffs: number; bodyDiffs: number; sizeDelta: number } {
    const headerDiffs = compareHeaderRows(example).length
    const bodyDiffs = compareBodyRows(example).length
    return {
      statusMatches: response?.status === example.status,
      bodyMatches: bodyDiffs === 0,
      headerDiffs,
      bodyDiffs,
      sizeDelta: response ? response.size_bytes - example.size_bytes : 0,
    }
  }

  function shellQuote(value: string): string {
    return "'" + value.replace(/'/g, "'\\''") + "'"
  }

  function hasHeader(headersList: KeyValue[], name: string): boolean {
    return headersList.some((header) => header.key.toLowerCase() === name.toLowerCase())
  }

  function requestParams(config: RequestConfig): KeyValue[] {
    const rows = cloneRows(config.params)
    if (config.auth.auth_type === 'api_key' && config.auth.api_key_in === 'query' && config.auth.api_key_name) {
      rows.push({ key: config.auth.api_key_name, value: config.auth.api_key, enabled: true })
    }
    return rows
  }

  function requestHeaders(config: RequestConfig): KeyValue[] {
    const rows = cloneRows(config.headers)
    if (config.auth.auth_type === 'bearer' && config.auth.token && !hasHeader(rows, 'Authorization')) {
      rows.push({ key: 'Authorization', value: `Bearer ${config.auth.token}`, enabled: true })
    }
    if (config.auth.auth_type === 'o_auth2' && config.auth.oauth2_access_token && !hasHeader(rows, 'Authorization')) {
      rows.push({
        key: 'Authorization',
        value: `${config.auth.oauth2_token_type || 'Bearer'} ${config.auth.oauth2_access_token}`,
        enabled: true,
      })
    }
    if (config.auth.auth_type === 'api_key' && config.auth.api_key_in === 'header' && config.auth.api_key_name) {
      rows.push({ key: config.auth.api_key_name, value: config.auth.api_key, enabled: true })
    }
    if (config.body_type === 'json' && config.body.trim() && !hasHeader(rows, 'Content-Type')) {
      rows.push({ key: 'Content-Type', value: 'application/json', enabled: true })
    }
    return rows.filter((row) => row.enabled && row.key.trim())
  }

  function withQueryParams(baseUrl: string, rows: KeyValue[]): string {
    const enabledRows = rows.filter((row) => row.enabled && row.key.trim())
    if (enabledRows.length === 0) return baseUrl
    try {
      const parsed = new URL(baseUrl)
      for (const row of enabledRows) parsed.searchParams.append(row.key, row.value)
      return parsed.toString()
    } catch {
      const queryString = enabledRows
        .map((row) => `${encodeURIComponent(row.key)}=${encodeURIComponent(row.value)}`)
        .join('&')
      return `${baseUrl}${baseUrl.includes('?') ? '&' : '?'}${queryString}`
    }
  }

  function jsonLiteral(value: unknown): string {
    return JSON.stringify(value, null, 2)
  }

  function rowRecord(rows: KeyValue[]): Record<string, string> {
    return rows.reduce<Record<string, string>>((record, row) => {
      record[row.key] = row.value
      return record
    }, {})
  }

  function bodyIsSendable(config: RequestConfig): boolean {
    return config.body_type !== 'none' && config.body.trim().length > 0
  }

  function requestBodyFields(config: RequestConfig): KeyValue[] {
    if (config.body_type !== 'form_data' && config.body_type !== 'x_www_form_urlencoded') return []
    return parseBodyFields(config.body).filter((field) => field.enabled && field.key.trim())
  }

  function jsonBodyExpression(config: RequestConfig): string {
    if (config.body_type === 'json') {
      try {
        return `JSON.stringify(${JSON.stringify(JSON.parse(config.body), null, 2)})`
      } catch {
        return JSON.stringify(config.body)
      }
    }
    return JSON.stringify(config.body)
  }

  function pythonBodyArgument(config: RequestConfig): string {
    if (!bodyIsSendable(config)) return ''
    if (config.body_type === 'form_data') return 'files=files'
    if (config.body_type === 'x_www_form_urlencoded') return 'data=form_data'
    if (config.body_type === 'json') {
      try {
        return `json=${JSON.stringify(JSON.parse(config.body), null, 2)}`
      } catch {
        return `data=${JSON.stringify(config.body)}`
      }
    }
    return `data=${JSON.stringify(config.body)}`
  }

  function buildCurlCommand(config: RequestConfig = buildCurrentRequestConfig()): string {
    const basic = config.auth.auth_type === 'basic' && (config.auth.username || config.auth.password)
      ? `${config.auth.username}:${config.auth.password}` : null
    return buildCurl({
      method: config.method, url: withQueryParams(config.url, requestParams(config)),
      headers: requestHeaders(config), fields: requestBodyFields(config), body: config.body,
      bodyType: config.body_type, sendBody: bodyIsSendable(config),
      hasParams: requestParams(config).some(row => row.enabled && row.key.trim()),
      authType: config.auth.auth_type, basic,
      timeout: config.settings.timeout_ms, connectTimeout: config.settings.connect_timeout_ms,
      followRedirects: config.settings.follow_redirects, verifySsl: config.settings.verify_ssl,
      proxy: config.settings.proxy_url,
    })
  }

  function buildFetchSnippet(config: RequestConfig = buildCurrentRequestConfig()): string {
    const configHeaders = requestHeaders(config)
    const fields = requestBodyFields(config)
    const lines: string[] = []
    if (config.body_type === 'form_data') {
      lines.push('const formData = new FormData()')
      for (const field of fields) {
        lines.push(`formData.append(${JSON.stringify(field.key)}, ${JSON.stringify(field.value)})`)
      }
      lines.push('')
    }
    lines.push(
      `const response = await fetch(${JSON.stringify(withQueryParams(config.url, requestParams(config)))}, {`,
      `  method: ${JSON.stringify(config.method)},`,
    )

    if (configHeaders.length > 0) {
      lines.push(`  headers: ${jsonLiteral(rowRecord(configHeaders)).replace(/\n/g, '\n  ')},`)
    }
    if (bodyIsSendable(config)) {
      if (config.body_type === 'form_data') {
        lines.push('  body: formData,')
      } else if (config.body_type === 'x_www_form_urlencoded') {
        lines.push(`  body: new URLSearchParams(${jsonLiteral(rowRecord(fields))}),`)
      } else {
        lines.push(`  body: ${jsonBodyExpression(config)},`)
      }
    }
    lines.push('})')
    lines.push('')
    lines.push('console.log(response.status)')
    lines.push('console.log(await response.text())')
    return lines.join('\n')
  }

  function buildPythonSnippet(config: RequestConfig = buildCurrentRequestConfig()): string {
    const configHeaders = requestHeaders(config)
    const configParams = requestParams(config)
    const args = [
      JSON.stringify(config.method),
      'url',
      configHeaders.length > 0 ? 'headers=headers' : '',
      configParams.length > 0 ? 'params=params' : '',
      pythonBodyArgument(config),
      config.auth.auth_type === 'basic' && (config.auth.username || config.auth.password)
        ? `auth=(${JSON.stringify(config.auth.username)}, ${JSON.stringify(config.auth.password)})`
        : '',
    ].filter(Boolean)

    const fields = requestBodyFields(config)
    const lines = [
      'import requests',
      '',
      `url = ${JSON.stringify(config.url)}`,
      configHeaders.length > 0 ? `headers = ${jsonLiteral(rowRecord(configHeaders))}` : 'headers = {}',
      configParams.length > 0 ? `params = ${jsonLiteral(rowRecord(configParams))}` : 'params = {}',
    ]
    if (config.body_type === 'form_data') {
      lines.push(`files = ${jsonLiteral(Object.fromEntries(fields.map((field) => [field.key, [null, field.value]])))}`)
    } else if (config.body_type === 'x_www_form_urlencoded') {
      lines.push(`form_data = ${jsonLiteral(rowRecord(fields))}`)
    }
    lines.push(
      '',
      `response = requests.request(${args.join(', ')})`,
      'print(response.status_code)',
      'print(response.text)',
    )
    return lines.join('\n')
  }

  function buildGoSnippet(config: RequestConfig = buildCurrentRequestConfig()): string {
    const configHeaders = requestHeaders(config)
    const hasBody = bodyIsSendable(config)
    const imports = ['"fmt"', '"io"', '"net/http"']
    if (hasBody && config.body_type !== 'form_data') imports.push('"strings"')
    if (config.body_type === 'form_data') imports.push('"bytes"', '"mime/multipart"')
    if (config.body_type === 'x_www_form_urlencoded') imports.push('"net/url"')

    const lines = [
      'package main',
      '',
      'import (',
      ...imports.map((item) => `  ${item}`),
      ')',
      '',
      'func main() {',
      '  var requestBody io.Reader',
    ]
    const fields = requestBodyFields(config)
    if (config.body_type === 'form_data') {
      lines.push('  var multipartBody bytes.Buffer')
      lines.push('  multipartWriter := multipart.NewWriter(&multipartBody)')
      for (const field of fields) {
        lines.push(`  if err := multipartWriter.WriteField(${JSON.stringify(field.key)}, ${JSON.stringify(field.value)}); err != nil { panic(err) }`)
      }
      lines.push('  if err := multipartWriter.Close(); err != nil { panic(err) }')
      lines.push('  requestBody = &multipartBody')
    } else if (config.body_type === 'x_www_form_urlencoded') {
      lines.push('  formData := url.Values{}')
      for (const field of fields) {
        lines.push(`  formData.Add(${JSON.stringify(field.key)}, ${JSON.stringify(field.value)})`)
      }
      lines.push('  requestBody = strings.NewReader(formData.Encode())')
    } else if (hasBody) {
      lines.push(`  requestBody = strings.NewReader(${JSON.stringify(config.body)})`)
    }
    lines.push(`  req, err := http.NewRequest(${JSON.stringify(config.method)}, ${JSON.stringify(withQueryParams(config.url, requestParams(config)))}, requestBody)`)
    lines.push('  if err != nil {')
    lines.push('    panic(err)')
    lines.push('  }')
    for (const header of configHeaders) {
      lines.push(`  req.Header.Set(${JSON.stringify(header.key)}, ${JSON.stringify(header.value)})`)
    }
    if (config.body_type === 'form_data') {
      lines.push('  req.Header.Set("Content-Type", multipartWriter.FormDataContentType())')
    } else if (config.body_type === 'x_www_form_urlencoded') {
      lines.push('  req.Header.Set("Content-Type", "application/x-www-form-urlencoded")')
    }
    if (config.auth.auth_type === 'basic' && (config.auth.username || config.auth.password)) {
      lines.push(`  req.SetBasicAuth(${JSON.stringify(config.auth.username)}, ${JSON.stringify(config.auth.password)})`)
    }
    lines.push('')
    lines.push('  resp, err := http.DefaultClient.Do(req)')
    lines.push('  if err != nil {')
    lines.push('    panic(err)')
    lines.push('  }')
    lines.push('  defer resp.Body.Close()')
    lines.push('')
    lines.push('  body, err := io.ReadAll(resp.Body)')
    lines.push('  if err != nil {')
    lines.push('    panic(err)')
    lines.push('  }')
    lines.push('  fmt.Println(resp.StatusCode)')
    lines.push('  fmt.Println(string(body))')
    lines.push('}')
    return lines.join('\n')
  }

  function generatedCode(): string {
    const config = buildCurrentRequestConfig()
    if (codeLanguage === 'fetch') return buildFetchSnippet(config)
    if (codeLanguage === 'python') return buildPythonSnippet(config)
    if (codeLanguage === 'go') return buildGoSnippet(config)
    return buildCurlCommand(config)
  }

  function copyGeneratedCode() {
    try { navigator.clipboard.writeText(generatedCode()).catch((e) => console.error('[900api] clipboard write failed:', e)) }
    catch (e) { curlError = e instanceof Error ? e.message : String(e) }
  }

  function openCodeDialog() {
    if (guardApiKeyLocation() || guardUploadExport()) return
    codeLanguage = 'curl'
    showCodeDialog = true
  }

  function copyCurl() {
    if (guardApiKeyLocation() || guardUploadExport()) return
    try {
      curlError = null
      navigator.clipboard.writeText(buildCurlCommand()).catch((e) => { curlError = String(e) })
    } catch (e) { curlError = e instanceof Error ? e.message : String(e) }
  }

  function displayedCode(): string {
    try { return generatedCode() } catch (e) { return e instanceof Error ? e.message : String(e) }
  }

  function draftFromRequestConfig(config: RequestConfig, name: string, dirty = true): RequestDraft {
    const normalizedAuth = normalizeAuthConfig(config.auth)
    const normalizedSettings = normalizeRequestSettings(config.settings)
    return {
      ...createBlankDraft(),
      name,
      method: asHttpMethod(config.method),
      url: config.url,
      headers: normalizeRows(config.headers),
      params: normalizeRows(config.params),
      bodyType: asBodyType(config.body_type),
      body: config.body || '',
      authType: normalizedAuth.auth_type,
      authUsername: normalizedAuth.username,
      authPassword: normalizedAuth.password,
      authToken: normalizedAuth.token,
      authApiKey: normalizedAuth.api_key,
      authKeyName: normalizedAuth.api_key_name,
      authKeyIn: normalizedAuth.api_key_in,
      oauth2AccessToken: normalizedAuth.oauth2_access_token,
      oauth2TokenType: normalizedAuth.oauth2_token_type || 'Bearer',
      oauth2RefreshToken: normalizedAuth.oauth2_refresh_token,
      oauth1ConsumerKey: normalizedAuth.oauth1_consumer_key,
      oauth1ConsumerSecret: normalizedAuth.oauth1_consumer_secret,
      oauth1Token: normalizedAuth.oauth1_token,
      oauth1TokenSecret: normalizedAuth.oauth1_token_secret,
      awsAccessKeyId: normalizedAuth.aws_access_key_id,
      awsSecretAccessKey: normalizedAuth.aws_secret_access_key,
      awsRegion: normalizedAuth.aws_region || 'us-east-1',
      awsService: normalizedAuth.aws_service || 'execute-api',
      hawkId: normalizedAuth.hawk_id,
      hawkKey: normalizedAuth.hawk_key,
      hawkAlgorithm: normalizedAuth.hawk_algorithm || 'sha256',
      settingsTimeoutMs: normalizedSettings.timeout_ms,
      settingsConnectTimeoutMs: normalizedSettings.connect_timeout_ms,
      settingsFollowRedirects: normalizedSettings.follow_redirects,
      settingsVerifySsl: normalizedSettings.verify_ssl,
      settingsProxyUrl: normalizedSettings.proxy_url,
      settingsUseCookieJar: normalizedSettings.use_cookie_jar,
      preRequestScript: '',
      testScript: '',
      dirty,
    }
  }

  function requestConfigFromUnknown(value: unknown): RequestConfig | null {
    if (typeof value !== 'object' || value === null) return null
    const source = value as Partial<RequestConfig>
    if (typeof source.url !== 'string' || typeof source.method !== 'string') return null
    return {
      method: asHttpMethod(source.method),
      url: source.url,
      headers: normalizeRows(source.headers),
      params: normalizeRows(source.params),
      body_type: asBodyType(source.body_type),
      body: typeof source.body === 'string' ? source.body : '',
      auth: normalizeAuthConfig(source.auth),
      settings: normalizeRequestSettings(source.settings),
    }
  }

  function tokenizeCurl(input: string): string[] {
    const normalized = input.replace(/\\\r?\n/g, ' ')
    const tokens: string[] = []
    let current = ''
    let quote: '"' | "'" | null = null

    for (let index = 0; index < normalized.length; index += 1) {
      const char = normalized[index]
      if (quote) {
        if (char === quote) {
          quote = null
        } else if (quote === '"' && char === '\\' && index + 1 < normalized.length) {
          index += 1
          current += normalized[index]
        } else {
          current += char
        }
        continue
      }

      if (char === '"' || char === "'") {
        quote = char
      } else if (/\s/.test(char)) {
        if (current) {
          tokens.push(current)
          current = ''
        }
      } else if (char === '\\' && index + 1 < normalized.length) {
        index += 1
        current += normalized[index]
      } else {
        current += char
      }
    }

    if (quote) throw new Error('Unclosed quote in cURL command.')
    if (current) tokens.push(current)
    return tokens
  }

  function splitInlineOption(token: string, option: string): string | null {
    if (token.startsWith(`${option}=`)) return token.slice(option.length + 1)
    return null
  }

  function parseHeaderLine(value: string): KeyValue | null {
    const separator = value.indexOf(':')
    if (separator === -1) return null
    const key = value.slice(0, separator).trim()
    if (!key) return null
    return { key, value: value.slice(separator + 1).trim(), enabled: true }
  }

  function splitUrlParams(rawUrl: string): { url: string; params: KeyValue[] } {
    try {
      const parsed = new URL(rawUrl)
      const paramsFromUrl: KeyValue[] = []
      for (const [key, value] of parsed.searchParams.entries()) {
        paramsFromUrl.push({ key, value, enabled: true })
      }
      parsed.search = ''
      return { url: parsed.toString(), params: paramsFromUrl }
    } catch {
      return { url: rawUrl, params: [] }
    }
  }

  function applyAuthFromHeaders(headersList: KeyValue[], auth: AuthConfig): KeyValue[] {
    const nextHeaders = [...headersList]
    const authorizationIndex = nextHeaders.findIndex((header) => header.key.toLowerCase() === 'authorization')
    if (authorizationIndex === -1) return nextHeaders

    const value = nextHeaders[authorizationIndex].value.trim()
    const bearerMatch = value.match(/^Bearer\s+(.+)$/i)
    if (bearerMatch) {
      auth.auth_type = 'bearer'
      auth.token = bearerMatch[1]
      nextHeaders.splice(authorizationIndex, 1)
    }
    return nextHeaders
  }

  function parseCurlCommand(input: string): RequestConfig {
    const tokens = tokenizeCurl(input)
    if (tokens.length === 0) throw new Error('Paste a cURL command to import.')
    let index = tokens[0] === 'curl' ? 1 : 0
    let parsedMethod: HttpMethod = 'GET'
    let parsedUrl = ''
    let parsedHeaders: KeyValue[] = []
    const dataParts: string[] = []
    const parsedAuth = defaultAuthConfig()
    let forceHead = false

    const readValue = (token: string): string => {
      index += 1
      if (index >= tokens.length) throw new Error(`${token} expects a value.`)
      return tokens[index]
    }

    while (index < tokens.length) {
      const token = tokens[index]
      const requestValue = splitInlineOption(token, '--request')
      const headerValue = splitInlineOption(token, '--header')
      const dataValue = splitInlineOption(token, '--data')
        ?? splitInlineOption(token, '--data-raw')
        ?? splitInlineOption(token, '--data-binary')
        ?? splitInlineOption(token, '--data-urlencode')
      const urlValue = splitInlineOption(token, '--url')
      const userValue = splitInlineOption(token, '--user')

      if (requestValue !== null) {
        parsedMethod = asHttpMethod(requestValue)
      } else if (headerValue !== null) {
        const header = parseHeaderLine(headerValue)
        if (header) parsedHeaders.push(header)
      } else if (dataValue !== null) {
        dataParts.push(dataValue)
      } else if (urlValue !== null) {
        parsedUrl = urlValue
      } else if (userValue !== null) {
        parsedAuth.auth_type = 'basic'
        const separator = userValue.indexOf(':')
        parsedAuth.username = separator === -1 ? userValue : userValue.slice(0, separator)
        parsedAuth.password = separator === -1 ? '' : userValue.slice(separator + 1)
      } else if (token === '-X' || token === '--request') {
        parsedMethod = asHttpMethod(readValue(token))
      } else if (token.startsWith('-X') && token.length > 2) {
        parsedMethod = asHttpMethod(token.slice(2))
      } else if (token === '-H' || token === '--header') {
        const header = parseHeaderLine(readValue(token))
        if (header) parsedHeaders.push(header)
      } else if (token === '-d' || token === '--data' || token === '--data-raw' || token === '--data-binary' || token === '--data-urlencode') {
        dataParts.push(readValue(token))
      } else if (token.startsWith('-d') && token.length > 2) {
        dataParts.push(token.slice(2))
      } else if (token === '-u' || token === '--user') {
        const user = readValue(token)
        parsedAuth.auth_type = 'basic'
        const separator = user.indexOf(':')
        parsedAuth.username = separator === -1 ? user : user.slice(0, separator)
        parsedAuth.password = separator === -1 ? '' : user.slice(separator + 1)
      } else if (token === '-A' || token === '--user-agent') {
        parsedHeaders.push({ key: 'User-Agent', value: readValue(token), enabled: true })
      } else if (token === '-I' || token === '--head') {
        forceHead = true
      } else if (token === '--url') {
        parsedUrl = readValue(token)
      } else if (!token.startsWith('-') && !parsedUrl) {
        parsedUrl = token
      }
      index += 1
    }

    if (!parsedUrl) throw new Error('Could not find a URL in the cURL command.')
    if (forceHead) parsedMethod = 'HEAD'
    const { url: importedUrl, params: importedParams } = splitUrlParams(parsedUrl)
    parsedHeaders = applyAuthFromHeaders(parsedHeaders, parsedAuth)
    const importedBody = dataParts.join('&')
    const contentType = parsedHeaders.find((header) => header.key.toLowerCase() === 'content-type')?.value.toLowerCase() ?? ''
    const importedBodyType: RequestConfig['body_type'] = importedBody
      ? contentType.includes('json') || (() => {
          try {
            JSON.parse(importedBody)
            return true
          } catch {
            return false
          }
        })()
        ? 'json'
        : contentType.includes('x-www-form-urlencoded')
          ? 'x_www_form_urlencoded'
          : 'raw'
      : 'none'

    return {
      method: importedBody && parsedMethod === 'GET' ? 'POST' : parsedMethod,
      url: importedUrl,
      headers: parsedHeaders,
      params: importedParams,
      body_type: importedBodyType,
      body: importedBody,
      auth: parsedAuth,
      settings: defaultRequestSettings(),
    }
  }

  function importCurlCommand() {
    importCurlError = null
    try {
      const config = parseCurlCommand(curlInput)
      persistActiveDraft()
      const draft = draftFromRequestConfig(config, `${config.method} ${shortUrl(config.url) || 'Imported cURL'}`, true)
      requestTabs = [...requestTabs, draft]
      setActiveRequestTab(draft.tabId)
      applyDraft(draft)
      showImportCurlDialog = false
      curlInput = ''
    } catch (e) {
      importCurlError = e instanceof Error ? e.message : String(e)
    }
  }

  function openImportCurlDialog() {
    importCurlError = null
    curlInput = ''
    showImportCurlDialog = true
  }

  function parseSavedDraft(data: SavedRequestData): RequestDraft {
    let parsedHeaders: KeyValue[] = []
    let parsedParams: KeyValue[] = []
    let parsedAuth: Partial<AuthConfig> = {}
    let parsedSettings: Partial<RequestSettings> = {}
    try { parsedHeaders = JSON.parse(data.headers || '[]') } catch { parsedHeaders = [] }
    try { parsedParams = JSON.parse(data.params || '[]') } catch { parsedParams = [] }
    try { parsedAuth = JSON.parse(data.authConfig || '{}') } catch { parsedAuth = {} }
    try { parsedSettings = JSON.parse(data.settings || '{}') } catch { parsedSettings = {} }
    const normalizedAuth = normalizeAuthConfig({ ...parsedAuth, auth_type: data.authType as AuthType })
    const normalizedSettings = normalizeRequestSettings(parsedSettings)

    return {
      ...createBlankDraft(data.collectionId),
      requestId: data.id,
      collectionId: data.collectionId,
      name: data.name,
      method: asHttpMethod(data.method),
      url: data.url,
      headers: normalizeRows(parsedHeaders),
      params: normalizeRows(parsedParams),
      bodyType: asBodyType(data.bodyType),
      body: data.body,
      authType: normalizedAuth.auth_type,
      authUsername: normalizedAuth.username,
      authPassword: normalizedAuth.password,
      authToken: normalizedAuth.token,
      authApiKey: normalizedAuth.api_key,
      authKeyName: normalizedAuth.api_key_name,
      authKeyIn: normalizedAuth.api_key_in,
      oauth2AccessToken: normalizedAuth.oauth2_access_token,
      oauth2TokenType: normalizedAuth.oauth2_token_type || 'Bearer',
      oauth2RefreshToken: normalizedAuth.oauth2_refresh_token,
      oauth1ConsumerKey: normalizedAuth.oauth1_consumer_key,
      oauth1ConsumerSecret: normalizedAuth.oauth1_consumer_secret,
      oauth1Token: normalizedAuth.oauth1_token,
      oauth1TokenSecret: normalizedAuth.oauth1_token_secret,
      awsAccessKeyId: normalizedAuth.aws_access_key_id,
      awsSecretAccessKey: normalizedAuth.aws_secret_access_key,
      awsRegion: normalizedAuth.aws_region || 'us-east-1',
      awsService: normalizedAuth.aws_service || 'execute-api',
      hawkId: normalizedAuth.hawk_id,
      hawkKey: normalizedAuth.hawk_key,
      hawkAlgorithm: normalizedAuth.hawk_algorithm || 'sha256',
      settingsTimeoutMs: normalizedSettings.timeout_ms,
      settingsConnectTimeoutMs: normalizedSettings.connect_timeout_ms,
      settingsFollowRedirects: normalizedSettings.follow_redirects,
      settingsVerifySsl: normalizedSettings.verify_ssl,
      settingsProxyUrl: normalizedSettings.proxy_url,
      settingsUseCookieJar: normalizedSettings.use_cookie_jar,
      preRequestScript: data.preRequestScript || '',
      testScript: data.testScript || '',
      dirty: false,
    }
  }

  function loadFromStore(data: SavedRequestData) {
    if (showSaveDialog || discardDialog?.open) return
    welcomeDismissed = true
    persistActiveDraft()
    const index = requestTabs.findIndex((tab) => tab.requestId === data.id)
    if (index >= 0) {
      const current = requestTabs[index]
      const draft = current.dirty
        ? { ...current, collectionId: data.collectionId }
        : { ...current, ...restDraftFields(parseSavedDraft(data)), tabId: current.tabId, configTab: current.configTab }
      requestTabs[index] = draft
      setActiveRequestTab(draft.tabId)
      applyDraft(draft)
      return
    }

    const draft = parseSavedDraft(data)
    requestTabs = [...requestTabs, draft]
    setActiveRequestTab(draft.tabId)
    applyDraft(draft)
  }

  async function openSaveDialog() {
    if (guardApiKeyLocation() || guardUploadExport()) return
    const originId = activeRequestTabId
    const attempt = ++saveDialogGeneration
    const viewGeneration = getRestViewGeneration()
    const isCurrent = () => attempt === saveDialogGeneration && viewGeneration === getRestViewGeneration() && activeRequestTabId === originId
    let loadedCollections: Collection[] | undefined
    if (!currentRequestId) {
      try {
        loadedCollections = await invoke<Collection[]>('list_collections')
      } catch (e) {
        if (isCurrent()) error = `${$t('save.loadCollectionsError')} ${String(e)}`
        return
      }
    }
    if (!isCurrent() || discardDialog.open || showSaveDialog || savingRequest) return
    if (loadedCollections) {
      collections = loadedCollections
      saveCollectionId = collections.find((collection) => collection.id === currentCollectionId)?.id ?? collections[0]?.id ?? ''
      newCollectionName = collections.length === 0 && url === '900api://local-example/hello' ? $t('save.gettingStarted') : ''
    }
    saveError = null
    dialogName = saveName.trim() ? saveName : `${method} ${url}`
    showSaveDialog = true
    await tick()
    if (isCurrent()) saveDialog?.showModal()
    else showSaveDialog = false
  }

  function saveOrPrompt() {
    if (guardApiKeyLocation() || guardUploadExport()) return
    if (savingRequest || showSaveDialog) return
    if (currentRequestId && saveName.trim()) {
      saveRequest()
    } else {
      openSaveDialog()
    }
  }

  async function saveRequest() {
    if (guardApiKeyLocation() || guardUploadExport()) return
    const targetName = (showSaveDialog ? dialogName : saveName).trim()
    if (savingRequest || !targetName || missingSaveDestination) return
    savingRequest = true
    saveError = null
    const originId = activeRequestTabId
    const draft = snapshotCurrentDraft()
    const savedSnapshot = JSON.stringify(restDraftFields(draft))
    let targetCollectionId = draft.requestId ? draft.collectionId : saveCollectionId
    let savedId = draft.requestId
    const payload = {
      name: targetName, method: draft.method, url: draft.url,
      headers: JSON.stringify(draft.headers), params: JSON.stringify(draft.params),
      bodyType: draft.bodyType, body: draft.body, authType: draft.authType,
      authConfig: JSON.stringify(buildAuthConfig()), preRequestScript: draft.preRequestScript,
      testScript: draft.testScript, settings: JSON.stringify(buildRequestSettings()),
    }
    try {
      if (!savedId && !targetCollectionId) {
        const collection = await invoke<Collection>('create_collection', { name: newCollectionName.trim(), parentId: null })
        collections = [...collections, collection]
        targetCollectionId = collection.id
        saveCollectionId = collection.id
        window.dispatchEvent(new CustomEvent('900api:collections-changed'))
      }
      if (savedId) {
        await invoke('update_request', { id: savedId, ...payload })
      } else {
        const req = await invoke<{ id: string }>('create_request', { collectionId: targetCollectionId, ...payload })
        savedId = req.id
      }
      if (activeRequestTabId === originId) persistActiveDraft()
      const index = requestTabs.findIndex((tab) => tab.tabId === originId)
      if (index !== -1) {
        const current = requestTabs[index]
        const unchanged = JSON.stringify(restDraftFields({ ...current, configTab: draft.configTab })) === savedSnapshot
        const name = current.name === draft.name ? targetName : current.name
        requestTabs[index] = { ...current, name, requestId: savedId, collectionId: targetCollectionId, dirty: unchanged ? false : current.dirty }
        requestTabs = requestTabs
        if (activeRequestTabId === originId) {
          saveName = name
          currentRequestId = savedId
          currentCollectionId = targetCollectionId
          if (unchanged) currentDirty = false
        }
      }
      saveNotices.delete(originId)
      if (showSaveDialog) saveDialog?.close()
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      if (draft.requestId && String(e) === `Not found: Request ${draft.requestId}`) {
        const index = requestTabs.findIndex((tab) => tab.tabId === originId)
        if (index >= 0) {
          requestTabs[index] = { ...requestTabs[index], requestId: null, collectionId: null, dirty: true }
          if (activeRequestTabId === originId) {
            currentRequestId = null
            currentCollectionId = null
            currentDirty = true
          }
          if (showSaveDialog) saveDialog?.close()
          saveNotices.set(originId, 'save.removedNotice')
        }
      } else {
        saveError = String(e)
        if (!showSaveDialog && activeRequestTabId === originId) error = String(e)
      }
    } finally {
      savingRequest = false
    }
  }

  function collectionChildren(parentId: string | null): Collection[] {
    return collections
      .filter((collection) => (collection.parent_id ?? null) === parentId)
      .sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0) || a.name.localeCompare(b.name))
  }

  function flattenCollectionOptions(parentId: string | null = null, depth = 0): { id: string; label: string }[] {
    const options: { id: string; label: string }[] = []
    for (const collection of collectionChildren(parentId)) {
      options.push({ id: collection.id, label: `${'  '.repeat(depth)}${collection.name}` })
      options.push(...flattenCollectionOptions(collection.id, depth + 1))
    }
    return options
  }

  let collectionOptions = $derived(flattenCollectionOptions())

  function openHistoryEntry(entry: HistoryEntry) {
    welcomeDismissed = true
    persistActiveDraft()
    let draft: RequestDraft | null = null
    try {
      const config = requestConfigFromUnknown(JSON.parse(entry.request_snapshot || '{}'))
      if (config) {
        draft = draftFromRequestConfig(config, `${config.method} ${shortUrl(config.url) || 'History request'}`, true)
      }
    } catch {
      draft = null
    }

    if (!draft) {
      draft = createBlankDraft()
      draft.method = asHttpMethod(entry.method)
      draft.url = entry.url
      draft.name = `${draft.method} ${shortUrl(entry.url)}`
      draft.dirty = true
    }
    requestTabs = [...requestTabs, draft]
    setActiveRequestTab(draft.tabId)
    applyDraft(draft)
  }

  let storageWarning = $state<string | null>(null)
  let initialRecoveryStored = true
  let recoveryWarningPending = false

  try {
    const raw = isPrivateSession() ? null : window.localStorage.getItem(REST_DRAFT_STORAGE_KEY)
    const restored = restoreRestDrafts(raw)
    if (raw !== null && restored.session) {
      const migrated = persistRestDraftSnapshot(window.localStorage, serializeRestDrafts(restored.session))
      if (!migrated.saved) {
        initialRecoveryStored = false
        recoveryWarningPending = true
        storageWarning = migrated.invalidated
        ? 'Draft recovery could not be stored. The old recovery copy was removed.'
        : 'Draft recovery could not be updated or removed. Old data may remain on this device.'
      }
    } else if (raw !== null) {
      try { window.localStorage.removeItem(REST_DRAFT_STORAGE_KEY) } catch {
        initialRecoveryStored = false
        recoveryWarningPending = true
        storageWarning = 'Old draft recovery data could not be removed from this device.'
      }
    }
    if (restored.invalid && !recoveryWarningPending) storageWarning = 'Some REST draft data could not be restored.'
    if (restored.session) {
      const { tabs, activeTabId } = restored.session
      const restoredTabs = tabs.map((draft) => ({ ...draft, ...emptyResponse }))
      requestTabs = restoredTabs
      setActiveRequestTab(activeTabId)
      welcomeDismissed = restored.session.welcomeDismissed
      applyDraft(restoredTabs.find((tab) => tab.tabId === activeTabId) ?? restoredTabs[0])
    }
  } catch {
    storageWarning = 'REST draft storage is unavailable.'
  }

  function serializeRequestTabs() {
    return serializeRestDrafts({
      tabs: requestTabs.map((tab) => tab.tabId === activeRequestTabId ? snapshotCurrentRequest() : tab),
      activeTabId: activeRequestTabId,
      welcomeDismissed,
    })
  }

  $effect(() => () => {
    invalidatePicker()
    for (const rows of uploads.values()) for (const row of rows) releaseUpload(row.token)
  })

  let previousDraftSnapshot = isPrivateSession() || !initialRecoveryStored ? '' : serializeRequestTabs()
  $effect.pre(() => {
    if (isPrivateSession()) return
    const snapshot = serializeRequestTabs()
    if (snapshot === previousDraftSnapshot) return
    try {
      const result = persistRestDraftSnapshot(window.localStorage, snapshot)
      if (result.saved) {
        previousDraftSnapshot = snapshot
        storageWarning = null
      } else {
        previousDraftSnapshot = ''
        storageWarning = result.invalidated
          ? 'Draft recovery could not be saved. The old recovery copy was removed. Save your changes to a collection before quitting.'
          : 'Draft recovery could not be saved or removed. An older copy may remain on this device.'
      }
    } catch {
      storageWarning = 'Draft recovery storage is unavailable. An older copy may remain on this device.'
    }
  })

  $effect(() => {
    void activeRequestTabId
    requestSelection.invalidate()
  })

  const unsubLoad = loadRequestStore.subscribe((data) => {
    if (data) loadFromStore(data)
  })
  const unsubEnv = activeEnvironmentStore.subscribe((env) => {
    activeEnvVars = env?.variables || []
  })

  $effect(() => {
    const whileEditing = <T>(run: (argument: T) => void) => (argument: T) => {
      if (!discardDialog.open) run(argument)
    }
    const newRequestHandler = whileEditing((event: Event) => {
      const detail = (event as CustomEvent<{ collectionId?: string }>).detail
      if (!showSaveDialog) {
        if (!welcomeDismissed && emptyCollections && requestTabs.length === 1 && activeRequestTabId === initialDraft.tabId && !snapshotCurrentDraft().dirty && !detail?.collectionId) void startFirstRequest()
        else { welcomeDismissed = true; newRequestTab(detail?.collectionId ?? null) }
      }
    })
    const localHandler = whileEditing(() => { if (!showSaveDialog) openLocalExample() })
    const sendHandler = whileEditing(() => { welcomeDismissed = true; sendRequest() })
    const saveHandler = whileEditing(() => { welcomeDismissed = true; saveOrPrompt() })
    const duplicateHandler = whileEditing(() => { if (!showSaveDialog) duplicateActiveTab() })
    const closeHandler = () => closeRequestTab()
    const historyHandler = whileEditing((event: Event) => { if (!showSaveDialog) openHistoryEntry((event as CustomEvent<HistoryEntry>).detail) })
    const importCurlHandler = whileEditing(() => openImportCurlDialog())
    const codeSnippetsHandler = whileEditing(() => openCodeDialog())

    window.addEventListener('900api:try-local-request', localHandler)
    window.addEventListener('900api:new-request', newRequestHandler)
    window.addEventListener('900api:send-request', sendHandler)
    window.addEventListener('900api:save-request', saveHandler)
    window.addEventListener('900api:duplicate-request-tab', duplicateHandler)
    window.addEventListener('900api:close-request-tab', closeHandler)
    window.addEventListener('900api:open-history', historyHandler)
    window.addEventListener('900api:import-curl', importCurlHandler)
    window.addEventListener('900api:open-code-snippets', codeSnippetsHandler)
    return () => {
      unsubLoad()
      unsubEnv()
      window.removeEventListener('900api:try-local-request', localHandler)
      window.removeEventListener('900api:new-request', newRequestHandler)
      window.removeEventListener('900api:send-request', sendHandler)
      window.removeEventListener('900api:save-request', saveHandler)
      window.removeEventListener('900api:duplicate-request-tab', duplicateHandler)
      window.removeEventListener('900api:close-request-tab', closeHandler)
      window.removeEventListener('900api:open-history', historyHandler)
      window.removeEventListener('900api:import-curl', importCurlHandler)
      window.removeEventListener('900api:open-code-snippets', codeSnippetsHandler)
    }
  })
</script>

{#if !$privateSessionStore && (authType !== 'none' || headers.some(row => isSensitiveCredentialKey(row.key)) || params.some(row => isSensitiveCredentialKey(row.key)))}
  <p class="border-b border-border bg-surface px-3 py-1 text-xs text-text-muted">Draft recovery clears recognized credential fields. Use variables or re-enter credentials after restarting.</p>
{/if}

{#if storageWarning}
  <p role="alert" class="border-b border-border bg-surface px-3 py-2 text-sm text-warning">{storageWarning}</p>
{/if}

<dialog
  bind:this={discardDialog}
  aria-labelledby="discard-request-title"
  aria-describedby="discard-request-description"
  onclose={() => { if (!discardDialog.open) pendingDiscard = null }}
  onkeydown={(event) => {
    if (event.metaKey || event.ctrlKey) {
      event.preventDefault()
      event.stopPropagation()
    }
  }}
  class="m-auto w-96 max-w-[calc(100%-2rem)] rounded-lg border border-border bg-bg p-6 text-text shadow-xl backdrop:bg-black/50"
>
  <h2 id="discard-request-title" class="text-lg font-semibold">{$t('rest.discardTitle')}</h2>
  <p id="discard-request-description" class="mt-2 text-sm text-text-muted">
    {$t('rest.discardDetail')} {pendingDiscard ? tabTitle(pendingDiscard) : ''}
  </p>
  <div class="mt-5 flex justify-end gap-2">
    <button class="rounded-md border border-border bg-surface px-4 py-2 text-sm" onclick={() => discardDialog.close()}>{$t('rest.keepEditing')}</button>
    <button class="rounded-md bg-error px-4 py-2 text-sm font-medium text-white" onclick={discardRequestTab}>{$t('rest.discard')}</button>
  </div>
</dialog>

{#if embedded && emptyCollections && !welcomeDismissed && requestTabs.length === 1 && activeRequestTabId === initialDraft.tabId && !snapshotCurrentDraft().dirty}
  <Welcome {onSettings} onOffline={openLocalExample} {onImport} onNew={startFirstRequest} />
{:else}
<div class="flex h-full min-h-0 flex-col {embedded ? '' : 'bg-bg'}">
  <datalist id="env-variable-suggestions">
    {#each envSuggestions as suggestion (suggestion)}
      <option value={suggestion}>{suggestion}</option>
    {/each}
  </datalist>

  <div class="flex h-10 items-center gap-1 overflow-x-auto border-b border-border bg-surface/40 px-2">
    {#each requestTabs as tab (tab.tabId)}
      <div class="group flex max-w-64 shrink-0 items-center rounded-md border border-border bg-surface text-sm {tab.tabId === activeRequestTabId ? 'border-accent' : ''}">
        <button class="flex min-w-0 items-center gap-2 px-2 py-1.5" onclick={() => switchRequestTab(tab.tabId)}>
          <span class="text-xs font-semibold {methodColors[tabMethod(tab)]}">{tabMethod(tab)}</span>
          <span class="truncate">{tabTitle(tab)}</span>
          {#if tabDirty(tab)}
            <span class="text-accent">*</span>
          {/if}
        </button>
        <button class="rounded p-1 text-text-muted hover:bg-surface-hover hover:text-text" onclick={() => closeRequestTab(tab.tabId)} aria-label={$t('rest.closeTab')} title={$t('rest.closeTab')}>
          <X class="h-3.5 w-3.5" />
        </button>
      </div>
    {/each}
    <button class="rounded p-1.5 text-text-muted hover:bg-surface-hover hover:text-text" title={$t('rest.newRequest')} aria-label={$t('rest.newRequest')} onclick={() => newRequestTab()}>
      <Plus class="h-4 w-4" />
    </button>
  </div>

  <div class="flex flex-wrap items-center gap-2 border-b border-border p-3">
    <select
      class="min-h-9 rounded-md border border-border bg-surface px-3 py-2 text-sm font-medium {methodColors[method]}" aria-label={$t('rest.method')}
      bind:value={method}
      onchange={markDirty}
    >
      {#each methods as m (m)}
        <option value={m}>{m}</option>
      {/each}
    </select>
    <input
      type="text"
      class="min-w-40 flex-1 rounded-md border border-border bg-surface px-3 py-2 text-xs lg:text-sm font-mono outline-none focus:border-accent"
      placeholder="https://api.example.com/endpoint" aria-label="URL"
      bind:this={requestUrlInput}
      bind:value={url}
      list="env-variable-suggestions"
      oninput={markDirty}
      onkeydown={(e) => e.key === 'Enter' && !e.ctrlKey && !e.metaKey && sendRequest()}
    />
    <button
      class="flex items-center gap-2 rounded-md border px-4 py-2 text-sm font-medium transition-colors disabled:opacity-50 {loading ? 'border-border bg-surface hover:bg-surface-hover' : 'border-transparent bg-accent text-white hover:bg-accent-hover'}"
      bind:this={sendButton}
      onclick={() => loading ? cancelAttempt(activeRequestTabId) : sendRequest()}
      disabled={!loading && (!url.trim() || pendingPicker?.tabId === activeRequestTabId)}
    >
      {#if loading}
        <LoaderCircle class="h-4 w-4 animate-spin" />
        {$t('common.cancel')}
      {:else}
        <Send class="h-4 w-4" />
        {$t('common.send')}
      {/if}
    </button>
    <button
      class="flex items-center gap-2 rounded-md border border-border bg-surface px-3 py-2 text-sm font-medium text-text-muted transition-colors hover:text-text"
      onclick={saveOrPrompt}
      title={$t('save.toCollection')}
    >
      <Save class="h-4 w-4" />
      {$t('common.save')}
    </button>
  </div>

  <div class="flex flex-wrap items-center gap-2 border-b border-border px-3 py-1">
    <span class="text-xs text-text-muted">{$t('save.name')}</span>
    <input
      type="text"
      class="min-w-0 w-36 rounded-md border border-border bg-surface px-3 py-2 text-sm font-medium outline-none focus:border-accent"
      bind:value={saveName}
      oninput={markDirty}
      aria-label={$t('save.requestName')}
      placeholder={$t('save.requestName')}
    />
    {#if url === '900api://local-example/hello' && !response}<span class="text-xs text-text-muted">{$t('welcome.sendHint')}</span>{/if}
    <div class="ml-auto flex flex-wrap items-center">
      <button class="flex items-center gap-1 px-2 py-2 text-xs text-text-muted hover:text-text" onclick={openImportCurlDialog} title={$t('menu.importCurl')}>
        <Upload class="h-3.5 w-3.5" />
        {$t('rest.import')}
      </button>
      <button class="flex items-center gap-1 px-2 py-2 text-xs text-text-muted hover:text-text" onclick={openCodeDialog} title={$t('menu.codeSnippet')}>
        <Code2 class="h-3.5 w-3.5" />
        {$t('rest.code')}
      </button>
      <button class="flex items-center gap-1 px-2 py-2 text-xs text-text-muted hover:text-text" onclick={copyCurl} title={$t('rest.copyCurl')}>
        <FileCode2 class="h-3.5 w-3.5" />
        cURL
      </button>
    </div>
  </div>

  {#if saveNotices.get(activeRequestTabId)}
    <div role="alert" class="px-4 py-2 text-sm text-warning">{$t(saveNotices.get(activeRequestTabId) ?? '')}</div>
  {/if}
  {#if uploadMessage}<div role="alert" class="px-4 py-2 text-sm text-warning">{uploadMessage}</div>{/if}
  {#if curlError}<div role="alert" class="px-4 py-2 text-xs text-warning">{curlError}</div>{/if}

  <div class="flex shrink-0 overflow-x-auto border-b border-border">
    {#each configTabs as tab (tab)}
      <button
        class="px-4 py-2 text-sm transition-colors {configTab === tab ? 'border-b-2 border-accent text-text' : 'text-text-muted hover:text-text'}"
        aria-label={$t(`rest.${tab}`)}
        onclick={() => (configTab = tab as typeof configTab)}
      >
        {$t(`rest.${tab}`)}
        {#if tab === 'params' && params.filter((p) => p.key.trim()).length > 0}
          <span class="ml-1 rounded bg-surface-hover px-1.5 text-xs">{params.filter((p) => p.key.trim()).length}</span>
        {/if}
        {#if tab === 'headers' && headers.filter((h) => h.key.trim()).length > 0}
          <span class="ml-1 rounded bg-surface-hover px-1.5 text-xs">{headers.filter((h) => h.key.trim()).length}</span>
        {/if}
        {#if tab === 'auth' && authType !== 'none'}
          <span class="ml-1 rounded bg-surface-hover px-1.5 text-xs">{authType}</span>
        {/if}
        {#if tab === 'scripts' && (preRequestScript.trim() || testScript.trim())}
          <span class="ml-1 rounded bg-surface-hover px-1.5 text-xs">{$t('rest.on')}</span>
        {/if}
        {#if tab === 'settings' && (settingsUseCookieJar || !settingsFollowRedirects || !settingsVerifySsl || settingsProxyUrl.trim() || settingsTimeoutMs !== 120000)}
          <span class="ml-1 rounded bg-surface-hover px-1.5 text-xs">{$t('rest.custom')}</span>
        {/if}
      </button>
    {/each}

  </div>

  {#if envSuggestions.length > 0}
    <div class="flex flex-wrap items-center gap-1 border-b border-border px-3 py-2">
      {#each envSuggestions.slice(0, 8) as suggestion (suggestion)}
        <button class="rounded border border-border bg-surface px-2 py-1 font-mono text-xs text-text-muted hover:bg-surface-hover hover:text-text" onclick={() => navigator.clipboard.writeText(suggestion).catch((e) => console.error('[900api] clipboard write failed:', e))}>
          {suggestion}
        </button>
      {/each}
    </div>
  {/if}

  <div class="flex min-h-0 flex-1 flex-col">
    <div class="min-h-20 flex-1 overflow-y-auto p-3">
      {#if configTab === 'params'}
        <div class="space-y-2">
          {#each params as param, i (i)}
            <div class="flex items-center gap-2">
              <input type="checkbox" bind:checked={param.enabled} class="accent-accent" onchange={markDirty} />
              <input
                type="text"
                class="flex-1 rounded border border-border bg-surface px-2 py-1.5 text-sm font-mono outline-none focus:border-accent"
                placeholder={$t('rest.key')}
                bind:value={param.key}
                oninput={markDirty}
              />
              <input
                type="text"
                class="flex-1 rounded border border-border bg-surface px-2 py-1.5 text-sm font-mono outline-none focus:border-accent"
                placeholder={$t('rest.value')}
                bind:value={param.value}
                list="env-variable-suggestions"
                oninput={markDirty}
              />
              <button class="text-text-muted hover:text-error" aria-label={$t('rest.removeParam')} onclick={() => removeParam(i)}>x</button>
            </div>
          {/each}
          <button class="text-sm text-accent hover:text-accent-hover" onclick={addParam}>{$t('rest.addParam')}</button>
        </div>
      {:else if configTab === 'headers'}
        <div class="space-y-2">
          {#each headers as header, i (i)}
            <div class="flex items-center gap-2">
              <input type="checkbox" bind:checked={header.enabled} class="accent-accent" onchange={markDirty} />
              <input
                type="text"
                class="flex-1 rounded border border-border bg-surface px-2 py-1.5 text-sm font-mono outline-none focus:border-accent"
                placeholder={$t('rest.headerName')}
                bind:value={header.key}
                oninput={markDirty}
              />
              <input
                type="text"
                class="flex-1 rounded border border-border bg-surface px-2 py-1.5 text-sm font-mono outline-none focus:border-accent"
                placeholder={$t('rest.value')}
                bind:value={header.value}
                list="env-variable-suggestions"
                oninput={markDirty}
              />
              <button class="text-text-muted hover:text-error" aria-label={$t('rest.removeHeader')} onclick={() => removeHeader(i)}>x</button>
            </div>
          {/each}
          <button class="text-sm text-accent hover:text-accent-hover" onclick={addHeader}>{$t('rest.addHeader')}</button>
        </div>
      {:else if configTab === 'body'}
        <div class="space-y-3">
          {#if pendingPicker?.tabId === activeRequestTabId}
            <p role="status" class="text-xs text-text-muted">{$t('rest.waitingFile')}</p>
          {/if}
          <div class="flex flex-wrap gap-2">
            {#each bodyTypes as bt (bt)}
              <button
                class="rounded px-3 py-1 text-xs transition-colors {bodyType === bt ? 'bg-accent text-white' : 'bg-surface text-text-muted hover:text-text'}"
                aria-pressed={bodyType === bt}
                disabled={loading && activeUploads.length > 0}
                onclick={() => selectBodyType(bt)}
              >
                {bt === 'x_www_form_urlencoded' ? 'x-www-form-urlencoded' : bt === 'form_data' ? 'form-data' : bt}
              </button>
            {/each}
          </div>
          {#if bodyType === 'form_data' || bodyType === 'x_www_form_urlencoded'}
            <div class="space-y-2">
              {#each bodyFields as field, i (i)}
                <div class="flex items-center gap-2">
                  <input type="checkbox" bind:checked={field.enabled} class="accent-accent" onchange={syncBodyFields} />
                  <input
                    type="text"
                    class="flex-1 rounded border border-border bg-surface px-2 py-1.5 text-sm font-mono outline-none focus:border-accent"
                    placeholder={$t('rest.fieldName')}
                    bind:value={field.key}
                    oninput={syncBodyFields}
                  />
                  <input
                    type="text"
                    class="flex-1 rounded border border-border bg-surface px-2 py-1.5 text-sm font-mono outline-none focus:border-accent"
                    placeholder={$t('rest.value')}
                    bind:value={field.value}
                    list="env-variable-suggestions"
                    oninput={syncBodyFields}
                  />
                  <button class="text-text-muted hover:text-error" aria-label={$t('rest.removeField')} title={$t('rest.removeField')} onclick={() => removeBodyField(i)}>x</button>
                </div>
              {/each}
              <button class="text-sm text-accent hover:text-accent-hover" onclick={addBodyField}>{$t('rest.addField')}</button>
            </div>
          {:else if bodyType !== 'none' && bodyType !== 'binary'}
            <textarea
              class="h-64 w-full rounded border border-border bg-surface p-3 font-mono text-sm outline-none focus:border-accent"
              placeholder={bodyType === 'json' ? '{\n  "key": "value"\n}' : $t('rest.bodyPlaceholder')}
              bind:value={body}
              oninput={markDirty}
            ></textarea>
          {/if}
          {#if bodyType === 'form_data' || bodyType === 'binary'}
            <div class="space-y-2">
              {#each activeUploads as file (file.id)}
                <div class="flex flex-wrap items-center gap-2 rounded border border-border p-2 text-sm">
                  {#if bodyType === 'form_data'}
                    <input class="min-w-32 flex-1 rounded border border-border bg-surface px-2 py-1" aria-label={$t('rest.fileField')} placeholder={$t('rest.fileField')} value={file.field} oninput={(event) => renameFileField(file.id, event.currentTarget.value)} />
                  {/if}
                  <span class="min-w-0 flex-1 truncate" title={file.name}>{file.name ? `${file.name} (${formatSize(file.size ?? 0)})` : $t('rest.reattachNeeded')}</span>
                  <button class="text-accent disabled:opacity-50" disabled={loading} onclick={() => pickUpload(file.id)}>{file.token ? $t('rest.replace') : $t('rest.reattach')}</button>
                  <button class="text-error disabled:opacity-50" disabled={loading} onclick={() => removeUpload(file.id)}>{$t('rest.remove')}</button>
                </div>
              {/each}
              {#if activeUploads.length < (bodyType === 'binary' ? 1 : 8)}
                <button class="rounded border border-border bg-surface px-2 py-1 text-xs text-accent hover:bg-surface-hover disabled:opacity-50" disabled={loading} onclick={() => pickUpload()}>{$t('rest.addFile')}</button>
              {/if}
              <p class="text-xs text-text-muted">{bodyType === 'binary' ? $t('rest.binaryHelp') : $t('rest.formHelp')}</p>
            </div>
          {/if}
        </div>
      {:else if configTab === 'auth'}
        <div class="space-y-3">
          <div class="flex flex-wrap gap-2">
            {#each authTypes as at (at)}
              <button
                class="rounded px-3 py-1 text-xs transition-colors {authType === at ? 'bg-accent text-white' : 'bg-surface text-text-muted hover:text-text'}"
                onclick={() => { authType = at as AuthType; markDirty() }}
              >
                {at === 'api_key' ? 'API Key' : at === 'o_auth2' ? 'OAuth 2.0' : at === 'o_auth1' ? 'OAuth 1.0a' : at === 'aws_sig_v4' ? 'AWS Sig v4' : at.charAt(0).toUpperCase() + at.slice(1)}
              </button>
            {/each}
          </div>
          {#if authType === 'basic'}
            <div class="space-y-2">
              <input type="text" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" placeholder="Username" bind:value={authUsername} list="env-variable-suggestions" oninput={markDirty} />
              <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" placeholder="Password" bind:value={authPassword} list="env-variable-suggestions" oninput={markDirty} />
            </div>
          {:else if authType === 'bearer'}
            <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Token" bind:value={authToken} list="env-variable-suggestions" oninput={markDirty} />
          {:else if authType === 'api_key'}
            <div class="space-y-2">
              <div class="flex gap-2">
                <input type="text" class="flex-1 rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" placeholder="Key name" bind:value={authKeyName} oninput={markDirty} />
                <select class="rounded border border-border bg-surface px-3 py-2 text-sm" bind:value={authKeyIn} onchange={markDirty}>
                  {#if authKeyIn !== 'header' && authKeyIn !== 'query'}
                    <option value={authKeyIn} disabled>Choose location</option>
                  {/if}
                  <option value="header">Header</option>
                  <option value="query">Query Param</option>
                </select>
              </div>
              {#if authKeyIn !== 'header' && authKeyIn !== 'query'}
                <p role="alert" class="text-xs text-error">Choose Header or Query Param before sending, saving, or generating code.</p>
              {/if}
              <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="API Key value" bind:value={authApiKey} list="env-variable-suggestions" oninput={markDirty} />
            </div>
          {:else if authType === 'o_auth2'}
            <div class="space-y-2">
              <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Access Token" bind:value={oauth2AccessToken} list="env-variable-suggestions" oninput={markDirty} />
              <div class="flex gap-2">
                <select class="rounded border border-border bg-surface px-3 py-2 text-sm" bind:value={oauth2TokenType} onchange={markDirty}>
                  <option value="Bearer">Bearer</option>
                  <option value="token">Token</option>
                </select>
                <input type="password" class="flex-1 rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Refresh Token" bind:value={oauth2RefreshToken} list="env-variable-suggestions" oninput={markDirty} />
              </div>
            </div>
          {:else if authType === 'o_auth1'}
            <div class="space-y-2">
              <input type="text" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Consumer Key" bind:value={oauth1ConsumerKey} oninput={markDirty} />
              <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Consumer Secret" bind:value={oauth1ConsumerSecret} list="env-variable-suggestions" oninput={markDirty} />
              <input type="text" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Token" bind:value={oauth1Token} list="env-variable-suggestions" oninput={markDirty} />
              <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Token Secret" bind:value={oauth1TokenSecret} list="env-variable-suggestions" oninput={markDirty} />
            </div>
          {:else if authType === 'aws_sig_v4'}
            <div class="space-y-2">
              <input type="text" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Access Key ID" bind:value={awsAccessKeyId} list="env-variable-suggestions" oninput={markDirty} />
              <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Secret Access Key" bind:value={awsSecretAccessKey} list="env-variable-suggestions" oninput={markDirty} />
              <div class="flex gap-2">
                <input type="text" class="flex-1 rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Region" bind:value={awsRegion} oninput={markDirty} />
                <input type="text" class="flex-1 rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Service" bind:value={awsService} oninput={markDirty} />
              </div>
            </div>
          {:else if authType === 'hawk'}
            <div class="space-y-2">
              <input type="text" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Hawk ID" bind:value={hawkId} oninput={markDirty} />
              <input type="password" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm font-mono outline-none focus:border-accent" placeholder="Hawk Key" bind:value={hawkKey} list="env-variable-suggestions" oninput={markDirty} />
              <select class="w-full rounded border border-border bg-surface px-3 py-2 text-sm" bind:value={hawkAlgorithm} onchange={markDirty}>
                <option value="sha256">SHA-256</option>
                <option value="sha1">SHA-1</option>
              </select>
            </div>
          {/if}
        </div>
      {:else if configTab === 'scripts'}
        <div class="grid gap-4 lg:grid-cols-2">
          <label class="space-y-2">
            <span class="text-xs font-medium uppercase text-text-muted">Pre-request script</span>
            <textarea
              class="h-64 w-full rounded border border-border bg-surface p-3 font-mono text-sm outline-none focus:border-accent"
              placeholder={preRequestScriptPlaceholder}
              bind:value={preRequestScript}
              oninput={markDirty}
            ></textarea>
          </label>
          <label class="space-y-2">
            <span class="text-xs font-medium uppercase text-text-muted">Test script</span>
            <textarea
              class="h-64 w-full rounded border border-border bg-surface p-3 font-mono text-sm outline-none focus:border-accent"
              placeholder={testScriptPlaceholder}
              bind:value={testScript}
              oninput={markDirty}
            ></textarea>
          </label>
          <p class="lg:col-span-2 text-xs text-text-muted">
            Scripts run through the Rust scripting sandbox before and after REST sends. They are saved with the request and are not evaluated by browser JavaScript.
          </p>
        </div>
      {:else if configTab === 'settings'}
        <div class="grid gap-4 lg:grid-cols-2">
          <div class="rounded border border-border bg-surface p-3">
            <h3 class="mb-3 text-sm font-medium">Network</h3>
            <div class="grid gap-3 sm:grid-cols-2">
              <label class="space-y-1 text-xs text-text-muted">
                <span>Request timeout (ms)</span>
                <input
                  type="number"
                  min="1"
                  max="600000"
                  step="1000"
                  class="w-full rounded border border-border bg-bg px-3 py-2 text-sm font-mono text-text outline-none focus:border-accent"
                  bind:value={settingsTimeoutMs}
                  oninput={markDirty}
                />
              </label>
              <label class="space-y-1 text-xs text-text-muted">
                <span>Connect timeout (ms)</span>
                <input
                  type="number"
                  min="1"
                  max={settingsTimeoutMs}
                  step="1000"
                  class="w-full rounded border border-border bg-bg px-3 py-2 text-sm font-mono text-text outline-none focus:border-accent"
                  bind:value={settingsConnectTimeoutMs}
                  oninput={markDirty}
                />
              </label>
            </div>
            <label class="mt-3 block space-y-1 text-xs text-text-muted">
              <span>Proxy URL</span>
              <input
                type="text"
                class="w-full rounded border border-border bg-bg px-3 py-2 text-sm font-mono text-text outline-none focus:border-accent"
                placeholder="http://127.0.0.1:8080"
                bind:value={settingsProxyUrl}
                oninput={markDirty}
              />
            </label>
          </div>

          <div class="rounded border border-border bg-surface p-3">
            <h3 class="mb-3 text-sm font-medium">Runtime</h3>
            <div class="space-y-3">
              <label class="flex items-center justify-between gap-4 rounded border border-border bg-bg px-3 py-2">
                <span class="text-sm">Follow redirects</span>
                <input type="checkbox" class="accent-accent" bind:checked={settingsFollowRedirects} onchange={markDirty} />
              </label>
              <label class="flex items-center justify-between gap-4 rounded border border-border bg-bg px-3 py-2">
                <span class="text-sm">Verify SSL certificates</span>
                <input type="checkbox" class="accent-accent" bind:checked={settingsVerifySsl} onchange={markDirty} />
              </label>
              <label class="flex items-center justify-between gap-4 rounded border border-border bg-bg px-3 py-2">
                <span class="text-sm">Use local cookie jar {#if $privateSessionStore}<span class="text-text-muted">(bypassed in shared-computer mode)</span>{/if}</span>
                <input type="checkbox" class="accent-accent" checked={settingsUseCookieJar && !$privateSessionStore} disabled={$privateSessionStore} onchange={(event) => { settingsUseCookieJar = event.currentTarget.checked; markDirty() }} />
              </label>
            </div>
          </div>
        </div>
      {/if}
    </div>

    {#if error}
      <div class="border-t border-border bg-error/10 p-3 text-sm text-error">{error}</div>
    {/if}
    {#if response}
      <div class="border-t border-border bg-bg">
        <div class="flex flex-wrap items-center gap-2 border-b border-border px-4 py-2 text-sm">
          <span class="font-semibold {response.status < 300 ? 'text-success' : response.status < 400 ? 'text-warning' : 'text-error'}">
            {response.status} {response.status_text}
          </span>
          <span class="text-text-muted">{response.time_ms} ms</span>
          <span class="text-text-muted">{formatSize(response.size_bytes)}</span>
          {#if contentTypeHeader()}
            <span class="max-w-72 truncate rounded border border-border bg-surface px-2 py-1 font-mono text-xs text-text-muted">{contentTypeHeader()}</span>
          {/if}
          <div class="ml-auto flex flex-wrap items-center gap-1">
            <button class="flex items-center gap-1 rounded px-2 py-1.5 text-xs text-text-muted transition-colors hover:bg-surface-hover hover:text-text" onclick={copyResponse} aria-label={$t('rest.copy')} title={$t('rest.copyRaw')}>
              <Copy class="h-3.5 w-3.5" />
              {$t('rest.copy')}
            </button>
            <button class="flex items-center gap-1 rounded px-2 py-1.5 text-xs text-text-muted transition-colors hover:bg-surface-hover hover:text-text" onclick={downloadResponse} aria-label={$t('rest.export')} title={$t('rest.exportResponse')}>
              <Download class="h-3.5 w-3.5" />
              {$t('rest.export')}
            </button>
            <button class="flex items-center gap-1 rounded px-2 py-1.5 text-xs text-text-muted transition-colors hover:bg-surface-hover hover:text-text" onclick={openSaveExampleDialog} aria-label={$t('rest.example')} title={$t('rest.saveExample')}>
              <ListChecks class="h-3.5 w-3.5" />
              {$t('rest.example')}
            </button>
          </div>
        </div>
        {#if responseActionMessage}
          <div class="border-b border-border bg-surface px-4 py-2 text-xs {[ $t('rest.copied'), $t('rest.exported'), $t('rest.exampleSaved') ].includes(responseActionMessage) ? 'text-success' : 'text-warning'}">{responseActionMessage}</div>
        {/if}
        {#if scriptExecutionMessage}
          <div class="border-b border-border bg-success/10 px-4 py-2 text-xs text-success">{scriptExecutionMessage}</div>
        {/if}
        <div class="flex overflow-x-auto border-b border-border px-3">
          {#each responseTabs as tab (tab)}
            <button
              class="px-4 py-2 text-sm transition-colors {responseTab === tab ? 'border-b-2 border-accent text-text' : 'text-text-muted hover:text-text'}"
              aria-label={$t(tab === 'headers' ? 'rest.responseHeaders' : `rest.${tab}`)}
              onclick={() => showResponseTab(tab)}
            >
              {$t(tab === 'headers' ? 'rest.responseHeaders' : `rest.${tab}`)}
              {#if tab === 'examples' && responseExamples.length > 0}
                <span class="ml-1 rounded bg-surface-hover px-1.5 text-xs">{responseExamples.length}</span>
              {/if}
              {#if tab === 'compare' && responseExamples.length > 0}
                <span class="ml-1 rounded bg-surface-hover px-1.5 text-xs">{responseExamples.length}</span>
              {/if}
            </button>
          {/each}
        </div>
      </div>
      <div class="min-h-40 flex-1 overflow-auto border-t border-border bg-surface p-3">
        {#if responseTab === 'body'}
          <div class="mb-3 flex flex-wrap items-center gap-2">
            <div class="flex rounded border border-border bg-bg p-0.5">
              {#each responseBodyModes as mode (mode)}
                <button
                  class="flex items-center gap-1 rounded px-2 py-1 text-xs transition-colors {responseBodyMode === mode ? 'bg-surface-hover text-text' : 'text-text-muted hover:text-text'}"
                  aria-label={$t(`rest.${mode}`)}
                  onclick={() => { responseBodyMode = mode; persistActiveDraft() }}
                  disabled={mode === 'preview' && !responseCanPreview()}
                  title={mode === 'preview' && !responseCanPreview() ? $t('rest.previewHelp') : $t(`rest.${mode}`)}
                >
                  {#if mode === 'preview'}
                    <Eye class="h-3.5 w-3.5" />
                  {:else}
                    <FileText class="h-3.5 w-3.5" />
                  {/if}
                  {$t(`rest.${mode}`)}
                </button>
              {/each}
            </div>
            {#if responseBodyMode !== 'preview'}
              <div class="ml-auto flex min-w-72 flex-1 items-center gap-2">
                <Search class="h-4 w-4 text-text-muted" />
                <input
                  class="min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1.5 text-sm outline-none focus:border-accent"
                  aria-label={$t('rest.searchResponse')}
                  placeholder={$t('rest.searchResponse')}
                  bind:value={responseSearch}
                />
                <span class="min-w-20 text-right text-xs text-text-muted">{$t('rest.matches', { count: responseMatchCount() })}</span>
              </div>
            {/if}
          </div>
          {#if responseBodyMode === 'preview' && responseCanPreview()}
            <iframe class="h-64 w-full rounded border border-border bg-white" title={$t('rest.preview')} sandbox="" srcdoc={response.body}></iframe>
          {:else}
            <pre class="whitespace-pre-wrap font-mono text-sm">{#each responseBodyParts() as part, index (index)}<span class={part.match ? 'rounded bg-warning/30 text-warning' : ''}>{part.text}</span>{/each}</pre>
          {/if}
        {:else if responseTab === 'headers'}
          <div class="space-y-1">
            {#each Object.entries(response.headers) as [key, value] (key)}
              <div class="flex gap-2 text-sm">
                <span class="font-medium text-text-muted">{key}:</span>
                <span class="font-mono">{value}</span>
              </div>
            {/each}
          </div>
        {:else if responseTab === 'examples'}
          <div class="space-y-3">
            {#if !currentRequestId}
              <p class="rounded border border-border bg-bg p-3 text-sm text-text-muted">{$t('rest.saveBeforeExamples')}</p>
            {:else if responseExamplesLoading}
              <div class="flex items-center gap-2 text-sm text-text-muted">
                <LoaderCircle class="h-4 w-4 animate-spin" />
                Loading examples
              </div>
            {:else}
              <div class="flex items-center justify-between gap-3">
                <div class="text-sm text-text-muted">{$t('rest.savedExamples', { count: responseExamples.length })}</div>
                <button class="rounded border border-border bg-bg px-3 py-1.5 text-xs text-text-muted hover:text-text" onclick={loadResponseExamples}>{$t('common.refresh')}</button>
              </div>
              {#if responseExamplesError}
                <p class="rounded border border-error/30 bg-error/10 p-2 text-sm text-error">{responseExamplesError}</p>
              {/if}
              {#if responseExamples.length === 0}
                <p class="rounded border border-border bg-bg p-3 text-sm text-text-muted">{$t('rest.emptyExamples')}</p>
              {:else}
                <div class="grid gap-2">
                  {#each responseExamples as example (example.id)}
                    <div class="rounded border border-border bg-bg p-3">
                      <div class="flex items-start gap-3">
                        <div class="min-w-0 flex-1">
                          <div class="flex flex-wrap items-center gap-2">
                            <span class="font-medium">{example.name}</span>
                            <span class="{example.status < 300 ? 'text-success' : example.status < 400 ? 'text-warning' : 'text-error'}">{example.status} {example.status_text}</span>
                            <span class="text-xs text-text-muted">{example.time_ms} ms · {formatSize(example.size_bytes)}</span>
                          </div>
                          <div class="mt-1 text-xs text-text-muted">{exampleSummary(example)}</div>
                        </div>
                        <button class="rounded px-2 py-1 text-xs text-text-muted hover:bg-surface-hover hover:text-text" onclick={() => loadExampleAsResponse(example)}>{$t('rest.load')}</button>
                        <button class="rounded p-1.5 text-text-muted hover:bg-surface-hover hover:text-error" onclick={() => deleteResponseExample(example.id)} title={$t('rest.deleteExample')}>
                          <Trash2 class="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </div>
                  {/each}
                </div>
              {/if}
            {/if}
          </div>
        {:else}
          <div class="space-y-3">
            {#if !currentRequestId}
              <p class="rounded border border-border bg-bg p-3 text-sm text-text-muted">{$t('rest.saveBeforeCompare')}</p>
            {:else if responseExamplesLoading}
              <div class="flex items-center gap-2 text-sm text-text-muted">
                <LoaderCircle class="h-4 w-4 animate-spin" />
                Loading examples
              </div>
            {:else if responseExamples.length === 0}
              <p class="rounded border border-border bg-bg p-3 text-sm text-text-muted">{$t('rest.emptyCompare')}</p>
            {:else}
              {@const compareExample = selectedCompareExample()}
              {#if compareExample}
              {@const summary = compareSummary(compareExample)}
              {@const headerRows = compareHeaderRows(compareExample)}
              {@const bodyRows = compareBodyRows(compareExample)}
              <div class="flex flex-wrap items-center gap-2">
                <label class="flex min-w-72 flex-1 items-center gap-2 text-sm text-text-muted">
                  <span>{$t('rest.expected')}</span>
                  <select class="min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1.5 text-sm text-text outline-none focus:border-accent" bind:value={responseCompareExampleId} onchange={persistActiveDraft}>
                    {#each responseExamples as example (example.id)}
                      <option value={example.id}>{example.name} · {example.status} {example.status_text}</option>
                    {/each}
                  </select>
                </label>
                <button class="rounded border border-border bg-bg px-3 py-1.5 text-xs text-text-muted hover:text-text" onclick={loadResponseExamples}>{$t('common.refresh')}</button>
              </div>

              <div class="grid gap-2 md:grid-cols-4">
                <div class="rounded border border-border bg-bg p-3">
                  <div class="text-xs text-text-muted">{$t('request.status')}</div>
                  <div class="mt-1 text-sm font-medium {summary.statusMatches ? 'text-success' : 'text-error'}">
                    {summary.statusMatches ? $t('rest.matchesLabel') : `${$t('rest.expected')}: ${compareExample.status}, ${$t('rest.current')}: ${response.status}`}
                  </div>
                </div>
                <div class="rounded border border-border bg-bg p-3">
                  <div class="text-xs text-text-muted">{$t('request.body')}</div>
                  <div class="mt-1 text-sm font-medium {summary.bodyMatches ? 'text-success' : 'text-warning'}">
                    {summary.bodyMatches ? $t('rest.matchesLabel') : `${$t('rest.changedLines', { count: summary.bodyDiffs })}${summary.bodyDiffs >= 200 ? '+' : ''}`}
                  </div>
                </div>
                <div class="rounded border border-border bg-bg p-3">
                  <div class="text-xs text-text-muted">{$t('request.headers')}</div>
                  <div class="mt-1 text-sm font-medium {summary.headerDiffs === 0 ? 'text-success' : 'text-warning'}">
                    {summary.headerDiffs === 0 ? $t('rest.matchesLabel') : $t('rest.differences', { count: summary.headerDiffs })}
                  </div>
                </div>
                <div class="rounded border border-border bg-bg p-3">
                  <div class="text-xs text-text-muted">{$t('request.size')}</div>
                  <div class="mt-1 text-sm font-medium {summary.sizeDelta === 0 ? 'text-success' : 'text-text'}">
                    {summary.sizeDelta === 0 ? $t('rest.sameSize') : `${summary.sizeDelta > 0 ? '+' : '-'}${formatSize(Math.abs(summary.sizeDelta))}`}
                  </div>
                </div>
              </div>

              {#if headerRows.length > 0}
                <div class="rounded border border-border bg-bg">
                  <div class="border-b border-border px-3 py-2 text-sm font-medium">{$t('rest.headerDiff')}</div>
                  <div class="divide-y divide-border">
                    {#each headerRows as row (`${row.kind}:${row.key}`)}
                      <div class="grid gap-2 px-3 py-2 text-xs md:grid-cols-[10rem_minmax(0,1fr)_minmax(0,1fr)]">
                        <span class="font-mono text-text-muted">{row.key}</span>
                        <span class="min-w-0 break-all font-mono text-error">{row.expected || $t('rest.missingExpected')}</span>
                        <span class="min-w-0 break-all font-mono text-success">{row.actual || $t('rest.missingCurrent')}</span>
                      </div>
                    {/each}
                  </div>
                </div>
              {/if}

              <div class="rounded border border-border bg-bg">
                <div class="border-b border-border px-3 py-2 text-sm font-medium">{$t('rest.bodyDiff')}</div>
                {#if bodyRows.length === 0}
                  <p class="p-3 text-sm text-success">{$t('rest.bodyMatches')}</p>
                {:else}
                  <div class="divide-y divide-border">
                    {#each bodyRows as row (`${row.line}:${row.kind}`)}
                      <div class="grid gap-2 px-3 py-2 text-xs md:grid-cols-[4rem_minmax(0,1fr)_minmax(0,1fr)]">
                        <span class="font-mono text-text-muted">L{row.line}</span>
                        <pre class="min-w-0 whitespace-pre-wrap break-words rounded bg-error/10 p-2 font-mono text-error">{row.expected || $t('rest.missingExpected')}</pre>
                        <pre class="min-w-0 whitespace-pre-wrap break-words rounded bg-success/10 p-2 font-mono text-success">{row.actual || $t('rest.missingCurrent')}</pre>
                      </div>
                    {/each}
                  </div>
                  {#if bodyRows.length >= 200}
                    <p class="border-t border-border px-3 py-2 text-xs text-text-muted">{$t('rest.firstLines')}</p>
                  {/if}
                {/if}
              </div>
            {/if}
            {/if}
          </div>
        {/if}
      </div>
    {:else}
      <div class="border-t border-border p-4 text-sm text-text-muted">{$t('rest.emptyResponse')}</div>
    {/if}
  </div>
</div>

{/if}

{#if showSaveDialog}
  <dialog bind:this={saveDialog} class="m-auto max-h-[90vh] w-[min(24rem,calc(100vw-2rem))] overflow-y-auto rounded-lg border border-border bg-bg p-6 text-text shadow-xl backdrop:bg-black/50" aria-labelledby="save-request-title" onclick={(event) => {
    if (event.target !== saveDialog || savingRequest || !saveDialog) return
    const bounds = saveDialog.getBoundingClientRect()
    if (event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom) saveDialog.close()
  }} onkeydown={(event) => {
    if ((event.metaKey || event.ctrlKey) && ['enter', 'k', 's', 'w', 'n'].includes(event.key.toLowerCase())) {
      event.preventDefault()
      event.stopPropagation()
    }
  }} oncancel={(event) => { if (savingRequest) event.preventDefault() }} onclose={() => { showSaveDialog = false }}>
    <h3 id="save-request-title" class="mb-4 text-lg font-medium">{$t(currentRequestId ? 'save.updateTitle' : 'save.title')}</h3>
    <form onsubmit={(event) => { event.preventDefault(); saveRequest() }}>
      <fieldset class="space-y-3" disabled={savingRequest}>
        <div>
          <label for="save-name-input" class="mb-1 block text-xs font-medium text-text-muted">{$t('save.name')}</label>
          <input id="save-name-input" type="text" class="min-h-9 w-full rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" bind:value={dialogName} placeholder={$t('save.requestName')} />
        </div>
        {#if currentRequestId}
          <p class="text-xs text-text-muted">{$t('save.updateCollectionHint')}</p>
        {:else}
          <div>
            <label for="save-collection-select" class="mb-1 block text-xs font-medium text-text-muted">{$t('save.collection')}</label>
            <select id="save-collection-select" class="min-h-9 w-full rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" bind:value={saveCollectionId}>
              <option value="">{$t('save.createCollection')}</option>
              {#each collectionOptions as option (option.id)}<option value={option.id}>{option.label}</option>{/each}
            </select>
          </div>
          {#if !saveCollectionId}
            <div>
              <label for="new-collection-name" class="mb-1 block text-xs font-medium text-text-muted">{$t('save.newCollectionName')}</label>
              <input id="new-collection-name" class="min-h-9 w-full rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" bind:value={newCollectionName} placeholder={$t('save.collectionName')} />
            </div>
          {/if}
        {/if}
        {#if !dialogName.trim() || missingSaveDestination}<p class="text-xs text-text-muted">{$t(currentRequestId ? 'save.nameRequired' : 'save.validation')}</p>{/if}
        {#if saveError}<p role="alert" class="text-sm text-error">{saveError}</p>{/if}
        <div class="flex justify-end gap-2 pt-2">
          <button type="button" class="rounded-md border border-border bg-surface px-4 py-2 text-sm text-text-muted hover:text-text" onclick={() => saveDialog?.close()}>{$t('common.cancel')}</button>
          <button type="submit" class="rounded-md bg-accent px-4 py-2 text-sm font-medium text-white hover:bg-accent-hover disabled:opacity-50" disabled={savingRequest || !dialogName.trim() || missingSaveDestination}>{currentRequestId ? $t('save.update') : $t('common.save')}</button>
        </div>
      </fieldset>
      {#if savingRequest}<p role="status" class="mt-2 text-sm text-text-muted">{$t('save.pending')}</p>{/if}
    </form>
  </dialog>
{/if}

{#if showSaveExampleDialog}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/50" role="button" tabindex="0" onclick={() => (showSaveExampleDialog = false)} onkeydown={(e) => e.key === 'Escape' && (showSaveExampleDialog = false)}>
    <div class="w-96 rounded-lg border border-border bg-bg p-6 shadow-xl" role="dialog" aria-modal="true" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
      <h3 class="mb-4 text-lg font-medium">{$t('rest.saveExample')}</h3>
      <div class="space-y-3">
        <div>
          <label for="response-example-name-input" class="mb-1 block text-xs font-medium text-text-muted">{$t('save.name')}</label>
          <input id="response-example-name-input" type="text" class="w-full rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" bind:value={responseExampleName} placeholder="200 OK" />
        </div>
        {#if response}
          <div class="rounded border border-border bg-surface p-3 text-sm">
            <div class="{response.status < 300 ? 'text-success' : response.status < 400 ? 'text-warning' : 'text-error'}">{response.status} {response.status_text}</div>
            <div class="mt-1 text-xs text-text-muted">{response.time_ms} ms · {formatSize(response.size_bytes)}</div>
          </div>
        {/if}
        {#if responseExamplesError}
          <p class="rounded border border-error/30 bg-error/10 p-2 text-sm text-error">{responseExamplesError}</p>
        {/if}
        <div class="flex justify-end gap-2 pt-2">
          <button class="rounded-md border border-border bg-surface px-4 py-2 text-sm text-text-muted hover:text-text" onclick={() => (showSaveExampleDialog = false)}>
            {$t('common.cancel')}
          </button>
          <button class="rounded-md bg-accent px-4 py-2 text-sm font-medium text-white hover:bg-accent-hover disabled:opacity-50" onclick={saveResponseExample} disabled={!responseExampleName.trim() || !response}>
            {$t('common.save')}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

{#if showImportCurlDialog}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/50" role="button" tabindex="0" onclick={() => (showImportCurlDialog = false)} onkeydown={(e) => e.key === 'Escape' && (showImportCurlDialog = false)}>
    <div class="flex max-h-[80vh] w-[42rem] flex-col rounded-lg border border-border bg-bg p-6 shadow-xl" role="dialog" aria-modal="true" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
      <h3 class="mb-4 text-lg font-medium">Import cURL</h3>
      <textarea
        class="min-h-64 rounded border border-border bg-surface p-3 font-mono text-sm outline-none focus:border-accent"
        placeholder="Paste a curl command from browser devtools, docs, Postman, or Insomnia"
        bind:value={curlInput}
      ></textarea>
      {#if importCurlError}
        <p class="mt-3 rounded border border-error/30 bg-error/10 p-2 text-sm text-error">{importCurlError}</p>
      {/if}
      <div class="mt-4 flex justify-end gap-2">
        <button class="rounded-md border border-border bg-surface px-4 py-2 text-sm text-text-muted hover:text-text" onclick={() => (showImportCurlDialog = false)}>
          Cancel
        </button>
        <button class="rounded-md bg-accent px-4 py-2 text-sm font-medium text-white hover:bg-accent-hover disabled:opacity-50" onclick={importCurlCommand} disabled={!curlInput.trim()}>
          {$t('rest.import')}
        </button>
      </div>
    </div>
  </div>
{/if}

{#if showCodeDialog}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/50" role="button" tabindex="0" onclick={() => (showCodeDialog = false)} onkeydown={(e) => e.key === 'Escape' && (showCodeDialog = false)}>
    <div class="flex max-h-[82vh] w-[48rem] flex-col rounded-lg border border-border bg-bg p-6 shadow-xl" role="dialog" aria-modal="true" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
      <div class="mb-4 flex items-center gap-3">
        <h3 class="text-lg font-medium">Code Snippet</h3>
        <select class="ml-auto rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent" bind:value={codeLanguage}>
          {#each codeLanguages as item (item.value)}
            <option value={item.value}>{item.label}</option>
          {/each}
        </select>
      </div>
      <pre class="min-h-80 overflow-auto rounded border border-border bg-surface p-3 font-mono text-sm">{displayedCode()}</pre>
      <div class="mt-4 flex justify-end gap-2">
        <button class="rounded-md border border-border bg-surface px-4 py-2 text-sm text-text-muted hover:text-text" onclick={() => (showCodeDialog = false)}>
          Close
        </button>
        <button class="flex items-center gap-2 rounded-md bg-accent px-4 py-2 text-sm font-medium text-white hover:bg-accent-hover" onclick={copyGeneratedCode}>
          <Copy class="h-4 w-4" />
          Copy
        </button>
      </div>
    </div>
  </div>
{/if}
