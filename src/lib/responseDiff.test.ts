import { describe, expect, it } from 'vitest'
import { compareBodyRows } from './responseDiff'

describe('compareBodyRows', () => {
  it('treats CRLF and LF as equivalent while preserving literal CR', () => {
    expect(compareBodyRows('one\r\ntwo\n', 'one\ntwo\r\n')).toEqual([])
    expect(compareBodyRows('one\rtwo', 'one\ntwo')).toEqual([
      { line: 1, expected: 'one\rtwo', actual: 'one', kind: 'changed' },
      { line: 2, expected: '', actual: 'two', kind: 'added' },
    ])
  })

  it('distinguishes missing lines from empty trailing lines', () => {
    expect(compareBodyRows('a', 'a\n')).toEqual([
      { line: 2, expected: '', actual: '', kind: 'added' },
    ])
    expect(compareBodyRows('a\n\n', 'a\n')).toEqual([
      { line: 3, expected: '', actual: '', kind: 'removed' },
    ])
    expect(compareBodyRows('', '')).toEqual([])
  })

  it('stops at 200 differences, even when later lines differ', () => {
    const expected = Array.from({ length: 500 }, (_, i) => `expected ${i}`).join('\n')
    const actual = Array.from({ length: 500 }, (_, i) => `actual ${i}`).join('\n')
    const rows = compareBodyRows(expected, actual)
    expect(rows).toHaveLength(200)
    expect(rows[199]).toEqual({ line: 200, expected: 'expected 199', actual: 'actual 199', kind: 'changed' })
  })
})
