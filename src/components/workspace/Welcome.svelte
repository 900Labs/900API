<script lang="ts">
  import { ArrowRight, FolderOpen, Plus, ShieldCheck, WifiOff } from '@lucide/svelte'
  import { t } from '../../lib/i18n'

  let { onOffline, onImport, onNew, onSettings }: {
    onOffline: () => void
    onImport: () => void
    onNew: () => void
    onSettings?: () => void
  } = $props()
</script>

<div class="flex h-full overflow-auto px-6 py-6">
  <div class="m-auto w-full max-w-xl">
    <h1 class="text-2xl font-semibold tracking-tight">{$t('welcome.title')}</h1>
    <p class="mt-1 text-sm text-text-muted">{$t('welcome.local')}</p>
    <button id="welcome-offline" class="group mt-5 block w-full rounded-xl border border-accent/40 bg-accent/10 p-4 text-left hover:border-accent hover:bg-accent/15" onclick={onOffline}>
      <span class="flex items-center gap-3">
        <WifiOff class="h-5 w-5 shrink-0 text-accent" />
        <span class="flex-1 text-base font-semibold">{$t('welcome.offline')}</span>
        <ArrowRight class="h-5 w-5 shrink-0 text-accent group-hover:text-text" />
      </span>
      <span class="mt-2 block text-sm">{$t('welcome.offlineDetail')}</span>
      <span aria-hidden="true" class="mt-4 flex items-center gap-2 rounded-md border border-border bg-bg px-3 py-2 font-mono text-xs">
        <span class="font-semibold text-success">GET</span>
        <span class="min-w-0 flex-1 truncate text-text-muted">900api://local-example/hello</span>
        <ArrowRight class="h-3 w-3 text-text-muted" />
        <span class="text-success">200 OK</span>
      </span>
    </button>
    <div class="mt-3 grid grid-cols-2 gap-3">
      <button class="flex items-center gap-3 rounded-xl border border-border bg-surface p-4 text-left text-sm font-medium hover:bg-surface-hover" onclick={onImport}><FolderOpen class="h-4 w-4 shrink-0 text-accent" />{$t('welcome.import')}</button>
      <button class="flex items-center gap-3 rounded-xl border border-border bg-surface p-4 text-left text-sm font-medium hover:bg-surface-hover" onclick={onNew}><Plus class="h-4 w-4 shrink-0 text-accent" />{$t('welcome.new')}</button>
    </div>
    {#if onSettings}
      <button class="mt-4 flex items-center gap-2 rounded py-1 text-left text-xs text-text-muted hover:text-text hover:underline" onclick={onSettings}>
        <ShieldCheck class="h-4 w-4 shrink-0" />{$t('welcome.shared')}
      </button>
    {/if}
  </div>
</div>
