<script lang="ts">
  import { invoke } from '../../lib/tauri'
  import { isPrivateSession, resetPrivateSession } from '../../lib/privacy'
  import { onDestroy } from 'svelte'
  import { Settings, Info, Zap, Database, Code, Globe } from '@lucide/svelte'
  import { t, locale, locales, type Locale } from '../../lib/i18n'

  type BackupCounts = { collections: number; requests: number; examples: number; environments: number }

  let appVersion = $state('0.4.0')
  let busy = $state(false)
  type BackupSelection = { token: string; path: string }
  let restoreSelection = $state<BackupSelection | null>(null)
  let destroyed = false
  let message = $state('')
  let error = $state('')
  let privateMode = $state(isPrivateSession())
  let privacyAction = $state<'enable' | 'disable' | 'clear' | null>(null)
  let deleteHistory = $state(false)
  let privacyBusy = $state(false)
  let privacyError = $state('')

  async function confirmPrivacyAction() {
    if (!privacyAction || privacyBusy || busy) return
    privacyBusy = true
    privacyError = ''
    const nextPrivate = privacyAction === 'clear' ? privateMode : privacyAction === 'enable'
    try {
      await resetPrivateSession(nextPrivate, privacyAction === 'clear' || (privacyAction === 'enable' && deleteHistory))
      window.location.reload()
    } catch (e) {
      privateMode = true
      privacyError = `Could not complete the reset. Shared-computer mode is active for this session. Retry before leaving. ${String(e)}`
    } finally {
      privacyBusy = false
    }
  }

  function describeCounts(counts: BackupCounts) {
    const count = (value: number, label: string) => `${value} ${label}${value === 1 ? '' : 's'}`
    return [
      count(counts.collections, 'collection'),
      count(counts.requests, 'request'),
      count(counts.examples, 'saved example'),
      count(counts.environments, 'environment'),
    ].join(', ')
  }

  async function exportBackup() {
    busy = true
    error = ''
    message = ''
    try {
      const counts = await invoke<(BackupCounts & { path: string }) | null>('export_workspace_backup')
      if (counts) message = `Saved ${describeCounts(counts)} to ${counts.path}.`
    } catch (e) {
      error = `Could not save backup: ${String(e)}`
    } finally {
      busy = false
    }
  }

  async function chooseBackup() {
    busy = true
    error = ''
    message = ''
    try {
      const selected = await invoke<BackupSelection | null>('choose_workspace_backup')
      if (destroyed && selected) discardBackup(selected.token)
      else restoreSelection = selected
    } catch (e) {
      error = `Could not choose backup: ${String(e)}`
    } finally {
      busy = false
    }
  }

  function discardBackup(token: string) {
    void invoke('discard_workspace_backup', { token }).catch(() => {})
  }

  function cancelRestore() {
    if (restoreSelection) discardBackup(restoreSelection.token)
    restoreSelection = null
  }

  onDestroy(() => {
    destroyed = true
    cancelRestore()
  })

  async function restoreBackup() {
    if (!restoreSelection || busy) return
    const { token } = restoreSelection
    restoreSelection = null
    busy = true
    error = ''
    message = ''
    try {
      const counts = await invoke<BackupCounts>('restore_workspace_backup', { token })
      window.dispatchEvent(new CustomEvent('900api:collections-changed'))
      window.dispatchEvent(new CustomEvent('900api:environments-changed'))
      message = `Restored copies of ${describeCounts(counts)}.`
    } catch (e) {
      error = `Could not restore backup: ${String(e)}`
    } finally {
      busy = false
    }
  }

  async function loadVersion() {
    try {
      appVersion = await invoke<string>('get_app_version')
    } catch {
      // ignore
    }
  }

  loadVersion()
</script>

<div class="flex h-full flex-col overflow-y-auto p-6">
  <h2 class="mb-6 flex items-center gap-2 text-lg font-semibold">
    <Settings class="h-5 w-5" />
    {$t('nav.settings')}
  </h2>

  <div class="space-y-6">
    <section class="rounded-lg border border-border bg-surface p-4" aria-labelledby="privacy-heading">
      <h3 id="privacy-heading" class="flex items-center gap-2 text-sm font-medium">
        Shared-computer mode
        <span class="rounded bg-bg px-2 py-0.5 text-xs" class:text-success={privateMode}>{privateMode ? 'On' : 'Off'}</span>
      </h3>
      <p class="mt-2 text-sm text-text-muted">Keep drafts, test edits and your environment selection in memory only. Pause REST and GraphQL history and bypass the REST cookie jar.</p>
      <p class="mt-1 text-sm">Saved collections, environments and regular-mode test suites remain on this device and visible to anyone using this account.</p>
      <div class="mt-3 flex flex-wrap gap-2">
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" disabled={privacyBusy || busy} onclick={() => { privacyAction = privateMode ? 'disable' : 'enable'; deleteHistory = false; privacyError = '' }}>{privateMode ? 'Turn off shared-computer mode' : 'Turn on shared-computer mode'}</button>
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" disabled={privacyBusy || busy} onclick={() => { privacyAction = 'clear'; privacyError = '' }}>Clear session</button>
      </div>
      {#if privacyAction}
        <div class="mt-3 rounded-md border border-border bg-bg p-3" role="group" aria-labelledby="privacy-confirm-heading" aria-describedby="privacy-confirm-description">
          <h4 id="privacy-confirm-heading" class="text-sm font-medium">{privacyAction === 'enable' ? 'Turn on and reset?' : privacyAction === 'disable' ? 'Turn off and reset?' : 'Clear this session?'}</h4>
          <p id="privacy-confirm-description" class="mt-1 text-sm text-text-muted">The app will stop mock servers and live connections, forget Git folder approval and reload, discarding unsaved edits, responses, file selections, REST cookies and the selected environment. {privacyAction === 'clear' ? 'This also deletes all request history.' : 'Existing history stays on this device unless you delete it.'} Saved collections, environments and regular-mode test suites stay in place.</p>
          {#if privacyAction === 'enable'}
            <label class="mt-3 flex items-center gap-2 text-sm"><input type="checkbox" bind:checked={deleteHistory} /> Also delete all previous request history</label>
          {/if}
          <div class="mt-3 flex flex-wrap gap-2">
            <button class="rounded-md bg-accent px-3 py-2 text-sm text-white focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={confirmPrivacyAction} disabled={privacyBusy || busy}>{privacyAction === 'enable' ? 'Turn on and reset' : privacyAction === 'disable' ? 'Turn off and reset' : 'Clear session and history'}</button>
            <button class="rounded-md border border-border px-3 py-2 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={() => (privacyAction = null)} disabled={privacyBusy || busy}>Cancel</button>
          </div>
        </div>
      {/if}
      {#if privacyError}<p class="mt-3 break-words text-sm text-error" role="alert">{privacyError}</p>{/if}
    </section>
    <!-- Backup and restore -->
    <section class="rounded-lg border border-border bg-surface p-4" aria-labelledby="backup-heading">
      <h3 id="backup-heading" class="mb-2 flex items-center gap-2 text-sm font-medium">
        <Database class="h-4 w-4 text-text-muted" />
        Backup and restore
      </h3>
      <p class="text-sm text-text-muted">Save collections, folders, requests, scripts, request settings, examples, and environments together. History, unsaved drafts, and app preferences stay on this device.</p>
      <p class="mt-2 text-sm"><strong>Keep backups private.</strong> Credentials and other values are stored in plain text. Choose a new file name in your home folder.</p>
      <div class="mt-3 flex flex-wrap gap-2">
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={exportBackup} disabled={busy || !!restoreSelection || privacyBusy}>Save backup</button>
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={chooseBackup} disabled={busy || !!restoreSelection || privacyBusy}>Choose backup to restore</button>
      </div>
      {#if restoreSelection}
        <div class="mt-3 rounded-md border border-border bg-bg p-3" role="group" aria-labelledby="restore-heading" aria-describedby="restore-description">
          <h4 id="restore-heading" class="text-sm font-medium">Confirm restore</h4>
          <p id="restore-description" class="mt-1 text-sm text-text-muted">Restore copies to this workspace? Existing collections and environments will stay unchanged.</p>
          <p class="mt-1 break-all text-xs text-text-muted">{restoreSelection.path}</p>
          <div class="mt-3 flex flex-wrap gap-2">
            <button class="rounded-md bg-accent px-3 py-2 text-sm text-white focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={restoreBackup} disabled={busy || privacyBusy}>Restore copies</button>
            <button class="rounded-md border border-border px-3 py-2 text-sm hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={cancelRestore} disabled={busy}>Cancel restore</button>
          </div>
        </div>
      {/if}
      {#if message}<p class="mt-3 text-sm" role="status">{message}</p>{/if}
      {#if error}<p class="mt-3 break-words text-sm text-error" role="alert">{error}</p>{/if}
    </section>
    <!-- Language -->
    <div class="rounded-lg border border-border bg-surface p-4">
      <h3 class="mb-3 flex items-center gap-2 text-sm font-medium">
        <Globe class="h-4 w-4 text-text-muted" />
        Language / Idioma / 言語
      </h3>
      <div class="grid grid-cols-3 gap-2">
        {#each locales as l}
          <button
            class="flex items-center gap-2 rounded-md border px-3 py-2 text-sm transition-colors {$locale === l.value ? 'border-accent bg-accent/10 text-accent' : 'border-border bg-bg text-text-muted hover:bg-surface-hover'}"
            onclick={() => locale.set(l.value)}
          >
            <span>{l.flag}</span>
            <span>{l.label}</span>
          </button>
        {/each}
      </div>
    </div>
    <!-- App Info -->
    <div class="rounded-lg border border-border bg-surface p-4">
      <h3 class="mb-3 flex items-center gap-2 text-sm font-medium">
        <Info class="h-4 w-4 text-text-muted" />
        {$t('settings.app')}
      </h3>
      <div class="space-y-2 text-sm">
        <div class="flex justify-between">
          <span class="text-text-muted">{$t('settings.version')}</span>
          <span class="font-mono">{appVersion}</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">Platform</span>
          <span class="font-mono">Tauri + Svelte</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">Engine</span>
          <span class="font-mono">Rust + QuickJS</span>
        </div>
      </div>
    </div>

    <!-- HTTP Engine -->
    <div class="rounded-lg border border-border bg-surface p-4">
      <h3 class="mb-3 flex items-center gap-2 text-sm font-medium">
        <Zap class="h-4 w-4 text-text-muted" />
        {$t('settings.http')}
      </h3>
      <div class="space-y-2 text-sm">
        <div class="flex justify-between">
          <span class="text-text-muted">Connection Pooling</span>
          <span class="font-mono text-success">Enabled</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">Max Idle Connections</span>
          <span class="font-mono">20 per host</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">Idle Timeout</span>
          <span class="font-mono">90s</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">Request Timeout</span>
          <span class="font-mono">120s</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">Connect Timeout</span>
          <span class="font-mono">30s</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">TCP_NODELAY</span>
          <span class="font-mono text-success">Enabled</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">HTTP/2</span>
          <span class="font-mono text-success">Supported</span>
        </div>
      </div>
    </div>

    <!-- Database -->
    <div class="rounded-lg border border-border bg-surface p-4">
      <h3 class="mb-3 flex items-center gap-2 text-sm font-medium">
        <Database class="h-4 w-4 text-text-muted" />
        {$t('settings.storage')}
      </h3>
      <div class="space-y-2 text-sm">
        <div class="flex justify-between">
          <span class="text-text-muted">Database</span>
          <span class="font-mono">SQLite</span>
        </div>
        <div class="flex justify-between">
          <span class="text-text-muted">Location</span>
          <span class="font-mono text-xs">App Data Directory</span>
        </div>
      </div>
    </div>

    <!-- Features -->
    <div class="rounded-lg border border-border bg-surface p-4">
      <h3 class="mb-3 flex items-center gap-2 text-sm font-medium">
        <Code class="h-4 w-4 text-text-muted" />
        {$t('settings.features')}
      </h3>
      <div class="grid grid-cols-2 gap-2 text-sm">
        {#each ['REST', 'GraphQL', 'WebSocket', 'SSE', 'gRPC', 'Mock Server', 'Git Sync', 'Test Runner', 'API Docs', 'OAuth 2.0', 'AWS Sig v4', 'Hawk Auth'] as feature}
          <div class="flex items-center gap-2">
            <span class="h-2 w-2 rounded-full bg-success"></span>
            <span class="text-text-muted">{feature}</span>
          </div>
        {/each}
      </div>
    </div>
  </div>
</div>
