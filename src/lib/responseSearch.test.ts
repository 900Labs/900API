import { describe, expect, it } from 'vitest'
import { chunkBoundary, RESPONSE_CHUNK_SIZE, searchResponse } from './responseSearch'

describe('response search', () => {
  it('counts trimmed case insensitive non-overlapping matches', () => {
    const result = searchResponse('AaAaA', ' aA ')
    expect(result.count).toBe(2)
    expect(result.ranges(0)).toEqual([{ start: 0, end: 4 }])
    expect(searchResponse('abc', '  ').count).toBe(0)
  })

  it('maps lowercase expansions to original offsets', () => {
    const result = searchResponse('İxyİ', 'xy')
    expect(result.count).toBe(1)
    expect(result.ranges(0)).toEqual([{ start: 1, end: 3 }])
    expect(searchResponse('İX', 'i').ranges(0)).toEqual([{ start: 0, end: 1 }])
    expect(searchResponse('İX', '\u0307').ranges(0)).toEqual([{ start: 0, end: 1 }])
  })

  it('highlights matches spanning chunks without splitting surrogate pairs', () => {
    const text = 'x'.repeat(RESPONSE_CHUNK_SIZE - 1) + '😀abc'
    expect(chunkBoundary(text, 1)).toBe(RESPONSE_CHUNK_SIZE + 1)
    const result = searchResponse(text, '😀a')
    expect(result.count).toBe(1)
    expect(result.ranges(0)).toEqual([{ start: RESPONSE_CHUNK_SIZE - 1, end: RESPONSE_CHUNK_SIZE + 1 }])
    expect(result.ranges(1)).toEqual([{ start: 0, end: 1 }])
  })

  it('counts all matches but retains only visible ranges even for dense text', () => {
    const text = 'a '.repeat(100_000)
    const result = searchResponse(text, 'a')
    expect(result.count).toBe(100_000)
    expect(result.ranges(1)).toHaveLength(RESPONSE_CHUNK_SIZE / 2)
    const last = Math.floor(text.length / RESPONSE_CHUNK_SIZE)
    const remaining = text.length % RESPONSE_CHUNK_SIZE
    expect(result.ranges(last).at(-1)).toEqual({ start: remaining - 2, end: remaining - 1 })
  })

  it('indexes late hits, crossing matches and lowercase expansions independently of scroll order', () => {
    const result = searchResponse('İabcdefİxy', 'defi', [0, 3, 5, 6, 10])
    expect(result.count).toBe(1)
    expect(result.ranges(3)).toEqual([{ start: 0, end: 2 }])
    expect(result.ranges(0)).toEqual([])
    expect(result.ranges(2)).toEqual([{ start: 0, end: 1 }])
    expect(result.ranges(1)).toEqual([{ start: 1, end: 2 }])
  })

  it('preserves CRLF boundaries and non-overlapping matches across consecutive chunks', () => {
    const text = 'a'.repeat(RESPONSE_CHUNK_SIZE - 1) + '\r\nabc'
    expect(chunkBoundary(text, 1)).toBe(RESPONSE_CHUNK_SIZE + 1)
    const result = searchResponse('aaaaaaa', 'aaa', [0, 2, 4, 7])
    expect(result.count).toBe(2)
    expect(result.ranges(2)).toEqual([{ start: 0, end: 2 }])
    expect(result.ranges(1)).toEqual([{ start: 0, end: 2 }])
    expect(searchResponse('', 'a').count).toBe(0)
  })
})
