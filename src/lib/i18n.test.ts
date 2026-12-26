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
