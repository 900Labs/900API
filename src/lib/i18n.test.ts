import { afterEach, describe, expect, it, vi } from 'vitest'
import { get } from 'svelte/store'

afterEach(() => { vi.unstubAllGlobals(); vi.resetModules() })

describe('language storage and lookup', () => {
  it('starts in English when storage access fails', async () => {
    vi.stubGlobal('localStorage', { getItem: () => { throw Error('unavailable') }, setItem: () => { throw Error('unavailable') } })
    const { locale, t } = await import('./i18n')
    expect(get(locale)).toBe('en')
    expect(get(t)('nav.settings')).toBe('Settings')
    expect(() => locale.set('fr')).not.toThrow()
  })
  it('rejects invalid stored languages and does not resolve inherited keys', async () => {
    vi.stubGlobal('localStorage', { getItem: () => '__proto__', setItem: () => {} })
    const { locale, t } = await import('./i18n')
    expect(get(locale)).toBe('en')
    expect(get(t)('toString')).toBe('toString')
    expect(get(t)('__proto__')).toBe('__proto__')
  })
})

describe('save request translations', () => {
  it('provides every save control and generated default in all supported languages', async () => {
    const { locale, locales, t } = await import('./i18n')
    const keys = ['language.choose', 'save.title', 'save.name', 'save.requestName', 'save.collection', 'save.createCollection', 'save.newCollectionName', 'save.collectionName', 'save.update', 'save.pending', 'save.localExample', 'save.gettingStarted', 'save.loadCollectionsError', 'save.removedNotice', 'save.toCollection', 'save.validation', 'save.untitled']
    for (const { value } of locales) {
      locale.set(value)
      for (const key of keys) expect(get(t)(key), `${value}: ${key}`).not.toBe(key)
      if (value !== 'en') {
        expect(get(t)('save.title')).not.toBe('Save Request')
        expect(get(t)('save.gettingStarted')).not.toBe('Getting Started')
      }
    }
    locale.set('en')
    expect(get(t)('save.title')).toBe('Save Request')
    expect(get(t)('save.localExample')).toBe('Local example')
    expect(get(t)('save.gettingStarted')).toBe('Getting Started')
  })
})

describe('workspace messages', () => {
  it('registers complete catalogs with the same placeholders in each language', async () => {
    const { locale, locales, t } = await import('./i18n')
    type Catalog = Record<string, Record<string, string>>
    const modules = import.meta.glob<Record<string, Catalog>>('./messages/*.ts', { eager: true })
    const seen = new Set<string>()
    const tokens = (s: string) => s.match(/\{\w+\}/g)?.sort() ?? []
    for (const module of Object.values(modules)) {
      for (const catalog of Object.values(module)) {
        for (const [key, values] of Object.entries(catalog)) {
          expect(seen.has(key), key).toBe(false)
          seen.add(key)
          for (const { value } of locales) {
            locale.set(value)
            const message = values[value]
            expect(message?.trim(), value + ' ' + key).toBeTruthy()
            expect(tokens(message), value + ' ' + key).toEqual(tokens(values.en))
            expect(get(t)(key), value + ' ' + key).toBe(message)
          }
        }
      }
    }
    expect(seen.has('menu.use')).toBe(true)
  })

  it('resolves literal translation keys used by the interface', async () => {
    const { t } = await import('./i18n')
    const components = import.meta.glob<string>('../**/*.svelte', { eager: true, query: '?raw', import: 'default' })
    for (const [path, source] of Object.entries(components)) {
      for (const [, key] of source.matchAll(/\$t\(['"]([^'"]+)['"]/g)) {
        expect(get(t)(key), path + ' ' + key).not.toBe(key)
      }
    }
  })

  it('provides singular and plural response match counts in every language', async () => {
    const { locale, locales, responseMatchLabel } = await import('./i18n')
    const expected = {
      en: ['0 matches', '1 match', '2 matches'],
      es: ['0 coincidencias', '1 coincidencia', '2 coincidencias'],
      fr: ['0 résultat', '1 résultat', '2 résultats'],
      de: ['0 Treffer', '1 Treffer', '2 Treffer'],
      ja: ['0件一致', '1件一致', '2件一致'],
      zh: ['0 个匹配项', '1 个匹配项', '2 个匹配项'],
    } as const
    for (const { value } of locales) {
      locale.set(value)
      expect([0, 1, 2].map(get(responseMatchLabel))).toEqual(expected[value])
    }
  })

  it('inserts counts and user names once, in the order the language requires', async () => {
    const { locale, t } = await import('./i18n')
    locale.set('de')
    expect(get(t)('menu.use', { name: '$& {{dev}} {name}' })).toBe('$& {{dev}} {name} verwenden')
    expect(get(t)('menu.requestCount', { count: 0 })).toContain('0')
    locale.set('en')
    expect(get(t)('menu.use', { name: 'Local' })).toBe('Use Local')
    expect(get(t)('menu.use', {})).toBe('Use {name}')
  })
})
