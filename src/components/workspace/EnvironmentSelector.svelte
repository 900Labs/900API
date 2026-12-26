<script lang="ts">
  import { t } from '../../lib/i18n'
  import { invoke } from '../../lib/tauri'
  import { ENVIRONMENT_SELECTION_KEY, isPrivateSession } from '../../lib/privacy'
  import { Plus, RefreshCw } from '@lucide/svelte'
  import { activeEnvironmentStore } from '../../lib/stores'

  type Environment = {
    id: string
    name: string
    variables: string
    created_at: string
    updated_at: string
  }

  type EnvVariable = {
    key: string
    value: string
    enabled: boolean
  }

  let environments = $state<Environment[]>([])
  let selectedId = $state('')
  let newEnvName = $state('')
  let showNew = $state(false)
  let loading = $state(false)
  let error = $state<string | null>(null)
  let loadVersion = 0
  // Retain explicit selections while overlapping refreshes are in flight.
  let selectionIntent = ''
  const selectionKey = ENVIRONMENT_SELECTION_KEY

  function readSelection() {
    if (isPrivateSession()) return ''
    try {
      return localStorage.getItem(selectionKey) ?? ''
    } catch {
      return ''
    }
  }

  function parseVariables(env: Environment | undefined): EnvVariable[] {
    if (!env) return []
    try {
      return JSON.parse(env.variables || '[]')
    } catch {
      return []
    }
  }

  function selectEnvironment(id: string) {
    const env = environments.find((item) => item.id === id)
    selectedId = env?.id ?? ''
    selectionIntent = selectedId
    try {
      if (!isPrivateSession()) localStorage.setItem(selectionKey, selectedId)
    } catch {
      error = $t('rail.sessionOnly')
    }
    if (!env) {
      activeEnvironmentStore.set(null)
      return
    }
    activeEnvironmentStore.set({
      id: env.id,
      name: env.name,
      variables: parseVariables(env),
    })
  }

  async function loadEnvironments() {
    const version = ++loadVersion
    loading = true
    error = null
    try {
      const loaded = await invoke<Environment[]>('list_environments')
      if (version !== loadVersion) return
      environments = loaded
      // No previous selection means no environment, including after a session reset.
      selectEnvironment(selectionIntent)
    } catch (e) {
      if (version === loadVersion) error = String(e)
    } finally {
      if (version === loadVersion) loading = false
    }
  }

  async function createEnvironment() {
    if (!newEnvName.trim()) return
    try {
      const env = await invoke<Environment>('create_environment', { name: newEnvName.trim() })
      environments = [...environments, env]
      newEnvName = ''
      showNew = false
      selectEnvironment(env.id)
      window.dispatchEvent(new CustomEvent('900api:environments-changed'))
    } catch (e) {
      error = String(e)
    }
  }

  $effect(() => {
    selectionIntent = readSelection()
    void loadEnvironments()

    const refreshHandler = (event: Event) => {
      const createdId = (event as CustomEvent<{ createdId?: string }>).detail?.createdId
      if (typeof createdId === 'string') selectionIntent = createdId
      void loadEnvironments()
    }
    const selectHandler = (event: Event) => {
      const id = (event as CustomEvent<{ id?: string }>).detail?.id
      if (typeof id !== 'string') return
      selectionIntent = id
      void loadEnvironments()
    }
    window.addEventListener('900api:environments-changed', refreshHandler)
    window.addEventListener('900api:select-environment', selectHandler)
    return () => {
      window.removeEventListener('900api:environments-changed', refreshHandler)
      window.removeEventListener('900api:select-environment', selectHandler)
    }
  })
</script>

<div class="flex items-center gap-2">
  <label for="workspace-environment-select" class="sr-only">{$t('rail.environment')}</label>
  <select
    id="workspace-environment-select"
    class="h-8 w-36 sm:w-48 max-w-full rounded border border-border bg-surface px-2 text-xs outline-none focus:border-accent"
    bind:value={selectedId}
    onchange={(event) => selectEnvironment(event.currentTarget.value)}
    disabled={loading}
  >
    <option value="">{$t('rail.noEnvironment')}</option>
    {#each environments as env (env.id)}
      <option value={env.id}>{env.name}</option>
    {/each}
  </select>
  <button
    class="rounded p-1.5 text-text-muted hover:bg-surface-hover hover:text-text"
    title={$t('rail.refreshEnvironments')} aria-label={$t('rail.refreshEnvironments')}
    onclick={() => loadEnvironments()}
  >
    <RefreshCw class="h-3.5 w-3.5" />
  </button>
  <button
    class="rounded p-1.5 text-text-muted hover:bg-surface-hover hover:text-text"
    title={$t('rail.newEnvironment')} aria-label={$t('rail.newEnvironment')}
    onclick={() => (showNew = !showNew)}
  >
    <Plus class="h-3.5 w-3.5" />
  </button>
</div>

{#if error && !showNew}
  <span role="alert" class="absolute right-3 top-12 z-30 max-w-72 rounded-md border border-border bg-surface p-3 text-xs text-error">{error}</span>
{/if}

{#if showNew}
  <div class="absolute right-3 top-12 z-30 w-72 rounded-md border border-border bg-surface p-3 shadow-xl">
    <label for="quick-env-name" class="mb-1 block text-xs font-medium text-text-muted">{$t('rail.environmentName')}</label>
    <div class="flex gap-2">
      <input
        id="quick-env-name"
        class="min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1.5 text-sm outline-none focus:border-accent"
        placeholder={$t('rail.development')}
        bind:value={newEnvName}
        onkeydown={(event) => event.key === 'Enter' && createEnvironment()}
      />
      <button
        class="rounded bg-accent px-3 py-1.5 text-sm font-medium text-white hover:bg-accent-hover disabled:opacity-50"
        onclick={createEnvironment}
        disabled={!newEnvName.trim()}
      >
        {$t('common.add')}
      </button>
    </div>
    {#if error}
      <p class="mt-2 text-xs text-error">{error}</p>
    {/if}
  </div>
{/if}
