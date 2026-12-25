<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity'
  import { invoke } from '../../lib/tauri'
  import { open, save } from '@tauri-apps/plugin-dialog'
  import {
    ChevronDown,
    ChevronRight,
    Download,
    FilePlus,
    FolderPlus,
    MoreHorizontal,
    Pencil,
    Trash2,
    Upload,
  } from '@lucide/svelte'
  import { loadRequestStore } from '../../lib/stores'

  type Collection = {
    id: string
    name: string
    description: string | null
    parent_id: string | null
    sort_order: number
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
    pre_request_script: string
    test_script: string
    settings: string
  }

  type PostmanSummary = {
    name: string
    request_count: number
    environment: { id: string; name: string } | null
    warnings: string[]
  }
  type VisibleCollection = Collection & { depth: number }
  type DragItem =
    | { type: 'collection'; id: string }
    | { type: 'request'; id: string; collectionId: string }
    | null
  type ContextMenu =
    | { type: 'collection'; x: number; y: number; collection: Collection }
    | { type: 'request'; x: number; y: number; collectionId: string; request: SavedRequest }
    | null

  let { embedded = false, onCollectionState }: { embedded?: boolean; onCollectionState?: (empty: boolean) => void } = $props()

  let collections = $state<Collection[]>([])
  let requests = $state<Record<string, SavedRequest[]>>({})
  const expanded = new SvelteSet<string>()
  let loading = $state(true)
  let requestLoading = $state<Record<string, boolean>>({})
  let requestErrors = $state<Record<string, string>>({})
  const requestVersions = new Map<string, number>()
  let refreshRunning: Promise<void> | null = null
  let refreshAgain = false
  let newCollectionName = $state('')
  let newCollectionParentId = $state<string | null>(null)
  let showNewCollection = $state(false)
  let contextMenu = $state<ContextMenu>(null)
  let dragItem = $state<DragItem>(null)
  let renameTarget = $state<ContextMenu>(null)
  let renameValue = $state('')
  let error = $state<string | null>(null)
  let importSummary = $state<PostmanSummary | null>(null)

  const methodColors: Record<string, string> = {
    GET: 'text-success',
    POST: 'text-warning',
    PUT: 'text-accent-hover',
    PATCH: 'text-accent-hover',
    DELETE: 'text-error',
    HEAD: 'text-text-muted',
    OPTIONS: 'text-text-muted',
  }

  let childrenByParent = $derived.by(() => {
    const result = new Map<string | null, Collection[]>()
    for (const collection of collections) {
      const parent = collection.parent_id ?? null
      const children = result.get(parent) ?? []
      children.push(collection)
      result.set(parent, children)
    }
    for (const children of result.values()) children.sort((a, b) => a.sort_order - b.sort_order || a.name.localeCompare(b.name))
    return result
  })

  function flattenCollections(parentId: string | null = null, depth = 0): VisibleCollection[] {
    const visible: VisibleCollection[] = []
    for (const collection of childrenByParent.get(parentId) ?? []) {
      visible.push({ ...collection, depth })
      if (expanded.has(collection.id)) visible.push(...flattenCollections(collection.id, depth + 1))
    }
    return visible
  }

  let visibleCollections = $derived(flattenCollections())
  function hasChildren(id: string): boolean { return (childrenByParent.get(id)?.length ?? 0) > 0 }

  function loadCollections(): Promise<void> {
    if (refreshRunning) { refreshAgain = true; return refreshRunning }
    refreshRunning = (async () => {
      do {
        refreshAgain = false
        try {
          const loaded = await invoke<Collection[]>('list_collections')
          if (refreshAgain) continue
          collections = loaded
          onCollectionState?.(loaded.length === 0)
          const ids = new Set(loaded.map((col) => col.id))
          for (const id of requestVersions.keys()) {
            if (ids.has(id)) continue
            requestVersions.delete(id)
            expanded.delete(id)
            delete requestLoading[id]
            delete requestErrors[id]
            delete requests[id]
          }
          await Promise.all([...expanded].filter((id) => ids.has(id)).map((id) => loadRequests(id)))
          error = null
        } catch (e) { error = String(e); onCollectionState?.(false) }
        finally { loading = false }
      } while (refreshAgain)
    })().finally(() => { refreshRunning = null })
    return refreshRunning
  }

  function startNewCollection(parentId: string | null = null) {
    newCollectionParentId = parentId
    newCollectionName = ''
    showNewCollection = true
    contextMenu = null
    if (parentId) {
      if (!expanded.has(parentId)) toggleExpand(parentId)
    }
  }

  async function createCollection() {
    if (!newCollectionName.trim()) return
    try {
      await invoke<Collection>('create_collection', {
        name: newCollectionName.trim(),
        parentId: newCollectionParentId,
      })
      newCollectionName = ''
      showNewCollection = false
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      error = String(e)
    }
  }

  async function deleteCollection(id: string) {
    try {
      await invoke('delete_collection', { id })
      collections = collections.filter((collection) => collection.id !== id)
      delete requests[id]
      requests = requests
      contextMenu = null
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      error = String(e)
    }
  }

  async function deleteRequest(collectionId: string, requestId: string) {
    try {
      await invoke('delete_request', { id: requestId })
      contextMenu = null
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      error = String(e)
    }
  }

  async function loadRequests(collectionId: string) {
    const version = (requestVersions.get(collectionId) ?? 0) + 1
    requestVersions.set(collectionId, version)
    requestLoading[collectionId] = true
    delete requestErrors[collectionId]
    try {
      const result = await invoke<SavedRequest[]>('list_requests', { collectionId })
      if (requestVersions.get(collectionId) === version) requests[collectionId] = result
    } catch (e) {
      if (requestVersions.get(collectionId) === version) requestErrors[collectionId] = String(e)
    } finally {
      if (requestVersions.get(collectionId) === version) requestLoading[collectionId] = false
    }
  }

  function toggleExpand(id: string) {
    if (expanded.has(id)) {
      expanded.delete(id)
      // Release full request bodies and ignore any result that arrives after collapse.
      requestVersions.set(id, (requestVersions.get(id) ?? 0) + 1)
      delete requests[id]
      delete requestLoading[id]
      delete requestErrors[id]
    } else {
      expanded.add(id)
      void loadRequests(id)
    }
  }

  function loadRequest(req: SavedRequest) {
    loadRequestStore.set({
      id: req.id,
      collectionId: req.collection_id,
      name: req.name,
      method: req.method,
      url: req.url,
      headers: req.headers,
      params: req.params,
      bodyType: req.body_type,
      body: req.body,
      authType: req.auth_type,
      authConfig: req.auth_config,
      settings: req.settings || '{}',
      preRequestScript: req.pre_request_script,
      testScript: req.test_script,
    })
  }

  function newRequest(collectionId: string) {
    window.dispatchEvent(new CustomEvent('900api:new-request', { detail: { collectionId } }))
    contextMenu = null
  }

  async function duplicateRequest(collectionId: string, req: SavedRequest) {
    try {
      await invoke('create_request', {
        collectionId,
        name: `${req.name} Copy`,
        method: req.method,
        url: req.url,
        headers: req.headers,
        params: req.params,
        bodyType: req.body_type,
        body: req.body,
        authType: req.auth_type,
        authConfig: req.auth_config,
        settings: req.settings || '{}',
        preRequestScript: req.pre_request_script,
        testScript: req.test_script,
      })
      contextMenu = null
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      error = String(e)
    }
  }

  function beginRename(target: ContextMenu) {
    if (!target) return
    renameTarget = target
    renameValue = target.type === 'collection' ? target.collection.name : target.request.name
    contextMenu = null
  }

  function newRequestFromContext() {
    if (contextMenu?.type !== 'collection') return
    newRequest(contextMenu.collection.id)
  }

  function newFolderFromContext() {
    if (contextMenu?.type !== 'collection') return
    startNewCollection(contextMenu.collection.id)
  }

  function exportCollectionFromContext() {
    if (contextMenu?.type !== 'collection') return
    exportCollection(contextMenu.collection)
  }

  function exportOpenApiFromContext() {
    if (contextMenu?.type !== 'collection') return
    exportOpenApi(contextMenu.collection)
  }

  function deleteCollectionFromContext() {
    if (contextMenu?.type !== 'collection') return
    deleteCollection(contextMenu.collection.id)
  }

  function openRequestFromContext() {
    if (contextMenu?.type !== 'request') return
    loadRequest(contextMenu.request)
    contextMenu = null
  }

  function duplicateRequestFromContext() {
    if (contextMenu?.type !== 'request') return
    duplicateRequest(contextMenu.collectionId, contextMenu.request)
  }

  function deleteRequestFromContext() {
    if (contextMenu?.type !== 'request') return
    deleteRequest(contextMenu.collectionId, contextMenu.request.id)
  }

  async function commitRename() {
    if (!renameTarget || !renameValue.trim()) return
    try {
      if (renameTarget.type === 'collection') {
        await invoke('update_collection', {
          id: renameTarget.collection.id,
          name: renameValue.trim(),
          description: renameTarget.collection.description,
        })
      } else {
        const req = renameTarget.request
        await invoke('update_request', {
          id: req.id,
          name: renameValue.trim(),
          method: req.method,
          url: req.url,
          headers: req.headers,
          params: req.params,
          bodyType: req.body_type,
          body: req.body,
          authType: req.auth_type,
          authConfig: req.auth_config,
          settings: req.settings || '{}',
          preRequestScript: req.pre_request_script,
          testScript: req.test_script,
        })
      }
      renameTarget = null
      renameValue = ''
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      error = String(e)
    }
  }

  async function exportCollection(col: Collection) {
    try {
      const path = await save({
        defaultPath: `${col.name.replace(/\s+/g, '_')}.json`,
        filters: [{ name: 'JSON', extensions: ['json'] }],
      })
      if (path) {
        await invoke('export_collection', { collectionId: col.id, path })
      }
      contextMenu = null
    } catch (e) {
      error = String(e)
    }
  }

  async function exportOpenApi(col: Collection) {
    try {
      const path = await save({
        defaultPath: `${col.name.replace(/\s+/g, '_')}.openapi.json`,
        filters: [{ name: 'OpenAPI JSON', extensions: ['json'] }],
      })
      if (path) {
        await invoke('export_openapi', { collectionId: col.id, path })
      }
      contextMenu = null
    } catch (e) {
      error = String(e)
    }
  }

  async function importCollection() {
    importSummary = null
    try {
      const path = await open({
        title: 'Import collection from your home folder',
        filters: [{ name: 'API collections', extensions: ['json', 'yaml', 'yml'] }],
        multiple: false,
      })
      if (path && typeof path === 'string') {
        try {
          await invoke('import_collection_file', { path })
        } catch (nativeError) {
          try {
            importSummary = await invoke<PostmanSummary>('import_postman', { path })
          } catch (postmanError) {
            try {
              await invoke('import_openapi', { path })
            } catch (openApiError) {
              throw new Error(
                `Could not import file as 900API JSON, Postman, or OpenAPI. Native: ${nativeError}; Postman: ${postmanError}; OpenAPI: ${openApiError}`
              )
            }
          }
        }
        if (importSummary?.environment) window.dispatchEvent(new CustomEvent('900api:environments-changed'))
        window.dispatchEvent(new CustomEvent('900api:collections-changed'))
      }
    } catch (e) {
      error = String(e)
    }
  }

  function openCollectionMenu(event: MouseEvent, collection: Collection) {
    event.preventDefault()
    contextMenu = { type: 'collection', x: event.clientX, y: event.clientY, collection }
  }

  function openRequestMenu(event: MouseEvent, collectionId: string, request: SavedRequest) {
    event.preventDefault()
    contextMenu = { type: 'request', x: event.clientX, y: event.clientY, collectionId, request }
  }

  function startDragCollection(collection: Collection) {
    dragItem = { type: 'collection', id: collection.id }
  }

  function startDragRequest(collectionId: string, request: SavedRequest) {
    dragItem = { type: 'request', id: request.id, collectionId }
  }

  async function dropOnCollection(event: DragEvent, targetId: string) {
    event.preventDefault()
    event.stopPropagation()
    if (!dragItem) return
    try {
      if (dragItem.type === 'collection') {
        await invoke('move_collection', { id: dragItem.id, parentId: targetId })
      } else if (dragItem.collectionId !== targetId) {
        await invoke('move_request', { id: dragItem.id, collectionId: targetId })
      }
      dragItem = null
      expanded.add(targetId)
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      error = String(e)
      dragItem = null
    }
  }

  async function dropOnRoot(event: DragEvent) {
    event.preventDefault()
    if (!dragItem || dragItem.type !== 'collection') return
    try {
      await invoke('move_collection', { id: dragItem.id, parentId: null })
      dragItem = null
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
    } catch (e) {
      error = String(e)
      dragItem = null
    }
  }

  $effect(() => {
    loadCollections()

    const refresh = () => loadCollections()
    const importHandler = () => importCollection()
    const newCollectionHandler = () => startNewCollection(null)
    const closeMenu = () => (contextMenu = null)
    window.addEventListener('900api:collections-changed', refresh)
    window.addEventListener('900api:import-collection', importHandler)
    window.addEventListener('900api:new-collection', newCollectionHandler)
    window.addEventListener('click', closeMenu)
    return () => {
      window.removeEventListener('900api:collections-changed', refresh)
      window.removeEventListener('900api:import-collection', importHandler)
      window.removeEventListener('900api:new-collection', newCollectionHandler)
      window.removeEventListener('click', closeMenu)
    }
  })
</script>

<div class="flex h-full flex-col {embedded ? '' : 'bg-bg'}">
  <div class="flex items-center justify-between border-b border-border p-3">
    <h2 class="text-sm font-medium">Collections</h2>
    <div class="flex gap-1">
      <button
        class="rounded p-1.5 text-text-muted hover:bg-surface-hover hover:text-text"
        title="Import collection"
        onclick={importCollection}
      >
        <Upload class="h-4 w-4" />
      </button>
      <button
        class="rounded p-1.5 text-text-muted hover:bg-surface-hover hover:text-text"
        title="New collection"
        onclick={() => startNewCollection(null)}
      >
        <FolderPlus class="h-4 w-4" />
      </button>
    </div>
  </div>

  {#if showNewCollection}
    <div class="border-b border-border p-2">
      <div class="mb-1 text-xs text-text-muted">
        {newCollectionParentId ? `New folder in ${collections.find((collection) => collection.id === newCollectionParentId)?.name ?? 'collection'}` : 'New collection'}
      </div>
      <input
        type="text"
        class="w-full rounded border border-border bg-surface px-2 py-1.5 text-sm outline-none focus:border-accent"
        placeholder="Name"
        bind:value={newCollectionName}
        onkeydown={(e) => e.key === 'Enter' && createCollection()}
      />
    </div>
  {/if}

  {#if error}
    <div class="border-b border-border bg-error/10 px-3 py-2 text-xs text-error">{error}</div>
  {/if}
  {#if importSummary}
    <div role="status" class="max-h-40 shrink-0 overflow-y-auto break-words border-b border-border px-3 py-2 text-xs">
      <p class="font-medium">Imported {importSummary.request_count} {importSummary.request_count === 1 ? 'request' : 'requests'} into {importSummary.name}.</p>
      {#if importSummary.environment}
        <p class="mt-1 text-text-muted">Variables saved in “{importSummary.environment.name}”.</p>
        <button class="mt-2 text-accent underline" onclick={() => {
          window.dispatchEvent(new CustomEvent('900api:select-environment', { detail: { id: importSummary?.environment?.id } }))
        }}>Use environment</button>
      {/if}
      <button class="mt-2 text-text-muted underline" class:ml-2={!!importSummary.environment} onclick={() => (importSummary = null)}>Dismiss</button>
      {#if importSummary.warnings.length}
        <details class="mt-2">
          <summary class="cursor-pointer text-warning">Review {importSummary.warnings.length} {importSummary.warnings.length === 1 ? 'warning' : 'warnings'}</summary>
          <ul class="mt-1 list-disc space-y-1 pl-4">
            {#each importSummary.warnings as warning}
              <li>{warning}</li>
            {/each}
          </ul>
        </details>
      {/if}
    </div>
  {/if}

  <div
    class="flex-1 overflow-y-auto p-2"
    role="list"
    ondragover={(event) => dragItem?.type === 'collection' && event.preventDefault()}
    ondrop={dropOnRoot}
  >
    {#if loading}
      <p class="p-4 text-sm text-text-muted">Loading...</p>
    {:else if collections.length === 0}
      <p class="p-4 text-sm text-text-muted">No collections yet. Create one to get started.</p>
    {:else}
      {#each visibleCollections as col (col.id)}
        <div class="mb-1">
          <div
            class="group flex items-center gap-1 rounded-md py-1.5 pr-1 text-sm hover:bg-surface-hover"
            style={`padding-left: ${8 + col.depth * 16}px`}
            role="button"
            tabindex="0"
            draggable="true"
            ondragstart={() => startDragCollection(col)}
            ondragend={() => (dragItem = null)}
            ondragover={(event) => event.preventDefault()}
            ondrop={(event) => dropOnCollection(event, col.id)}
            oncontextmenu={(event) => openCollectionMenu(event, col)}
          >
            <button onclick={() => toggleExpand(col.id)} class="text-text-muted" title="Expand collection">
              {#if expanded.has(col.id)}
                <ChevronDown class="h-3.5 w-3.5" />
              {:else}
                <ChevronRight class="h-3.5 w-3.5" />
              {/if}
            </button>
            <span class="flex-1 truncate">{col.name}</span>
            <button
              class="opacity-0 group-hover:opacity-100 text-text-muted hover:text-accent"
              onclick={(event) => { event.stopPropagation(); newRequest(col.id) }}
              title="New request"
            >
              <FilePlus class="h-3.5 w-3.5" />
            </button>
            <button
              class="opacity-0 group-hover:opacity-100 text-text-muted hover:text-text"
              onclick={(event) => { event.stopPropagation(); openCollectionMenu(event, col) }}
              title="Collection actions"
            >
              <MoreHorizontal class="h-3.5 w-3.5" />
            </button>
          </div>

          {#if expanded.has(col.id)}
            {#each requests[col.id] || [] as req (req.id)}
              <div
                class="group flex cursor-pointer items-center gap-2 rounded-md py-1 pr-1 text-sm hover:bg-surface-hover"
                style={`padding-left: ${32 + col.depth * 16}px`}
                role="button"
                tabindex="0"
                draggable="true"
                ondragstart={() => startDragRequest(col.id, req)}
                ondragend={() => (dragItem = null)}
                onclick={() => loadRequest(req)}
                onkeydown={(e) => e.key === 'Enter' && loadRequest(req)}
                oncontextmenu={(event) => openRequestMenu(event, col.id, req)}
              >
                <span class="w-12 shrink-0 text-xs font-medium {methodColors[req.method] || 'text-text-muted'}">{req.method}</span>
                <span class="min-w-0 flex-1 truncate">{req.name}</span>
                <button
                  class="opacity-0 group-hover:opacity-100 text-text-muted hover:text-text"
                  onclick={(event) => { event.stopPropagation(); openRequestMenu(event, col.id, req) }}
                  title="Request actions"
                >
                  <MoreHorizontal class="h-3 w-3" />
                </button>
              </div>
            {/each}
            {#if requestLoading[col.id]}
              <p class="py-1 px-8 text-xs text-text-muted">Loading requests...</p>
            {:else if requestErrors[col.id]}
              <button class="py-1 px-8 text-xs text-error" onclick={() => loadRequests(col.id)}>Could not load requests: {requestErrors[col.id]} (retry)</button>
            {:else if (requests[col.id] || []).length === 0 && !hasChildren(col.id)}
              <p class="py-1 pr-2 text-xs text-text-muted" style={`padding-left: ${32 + col.depth * 16}px`}>No requests</p>
            {/if}
          {/if}
        </div>
      {/each}
    {/if}
  </div>
</div>

{#if contextMenu}
  <div
    class="fixed z-50 min-w-48 rounded-md border border-border bg-surface p-1 shadow-xl"
    style={`left: ${contextMenu.x}px; top: ${contextMenu.y}px`}
    role="menu"
  >
    {#if contextMenu.type === 'collection'}
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={newRequestFromContext}>
        <FilePlus class="h-3.5 w-3.5" />
        New request
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={newFolderFromContext}>
        <FolderPlus class="h-3.5 w-3.5" />
        New folder
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={() => beginRename(contextMenu)}>
        <Pencil class="h-3.5 w-3.5" />
        Rename
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={exportCollectionFromContext}>
        <Download class="h-3.5 w-3.5" />
        Export 900API JSON
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={exportOpenApiFromContext}>
        <Download class="h-3.5 w-3.5" />
        Export OpenAPI
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-error hover:bg-surface-hover" onclick={deleteCollectionFromContext}>
        <Trash2 class="h-3.5 w-3.5" />
        Delete
      </button>
    {:else}
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={openRequestFromContext}>
        <FilePlus class="h-3.5 w-3.5" />
        Open
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={duplicateRequestFromContext}>
        <FilePlus class="h-3.5 w-3.5" />
        Duplicate
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={() => beginRename(contextMenu)}>
        <Pencil class="h-3.5 w-3.5" />
        Rename
      </button>
      <button class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm text-error hover:bg-surface-hover" onclick={deleteRequestFromContext}>
        <Trash2 class="h-3.5 w-3.5" />
        Delete
      </button>
    {/if}
  </div>
{/if}

{#if renameTarget}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/50" role="button" tabindex="0" onclick={() => (renameTarget = null)} onkeydown={(e) => e.key === 'Escape' && (renameTarget = null)}>
    <div class="w-96 rounded-lg border border-border bg-bg p-5 shadow-xl" role="dialog" aria-modal="true" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
      <h3 class="mb-3 text-base font-medium">Rename {renameTarget.type === 'collection' ? 'collection' : 'request'}</h3>
      <input
        class="w-full rounded border border-border bg-surface px-3 py-2 text-sm outline-none focus:border-accent"
        bind:value={renameValue}
        onkeydown={(event) => event.key === 'Enter' && commitRename()}
      />
      <div class="mt-4 flex justify-end gap-2">
        <button class="rounded border border-border bg-surface px-3 py-1.5 text-sm text-text-muted hover:text-text" onclick={() => (renameTarget = null)}>Cancel</button>
        <button class="rounded bg-accent px-3 py-1.5 text-sm font-medium text-white hover:bg-accent-hover disabled:opacity-50" onclick={commitRename} disabled={!renameValue.trim()}>Rename</button>
      </div>
    </div>
  </div>
{/if}
