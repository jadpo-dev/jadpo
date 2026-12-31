// The script that makes some answers easier to give (`src/http/fields.js`;
// area 22, "What each answer is asked with"), run in a real Chrome on the
// controls `src/http/fields.rs` and `forms.rs` draw, which
// `jadpo-cli`'s `drawn_answers.rs` holds to being drawn so:
//
//   node --test crates/jadpo-runtime/tests/page_script/fields.test.mjs
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { launch } from './chrome.mjs';

const read = (name) => readFileSync(new URL(`../../src/http/${name}`, import.meta.url), 'utf8');
const hash = (text) => `sha256-${createHash('sha256').update(text).digest('base64')}`;
const [FIELDS, PAGE, LOOK] = ['fields.min.js', 'page.min.js', 'look.css'].map(read);

const TOWNS = ['Ashford', 'Bath', 'Évry', 'Leeds', 'Newport', 'York'];
let extra = '';
let posts = 0;
const options = () => TOWNS.map((town) => `<option value="${town.toLowerCase()}"${town === 'Bath' ? ' disabled' : ''}>${town}</option>`).join('');
const inside = () => `<form method="post">${extra}
  <div class="field"><label for="town">Town</label><div class="combo"><select id="town" name="town" data-search="Nothing matches that." aria-describedby="town-hint"><option value="">Choose one</option>${options()}</select></div></div>
  <div class="field"><label for="tables">Tables</label><div class="stepper"><input id="tables" name="tables" type="text" inputmode="numeric" data-min="0" data-max="3" value="1"></div></div>
  <div class="field slide"><label for="people">People</label><input id="people" name="people" type="range" min="0" max="2000" value="1500"></div>
  <div class="range"><div class="field slide"><label for="low">Low</label><input id="low" name="low" type="range" min="0" max="10" value="0"></div><div class="field slide"><label for="high">High</label><input id="high" name="high" type="range" min="0" max="10" value="10"></div></div>
  <div class="field"><label for="notes">Notes</label><textarea id="notes" name="notes" data-counted></textarea><p class="hint" id="notes-most" data-count="5" data-says="Characters left: {count}"><span>Use 5 characters or fewer.</span></p></div>
  <div class="field"><label for="code">Code</label><input id="code" name="code" class="code" type="text" size="6"></div>
  <button type="submit" id="send">Send</button></form>`;

let chrome;
let server;
let site;
let sent;
before(async () => {
  server = createServer((request, response) => {
    const files = { '/fields.js': FIELDS, '/page.js': PAGE };
    if (files[request.url]) {
      response.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8' });
      response.end(files[request.url]);
      return;
    }
    let body = '';
    request.on('data', (bytes) => { body += bytes; });
    request.on('end', () => {
      // A file is a while on its way.
      if (request.url === '/file' && request.method === 'POST') {
        posts += 1;
        return;
      }
      if (request.method === 'POST') sent = Object.fromEntries(new URLSearchParams(body));
      response.writeHead(200, {
        'content-type': 'text/html; charset=utf-8',
        'jadpo-page': 'one',
        'content-security-policy': `default-src 'none'; style-src '${hash(LOOK)}'; font-src 'self'; form-action 'self'; script-src '${hash(FIELDS)}' '${hash(PAGE)}'; connect-src 'self'`,
      });
      const words = ['sending', 'lost', 'waiting', 'stale', 'changed', 'updated'].map((word) => ` data-${word}="${word}"`).join('');
      const live = request.url === '/live'
        ? `<div data-notice${words}><div role="status"><p></p><p data-report></p></div><button type="button" hidden>Load it</button></div><script src="/page.js" integrity="${hash(PAGE)}" data-page="one" defer></script>`
        : '';
      response.end(`<!doctype html><html lang="en-GB"><head><meta charset="utf-8"><title>Hall</title><style>${LOOK}</style></head><body><main><h1>Hall</h1>${inside()}</main>${live}<script src="/fields.js" integrity="${hash(FIELDS)}" defer></script></body></html>`);
    });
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

async function on(work, path = '/', options) {
  sent = undefined;
  extra = '';
  const tab = await chrome.tab(options);
  try {
    await tab.open(site + path);
    await work(tab);
    assert.deepEqual(tab.problems, []);
  } finally {
    await tab.close();
  }
}
const value = (id) => `document.getElementById('${id}').value`;
const says = (id, name) => `document.getElementById('${id}').getAttribute('${name}')`;
const shown = '[...document.querySelectorAll("[role=option]")].map((item) => item.textContent)';
const down = (tab) => tab.key('ArrowDown', 'ArrowDown', 40);
const up = (tab) => tab.key('ArrowUp', 'ArrowUp', 38);

test('a long list is searched by typing and chosen from by keyboard', () => on(async (tab) => {
  assert.equal(await tab.see('document.getElementById("town").checkVisibility()'), false);
  assert.equal(await tab.see('document.querySelector("label").htmlFor'), 'town-search');
  assert.equal(await tab.see(says('town-search', 'aria-describedby')), 'town-hint');
  await tab.see('document.getElementById("town-search").focus()');
  assert.equal(await tab.see(says('town-search', 'aria-expanded')), 'false');
  await tab.type('EV');
  assert.deepEqual(await tab.see(shown), ['Évry']);
  await tab.key('Escape', 'Escape', 27);
  assert.equal(await tab.see(value('town-search')), '');
  // Past one that can't be chosen.
  await down(tab);
  await down(tab);
  assert.equal(await tab.see(`document.getElementById(${says('town-search', 'aria-activedescendant')}).textContent`), 'Évry');
  await up(tab);
  await down(tab);
  await tab.enter();
  assert.equal(await tab.see(value('town')), 'évry');
  assert.equal(await tab.see(value('town-search')), 'Évry');
  assert.equal(await tab.see('location.pathname'), '/');
  // What is in none of it changes nothing.
  await tab.see('document.getElementById("town-search").select()');
  await tab.type('zz');
  assert.equal(await tab.see('document.querySelector(".none").textContent'), 'Nothing matches that.');
  await tab.tab();
  assert.equal(await tab.see(value('town-search')), 'Évry');
  // Typed whole, it is chosen on the way out; emptied, it is no answer.
  await tab.see('document.getElementById("town-search").select()');
  await tab.type('york');
  await tab.tab();
  assert.equal(await tab.see(value('town')), 'york');
  await tab.see('(() => { const field = document.getElementById("town-search"); field.focus(); field.value = ""; field.blur(); })()');
  assert.equal(await tab.see(value('town')), '');
}));

test('a long list is chosen from by a press, and sent as the browser’s own is', () => on(async (tab) => {
  await tab.click('#town-search');
  assert.equal(await tab.see(`${shown}.length`), TOWNS.length);
  await tab.click('#town-search-1');
  assert.equal(await tab.see(value('town')), '');
  await tab.click('#town-search-3');
  assert.equal(await tab.see(value('town')), 'leeds');
  await tab.loaded(() => tab.click('#send'));
  assert.equal(sent.town, 'leeds');
  assert.deepEqual(Object.keys(sent), ['town', 'tables', 'people', 'low', 'high', 'notes', 'code']);
}));

test('a number is stepped between its limits', () => on(async (tab) => {
  const now = `[${value('tables')}, ${says('tables', 'aria-valuenow')}, ...[...document.querySelectorAll('.stepper button')].map((button) => button.disabled)]`;
  assert.deepEqual(await tab.see(now), ['1', '1', false, false]);
  await tab.click('.plus');
  await tab.see('document.getElementById("tables").focus()');
  await up(tab);
  await up(tab);
  assert.deepEqual(await tab.see(now), ['3', '3', false, true]);
  // The buttons aren't stops of their own.
  await tab.tab();
  assert.equal(await tab.see('document.activeElement.id'), 'people');
  await tab.see('(() => { const field = document.getElementById("tables"); field.focus(); field.select(); })()');
  await tab.type('some');
  assert.deepEqual(await tab.see(now), ['some', null, false, false]);
  await down(tab);
  assert.deepEqual(await tab.see(now), ['0', '0', true, false]);
}));

test('a slider says where it is, and the ends of a range never cross', () => on(async (tab) => {
  const said = (id) => tab.see(`document.querySelector('label[for=${id}]').dataset.now`);
  assert.equal(await said('people'), '1,500');
  await tab.see('document.getElementById("high").focus()');
  for (let i = 0; i < 6; i += 1) await tab.key('ArrowLeft', 'ArrowLeft', 37);
  await tab.see('document.getElementById("low").focus()');
  await tab.key('End', 'End', 35);
  assert.deepEqual([await said('low'), await said('high'), await tab.see(value('low'))], ['4', '4', '4']);
}));

test('how many characters are left is shown, and said once typing stops', () => on(async (tab) => {
  const left = 'document.getElementById("notes-most").dataset.now';
  assert.equal(await tab.see(left), 'Characters left: 5');
  await tab.see('document.getElementById("notes").focus()');
  await tab.type('a😀b');
  assert.equal(await tab.see(left), 'Characters left: 2');
  assert.equal(await tab.see('document.querySelector("#notes-most ~ [role=status]").textContent'), '');
  await tab.sees('document.querySelector("#notes-most ~ [role=status]").textContent === "Characters left: 2"');
  await tab.type('cdef');
  assert.equal(await tab.see('document.getElementById("notes-most").hasAttribute("data-over")'), true);
}));

test('a code loses the space it was copied with', () => on(async (tab) => {
  await tab.see('document.getElementById("code").focus()');
  await tab.type('123 456');
  assert.equal(await tab.see(value('code')), '123456');
}));

test('a newer page is made easier too, with its answers and the focus kept', () => on(async (tab) => {
  await tab.see('document.getElementById("town-search").focus()');
  await tab.type('leeds');
  await tab.enter();
  await down(tab);
  await down(tab);
  await tab.enter();
  const chosen = await tab.see(value('town'));
  assert.notEqual(chosen, '');
  extra = '<p id="newer">Newer</p>';
  assert.equal(await tab.see('jadpo.refresh()'), true);
  await tab.sees('!!document.getElementById("newer") && !!document.getElementById("town-search")');
  assert.equal(await tab.see(value('town')), chosen);
  assert.equal(await tab.see(`${value('town-search')}.toLowerCase()`), chosen);
  assert.equal(await tab.see('document.activeElement.id'), 'town-search');
  assert.equal(await tab.see('document.querySelectorAll(".stepper button").length'), 2);
}, '/live'));

test('a file is held to its size, and sent once', () => on(async (tab) => {
  // The page asks for one, as the server draws it.
  await tab.see(`(() => {
    document.querySelector('form').outerHTML = '<form method="post" enctype="multipart/form-data"><input type="file" id="paper" name="paper" data-most="10" data-over="Choose a file of 10 B or less."><button type="submit" id="go">Send</button></form>';
    document.body.append(document.createElement('i'));
  })()`);
  const choose = (size) => tab.see(`(() => {
    const files = new DataTransfer();
    files.items.add(new File(['x'.repeat(${size})], 'a.pdf'));
    const field = document.getElementById('paper');
    field.files = files.files;
    field.dispatchEvent(new Event('change', { bubbles: true }));
  })()`);
  await tab.sees('!!document.querySelector("p.wrong")');
  const now = '[document.getElementById("paper").files.length, document.querySelector("p.wrong").textContent]';
  await choose(11);
  assert.deepEqual(await tab.see(now), [0, 'Choose a file of 10 B or less.']);
  await choose(10);
  assert.deepEqual(await tab.see(now), [1, '']);
  posts = 0;
  // Both presses and the look are one question: Chrome answers no other
  // once the page is on its way to an answer that never comes.
  assert.equal(await tab.see(`(() => {
    const go = document.getElementById('go');
    go.click();
    go.click();
    return go.getAttribute('aria-busy');
  })()`), 'true');
  await new Promise((done) => { setTimeout(done, 300); });
  assert.equal(posts, 1);
}, '/file'));

test('without the script every answer has the browser’s own control', () => on(async (tab) => {
  assert.equal(await tab.see('document.getElementById("town").checkVisibility()'), true);
  assert.equal(await tab.see('document.querySelectorAll(".stepper button, [role=combobox]").length'), 0);
}, '/', { script: false }));
