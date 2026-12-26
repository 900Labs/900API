<script lang="ts">
  import { invoke } from '../../lib/tauri'
  import { isPrivateSession, resetPrivateSession } from '../../lib/privacy'
  import { onDestroy } from 'svelte'
  import { Settings, Info, Zap, Database, Code, Globe } from '@lucide/svelte'
  import { t, locale, locales, type Locale } from '../../lib/i18n'

  type BackupCounts = { collections: number; requests: number; examples: number; environments: number }

  let appVersion = $state('0.4.1')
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
      privacyError = `${$t('prefs.resetError')} ${String(e)}`
    } finally {
      privacyBusy = false
    }
  }

  function describeCounts(counts: BackupCounts) {
    return [
      $t(counts.collections === 1 ? 'prefs.collection' : 'prefs.collections', { count: counts.collections }),
      $t(counts.requests === 1 ? 'prefs.request' : 'prefs.requests', { count: counts.requests }),
      $t(counts.examples === 1 ? 'prefs.example' : 'prefs.examples', { count: counts.examples }),
      $t(counts.environments === 1 ? 'prefs.environment' : 'prefs.environments', { count: counts.environments }),
    ].join(', ')
  }

  async function exportBackup() {
    busy = true
    error = ''
    message = ''
    try {
      const counts = await invoke<(BackupCounts & { path: string }) | null>('export_workspace_backup')
      if (counts) message = `${$t('prefs.savedPrefix')} ${describeCounts(counts)} ${$t('prefs.savedTo')} ${counts.path}.`
    } catch (e) {
      error = `${$t('prefs.saveError')} ${String(e)}`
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
      error = `${$t('prefs.chooseError')} ${String(e)}`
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
      message = `${$t('prefs.restoredPrefix')} ${describeCounts(counts)}.`
    } catch (e) {
      error = `${$t('prefs.restoreError')} ${String(e)}`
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

<div class="flex h-full min-w-0 flex-col overflow-y-auto p-4 sm:p-6">
  <h2 class="mb-6 flex items-center gap-2 text-lg font-semibold">
    <Settings class="h-5 w-5" />
    {$t('nav.settings')}
  </h2>

  <div class="space-y-6">
    <section class="rounded-lg border border-border bg-surface p-4" aria-labelledby="privacy-heading">
      <h3 id="privacy-heading" class="flex items-center gap-2 text-sm font-medium">
        {$t('prefs.shared')}
        <span class="rounded bg-bg px-2 py-0.5 text-xs" class:text-success={privateMode}>{privateMode ? $t('prefs.on') : $t('prefs.off')}</span>
      </h3>
      <p class="mt-2 text-sm text-text-muted">{$t('prefs.privacyDescription')}</p>
      <p class="mt-1 text-sm">{$t('prefs.privacySaved')}</p>
      <div class="mt-3 flex flex-wrap gap-2">
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" disabled={privacyBusy || busy} onclick={() => { privacyAction = privateMode ? 'disable' : 'enable'; deleteHistory = false; privacyError = '' }}>{privateMode ? $t('prefs.disable') : $t('prefs.enable')}</button>
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" disabled={privacyBusy || busy} onclick={() => { privacyAction = 'clear'; privacyError = '' }}>{$t('prefs.clear')}</button>
      </div>
      {#if privacyAction}
        <div class="mt-3 rounded-md border border-border bg-bg p-3" role="group" aria-labelledby="privacy-confirm-heading" aria-describedby="privacy-confirm-description">
          <h4 id="privacy-confirm-heading" class="text-sm font-medium">{privacyAction === 'enable' ? $t('prefs.enableQuestion') : privacyAction === 'disable' ? $t('prefs.disableQuestion') : $t('prefs.clearQuestion')}</h4>
          <p id="privacy-confirm-description" class="mt-1 text-sm text-text-muted">{$t('prefs.resetDescription')} {privacyAction === 'clear' ? $t('prefs.clearHistoryNote') : $t('prefs.keepHistoryNote')} {$t('prefs.keepSavedNote')}</p>
          {#if privacyAction === 'enable'}
            <label class="mt-3 flex items-center gap-2 text-sm"><input type="checkbox" bind:checked={deleteHistory} /> {$t('prefs.deleteHistory')}</label>
          {/if}
          <div class="mt-3 flex flex-wrap gap-2">
            <button class="rounded-md bg-accent px-3 py-2 text-sm text-white focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={confirmPrivacyAction} disabled={privacyBusy || busy}>{privacyAction === 'enable' ? $t('prefs.enableReset') : privacyAction === 'disable' ? $t('prefs.disableReset') : $t('prefs.clearReset')}</button>
            <button class="rounded-md border border-border px-3 py-2 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={() => (privacyAction = null)} disabled={privacyBusy || busy}>{$t('common.cancel')}</button>
          </div>
        </div>
      {/if}
      {#if privacyError}<p class="mt-3 break-words text-sm text-error" role="alert">{privacyError}</p>{/if}
    </section>
    <!-- Backup and restore -->
    <section class="rounded-lg border border-border bg-surface p-4" aria-labelledby="backup-heading">
      <h3 id="backup-heading" class="mb-2 flex items-center gap-2 text-sm font-medium">
        <Database class="h-4 w-4 text-text-muted" />
        {$t('prefs.backup')}
      </h3>
      <p class="text-sm text-text-muted">{$t('prefs.backupDescription')}</p>
      <p class="mt-2 text-sm"><strong>{$t('prefs.backupPrivate')}</strong> {$t('prefs.backupWarning')}</p>
      <div class="mt-3 flex flex-wrap gap-2">
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={exportBackup} disabled={busy || !!restoreSelection || privacyBusy}>{$t('prefs.saveBackup')}</button>
        <button class="rounded-md border border-border bg-bg px-3 py-2 text-sm hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={chooseBackup} disabled={busy || !!restoreSelection || privacyBusy}>{$t('prefs.chooseBackup')}</button>
      </div>
      {#if restoreSelection}
        <div class="mt-3 rounded-md border border-border bg-bg p-3" role="group" aria-labelledby="restore-heading" aria-describedby="restore-description">
          <h4 id="restore-heading" class="text-sm font-medium">{$t('prefs.confirmRestore')}</h4>
          <p id="restore-description" class="mt-1 text-sm text-text-muted">{$t('prefs.restoreDescription')}</p>
          <p class="mt-1 break-all text-xs text-text-muted">{restoreSelection.path}</p>
          <div class="mt-3 flex flex-wrap gap-2">
            <button class="rounded-md bg-accent px-3 py-2 text-sm text-white focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={restoreBackup} disabled={busy || privacyBusy}>{$t('prefs.restoreCopies')}</button>
            <button class="rounded-md border border-border px-3 py-2 text-sm hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50" onclick={cancelRestore} disabled={busy}>{$t('prefs.cancelRestore')}</button>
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
        {$t('prefs.language')}
      </h3>
      <div class="grid grid-cols-2 gap-2 sm:grid-cols-3">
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
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('settings.version')}</span>
          <span class="font-mono">{appVersion}</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.platform')}</span>
          <span class="font-mono">Tauri + Svelte</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.engine')}</span>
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
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.pooling')}</span>
          <span class="font-mono text-success">{$t('prefs.enabled')}</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.maxIdle')}</span>
          <span class="font-mono">{$t('prefs.perHost')}</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.idleTimeout')}</span>
          <span class="font-mono">90s</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.requestTimeout')}</span>
          <span class="font-mono">120s</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.connectTimeout')}</span>
          <span class="font-mono">30s</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">TCP_NODELAY</span>
          <span class="font-mono text-success">{$t('prefs.enabled')}</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">HTTP/2</span>
          <span class="font-mono text-success">{$t('prefs.supported')}</span>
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
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.database')}</span>
          <span class="font-mono">SQLite</span>
        </div>
        <div class="flex flex-wrap justify-between gap-x-3 gap-y-1">
          <span class="text-text-muted">{$t('prefs.location')}</span>
          <span class="font-mono text-xs">{$t('prefs.appData')}</span>
        </div>
      </div>
    </div>

    <!-- Features -->
    <div class="rounded-lg border border-border bg-surface p-4">
      <h3 class="mb-3 flex items-center gap-2 text-sm font-medium">
        <Code class="h-4 w-4 text-text-muted" />
        {$t('settings.features')}
      </h3>
      <div class="grid grid-cols-1 gap-2 text-sm sm:grid-cols-2">
        {#each ['REST', 'GraphQL', 'WebSocket', 'SSE', 'gRPC', $t('prefs.mockServer'), $t('prefs.gitSync'), $t('prefs.testRunner'), $t('prefs.apiDocs'), 'OAuth 2.0', 'AWS Sig v4', $t('prefs.hawkAuth')] as feature}
          <div class="flex items-center gap-2">
            <span class="h-2 w-2 rounded-full bg-success"></span>
            <span class="text-text-muted">{feature}</span>
          </div>
        {/each}
      </div>
    </div>
  </div>
</div>
