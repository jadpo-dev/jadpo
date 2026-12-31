// The script that puts a page's places on a map (`src/http/map.js`; area 22,
// "A map on a page"), run in a real Chrome on what `src/http/map.rs` draws,
// which `jadpo-cli`'s `drawn_maps.rs` holds to being drawn so. A small library
// stands in for MapLibre, so no test asks another site for anything:
//
//   node --test crates/jadpo-runtime/tests/page_script/map.test.mjs
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { launch, wait } from './chrome.mjs';

const read = (name) => readFileSync(new URL(`../../src/http/${name}`, import.meta.url), 'utf8');
const hash = (text) => `sha256-${createHash('sha256').update(text).digest('base64')}`;
const [MAP, PAGE, LOOK] = ['map.min.js', 'page.min.js', 'look.css'].map(read);

// It says what it was asked for, and does what `window.goes` says.
const LIBRARY = `
class Bounds { all = []; extend(at) { this.all.push(at); } contains() { return false; } }
class Drawn {
  heard = {};
  touchZoomRotate = { disableRotation() {} };
  keyboard = { disableRotation() {} };
  constructor(options) {
    if (window.goes === 'no drawing') throw new Error('No WebGL');
    window.map = this;
    this.options = options;
    this.canvas = document.createElement('canvas');
    this.canvas.tabIndex = 0;
    options.container.append(this.canvas);
    setTimeout(() => {
      if (window.goes === 'no style') return this.tell('error', { error: new Error('No answer') });
      this.tell('style.load');
      this.tell('error', { error: new Error('One tile') });
      this.tell('load');
    });
  }
  on(name, work) { (this.heard[name] ??= []).push(work); }
  once(name, work) { this.on(name, work); }
  tell(name, about) { for (const work of this.heard[name] ?? []) work(about); }
  getZoom() { return 11.4; }
  getBounds() { return new Bounds(); }
  easeTo(to) { window.eased = to; }
  panTo(to) { window.panned = to; }
  setStyle(style) { window.styled = style; }
  remove() { window.removed = true; }
}
class Marker {
  constructor({ element }) { this.element = element; element.classList.add('maplibregl-marker'); }
  setLngLat(at) { this.element.dataset.put = at.join(); return this; }
  addTo(map) { map.options.container.append(this.element); return this; }
}
globalThis.jadpoMapLibrary = { Map: Drawn, Marker, LngLatBounds: Bounds, setWorkerUrl(url) { window.worker = url; } };
`;

const escape = (text) => text.replaceAll('&', '&amp;').replaceAll('"', '&quot;');
const given = (library) => escape(JSON.stringify({
  library,
  hash: hash(LIBRARY),
  worker: '/worker.js',
  light: 'https://maps.test/light',
  dark: 'https://maps.test/dark',
  words: { shown: 'Map', in: 'Zoom in', out: 'Zoom out' },
}));
const drawn = (library) => `<div class="map" data-start="map" data-given="${given(library)}"><p>Open a map</p><ul><li><a href="https://elsewhere.test/1" rel="noreferrer" data-at="-3.19,55.94" data-to="/shops/1">Old Town</a></li><li><a href="https://elsewhere.test/2" rel="noreferrer" data-at="-3.16,55.97">Leith &amp; Shore</a></li></ul><small lang="en" hidden><a href="https://maps.test">Who made it</a></small></div>`;

let chrome;
let server;
let site;
let asked;
before(async () => {
  server = createServer((request, response) => {
    asked.push(request.url);
    const files = { '/map.js': MAP, '/page.js': PAGE, '/library.js': LIBRARY };
    if (files[request.url]) {
      response.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8' });
      response.end(files[request.url]);
      return;
    }
    if (request.url === '/missing.js') {
      response.writeHead(404);
      response.end();
      return;
    }
    response.writeHead(200, {
      'content-type': 'text/html; charset=utf-8',
      'jadpo-page': 'one',
      'content-security-policy': `default-src 'none'; style-src '${hash(LOOK)}'; font-src 'self'; form-action 'self'; script-src '${hash(MAP)}' '${hash(LIBRARY)}' '${hash(PAGE)}'; connect-src 'self'; worker-src 'self'`,
    });
    const words = ['sending', 'lost', 'waiting', 'stale', 'changed', 'updated'].map((word) => ` data-${word}="${word}"`).join('');
    const above = request.url === '/far' ? '<p>Down.</p>'.repeat(200) : '';
    const library = request.url === '/lost' ? '/missing.js' : '/library.js';
    response.end(`<!doctype html><html lang="en-GB"><head><meta charset="utf-8"><title>Shops</title><style>${LOOK}</style></head><body><main><h1>Shops</h1>${above}${drawn(library)}</main><div data-notice${words}><div role="status"><p></p><p data-report></p></div><button type="button" hidden>Load it</button></div><script src="/page.js" integrity="${hash(PAGE)}" data-page="one" defer></script><script src="/map.js" integrity="${hash(MAP)}" defer></script></body></html>`);
  });
  await new Promise((done) => { server.listen(0, '127.0.0.1', done); });
  site = `http://127.0.0.1:${server.address().port}`;
  chrome = await launch();
});
after(async () => {
  await chrome?.close();
  server.closeAllConnections();
  await new Promise((done) => { server.close(done); });
});

async function on(work, path = '/', goes = '') {
  asked = [];
  const tab = await chrome.tab({ before: `window.goes = ${JSON.stringify(goes)}` });
  try {
    await tab.open(site + path);
    await work(tab);
    assert.deepEqual(tab.problems, []);
  } finally {
    await tab.close();
  }
}
const DRAWN = `document.querySelector('.map').hasAttribute('data-drawn')`;
const LINKS = `[...document.querySelectorAll('.map li a')].map((link) => link.checkVisibility())`;

test('each place is a pin that leads where the page says, and the maker is named', () => on(async (tab) => {
  await tab.sees(DRAWN);
  assert.deepEqual(
    await tab.see(`[...document.querySelectorAll('.maplibregl-marker')].map((pin) => [pin.textContent, pin.getAttribute('href'), pin.dataset.put])`),
    [['Old Town', '/shops/1', '-3.19,55.94'], ['Leith & Shore', 'https://elsewhere.test/2', '-3.16,55.97']],
  );
  assert.deepEqual(await tab.see(LINKS), [false, false]);
  assert.equal(await tab.see(`document.querySelector('.map small').checkVisibility()`), true);
  assert.equal(await tab.see('window.worker'), `${site}/worker.js`);
  assert.deepEqual(await tab.see('window.map.options.bounds.all'), [[-3.19, 55.94], [-3.16, 55.97]]);
  assert.equal(await tab.see(`window.map.options.locale['Map.Title']`), 'Map');
}));

test('it is reached and moved by the keyboard', () => on(async (tab) => {
  await tab.sees(DRAWN);
  const at = () => tab.see(`document.activeElement.ariaLabel || document.activeElement.textContent || document.activeElement.localName`);
  const seen = [];
  for (let press = 0; press < 5; press += 1) {
    await tab.tab();
    seen.push(await at());
  }
  assert.deepEqual(seen, ['canvas', 'Old Town', 'Leith & Shore', 'Zoom in', 'Zoom out']);
  // A pin that is out of sight is brought into it.
  assert.deepEqual(await tab.see('window.panned'), [-3.16, 55.97]);
  await tab.enter();
  assert.deepEqual(await tab.see('window.eased'), { zoom: 10 });
}));

for (const [goes, path] of [['no drawing', '/'], ['no style', '/'], ['', '/lost']]) {
  test(`its places stay as links: ${goes || 'no library'}`, () => on(async (tab) => {
    if (path === '/lost') while (!asked.includes('/missing.js')) await wait(20);
    await wait(150);
    assert.equal(await tab.see(DRAWN), false);
    assert.deepEqual(await tab.see(LINKS), [true, true]);
    assert.equal(await tab.see(`document.querySelectorAll('.map > div').length`), 0);
    tab.problems.length = 0; // Chrome logs a file that isn't there.
  }, path, goes));
}

test('nothing is fetched for a map nobody has scrolled to', () => on(async (tab) => {
  await wait(200);
  assert.equal(asked.includes('/library.js'), false);
  await tab.see(`document.querySelector('.map').scrollIntoView()`);
  await tab.sees(DRAWN);
}, '/far'));

test('it changes with the light, and stays while the page brings itself up to date', () => on(async (tab) => {
  await tab.sees(DRAWN);
  const scheme = (value) => tab.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value }] });
  const other = await tab.see(`matchMedia('(prefers-color-scheme: dark)').matches`) ? 'light' : 'dark';
  await scheme(other);
  await tab.sees(`window.styled === 'https://maps.test/${other}'`);
  await tab.see(`window.box = document.querySelector('.map'); jadpo.refresh()`);
  await wait(300);
  assert.equal(await tab.see(`window.box.isConnected && !window.removed`), true);
  await tab.see(`window.box.remove(); jadpo.refresh()`);
  await tab.sees('window.removed === true');
}));
