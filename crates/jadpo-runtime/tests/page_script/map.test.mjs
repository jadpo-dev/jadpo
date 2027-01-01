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
class Bounds { all = []; extend(at) { this.all.push(at); } contains() { return !!window.inView; } }
class Drawn {
  heard = {};
  touchZoomRotate = { disableRotation() {} };
  keyboard = { disableRotation() {} };
  constructor(options) {
    if (window.goes === 'no drawing') throw new Error('No WebGL');
    window.map = this;
    window.maps = (window.maps ?? 0) + 1;
    this.options = options;
    this.canvas = document.createElement('canvas');
    this.canvas.tabIndex = 0;
    this.holder = document.createElement('div');
    this.holder.append(this.canvas);
    options.container.append(this.holder);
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
  getCanvas() { return this.canvas; }
  easeTo(to) { window.eased = to; }
  fitBounds(bounds) { (window.fitted ??= []).push(bounds.all); }
  panTo(to) { window.panned = to; }
  setStyle(style) { window.styled = style; }
  remove() { window.removed = true; }
}
class Marker {
  constructor({ element }) { this.element = element; element.classList.add('maplibregl-marker'); }
  setLngLat(at) {
    [this.at, this.element.dataset.put] = [at, at.join()];
    ((window.went ??= {})[this.element.textContent] ??= []).push(at);
    return this;
  }
  getLngLat() { return { lng: this.at[0], lat: this.at[1] }; }
  addTo(map) { map.holder.append(this.element); return this; }
  remove() { this.element.remove(); return this; }
}
globalThis.jadpoMapLibrary = { Map: Drawn, Marker, LngLatBounds: Bounds, setWorkerUrl(url) { window.worker = url; } };
`;

const escape = (text) => text.replaceAll('&', '&amp;').replaceAll('"', '&quot;');
const given = (library, more) => escape(JSON.stringify({
  ...more,
  library,
  hash: hash(LIBRARY),
  worker: '/worker.js',
  light: 'https://maps.test/light',
  dark: 'https://maps.test/dark',
  words: { shown: 'Map', in: 'Zoom in', out: 'Zoom out' },
}));
const SHOPS = [['Old Town', '-3.19,55.94', '/shops/1'], ['Leith &amp; Shore', '-3.16,55.97']];
// The map of `places`, each a name, where it is and the page it opens, and the
// rows under it.
const drawn = (library, places, more) => {
  if (!places.length) return '<p>No shops.</p>';
  const link = ([name, at, to], nth) => `<li><a href="https://elsewhere.test/${nth + 1}" rel="noreferrer" data-at="${at}"${to ? ` data-to="${to}"` : ''}>${name}</a></li>`;
  const row = ([name, , to]) => (to ? `<li><a href="${to}">${name}</a></li>` : '');
  return `<div class="map" data-start="map" data-given="${given(library, more)}"><p>Open a map</p><ul>${places.map(link).join('')}</ul><small lang="en" hidden><a href="https://maps.test">Who made it</a></small></div><ul class="rows">${places.map(row).join('')}</ul>`;
};

let chrome;
let server;
let site;
let asked;
let shops; // What the page shows when it is next asked for.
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
    response.end(`<!doctype html><html lang="en-GB"><head><meta charset="utf-8"><title>Shops</title><style>${LOOK}</style></head><body><main><h1>Shops</h1>${above}${drawn(library, shops, request.url === '/own' ? { as_it_is: true } : {})}</main><div data-notice${words}><div role="status"><p></p><p data-report></p></div><button type="button" hidden>Load it</button></div><script src="/page.js" integrity="${hash(PAGE)}" data-page="one" defer></script><script src="/map.js" integrity="${hash(MAP)}" defer></script></body></html>`);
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

async function on(work, path = '/', goes = '', first = SHOPS) {
  asked = [];
  shops = first;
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

// Only Jadpo's own choice of map is made lighter on a dark page.
for (const [path, filter] of [['/', 'brightness(1.9)'], ['/own', 'none']]) {
  test(`on a dark page ${path} has its canvas with the filter ${filter}`, () => on(async (tab) => {
    await tab.sees(DRAWN);
    const seen = async (value) => {
      await tab.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value }] });
      return tab.see(`getComputedStyle(document.querySelector('.map canvas')).filter`);
    };
    assert.deepEqual([await seen('dark'), await seen('light')], [filter, 'none']);
  }, path));
}

// A page that is brought up to date keeps its map, where its reader has moved
// it, and only its pins change.
const PINS = `[...document.querySelectorAll('.maplibregl-marker')].map((pin) => [pin.textContent, pin.getAttribute('href'), pin.dataset.put])`;
const AT = `document.activeElement.textContent || document.activeElement.localName`;
const van = (at, name = 'Van 1') => [name, at, '/vans/1'];
const bike = (at) => ['Bike', at, '/vans/2'];
const motion = (tab, value) => tab.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value }] });
async function newer(tab, places) {
  shops = places;
  await tab.see('jadpo.refresh()');
}

test('a pin slides to where its row is now, on the map that is there', () => on(async (tab) => {
  await motion(tab, 'no-preference');
  await tab.sees(DRAWN);
  await tab.see(`window.inView = true; window.box = document.querySelector('.map'); window.pin = document.querySelector('.maplibregl-marker')`);
  await tab.see('window.pin.focus()');
  // The rows are in another order, and one has another name.
  await newer(tab, [bike('-3.1,55.9'), van('-3.3,55.8', 'Van 1, late')]);
  await tab.sees(`window.pin.dataset.put === '-3.3,55.8'`);
  assert.deepEqual(await tab.see(PINS), [['Van 1, late', '/vans/1', '-3.3,55.8'], ['Bike', '/vans/2', '-3.1,55.9']]);
  const went = await tab.see(`window.went['Van 1, late']`);
  assert.ok(went.length > 3, `it went straight there: ${JSON.stringify(went)}`);
  assert.ok(went.every(([x, y], nth) => !nth || (x <= went[nth - 1][0] && y <= went[nth - 1][1])), JSON.stringify(went));
  // The other stayed where it is, and so did the map.
  assert.equal(await tab.see(`window.went.Bike.length`), 1);
  assert.equal(await tab.see(`window.maps === 1 && !window.removed && window.box.isConnected && window.box.hasAttribute('data-drawn')`), true);
  assert.equal(await tab.see(`[window.eased, window.panned, window.fitted].every((one) => one === undefined)`), true);
  // The keyboard is where it was, and the links without the map are new too.
  assert.equal(await tab.see(`document.activeElement === window.pin`), true);
  assert.deepEqual(await tab.see(`[...document.querySelectorAll('.map li a')].map((link) => [link.textContent, link.dataset.at, link.checkVisibility()])`), [['Bike', '-3.1,55.9', false], ['Van 1, late', '-3.3,55.8', false]]);
  assert.equal(await tab.see(`document.querySelector('.map small').checkVisibility()`), true);
}, '/', '', [van('-3.2,55.9'), bike('-3.1,55.9')]));

test('a pin doesn\'t slide for someone who asks for less motion, and crosses the date line the short way', () => on(async (tab) => {
  await motion(tab, 'reduce');
  await tab.sees(DRAWN);
  await tab.see('window.inView = true');
  await newer(tab, [van('-179.9,1')]);
  assert.deepEqual(await tab.see(`window.went['Van 1']`), [[179.9, 0], [-179.9, 1]]);
  await motion(tab, 'no-preference');
  await newer(tab, [van('179.9,0')]);
  await tab.sees(`document.querySelector('.maplibregl-marker').dataset.put === '179.9,0'`);
  const went = await tab.see(`window.went['Van 1'].slice(2, -1)`);
  assert.ok(went.length > 1 && went.every(([x]) => x <= -179.9 && x >= -180.1), JSON.stringify(went));
}, '/', '', [van('179.9,0')]));

test('rows that come and go gain and lose pins, and the keyboard is never lost', () => on(async (tab) => {
  await motion(tab, 'reduce');
  await tab.sees(DRAWN);
  await tab.see(`window.inView = true; document.querySelectorAll('.maplibregl-marker')[1].focus()`);
  assert.equal(await tab.see(AT), 'Bike');
  await newer(tab, [van('-3.2,55.9'), bike('-3.1,55.9'), ['Van 3', '-3,56', '/vans/3']]);
  assert.deepEqual((await tab.see(PINS)).map(([name]) => name), ['Van 1', 'Bike', 'Van 3']);
  assert.equal(await tab.see(AT), 'Bike');
  await newer(tab, [van('-3.2,55.9'), ['Van 3', '-3,56', '/vans/3']]);
  assert.deepEqual((await tab.see(PINS)).map(([name]) => name), ['Van 1', 'Van 3']);
  assert.equal(await tab.see(AT), 'canvas');
  assert.equal(await tab.see(`window.maps === 1 && !window.removed`), true);
  // With none there is no map, and with some again there is one.
  await newer(tab, []);
  await tab.sees(`window.removed && !document.querySelector('.map')`);
  await newer(tab, [van('-3.2,55.9')]);
  await tab.sees(DRAWN);
  assert.equal(await tab.see('window.maps'), 2);
}, '/', '', [van('-3.2,55.9'), bike('-3.1,55.9')]));

test('the keyboard stays on a row\'s own link, which its pin leads to as well', () => on(async (tab) => {
  await tab.sees(DRAWN);
  await tab.see(`document.querySelector('.rows a').focus()`);
  await newer(tab, [van('-3.3,55.8'), bike('-3.1,55.9')]);
  assert.equal(await tab.see(`document.activeElement === document.querySelector('.rows a')`), true);
}, '/', '', [van('-3.2,55.9'), bike('-3.1,55.9')]));

test('a map its reader has left alone follows a pin out of it, and one they moved stays', () => on(async (tab) => {
  await motion(tab, 'reduce');
  await tab.sees(DRAWN);
  await newer(tab, [van('-3.3,55.8')]);
  assert.deepEqual(await tab.see('window.fitted'), [[[-3.3, 55.8]]]);
  // The map's own moves have no event of the browser's behind them.
  await tab.see(`window.map.tell('movestart', {})`);
  await newer(tab, [van('-3.4,55.8')]);
  assert.equal(await tab.see('window.fitted.length'), 2);
  await tab.see(`window.map.tell('movestart', { originalEvent: {} })`);
  await newer(tab, [van('-3.5,55.8')]);
  assert.equal(await tab.see('window.fitted.length'), 2);
  // Nor is it moved when the keyboard is put back on a pin out of sight.
  await tab.see(`document.querySelector('.map canvas').focus()`);
  await tab.tab();
  assert.deepEqual(await tab.see('window.panned'), [-3.5, 55.8]);
  await tab.see(`window.panned = 'not since'`);
  await newer(tab, [van('-3.6,55.8')]);
  assert.equal(await tab.see(AT), 'Van 1');
  assert.equal(await tab.see('window.panned'), 'not since');
}, '/', '', [van('-3.2,55.9')]));

test('a map nobody has scrolled to has the newer links, and is drawn from them', () => on(async (tab) => {
  await tab.see(`window.box = document.querySelector('.map'); window.inView = true; document.querySelector('.map li a').focus({ preventScroll: true })`);
  await newer(tab, [bike('-3.1,55.9'), van('-3.3,55.8')]);
  assert.deepEqual(await tab.see(`[...document.querySelectorAll('.map li a')].map((link) => [link.textContent, link.dataset.at, link.checkVisibility()])`), [['Bike', '-3.1,55.9', true], ['Van 1', '-3.3,55.8', true]]);
  assert.equal(await tab.see('window.box.isConnected'), true);
  assert.equal(await tab.see(AT), 'Van 1');
  assert.equal(asked.includes('/library.js'), false);
  await tab.see('window.box.scrollIntoView()');
  await tab.sees(DRAWN);
  assert.deepEqual(await tab.see(PINS), [['Bike', '/vans/2', '-3.1,55.9'], ['Van 1', '/vans/1', '-3.3,55.8']]);
}, '/far', '', [van('-3.2,55.9'), bike('-3.1,55.9')]));

test('a map that could not be drawn is tried again when a row moves', () => on(async (tab) => {
  await wait(150);
  assert.equal(await tab.see(DRAWN), false);
  await tab.see(`window.goes = ''`);
  await newer(tab, [van('-3.4,55.8')]);
  await tab.sees(DRAWN);
  assert.deepEqual(await tab.see(PINS), [['Van 1', '/vans/1', '-3.4,55.8']]);
}, '/', 'no drawing', [van('-3.2,55.9')]));
