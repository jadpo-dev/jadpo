// Holds pages Jadpo drew to being quick to load and usable by everyone
// (area 22, "Made for everyone"). It is given a folder of them,
// opens each in a headless Chrome and prints what is wrong with it. A page
// with a .json file beside it, what an app that asks is told, says the same in
// both ("A page as data").
//
// Nothing here is timed, so a busy machine changes no answer: what makes a
// page slow is counted instead (what it is sent, what it waits for, what
// moves it about).
//
//   node check.mjs <folder of .html files>
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gunzipSync, gzipSync } from 'node:zlib';
import { launch } from '../../../jadpo-runtime/tests/page_script/chrome.mjs';

const ROOT = fileURLToPath(new URL('../../../../', import.meta.url));
const HTTP = join(ROOT, 'crates/jadpo-runtime/src/http');

// axe-core, which knows the rules of WCAG a machine can check. It is fetched
// from npm once, and kept only when it is the file named here. `AXE` names a
// copy to use instead.
const AXE = '4.14.1';
const INTEGRITY = 'FHfa+lmNjQZfJz1q8wKqIDwC6DExcHt/pkjNQb09a3NPjCKg2rhu5qb2S4r76ASyFNNtuFooJpZe37OgudVGtQ==';

// The most a page may be sent as, compressed, before its pictures: its
// first ten round trips' worth on a slow phone connection.
const MOST = 60_000;
// The most of it that is style, which nothing shows before it is read.
const MOST_STYLE = 20_000;

/** The file `name` of the `tar` archive in `bytes`. */
function fileIn(bytes, name) {
  for (let at = 0; at + 512 <= bytes.length;) {
    const text = (from, to) => bytes.toString('latin1', at + from, at + to).split('\0')[0];
    const size = parseInt(text(124, 136), 8) || 0;
    if (text(0, 100) === name) return bytes.subarray(at + 512, at + 512 + size);
    at += 512 + Math.ceil(size / 512) * 512;
  }
  throw new Error(`the archive holds no ${name}`);
}

async function axe() {
  if (process.env.AXE) return readFileSync(process.env.AXE, 'utf8');
  const kept = join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'tools', `axe-core-${AXE}.min.js`);
  if (existsSync(kept)) return readFileSync(kept, 'utf8');
  const url = `https://registry.npmjs.org/axe-core/-/axe-core-${AXE}.tgz`;
  const answer = await fetch(url, { signal: AbortSignal.timeout(60_000) });
  if (!answer.ok) throw new Error(`${url} answered ${answer.status}`);
  const bytes = Buffer.from(await answer.arrayBuffer());
  const got = createHash('sha512').update(bytes).digest('base64');
  if (got !== INTEGRITY) throw new Error(`${url} has SHA-512 ${got}, not ${INTEGRITY}; nothing was kept`);
  const script = fileIn(gunzipSync(bytes), 'package/axe.min.js');
  mkdirSync(dirname(kept), { recursive: true });
  // Two tests may fetch it at once: each puts a whole file in place.
  const part = `${kept}.${process.pid}`;
  writeFileSync(part, script);
  renameSync(part, kept);
  return script.toString('utf8');
}

/** What is wrong with how much `html` sends. */
function weighed(html) {
  const wrong = [];
  const sent = (text) => gzipSync(text, { level: 6 }).length;
  const all = sent(html);
  if (all > MOST) wrong.push(`it is ${all} bytes compressed, over ${MOST}`);
  const style = sent([...html.matchAll(/<style[^>]*>([^]*?)<\/style>/g)].map(([, held]) => held).join('\n'));
  if (style > MOST_STYLE) wrong.push(`its style is ${style} bytes compressed, over ${MOST_STYLE}`);
  return wrong;
}

// Everything below runs in the page.

/** What the page waits for, loads from elsewhere or is moved about by. */
async function loads() {
  const wrong = [];
  const said = (el) => el.outerHTML.slice(0, 160);
  for (const el of document.querySelectorAll('script[src]')) {
    const late = el.defer || el.async || el.type === 'module';
    // One at the end of the page holds nothing up.
    if (!late && el.compareDocumentPosition(document.querySelector('main') ?? document.body) & Node.DOCUMENT_POSITION_FOLLOWING) {
      wrong.push(`a script the page waits for: ${said(el)}`);
    }
  }
  for (const el of document.querySelectorAll('link[rel~="stylesheet"]')) wrong.push(`a style sheet the page waits for: ${said(el)}`);
  for (const el of document.querySelectorAll('script[src], link[href]:not([rel~="canonical"])')) {
    const to = new URL(el.src || el.href);
    if (to.origin !== location.origin) wrong.push(`loaded from another site: ${said(el)}`);
  }
  // Jadpo's own pictures; an app sizes those in its components itself. Each
  // is given one shape and then another: where its height follows, the page
  // has to have kept some room for it.
  const shape = (width, height) => `data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='${width}' height='${height}'/%3E`;
  for (const el of document.querySelectorAll('img:is(.photo, .picture)')) {
    if (el.hasAttribute('width') && el.hasAttribute('height')) continue;
    if (/\d/.test(getComputedStyle(el).aspectRatio)) continue;
    const { src, loading } = el;
    el.loading = 'eager';
    const heights = [];
    for (const [width, height] of [[300, 100], [100, 300]]) {
      el.src = shape(width, height);
      await el.decode();
      heights.push(el.offsetHeight);
    }
    Object.assign(el, { src, loading });
    if (heights[0] !== heights[1]) wrong.push(`a picture that moves the page as it comes, with no room kept for it: ${said(el)}`);
  }
  return wrong;
}

/** Whether the page has to be scrolled sideways, and by what. */
function sideways() {
  const { scrollWidth, clientWidth } = document.scrollingElement;
  if (scrollWidth <= clientWidth) return [];
  const widest = [...document.querySelectorAll('body *')]
    .filter((el) => el.getBoundingClientRect().right > clientWidth + 1)
    .map((el) => el.outerHTML.slice(0, 120));
  return [`it is ${scrollWidth} wide on a screen of ${clientWidth}: ${widest[0] ?? 'nothing in particular'}`];
}

/** What axe finds: the page as it is, then with each thing that opens open. */
async function reached() {
  const wrong = new Map();
  const run = async (where, how) => {
    const { violations } = await window.axe.run(where, { resultTypes: ['violations'] });
    for (const { id, help, nodes } of violations) {
      for (const { html, any, target } of nodes) {
        // Told once, where it is first met.
        const key = `${id} ${target}`;
        if (!wrong.has(key)) wrong.set(key, `${id}${how}: ${help}: ${html.slice(0, 200)}${any[0] ? ` (${any[0].message})` : ''}`);
      }
    }
  };
  await run(document, '');
  for (const el of document.querySelectorAll('details:not([open])')) el.open = true;
  await run(document, ', unfolded');
  for (const el of document.querySelectorAll('dialog')) {
    if (el.open) el.close();
    el.showModal();
    await run(el, ', in its dialog');
    el.close();
  }
  for (const el of document.querySelectorAll('[popover]')) {
    el.showPopover();
    await run(el, ', in its menu');
    el.hidePopover();
  }
  return [...wrong.values()];
}

/** Where a page drawn as `html` and what an app is told of it, `data`, differ. */
function told(html, data) {
  const wrong = [];
  // A file's address is signed anew each time, for as long as it says.
  const plain = (text) => text.replace(/(\/files\/[^/\s]+\/)[\w.~%-]+/g, '$1').replace(/\s+/g, ' ').trim();
  const doc = new DOMParser().parseFromString(html, 'text/html');
  // What the page's script puts in place of a part as a button is pressed.
  const whole = [doc.documentElement];
  for (const root of whole) whole.push(...[...root.querySelectorAll('template')].map(({ content }) => content));

  const all = [];
  const shown = [];
  // What isn't for its reader, and what is told of it elsewhere.
  const unseen = new Set(['kind', 'url', 'to', 'page', 'language', 'file', 'given', 'component', 'drawn_by', 'laid_out', 'tone', 'look', 'press', 'sends', 'name', 'value', 'at', 'accept', 'question', 'opens', 'live', 'latitude', 'longitude', 'range', 'sorted', 'sorts', 'elsewhere', 'home', 'across', 'up', 'ends', 'most', 'goes_on', 'over']);
  const walk = (held, key) => {
    if (held && typeof held === 'object') {
      for (const [name, one] of Object.entries(held)) {
        if (Array.isArray(held)) walk(one, key);
        // What a component of the app's own draws, it may leave out.
        else walk(one, held.drawn_by ? 'drawn_by' : unseen.has(key) ? key : name);
      }
      return;
    }
    all.push(plain(String(held)));
    if (typeof held !== 'string' || unseen.has(key)) return;
    shown.push(...held.split('\n').map((line) => [key, plain(line)]));
  };
  walk(data, '');
  const exact = new Set(all);
  const has = (text) => exact.has(text) || all.some((one) => one.includes(text));

  // An app's own component says what it likes, and a browser alone has a
  // menu to open, a link past it, small pictures to go to, a map's credit, and
  // a newer page to load.
  const own = '[class^="component-"], [class*=" component-"], .skip, .opens.menu > summary, .photos > ul, .map > small, [data-notice], .filters > summary > span, script, style, title';
  const outside = (el) => !el?.closest(own);
  const seen = [];
  for (const root of whole) {
    const texts = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (texts.nextNode()) {
      const text = plain(texts.currentNode.data);
      seen.push(text);
      if (text && outside(texts.currentNode.parentElement) && !has(text)) wrong.push(`an app isn't told the words: ${text}`);
    }
    for (const el of root.querySelectorAll('*')) seen.push(...[...el.attributes].map(({ value }) => plain(value)));
    for (const el of root.querySelectorAll('a[href]')) {
      if (outside(el) && !exact.has(plain(el.getAttribute('href')))) wrong.push(`an app isn't told of the link: ${el.outerHTML.slice(0, 160)}`);
    }
    for (const el of root.querySelectorAll('[name]:is(input, select, textarea, button)')) {
      if (outside(el) && !exact.has(el.name)) wrong.push(`an app isn't told of the answer: ${el.outerHTML.slice(0, 160)}`);
      if (outside(el) && el.type === 'submit' && !exact.has(plain(el.value))) wrong.push(`an app isn't told of the press: ${el.outerHTML.slice(0, 160)}`);
    }
  }
  const page = seen.join('\n');
  for (const [key, text] of shown) {
    if (!page.includes(text)) wrong.push(`a browser isn't told the ${key}: ${text}`);
  }
  return [...new Set(wrong)];
}

const SCREENS = [
  { name: 'a phone in the light', width: 390, height: 844, scheme: 'light' },
  { name: 'a wide screen in the dark', width: 1280, height: 800, scheme: 'dark' },
];

const folder = process.argv[2];
const data = (name) => name.replace(/html$/, 'json');
const names = readdirSync(folder).filter((name) => name.endsWith('.html')).sort();
if (!names.length) throw new Error(`no pages in ${folder}`);
const script = await axe();

const server = createServer(({ url }, response) => {
  const path = url.split('?')[0].slice(1);
  if (names.includes(path)) {
    response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(readFileSync(join(folder, path)));
  } else if (/^_jadpo\/fields-\w+\.js$/.test(path)) {
    // What makes an answer easier to give changes what is on the page.
    response.writeHead(200, { 'content-type': 'text/javascript' }).end(readFileSync(join(HTTP, 'fields.min.js')));
  } else {
    response.writeHead(404).end();
  }
});
await new Promise((done) => { server.listen(0, '127.0.0.1', done); });
const origin = `http://127.0.0.1:${server.address().port}`;

let bad = 0;
const browser = await launch();
try {
  for (const name of names) {
    const wrong = new Map();
    const say = (found, where) => {
      for (const one of found) wrong.set(one, [...wrong.get(one) ?? [], where]);
    };
    say(weighed(readFileSync(join(folder, name), 'utf8')), 'anywhere');
    for (const { name: where, width, height, scheme } of SCREENS) {
      const tab = await browser.tab({ width, height });
      await tab.call('Emulation.setEmulatedMedia', {
        features: [{ name: 'prefers-color-scheme', value: scheme }, { name: 'prefers-reduced-motion', value: 'reduce' }],
      });
      await tab.open(`${origin}/${name}`);
      await tab.see('document.fonts.ready.then(() => true)');
      if (width === 390 && existsSync(join(folder, data(name)))) {
        const [html, asked] = [name, data(name)].map((one) => readFileSync(join(folder, one), 'utf8'));
        say(await tab.see(`(${told})(${JSON.stringify(html)}, ${asked})`), 'an app');
      }
      say(await tab.see(`(${loads})()`), where);
      say(await tab.see(`(${sideways})()`), where);
      await tab.call('Runtime.evaluate', { expression: script });
      say(await tab.see(`(${reached})()`), where);
      if (width === 390) {
        // The narrowest a page is held to, which is also a wide one at 400%.
        await tab.call('Emulation.setDeviceMetricsOverride', { width: 320, height, deviceScaleFactor: 1, mobile: false });
        say(await tab.see(`(${sideways})()`), 'the narrowest screen');
      }
      await tab.close();
    }
    if (!wrong.size) continue;
    bad += 1;
    console.log(`\n${name}`);
    for (const [one, where] of wrong) console.log(`  ${one} [${where.join(', ')}]`);
  }
} finally {
  await browser.close();
  server.close();
}
console.log(`${bad ? `\n${bad} of ` : 'nothing is wrong with '}${names.length} pages${bad ? ' have something wrong' : ''}`);
process.exitCode = bad ? 1 : 0;
