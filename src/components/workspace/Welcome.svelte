<script lang="ts">
  import { ArrowRight, FolderOpen, Plus, WifiOff } from '@lucide/svelte'
  import { t } from '../../lib/i18n'

  let { onOffline, onImport, onNew }: { onOffline: () => void; onImport: () => void; onNew: () => void } = $props()
</script>

<div class="flex h-full overflow-auto px-6 py-8">
  <div class="m-auto w-full max-w-xl">
    <div class="mb-6 inline-flex rounded-xl border border-accent/30 bg-accent/10 p-3 text-accent"><WifiOff class="h-6 w-6" /></div>
    <h1 class="text-2xl font-semibold tracking-tight">{$t('welcome.title')}</h1>
    <button class="mt-6 flex w-full items-center gap-4 rounded-xl border border-accent/40 bg-accent/10 p-4 text-left hover:bg-accent/20" onclick={onOffline}>
      <WifiOff class="h-5 w-5 shrink-0 text-accent" />
      <span class="min-w-0 flex-1"><span class="block font-medium">{$t('welcome.offline')}</span><span class="mt-1 block text-sm text-text-muted">{$t('welcome.offlineDetail')}</span></span>
      <ArrowRight class="h-4 w-4 shrink-0" />
    </button>
    <div class="mt-3 grid gap-3 sm:grid-cols-2">
      <button class="flex items-center gap-3 rounded-xl border border-border bg-surface p-4 text-left text-sm font-medium hover:bg-surface-hover" onclick={onImport}><FolderOpen class="h-4 w-4 shrink-0 text-text-muted" />{$t('welcome.import')}</button>
      <button class="flex items-center gap-3 rounded-xl border border-border bg-surface p-4 text-left text-sm font-medium hover:bg-surface-hover" onclick={onNew}><Plus class="h-4 w-4 shrink-0 text-text-muted" />{$t('welcome.new')}</button>
    </div>
  </div>
</div>
