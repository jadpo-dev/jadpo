// The script that starts a component inside an app of its own
// (`src/http/inside.js`; area 22, "An app's own components"), run in a real
// Chrome on a document like `src/http/inside.rs` draws, which `jadpo-cli`'s
// `components.rs` holds to being drawn so. The test stands in for the app.
//
//   node --test crates/jadpo-runtime/tests/page_script/inside.test.mjs
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { launch } from './chrome.mjs';

const hash = (text) => `sha256-${createHash('sha256').update(text).digest('base64')}`;
const INSIDE = readFileSync(new URL('../../src/http/inside.min.js', import.meta.url), 'utf8');
const OWN = `jadpo.component('errands.piles', (el, more) => { window.el = el; window.more = more; });`;
const GIVEN = {
  words: { help: 'Drag one.', moved: ['', 'errand', ' is in ', 'pile', '.'] },
  settings: { across: 4 },
  calls: ['move', 'drop'],
};
const APP = `window.told = []; window.jadpoApp = { postMessage(text) { window.told.push(JSON.parse(text)); } };`;
const escape = (text) => text.replaceAll('&', '&amp;').replaceAll('"', '&quot;');

let chrome;
let server;
let site;
before(async () => {
  server = createServer((request, response) => {
    if (request.url === '/own.js') {
      response.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8' });
      response.end(OWN);
      return;
    }
    response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    response.end(`<!doctype html><html lang="en-GB"><head><meta charset="utf-8"><meta http-equiv="content-security-policy" content="default-src 'none'; form-action 'none'; script-src '${hash(INSIDE)}' '${hash(OWN)}'"></head><body><main><div data-start="errands.piles" data-given="${escape(JSON.stringify(GIVEN))}"><p>Piles</p></div></main><script data-lost="Try again.">${INSIDE}</script><script src="/own.js" integrity="${hash(OWN)}" defer></script></body></html>`);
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

async function on(work) {
  const tab = await chrome.tab({ before: APP });
  try {
    await tab.open(site);
    await tab.sees('!!window.more');
    await work(tab);
    assert.deepEqual(tab.problems, []);
  } finally {
    await tab.close();
  }
}
const CALLS = 'window.told.filter((one) => one.call)';
// Makes a call, and keeps what came of it as `window[name]`.
const made = (name, call) => `void more.call.${call}.then((got) => { window.${name} = { got }; }, ({ message, code, lost }) => { window.${name} = { message, code, lost }; })`;

test('it is given its words, settings and calls, and says how high it is', () => on(async (tab) => {
  assert.equal(await tab.see(`more.words.moved({ errand: 'Bench', pile: 'Done' }) + more.words.help + more.settings.across`), 'Bench is in Done.Drag one.4');
  assert.equal(await tab.see('el.textContent'), 'Piles');
  await tab.sees('window.told.some((one) => one.height > 0)');
  await tab.see(`void (el.style.height = '300px')`);
  await tab.sees('window.told.at(-1).height === 300');
}));

test('the app sends its calls, one at a time', () => on(async (tab) => {
  await tab.see(made('first', `move({ errand_id: 'a' })`));
  await tab.see(made('second', 'drop()'));
  await tab.sees(`${CALLS}.length === 1`);
  const [call] = await tab.see(CALLS);
  assert.deepEqual([call.call, call.sent, call.key.length], ['move', '{"errand_id":"a"}', 32]);
  await tab.see(`jadpo.answer(${call.number}, { status: 200, json: { id: 'a' } })`);
  await tab.sees('!!window.first');
  assert.deepEqual(await tab.see('first'), { got: { id: 'a' } });
  await tab.sees(`${CALLS}.length === 2`);
  await tab.see(`jadpo.answer(${CALLS}[1].number, { status: 409, json: { error: { code: 'pile_closed', message: 'Closed.' } } })`);
  await tab.sees('!!window.second');
  assert.deepEqual(await tab.see('second'), { message: 'Closed.', code: 'pile_closed' });
}));

test('a call nobody knows the end of is the same one when it is made again', () => on(async (tab) => {
  const keys = [];
  for (const [at, got] of ['null', '{ status: 503, unsettled: true }', '{ status: 204 }', '{ status: 204 }'].entries()) {
    await tab.see(made(`end${at}`, `move({ errand_id: 'a' })`));
    await tab.sees(`${CALLS}.length === ${at + 1}`);
    const call = await tab.see(`${CALLS}[${at}]`);
    keys.push(call.key);
    await tab.see(`jadpo.answer(${call.number}, ${got})`);
    await tab.sees(`!!window.end${at}`);
  }
  assert.deepEqual(await tab.see('end0'), { message: 'Try again.', lost: true });
  assert.deepEqual(await tab.see('end2'), {});
  assert.deepEqual([keys[0] === keys[1], keys[1] === keys[2], keys[2] === keys[3]], [true, true, false]);
}));

test('a refusal its script does nothing about is the app\'s to say', () => on(async (tab) => {
  await tab.see('void more.call.drop()');
  await tab.sees(`${CALLS}.length === 1`);
  await tab.see(`jadpo.answer(${CALLS}[0].number, { status: 409, json: { error: { message: 'Closed.' } } })`);
  await tab.sees(`window.told.some((one) => one.said === 'Closed.')`);
  tab.problems.length = 0;
}));
