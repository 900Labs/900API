import { describe, expect, it } from 'vitest'
import { latestRefresh } from './latest'

describe('latestRefresh', () => {
  it('rejects late results after a newer refresh or data change', () => {
    const refresh = latestRefresh()
    const first = refresh.begin()
    const second = refresh.begin()
    expect(refresh.isCurrent(first)).toBe(false)
    expect(refresh.isCurrent(second)).toBe(true)
    refresh.invalidate()
    expect(refresh.isCurrent(second)).toBe(false)
    expect(refresh.isCurrent(refresh.begin())).toBe(true)
  })
})
