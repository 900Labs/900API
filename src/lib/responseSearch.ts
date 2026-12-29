export const RESPONSE_CHUNK_SIZE = 8192

export function chunkBoundary(text: string, index: number): number {
  const offset = Math.min(index * RESPONSE_CHUNK_SIZE, text.length)
  if (offset === 0 || offset === text.length) return offset
  // Prefer whole lines so a highlight cannot reflow unrelated lines. Keep long
  // lines continuous and avoid splitting UTF-16 pairs and CRLF at a boundary.
  const newline = text.slice(offset - 512, offset).lastIndexOf('\n')
  if (newline !== -1) return offset - 512 + newline + 1
  const previous = text.charCodeAt(offset - 1)
  const next = text.charCodeAt(offset)
  const pair = previous >= 0xd800 && previous <= 0xdbff && next >= 0xdc00 && next <= 0xdfff
  return pair || (previous === 13 && next === 10) ? offset + 1 : offset
}

export function responseBoundaries(text: string): number[] {
  const starts = [0]
  for (let i = 1; i * RESPONSE_CHUNK_SIZE < text.length; i++) {
    const boundary = chunkBoundary(text, i)
    if (boundary < text.length) starts.push(boundary)
  }
  if (text) starts.push(text.length)
  return starts
}

export type MatchRange = { start: number; end: number }

/** Count literal, non-overlapping matches once. One bit per lowercased UTF-16
 * unit avoids keeping either the lowercase body or an object for every hit. */
export function searchResponse(text: string, query: string, starts = responseBoundaries(text)) {
  const needle = query.trim().toLowerCase()
  const lower = needle ? text.toLowerCase() : ''
  let hit = needle ? lower.indexOf(needle) : -1
  if (hit === -1) return { count: 0, ranges: (): MatchRange[] => [] }

  const marked = new Uint8Array(Math.ceil(lower.length / 8))
  let count = 0
  while (hit !== -1) {
    count++
    const end = hit + needle.length
    for (let i = hit; i < end; i++) marked[i >>> 3] |= 1 << (i & 7)
    hit = lower.indexOf(needle, end)
  }

  // Lowercasing can expand a character (e.g. İ becomes i + combining dot).
  // Locate each chunk in the bitmap without building a body-sized offset map.
  let bounds = starts
  if (lower.length !== text.length) {
    bounds = [0]
    for (let i = 1; i < starts.length; i++) {
      bounds.push(bounds[i - 1] + text.slice(starts[i - 1], starts[i]).toLowerCase().length)
    }
  }

  function ranges(index: number): MatchRange[] {
    const matches: MatchRange[] = []
    const length = starts[index + 1] - starts[index]
    let pos = bounds[index]
    const expanded = bounds[index + 1] - pos !== length
    let start = -1
    for (let i = 0; i < length; i++) {
      const end = expanded ? pos + text[starts[index] + i].toLowerCase().length : pos + 1
      let active = false
      for (; pos < end; pos++) {
        if (marked[pos >>> 3] & (1 << (pos & 7))) active = true
      }
      if (active && start < 0) start = i
      if (!active && start >= 0) {
        matches.push({ start, end: i })
        start = -1
      }
    }
    if (start >= 0) matches.push({ start, end: length })
    return matches
  }

  return { count, ranges }
}
