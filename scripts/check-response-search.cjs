// Run against the built UI: node scripts/check-response-search.cjs [--benchmark]
// --benchmark additionally enforces the search latency target on an idle machine.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { chromium, webkit } = require('playwright')

const origin = 'https://workbench.test'
const dist = path.resolve(__dirname, '../dist')
const benchmark = process.argv.includes('--benchmark')

async function exercise(engine) {
  const browser = await engine.launch()
  const errors = []
  try {
    const page = await browser.newPage({ viewport: { width: 900, height: 600 } })
    page.setDefaultTimeout(20000)
    page.on('pageerror', e => errors.push(e.message))
    await page.route('**/*', route => {
      const url = new URL(route.request().url())
      const file = path.resolve(dist, '.' + (url.pathname === '/' ? '/index.html' : url.pathname))
      if (url.origin !== origin || !file.startsWith(dist + path.sep) || !fs.existsSync(file)) return route.abort()
      return route.fulfill({ path: file })
    })
    await page.addInitScript(() => {
      window.fixture = JSON.stringify(Array.from({ length: 10000 }, (_, i) => ({
        id: i, name: 'Sample item ' + i,
        status: 'active', price: 12.95, category: 'school supplies', stock: 321,
      })))
      window.bodyParses = 0
      const parse = JSON.parse
      JSON.parse = function (text, ...args) {
        if (text === window.fixture) window.bodyParses++
        return parse(text, ...args)
      }
      Object.defineProperty(navigator, 'clipboard', { value: {
        async writeText(value) { window.copied = value },
      } })
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1, unregisterCallback() {},
        async invoke(cmd, args) {
          if (cmd === 'save_text_export') { window.exported = args.content; return null }
          if (cmd === 'get_app_version') return '0.4.2'
          if (cmd === 'send_request') return { status: 200, status_text: 'OK', time_ms: 2, size_bytes: window.fixture.length, headers: { 'content-type': 'application/json' }, body: window.fixture }
          return []
        },
      }
    })
    await page.goto(origin)
    await page.locator('#welcome-offline').click()
    await page.getByRole('button', { name: 'Send', exact: true }).click()
    await page.getByText('200 OK', { exact: true }).waitFor()
    let search = page.getByPlaceholder('Search response body')
    const pre = page.locator('pre').first()
    await pre.waitFor()
    await page.waitForFunction(() => document.querySelector('pre')?.textContent.includes('Sample item 9999'))
    const bytes = await page.evaluate(() => window.fixture.length)
    assert.equal(bytes, 1107781)

    // Match the original benchmark: input event followed by two animation frames.
    // Capture correctness at that exact point, not after a later wait.
    async function sample(term) {
      return search.evaluate(async (el, term) => {
        await new Promise(resolve => requestAnimationFrame(resolve))
        const start = performance.now()
        el.value = term
        el.dispatchEvent(new Event('input', { bubbles: true }))
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))
        const ms = performance.now() - start
        const pre = document.querySelector('pre')
        const highlights = [...pre.querySelectorAll('[data-highlight]')]
        const visible = highlights.some(span => {
          const r = span.getBoundingClientRect()
          return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight
        })
        return { ms, count: el.parentElement.textContent.trim(), visible, nodes: pre.querySelectorAll('*').length }
      }, term)
    }
    const samples = []
    await sample('absentKey')
    for (let i = 0; i < 5; i++) {
      await sample('')
      const result = await sample('status')
      assert.equal(result.count, '10000 matches', 'Full response count must be ready at the timed frame')
      assert(result.visible, 'A visible match must be highlighted at the timed frame')
      assert(result.nodes < 2000, 'Search must keep response DOM bounded')
      samples.push(result.ms)
    }
    assert.equal(await page.evaluate(() => window.bodyParses), 1, 'Typing must reuse the formatted response')
    const sorted = [...samples].sort((a, b) => a - b)
    const median = sorted[Math.floor(sorted.length / 2)]
    console.log(JSON.stringify({ engine: engine.name(), bytes, samples_ms: samples.map(n => +n.toFixed(1)), median_ms: +median.toFixed(1) }))
    if (benchmark) assert(median < 100, 'Search median must be strictly below 100 ms')

    let result = await sample('no-such-value-123')
    assert.equal(result.count, '0 matches')
    assert.equal(result.visible, false)
    result = await sample('')
    assert.equal(result.count, '0 matches')
    assert.equal(await pre.locator('[data-highlight]').count(), 0)
    assert(await page.evaluate(() => document.querySelector('pre').textContent === JSON.stringify(JSON.parse(window.fixture), null, 2)))
    await sample('status')
    assert(await pre.evaluate(el => {
      const selection = getSelection()
      const range = document.createRange()
      range.selectNodeContents(el)
      selection.removeAllRanges()
      selection.addRange(range)
      const exact = String(selection) === JSON.stringify(JSON.parse(window.fixture), null, 2)
      selection.removeAllRanges()
      return exact
    }), 'Selecting all highlighted text must preserve every line')
    await page.getByTitle('Copy raw response body').click()
    await page.getByTitle('Export response body').click()
    assert(await page.evaluate(() => window.copied === window.fixture && window.exported === window.fixture))
    // Scroll the actual response container to its end, then ensure late chunks highlight.
    await pre.evaluate(el => {
      let scroll = el.parentElement
      while (scroll && scroll.scrollHeight <= scroll.clientHeight) scroll = scroll.parentElement
      if (!scroll) throw new Error('Response scroll container not found')
      scroll.scrollTop = scroll.scrollHeight
      scroll.dispatchEvent(new Event('scroll'))
    })
    await page.waitForFunction(() => {
      const pre = document.querySelector('pre')
      return [...pre.lastElementChild.querySelectorAll('[data-highlight]')].some(s => {
        const r = s.getBoundingClientRect()
        return r.bottom > 0 && r.top < innerHeight && s.textContent.toLowerCase() === 'status'
      })
    })
    assert((await pre.locator('*').count()) < 2000, 'Late scrolling must keep DOM bounded')
    await page.getByRole('button', { name: 'Raw', exact: true }).click()
    result = await sample('status')
    assert.equal(result.count, '10000 matches')
    assert(result.nodes < 2000, 'Raw mode must keep DOM bounded')
    assert(await page.evaluate(() => document.querySelector('pre').textContent === window.fixture))
    await sample('')
    result = await sample('status')
    assert.equal(result.count, '10000 matches')
    assert(result.visible, 'Raw mode must show highlights')
    await sample('')
    await page.keyboard.press('Control+n')
    await search.waitFor({ state: 'detached' })
    await page.getByRole('button', { name: /GET Local example/ }).click()
    assert.equal(await search.inputValue(), '', 'Request tabs retain independent searches')
    await sample('status')
    await page.keyboard.press('Control+n')
    await search.waitFor({ state: 'detached' })
    assert.equal(await search.count(), 0, 'A new request has no old response search')
    await page.getByRole('button', { name: /GET Local example/ }).click()
    assert.equal(await search.inputValue(), 'status', 'Returning to a request restores its search')
    await page.evaluate(() => {
      window.fixture = JSON.stringify({ text: '<tag>.*', extra: 'two two' })
      window.bodyParses = 0
    })
    await page.getByRole('button', { name: 'Send', exact: true }).click()
    await page.waitForFunction(() => document.querySelector('pre')?.textContent.includes('<tag>.*'))
    result = await sample('.*')
    assert.equal(result.count, '1 match', 'Search treats regular expression punctuation literally')
    assert(result.visible)
    assert.equal(await pre.locator('tag').count(), 0, 'Response text must not become HTML')
    assert.equal(await page.evaluate(() => window.bodyParses), 0, 'Raw mode should skip JSON formatting')

    // Switch with an active query, then change the count without sending again.
    for (const [lang, placeholder, one, many, zero] of [
      ['fr', 'Rechercher dans le corps de la réponse', '1 résultat', '2 résultats', '0 résultat'],
      ['es', 'Buscar en el cuerpo de la respuesta', '1 coincidencia', '2 coincidencias', '0 coincidencias'],
      ['en', 'Search response body', '1 match', '2 matches', '0 matches'],
    ]) {
      await page.locator('[aria-controls="sidebar-language-menu"]').click()
      await page.locator('#sidebar-language-menu button[lang="' + lang + '"]').click()
      search = page.getByPlaceholder(placeholder)
      assert.equal(await search.inputValue(), '.*')
      assert.equal(await search.evaluate(el => el.parentElement.textContent.trim()), one)
      assert.equal((await sample('two')).count, many)
      assert.equal((await sample('missing')).count, zero)
      assert.equal((await sample('.*')).count, one)
    }
    assert.deepEqual(errors, [])
  } finally {
    await browser.close()
  }
}

;(async () => { for (const engine of [chromium, webkit]) await exercise(engine) })()
  .catch(error => { console.error(error); process.exitCode = 1 })
