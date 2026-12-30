export type BodyDiffRow = {
  line: number
  expected: string
  actual: string
  kind: 'added' | 'removed' | 'changed'
}

// Match split(/\r?\n/), including its final empty line and standalone CRs.
function* lines(text: string): Generator<string> {
  let start = 0
  while (true) {
    const end = text.indexOf('\n', start)
    if (end === -1) {
      yield text.slice(start)
      return
    }
    yield text.slice(start, end > start && text[end - 1] === '\r' ? end - 1 : end)
    start = end + 1
  }
}

export function compareBodyRows(expectedBody: string, actualBody: string): BodyDiffRow[] {
  const expectedLines = lines(expectedBody)
  const actualLines = lines(actualBody)
  const rows: BodyDiffRow[] = []
  let line = 0
  while (rows.length < 200) {
    const expected = expectedLines.next()
    const actual = actualLines.next()
    if (expected.done && actual.done) break
    line += 1
    if (expected.value === actual.value && expected.done === actual.done) continue
    rows.push({
      line,
      expected: expected.value ?? '',
      actual: actual.value ?? '',
      kind: expected.done ? 'added' : actual.done ? 'removed' : 'changed',
    })
  }
  return rows
}
