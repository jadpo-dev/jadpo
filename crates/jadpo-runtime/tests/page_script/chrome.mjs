// A headless Chrome driven over its DevTools protocol with Node alone, for
// the tests of the script Jadpo's pages carry (area 22, "Pages with a
// script"). GitHub's runners have Chrome; `CHROME` names another. Each
// browser has a throwaway profile, deleted when it closes.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const PLACES = [
  process.env.CHROME,
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/usr/bin/google-chrome',
  '/usr/bin/google-chrome-stable',
  '/usr/bin/chromium',
];

export const wait = (ms) => new Promise((done) => { setTimeout(done, ms); });

// Waits for `check` to give something true, and gives it back.
export async function until(check, what = String(check), limit = 10_000) {
  const end = Date.now() + limit;
  for (;;) {
    const got = await check();
    if (got) return got;
    if (Date.now() > end) throw new Error(`waited too long for: ${what}`);
    await wait(20);
  }
}

export async function launch() {
  const program = PLACES.find((place) => place && existsSync(place));
  if (!program) throw new Error('No Chrome was found: name one in CHROME.');
  const profile = mkdtempSync(join(tmpdir(), 'jadpo-page-script-'));
  const child = spawn(program, [
    '--headless=new',
    '--remote-debugging-port=0',
    `--user-data-dir=${profile}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-background-networking',
    '--disable-extensions',
    '--use-mock-keychain',
    '--password-store=basic',
    'about:blank',
  ], { stdio: ['ignore', 'ignore', 'pipe'] });
  const ended = new Promise((done) => { child.once('exit', done); });
  const address = await new Promise((found, failed) => {
    let said = '';
    child.stderr.on('data', (bytes) => {
      said += bytes;
      const at = said.match(/DevTools listening on (\S+)/);
      if (at) found(at[1]);
    });
    child.once('error', failed);
    child.once('exit', () => failed(new Error(`Chrome didn't start: ${said}`)));
  });

  const socket = new WebSocket(address);
  await new Promise((done, failed) => {
    socket.onopen = done;
    socket.onerror = failed;
  });
  const waiting = new Map();
  const heard = new Set();
  let count = 0;
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (!message.id) {
      for (const hear of heard) hear(message);
      return;
    }
    const { done, failed } = waiting.get(message.id);
    waiting.delete(message.id);
    if (message.error) failed(new Error(message.error.message));
    else done(message.result);
  };
  const send = (method, params = {}, sessionId) => new Promise((done, failed) => {
    count += 1;
    waiting.set(count, { done, failed });
    socket.send(JSON.stringify({ id: count, method, params, sessionId }));
  });

  // A tab of its own, sharing nothing with any other.
  async function tab({ script = true, before, width = 1000, height = 700 } = {}) {
    const { browserContextId } = await send('Target.createBrowserContext');
    const { targetId } = await send('Target.createTarget', { url: 'about:blank', browserContextId });
    const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
    const call = (method, params) => send(method, params, sessionId);
    const problems = [];
    let loads = 0;
    const hear = (message) => {
      if (message.sessionId !== sessionId) return;
      const { method, params } = message;
      if (method === 'Page.loadEventFired') loads += 1;
      if (method === 'Runtime.exceptionThrown') problems.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
      if (method === 'Log.entryAdded' && params.entry.source === 'security') problems.push(params.entry.text);
    };
    heard.add(hear);
    await Promise.all(['Page', 'Runtime', 'Log'].map((part) => call(`${part}.enable`)));
    await call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
    if (!script) await call('Emulation.setScriptExecutionDisabled', { value: true });
    if (before) await call('Page.addScriptToEvaluateOnNewDocument', { source: before });

    const here = {
      call,
      problems,
      loads: () => loads,
      // What `code`, an expression, is on the page.
      async see(code) {
        const { result, exceptionDetails } = await call('Runtime.evaluate', { expression: code, awaitPromise: true, returnByValue: true, userGesture: true });
        if (exceptionDetails) throw new Error(`${code}: ${exceptionDetails.exception?.description ?? exceptionDetails.text}`);
        return result.value;
      },
      // Waits for `code` to be true, whatever page is there by then.
      sees: (code) => until(() => here.see(code).catch(() => false), code),
      async open(url) {
        const before = loads;
        await call('Page.navigate', { url });
        await until(() => loads > before, `${url} to load`, 60_000);
      },
      async loaded(work) {
        const before = loads;
        await work();
        await until(() => loads > before, 'another page to load');
      },
      async click(selector) {
        const at = await here.see(`(() => {
          const el = document.querySelector(${JSON.stringify(selector)});
          el.scrollIntoView({ block: 'nearest', behavior: 'instant' });
          const box = el.getBoundingClientRect();
          return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
        })()`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await call('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 });
        }
      },
      type: (text) => call('Input.insertText', { text }),
      async key(key, code = key, windowsVirtualKeyCode = 0, text = undefined) {
        for (const type of ['keyDown', 'keyUp']) {
          await call('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode, text: type === 'keyDown' ? text : undefined });
        }
      },
      tab: () => here.key('Tab', 'Tab', 9),
      enter: () => here.key('Enter', 'Enter', 13, '\r'),
      async picture() {
        const { data } = await call('Page.captureScreenshot', { format: 'png' });
        return Buffer.from(data, 'base64');
      },
      async close() {
        heard.delete(hear);
        await send('Target.disposeBrowserContext', { browserContextId });
      },
    };
    return here;
  }

  return {
    tab,
    async close() {
      // One that never goes by itself would hold the tests up for good.
      const stop = setTimeout(() => child.kill('SIGKILL'), 5000);
      send('Browser.close').catch(() => {});
      await ended;
      clearTimeout(stop);
      socket.close();
      rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
    },
  };
}
