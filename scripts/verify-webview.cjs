'use strict';

const { chromium } = require('playwright-core');

const [phase, port, ...extra] = process.argv.slice(2);
if (!['first', 'restart'].includes(phase) || !/^\d{1,5}$/.test(port ?? '') ||
    Number(port) < 1 || Number(port) > 65535 || extra.length) {
  console.error('Usage: node verify-webview.cjs first|restart PORT');
  process.exit(2);
}

const localExampleUrl = '900api://local-example/hello';
const requestName = 'Local example';
const collectionName = 'Getting Started';
const started = Date.now();
let stage = 'connect to WebView2';
let pageErrors = 0;

const deadline = setTimeout(() => {
  console.error(`FAIL ${phase} | ${stage} | 150-second deadline | page errors: ${pageErrors}`);
  process.exit(1);
}, 150_000);

function setStage(label) {
  stage = label;
}

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function connect() {
  const endpoint = `http://127.0.0.1:${Number(port)}`;
  let last = -1;
  while (Date.now() - started < 100_000) {
    try {
      const response = await fetch(endpoint + '/json/version', { signal: AbortSignal.timeout(2000) });
      const { webSocketDebuggerUrl } = await response.json();
      const ws = new URL(webSocketDebuggerUrl);
      if (!['localhost', '127.0.0.1'].includes(ws.hostname) || ws.port !== port) {
        throw new Error('Unexpected WebView endpoint');
      }
      console.log('Local WebView2 listener available');
      return await chromium.connectOverCDP(ws.href, { timeout: 6000 });
    } catch (error) {
      const bucket = Math.floor((Date.now() - started) / 10000);
      if (last !== bucket) {
        console.log('Waiting for local WebView2', bucket * 10, 'seconds', error.cause?.code || error.name);
        last = bucket;
      }
      await delay(750);
    }
  }
  throw new Error('CDP connection unavailable');
}

async function appPage(browser) {
  const end = Date.now() + 20_000;
  while (Date.now() < end) {
    for (const context of browser.contexts()) {
      for (const candidate of context.pages()) {
        // The packaged Windows app serves its UI from Tauri's local protocol.
        if (/^(?:https?:\/\/tauri\.localhost|tauri:\/\/localhost)(?:\/|$)/.test(candidate.url())) {
          return candidate;
        }
      }
    }
    await delay(200);
  }
  throw new Error('Packaged Tauri UI target unavailable');
}

async function waitForInputValue(input, expected) {
  await input.waitFor({ state: 'visible' });
  const end = Date.now() + 5_000;
  while (Date.now() < end) {
    if (await input.inputValue({ timeout: 1_000 }) === expected) return;
    await delay(100);
  }
  throw new Error('Expected editor value not shown');
}

async function sendOffline(page) {
  setStage('verify local example URL');
  const url = page.getByPlaceholder('https://api.example.com/endpoint', { exact: true });
  await waitForInputValue(url, localExampleUrl);
  const success = page.getByText('200 OK', { exact: true });
  setStage('send local example');
  if (await success.isVisible()) throw new Error('A previous result is still visible');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  setStage('verify fresh 200 OK');
  await success.waitFor({ state: 'visible', timeout: 10_000 });
  await page.getByTitle('Copy raw response body', { exact: true }).waitFor({ state: 'visible' });
}

async function savedRequestRow(page) {
  setStage('locate Getting Started collection');
  const rail = page.locator('#workspace-rail');
  if (!await rail.isVisible()) {
    await page.getByTitle('Show sidebar', { exact: true }).click();
  }
  const collectionLabel = rail.getByText(collectionName, { exact: true });
  await collectionLabel.waitFor({ state: 'visible' });
  const collection = rail.locator('div.mb-1').filter({ has: page.getByText(collectionName, { exact: true }) });
  const request = collection.getByText(requestName, { exact: true });
  setStage('expand Getting Started and locate saved request');
  if (!await request.isVisible()) {
    await collection.getByTitle('Expand collection', { exact: true }).click();
  }
  await request.waitFor({ state: 'visible' });
  return request;
}

async function verify() {
  const browser = await connect();
  setStage('find packaged 900API page');
  const page = await appPage(browser);
  page.setDefaultTimeout(6_000);
  page.on('pageerror', () => { pageErrors += 1; });

  if (phase === 'first') {
    setStage('open Try offline');
    await page.getByRole('button', { name: 'Try offline', exact: true }).click();
    await sendOffline(page);
    setStage('open Save Request dialog');
    await page.getByTitle('Save to collection', { exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Save Request', exact: true });
    await dialog.waitFor({ state: 'visible' });
    setStage('verify first-run save defaults');
    await waitForInputValue(dialog.getByLabel('Name', { exact: true }), requestName);
    await waitForInputValue(dialog.getByLabel('New collection name', { exact: true }), collectionName);
    setStage('save request');
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await dialog.waitFor({ state: 'hidden' });
    await savedRequestRow(page);
    console.log('PASS first | local example returned 200 OK and was saved in Getting Started');
  } else {
    const request = await savedRequestRow(page);
    setStage('open the persisted request from the collection');
    await request.click();
    await waitForInputValue(page.getByRole('textbox', { name: 'Request name', exact: true }), requestName);
    await sendOffline(page);
    console.log('PASS restart | saved request reopened from Getting Started and returned 200 OK');
  }
}

verify().then(
  () => {
    clearTimeout(deadline);
    // Exiting this client closes its CDP connection. The native app owns the WebView.
    process.exit(0);
  },
  (error) => {
    clearTimeout(deadline);
    const reason = error?.name === 'TimeoutError' ? 'UI or connection timeout' : 'check failed';
    console.error(`FAIL ${phase} | ${stage} | ${reason} | page errors: ${pageErrors}`);
    process.exit(1);
  },
);
