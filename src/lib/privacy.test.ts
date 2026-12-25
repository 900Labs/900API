import { beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn())
vi.mock('./tauri', () => ({ invoke }))

describe('shared computer session', () => {
  let storage: Map<string, string>
  beforeEach(() => {
    vi.resetModules()
    invoke.mockReset().mockResolvedValue(undefined)
    storage = new Map()
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => storage.set(key, value),
      removeItem: (key: string) => storage.delete(key),
    })
  })

  it('resets recovery and selection before switching to regular mode', async () => {
    const privacy = await import('./privacy')
    storage.set('900api.rest-drafts', 'draft')
    storage.set('900api-active-environment', 'env')
    await privacy.resetPrivateSession(false, true)
    expect(invoke).toHaveBeenCalledWith('reset_private_session', { clearHistory: true })
    expect(storage.has('900api.rest-drafts')).toBe(false)
    expect(storage.has('900api-active-environment')).toBe(false)
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('off')
  })

  it('stays private when native reset fails', async () => {
    const privacy = await import('./privacy')
    invoke.mockRejectedValue(new Error('reset failed'))
    await expect(privacy.resetPrivateSession(false, false)).rejects.toThrow('reset failed')
    expect(privacy.isPrivateSession()).toBe(true)
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('on')
  })

  it('treats inaccessible preference storage as private', async () => {
    const privacy = await import('./privacy')
    vi.stubGlobal('localStorage', { getItem: () => { throw new Error('unavailable') } })
    expect(privacy.isPrivateSession()).toBe(true)
  })
})
