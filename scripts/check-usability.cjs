// Optional browser smoke test of the production UI. See docs/QUALITY_GATE.md.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { chromium, webkit } = require('playwright')

const origin = 'https://workbench.test'
const dist = path.resolve(__dirname, '../dist')
const cases = [
  ['es', 'Enviar', 'Modo de ordenador compartido', 'Guardar solicitud', 'Guardar', 'Primeros pasos'],
  ['fr', 'Envoyer', 'Mode ordinateur partagé', 'Enregistrer la requête', 'Enregistrer', 'Premiers pas'],
  ['de', 'Senden', 'Modus für gemeinsam genutzte Computer', 'Anfrage speichern', 'Speichern', 'Erste Schritte'],
  ['ja', '送信', '共有コンピューターモード', 'リクエストを保存', '保存', 'はじめに'],
  ['zh', '发送', '共享电脑模式', '保存请求', '保存', '入门'],
  ['en', 'Send', 'Shared-computer mode', 'Save Request', 'Save', 'Getting Started'],
]

async function exercise(engine) {
  const browser = await engine.launch()
  const errors = []
  try {
    const page = await browser.newPage({ viewport: { width: 900, height: 600 } })
    page.setDefaultTimeout(4000)
    page.on('pageerror', e => errors.push(e.message))
    await page.route('**/*', route => {
      const url = new URL(route.request().url())
      const file = path.resolve(dist, '.' + (url.pathname === '/' ? '/index.html' : url.pathname))
      if (url.origin !== origin || !file.startsWith(dist + path.sep) || !fs.existsSync(file)) return route.abort()
      return route.fulfill({ path: file })
    })
    await page.addInitScript(() => {
      window.saves = []
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        unregisterCallback() {},
        async invoke(cmd, args) {
          if (cmd === 'list_collections' && window.holdNextCollections) {
            window.holdNextCollections = false
            return new Promise((resolve, reject) => {
              window.releaseCollections = fail => fail ? reject('obsolete collection error') : resolve([])
            })
          }
          if (cmd === 'get_app_version') return '0.4.1'
          if (cmd === 'create_collection') return { id: 'group', name: args.name, parent_id: null }
          if (cmd === 'create_request') {
            window.saves.push(args)
            return { id: 'saved' }
          }
          if (cmd === 'send_request') return { status: 200, status_text: 'OK', time_ms: 1, size_bytes: 2, headers: {}, body: '{}' }
          return []
        }
      }
    })
    await page.goto(origin)
    // A collection response belongs to the REST view that requested it. Navigation
    // must cancel the pending dialog even when the user returns before the reply.
    await page.locator('#welcome-offline').click()
    const nav = label => page.locator('nav [aria-label="' + label + '"]')
    const saveEnglish = page.getByRole('button', { name: 'Save', exact: true })
    async function startSave() {
      await page.evaluate(() => { window.holdNextCollections = true; window.releaseCollections = null })
      await saveEnglish.click()
      await page.waitForFunction(() => typeof window.releaseCollections === 'function')
    }
    async function finishSave(fail = false) {
      await page.evaluate(async fail => {
        window.releaseCollections(fail)
        // Allow the resolved IPC promise and the resulting UI update to settle.
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))
      }, fail)
      assert.equal(await page.locator('dialog[open]').count(), 0, 'Navigation must discard the pending save dialog')
      assert.equal(await page.getByText('obsolete collection error', { exact: false }).count(), 0)
    }
    for (const returnBeforeReply of [false, true]) {
      await startSave()
      await nav('Settings').click()
      await page.locator('#privacy-heading').waitFor()
      if (returnBeforeReply) await nav('REST').click()
      await finishSave()
      if (!returnBeforeReply) await nav('REST').click()
      assert.equal(await page.locator('dialog[open]').count(), 0, 'Returning to REST must not show a stale dialog')
    }
    for (const fail of [false, true]) {
      await startSave()
      await page.keyboard.press('Control+n')
      await page.getByRole('button', { name: /GET Local example/ }).click()
      await finishSave(fail)
    }
    await nav('Settings').click()
    await page.keyboard.press('Control+s')
    await page.getByRole('dialog', { name: 'Save Request' }).waitFor()
    await page.keyboard.press('Escape')
    await page.evaluate(() => localStorage.clear())
    await page.reload()
    const trigger = page.locator('[aria-controls="sidebar-language-menu"]')
    const menu = page.locator('#sidebar-language-menu')
    await trigger.focus()
    await page.keyboard.press('Enter')
    await page.waitForSelector('#sidebar-language-menu [aria-pressed=true]:focus')
    for (const [width, height] of [[900, 600], [1024, 768], [1279, 720], [1280, 800], [900, 600]]) {
      await page.setViewportSize({ width, height })
      const hits = await menu.locator('button').evaluateAll(options => options.map(button => {
        const r = button.getBoundingClientRect()
        return r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight &&
          [r.left + 12, r.right - 12].every(x => button.contains(document.elementFromPoint(x, r.y + r.height / 2)))
      }))
      assert.deepEqual(hits, Array(6).fill(true), 'Every language must be visible and clickable at ' + width)
    }
    await page.keyboard.press('Escape')
    await menu.waitFor({ state: 'hidden' })
    assert(await trigger.evaluate(b => b === document.activeElement))
    await trigger.click()
    await page.locator('h1').first().click()
    await menu.waitFor({ state: 'hidden' })
    for (const [locale, send, prefs, title, save, collection] of cases) {
      await trigger.click()
      await menu.locator('button[lang="' + locale + '"]').click({ delay: 80 })
      await page.waitForFunction(lang => localStorage.getItem('900api-locale') === lang, locale)
      await page.waitForFunction(lang => document.documentElement.lang === lang, locale)
      await page.locator('#welcome-offline ~ button').click()
      assert((await page.locator('#privacy-heading').innerText()).includes(prefs), locale + ' settings')
      await page.reload()
      await page.locator('#welcome-offline').click()
      assert.equal(await page.locator('html').getAttribute('lang'), locale)
      await page.getByRole('button', { name: send, exact: true }).click()
      await page.getByText('200 OK', { exact: true }).waitFor()
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 900)
      assert(!await page.locator('body').innerText().then(s => /(?:rest|menu|tree|prefs|rail)\.\w+|\{count\}/.test(s)))
      const saveButton = page.getByRole('button', { name: save, exact: true })
      await saveButton.click()
      const dialog = page.getByRole('dialog', { name: title, exact: true })
      await dialog.waitFor()
      const box = await dialog.boundingBox()
      assert(box && box.x >= 0 && box.y >= 0 && box.x + box.width <= 900 && box.y + box.height <= 600)
      assert.equal(await dialog.locator('#new-collection-name').inputValue(), collection)
      const name = dialog.locator('#save-name-input')
      assert(await name.evaluate(input => input === document.activeElement))
      const originalName = await name.inputValue()
      await name.fill('Discard this rename')
      await page.keyboard.press('Escape')
      await dialog.waitFor({ state: 'hidden' })
      await saveButton.click()
      assert.equal(await name.inputValue(), originalName)
      assert.deepEqual(await page.evaluate(() => window.saves), [])
      await name.fill('  ')
      assert(await dialog.locator('[type="submit"]').isDisabled())
      await name.fill('Project 42')
      await name.press('Enter')
      await dialog.waitFor({ state: 'hidden' })
      assert.deepEqual(await page.evaluate(() => window.saves.map(s => s.name)), ['Project 42'])
      await trigger.click()
      await menu.locator('button[lang="' + (locale === 'en' ? 'fr' : 'en') + '"]').click()
      assert.equal(await page.locator('input').evaluateAll(xs => xs.filter(x => x.value === 'Project 42').length), 1)
      await page.evaluate(() => localStorage.clear())
      await page.reload()
    }
    assert.deepEqual(errors, [])
    console.log(engine.name(), 'passed chooser, privacy links, six localized send/save flows and preserved names')
  } finally {
    await browser.close()
  }
}

async function main() {
  for (const engine of [chromium, webkit]) await exercise(engine)
}
main().catch(error => { console.error(error); process.exitCode = 1 })
