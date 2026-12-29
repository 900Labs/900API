<script lang="ts">
  import { t } from './lib/i18n'
  import Sidebar from './components/Sidebar.svelte'
  import { privateSession, privacyResetGeneration } from './lib/privacy'
  import AppMenuBar from './components/workspace/AppMenuBar.svelte'
  import CommandPalette, { type CommandAction } from './components/workspace/CommandPalette.svelte'
  import WorkspaceShell from './components/workspace/WorkspaceShell.svelte'
  import GraphQLBuilder from './components/requests/GraphQLBuilder.svelte'
  import WebSocketClient from './components/requests/WebSocketClient.svelte'
  import SseClient from './components/requests/SseClient.svelte'
  import GrpcClient from './components/requests/GrpcClient.svelte'
  import MockServer from './components/requests/MockServer.svelte'
  import GitSync from './components/requests/GitSync.svelte'
  import CollectionTree from './components/collections/CollectionTree.svelte'
  import EnvironmentManager from './components/environments/EnvironmentManager.svelte'
  import TestRunner from './components/requests/TestRunner.svelte'
  import ApiDocs from './components/requests/ApiDocs.svelte'
  import SettingsView from './components/requests/Settings.svelte'
  import PluginManager from './components/requests/PluginManager.svelte'
  import TeamWorkflows from './components/requests/TeamWorkflows.svelte'
  import { activeEnvironmentStore, loadRequestStore, requestSelection } from './lib/stores'
  import { invoke } from './lib/tauri'
  import { latestRefresh } from './lib/latest'

  type ViewName = 'requests' | 'graphql' | 'websocket' | 'sse' | 'grpc' | 'mock' | 'sync' | 'collections' | 'environments' | 'tests' | 'docs' | 'plugins' | 'team' | 'settings'

  type Collection = {
    id: string
    name: string
    description?: string | null
    parent_id?: string | null
    sort_order?: number
  }

  type SavedRequest = {
    id: string
    collection_id: string
    name: string
    method: string
    url: string
    headers: string
    params: string
    body_type: string
    body: string
    auth_type: string
    auth_config: string
    settings: string
    pre_request_script: string
    test_script: string
  }

  type RequestSummary = Pick<SavedRequest, 'id' | 'collection_id' | 'name' | 'method' | 'url'>

  type Environment = {
    id: string
    name: string
    variables: string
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

  let activeView = $state<ViewName>('requests')
  let restViewGeneration = 0
  function setActiveView(view: ViewName) {
    if (activeView === 'requests' && view !== 'requests') restViewGeneration++
    activeView = view
  }
  let appVersion = $state('0.4.2')
  let showCommandPalette = $state(false)
  let collections = $state<Collection[]>([])
  let savedRequests = $state<RequestSummary[]>([])
  const searchRefresh = latestRefresh()
  let requestOpenError = $state<string | null>(null)
  let environments = $state<Environment[]>([])
  let historyEntries = $state<HistoryEntry[]>([])
  let searchIndexError = $state<string | null>(null)

  function dispatchClientAction(name: string) {
    window.dispatchEvent(new CustomEvent(`900api:${name}`))
  }

  function openRestAndDispatch(name: string) {
    requestSelection.invalidate()
    setActiveView('requests')
    // The mounted REST editor can capture the originating tab and view before
    // a picker completes or another navigation starts. Save waits for DOM updates.
    if (name === 'send-request' || name === 'save-request') dispatchClientAction(name)
    else setTimeout(() => dispatchClientAction(name), 0)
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

  function formatDate(value: string): string {
    const date = new Date(value)
    if (Number.isNaN(date.getTime())) return value
    return date.toLocaleString()
  }

  function parseEnvironmentVariables(env: Environment): { key: string; value: string; enabled: boolean }[] {
    try {
      const parsed = JSON.parse(env.variables || '[]')
      return Array.isArray(parsed) ? parsed : []
    } catch {
      return []
    }
  }

  let collectionsById = $derived(new Map(collections.map((collection) => [collection.id, collection])))

  function collectionPath(collectionId: string | null | undefined): string {
    if (!collectionId) return 'No collection'
    const byId = collectionsById
    const parts: string[] = []
    let current = byId.get(collectionId)
    const seen = new Set<string>()
    while (current && !seen.has(current.id)) {
      seen.add(current.id)
      parts.unshift(current.name)
      current = current.parent_id ? byId.get(current.parent_id) : undefined
    }
    return parts.join(' / ') || 'Collection'
  }

  $effect(() => {
    void activeView
    void $privacyResetGeneration
    requestSelection.invalidate()
    requestOpenError = null
  })

  async function openSavedRequest(id: string) {
    const selection = requestSelection.begin()
    let request: SavedRequest
    requestOpenError = null
    try {
      request = await invoke<SavedRequest>('get_saved_request', { id })
      if (!request) throw new Error('Saved request no longer exists')
    } catch (e) {
      if (!requestSelection.isCurrent(selection)) return
      requestOpenError = `Could not open saved request: ${String(e)}`
      return
    }
    if (!requestSelection.isCurrent(selection)) return
    setActiveView('requests')
    loadRequestStore.set({
      id: request.id,
      collectionId: request.collection_id,
      name: request.name,
      method: request.method,
      url: request.url,
      headers: request.headers,
      params: request.params,
      bodyType: request.body_type,
      body: request.body,
      authType: request.auth_type,
      authConfig: request.auth_config,
      settings: request.settings || '{}',
      preRequestScript: request.pre_request_script,
      testScript: request.test_script,
    })
  }

  function openHistoryEntry(entry: HistoryEntry) {
    requestSelection.invalidate()
    setActiveView('requests')
    setTimeout(() => {
      window.dispatchEvent(new CustomEvent('900api:open-history', { detail: entry }))
    }, 0)
  }

  function activateEnvironment(env: Environment) {
    setActiveView('requests')
    activeEnvironmentStore.set({
      id: env.id,
      name: env.name,
      variables: parseEnvironmentVariables(env),
    })
    setTimeout(() => {
      window.dispatchEvent(new CustomEvent('900api:select-environment', { detail: { id: env.id } }))
    }, 0)
  }

  async function loadSearchIndex() {
    const generation = searchRefresh.begin()
    searchIndexError = null
    try {
      const [loadedCollections, loadedEnvironments, loadedHistory, loadedRequests] = await Promise.all([
        invoke<Collection[]>('list_collections'),
        invoke<Environment[]>('list_environments'),
        invoke<HistoryEntry[]>('list_history', { limit: 100 }),
        invoke<RequestSummary[]>('list_request_summaries'),
      ])
      if (!searchRefresh.isCurrent(generation)) return
      collections = loadedCollections
      environments = loadedEnvironments
      historyEntries = loadedHistory
      savedRequests = loadedRequests
    } catch (e) {
      if (searchRefresh.isCurrent(generation)) {
        savedRequests = []
        collections = []
        environments = []
        historyEntries = []
        searchIndexError = String(e)
      }
    }
  }

  function searchDataChanged() {
    searchRefresh.invalidate()
    savedRequests = []
    collections = []
    environments = []
    historyEntries = []
    if (showCommandPalette) void loadSearchIndex()
  }

  let baseCommandActions = $derived<CommandAction[]>([
    { id: 'new-request', group: $t('menu.file'), label: $t('menu.newRequest'), shortcut: 'Ctrl N', run: () => openRestAndDispatch('new-request') },
    { id: 'save-request', group: $t('menu.file'), label: $t('menu.saveRequest'), shortcut: 'Ctrl S', run: () => openRestAndDispatch('save-request') },
    { id: 'import-curl', group: $t('menu.file'), label: $t('menu.importCurl'), run: () => openRestAndDispatch('import-curl') },
    { id: 'import-collection', group: $t('menu.file'), label: $t('menu.importCollection'), run: () => openRestAndDispatch('workspace-import-collection') },
    { id: 'new-collection', group: $t('menu.file'), label: $t('menu.newCollection'), run: () => openRestAndDispatch('workspace-new-collection') },
    { id: 'send-request', group: $t('menu.request'), label: $t('menu.sendRequest'), shortcut: 'Ctrl Enter', run: () => openRestAndDispatch('send-request') },
    { id: 'open-code-snippets', group: $t('menu.request'), label: $t('menu.codeSnippet'), run: () => openRestAndDispatch('open-code-snippets') },
    { id: 'duplicate-request-tab', group: $t('menu.request'), label: $t('menu.duplicateTab'), run: () => openRestAndDispatch('duplicate-request-tab') },
    { id: 'close-request-tab', group: $t('menu.request'), label: $t('menu.closeTab'), run: () => openRestAndDispatch('close-request-tab') },
    { id: 'view-rest', group: $t('menu.view'), label: $t('menu.rest'), run: () => setActiveView('requests') },
    { id: 'view-graphql', group: $t('menu.view'), label: $t('menu.graphql'), run: () => setActiveView('graphql') },
    { id: 'view-websocket', group: $t('menu.view'), label: $t('menu.websocket'), run: () => setActiveView('websocket') },
    { id: 'view-sse', group: $t('menu.view'), label: $t('menu.sse'), run: () => setActiveView('sse') },
    { id: 'view-grpc', group: $t('menu.view'), label: $t('menu.grpc'), run: () => setActiveView('grpc') },
    { id: 'view-mock', group: $t('menu.tools'), label: $t('menu.mock'), run: () => setActiveView('mock') },
    { id: 'view-sync', group: $t('menu.tools'), label: $t('menu.sync'), run: () => setActiveView('sync') },
    { id: 'view-tests', group: $t('menu.tools'), label: $t('menu.runner'), run: () => setActiveView('tests') },
    { id: 'view-docs', group: $t('menu.tools'), label: $t('menu.docs'), run: () => setActiveView('docs') },
    { id: 'view-settings', group: $t('menu.help'), label: $t('menu.settings'), run: () => setActiveView('settings') },
    { id: 'refresh-search-index', group: $t('menu.search'), label: $t('menu.refreshIndex'), detail: searchIndexError ?? [$t('menu.requestCount', { count: savedRequests.length }), $t('menu.collectionCount', { count: collections.length }), $t('menu.historyCount', { count: historyEntries.length })].join(', '), run: loadSearchIndex },
  ])

  let searchResultActions = $derived<CommandAction[]>([
    ...savedRequests.map((request) => ({
      id: `request-${request.id}`,
      group: $t('menu.requests'),
      label: `${request.method} ${request.name}`,
      detail: `${collectionPath(request.collection_id)} · ${request.url}`,
      run: () => { void openSavedRequest(request.id) },
    })),
    ...historyEntries.map((entry) => ({
      id: `history-${entry.id}`,
      group: $t('menu.history'),
      label: `${entry.method} ${shortUrl(entry.url) || entry.url}`,
      detail: `${entry.status} · ${entry.time_ms} ms · ${formatDate(entry.created_at)}`,
      run: () => openHistoryEntry(entry),
    })),
    ...collections.map((collection) => ({
      id: `collection-${collection.id}`,
      group: $t('menu.collections'),
      label: collectionPath(collection.id),
      detail: collection.description || $t('menu.openCollection'),
      run: () => setActiveView('collections'),
    })),
    ...environments.map((env) => ({
      id: `environment-${env.id}`,
      group: $t('menu.environments'),
      label: $t('menu.use', { name: env.name }),
      detail: $t('menu.variableCount', { count: parseEnvironmentVariables(env).filter((variable) => variable.enabled).length }),
      run: () => activateEnvironment(env),
    })),
  ])

  let commandActions = $derived<CommandAction[]>([...baseCommandActions, ...searchResultActions])

  let menuGroups = $derived([
    {
      label: $t('menu.file'),
      actions: baseCommandActions.filter((action) => ['new-request', 'save-request', 'import-curl', 'new-collection', 'import-collection'].includes(action.id)),
    },
    {
      label: $t('menu.request'),
      actions: baseCommandActions.filter((action) => ['send-request', 'open-code-snippets', 'duplicate-request-tab', 'close-request-tab'].includes(action.id)),
    },
    {
      label: $t('menu.view'),
      actions: baseCommandActions.filter((action) => ['view-rest', 'view-graphql', 'view-websocket', 'view-sse', 'view-grpc'].includes(action.id)),
    },
    {
      label: $t('menu.tools'),
      actions: baseCommandActions.filter((action) => ['view-mock', 'view-sync', 'view-tests', 'view-docs'].includes(action.id)),
    },
    {
      label: $t('menu.help'),
      actions: baseCommandActions.filter((action) => ['view-settings'].includes(action.id)),
    },
  ])

  async function checkBackend() {
    try {
      const version = await invoke<string>('get_app_version')
      appVersion = version
    } catch {
      // Backend not available in pure browser dev mode
    }
  }

  $effect(() => {
    checkBackend()
  })

  $effect(() => {
    if (showCommandPalette) loadSearchIndex()
  })

  $effect(() => {
    const unsubscribe = loadRequestStore.subscribe((request) => {
      if (request) {
        requestSelection.invalidate()
        setActiveView('requests')
      }
    })

    function openCollectionRequest(event: Event) {
      requestSelection.invalidate()
      if (activeView === 'collections' && (event as CustomEvent<{ collectionId?: string }>).detail?.collectionId) {
        setActiveView('requests')
      }
    }

    function handleKeydown(event: KeyboardEvent) {
      if (event.defaultPrevented || showCommandPalette || document.querySelector('dialog[open], [role="dialog"][aria-modal="true"]')) return
      const modifier = event.metaKey || event.ctrlKey
      if (modifier && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        showCommandPalette = true
      } else if (modifier && event.key.toLowerCase() === 'n') {
        event.preventDefault()
        openRestAndDispatch('new-request')
      } else if (modifier && event.key.toLowerCase() === 's') {
        event.preventDefault()
        openRestAndDispatch('save-request')
      } else if (modifier && event.key.toLowerCase() === 'w' && activeView === 'requests') {
        event.preventDefault()
        dispatchClientAction('close-request-tab')
      } else if (modifier && event.key === 'Enter' && activeView === 'requests') {
        event.preventDefault()
        openRestAndDispatch('send-request')
      }
    }

    window.addEventListener('keydown', handleKeydown)
    window.addEventListener('900api:new-request', openCollectionRequest)
    window.addEventListener('900api:collections-changed', searchDataChanged)
    window.addEventListener('900api:history-changed', searchDataChanged)
    window.addEventListener('900api:environments-changed', searchDataChanged)
    return () => {
      unsubscribe()
      window.removeEventListener('keydown', handleKeydown)
      window.removeEventListener('900api:new-request', openCollectionRequest)
      window.removeEventListener('900api:collections-changed', searchDataChanged)
      window.removeEventListener('900api:history-changed', searchDataChanged)
      window.removeEventListener('900api:environments-changed', searchDataChanged)
    }
  })
</script>

<div class="flex h-screen w-screen overflow-hidden bg-bg text-text">
  <Sidebar bind:activeView={() => activeView, setActiveView} />
  <main class="flex min-w-0 flex-1 flex-col overflow-hidden">
    <AppMenuBar groups={menuGroups} onOpenPalette={() => (showCommandPalette = true)} />
    {#if $privateSession}<button class="border-b border-border bg-accent/10 px-3 py-1 text-left text-xs text-accent" onclick={() => setActiveView('settings')}>{$t('menu.shared')}</button>{/if}
    {#if requestOpenError}
      <div role="alert" class="border-b border-border bg-error/10 px-3 py-2 text-sm text-error">{requestOpenError} <button class="underline" onclick={() => (requestOpenError = null)}>Dismiss</button></div>
    {/if}
    <div class={activeView === 'requests' ? 'min-h-0 flex-1' : 'hidden'}>
      <WorkspaceShell getRestViewGeneration={() => restViewGeneration} onSettings={() => setActiveView('settings')} />
    </div>
    {#if activeView === 'graphql'}
      <GraphQLBuilder />
    {:else if activeView === 'websocket'}
      {#key $privacyResetGeneration}<WebSocketClient />{/key}
    {:else if activeView === 'sse'}
      {#key $privacyResetGeneration}<SseClient />{/key}
    {:else if activeView === 'grpc'}
      <GrpcClient />
    {:else if activeView === 'mock'}
      {#key $privacyResetGeneration}<MockServer />{/key}
    {:else if activeView === 'sync'}
      {#key $privacyResetGeneration}<GitSync />{/key}
    {:else if activeView === 'collections'}
      <CollectionTree />
    {:else if activeView === 'environments'}
      <EnvironmentManager />
    {:else if activeView === 'tests'}
      <TestRunner />
    {:else if activeView === 'docs'}
      <ApiDocs />
    {:else if activeView === 'plugins'}
      <PluginManager />
    {:else if activeView === 'team'}
      <TeamWorkflows />
    {:else if activeView === 'settings'}
      <SettingsView />
    {/if}
  </main>
  <CommandPalette bind:open={showCommandPalette} actions={commandActions} />
</div>
