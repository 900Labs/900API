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

  it('clears recovery and selection before switching to regular mode', async () => {
    const privacy = await import('./privacy')
    storage.set('900api.rest-drafts', 'draft')
    storage.set('900api-active-environment', 'env')
    await privacy.resetPrivateSession(false, true)
    expect(invoke).toHaveBeenCalledWith('reset_private_session', { clearHistory: true })
    expect(storage.has('900api.rest-drafts')).toBe(false)
    expect(storage.has('900api-active-environment')).toBe(false)
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('off')
  })

  it('clears recovery first to make space when storage is full', async () => {
    const privacy = await import('./privacy')
    storage.set('900api.rest-drafts', 'large draft')
    storage.set('900api-active-environment', 'env')
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => {
        if (storage.has('900api.rest-drafts')) throw new Error('quota')
        storage.set(key, value)
      },
      removeItem: (key: string) => storage.delete(key),
    })
    await privacy.resetPrivateSession(true, true)
    expect(invoke).toHaveBeenCalledWith('reset_private_session', { clearHistory: true })
    expect(storage.has('900api.rest-drafts')).toBe(false)
    expect(storage.has('900api-active-environment')).toBe(false)
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('on')
  })

  it('retries the private preference after a transient write failure', async () => {
    const privacy = await import('./privacy')
    let writes = 0
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => { if (++writes === 1) throw new Error('quota'); storage.set(key, value) },
      removeItem: (key: string) => storage.delete(key),
    })
    await privacy.resetPrivateSession(true, false)
    expect(writes).toBe(2)
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('on')
  })

  it('clears local values and remains private when native reset fails', async () => {
    const privacy = await import('./privacy')
    storage.set('900api.rest-drafts', 'draft')
    storage.set('900api-active-environment', 'env')
    invoke.mockRejectedValue(new Error('reset failed'))
    await expect(privacy.resetPrivateSession(false, false)).rejects.toThrow('native session reset')
    expect(storage.has('900api.rest-drafts')).toBe(false)
    expect(storage.has('900api-active-environment')).toBe(false)
    expect(privacy.isPrivateSession()).toBe(true)
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('on')
  })

  it('attempts native reset when storage is unavailable and reports incomplete work', async () => {
    const privacy = await import('./privacy')
    vi.stubGlobal('localStorage', undefined)
    await expect(privacy.resetPrivateSession(true, true)).rejects.toThrow('REST draft recovery data')
    expect(invoke).toHaveBeenCalledWith('reset_private_session', { clearHistory: true })
    expect(privacy.isPrivateSession()).toBe(true)
  })

  it('attempts both removals and native reset when a local removal fails', async () => {
    const privacy = await import('./privacy')
    storage.set('900api.rest-drafts', 'draft')
    storage.set('900api-active-environment', 'env')
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => storage.set(key, value),
      removeItem: (key: string) => { if (key === '900api.rest-drafts') throw new Error('blocked'); storage.delete(key) },
    })
    await expect(privacy.resetPrivateSession(false, true)).rejects.toThrow('REST draft recovery data')
    expect(storage.has('900api-active-environment')).toBe(false)
    expect(invoke).toHaveBeenCalledOnce()
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('on')
    expect(privacy.isPrivateSession()).toBe(true)
  })

  it('reports an unsaved private preference after both write attempts while still resetting', async () => {
    const privacy = await import('./privacy')
    storage.set('900api.rest-drafts', 'draft')
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: () => { throw new Error('quota') },
      removeItem: (key: string) => storage.delete(key),
    })
    await expect(privacy.resetPrivateSession(true, true)).rejects.toThrow('shared-computer preference')
    expect(storage.has('900api.rest-drafts')).toBe(false)
    expect(invoke).toHaveBeenCalledWith('reset_private_session', { clearHistory: true })
    expect(privacy.isPrivateSession()).toBe(true)
  })

  it('stays private when regular mode cannot be persisted', async () => {
    const privacy = await import('./privacy')
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => { if (value === 'off') throw new Error('blocked'); storage.set(key, value) },
      removeItem: (key: string) => storage.delete(key),
    })
    await expect(privacy.resetPrivateSession(false, false)).rejects.toThrow('regular-mode preference')
    expect(storage.get(privacy.PRIVATE_SESSION_KEY)).toBe('on')
    expect(privacy.isPrivateSession()).toBe(true)
  })

  it('treats inaccessible preference storage as private', async () => {
    const privacy = await import('./privacy')
    vi.stubGlobal('localStorage', { getItem: () => { throw new Error('unavailable') } })
    expect(privacy.isPrivateSession()).toBe(true)
  })

  it('redacts persisted test credentials without changing live values or variable references', async () => {
    const { sanitizeSuiteSnapshot } = await import('./privacy')
    const suite = { request: { url: 'https://user:password@example.com/?token=literal&safe=yes',
      headers: [{ key: 'Authorization', value: 'Bearer literal', enabled: true }, { key: 'X-Api-Key', value: '{{key}}', enabled: true }],
      params: [{ key: 'password', value: 'secret', enabled: true }],
      auth: { auth_type: 'basic', username: 'alice', password: 'secret', api_key_name: 'X-Key' } } }
    const result = JSON.parse(sanitizeSuiteSnapshot(JSON.stringify([suite])))[0].request
    expect(result.url).toBe('https://example.com/?token=&safe=yes')
    expect(result.headers[0].value).toBe('')
    expect(result.headers[1].value).toBe('{{key}}')
    expect(result.params[0].value).toBe('')
    expect(result.auth).toEqual({ auth_type: 'basic', username: '', password: '', api_key_name: 'X-Key' })
    expect(suite.request.auth.password).toBe('secret')
  })

  it('notifies subscribers immediately when a reset fails', async () => {
    const { privateSession, resetPrivateSession } = await import('./privacy')
    const states: boolean[] = []
    const unsubscribe = privateSession.subscribe((value) => states.push(value))
    invoke.mockRejectedValue(new Error('failed'))
    await expect(resetPrivateSession(true, false)).rejects.toThrow()
    expect(states).toEqual([false, true])
    unsubscribe()
  })

})
