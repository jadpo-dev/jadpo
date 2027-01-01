// The script Jadpo's pages carry (`src/http/page.js`; area 22, "Pages with a
// script"), run in a real Chrome against a small server that draws pages the
// way `src/http/pages.rs` and `script.rs` do, their policy included:
//
//   node --test crates/jadpo-runtime/tests/page_script/page.test.mjs
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { launch, until, wait } from './chrome.mjs';

const SCRIPT = readFileSync(new URL('../../src/http/page.min.js', import.meta.url));
const HASH = `sha256-${createHash('sha256').update(SCRIPT).digest('base64')}`;
const WORDS = {
  sending: 'Sending',
  lost: 'It may not have been sent',
  waiting: 'It waits for a connection',
  stale: 'It couldn’t be updated',
  changed: 'There’s a newer page',
  updated: 'Updated',
};
// The time limit, shortened, so a test needn't wait for it.
const SOON = 'const wait = setTimeout; window.setTimeout = (work, ms, ...rest) => wait(work, ms === 20000 ? 400 : ms, ...rest);';

let chrome;
let server;
let site;
let answer;
let asked;
// The component's file, as the server wraps it.
let component = '';
const hashed = (text) => `sha256-${createHash('sha256').update(text).digest('base64')}`;

before(async () => {
  server = createServer((request, response) => {
    if (request.url === '/_jadpo/page.js') {
      response.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8', 'x-content-type-options': 'nosniff' });
      response.end(SCRIPT);
      return;
    }
    if (request.url === '/_jadpo/component.js') {
      response.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8', 'x-content-type-options': 'nosniff' });
      response.end(component);
      return;
    }
    if (request.url === '/favicon.ico') {
      response.writeHead(404).end();
      return;
    }
    let body = '';
    request.on('data', (bytes) => { body += bytes; });
    request.on('end', () => {
      asked.push({ method: request.method, url: request.url, body, headers: request.headers });
      answer({ method: request.method, url: request.url, body, count: asked.length }, response);
    });
  });
  server.on('upgrade', upgrade);
  await new Promise((done) => { server.listen(0, '127.0.0.1', done); });
  site = `http://127.0.0.1:${server.address().port}`;
  chrome = await launch();
});

// The sockets the page has open, and what each address was asked for.
let sockets = [];
let upgrades = [];
let admits = () => true;
function upgrade(request, socket) {
  upgrades.push(request.url);
  if (!admits()) {
    socket.end('HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n');
    return;
  }
  const accept = createHash('sha1').update(`${request.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: ${accept}\r\n\r\n`);
  const held = {
    tell: (text) => socket.write(Buffer.concat([Buffer.from([0x81, text.length]), Buffer.from(text)])),
    close: (code) => socket.end(Buffer.from([0x88, 2, code >> 8, code & 255])),
    drop: () => socket.destroy(),
  };
  sockets.push(held);
  const gone = () => { sockets = sockets.filter((other) => other !== held); };
  socket.on('error', gone);
  socket.on('close', gone);
  socket.on('data', (bytes) => { if ((bytes[0] & 15) === 8) socket.end(); });
}

after(async () => {
  await chrome?.close();
  server.closeAllConnections();
  await new Promise((done) => { server.close(done); });
});

// Sends a page as Jadpo draws it, holding `inside`.
function drawn(response, inside, { status = 200, title = 'Order', above = '', by = 'one', headers = {}, live = '', sites = '', top = '', sent = '' } = {}) {
  const theirs = component && ` '${hashed(component)}'`;
  const tag = component && `<script src="/_jadpo/component.js" integrity="${hashed(component)}" defer></script>`;
  const words = Object.entries(WORDS).map(([name, text]) => ` data-${name}="${text}"`).join('');
  response.writeHead(status, {
    'content-type': 'text/html; charset=utf-8',
    'cache-control': 'no-store',
    'content-security-policy': `default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; form-action 'self'${sites}; base-uri 'none'; script-src '${HASH}'${theirs}; connect-src 'self'`,
    'jadpo-page': by,
    ...(sent && { 'jadpo-sent': sent }),
    ...headers,
  });
  response.end(`<!doctype html><html lang="en-GB"><head><meta charset="utf-8"><title>${title}</title></head><body>${top}<main${live}>${above}<h1>${title}</h1>${inside}</main><div data-notice${words}><div role="status"><p></p><p data-report></p></div><button type="button" hidden>Load it</button></div><script src="/_jadpo/page.js" integrity="${HASH}" data-page="${by}"${sent && ` data-sent="${sent}"`} defer></script>${tag}</body></html>`);
}
const refused = (why) => `<p class="refused" role="alert">${why}</p>`;
const form = (inside, name = 'note', key = 'key-1') => `<div data-press><form method="post">${inside}<input type="hidden" name="_key" value="${key}"><input type="hidden" name="_csrf" value="token"><button type="submit" name="_press" value="placed.${name}" id="send">Send</button></form></div>`;
const field = (id, value = '', more = '') => `<div class="field"><label for="${id}">${id}</label><input id="${id}" name="${id}" value="${value}"${more}></div>`;

// Runs `work` in a tab at a page drawn by `draws`, and holds the page to
// having thrown nothing and broken no policy.
async function on(draws, work, { path = '/orders/1', problems = 0, ...options } = {}) {
  answer = draws;
  asked = [];
  const tab = await chrome.tab(options);
  try {
    await tab.open(site + path);
    await work(tab);
    assert.equal(tab.problems.length, problems, tab.problems.join('\n'));
  } finally {
    await tab.close();
  }
}
const SAID = 'document.querySelector("[data-notice] p").textContent';
const SHOWN = 'document.querySelector("[data-notice]").hasAttribute("data-shown")';
const ACTIVE = 'document.activeElement.id || document.activeElement.localName';
const value = (id) => `document.getElementById('${id}').value`;

test('a feature runs once for each element, again for a new one, and is stopped when it leaves', async () => {
  let rows = ['a', 'b'];
  await on((_, response) => drawn(response, rows.map((id) => `<div data-start="row" id="${id}"></div>`).join('') + '<div data-start="bad"></div><div data-start="never"></div>'), async (tab) => {
    await tab.see(`(() => {
      window.log = [];
      jadpo.start('bad', () => { throw new Error('bad begins'); });
      jadpo.start('row', (el) => { log.push('+' + el.id); return () => { log.push('-' + el.id); if (el.id === 'a') throw new Error('a stops'); }; });
    })()`);
    assert.deepEqual(await tab.see('log'), ['+a', '+b']);
    rows = ['b', 'c'];
    assert.equal(await tab.see('jadpo.refresh()'), true);
    assert.deepEqual(await tab.see('log'), ['+a', '+b', '-a', '-b', '+b', '+c']);
    await until(() => tab.problems.length === 3);
    assert.ok(tab.problems.every((said) => /bad begins|a stops/.test(said)), tab.problems.join());
    assert.match(await tab.see('(() => { try { jadpo.start("row", () => {}); } catch (error) { return error.message; } })()'), /started already/);
  }, { problems: 3 });
});

test('refreshing keeps what someone was doing and takes the rest', async () => {
  let turn = 1;
  const draws = (_, response) => drawn(response, `<p id="much" style="height:1500px">Turn ${turn}</p>
    ${form(field('note', `server ${turn}`) + field('other', `server ${turn}`)
      + '<input type="radio" id="r1" name="r" value="1" checked><input type="radio" id="r2" name="r" value="2">'
      + '<select id="pick" name="pick"><option value="a">A</option><option value="b">B</option></select>'
      + '<textarea name="long"></textarea>', 'note', `key-${turn}`)}
    <details><summary>More</summary><p>Inside</p></details>
    <a href="/elsewhere">Elsewhere</a><p style="height:1500px"></p>`);
  await on(draws, async (tab) => {
    await tab.click('#note');
    await tab.see(`(() => {
      const note = document.getElementById('note');
      note.value = 'half typed'; note.setSelectionRange(2, 6, 'backward');
      document.getElementById('r2').checked = true;
      document.getElementById('pick').value = 'b';
      document.querySelector('textarea').value = 'one\\ntwo';
      document.querySelector('details').open = true;
    })()`);
    const top = await tab.see('scrollY');
    assert.ok(top > 0);
    turn = 2;
    assert.equal(await tab.see('jadpo.refresh()'), true);
    assert.equal(await tab.see(value('note')), 'half typed');
    assert.equal(await tab.see(value('other')), 'server 2');
    assert.equal(await tab.see('document.getElementById("much").textContent'), 'Turn 2');
    assert.equal(await tab.see('document.querySelector("[name=_key]").value'), 'key-2');
    assert.equal(await tab.see('document.querySelector("[name=r]:checked").value'), '2');
    assert.equal(await tab.see(value('pick')), 'b');
    assert.equal(await tab.see('document.querySelector("textarea").value'), 'one\ntwo');
    assert.equal(await tab.see('document.querySelector("details").open'), true);
    assert.equal(await tab.see(ACTIVE), 'note');
    assert.deepEqual(await tab.see('((n) => [n.selectionStart, n.selectionEnd, n.selectionDirection])(document.activeElement)'), [2, 6, 'backward']);
    assert.equal(await tab.see('scrollY'), top);
    await tab.sees(`${SAID} === 'Updated'`);
    assert.equal(await tab.see(SHOWN), false);
    // Again, from what the first left behind; and nothing new says nothing.
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see(value('note')), 'half typed');
    await wait(80);
    assert.equal(await tab.see(SAID), '');
    // Something with a name but no id, and something with neither.
    for (const what of ['textarea', 'summary', 'a']) {
      await tab.see(`document.querySelector('${what}').focus()`);
      await tab.see('jadpo.refresh()');
      assert.equal(await tab.see('document.activeElement.localName'), what);
    }
  });
});

test('a picture already shown isn’t loaded again, and takes its newer words', async () => {
  const dot = 'data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==';
  let turn = 1;
  const img = (file, words) => `<img class="photo" src="/dot.gif?${turn}" alt="${words} ${turn}" data-file="${file}">`;
  const draws = (request, response) => {
    if (request.url.startsWith('/dot.gif')) {
      response.writeHead(200, { 'content-type': 'image/gif' });
      return response.end(Buffer.from(dot.split(',')[1], 'base64'));
    }
    return drawn(response, turn === 1 ? img('aa', 'A boat') + img('aa', 'A boat') : img('aa', 'A boat') + img('bb', 'A pier'));
  };
  await on(draws, async (tab) => {
    await tab.sees('[...document.images].every((img) => img.naturalWidth)');
    turn = 2;
    await tab.see('window.first = document.images[0]; jadpo.refresh()');
    assert.equal(await tab.see('document.images.length'), 2);
    assert.equal(await tab.see('document.images[0] === window.first'), true);
    assert.equal(await tab.see('document.images[0].alt'), 'A boat 2');
    assert.equal(await tab.see('document.images[1].alt'), 'A pier 2');
    await tab.sees('document.images[1].naturalWidth === 1');
  });
});

test('text marked on the page stays marked, and nothing takes the focus', async () => {
  let extra = '';
  await on((_, response) => drawn(response, `<p id="p">Some <b>marked</b> words</p>${extra}`), async (tab) => {
    await tab.see('getSelection().setBaseAndExtent(p.firstChild, 2, p.querySelector("b").firstChild, 4)');
    extra = '<p>More</p>';
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see('getSelection().toString()'), 'me mark');
    assert.equal(await tab.see('getSelection().anchorNode.isConnected'), true);
    assert.equal(await tab.see(ACTIVE), 'body');
  });
});

test('two fields that can’t be told apart never take each other’s text', async () => {
  let rows = 2;
  await on((_, response) => drawn(response, Array.from({ length: rows }, () => '<form method="post"><input name="same"></form>').join('')), async (tab) => {
    await tab.see('document.querySelector("input").value = "mine"');
    rows = 3;
    assert.equal(await tab.see('jadpo.refresh()'), false);
    assert.equal(await tab.see('document.querySelector("input").value'), 'mine');
    await tab.sees(`${SAID} === '${WORDS.changed}'`);
  });
});

test('overlapping refreshes end with the newest answer, and none is lost', async () => {
  let turn = 1;
  let slow = false;
  await on((_, response) => {
    const mine = turn;
    if (slow) {
      slow = false;
      setTimeout(() => drawn(response, `<p id="p">${mine}</p>`), 300);
    } else drawn(response, `<p id="p">${mine}</p>`);
  }, async (tab) => {
    slow = true;
    turn = 2;
    await tab.see('void (window.all = [jadpo.refresh()])');
    await until(() => asked.length === 2);
    turn = 3;
    // Asked for while the first is still being answered: one more is enough.
    await tab.see('void all.push(jadpo.refresh(), jadpo.refresh(), jadpo.refresh())');
    assert.deepEqual(await tab.see('Promise.all(all)'), [true, true, true, true]);
    assert.equal(await tab.see('p.textContent'), '3');
    assert.equal(asked.length, 3);
  });
});

test('an answer that is an error, never comes or can’t be read changes nothing and says so', async () => {
  let how = 'fine';
  await on((_, response) => {
    if (how === 'fine') drawn(response, field('note'));
    if (how === 'error') drawn(response, '', { status: 503, title: 'Busy' });
    if (how === 'bare') response.writeHead(502, { 'content-type': 'text/html' }).end('<main><h1>Proxy</h1></main>');
    if (how === 'cut') response.destroy();
  }, async (tab) => {
    await tab.see('document.getElementById("note").value = "typed"');
    for (how of ['error', 'bare', 'cut', 'never']) {
      assert.equal(await tab.see('jadpo.refresh()'), false, how);
      await tab.sees(`${SAID} === '${WORDS.stale}' && ${SHOWN}`);
      assert.equal(await tab.see(value('note')), 'typed');
    }
    // The connection coming back is reason enough to look again.
    how = 'fine';
    await tab.see('void dispatchEvent(new Event("online"))');
    await tab.sees(`!${SHOWN}`);
    assert.equal(await tab.see(value('note')), 'typed');
  }, { before: SOON });
});

test('being sent to sign in is followed, asking first if something is half typed', async () => {
  let out = false;
  const draws = ({ url }, response) => {
    if (url.startsWith('/sign-in')) {
      response.writeHead(200, { 'content-type': 'text/html' }).end('<title>Sign in</title>');
    } else if (out) response.writeHead(303, { location: '/sign-in?return_to=%2Forders%2F1' }).end();
    else drawn(response, field('note'));
  };
  await on(draws, async (tab) => {
    out = true;
    await tab.loaded(() => tab.see('void jadpo.refresh()'));
    assert.equal(await tab.see('location.pathname + location.search'), '/sign-in?return_to=%2Forders%2F1');
  });
  out = false;
  await on(draws, async (tab) => {
    await tab.see('document.getElementById("note").value = "typed"');
    out = true;
    assert.equal(await tab.see('jadpo.refresh()'), false);
    await tab.sees(`${SAID} === '${WORDS.changed}' && ${SHOWN}`);
    assert.equal(await tab.see('location.pathname'), '/orders/1');
    await tab.loaded(() => tab.click('[data-notice] button'));
    assert.equal(await tab.see('location.pathname'), '/sign-in');
  });
});

test('a redirect to another site is neither read nor followed', async () => {
  let away = false;
  const other = createServer((_, response) => {
    response.writeHead(200, { 'content-type': 'text/html', 'access-control-allow-origin': '*', 'access-control-expose-headers': '*', 'jadpo-page': 'one' });
    response.end('<main><h1>Elsewhere</h1></main>');
  });
  await new Promise((done) => { other.listen(0, '127.0.0.1', done); });
  try {
    await on((_, response) => {
      if (away) response.writeHead(303, { location: `http://127.0.0.1:${other.address().port}/` }).end();
      else drawn(response, '');
    }, async (tab) => {
      away = true;
      assert.equal(await tab.see('jadpo.refresh()'), false);
      assert.equal(await tab.see('document.querySelector("h1").textContent'), 'Order');
      await tab.sees(`${SAID} === '${WORDS.stale}'`);
    }, { problems: 1 }); // Chrome says that it stopped it.
  } finally {
    other.closeAllConnections();
    other.close();
  }
});

test('a page from another release is loaded whole, asking first if something is half typed', async () => {
  let by = 'one';
  const draws = (_, response) => drawn(response, field('note'), { by });
  await on(draws, async (tab) => {
    by = 'two';
    await tab.loaded(() => tab.see('void jadpo.refresh()'));
    assert.equal(await tab.see('document.querySelector("script").dataset.page'), 'two');
    await tab.click('#note');
    await tab.type('typed');
    by = 'three';
    assert.equal(await tab.see('jadpo.refresh()'), false);
    await tab.sees(`${SAID} === '${WORDS.changed}'`);
    assert.equal(await tab.see(value('note')), 'typed');
    assert.equal(await tab.see(ACTIVE), 'note');
    await tab.loaded(() => tab.click('[data-notice] button'));
    assert.equal(await tab.see(value('note')), '');
  });
});

test('text with nowhere to go in the newer page isn’t lost without asking', async () => {
  let inside = field('note');
  await on((_, response) => drawn(response, inside), async (tab) => {
    await tab.click('#note');
    await tab.type('typed');
    inside = '<p>Collected</p>';
    assert.equal(await tab.see('jadpo.refresh()'), false);
    assert.equal(await tab.see(value('note')), 'typed');
    await tab.sees(`${SAID} === '${WORDS.changed}' && ${SHOWN}`);
    // Once there is nothing to lose, the page catches up by itself.
    await tab.see('void (document.getElementById("note").value = "")');
    assert.equal(await tab.see('jadpo.refresh()'), true);
    assert.equal(await tab.see(SHOWN), false);
  });
});

test('half a date is kept', async () => {
  let turn = 1;
  await on((_, response) => drawn(response, `<p>${turn}</p><input type="date" id="day">`), async (tab) => {
    // A click opens the date picker in some browsers.
    await tab.see('day.focus()');
    await tab.key('1', 'Digit1', 49, '1');
    assert.equal(await tab.see('day.validity.badInput'), true);
    turn = 2;
    assert.equal(await tab.see('jadpo.refresh()'), false);
    assert.equal(await tab.see('day.validity.badInput'), true);
  });
});

test('nothing in a fetched page runs', async () => {
  let inside = '';
  await on((_, response) => drawn(response, inside), async (tab) => {
    inside = '<p id="p">Here</p><img src="/none.png" onerror="window.ran = 1"><script>window.ran = 1</script>';
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see('p.textContent'), 'Here');
    await wait(150);
    assert.equal(await tab.see('window.ran === undefined'), true);
    // The policy says it stopped the handler; that is the only trouble.
    assert.ok(tab.problems.every((said) => said.includes('Content Security Policy')), tab.problems.join());
    tab.problems.length = 0;
  });
});

test('a press sends what the browser sends, and shows the page it comes to', async () => {
  const inside = '<input name="closest" value="é &amp; +"><input name="action" value="x"><input name="contains"><input name="id" value="7"><input type="checkbox" name="off"><textarea name="long"></textarea>';
  let done = false;
  const draws = ({ method }, response) => {
    if (method === 'POST') {
      done = true;
      response.writeHead(303, { location: '/orders/1?from=a' }).end();
    } else drawn(response, done ? '<p>Done</p>' : form(inside), { title: done ? 'Collected' : 'Order' });
  };
  const bodies = [];
  for (const script of [false, true]) {
    done = false;
    await on(draws, async (tab) => {
      if (script) await tab.see('window.here = true');
      await tab.click('textarea');
      await tab.type('one\ntwo');
      if (script) {
        await tab.click('#send');
        await tab.sees('document.title === "Collected"');
        assert.equal(await tab.see('window.here'), true);
        assert.equal(await tab.see(ACTIVE), 'h1');
        assert.equal(tab.loads(), 1);
      } else await tab.loaded(() => tab.click('#send'));
      const press = asked.find(({ method }) => method === 'POST');
      assert.equal(press.url, '/orders/1?from=a');
      assert.equal(press.headers.origin, site);
      bodies.push([press.body, press.headers['content-type'].split(';')[0]]);
    }, { script, path: '/orders/1?from=a' });
  }
  assert.match(bodies[0][0], /long=one%0D%0Atwo&_key=key-1&_csrf=token&_press=placed\.note$/);
  assert.deepEqual(bodies[1], bodies[0]);
});

test('what a press did is said once, and stays while the page is brought up to date', async () => {
  const told = '<p class="done" role="status">In your basket</p><style>.done{animation:x 60s}@keyframes x{to{opacity:0}}</style>';
  let pressed = 0;
  await on(({ method }, response) => {
    if (method === 'POST') {
      pressed += 1;
      response.writeHead(303, { location: '/orders/1' }).end();
    } else drawn(response, form(''), { above: pressed === 1 ? told : '' });
  }, async (tab) => {
    await tab.click('#send');
    await tab.sees(`${SAID} === "In your basket"`);
    // Said by the page's own notice, so not twice.
    assert.equal(await tab.see('document.querySelector(".done").hasAttribute("role")'), false);
    pressed = 2;
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see('document.querySelectorAll(".done").length'), 1);
    // The next press has its own to say, or nothing.
    await tab.click('#send');
    await tab.sees('!document.querySelector(".done")');
  });
});

// A button that asks in a dialog, as Jadpo draws one.
const dialog = (inside, open = '', key = 'key-1') => `<div data-press><button type="button" id="ask" command="show-modal" commandfor="d">Ask</button><dialog id="d" aria-labelledby="d-title"${open ? ' open' : ''}>${open}<form method="post"><h2 id="d-title">Sure?</h2>${inside}<input type="hidden" name="_key" value="${key}"><button type="button" id="back" command="close" commandfor="d">Go back</button><button type="submit" name="_press" value="placed.x" id="send">Send</button></form></dialog></div>`;
const MODAL = '!!document.querySelector("dialog:modal")';

test('the tab that is open stays open by keyboard, and folds where tabs do', async () => {
  for (const wide of [true, false]) {
    const look = wide ? '<style>.tabs>details[open]>summary{pointer-events:none}</style>' : '';
    await on((_, response) => drawn(response, `${look}<div class="tabs"><details name="t" open><summary id="one">One</summary>1</details><details name="t"><summary id="two">Two</summary>2</details></div>`), async (tab) => {
      const open = '[...document.querySelectorAll("details[open]>summary")].map(({ id }) => id).join()';
      await tab.see('two.focus(), two.click()');
      assert.equal(await tab.see(open), 'two');
      await tab.see('two.click()');
      assert.equal(await tab.see(open), wide ? 'two' : '');
    });
  }
});

test('a press outside a dialog closes it where a browser leaves that to the page', async () => {
  const draws = (_, response) => drawn(response, `<style>dialog{position:fixed;inset:0;margin:auto;width:9rem;height:9rem;padding:0}</style>${dialog(field('note', ''))}`);
  await on(draws, async (tab) => {
    const press = (down, up) => tab.see(`{ const at = (type, [x, y]) => document.elementFromPoint(innerWidth / 2, innerHeight / 2).closest('dialog').dispatchEvent(new MouseEvent(type, { bubbles: true, clientX: x, clientY: y })); at('pointerdown', ${down}); at('click', ${up}); }`);
    const [within, around] = ['[innerWidth / 2, innerHeight / 2]', '[2, 2]'];
    await tab.click('#ask');
    await tab.sees(MODAL);
    await press(within, within);
    assert.equal(await tab.see(MODAL), true);
    // Someone selecting what they typed may let go outside.
    await press(within, around);
    assert.equal(await tab.see(MODAL), true);
    await press(around, around);
    await tab.sees(`!(${MODAL})`);
  }, { before: 'delete HTMLDialogElement.prototype.closedBy' });
});

test('a dialog asks, stays open while the page is brought up to date and when refused, and closes once done', async () => {
  // Then with a browser that has never heard of `command`.
  for (const old of [false, true]) {
    let turn = 1;
    let refuse = true;
    const draws = ({ method }, response) => {
      const wrong = method === 'POST' && refuse;
      drawn(response, `<p id="p">${turn}</p>${dialog(field('note', wrong ? 'typed' : ''), wrong ? refused('Too long') : '', `key-${asked.length}`)}`, wrong ? { status: 422 } : {});
    };
    await on(draws, async (tab) => {
      if (old) {
        await tab.see('delete HTMLButtonElement.prototype.commandForElement');
        await tab.see('delete HTMLButtonElement.prototype.command');
      }
      await tab.click('#ask');
      await tab.sees(MODAL);
      assert.equal(await tab.see(ACTIVE), 'note');
      await tab.click('#back');
      await tab.sees(`!(${MODAL})`);
      assert.equal(await tab.see(ACTIVE), 'ask');
      await tab.click('#ask');
      await tab.sees(MODAL);
      await tab.type('typed');
      turn = 2;
      await tab.see('jadpo.refresh()');
      assert.equal(await tab.see('p.textContent'), '2');
      assert.equal(await tab.see(MODAL), true);
      assert.equal(await tab.see(ACTIVE), 'note');
      assert.equal(await tab.see(value('note')), 'typed');
      // With no styles here, its words move the button, so wait for them.
      await tab.sees('!!document.querySelector("[data-notice] p").textContent');
      // What is said can be heard: it is in the dialog.
      await tab.click('#send');
      await tab.sees('!!document.querySelector("dialog:modal > .refused")');
      assert.equal(await tab.see('document.querySelectorAll(".refused").length'), 1);
      assert.equal(await tab.see(value('note')), 'typed');
      turn = 3;
      await tab.see('jadpo.refresh()');
      assert.equal(await tab.see('!!document.querySelector("dialog:modal > .refused")'), true);
      await tab.sees('!!document.querySelector("[data-notice] p").textContent');
      refuse = false;
      await tab.click('#send');
      await tab.sees('!document.querySelector(".refused")');
      assert.equal(await tab.see(MODAL), false);
      assert.equal(await tab.see('document.querySelector("[data-notice]").parentElement.localName'), 'body');
    });
  }
});

test('a dialog that is still asking opens as one when the page is loaded, and a lost press says so in it', async () => {
  let lose = false;
  await on((request, response) => {
    if (lose) response.destroy();
    else drawn(response, dialog(field('note'), refused('Too long')));
  }, async (tab) => {
    assert.equal(await tab.see(MODAL), true);
    lose = true;
    await tab.click('#send');
    await tab.sees(SHOWN);
    assert.equal(await tab.see('document.querySelector("[data-notice]").parentElement.id'), 'd');
    // Its words come a moment after its box, and either moves what is below.
    await tab.sees('!!document.querySelector("[data-notice] p").textContent');
    await tab.click('#back');
    await tab.sees(`!(${MODAL})`);
    await tab.sees('document.querySelector("[data-notice]").parentElement.localName === "body"');
  });
});

test('what is said over a dialog moves none of its buttons', async () => {
  const read = (name) => readFileSync(new URL(`../../src/http/${name}`, import.meta.url), 'utf8');
  const look = `<style>${read('look.css').replace(/@font-face\{[^}]*\}/g, '')}${read('script.css')}</style>`;
  const asks = dialog(field('note')).replace('<dialog', '<dialog class="dialog"');
  for (const [width, height] of [[1000, 700], [390, 844]]) {
    let lose = false;
    await on(({ method }, response) => {
      // The second press is a while on its way, so what was said goes.
      if (lose) response.destroy();
      else if (method === 'GET') drawn(response, look + asks);
    }, async (tab) => {
      const at = (what) => tab.see(`(() => { const { x, y, width, height } = ${what}.getBoundingClientRect(); return { x, y, width, height }; })()`);
      await tab.click('#ask');
      await tab.sees(`${MODAL} && !document.getAnimations().length`);
      const before = [await at('back'), await at('send')];
      lose = true;
      await tab.click('#send');
      await tab.sees(`${SHOWN} && !!document.querySelector("[data-notice] p").textContent`);
      assert.deepEqual([await at('back'), await at('send')], before);
      // It is above them, whole and on the screen.
      const said = await at('document.querySelector("[data-notice]")');
      assert.ok(said.x >= 0 && said.y >= 0 && said.x + said.width <= width && said.y + said.height < before[1].y, JSON.stringify(said));
      // Nothing covers it, and a screen reader is told of it.
      assert.equal(await tab.see(`!!document.elementFromPoint(${said.x + said.width / 2}, ${said.y + said.height / 2}).closest('[data-notice]')`), true);
      const { nodes } = await tab.call('Accessibility.getFullAXTree');
      const heard = nodes.filter(({ ignored, role }) => !ignored && ['status', 'StaticText'].includes(role?.value));
      const words = await tab.see('document.querySelector("[data-notice] p").textContent');
      assert.ok(heard.some(({ role }) => role.value === 'status') && heard.some(({ name }) => name?.value === words), words);
      // Nor do they move when it goes.
      lose = false;
      await tab.click('#send');
      await tab.sees(`!(${SHOWN})`);
      assert.deepEqual([await at('back'), await at('send')], before);
      await tab.click('#back');
      await tab.sees(`!(${MODAL})`);
    }, { width, height });
  }
});

test('a menu stays open while the page is brought up to date, and takes the focus back from its dialog', async () => {
  let turn = 1;
  const ask = '<button type="button" id="ask" command="show-modal" commandfor="d">Ask</button>';
  await on((request, response) => {
    const d = '<dialog id="d"><button type="button" id="back" command="close" commandfor="d">Go back</button></dialog>';
    drawn(response, `<p id="p">${turn}</p><button type="button" id="more" popovertarget="m">More</button><div popover id="m">${ask}</div>${d}`);
  }, async (tab) => {
    await tab.click('#more');
    await tab.sees('!!document.querySelector(":popover-open")');
    turn = 2;
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see('p.textContent'), '2');
    assert.equal(await tab.see('!!document.querySelector(":popover-open")'), true);
    await tab.click('#ask');
    await tab.sees(MODAL);
    assert.equal(await tab.see('!!document.querySelector(":popover-open")'), false);
    await tab.click('#back');
    await tab.sees(`(${ACTIVE}) === "more"`);
  });
});

test('a press that ends at another address goes there', async () => {
  await on(({ method, url }, response) => {
    if (method === 'POST') response.writeHead(303, { location: '/orders/2' }).end();
    else drawn(response, form(''), { title: url });
  }, async (tab) => {
    await tab.loaded(() => tab.click('#send'));
    assert.equal(await tab.see('location.pathname'), '/orders/2');
    assert.equal(await tab.see('history.length'), 3);
  });
});

test('a refusal is shown with what was typed, and stays while the page is brought up to date', async () => {
  let turn = 1;
  const draws = ({ method }, response) => {
    const wrong = method === 'POST';
    const note = wrong
      ? '<div class="field"><label for="note">note</label><p class="wrong" id="note-wrong">Too long</p><input id="note" name="note" value="typed" aria-invalid="true" aria-describedby="note-wrong"></div>'
      : field('note');
    drawn(response, `<p id="p">${turn}</p>${field('else')}${form(note, 'note', `key-${asked.length}`)}`, wrong ? { status: 422, above: refused('Check your answers') } : {});
  };
  await on(draws, async (tab) => {
    await tab.click('#else');
    await tab.type('kept');
    await tab.click('#note');
    await tab.type('typed');
    await tab.enter();
    await tab.sees('!!document.querySelector(".refused[role=alert]")');
    assert.equal(await tab.see(ACTIVE), 'note');
    assert.equal(await tab.see(value('note')), 'typed');
    assert.equal(await tab.see(value('else')), 'kept');
    assert.equal(await tab.see('document.querySelector("[name=_key]").value'), 'key-2');
    turn = 2;
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see('p.textContent'), '2');
    assert.equal(await tab.see('document.querySelector(".refused").textContent'), 'Check your answers');
    assert.equal(await tab.see('document.querySelector(".refused").hasAttribute("role")'), false);
    assert.equal(await tab.see('document.querySelectorAll(".wrong").length'), 1);
    assert.equal(await tab.see(value('note')), 'typed');
    assert.equal(await tab.see(ACTIVE), 'note');
    // And again, now that its key is the newer page's.
    turn = 3;
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see('p.textContent'), '3');
    assert.equal(await tab.see(value('note')), 'typed');
    assert.equal(await tab.see('document.querySelectorAll(".wrong").length'), 1);
  });
});

test('a refusal that is about no answer takes the focus itself', async () => {
  await on(({ method }, response) => {
    if (method === 'POST') drawn(response, form(field('note', 'typed')), { status: 409, above: refused('Already gone') });
    else drawn(response, form(field('note')));
  }, async (tab) => {
    await tab.click('#note');
    await tab.type('typed');
    await tab.click('#send');
    await tab.sees('document.activeElement.className === "refused"');
    // What was typed came back from the server, and is still theirs.
    assert.equal(await tab.see('jadpo.refresh()'), true);
    assert.equal(await tab.see(value('note')), 'typed');
    assert.equal(await tab.see('document.activeElement.className'), 'refused');
    // Pressing it again clears that, and is a new press.
    answer = ({ method }, response) => {
      if (method === 'POST') response.writeHead(303, { location: '/orders/1' }).end();
      else drawn(response, form(''));
    };
    await tab.click('#send');
    await tab.sees('!document.querySelector(".refused")');
    assert.equal(asked.filter(({ method }) => method === 'POST').length, 2);
  });
});

test('it can’t be pressed twice while it runs, and a refresh waits for it', async () => {
  let release;
  await on(({ method }, response) => {
    if (method === 'POST') release = () => response.writeHead(303, { location: '/orders/1' }).end();
    else drawn(response, `<p id="p">${asked.length}</p>${form(field('note'))}`);
  }, async (tab) => {
    await tab.click('#note');
    await tab.type('typed');
    await tab.enter();
    await tab.click('#send');
    await tab.see('void (window.fresh = jadpo.refresh())');
    await until(() => release);
    await tab.sees(`${SAID} === '${WORDS.sending}' && ${SHOWN}`);
    assert.equal(await tab.see('document.getElementById("send").getAttribute("aria-disabled")'), 'true');
    await wait(100);
    assert.equal(asked.length, 2);
    release();
    assert.equal(await tab.see('fresh'), true);
    assert.equal(asked.length, 4);
    assert.equal(await tab.see('p.textContent'), '4');
    // What was sent is done with.
    assert.equal(await tab.see(value('note')), '');
    assert.equal(await tab.see(SHOWN), false);
  });
});

test('a refresh being answered as a button is pressed doesn’t undo the press', async () => {
  let done = false;
  let old;
  await on(({ method, count }, response) => {
    if (method === 'POST') {
      done = true;
      response.writeHead(303, { location: '/orders/1' }).end();
      setTimeout(() => old(), 100);
      return;
    }
    const inside = `<p id="p">${done ? 'done' : 'waiting'}</p>${form('')}`;
    if (count === 2) old = () => drawn(response, inside);
    else drawn(response, inside);
  }, async (tab) => {
    await tab.see('void (window.fresh = jadpo.refresh())');
    await until(() => old);
    await tab.click('#send');
    assert.equal(await tab.see('fresh'), true);
    await wait(200);
    assert.equal(await tab.see('p.textContent'), 'done');
  });
});

test('a lost connection keeps what was typed and the same key, so trying again does it once', async () => {
  let cut = true;
  await on(({ method, count }, response) => {
    if (method === 'POST' && cut) response.destroy();
    else if (method === 'POST') response.writeHead(303, { location: '/orders/1' }).end();
    else drawn(response, `<p>${count}</p>${form(field('note'), 'note', `key-${count}`)}`);
  }, async (tab) => {
    await tab.click('#note');
    await tab.type('typed');
    await tab.enter();
    await tab.sees(`${SAID} === '${WORDS.lost}' && ${SHOWN}`);
    assert.equal(await tab.see(value('note')), 'typed');
    assert.equal(await tab.see(ACTIVE), 'note');
    assert.equal(await tab.see('document.getElementById("send").hasAttribute("aria-disabled")'), false);
    // Even once the page has been brought up to date.
    assert.equal(await tab.see('jadpo.refresh()'), true);
    assert.equal(await tab.see(value('note')), 'typed');
    cut = false;
    await tab.enter();
    await tab.sees(`${value('note')} === ''`);
    // A browser may send a press again itself when its connection drops.
    const sent = asked.filter(({ method }) => method === 'POST').map(({ body }) => body);
    assert.ok(sent.length >= 2);
    assert.equal(new Set(sent).size, 1, sent.join('\n'));
    assert.match(sent[0], /_key=key-1&/);
    assert.notEqual(await tab.see('document.querySelector("[name=_key]").value'), 'key-1');
  });
});

test('a press that may still be running keeps its key, and one never answered is given up on', async () => {
  let how = 'never';
  await on(({ method, count }, response) => {
    const inside = form(field('note'), 'note', `key-${count}`);
    if (method === 'GET') drawn(response, inside);
    else if (how === 'running') drawn(response, inside, { status: 409, above: refused('Still running'), headers: { 'jadpo-unsettled': '1' } });
    else if (how === 'down') drawn(response, '', { status: 503, title: 'Busy' });
  }, async (tab) => {
    const key = 'document.querySelector("[name=_key]").value';
    await tab.click('#send');
    await tab.sees(`${SAID} === '${WORDS.lost}'`);
    how = 'running';
    await tab.click('#send');
    await tab.sees('!!document.querySelector(".refused")');
    assert.equal(await tab.see(key), 'key-1');
    how = 'down';
    await tab.click('#send');
    await tab.sees(`${SAID} === '${WORDS.lost}'`);
    assert.equal(await tab.see('!!document.getElementById("note")'), true);
    assert.equal(await tab.see(key), 'key-1');
  }, { before: SOON });
});

test('any other form is the browser’s to send, a form of several steps among them', async () => {
  const steps = '<div data-press><form method="post"><input type="hidden" name="_step" value="one"><input id="note" name="note"><button id="send" name="_go" value="next">Continue</button></form></div>';
  for (const inside of [steps, form('').replace(' data-press', '')]) {
    await on(({ method }, response) => drawn(response, inside, { title: method }), async (tab) => {
      assert.equal(await tab.see('jadpo.refresh()'), inside !== steps);
      await tab.loaded(() => tab.click('#send'));
      assert.equal(await tab.see('document.title'), 'POST');
    });
  }
});

// Runs `work` with another site that people are sent to, and what it was asked.
async function elsewhere(work) {
  const seen = [];
  const other = createServer(({ method, url }, response) => {
    if (url !== '/favicon.ico') seen.push(`${method} ${url}`);
    response.writeHead(200, { 'content-type': 'text/html' });
    response.end('<title>Elsewhere</title>');
  });
  await new Promise((done) => { other.listen(0, '127.0.0.1', done); });
  try {
    await work(`http://127.0.0.1:${other.address().port}`, seen);
  } finally {
    other.closeAllConnections();
    other.close();
  }
}
const leaving = () => form(field('note'), 'pay').replace('method="post"', 'method="post" data-leaves');

test('a button that leaves for another site gets there, with the script and without', async () => {
  for (const script of [true, false]) {
    await elsewhere(async (other, seen) => {
      await on(({ method }, response) => {
        if (method === 'POST') response.writeHead(303, { location: `${other}/pay/1` }).end();
        else drawn(response, leaving(), { sites: ` ${other}` });
      }, async (tab) => {
        await tab.click('#note');
        await tab.type('for Sam');
        await tab.loaded(() => tab.click('#send'));
        assert.equal(await tab.see('location.href'), `${other}/pay/1`);
        assert.deepEqual(seen, ['GET /pay/1']);
        const sent = asked.filter(({ method }) => method === 'POST').map(({ body }) => body);
        assert.deepEqual(sent, ['note=for+Sam&_key=key-1&_csrf=token&_press=placed.pay']);
      }, { script });
    });
  }
});

test('leaving the page while it asks says nothing', async () => {
  await on(({ url, count }, response) => {
    if (count === 1 || url === '/next') drawn(response, '');
  }, async (tab) => {
    await tab.see(`(() => {
      addEventListener('pagehide', () => setTimeout(() => {}, 0));
      void jadpo.refresh().then((fresh) => { sessionStorage.setItem('fresh', fresh + ' ' + ${SAID}); });
    })()`);
    await until(() => asked.length === 2);
    await tab.loaded(() => tab.see('void location.assign("/next")'));
    assert.notEqual(await tab.see('sessionStorage.getItem("fresh")'), `false ${WORDS.stale}`);
  });
});

const LIVE = ' data-press data-start="live" data-live="/api/live"';
// Waits shortened: how long before listening again, and between two updates.
const QUICK = 'const wait = setTimeout; window.setTimeout = (work, ms, ...rest) => wait(work, ms / 10, ...rest);';
async function live(work, { draws, ...options } = {}) {
  [sockets, upgrades, admits] = [[], [], () => true];
  let turn = 0;
  const draw = draws ?? ((_, response) => { turn += 1; drawn(response, `<p id="turn">${turn}</p>${form(field('note'))}`, { live: LIVE }); });
  await on(draw, async (tab) => {
    await until(() => sockets.length === 1, 'a socket');
    // Whatever changed before it was listening.
    await until(() => asked.length === 2, 'the page again');
    await wait(150);
    await work(tab);
  }, { before: QUICK, ...options });
}

test('a page that listens is brought up to date by each message, on one socket', async () => {
  await live(async (tab) => {
    await tab.click('#note');
    await tab.type('half');
    sockets[0].tell('{"type":"pong"}');
    await wait(250);
    assert.equal(asked.length, 2);
    for (const turn of [3, 4]) {
      sockets[0].tell('{"type":"workshop.Changed","data":{"html":"<b>no</b>"}}');
      await tab.sees(`document.getElementById('turn').textContent === '${turn}'`);
      await wait(150);
    }
    assert.equal(await tab.see(value('note')), 'half');
    assert.equal(await tab.see('document.querySelector("b")'), null);
    // Many at once are one or two updates.
    for (let n = 0; n < 20; n += 1) sockets[0].tell('{}');
    await wait(500);
    assert.ok(asked.length <= 6, String(asked.length));
    assert.deepEqual(upgrades, ['/api/live']);
    assert.equal(tab.loads(), 1);
  });
});

test('a button that leaves for another site gets there from a page that was brought up to date', async () => {
  await elsewhere(async (other, seen) => {
    let ready = false;
    let held;
    await live(async (tab) => {
      ready = true;
      sockets[0].tell('{}');
      await tab.sees('!!document.getElementById("send")');
      assert.equal(tab.loads(), 1);
      await tab.click('#send');
      await until(() => held, 'the press');
      // What was pressed changes the record, which the page hears of first.
      const before = asked.length;
      sockets[0].tell('{}');
      await until(() => asked.length > before, 'the page again');
      await wait(150);
      await tab.loaded(() => held.writeHead(303, { location: `${other}/pay/1` }).end());
      assert.equal(await tab.see('location.href'), `${other}/pay/1`);
      assert.deepEqual(seen, ['GET /pay/1']);
    }, {
      draws({ method }, response) {
        if (method === 'POST') held = response;
        else drawn(response, ready ? leaving() : '', { live: LIVE, sites: ` ${other}` });
      },
    });
  });
});

test('it listens again after a drop, and catches up, but not once it may not hear', async () => {
  await live(async (tab) => {
    sockets[0].drop();
    await until(() => upgrades.length === 2, 'another socket');
    await until(() => asked.length === 3, 'the page again');
    // Refused a while, it goes on asking, more and more slowly.
    admits = () => false;
    sockets[0].drop();
    await until(() => upgrades.length === 5, 'three more tries');
    admits = () => true;
    await until(() => sockets.length === 1, 'a socket again');
    await until(() => asked.length === 4, 'the page again');
    await wait(150);
    const tries = upgrades.length;
    sockets[0].close(1008);
    await until(() => asked.length === 5, 'what is so now');
    await wait(400);
    assert.equal(upgrades.length, tries);
  });
});

test('a page on its way to another says nothing when it can’t be brought up to date', async () => {
  let held;
  let up = true;
  await live(async (tab) => {
    await tab.click('#send');
    await until(() => held, 'the press');
    up = false;
    const before = asked.length;
    sockets[0].tell('{}');
    // Safari sends nothing by now, which it learns at once.
    for (let n = 0; n < 75 && asked.length === before; n += 1) await wait(20);
    await wait(150);
    held.writeHead(204).end(); // It stays, so what it said can be read.
    await wait(150);
    assert.notEqual(await tab.see(SAID), WORDS.stale);
  }, {
    draws({ method }, response) {
      if (method === 'POST') held = response;
      else if (up) drawn(response, leaving(), { live: LIVE });
      else response.destroy();
    },
  });
});

test('a page nobody is looking at waits, and one replaced by a page that does not listen stops', async () => {
  let listens = true;
  const draws = (_, response) => drawn(response, '<p>Here</p>', { live: listens ? LIVE : '' });
  await live(async (tab) => {
    const look = (hidden) => tab.see(`(() => {
      Object.defineProperty(document, 'hidden', { value: ${hidden}, configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    })()`);
    await look(true);
    for (let n = 0; n < 3; n += 1) sockets[0].tell('{}');
    await wait(300);
    assert.equal(asked.length, 2);
    await look(false);
    await until(() => asked.length === 3, 'the page again');
    await wait(150);
    assert.equal(asked.length, 3);
    listens = false;
    sockets[0].tell('{}');
    await until(() => sockets.length === 0, 'the socket to close');
    await wait(300);
    assert.deepEqual(upgrades, ['/api/live']);
  }, { draws });
});

const keeps = (row, key) => `<form method="post" data-keep><input type="hidden" name="_key" value="${key}"><input type="hidden" name="_row.id" value="${row}"><button type="submit" name="_press" value="card.start" id="${row}">Start ${row}</button></form>`;
// A board of two cards, whose server is out of reach while `away`, and loses
// presses while `deaf`.
function board() {
  const held = { away: false, done: [], turn: 0 };
  held.draws = ({ method, body }, response) => {
    if (held.away || (held.deaf && method === 'POST')) { response.destroy(); return; }
    const sent = new URLSearchParams(body);
    if (method === 'POST') {
      if (held.refuses) { drawn(response, held.cards(), { status: 409, above: refused('Moved on'), live: ' data-press' }); return; }
      if (!held.done.some(([key]) => key === sent.get('_key'))) held.done.push([sent.get('_key'), sent.get('_row.id')]);
    }
    held.turn += 1;
    drawn(response, held.cards(), { live: ' data-press' });
  };
  held.cards = () => ['a', 'b'].filter((row) => !held.done.some(([, done]) => done === row)).map((row) => keeps(row, `${row}-${held.turn}`)).join('') + '<p>End</p>';
  return held;
}
const HELD = (row) => `document.getElementById('${row}').form.hasAttribute('data-kept')`;

test('presses made with no connection are kept, and each is done once when there is one', async () => {
  const held = board();
  await on(held.draws, async (tab) => {
    held.away = true;
    await tab.click('#a');
    await tab.sees(`${SAID} === '${WORDS.waiting}' && ${HELD('a')}`);
    // Another is taken meanwhile, and the same one again is still one.
    await tab.click('#b');
    await tab.click('#a');
    await tab.sees(HELD('b'));
    held.away = false;
    await tab.sees("!document.querySelector('form')");
    assert.deepEqual(held.done, [['a-1', 'a'], ['b-1', 'b']]);
    assert.equal(await tab.see(SHOWN), false);
    assert.equal(await tab.see('sessionStorage.length'), 0);
    assert.equal(tab.loads(), 1);
  }, { before: QUICK });
});

test('a kept press outlives the page being loaded again, and one that is refused says why', async () => {
  const held = board();
  await on(held.draws, async (tab) => {
    held.away = true;
    await tab.click('#a');
    await tab.sees(HELD('a'));
    // The first try has gone, so it can't be answered once this is back.
    await until(() => asked.some(({ method }) => method === 'POST'), 'the first try');
    // Pages load again before a press is heard, so it can't be sent by the
    // page being left.
    held.deaf = true;
    held.away = false;
    held.refuses = true;
    await tab.loaded(async () => {
      tab.see('location.reload()').catch(() => {});
      // The browser asks first, since it would be lost with the tab.
      await until(() => tab.call('Page.handleJavaScriptDialog', { accept: true }).then(() => true, () => false), 'being asked');
    });
    held.deaf = false;
    await tab.sees("document.querySelector('.refused')?.textContent === 'Moved on'");
    assert.equal(await tab.see(HELD('a')), false);
    const sent = asked.filter(({ method }) => method === 'POST').map(({ body }) => new URLSearchParams(body).get('_key'));
    assert.deepEqual([...new Set(sent)], ['a-1']);
  });
});

test('a button that asks a bit at a time leads to what it asks for next', async () => {
  const asks = (more) => `<form method="post"><label>Colour <select id="dye" name="dye"><option>Red</option></select></label>${more}<input type="hidden" name="_key" value="k"><button type="submit" name="_press" value="actions.add" id="add">Add</button></form>`;
  await on(({ method }, response) => {
    drawn(response, asks(method === 'POST' ? '<label>Size <select id="cut" name="cut"><option>Small</option></select></label>' : ''), { live: ' data-press' });
  }, async (tab) => {
    await tab.click('#add');
    await tab.sees("document.activeElement.id === 'cut'");
  });
});

test('filling a basket leaves whoever pressed on what they added, or took out', async () => {
  let held = [];
  const line = (id) => (held.includes(id)
    ? `<input name="lines.${id}" value="1" aria-label="How many of ${id}"><button type="submit" name="_go" value="remove:lines.${id}">Remove ${id}</button>`
    : `<button type="submit" name="_go" value="add:lines.${id}">Add ${id}</button>`);
  const basket = (button, ids) => `<div data-press><form method="post"><input type="hidden" name="_press" value="placed.${button}"><button type="submit" class="first"></button>${ids.map((id) => line(id)).join('')}<button type="submit" name="_press" value="placed.${button}">Order</button></form></div>`;
  await on(({ method, body }, response) => {
    if (method === 'POST') {
      const [does, name] = new URLSearchParams(body).get('_go').split(':');
      const id = name.slice('lines.'.length);
      held = does === 'add' ? [...held, id] : held.filter((other) => other !== id);
    }
    // Both ask for the same bread: only the second is being filled.
    drawn(response, `<div data-press><form method="post"><button type="submit" name="_go" value="add:lines.rye">Add rye</button><button type="submit" name="_press" value="placed.gift">Send</button></form></div>${basket('more', ['rye', 'bun'])}`);
  }, async (tab) => {
    const press = (value) => tab.see(`(() => { const el = [...document.querySelectorAll('button[value="${value}"]')].pop(); el.focus(); el.click(); })()`);
    await press('add:lines.rye');
    await tab.sees("document.activeElement.name === 'lines.rye'");
    assert.deepEqual(new URLSearchParams(asked.at(-1).body).getAll('_press'), ['placed.more']);
    await press('remove:lines.rye');
    await tab.sees("document.activeElement.value === 'add:lines.rye'");
    assert.equal(await tab.see("document.activeElement.form === document.forms[1]"), true);
  });
});

test('kept presses are tidied away when the session they were made in has gone', async () => {
  for (const next of ['bo', '']) {
    let who = 'ada';
    const draws = ({ method }, response) => {
      if (method === 'POST') { response.destroy(); return; }
      const token = who && `<input type="hidden" name="_csrf" value="${who}">`;
      drawn(response, keeps('a', 'a-1').replace('<button', `${token}<input id="note" name="note"><button`), { live: ` data-press${who && ` data-csrf="${who}"`}` });
    };
    await on(draws, async (tab) => {
      await tab.click('#note');
      await tab.type('mine');
      await tab.click('#a');
      await tab.sees(HELD('a'));
      // One made on another page, and something of the app's own.
      await tab.see("sessionStorage.setItem('jadpo-kept /other', sessionStorage.getItem('jadpo-kept /orders/1')), sessionStorage.setItem('theirs', '1')");
      who = next;
      const before = asked.length;
      await tab.loaded(async () => {
        tab.see('location.reload()').catch(() => {});
        await until(() => tab.call('Page.handleJavaScriptDialog', { accept: true }).then(() => true, () => false), 'being asked');
      });
      await tab.sees(`${SAID} === '${WORDS.lost}'`);
      assert.deepEqual(await tab.see('Object.keys(sessionStorage)'), ['theirs']);
      // The page being left may try once more, which gets no answer.
      const since = asked.slice(before);
      const sent = since.slice(since.findIndex(({ method }) => method === 'GET')).filter(({ method }) => method === 'POST');
      assert.equal(sent.length, 0);
      assert.equal(await tab.see(HELD('a')), false);
      assert.equal(await tab.see(value('note')), '');
      await tab.see('sessionStorage.clear()');
    });
  }
});

// A list whose buttons show what they do at once: pressing one packs its row,
// or takes it away when it is `gone`. `keep` keeps a press for later too.
function packing({ keep = false, gone = false, csrf = '', hold = 0 } = {}) {
  const held = { away: false, refuses: [], packed: [], keys: [], hold, turn: 0 };
  const row = (id, at, packed, then) => `<li><span id="row-${at}">${id} ${packed ? 'packed' : 'to pack'}</span><form method="post" data-now${keep ? ' data-keep' : ''}><input type="hidden" name="_key" value="${id}-${held.turn}">${csrf && `<input type="hidden" name="_csrf" value="${csrf}">`}<input type="hidden" name="_row.id" value="${id}"><button type="submit" name="_press" value="each.pack" aria-describedby="row-${at}">Pack ${id}</button></form>${then}</li>`;
  held.rows = () => ['a', 'b', 'c'].filter((id) => !gone || !held.packed.includes(id)).map((id, at) => row(id, at, held.packed.includes(id), `<template data-then="each.pack">${gone ? '' : row(id, at, true, '')}</template>`)).join('');
  held.draws = ({ method, body }, response) => {
    if (held.away) { response.destroy(); return; }
    const live = ` data-press${csrf && ` data-csrf="${csrf}"`}`;
    const list = () => `<input id="note" name="note"><ul>${held.rows()}</ul>`;
    if (method !== 'POST') { drawn(response, list(), { live }); return; }
    const sent = new URLSearchParams(body);
    const id = sent.get('_row.id');
    setTimeout(() => {
      held.turn += 1;
      held.keys.push(sent.get('_key'));
      if (held.refuses.includes(id)) { drawn(response, list(), { status: 409, above: refused('No room'), live }); return; }
      if (!held.packed.includes(id)) held.packed.push(id);
      drawn(response, list(), { live });
    }, held.hold);
  };
  return held;
}
const ROWS = '[...document.querySelectorAll("li>span")].map((el) => el.textContent).join()';
const pack = (id) => `[...document.querySelectorAll('button[name=_press]')].find((el) => el.textContent === 'Pack ${id}').click()`;

test('what a press does is shown before the server has answered, and stays once it has', async () => {
  const held = packing({ hold: 400 });
  await on(held.draws, async (tab) => {
    await tab.click('#note');
    await tab.type('mine');
    await tab.see(pack('a'));
    assert.equal(await tab.see(ROWS), 'a packed,b to pack,c to pack');
    await tab.see(pack('b'));
    assert.equal(await tab.see(ROWS), 'a packed,b packed,c to pack');
    assert.deepEqual(held.packed, []);
    // Pressed again before the answer, it isn't sent again.
    await tab.see(pack('a'));
    // The first answer says nothing of the second press, which is still shown.
    await until(() => held.packed.length === 1, 'the first');
    await wait(100);
    assert.equal(await tab.see(ROWS), 'a packed,b packed,c to pack');
    await until(() => held.packed.length === 2, 'the second');
    await tab.sees("!document.querySelector('[data-foretold]')");
    assert.equal(await tab.see(ROWS), 'a packed,b packed,c to pack');
    assert.equal(held.keys.length, 2);
    assert.equal(await tab.see(value('note')), 'mine');
    assert.equal(await tab.see('sessionStorage.length'), 0);
    assert.equal(tab.loads(), 1);
  });
});

test('a press the server refuses is put back, and each says what was refused', async () => {
  const held = packing({ hold: 100 });
  held.refuses = ['a', 'b'];
  await on(held.draws, async (tab) => {
    for (const id of ['a', 'b', 'c']) await tab.see(pack(id));
    assert.equal(await tab.see(ROWS), 'a packed,b packed,c packed');
    await until(() => held.packed.length === 1, 'the last');
    await tab.sees("!document.querySelector('[data-foretold]')");
    assert.equal(await tab.see(ROWS), 'a to pack,b to pack,c packed');
    const why = "[...document.querySelectorAll('.refused')].map((el) => el.innerText).join('|')";
    assert.equal(await tab.see(why), 'Pack b\nNo room|Pack a\nNo room');
    // They are gone once something else is pressed.
    held.refuses = [];
    await tab.see(pack('a'));
    await tab.sees("!document.querySelector('.refused')");
    await until(() => held.packed.length === 2, 'the press');
  });
});

test('a press that is not kept is taken back when nothing answers, and is the same press again', async () => {
  const held = packing();
  await on(held.draws, async (tab) => {
    held.away = true;
    await tab.see(pack('a'));
    await tab.sees(`${SAID} === '${WORDS.lost}'`);
    assert.equal(await tab.see(ROWS), 'a to pack,b to pack,c to pack');
    held.away = false;
    await tab.see(pack('a'));
    await until(() => held.packed.length === 1, 'the press');
    assert.deepEqual(held.keys, ['a-0']);
  });
});

test('one that is kept stays shown with no connection, through the page being loaded again', async () => {
  const held = packing({ keep: true });
  await on(held.draws, async (tab) => {
    held.away = true;
    await tab.see(pack('b'));
    await tab.sees(`${SAID} === '${WORDS.waiting}'`);
    assert.equal(await tab.see(ROWS), 'a to pack,b packed,c to pack');
    assert.equal(await tab.see("document.querySelectorAll('[data-unsure]').length"), 1);
    held.away = false;
    held.hold = 500;
    await tab.loaded(async () => {
      tab.see('location.reload()').catch(() => {});
      await until(() => tab.call('Page.handleJavaScriptDialog', { accept: true }).then(() => true, () => false), 'being asked');
    });
    assert.equal(await tab.see(ROWS), 'a to pack,b packed,c to pack');
    await until(() => held.packed.length === 1, 'the press');
    await tab.sees("!document.querySelector('[data-foretold]') && !sessionStorage.length");
    assert.deepEqual([...new Set(held.keys)], ['b-0']);
  }, { before: QUICK });
});

test('a row that goes leaves whoever pressed it on the one that takes its place', async () => {
  const held = packing({ gone: true, hold: 200 });
  await on(held.draws, async (tab) => {
    await tab.see("document.querySelector('[aria-describedby=row-1]').focus()");
    await tab.see(pack('b'));
    assert.equal(await tab.see(ROWS), 'a to pack,c to pack');
    assert.equal(await tab.see('document.activeElement.textContent'), 'c to pack');
    await until(() => held.packed.length === 1, 'the press');
    await tab.sees("!document.querySelector('[data-foretold]')");
    await wait(100);
    assert.equal(await tab.see('document.activeElement.textContent'), 'c to pack');
  });
});

test('a page shows what its own button does at once', async () => {
  let on_ = false;
  const lamp = (lit) => `<p>${lit ? 'Lit' : 'Dark'}</p><form method="post" data-now><input type="hidden" name="_key" value="k-${lit}"><button type="submit" name="_press" value="actions.flip" id="flip">Flip</button></form>`;
  await on(({ method }, response) => {
    const answers = () => drawn(response, `${lamp(on_)}<template data-then="actions.flip"><h1>Lamp ${on_ ? 'off' : 'on'}</h1>${lamp(!on_)}</template>`, { title: `Lamp ${on_ ? 'on' : 'off'}`, live: ' data-press' });
    if (method !== 'POST') { answers(); return; }
    setTimeout(() => { on_ = !on_; answers(); }, 300);
  }, async (tab) => {
    await tab.click('#flip');
    assert.equal(await tab.see("document.querySelector('main').innerText.replace(/\\s+/g, ' ')"), 'Lamp on Lit Flip');
    assert.equal(on_, false);
    await tab.sees("!document.querySelector('[data-foretold]')");
    assert.equal(await tab.see("document.querySelector('main').innerText.replace(/\\s+/g, ' ')"), 'Lamp on Lit Flip');
  });
});

test('a press is kept for 7 days for someone signed in, and for 20 hours with nobody', async () => {
  const hour = 3600000;
  for (const [csrf, hours, kept] of [['ada', 167, true], ['ada', 169, false], ['', 19, true], ['', 21, false]]) {
    const held = packing({ keep: true, csrf, hold: 300 });
    await on(held.draws, async (tab) => {
      const body = new URLSearchParams({ _key: 'k', ...(csrf && { _csrf: csrf }), '_row.id': 'a', _press: 'each.pack' });
      const press = { which: '_press each.pack _row.id=a', to: `${site}/orders/1`, at: Date.now() - hours * hour, body: String(body), tries: 0, now: true };
      await tab.see(`sessionStorage.setItem('jadpo-kept /orders/1', ${JSON.stringify(JSON.stringify([press]))})`);
      await tab.loaded(() => { tab.see('location.reload()').catch(() => {}); });
      if (kept) await until(() => held.packed.length === 1, 'the press');
      else await tab.sees(`${SAID} === '${WORDS.lost}'`);
      assert.equal(held.packed.length, kept ? 1 : 0, `${csrf} ${hours}`);
      await tab.sees('!sessionStorage.length');
      assert.equal(await tab.see(ROWS), `a ${kept ? 'packed' : 'to pack'},b to pack,c to pack`);
    });
  }
});

test('signing out leaves nothing of what was kept on the device', async () => {
  const held = packing({ keep: true, csrf: 'ada' });
  const top = '<header class="site"><form method="post" action="/_jadpo/press"><button type="submit" name="_press" value="header.sign_out" id="out">Sign out</button></form></header>';
  await on((request, response) => {
    if (request.url === '/_jadpo/press') { response.writeHead(204).end(); return; }
    held.draws(request, { ...response, destroy: () => response.destroy(), writeHead: (...sent) => response.writeHead(...sent), end: (html) => response.end(html.replace('<body>', `<body>${top}`)) });
  }, async (tab) => {
    held.away = true;
    await tab.see(pack('a'));
    await tab.sees(`${SAID} === '${WORDS.waiting}' && sessionStorage.length === 1`);
    tab.see("document.getElementById('out').click()").catch(() => {});
    await until(() => tab.call('Page.handleJavaScriptDialog', { accept: true }).then(() => true, () => false), 'being asked');
    await tab.sees('sessionStorage.length === 0');
  });
});

test('a lost press of one row never gives its key to another row', async () => {
  let away = true;
  const rows = () => ['a', 'b'].map((row) => keeps(row, `${row}-${asked.length}`).replace(' data-keep', '')).join('');
  await on(({ method }, response) => {
    if (method === 'POST' && away) response.destroy();
    else drawn(response, rows(), { live: ' data-press' });
  }, async (tab) => {
    await tab.click('#a');
    await tab.sees(`${SAID} === '${WORDS.lost}'`);
    away = false;
    await tab.see('jadpo.refresh()');
    const keys = await tab.see('[...document.querySelectorAll("[name=_key]")].map((key) => key.value)');
    assert.equal(keys[0], 'a-1');
    assert.notEqual(keys[1], 'a-1');
  });
});

// ---- A component of the app's own

const part = (inside, given = {}) => {
  const all = JSON.stringify({ words: {}, settings: {}, calls: ['move'], csrf: 'token', ...given });
  return `<div class="component-lanes" data-start="cards.lanes" data-given="${all.replaceAll('&', '&amp;').replaceAll('"', '&quot;')}">${inside}</div>`;
};
const answers = (response, status, json, headers = {}) => {
  response.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store', 'jadpo-page': 'one', ...headers });
  response.end(json === undefined ? '' : JSON.stringify(json));
};
const refuses = (response, status, code, message, headers) => answers(response, status, { error: { code, message, request_id: 'req_1' } }, headers);
// Runs `work` on a page whose component's file is `source`.
async function using(source, draws, work, options) {
  component = `jadpo.component('cards.lanes', (() => { 'use strict';\n${source}\nreturn start; })());\n`;
  try {
    await on(draws, work, options);
  } finally {
    component = '';
  }
}
const HANDS = "function start(el, given) { window.el = el; window.given = given; window.begun = (window.begun ?? 0) + 1; return () => { window.ended = (window.ended ?? 0) + 1; }; }";
const sends = () => asked.filter(({ method }) => method === 'POST').map(({ body }) => Object.fromEntries(new URLSearchParams(body)));

test('a component is given its element, data, words and settings, and nothing it could change', async () => {
  const given = { data: [{ title: '<b>"A" & \'B\'' }], words: { help: 'Help', moved: ['', 'card', ' is in ', 'lane', '.'] }, settings: { wide: 4 } };
  await using(HANDS, (_, response) => drawn(response, part('<p id="in">Drawn</p>', given)), async (tab) => {
    await tab.sees('window.begun === 1');
    assert.equal(await tab.see('el.className + " " + el.textContent'), 'component-lanes Drawn');
    assert.deepEqual(await tab.see('given.data'), given.data);
    assert.equal(await tab.see('given.words.help'), 'Help');
    assert.equal(await tab.see('given.words.moved({ card: "<b>", lane: 0 })'), '<b> is in 0.');
    assert.equal(await tab.see('given.words.moved()'), ' is in .');
    assert.equal(await tab.see('given.settings.wide'), 4);
    assert.deepEqual(await tab.see('[given.words, given.settings, given.call].map(Object.isFrozen)'), [true, true, true]);
    assert.deepEqual(await tab.see('Object.keys(given.call)'), ['move']);
  });
});

test('calls go one at a time in order, each with a key of its own', async () => {
  let open = 0;
  await using(HANDS, ({ method, body }, response) => {
    if (method === 'GET') return drawn(response, part(''));
    open += 1;
    const alone = open === 1;
    setTimeout(() => { open -= 1; answers(response, 200, { alone, sent: JSON.parse(new URLSearchParams(body).get('_sent')) }); }, 60);
  }, async (tab) => {
    await tab.sees('!!window.given');
    const got = await tab.see('Promise.all([1, 2, 3].map((n) => given.call.move({ card_id: "a&b=c", n })))');
    assert.deepEqual(got, [1, 2, 3].map((n) => ({ alone: true, sent: { card_id: 'a&b=c', n } })));
    const made = sends();
    assert.ok(made.every((sent) => sent._call === 'move' && sent._csrf === 'token' && /^[0-9a-f]{32}$/.test(sent._key)));
    assert.equal(new Set(made.map((sent) => sent._key)).size, 3);
  });
});

test('a refusal carries its code and words, and one nobody catches is said', async () => {
  await using(HANDS, ({ method }, response) => {
    if (method === 'GET') drawn(response, part(''));
    else refuses(response, 409, 'lane_closed', 'That lane is closed.');
  }, async (tab) => {
    await tab.sees('!!window.given');
    assert.deepEqual(await tab.see('given.call.move({}).catch((error) => [error instanceof Error, error.code, error.message, !error.lost])'), [true, 'lane_closed', 'That lane is closed.', true]);
    await wait(80);
    assert.equal(await tab.see(SHOWN), false);
    await tab.see('void given.call.move({})');
    await tab.sees(`${SAID} === 'That lane is closed.'`);
    assert.equal(await tab.see(SHOWN), true);
    await until(() => tab.problems.length === 1);
  }, { problems: 1 });
});

test('a call nobody knows the end of keeps its key until it is known', async () => {
  let how = 'cut';
  await using(HANDS, ({ method }, response) => {
    if (method === 'GET') drawn(response, part(''));
    else if (how === 'cut') response.socket.destroy();
    else if (how === 'proxy') { response.writeHead(502, { 'content-type': 'text/html' }); response.end('<h1>Bad gateway</h1>'); }
    else if (how === 'running') refuses(response, 409, 'conflict', 'Still running.', { 'jadpo-unsettled': '1' });
    else answers(response, 204);
  }, async (tab) => {
    await tab.sees('!!window.given');
    const move = (n) => `given.call.move({ n: ${n} }).then(() => 'done', (error) => [error.lost === true, error.message])`;
    assert.deepEqual(await tab.see(move(1)), [true, WORDS.lost]);
    how = 'proxy';
    assert.deepEqual(await tab.see(move(1)), [true, WORDS.lost]);
    how = 'running';
    assert.deepEqual(await tab.see(move(1)), [false, 'Still running.']);
    how = 'done';
    assert.equal(await tab.see(move(2)), 'done');
    assert.equal(await tab.see(move(1)), 'done');
    assert.equal(await tab.see(move(1)), 'done');
    const keys = (n) => sends().filter((sent) => sent._sent === `{"n":${n}}`).map((sent) => sent._key);
    const first = keys(1);
    assert.equal(new Set(first.slice(0, -1)).size, 1, first.join());
    assert.notEqual(first.at(-1), first[0]);
    assert.notEqual(keys(2)[0], first[0]);
  });
});

test('a call that is never answered is given up on', async () => {
  await using(HANDS, ({ method }, response) => { if (method === 'GET') drawn(response, part('')); }, async (tab) => {
    await tab.sees('!!window.given');
    assert.equal(await tab.see('given.call.move({}).catch((error) => error.lost)'), true);
  }, { before: SOON });
});

test('someone signed out is asked to sign in, unless they would lose what they typed', async () => {
  let signedIn = true;
  const draws = ({ method }, response) => {
    if (method === 'POST') refuses(response, 401, 'authentication_required', 'Sign in.');
    else drawn(response, part('<input id="note">'), { title: signedIn ? 'Order' : 'Sign in' });
  };
  await using(HANDS, draws, async (tab) => {
    await tab.sees('!!window.given');
    signedIn = false;
    await tab.see('note.value = "typed"');
    assert.equal(await tab.see('given.call.move({}).catch((error) => error.code)'), 'authentication_required');
    await tab.sees(`${SAID} === '${WORDS.changed}'`);
    assert.equal(await tab.see('document.title'), 'Order');
    await tab.see('note.value = ""');
    await tab.loaded(() => tab.see('void given.call.move({}).catch(() => {})'));
    assert.equal(await tab.see('document.title'), 'Sign in');
  });
});

test('refreshing leaves a component alone until the server draws it otherwise', async () => {
  let lanes = 'one';
  let turn = 1;
  await using(HANDS, (_, response) => drawn(response, `<p id="turn">${turn}</p>${part(`<ul><li tabindex="0" id="card">${lanes}</li></ul><input id="note">`)}`), async (tab) => {
    await tab.sees('window.begun === 1');
    await tab.see('(() => { window.mine = el; const made = document.createElement("input"); made.id = "made"; made.value = "x"; el.append(made); note.value = "typed"; card.focus(); })()');
    turn = 2;
    assert.equal(await tab.see('jadpo.refresh()'), true);
    assert.equal(await tab.see('turn.textContent'), '2');
    assert.deepEqual(await tab.see('[begun, window.ended ?? 0, mine.isConnected, note.value, made.value, document.activeElement.id]'), [1, 0, true, 'typed', 'x', 'card']);
    await wait(80);
    await tab.see('jadpo.refresh()');
    await wait(80);
    assert.equal(await tab.see(SAID), '', 'nothing new was said to be');
    await tab.see('made.remove()');
    lanes = 'two';
    assert.equal(await tab.see('jadpo.refresh()'), true);
    assert.deepEqual(await tab.see('[begun, ended, mine.isConnected, el.isConnected, note.value, card.textContent]'), [2, 1, false, true, 'typed', 'two']);
  });
});

test('a refresh and a press wait for a call that is running', async () => {
  const log = [];
  await using(HANDS, ({ method, body }, response) => {
    if (method === 'GET') {
      log.push('GET');
      drawn(response, part('') + form(field('note')));
    } else if (body.includes('_call=')) {
      log.push('call');
      setTimeout(() => { log.push('called'); answers(response, 204); }, 150);
    } else {
      log.push('press');
      drawn(response, part('') + form(field('note'), 'note', 'key-2'), { status: 422, above: refused('No') });
    }
  }, async (tab) => {
    await tab.sees('!!window.given');
    await tab.see('(() => { void given.call.move({}); void jadpo.refresh(); })()');
    await tab.click('#send');
    await tab.sees('!!document.querySelector(".refused")');
    await until(() => log.length >= 5);
    assert.deepEqual(log.slice(0, 5), ['GET', 'call', 'called', 'press', 'GET']);
  });
});

// A form's question, its choices beside the component that stands in for them.
const question = (inside, chosen = '') => {
  const choice = (id, more = '') => `<div class="choice"><input type="radio" id="q-${id}" name="slot_id" value="${id}"${id === chosen ? ' checked' : ''}${more}><label for="q-${id}">${id}</label></div>`;
  const element = part(inside, { calls: [] }).replace('>', ' role="group" data-asks hidden>');
  return `<style>fieldset:has(>[data-asks]:not([hidden]))>.choices{display:none}</style><form method="post" id="asks"><fieldset><legend>When?</legend><div class="choices">${choice('mon')}${choice('tue')}${choice('wed', ' disabled')}</div>${element}</fieldset><button name="_go" value="next">Continue</button></form>`;
};
const CHOICES = 'document.querySelector(".choices").checkVisibility()';

test('a component that draws a question stands in for its choices, and gives one of them', async () => {
  await using(HANDS, (_, response) => drawn(response, question('<button id="day">Tuesday</button>', 'mon')), async (tab) => {
    await tab.sees('window.begun === 1');
    assert.deepEqual(await tab.see(`[el.hidden, ${CHOICES}]`), [false, false]);
    assert.equal(await tab.see('given.answer()'), 'mon');
    assert.equal(await tab.see('given.answer("tue")'), true);
    assert.equal(await tab.see('new FormData(document.getElementById("asks")).get("slot_id")'), 'tue');
    // One that is gone, or never was, changes nothing.
    assert.deepEqual(await tab.see('[given.answer("wed"), given.answer("sun"), given.answer()]'), [false, false, 'tue']);
    // Its buttons don't send the form.
    await tab.see('document.getElementById("day").click()');
    await wait(100);
    assert.equal(sends().length, 0);
  });
});

test('choices stay when the component that draws them fails to begin', async () => {
  await using("function start() { throw new Error('no begin'); }", (_, response) => drawn(response, question('')), async (tab) => {
    await wait(200);
    assert.deepEqual(await tab.see(`[document.querySelector("[data-asks]").hidden, ${CHOICES}]`), [true, true]);
  }, { problems: 1 });
});

// A page whose photo follows the colour someone picks: the coat's own, and
// a picture for two of its three colours.
const DOT = Buffer.from('R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==', 'base64');
const shot = (file, alt) => `<img class="photo" src="/dot.gif?${file}" alt="${alt}" decoding="async" data-file="${file}">`;
const colours = (picked = '', shown = shot('own', 'The coat')) => {
  const choice = (id, photo) => `<div class="choice"><input type="radio" id="${id}" name="dye" value="${id}"${id === picked ? ' checked' : ''}>${photo}<label for="${id}">${id}</label></div>`;
  return `<div data-follows="dye">${shown}<template>${shot('own', 'The coat')}</template></div><form method="post"><fieldset>${choice('moss', shot('moss', 'In moss'))}${choice('slate', shot('slate', 'In slate'))}${choice('rust', '<span class="photo"></span>')}</fieldset></form>`;
};
const pictured = (inside, more) => (request, response) => {
  if (request.url.startsWith('/dot.gif')) {
    response.writeHead(200, { 'content-type': 'image/gif' });
    return response.end(DOT);
  }
  return drawn(response, inside(), more?.());
};
const PHOTO = 'document.querySelector("[data-follows]>img")';

test('the photo follows what someone picks', async () => {
  await on(pictured(colours), async (tab) => {
    assert.equal(await tab.see(`${PHOTO}.alt`), 'The coat');
    await tab.click('#moss');
    assert.equal(await tab.see(`${PHOTO}.alt`), 'In moss');
    await tab.sees(`${PHOTO}.naturalWidth === 1`);
    await tab.click('#slate');
    assert.equal(await tab.see(`${PHOTO}.alt`), 'In slate');
    // One with no picture shows the page's own again.
    await tab.click('#rust');
    assert.equal(await tab.see(`${PHOTO}.alt`), 'The coat');
    await tab.sees(`${PHOTO}.naturalWidth === 1`);
    // Each stays beside its colour.
    assert.equal(await tab.see('document.querySelectorAll(".choice img").length'), 2);
  });
});

test('the photo someone picked stays while the page is brought up to date', async () => {
  await on(pictured(colours), async (tab) => {
    await tab.click('#slate');
    await tab.sees(`${PHOTO}.naturalWidth === 1`);
    await tab.see(`window.first = ${PHOTO}; jadpo.refresh()`);
    assert.equal(await tab.see(`${PHOTO}.alt`), 'In slate');
    assert.equal(await tab.see(`${PHOTO} === window.first`), true);
  });
  // The server draws one that was sent, and the page's own is still there.
  await on(pictured(() => colours('moss', shot('moss', 'In moss'))), async (tab) => {
    assert.equal(await tab.see(`${PHOTO}.alt`), 'In moss');
    await tab.click('#rust');
    assert.equal(await tab.see(`${PHOTO}.alt`), 'The coat');
  });
});

// A coat whose page starts with a colour chosen, and the sizes of that colour.
const offered = (dyes, dye, cuts, picked = '') => {
  const choice = (name, [value, words, left], at, on) => `<div class="choice"><input type="radio" id="add-${name}-${at}" name="${name}" value="${value}"${on === value ? ' checked' : ''}${left === 0 ? ' disabled' : ''}><label for="add-${name}-${at}">${words}${left == null ? '' : ` <span class="left">${left} left</span>`}</label></div>`;
  const list = (name, all, on) => `<fieldset class="field">${all.map((one, at) => choice(name, one, at, on)).join('')}</fieldset>`;
  return `<form method="post" data-opens="dye">${list('dye', dyes, dye)}${list('cut', cuts, picked)}<button name="_press" value=".add">Add</button></form>`;
};
const DYES = [['moss', 'Moss'], ['slate', 'Slate'], ['rust', 'Rust']];
const CUTS = {
  moss: [['m-s', 'Small', 4], ['m-m', 'Medium', 2]],
  slate: [['s-xs', 'Tiny', 1], ['s-s', 'Small', 3], ['s-m', 'Medium', 9]],
  rust: [['r-s', 'Small', 5], ['r-m', 'Medium', 0]],
};
const TICKED = '[...document.querySelectorAll("input:checked")].map((field) => field.value).join(" ")';

test('another colour brings its own sizes, and is in the address', async () => {
  const coat = ({ url }, response) => {
    const dye = new URL(url, site).searchParams.get('dye') ?? 'moss';
    drawn(response, offered(DYES, dye, CUTS[dye]));
  };
  await on(coat, async (tab) => {
    await tab.click('#add-cut-1');
    assert.equal(await tab.see(TICKED), 'moss m-m');
    await tab.click('#add-dye-1');
    // The size stays by its name, though it is another record.
    await tab.sees(`${TICKED} === 'slate s-m'`);
    assert.equal(await tab.see('new URL(location).searchParams.get("dye")'), 'slate');
    assert.equal(await tab.see('document.activeElement.value'), 'slate');
    // One that has sold out in this colour is chosen again.
    await tab.click('#add-dye-2');
    await tab.sees('document.querySelector("[value=r-s]")');
    assert.equal(await tab.see(TICKED), 'rust');
  });
});

test('what someone picked stays picked when its place in the list moves', async () => {
  let dyes = DYES;
  await on((_, response) => drawn(response, offered(dyes, '', [])), async (tab) => {
    await tab.click('#add-dye-1');
    dyes = [['fern', 'Fern'], ...DYES];
    await tab.see('jadpo.refresh()');
    await tab.sees('document.querySelector("[value=fern]")');
    assert.equal(await tab.see(TICKED), 'slate');
  });
});

test('a page with no photo of its own shows the one picked', async () => {
  const inside = () => colours('', '').replace(/<template>.*?<\/template>/, '<template></template>');
  await on(pictured(inside), async (tab) => {
    assert.equal(await tab.see(PHOTO), null);
    await tab.click('#moss');
    assert.equal(await tab.see(`${PHOTO}.alt`), 'In moss');
    await tab.click('#rust');
    assert.equal(await tab.see(PHOTO), null);
  });
});

test('what the header counts is brought up to date with the page', async () => {
  let many = 1;
  const top = () => `<header class="site"><nav><a href="/coats">Coats</a> <a id="basket" href="/basket">Basket (${many})</a></nav></header>`;
  await on((request, response) => drawn(response, `<p>${many}</p>`, { top: top() }), async (tab) => {
    await tab.see('document.getElementById("basket").focus(); window.link = document.activeElement');
    many = 2;
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see('document.getElementById("basket").textContent'), 'Basket (2)');
    // The link itself stays, with whatever was on it.
    assert.equal(await tab.see('document.activeElement === window.link'), true);
    assert.equal(await tab.see('document.querySelector("header a").textContent'), 'Coats');
  });
});

test('who is signed in is brought up to date in the header, and a menu stays open', async () => {
  let known = true;
  const top = () => `<header class="site"><nav><details class="opens menu"><summary id="menu">Menu</summary><ul><li><a href="/coats">Coats</a></li>${known
    ? '<li><a href="/account">Your account</a></li><li><form method="post" action="/_jadpo/press"><input type="hidden" name="_csrf" value="t"><button name="_press" value="header.sign_out">Sign out</button></form></li>'
    : '<li><a href="/sign-in">Sign in</a></li>'}</ul></details></nav></header>`;
  await on((request, response) => drawn(response, `<p>${known}</p>`, { top: top() }), async (tab) => {
    const ends = '[...document.querySelectorAll("header a, header button")].map((el) => el.textContent).join()';
    assert.equal(await tab.see(ends), 'Coats,Your account,Sign out');
    await tab.see('document.querySelector("details").open = true; document.getElementById("menu").focus()');
    known = false;
    await tab.see('jadpo.refresh()');
    assert.equal(await tab.see(ends), 'Coats,Sign in');
    assert.equal(await tab.see('document.querySelector("details").open'), true);
    assert.equal(await tab.see('document.activeElement.id'), 'menu');
  });
});

test('a row that slides has arrows while there is more of it', async () => {
  const row = (many) => `<div class="across"><ul style="display:grid;grid:auto/auto-flow 300px;overflow-x:auto;width:600px;margin:0;padding:0">${'<li>One</li>'.repeat(many)}</ul><div class="arrows" hidden><button type="button" value="-1">Back</button><button type="button" value="1">On</button></div></div>`;
  let many = 4;
  await on((_, response) => drawn(response, row(many)), async (tab) => {
    const off = '[...document.querySelectorAll(".arrows > button")].map((held) => held.disabled).join(" ")';
    assert.equal(await tab.see('document.querySelector(".arrows").hidden'), false);
    assert.equal(await tab.see(off), 'true false');
    await tab.click('.arrows > button:last-child');
    await tab.sees('document.querySelector(".across > ul").scrollLeft > 500');
    await tab.click('.arrows > button:last-child');
    await tab.sees(`${off} === 'false true'`);
    // Fewer rows fit, and there is nowhere to go.
    many = 2;
    await tab.see('jadpo.refresh()');
    await tab.sees('document.querySelector(".arrows").hidden');
  });
});

test('a time is written where its reader is, and again when the page is brought up to date', async () => {
  let at = ['2026-12-29T23:30:00Z', '29 December 2026 at 23:30 UTC'];
  const inside = () => `<p><time data-local datetime="${at[0]}">${at[1]}</time></p><p id="day">29 December 2026</p><time id="own" datetime="${at[0]}">theirs</time>`;
  const said = 'document.querySelector("time[data-local]").textContent';
  await on((request, response) => drawn(response, inside()), async (tab) => {
    await tab.call('Emulation.setTimezoneOverride', { timezoneId: 'Asia/Tokyo' });
    await tab.loaded(() => tab.see('location.reload()').catch(() => {}));
    await tab.sees(`${said}.startsWith('30 December 2026')`);
    assert.match(await tab.see(said), /^30 December 2026 at 0?8:30 GMT\+9$/);
    // A day with no time is the same day everywhere, and an app's own
    // component writes its own.
    assert.equal(await tab.see('document.getElementById("day").textContent'), '29 December 2026');
    assert.equal(await tab.see('document.getElementById("own").textContent'), 'theirs');
    at = ['2026-07-01T10:00:00Z', '1 July 2026 at 10:00 UTC'];
    await tab.see('jadpo.refresh()');
    assert.match(await tab.see(said), /^1 July 2026 at 19:00 GMT\+9$/);
  });
});

test('Escape and a press elsewhere close what is open behind a button', async () => {
  const top = '<header class="site"><nav><details class="opens menu"><summary id="menu">Menu</summary><ul><li><a id="coats" href="/coats">Coats</a></li></ul></details></nav></header>';
  await on((request, response) => drawn(response, '<p id="text">Hello</p>', { top }), async (tab) => {
    const open = 'document.querySelector("details").open';
    await tab.click('#menu');
    assert.equal(await tab.see(open), true);
    await tab.see('document.getElementById("coats").focus()');
    await tab.see('document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))');
    assert.equal(await tab.see(open), false);
    assert.equal(await tab.see('document.activeElement.id'), 'menu');
    await tab.click('#menu');
    assert.equal(await tab.see(open), true);
    await tab.click('#text');
    assert.equal(await tab.see(open), false);
  });
});

// ---- What a page says when something goes wrong

// An answer's id, and when it was made.
const id = (n) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const AT = 1700000000000;
const reports = () => asked.filter(({ url }) => url === '/_jadpo/report').map(({ body }) => JSON.parse(body));
const reporting = (draws) => (request, response) => {
  if (request.url === '/_jadpo/report') response.writeHead(202).end();
  else draws(request, response);
};
const GIVEN = '<div data-start="tally" data-given="{&quot;words&quot;:{},&quot;calls&quot;:[&quot;add&quot;],&quot;data&quot;:{},&quot;settings&quot;:{}}"><input id="many" aria-label="Many"><button type="button" id="add">Add</button></div>';
async function withComponent(text, work) {
  component = `jadpo.component('tally', (() => { 'use strict';\n${text}\nreturn start; })());\n`;
  try {
    await work();
  } finally {
    component = '';
  }
}

test('a component that fails is reported once, with what was done and none of what was typed', () => withComponent(`function start(el, { call }) {
  el.querySelector('#add').addEventListener('click', async () => {
    const text = el.querySelector('#many').value;
    await call.add({ stage: 'done', note: text });
    throw new TypeError('no room for ' + text);
  });
}`, () => on(reporting(({ method }, response) => {
  if (method === 'POST') response.writeHead(200, { 'jadpo-page': 'one', 'jadpo-sent': `${id(2)} ${AT + 1}` }).end('{}');
  else drawn(response, GIVEN + field('name') + '<label for="agree" id="says">I agree</label><input type="checkbox" id="agree" name="agree">', { sent: `${id(1)} ${AT}` });
}), async (tab) => {
  await tab.click('#name');
  await tab.type('Zoë Quill');
  await tab.click('#says');
  await tab.click('#many');
  await tab.type('zoe.quill@example.com 4111');
  await tab.click('#add');
  await until(() => reports().length === 1);
  await tab.click('#add');
  await until(() => asked.filter(({ method, url }) => method === 'POST' && url !== '/_jadpo/report').length === 2);
  await wait(200);
  assert.equal(reports().length, 1);
  const [sent] = reports();
  assert.equal(sent.what, 'script');
  assert.equal(sent.page, id(1));
  assert.equal(sent.path, '/orders/1');
  assert.equal(sent.name, 'TypeError');
  assert.equal(sent.message, 'no room for xxx.xxxxx@xxxxxxx.xxx 1111');
  assert.deepEqual(sent.at[0].slice(0, 2), ['/_jadpo/component.js', 6]);
  assert.ok(sent.zone && sent.language && sent.screen[0] && sent.window[0]);
  const steps = sent.steps.map(([, ...step]) => step);
  assert.deepEqual(steps.map(([did]) => did), ['click', 'typed', 'click', 'click', 'typed', 'click', 'ask', 'got']);
  assert.deepEqual(steps[1].slice(2), ['Xxë Xxxxx'.replace('xë', 'xẍ'), 'name']);
  assert.deepEqual(steps[6], ['ask', 1, 'call', 'add', { stage: 'done', note: 'xxx.xxxxx@xxxxxxx.xxx 1111' }]);
  assert.deepEqual(steps[7], ['got', 1, id(2)]);
  const all = asked.find(({ url }) => url === '/_jadpo/report').body;
  for (const typed of ['Zo', 'Quill', 'quill', 'example', '4111']) assert.ok(!all.includes(typed), typed);
  // Each request says which open page it is from.
  assert.ok(asked.filter(({ method, url }) => method === 'POST' && url !== '/_jadpo/report').every(({ headers }) => headers['jadpo-seen'] === id(1)));
}, { problems: 2 })));

test('an answer older than the one shown is reported, and one made just after is not', async () => {
  let at = AT;
  let count = 0;
  await on(reporting((_, response) => {
    count += 1;
    drawn(response, `<p>${count}</p>`, { sent: `${id(count)} ${at}` });
  }), async (tab) => {
    at += 5000;
    await tab.see('jadpo.refresh()');
    at -= 1000; // Another server's clock.
    await tab.see('jadpo.refresh()');
    await wait(100);
    assert.equal(reports().length, 0);
    at -= 9000;
    await tab.see('jadpo.refresh()');
    await until(() => reports().length === 1);
    const [sent] = reports();
    assert.equal(sent.what, 'order');
    assert.deepEqual(sent.steps.filter(([, did]) => did === 'got').map(([, , , which]) => which), [id(2), id(3), id(4)]);
  });
});

test('an error of anything else in the browser is not reported, nor any by a page that was given no id', async () => {
  const fail = `setTimeout(() => { throw new Error('mine'); }); Promise.reject(new Error('mine too')); jadpo.start('bad', () => { throw new Error('theirs'); });`;
  await on(reporting((_, response) => drawn(response, '<div data-start="bad"></div>', { sent: `${id(1)} ${AT}` })), async (tab) => {
    await tab.see(`(() => { ${fail} })()`);
    await wait(200);
    assert.equal(reports().length, 0);
  }, { problems: 3 });
  await withComponent("function start() { throw new Error('begins'); }", () => on(reporting((_, response) => drawn(response, GIVEN)), async () => {
    await wait(200);
    assert.equal(reports().length, 0);
    assert.ok(asked.every(({ headers }) => !headers['jadpo-seen']));
  }, { problems: 1 }));
});

test('a report made with no connection is sent once, when there is one', () => withComponent(`function start(el) {
  el.querySelector('#add').addEventListener('click', () => { throw new Error('begins'); });
}`, async () => {
  let up = false;
  await on((request, response) => {
    if (request.url !== '/_jadpo/report') drawn(response, GIVEN, { sent: `${id(1)} ${AT}` });
    else if (up) response.writeHead(202).end();
    else response.destroy();
  }, async (tab) => {
    await tab.click('#add');
    await until(() => reports().length > 0);
    await wait(300);
    up = true;
    asked = [];
    await tab.see("dispatchEvent(new Event('online'))");
    await tab.see("dispatchEvent(new Event('online'))");
    await until(() => reports().length === 1);
    await wait(200);
    assert.equal(reports().length, 1);
  }, { problems: 1 });
}));

// ---- A page that is wrong though nothing failed

// A component as the server draws it, saying `text`.
const piece = (text, inside = '') => `<div data-start="tally" data-given="{&quot;words&quot;:{},&quot;calls&quot;:[],&quot;data&quot;:{&quot;stage&quot;:&quot;${text}&quot;},&quot;settings&quot;:{}}"><p>${text}</p>${inside}</div>`;
const checks = () => asked.filter(({ headers }) => headers['jadpo-check']).length;

test('a component that still says what it did before is reported, and one that says it anew is not', async () => {
  const stuck = 'let first;\nfunction start(el) { const p = el.querySelector("p"); first ??= p.textContent; p.textContent = first; }';
  for (const [script, wrong] of [[stuck, true], ['function start(el) { el.querySelector("p").textContent += "."; }', false], ['function start() {}', false]]) {
    let count = 0;
    await withComponent(script, () => on(reporting((_, response) => {
      count += 1;
      drawn(response, piece(count > 1 ? 'Quoted' : 'Booked'), { sent: `${id(count)} ${AT + count} from${count} 0` });
    }), async (tab) => {
      await tab.see('jadpo.refresh()');
      await wait(800);
      assert.equal(reports().length, wrong ? 1 : 0, script);
      if (wrong) assert.deepEqual([reports()[0].what, reports()[0].on], ['old', ['0/1 div', 'tally']]);
      assert.equal(checks(), 0);
    }));
  }
});

test('a box that lost what was saved from it is reported, unless someone is typing', async () => {
  const clears = 'function start(el) { setTimeout(() => { for (const box of document.querySelectorAll("#note")) box.value = ""; }, 100); }';
  for (const [script, typing, wrong] of [[clears, false, true], [clears, true, false], ['function start() {}', false, false]]) {
    let note = '';
    let count = 0;
    await withComponent(script, () => on(reporting(({ method, body }, response) => {
      count += 1;
      if (method === 'POST') note = new URLSearchParams(body).get('note');
      drawn(response, piece(`Stage ${count}`) + form(field('note', note)), { live: ' data-press', sent: `${id(count)} ${AT + count} from${count} 0` });
    }), async (tab) => {
      await wait(200);
      await tab.click('#note');
      await tab.type('Zebedee');
      await tab.click('#send');
      await until(() => count === 2);
      if (typing) {
        await tab.click('#note');
        await tab.type('more');
      }
      await wait(900);
      assert.equal(reports().length, wrong ? 1 : 0, `${script} ${typing}`);
      if (!wrong) return;
      assert.deepEqual([reports()[0].what, reports()[0].on[1]], ['lost', 'note']);
      assert.ok(!JSON.stringify(reports()).includes('Zebedee'));
    }));
  }
});

test('an answer that was out of date is reported where the page would have heard of a change', async () => {
  // Its first answer after a press is one kept too long.
  for (const listens of [true, false]) {
    let stage = 'Booked';
    let count = 0;
    const draws = reporting(({ method }, response) => {
      count += 1;
      const said = stage;
      if (method === 'POST') stage = 'Quoted';
      drawn(response, `<p>${said}</p>${form('')}`, { live: listens ? LIVE : ' data-press', sent: `${id(count)} ${AT + count} ${said} 1` });
    });
    const work = async (tab) => {
      await tab.click('#send');
      await until(() => checks() > 0, 'a check');
      await wait(700);
      assert.equal(reports().length, listens ? 1 : 0);
      if (!listens) return;
      assert.equal(reports()[0].what, 'stale');
      assert.deepEqual(reports()[0].steps.filter(([, did]) => did === 'ask').slice(-3).map(([, , , how]) => how), ['press', 'check', 'check']);
    };
    await (listens ? live(work, { draws }) : on(draws, work, { before: QUICK }));
  }
});

test('two people changing the same records for long give no report', async () => {
  let stage = 0;
  let count = 0;
  const change = () => {
    stage += 1;
    for (const socket of sockets) socket.tell('{}');
  };
  const draws = reporting(({ method, body }, response) => {
    if (method === 'POST') change();
    count += 1;
    drawn(response, `${piece(`Stage ${stage}`, `<b>${stage}</b>`)}${form(field('note', new URLSearchParams(body).get('note') ?? ''))}`, { live: LIVE, sent: `${id(count)} ${Date.now()} from${stage} 1` });
  });
  await withComponent('function start(el) { el.querySelector("b").textContent += "!"; }', () => live(async (tab) => {
    const other = await chrome.tab({ before: QUICK });
    try {
      await other.open(`${site}/orders/1`);
      // Ten times as fast as it would be, so this is two minutes of it.
      const end = Date.now() + 12000;
      for (let n = 0; Date.now() < end; n += 1) {
        const [who] = n % 3 ? [tab] : [other];
        if (n % 4 === 0) await who.see('document.getElementById("note").value = "half"; document.getElementById("send").click()');
        else change();
        await wait(20 + ((n * 137) % 500));
      }
      await wait(800);
      assert.ok(checks() > 10, String(checks()));
      assert.deepEqual(reports(), []);
      assert.deepEqual(other.problems, []);
    } finally {
      await other.close();
    }
  }, { draws }));
});
