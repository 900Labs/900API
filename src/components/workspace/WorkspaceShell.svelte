<script lang="ts">
  import { tick } from 'svelte'
  import { t } from '../../lib/i18n'
  import { Clock, FolderTree, PanelLeftClose, PanelLeftOpen, Plus, SlidersHorizontal } from '@lucide/svelte'
  import CollectionTree from '../collections/CollectionTree.svelte'
  import RequestBuilder from '../requests/RequestBuilder.svelte'
  import EnvironmentSelector from './EnvironmentSelector.svelte'
  import HistoryPanel from './HistoryPanel.svelte'
  import EnvironmentPanel from './EnvironmentPanel.svelte'

  let { onSettings, getRestViewGeneration }: { onSettings: () => void; getRestViewGeneration: () => number } = $props()

  type RailTab = 'collections' | 'history' | 'variables'

  let railTab = $state<RailTab>('collections')
  let railOpen = $state(true)
  let emptyCollections = $state(false)

  async function collectionAction(action: 'import-collection' | 'new-collection') {
    railOpen = true
    railTab = 'collections'
    await tick()
    dispatch(action)
  }

  function importCollection() {
    void collectionAction('import-collection')
  }

  $effect(() => {
    const importHandler = () => { void collectionAction('import-collection') }
    const newHandler = () => { void collectionAction('new-collection') }
    window.addEventListener('900api:workspace-import-collection', importHandler)
    window.addEventListener('900api:workspace-new-collection', newHandler)
    return () => {
      window.removeEventListener('900api:workspace-import-collection', importHandler)
      window.removeEventListener('900api:workspace-new-collection', newHandler)
    }
  })

  function dispatch(name: string) {
    window.dispatchEvent(new CustomEvent(`900api:${name}`))
  }
</script>

<div class="flex h-full min-h-0 flex-col">
  <div class="relative flex h-12 items-center gap-2 border-b border-border bg-bg px-3">
    <div class="flex items-center gap-1">
      <button class="rounded-md border border-border bg-surface p-2 text-text-muted hover:bg-surface-hover hover:text-text" onclick={() => (railOpen = !railOpen)} aria-label={railOpen ? $t('rail.hideAll') : $t('rail.showAll')} aria-expanded={railOpen} aria-controls="workspace-rail" title={railOpen ? $t('rail.hideSidebar') : $t('rail.showSidebar')}>
        {#if railOpen}<PanelLeftClose class="h-4 w-4" />{:else}<PanelLeftOpen class="h-4 w-4" />{/if}
      </button>
      <button
        class="flex items-center gap-2 rounded-md border border-border bg-surface px-3 py-1.5 text-sm text-text-muted hover:bg-surface-hover hover:text-text"
        onclick={() => dispatch('new-request')}
      >
        <Plus class="h-4 w-4" />
        <span>{$t('rail.new')}</span>
      </button>
      <button class="flex items-center gap-2 rounded-md border border-border bg-surface px-3 py-1.5 text-sm text-text-muted hover:bg-surface-hover hover:text-text" onclick={() => dispatch('try-local-request')}>
        {$t('welcome.offline')}
      </button>
    </div>

    <div class="ml-auto flex items-center gap-3">
      <EnvironmentSelector />
    </div>
  </div>

  <div class="flex min-h-0 flex-1">
    <aside id="workspace-rail" class="{railOpen ? 'flex' : 'hidden'} w-52 shrink-0 flex-col border-r lg:w-64 border-border bg-bg">
      <div class="grid grid-cols-[auto_auto_auto] border-b border-border">
        <button
          class="flex min-w-0 flex-col items-center justify-center gap-1 px-1 py-2 text-center text-xs break-words {railTab === 'collections' ? 'border-b-2 border-accent text-text' : 'text-text-muted hover:text-text'}"
          onclick={() => (railTab = 'collections')}
        >
          <FolderTree class="h-3.5 w-3.5" />
          <span>{$t('nav.collections')}</span>
        </button>
        <button
          class="flex min-w-0 flex-col items-center justify-center gap-1 px-1 py-2 text-center text-xs break-words {railTab === 'history' ? 'border-b-2 border-accent text-text' : 'text-text-muted hover:text-text'}"
          onclick={() => (railTab = 'history')}
        >
          <Clock class="h-3.5 w-3.5" />
          <span>{$t('rail.history')}</span>
        </button>
        <button
          class="flex min-w-0 flex-col items-center justify-center gap-1 px-1 py-2 text-center text-xs break-words {railTab === 'variables' ? 'border-b-2 border-accent text-text' : 'text-text-muted hover:text-text'}"
          onclick={() => (railTab = 'variables')}
        >
          <SlidersHorizontal class="h-3.5 w-3.5" />
          <span>{$t('rail.vars')}</span>
        </button>
      </div>

      <div class="min-h-0 flex-1">
        <div class={railTab === 'collections' ? 'h-full' : 'hidden'}><CollectionTree embedded onCollectionState={(empty) => (emptyCollections = empty)} /></div>
        {#if railTab === 'history'}
          <HistoryPanel />
        {:else if railTab === 'variables'}
          <EnvironmentPanel />
        {/if}
      </div>
    </aside>

    <section class="min-w-0 flex-1">
      <RequestBuilder {onSettings} {getRestViewGeneration} embedded {emptyCollections} onImport={importCollection} />
    </section>
  </div>
</div>
