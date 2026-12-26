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
