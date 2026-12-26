<script lang="ts">
  import { Send, FolderTree, Settings, FlaskConical, BookOpen, Network, Radio, Download, Cable, Server, GitBranch, Globe, Puzzle, Users } from '@lucide/svelte'
  import { tick } from 'svelte'
  import { t, locale, locales } from '../lib/i18n'
  import { invoke } from '../lib/tauri'

  type ViewName = 'requests' | 'graphql' | 'websocket' | 'sse' | 'grpc' | 'mock' | 'sync' | 'collections' | 'environments' | 'tests' | 'docs' | 'plugins' | 'team' | 'settings'

  interface NavItem {
    view: ViewName
    labelKey: string
    icon: typeof Send
  }

  let { activeView = $bindable() }: { activeView: ViewName } = $props()

  const navItems: NavItem[] = [
    { view: 'requests', labelKey: 'nav.requests', icon: Send },
    { view: 'graphql', labelKey: 'nav.graphql', icon: Network },
    { view: 'websocket', labelKey: 'nav.websocket', icon: Radio },
    { view: 'sse', labelKey: 'nav.sse', icon: Download },
    { view: 'grpc', labelKey: 'nav.grpc', icon: Cable },
    { view: 'mock', labelKey: 'nav.mock', icon: Server },
    { view: 'sync', labelKey: 'nav.sync', icon: GitBranch },
    { view: 'collections', labelKey: 'nav.collections', icon: FolderTree },
    { view: 'environments', labelKey: 'nav.environments', icon: Settings },
    { view: 'tests', labelKey: 'nav.tests', icon: FlaskConical },
    { view: 'docs', labelKey: 'nav.docs', icon: BookOpen },
    { view: 'plugins', labelKey: 'nav.plugins', icon: Puzzle },
    { view: 'team', labelKey: 'nav.team', icon: Users },
    { view: 'settings', labelKey: 'nav.settings', icon: Settings },
  ]

  let showLocaleMenu = $state(false)
  let appVersion = $state('0.4.1')
  let localeControl: HTMLDivElement
  let localeButton: HTMLButtonElement

  function closeLocaleMenu(restoreFocus = false) {
    showLocaleMenu = false
    if (restoreFocus) localeButton?.focus()
  }

  async function toggleLocaleMenu() {
    if (showLocaleMenu) {
      closeLocaleMenu()
      return
    }
    showLocaleMenu = true
    await tick()
    localeControl?.querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus()
  }

  function handleWindowFocusin(event: FocusEvent) {
    const target = event.target
    if (showLocaleMenu && target instanceof HTMLElement && target !== document.body && !localeControl?.contains(target)) {
      closeLocaleMenu()
    }
  }

  function handleWindowClick(event: MouseEvent) {
    if (showLocaleMenu && event.target instanceof Node && !localeControl?.contains(event.target)) {
      closeLocaleMenu()
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (showLocaleMenu && event.key === 'Escape') {
      event.preventDefault()
      closeLocaleMenu(true)
    }
  }

  invoke<string>('get_app_version')
    .then((version) => (appVersion = version))
    .catch(() => {})
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleWindowKeydown} onfocusin={handleWindowFocusin} />

<nav class="flex w-14 min-h-0 shrink-0 flex-col border-r border-border bg-surface xl:w-56">
  <div class="min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-1 py-3">
    {#each navItems as item (item.view)}
      <button
        class="mb-1 flex w-full items-center gap-3 rounded-lg px-3 py-2.5 text-left text-sm transition-colors {activeView === item.view ? 'bg-accent text-white' : 'text-text-muted hover:bg-surface-hover hover:text-text'}"
        onclick={() => (activeView = item.view)}
        aria-label={$t(item.labelKey)}
        aria-current={activeView === item.view ? 'page' : undefined}
        title={$t(item.labelKey)}
      >
        <item.icon class="h-5 w-5 shrink-0" />
        <span class="hidden min-w-0 break-words xl:inline">{$t(item.labelKey)}</span>
      </button>
    {/each}
  </div>

  <div class="shrink-0 px-1 pb-3 pt-1">
    <div class="relative" bind:this={localeControl}>
      {#if showLocaleMenu}
        <div id="sidebar-language-menu" class="absolute bottom-full left-0 z-50 mb-2 w-48 rounded-lg border border-border bg-surface p-1 shadow-lg">
          {#each locales as l}
            <button
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm transition-colors {$locale === l.value ? 'bg-accent text-white' : 'text-text-muted hover:bg-surface-hover hover:text-text'}"
              onclick={() => { locale.set(l.value); closeLocaleMenu(true) }}
              aria-label={l.label}
              aria-pressed={$locale === l.value}
              lang={l.value}
            >
              <span aria-hidden="true">{l.flag}</span>
              <span>{l.label}</span>
              {#if $locale === l.value}<span class="ml-auto" aria-hidden="true">✓</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
      <button
        bind:this={localeButton}
        class="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-left text-sm text-text-muted transition-colors hover:bg-surface-hover hover:text-text"
        onclick={toggleLocaleMenu}
        aria-label={$t('language.choose')}
        title={$t('language.choose')}
        aria-expanded={showLocaleMenu}
        aria-controls="sidebar-language-menu"
      >
        <Globe class="h-5 w-5 shrink-0" />
        <span class="hidden min-w-0 break-words xl:inline" lang={$locale}>{locales.find((l) => l.value === $locale)?.label ?? 'English'}</span>
      </button>
    </div>
    <span class="hidden text-center text-xs text-text-muted xl:block">900API v{appVersion}</span>
  </div>
</nav>
