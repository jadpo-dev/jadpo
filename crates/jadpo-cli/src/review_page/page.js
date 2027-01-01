// The review page (area 17, "The web view"): drawn from the report's JSON
// in the page, with the DOM's own text nodes only. Nothing here turns text
// into markup, so a name, a string or a line of code written in the change
// can't become part of the page; the page's policy refuses it besides.
(() => {
  'use strict';

  const doc = document;
  const root = doc.documentElement;
  const DATA = JSON.parse(doc.getElementById('review-data').textContent);
  const { keyOk, entryOk, compose } = Request;

  // --- making elements ------------------------------------------------------

  const SVG = 'http://www.w3.org/2000/svg';

  // Invisible and direction-changing characters, shown as marks so text
  // reads as it is (Unicode's bidirectional controls, zero widths, the BOM).
  const HIDDEN = /[\u0000-\u0008\u000B\u000C\u000E-\u001F\u007F​-‏‪-‮⁠-⁤⁦-⁩﻿]/u;
  const HIDDEN_ALL = new RegExp(HIDDEN.source, 'gu');

  function reveal(text, into) {
    const str = String(text);
    if (!HIDDEN.test(str)) {
      into.append(doc.createTextNode(str));
      return;
    }
    let at = 0;
    for (const m of str.matchAll(HIDDEN_ALL)) {
      if (m.index > at) into.append(doc.createTextNode(str.slice(at, m.index)));
      const code = m[0].codePointAt(0).toString(16).toUpperCase().padStart(4, '0');
      const shown = doc.createElement('span');
      shown.className = 'ctl';
      shown.title = 'An invisible character, U+' + code;
      shown.textContent = 'U+' + code;
      into.append(shown);
      at = m.index + m[0].length;
    }
    if (at < str.length) into.append(doc.createTextNode(str.slice(at)));
  }

  function add(el, kids) {
    for (const kid of Array.isArray(kids) ? kids.flat(Infinity) : [kids]) {
      if (kid == null || kid === false || kid === '') continue;
      if (typeof kid === 'string' || typeof kid === 'number') reveal(kid, el);
      else el.append(kid);
    }
    return el;
  }

  // Only the page's own anchors and an editor's file link are ever an
  // address.
  const SAFE_HREF = /^(#[A-Za-z0-9_-]*|vscode:\/\/file\/[A-Za-z0-9_\-./%~:]+)$/;

  function set(el, props) {
    for (const [name, value] of Object.entries(props || {})) {
      if (value == null || value === false) continue;
      if (name === 'class') el.setAttribute('class', value);
      else if (name.startsWith('on')) el.addEventListener(name.slice(2), value);
      else if (name === 'href') { if (SAFE_HREF.test(value)) el.setAttribute('href', value); }
      else el.setAttribute(name, value === true ? '' : String(value));
    }
    return el;
  }

  const h = (tag, props, ...kids) => add(set(doc.createElement(tag), props), kids);
  const s = (tag, props, ...kids) => add(set(doc.createElementNS(SVG, tag), props), kids);
  const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many || one + 's');

  // A name or path that may wrap only after a dot or before a slash:
  // never inside a word, and never between a route's method and its path
  // (`GET /todos` stays whole, then `/{todo_id}`).
  function breakable(name) {
    const parts = [];
    for (const part of String(name).split(/(?<=\.)|(?=\/)/)) {
      if (parts.length && / $/.test(parts[parts.length - 1])) parts[parts.length - 1] += part;
      else parts.push(part);
    }
    const out = [];
    for (const part of parts) {
      if (out.length) out.push(doc.createElement('wbr'));
      out.push(part.includes(' ') ? h('span', { class: 'nb' }, part) : part);
    }
    return out;
  }

  // A sentence as `jadpo` prints it: names in backticks set as code.
  function said(text, capital) {
    const out = [];
    String(text).split('`').forEach((part, i) => {
      if (!part) return;
      if (i % 2) out.push(h('code', null, part));
      else out.push(capital && i === 0 ? part[0].toUpperCase() + part.slice(1) : part);
    });
    return out;
  }

  // The CLI's symbols, drawn on a 10-unit box.
  const MARKS = {
    decision: () => s('path', { d: 'M5 .7 9.3 5 5 9.3.7 5Z' }),
    success: () => s('path', { d: 'M1.6 5.3 4 7.7 8.5 2.6', fill: 'none', 'stroke-width': '1.6', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }),
    failure: () => s('path', { d: 'M2.2 2.2 7.8 7.8M7.8 2.2 2.2 7.8', fill: 'none', 'stroke-width': '1.6', 'stroke-linecap': 'round' }),
    warning: () => s('path', { d: 'M5 1.2 9.2 8.8H.8Z' }),
    chevron: () => s('path', { d: 'M3.6 1.8 6.8 5 3.6 8.2', fill: 'none', 'stroke-width': '1.6', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }),
    copy: () => [s('rect', { x: '3.2', y: '3.2', width: '5.6', height: '5.6', rx: '1.2', fill: 'none', 'stroke-width': '1.3' }), s('path', { d: 'M6.8 1.2H2.4c-.7 0-1.2.5-1.2 1.2v4.4', fill: 'none', 'stroke-width': '1.3' })],
    check: () => s('path', { d: 'M2 5.2 4.2 7.4 8.2 2.8', fill: 'none', 'stroke-width': '1.7', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }),
    close: () => s('path', { d: 'M2.4 2.4 7.6 7.6M7.6 2.4 2.4 7.6', fill: 'none', 'stroke-width': '1.5', 'stroke-linecap': 'round' }),
    route: () => s('path', { d: 'M1 2.5h8M1 5h8M1 7.5h8', fill: 'none', 'stroke-width': '1.3', 'stroke-linecap': 'round' }),
    theme: () => [s('circle', { cx: '5', cy: '5', r: '3.9', fill: 'none', 'stroke-width': '1.2' }), s('path', { d: 'M5 1.1a3.9 3.9 0 0 1 0 7.8Z' })],
  };

  function mark(name, cls) {
    return s('svg', { class: 'mark ' + (cls || ''), viewBox: '0 0 10 10', 'aria-hidden': 'true', focusable: 'false' }, MARKS[name]());
  }

  // --- the theme, kept per viewer ------------------------------------------------

  const THEMES = ['system', 'dark', 'light'];
  let theme = 'system';
  try {
    const kept = localStorage.getItem('jadpo-review-theme');
    if (THEMES.includes(kept)) theme = kept;
  } catch (_) { /* this visit only */ }

  function applyTheme() {
    if (theme === 'system') root.removeAttribute('data-theme');
    else root.setAttribute('data-theme', theme);
  }

  function themeButton(after) {
    const word = h('span', { class: 'wide' }, theme);
    const button = h('button', { class: 'tool', type: 'button', 'aria-label': 'Theme: ' + theme + '. Change it' }, mark('theme'), word);
    button.addEventListener('click', () => {
      theme = THEMES[(THEMES.indexOf(theme) + 1) % THEMES.length];
      try { localStorage.setItem('jadpo-review-theme', theme); } catch (_) { /* this visit only */ }
      applyTheme();
      word.textContent = theme;
      button.setAttribute('aria-label', 'Theme: ' + theme + '. Change it');
      if (after) window.requestAnimationFrame(after);
    });
    return button;
  }

  applyTheme();

  // --- copying -----------------------------------------------------------------

  async function copyText(text) {
    try {
      if (navigator.clipboard) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch (_) { /* fall back below */ }
    const area = h('textarea', { class: 'visually-hidden', 'aria-hidden': 'true', readonly: true, tabindex: '-1' });
    area.value = text;
    doc.body.append(area);
    area.select();
    let done = false;
    try { done = doc.execCommand('copy'); } catch (_) { done = false; }
    area.remove();
    return done;
  }

  const live = h('div', { class: 'visually-hidden', role: 'status', 'aria-live': 'polite' });
  const toast = h('div', { class: 'toast', 'data-hide': true, 'aria-hidden': 'true' });

  function say(text) {
    live.textContent = '';
    window.setTimeout(() => { live.textContent = text; }, 30);
    toast.textContent = text;
    toast.removeAttribute('data-hide');
    window.clearTimeout(say.timer);
    say.timer = window.setTimeout(() => toast.setAttribute('data-hide', ''), 2200);
  }

  // A copy button: `text` is what is copied, `what` what the reader is told.
  function copyButton(text, what) {
    const label = h('span', null, 'Copy');
    const button = h('button', { class: 'copy', type: 'button', 'aria-label': 'Copy ' + what }, mark('copy'), label);
    button.addEventListener('click', async () => {
      if (await copyText(text)) {
        button.setAttribute('data-done', '');
        label.textContent = 'Copied';
        say('Copied ' + what);
        window.setTimeout(() => { button.removeAttribute('data-done'); label.textContent = 'Copy'; }, 1600);
      } else {
        say('This browser won’t copy from a file; select the text instead');
      }
    });
    return button;
  }

  // The command a person runs, as the terminal prints it, with its copy
  // button. A placeholder is shown but never copied, so what is pasted runs
  // once the person types its name.
  function command(text, placeholder, what) {
    return h('span', { class: 'cmd' }, h('span', { class: 'prompt', 'aria-hidden': 'true' }, '$'),
      h('code', null, text, placeholder ? [' ', h('span', { class: 'placeholder' }, placeholder)] : null),
      copyButton(placeholder ? text + ' ' : text, what));
  }

  // --- the pull request `jadpo review` fetched --------------------------------

  const PULL = DATA.pull_request || null;
  const BRAND = PULL ? 'jadpo review' : 'jadpo approval';
  const shortCommit = (commit) => String(commit).slice(0, 7);

  // Which pull request this is and what it is compared with, for the header.
  function pullFacts() {
    return ['pull request ' + PULL.number + ' at ', h('code', null, shortCommit(PULL.head)),
      ', compared with ', h('code', null, PULL.onto), ' at ', h('code', null, shortCommit(PULL.base))];
  }

  // What a reviewer must know of how the report was made.
  function pullNotes() {
    if (!PULL) return [];
    const note = (...words) => h('div', { class: 'banner warn', role: 'note' }, mark('warning'), h('p', null, words));
    const changes = PULL.release_changes || [];
    return [
      changes.length ? note('This pull request changes which Jadpo runs the project: ',
        said(changes.join(' and ')), '. The report was written by Jadpo ' + PULL.release + ', which the base runs with. ',
        h('span', { class: 'muted' }, 'What only the other release reads or refuses isn’t judged here.')) : null,
      PULL.base_guessed ? note('The git host didn’t say which branch this merges into, so it is compared with the default branch. ',
        h('span', { class: 'muted' }, 'Name another with ', h('code', null, '--base'), '.')) : null,
    ];
  }

  if (DATA.blocked) {
    renderBlocked(DATA.blocked);
    return;
  }

  // --- the report -------------------------------------------------------------

  const R = DATA.report;
  const SOURCES = DATA.sources || {};
  const OMITTED = new Set(DATA.omitted || []);
  const SECTIONS = DATA.sections || [];
  const GRAPH = R.graph || { nodes: [], edges: [] };
  const NODES = new Map(GRAPH.nodes.map((n) => [n.key, n]));
  const OUT = new Map();
  const IN = new Map();
  for (const e of GRAPH.edges) {
    if (!OUT.has(e.from)) OUT.set(e.from, []);
    if (!IN.has(e.to)) IN.set(e.to, []);
    OUT.get(e.from).push(e);
    IN.get(e.to).push(e);
  }

  const decisions = R.decisions || [];
  const notices = R.notice_list || [];
  const reachable = R.newly_reachable || [];
  const production = R.production || null;
  const touched = (production && production.touched.paths) || [];
  const costs = R.queries || [];
  // The terminal's own sentences for those two.
  const SAID = DATA.said || {};
  const source = R.source || [];
  const compared = !R.before.not_judged_because;
  const missing = decisions.filter((d) => d.acceptance === 'missing');
  const reasonless = decisions.filter((d) => d.acceptance === 'reason missing');
  const waiting = missing.length + reasonless.length;
  const accepted = decisions.length - waiting;
  const files = new Set(source.map((c) => c.file)).size;
  const baseErrors = R.before.errors > 0;

  const otherItems = (key) => (R.other && R.other[key]) || [];
  const changesIn = (key) => otherItems(key).filter((item) => !item.stands);
  const otherChanges = SECTIONS.reduce((n, section) => n + changesIn(section.key).length, 0);
  const standing = SECTIONS.reduce((n, section) => n + otherItems(section.key).length - changesIn(section.key).length, 0);
  const entryOf = (d) => d.subject + ': ' + d.change;
  // The decision a record entry shows, so the rest of the report can lead
  // back to it.
  const decisionAt = new Map();
  decisions.forEach((d, i) => { if (d.record.heading) decisionAt.set(d.record.file + '\u0000' + d.record.heading, i); });

  // --- what a reviewer selects for their agent ------------------------------

  const STORE = 'jadpo-review:' + location.pathname;
  const picked = new Map();
  let words = '';
  try {
    const kept = JSON.parse(sessionStorage.getItem(STORE) || 'null');
    if (kept && typeof kept.words === 'string') words = kept.words;
    for (const item of (kept && kept.picked) || []) {
      if (item && item.kind === 'node' && keyOk(item.key)) picked.set('n:' + item.key, { kind: 'node', key: item.key });
      if (item && item.kind === 'decision' && entryOk(item.entry)) picked.set('d:' + item.entry, { kind: 'decision', entry: item.entry });
    }
  } catch (_) { /* a private window keeps nothing */ }

  function keep() {
    try { sessionStorage.setItem(STORE, JSON.stringify({ words, picked: [...picked.values()] })); } catch (_) { /* nothing to keep it in */ }
  }

  const pickId = (item) => (item.kind === 'node' ? 'n:' + item.key : 'd:' + item.entry);
  const usable = (item) => (item.kind === 'node' ? keyOk(item.key) : entryOk(item.entry));

  function toggle(item) {
    if (!usable(item)) {
      say('That can’t be selected: it isn’t a key or an entry the compiler writes');
      return;
    }
    const id = pickId(item);
    if (picked.has(id)) picked.delete(id);
    else picked.set(id, item);
    keep();
    syncPicks();
    renderPicked();
  }

  function syncPicks() {
    for (const el of doc.querySelectorAll('[data-pick]')) {
      const on = picked.has(el.dataset.pick);
      el.setAttribute('aria-pressed', on ? 'true' : 'false');
      const word = el.querySelector('.word');
      if (word) word.textContent = on ? 'selected' : 'select';
    }
    for (const el of doc.querySelectorAll('button.node[data-key]')) el.classList.toggle('is-picked', picked.has('n:' + el.dataset.key));
  }

  // A select toggle for one node or decision, saying so: `select`, then
  // `selected` in accent. Never a bare box, which a reviewer could take for
  // "viewed", and never `+`, which the change lists use for added.
  function pickButton(item, label) {
    if (!usable(item)) return null;
    const on = picked.has(pickId(item));
    return h('button', {
      class: 'pick', type: 'button', 'data-pick': pickId(item), 'aria-pressed': on ? 'true' : 'false',
      'aria-label': 'Select ' + label + ' for your request', title: 'Select it for your request (x)',
      onclick: () => toggle(item),
    }, mark('check'), h('span', { class: 'word', 'aria-hidden': 'true' }, on ? 'selected' : 'select'));
  }

  // --- places: every line leads to its source ----------------------------------

  function placeLink(file, line, opts) {
    if (!file) return null;
    const shown = line ? file + ':' + line : file;
    return h('a', {
      class: 'place', href: '#source', title: 'Open the source of ' + shown + ' (o)',
      'data-file': file, 'data-line': line || '',
      onclick: (event) => { event.preventDefault(); openSource(file, line, opts || {}); },
    }, breakable(shown));
  }

  // --- the page's frame ----------------------------------------------------------

  const app = doc.getElementById('app');
  const top = h('header', { class: 'top' });
  const shell = h('div', { class: 'shell' });
  const rail = h('nav', { class: 'rail', id: 'route', 'aria-label': 'The change, in order' });
  const stage = h('main', { class: 'stage', id: 'walk', tabindex: '-1' });
  const drawer = h('aside', { class: 'drawer', id: 'source', hidden: true, 'aria-label': 'Source' });
  shell.append(rail, stage, drawer);
  app.append(top, shell);
  doc.body.append(live, toast);

  const stops = [];

  function addStop(id, label, el, extra) {
    stops.push(Object.assign({ id, label, el }, extra || {}));
    return el;
  }

  function stopHead(id, title, count) {
    return h('div', { class: 'stop-head' }, h('h2', { id: id + '-h', tabindex: '-1' }, title), count ? h('span', { class: 'count' }, count) : null);
  }

  function renderTop() {
    const facts = h('span', { class: 'facts' });
    if (PULL) add(facts, pullFacts());
    else if (compared) add(facts, ['compared with ', h('code', null, R.before.described)]);
    else add(facts, 'nothing to compare with');
    add(top, [
      h('button', { class: 'tool route-toggle', type: 'button', 'aria-controls': 'route', 'aria-expanded': 'false', 'aria-label': 'The change, in order', onclick: () => toggleRail() }, mark('route')),
      h('span', { class: 'brand' }, BRAND), facts,
      h('span', { class: 'tools' }, themeButton(() => drawEdges()),
        h('button', { class: 'tool', type: 'button', 'aria-haspopup': 'dialog', 'aria-label': 'Keys', onclick: () => openKeys() }, h('span', { class: 'wide' }, 'keys'), h('kbd', null, '?'))),
    ]);
  }

  function stateOf(d) {
    if (d.acceptance === 'accepted') return { word: 'accepted', cls: 'done', mark: 'success' };
    if (d.acceptance === 'reason missing') return { word: 'reason missing', cls: 'waiting', mark: 'decision' };
    return { word: 'acceptance missing', cls: 'waiting', mark: 'decision' };
  }

  function renderRail() {
    const route = h('div', { class: 'route' });
    const group = (label, count, list) => {
      const id = 'rail-' + label.toLowerCase().replace(/[^a-z]+/g, '-');
      return h('section', { class: 'route-group', 'aria-labelledby': id },
        h('p', { class: 'route-label', id }, label, count != null ? h('span', { class: 'n' }, String(count)) : null), list);
    };
    if (notices.length) {
      route.append(group('As it stands', notices.length, h('ol', { class: 'decisions-list' }, notices.map((n, i) => h('li', null,
        h('a', { class: 'stoplink', href: '#first-' + (i + 1), 'data-stop': 'first-' + (i + 1) },
          mark('decision', 'decision'), h('span', { class: 'text' }, said(n.said, true))))))));
    }
    if (compared) {
      const list = h('ol', { class: 'decisions-list' });
      decisions.forEach((d, i) => {
        const st = stateOf(d);
        list.append(h('li', null, h('a', { class: 'stoplink' + (st.cls === 'done' ? ' settled' : ''), href: '#d' + (i + 1), 'data-stop': 'd' + (i + 1) },
          mark(st.mark, st.cls === 'done' ? 'success' : 'decision'),
          h('span', { class: 'text' }, said(d.said, true)),
          h('span', { class: 'state ' + st.cls }, st.word))));
      });
      route.append(group('Decisions', decisions.length, decisions.length ? list
        : h('a', { class: 'stoplink settled', href: '#decisions', 'data-stop': 'decisions' }, mark('success', 'success'), h('span', { class: 'text' }, 'None needs a person'))));
      const row = (id, label, count) => h('li', null, h('a', { class: 'stoplink rest-link', href: '#' + id, 'data-stop': id },
        h('span', { class: 'text' }, label), h('span', { class: 'n' }, count)));
      route.append(group('Everything else', null, h('ol', { class: 'rest' },
        row('reachable', 'Newly reachable', String(reachable.length)),
        production ? row('production', 'What production uses', production.not_judged_because ? '' : String(touched.length)) : null,
        row('queries', 'Query cost', String(costs.length)),
        row('chart', 'The flow chart', ''),
        row('other', 'Other behaviour', String(otherChanges)),
        row('changes', 'Source by declaration', String(source.length)))));
    }
    rail.append(route, h('p', { class: 'keybar', 'aria-hidden': 'true' },
      h('span', null, h('b', null, 'j k'), 'next, back'), h('span', null, h('b', null, 'o'), 'source'),
      h('span', null, h('b', null, 'x'), 'select'), h('span', null, h('b', null, 'r'), 'request'), h('span', null, h('b', null, '?'), 'keys')));
    rail.addEventListener('click', (event) => {
      const link = event.target.closest('a[data-stop]');
      if (!link) return;
      event.preventDefault();
      go(stops.findIndex((stop) => stop.id === link.dataset.stop), false);
      if (railOpen()) toggleRail(false);
    });
  }

  // --- the opening: what needs a person, said once ------------------------------

  function renderIntro() {
    const intro = h('section', { class: 'intro', 'aria-labelledby': 'intro-h' });
    const facts = h('p', { class: 'facts' });
    const fact = (el) => { if (facts.childNodes.length) facts.append(h('span', { class: 'sep', 'aria-hidden': 'true' }, ' · ')); facts.append(el); };
    if (!compared) {
      add(intro, [
        h('h2', { class: 'headline', id: 'intro-h' }, notices.length
          ? [mark('decision', 'decision'), plural(notices.length, 'decision', 'decisions') + ' about the app as it stands']
          : [mark('success', 'success'), 'Nothing to decide yet']),
        h('p', { class: 'lede' }, 'There is nothing to compare with (', R.before.not_judged_because,
          '), so this holds only what a person decides of what the app starts with. Once a commit holds it, the report says what each change does.'),
        pullNotes(),
      ]);
      return intro;
    }
    if (waiting) fact(h('span', { class: 'waiting' }, waiting + ' waiting'));
    if (accepted) fact(h('span', { class: 'done' }, accepted + ' accepted'));
    fact(h('span', null, reachable.length ? plural(reachable.length, 'declaration') + ' newly reachable' : 'nothing newly reachable'));
    fact(h('span', null, source.length ? plural(source.length, 'declaration') + ' changed in ' + plural(files, 'file') : 'no declaration changed'));
    add(intro, [
      h('h2', { class: 'headline', id: 'intro-h' }, decisions.length
        ? [mark('decision', 'decision'), plural(decisions.length, 'decision needs', 'decisions need') + ' a person']
        : [mark('success', 'success'), 'No decision needs a person']),
      facts,
      SAID.traffic ? h('p', { class: 'facts evidence' }, h('b', null, 'traffic'), ' ', said(SAID.traffic)) : null,
      SAID.queries ? h('p', { class: 'facts evidence' }, h('b', null, 'queries'), ' ', said(SAID.queries)) : null,
      pullNotes(),
    ]);
    if (baseErrors) {
      intro.append(h('div', { class: 'banner warn', role: 'note' }, mark('warning'), h('p', null,
        'The before side has ' + plural(R.before.errors, 'error') + ' with this compiler, so its graph leaves out what couldn’t be resolved, and newly reachable code and the source are compared with what it could build. ',
        h('span', { class: 'muted' }, 'Upgrade the compiler in a change of its own to compare all of it.'))));
    }
    for (const path of R.before.not_judged || []) {
      intro.append(h('div', { class: 'banner warn', role: 'note' }, mark('warning'), h('p', null,
        placeLink(path, null), ' is new since ', h('code', null, R.before.described), ', so the changes in it aren’t judged.')));
    }
    return intro;
  }

  // --- a path, and what surrounds it ---------------------------------------------

  const KIND_WORD = { actor: 'caller', output: 'output', generated_route: 'route', config_field: 'setting', migration_snapshot: 'migration' };
  const kindWord = (kind) => KIND_WORD[kind] || String(kind).replace(/_/g, ' ');
  const CHANGE_WORD = { added: 'added', changed: 'changed', removed: 'removed', reached: 'now reached' };
  const CHANGE_CLASS = { added: 'success', changed: 'warning', removed: 'failure', reached: 'accent' };

  function changeOf(node) {
    if (!node || !node.change) return null;
    return node.around && node.change !== 'removed' ? null : node.change;
  }

  // A node as a step of a path: it opens its source, where it can be
  // selected; `x` selects the one focused.
  function nodeChip(step) {
    const node = step.key ? NODES.get(step.key) : null;
    const change = changeOf(node);
    if (step.kind === 'actor') {
      return h('span', { class: 'step-node' }, h('span', { class: 'node actor' }, h('span', { class: 'kind' }, 'caller'), ' ', h('span', { class: 'name' }, step.name)));
    }
    const file = step.file || (node && node.file);
    const line = step.line || (node && node.lines && node.lines[0]);
    const chip = h('button', {
      class: 'node' + (change ? ' ' + change : ''), type: 'button', 'data-key': step.key || null,
      title: file ? 'Open the source' + (line ? ' of ' + file + ':' + line : '') : null,
      onclick: () => { if (file) openSource(file, line, { key: step.key }); },
    }, h('span', { class: 'kind' }, kindWord(step.kind)), ' ', h('span', { class: 'name' }, breakable(step.name)),
    change ? h('span', { class: 'chg ' + CHANGE_CLASS[change] }, CHANGE_WORD[change]) : null);
    return h('span', { class: 'step-node' }, chip);
  }

  const OUT_VERB = { runs: 'runs', calls: 'calls', reads: 'reads', writes: 'changes', includes: 'includes', emits: 'emits', subscribes: 'listens to', uses: 'uses' };
  const IN_VERB = { runs: 'run by', calls: 'called by', reads: 'read by', writes: 'changed by', includes: 'included by', emits: 'emitted by', subscribes: 'heard by', uses: 'used by' };
  const VERB_ORDER = ['run by', 'called by', 'heard by', 'runs', 'calls', 'reads', 'changes', 'includes', 'emits', 'listens to', 'carries', 'uses', 'used by', 'read by', 'changed by', 'included by', 'emitted by'];
  const MOST_AROUND = 6;

  // An edge's verb as the step it surrounds would say it, or null when it
  // only repeats what a stronger edge says: what a type carries is its
  // fields, but a callable's own uses of a field are how it filters.
  function verbFor(stepKey, e, outgoing) {
    const other = NODES.get(outgoing ? e.to : e.from);
    if (!other) return null;
    if (e.kind !== 'uses') return (outgoing ? OUT_VERB : IN_VERB)[e.kind] || null;
    const self = NODES.get(stepKey);
    if (outgoing) {
      if (other.kind === 'field') return self && self.kind === 'type' ? 'carries' : null;
      return 'uses';
    }
    return other.kind === 'field' ? null : 'used by';
  }

  function surroundings(path) {
    const keys = path.map((step) => step.key || null);
    const rows = [];
    let total = 0;
    path.forEach((step, i) => {
      if (!step.key) return;
      const groups = new Map();
      const addRel = (verb, key) => {
        if (!NODES.has(key)) return;
        if (!groups.has(verb)) groups.set(verb, []);
        if (!groups.get(verb).includes(key)) groups.get(verb).push(key);
      };
      for (const e of IN.get(step.key) || []) if (e.from !== keys[i - 1]) { const v = verbFor(step.key, e, false); if (v) addRel(v, e.from); }
      for (const e of OUT.get(step.key) || []) if (e.to !== keys[i + 1]) { const v = verbFor(step.key, e, true); if (v) addRel(v, e.to); }
      const strong = new Set([...(groups.get('reads') || []), ...(groups.get('changes') || []), ...(groups.get('includes') || [])]);
      if (groups.has('uses')) {
        groups.set('uses', groups.get('uses').filter((key) => !strong.has(key)));
        if (!groups.get('uses').length) groups.delete('uses');
      }
      if (!groups.size) return;
      const rels = [];
      for (const verb of [...groups.keys()].sort((a, b) => VERB_ORDER.indexOf(a) - VERB_ORDER.indexOf(b))) {
        const list = groups.get(verb);
        total += list.length;
        const chip = (key) => { const n = NODES.get(key); return nodeChip({ key, kind: n.kind, name: n.name, file: n.file, line: n.lines && n.lines[0] }); };
        const chips = h('div', { class: 'chips' }, list.slice(0, MOST_AROUND).map(chip));
        if (list.length > MOST_AROUND) {
          const more = h('button', { class: 'more', type: 'button' }, 'and ' + (list.length - MOST_AROUND) + ' more');
          more.addEventListener('click', () => { more.replaceWith(...list.slice(MOST_AROUND).map(chip)); syncPicks(); });
          chips.append(more);
        }
        rels.push(h('div', { class: 'rel' }, h('span', { class: 'verb' }, verb), chips));
      }
      rows.push(h('div', { class: 'around-step' }, h('p', { class: 'who' }, breakable(step.name)), h('div', { class: 'rels' }, rels)));
    });
    return { rows, total };
  }

  let aroundOpen = false;
  try { aroundOpen = localStorage.getItem('jadpo-review-around') === 'open'; } catch (_) { /* closed */ }

  function pathBox(path, label) {
    const spine = h('ol', { class: 'path-spine', 'aria-label': label });
    path.forEach((step, i) => {
      spine.append(h('li', { class: 'step' }, i ? h('span', { class: 'arrow', 'aria-hidden': 'true' }, '→') : null, nodeChip(step)));
    });
    const box = h('div', { class: 'path' }, spine);
    const around = surroundings(path);
    const foot = h('div', { class: 'path-foot' });
    if (around.total) {
      const body = h('div', { class: 'around', hidden: !aroundOpen }, around.rows);
      const button = h('button', { class: 'toggle around-toggle', type: 'button', 'aria-expanded': aroundOpen ? 'true' : 'false', onclick: () => setAround(button.getAttribute('aria-expanded') !== 'true') },
        mark('chevron'), h('span', null, 'What surrounds it'), h('span', { class: 'muted' }, String(around.total)));
      foot.append(button);
      box.append(foot, body);
    } else {
      foot.append(h('span', null, 'Nothing else reaches these steps.'));
      box.append(foot);
    }
    return box;
  }

  function setAround(open) {
    aroundOpen = open;
    try { localStorage.setItem('jadpo-review-around', open ? 'open' : 'closed'); } catch (_) { /* this visit only */ }
    for (const button of doc.querySelectorAll('.around-toggle')) {
      button.setAttribute('aria-expanded', open ? 'true' : 'false');
      const body = button.closest('.path').querySelector('.around');
      if (body) body.hidden = !open;
    }
  }

  // --- the record lines that changed ----------------------------------------------

  function recordEntry(file, heading) {
    for (const section of SECTIONS) {
      for (const item of otherItems(section.key)) if (item.record === file && item.heading === heading) return item;
    }
    return null;
  }

  // A link back to a decision, marked with its state: ◆ while it waits, ✓
  // once accepted.
  function toDecision(i) {
    const done = stateOf(decisions[i]).cls === 'done';
    return h('a', { class: 'to-decision' + (done ? ' done' : ''), href: '#d' + (i + 1), onclick: (event) => { event.preventDefault(); go(stopIndex('d' + (i + 1)), false); } },
      mark(done ? 'success' : 'decision', done ? 'success' : 'decision'), 'Decision ' + (i + 1));
  }

  function diffBox(item, line, opts) {
    const at = decisionAt.get(item.record + '\u0000' + item.heading);
    const head = h('div', { class: 'diff-head' },
      h('span', { class: 'heading' }, item.heading),
      h('span', { class: CHANGE_CLASS[item.change] || 'muted' }, item.change),
      opts && opts.lead && at != null ? toDecision(at) : null,
      placeLink(item.record, line, { heading: item.heading }));
    const list = h('ol', null);
    for (const text of item.lines) {
      const sign = text[0];
      const kind = sign === '+' ? 'add' : sign === '-' ? 'del' : '';
      list.append(h('li', { class: kind },
        h('span', { class: 'sign', 'aria-hidden': 'true' }, kind ? sign : ' '),
        h('span', null, kind ? h('span', { class: 'visually-hidden' }, kind === 'add' ? 'added: ' : 'removed: ') : null, text.slice(1))));
    }
    if (!item.lines.length) list.append(h('li', { class: 'add' }, h('span', { class: 'sign', 'aria-hidden': 'true' }, '+'), h('span', null, item.heading)));
    return h('figure', { class: 'diff' }, head, list);
  }

  // --- a decision ----------------------------------------------------------------------

  function renderDecision(d, i) {
    const st = stateOf(d);
    const id = 'd' + (i + 1);
    const entry = entryOf(d);
    const item = { kind: 'decision', entry };
    const ok = entryOk(entry);
    const fields = h('dl', { class: 'fields' });
    const field = (label, ...value) => { fields.append(h('dt', null, label), h('dd', null, value)); };

    field('entry', h('span', { class: 'line-actions' }, h('span', { class: 'entry' }, entry),
      ok ? copyButton(entry, 'the acceptance entry') : h('span', { class: 'muted' }, 'not in the compiler’s form, so it can’t be copied')));
    field('shows in', h('span', { class: 'line-actions' }, d.record.heading ? h('code', null, d.record.heading) : null,
      placeLink(d.record.file, d.record.line, { heading: d.record.heading })));
    if (d.acceptance === 'accepted') {
      field('reason', h('blockquote', { class: 'reason' }, d.reason),
        h('p', { class: 'reason-note' }, 'As ', placeLink(d.file, 1), ' writes it. It was written in the change, so it is yours to check: approving the pull request is what lets it in.'));
    }
    if (d.acceptance === 'missing') {
      field('accept', h('div', { class: 'next-step' }, command('jadpo acceptance new', '<purpose>', 'the command'),
        h('p', { class: 'muted' }, 'It drafts one acceptance of every change still waiting, this one among them. Keep the lines you accept, then write why in your own words on a ', h('code', null, '///'), ' line above ', h('code', null, 'acceptance'), '.')));
    } else if (d.acceptance === 'reason missing') {
      field('accept', h('p', { class: 'next-text' }, placeLink(d.file, 1), ' lists it with no reason yet. Write why in your own words on a ', h('code', null, '///'), ' line above ', h('code', null, 'acceptance'), ' there.'));
    }
    field('change', ok
      ? h('button', { class: 'ask', type: 'button', onclick: () => askAbout(item) }, 'Ask your agent to change it', h('span', { class: 'go', 'aria-hidden': 'true' }, '→'))
      : h('span', { class: 'muted' }, 'Write your request below; this entry can’t be selected.'));

    const kids = [
      h('div', { class: 'decision-head' },
        mark(st.mark, st.cls),
        h('h3', { id: id + '-h', tabindex: '-1' }, said(d.said, true)),
        h('span', { class: 'statechip ' + st.cls }, st.word),
        h('span', { class: 'ordinal' }, 'Decision ' + (i + 1) + ' of ' + decisions.length)),
      fields,
    ];
    const changed = d.record.heading ? recordEntry(d.record.file, d.record.heading) : null;
    if (changed) kids.push(h('h4', { class: 'sub-head' }, 'What changed'), diffBox(changed, d.record.line));
    kids.push(h('h4', { class: 'sub-head' }, d.paths.length > 1 ? 'The paths that make it true' : 'The path that makes it true',
      d.more_paths ? h('span', { class: 'tail' }, 'the shortest ' + d.paths.length + ', and ' + plural(d.more_paths, 'more path')) : null));
    if (d.paths.length) kids.push(h('div', { class: 'paths' }, d.paths.map((path, n) => pathBox(path, 'Path ' + (n + 1)))));
    else kids.push(h('p', { class: 'none paths' }, 'None found from a route, schedule or subscriber; the source and the records still hold it.'));
    const next = decisions[i + 1];
    kids.push(h('a', {
      class: 'next-link', href: next ? '#d' + (i + 2) : '#reachable',
      onclick: (event) => { event.preventDefault(); go(stopIndex(id) + 1, false); },
    }, h('span', { class: 'go', 'aria-hidden': 'true' }, '→'), h('span', { class: 't' },
      next ? [h('span', { class: 'which' }, 'Decision ' + (i + 2)), ' ', said(next.said)]
        : [h('span', { class: 'which' }, 'Newly reachable code'), ' what the change reaches that a line diff never shows'])));
    return addStop(id, d.said, h('section', { class: 'stop decision-stop', id, 'aria-labelledby': id + '-h' }, kids), { decision: d });
  }

  function renderNotice(n, i) {
    const id = 'first-' + (i + 1);
    const fields = h('dl', { class: 'fields' });
    fields.append(h('dt', null, 'shows in'), h('dd', null, h('span', { class: 'line-actions' }, n.heading ? h('code', null, n.heading) : null, placeLink(n.file, n.line))));
    if (n.refused_from_next) {
      fields.append(h('dt', null, 'next change'), h('dd', null, 'Refused until an acceptance lists ', h('span', { class: 'entry' }, n.subject + ': ' + n.kind), ' with a person’s reason.'));
    }
    return addStop(id, n.said, h('section', { class: 'stop decision-stop', id, 'aria-labelledby': id + '-h' },
      h('div', { class: 'decision-head' }, mark('decision', 'waiting'), h('h3', { id: id + '-h', tabindex: '-1' }, said(n.said, true)), h('span', { class: 'statechip waiting' }, 'as it stands')),
      fields));
  }

  // A stop with nothing in it says so on one line.
  function quietStop(id, title, why) {
    return addStop(id, title, h('section', { class: 'stop quiet-stop', id, 'aria-labelledby': id + '-h' },
      h('h2', { id: id + '-h', tabindex: '-1' }, title), h('p', { class: 'none' }, why)));
  }

  function baseCaveat() {
    return baseErrors ? h('p', { class: 'caveat' }, mark('warning', 'warning'), 'Compared with what the before side could build: it has ' + plural(R.before.errors, 'error') + ' with this compiler.') : null;
  }

  // --- newly reachable ------------------------------------------------------------------

  function renderReachable() {
    if (!reachable.length) return quietStop('reachable', 'Nothing newly reachable', 'Nothing this change left alone is reached from anywhere new.');
    const rows = h('div', { class: 'rows' });
    for (const r of reachable) {
      const row = h('div', { class: 'row' },
        h('span', { class: 'sign reached', title: 'now reached' }, '→'),
        h('div', { class: 'main' }, h('span', { class: 'kind' }, kindWord(r.kind)), h('code', null, r.name)),
        h('div', { class: 'tail' }, placeLink(r.file, r.line, { key: r.key }), r.key ? pickButton({ kind: 'node', key: r.key }, r.name) : null),
        h('p', { class: 'detail' }, 'now reached from ', r.from.map((f, n) => [n ? ', ' : '', h('code', null, f)])));
      if (r.paths && r.paths.length) row.append(h('div', { class: 'open paths' }, r.paths.map((path, n) => pathBox(path, 'The way there, ' + (n + 1)))));
      rows.append(row);
    }
    return addStop('reachable', 'Newly reachable', h('section', { class: 'stop', id: 'reachable', 'aria-labelledby': 'reachable-h' },
      stopHead('reachable', plural(reachable.length, 'declaration') + ' newly reachable'),
      h('p', { class: 'about' }, 'Declarations this change didn’t edit that are now reached from somewhere new, which a line diff never shows.'),
      baseCaveat(), rows));
  }

  // --- what production uses, and the queries the change adds ------------------------------

  // `38%`, `under 1%`, as the terminal says a share.
  function share(part, whole) {
    const percent = whole ? Math.floor((part * 100 + whole / 2) / whole) : 0;
    return percent === 0 && part > 0 ? 'under 1%' : percent + '%';
  }

  // A route, schedule or subscriber's source, when the change's graph
  // holds it.
  function runLink(runs, name) {
    const node = NODES.get(runs + ' ' + name);
    return node && node.file ? placeLink(node.file, node.lines && node.lines[0], { key: node.key }) : null;
  }

  // The first rows, which are the busiest, with the rest a press away.
  const MOST_ROWS = 20;
  function rowsOf(list, what) {
    const rows = h('div', { class: 'rows' }, list.slice(0, MOST_ROWS));
    if (list.length <= MOST_ROWS) return rows;
    const rest = list.slice(MOST_ROWS);
    const more = h('button', {
      class: 'more', type: 'button',
      onclick: () => { more.remove(); rows.append(...rest); rest[0].setAttribute('tabindex', '-1'); rest[0].focus({ preventScroll: true }); },
    }, 'Show ' + plural(rest.length, 'more ' + what));
    return [rows, more];
  }

  function renderProduction() {
    const title = 'What production uses';
    if (production.not_judged_because) return quietStop('production', title, ['Not judged: ', said(production.not_judged_because), '.']);
    if (!touched.length) return quietStop('production', title, [said(SAID.traffic, true), '.']);
    const rows = touched.map((p) => h('div', { class: 'row' },
      h('span', { class: 'sign chg', title: 'touched' }, '~'),
      h('div', { class: 'main' }, h('code', null, breakable(p.route))),
      h('div', { class: 'tail' }, h('span', { class: 'num' }, plural(p.requests, 'request') + ', ' + share(p.requests, production.requests)), runLink('route', p.route)),
      h('p', { class: 'detail' }, 'path ' + p.path + ' ', h('code', null, p.key), p.failed ? [' · ', h('span', { class: 'failed' }, p.failed + ' failed')] : null,
        ' · changed on it: ', p.changed.map((name, n) => [n ? ', ' : '', h('code', null, breakable(name))]))));
    return addStop('production', title, h('section', { class: 'stop', id: 'production', 'aria-labelledby': 'production-h' },
      stopHead('production', title, plural(touched.length, 'path') + ' touched'),
      h('p', { class: 'about' }, said(SAID.traffic, true), '. A path is touched when a declaration it ran changed or went: its route, or an action, function or query it called.'),
      rowsOf(rows, 'path')));
  }

  function renderQueries() {
    if (!costs.length) return quietStop('queries', 'Query cost', 'No route, schedule or subscriber sends more or fewer queries than before.');
    const rows = costs.map((c) => {
      const added = c.after - c.before;
      return h('div', { class: 'row' },
        h('span', { class: 'sign ' + (added > 0 ? 'chg' : 'stands'), title: added > 0 ? 'sends more' : 'sends fewer' }, (added > 0 ? '+' : '−') + Math.abs(added)),
        h('div', { class: 'main' }, c.runs === 'route' ? null : h('span', { class: 'kind' }, c.runs), h('code', null, breakable(c.name))),
        h('div', { class: 'tail' }, runLink(c.runs, c.name)),
        h('p', { class: 'detail' }, 'at most ' + plural(c.after, 'query', 'queries') + ', before ' + c.before,
          c.runs === 'route' && c.requests != null ? ' · ' + plural(c.requests, 'request') + ' in production' : null));
    });
    return addStop('queries', 'Query cost', h('section', { class: 'stop', id: 'queries', 'aria-labelledby': 'queries-h' },
      stopHead('queries', 'Query cost', plural(costs.length, 'change')),
      h('p', { class: 'about' }, 'The most queries one request or run sends, as the query report counts them on each side.'),
      rowsOf(rows, 'change')));
  }

  // --- the change as a flow chart ---------------------------------------------------------

  const COLUMNS = ['callers', 'routes and triggers', 'actions and queries', 'data and types'];
  // The edges the chart draws: what runs, calls, reads, writes, emits and
  // hears what. What a declaration only uses is left to what surrounds a
  // path.
  const FLOW = new Set(['runs', 'calls', 'reads', 'writes', 'includes', 'emits', 'subscribes']);

  function columnOf(node) {
    switch (node.kind) {
      case 'actor': return 0;
      case 'route': case 'generated_route': case 'schedule': case 'subscriber': return 1;
      case 'action': case 'query': case 'function': case 'fixture': return 2;
      default: return 3;
    }
  }

  function chartModel() {
    const keys = new Set();
    const onPaths = new Map();
    const pathEdges = new Map();
    const actors = new Map();
    const walk = (path, decision) => {
      let prev = null;
      for (const step of path) {
        let id = step.key;
        if (step.kind === 'actor') {
          id = 'actor ' + step.name;
          actors.set(id, { key: id, kind: 'actor', name: step.name });
        }
        if (!id || (step.kind !== 'actor' && !NODES.has(id))) { prev = null; continue; }
        keys.add(id);
        if (decision != null) {
          if (!onPaths.has(id)) onPaths.set(id, new Set());
          onPaths.get(id).add(decision);
        }
        if (prev) {
          const edge = prev + '\u0000' + id;
          if (!pathEdges.has(edge)) pathEdges.set(edge, new Set());
          if (decision != null) pathEdges.get(edge).add(decision);
        }
        prev = id;
      }
    };
    decisions.forEach((d, i) => d.paths.forEach((path) => walk(path, i)));
    for (const r of reachable) {
      (r.paths || []).forEach((path) => walk(path, null));
      if (r.key && NODES.has(r.key)) keys.add(r.key);
    }
    for (const c of source) if (c.key && NODES.has(c.key)) keys.add(c.key);
    const nodes = [...keys].map((key) => actors.get(key) || NODES.get(key));
    const edges = [];
    const seen = new Set();
    for (const e of GRAPH.edges) {
      if (!FLOW.has(e.kind) || !keys.has(e.from) || !keys.has(e.to)) continue;
      const id = e.from + '\u0000' + e.to;
      if (seen.has(id)) continue;
      seen.add(id);
      edges.push({ from: e.from, to: e.to, kind: e.kind, change: e.change, decisions: pathEdges.get(id) || new Set() });
    }
    for (const [id, ds] of pathEdges) {
      if (seen.has(id)) continue;
      const [from, to] = id.split('\u0000');
      seen.add(id);
      edges.push({ from, to, kind: 'path', decisions: ds });
    }
    return { nodes, edges, onPaths };
  }

  // Each column ordered to keep lines short: by the mean height of what
  // reaches each declaration, then of what it reaches, over a few sweeps,
  // each column in turn, the last sweep by what reaches it, so every
  // declaration sits near its callers. Heights are a column's own share of
  // its length, so columns of different lengths compare; a call within a
  // column puts the callee just under its caller.
  function ordered(model) {
    const cols = COLUMNS.map(() => []);
    for (const node of model.nodes) cols[columnOf(node)].push(node);
    const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
    for (const col of cols) col.sort(byName);
    const colOf = new Map(model.nodes.map((n) => [n.key, columnOf(n)]));
    const ins = new Map();
    const outs = new Map();
    for (const e of model.edges) {
      if (!ins.has(e.to)) ins.set(e.to, []);
      if (!outs.has(e.from)) outs.set(e.from, []);
      ins.get(e.to).push(e.from);
      outs.get(e.from).push(e.to);
    }
    const where = new Map();
    const place = (col) => col.forEach((node, i) => where.set(node.key, col.length > 1 ? i / (col.length - 1) : 0.5));
    cols.forEach(place);
    for (let sweep = 0; sweep < 9; sweep++) {
      const back = sweep % 2 === 0;
      const order = back ? [0, 1, 2, 3] : [3, 2, 1, 0];
      for (const c of order) {
        const col = cols[c];
        const mean = new Map();
        for (const node of col) {
          const ns = ((back ? ins : outs).get(node.key) || []).filter((k) => where.has(k));
          const lean = (k) => (colOf.get(k) === c ? (back ? 0.01 : -0.01) : 0);
          mean.set(node.key, ns.length ? ns.reduce((sum, k) => sum + where.get(k) + lean(k), 0) / ns.length : where.get(node.key));
        }
        col.sort((a, b) => mean.get(a.key) - mean.get(b.key) || byName(a, b));
        place(col);
      }
    }
    return cols;
  }

  let chartState = null;

  // Names in a sentence, each kept whole: `a, b and 2 more`. On one line
  // (`single`) a name has no place to wrap at all.
  function nameList(nodes, most, single) {
    const shown = nodes.slice(0, most);
    const out = [];
    shown.forEach((n, k) => {
      if (k) out.push(k === shown.length - 1 && nodes.length <= most ? ' and ' : ', ');
      out.push(n.kind === 'actor' ? h('span', { class: 'who' }, n.name) : h('code', null, single ? n.name : breakable(n.name)));
    });
    if (nodes.length > most) out.push(' and ' + (nodes.length - most) + ' more');
    return out;
  }

  // The decisions whose paths run through a declaration, marked as the
  // decision rows above the chart mark them: ◆ 3 waits for a person, ✓ 2
  // is accepted.
  function decisionMarks(ds) {
    const list = [...ds].sort((a, b) => a - b);
    const shown = list.length > 4 ? list.slice(0, 3) : list;
    return h('span', { class: 'dms' },
      shown.map((i) => {
        const st = stateOf(decisions[i]);
        return h('span', { class: 'dm ' + (st.cls === 'done' ? 'done' : 'waiting') }, mark(st.mark), String(i + 1));
      }),
      list.length > shown.length ? h('span', { class: 'dm more' }, '+' + (list.length - shown.length)) : null);
  }

  function onPathsSaid(ds) {
    const list = [...ds].sort((a, b) => a - b).map((i) => String(i + 1));
    if (list.length === 1) return 'on decision ' + list[0] + '’s path';
    return 'on the paths of decisions ' + list.slice(0, -1).join(', ') + ' and ' + list[list.length - 1];
  }

  const linksOf = (key) => {
    const { model, byKey } = chartState;
    return {
      ins: model.edges.filter((e) => e.to === key).map((e) => byKey.get(e.from)).filter(Boolean),
      outs: model.edges.filter((e) => e.from === key).map((e) => byKey.get(e.to)).filter(Boolean),
    };
  };

  // A declaration in the chart: what it is, how the change left it, the
  // decisions whose paths run through it and, when the chart is a list,
  // where it leads. It lights what it connects to.
  function chartNode(node, model, byKey) {
    const ds = model.onPaths.get(node.key) || new Set();
    const change = changeOf(node);
    const actor = node.kind === 'actor';
    const ins = model.edges.filter((e) => e.to === node.key).map((e) => byKey.get(e.from)).filter(Boolean);
    const outs = model.edges.filter((e) => e.from === node.key).map((e) => byKey.get(e.to)).filter(Boolean);
    const label = [actor ? 'caller ' + node.name : kindWord(node.kind) + ' ' + node.name];
    if (change) label.push(CHANGE_WORD[change]);
    if (ds.size) label.push(onPathsSaid(ds));
    if (ins.length) label.push('reached from ' + ins.map((n) => n.name).join(', '));
    if (outs.length) label.push('leads to ' + outs.map((n) => n.name).join(', '));
    const chip = h('button', {
      class: 'node' + (actor ? ' actor' : '') + (change ? ' ' + change : ''), type: 'button',
      'data-key': node.key, 'aria-pressed': 'false', 'aria-label': label.join('; '),
    },
    h('span', { class: 'label' }, actor ? null : [h('span', { class: 'kind' }, kindWord(node.kind)), ' '], h('span', { class: 'name' }, breakable(node.name))),
    change || ds.size ? h('span', { class: 'meta' },
      change ? h('span', { class: 'chg ' + CHANGE_CLASS[change] }, CHANGE_WORD[change]) : null,
      ds.size ? decisionMarks(ds) : null) : null,
    outs.length ? h('span', { class: 'outs', 'aria-hidden': 'true' }, '→ ', nameList(outs, 6)) : null);
    chip.addEventListener('mouseenter', () => lightNear(node.key));
    chip.addEventListener('mouseleave', () => lightNear(null));
    chip.addEventListener('focus', () => lightNear(node.key));
    chip.addEventListener('blur', () => lightNear(null));
    chip.addEventListener('click', () => activate(node.key));
    return chip;
  }

  // The line in the chart's key, as the chart draws one.
  function lineSample(gone) {
    return s('svg', { class: 'sample', viewBox: '0 0 26 8', 'aria-hidden': 'true', focusable: 'false' },
      s('path', { class: 'line' + (gone ? ' gone' : ''), d: 'M1 4H20' }), s('path', { class: 'head', d: 'M25 4 19 .5v7Z' }));
  }

  // What every mark in the chart means, for the marks this chart has.
  function chartKey(model) {
    const on = [...model.onPaths.values()].flatMap((ds) => [...ds]);
    const waiting = on.filter((i) => stateOf(decisions[i]).cls !== 'done').sort((a, b) => a - b)[0];
    const done = on.filter((i) => stateOf(decisions[i]).cls === 'done').sort((a, b) => a - b)[0];
    const item = (...kids) => h('span', { class: 'key-item' }, kids);
    return h('p', { class: 'key' },
      waiting != null ? item(h('span', { class: 'dm waiting' }, mark('decision'), String(waiting + 1)), 'on decision ' + (waiting + 1) + '’s path') : null,
      done != null ? item(h('span', { class: 'dm done' }, mark('success'), String(done + 1)), 'on decision ' + (done + 1) + '’s path, accepted') : null,
      item(lineSample(false), 'runs, calls, reads or writes what it points to'),
      model.edges.some((e) => e.change === 'removed') ? item(lineSample(true), 'a connection the change removed') : null,
      model.nodes.some((n) => changeOf(n) === 'reached') ? item(h('span', { class: 'accent' }, 'now reached'), 'newly reachable') : null);
  }

  function renderChart() {
    const model = chartModel();
    if (model.nodes.length < 2) {
      return quietStop('chart', 'The flow chart', model.nodes.length ? 'One declaration, with nothing it touches to connect.' : 'This change touches no route, action, query, entity or type.');
    }
    const byKey = new Map(model.nodes.map((n) => [n.key, n]));
    const shown = ordered(model).map((col, c) => ({ col, c })).filter(({ col }) => col.length);
    const last = shown[shown.length - 1].c;
    const chart = h('div', { class: 'chart' + (model.edges.some((e) => columnOf(byKey.get(e.from)) === last && columnOf(byKey.get(e.to)) === last) ? ' right-lanes' : '') });
    chart.style.setProperty('--cols', shown.map(({ c }) => (c === 0 ? 'minmax(0, 0.62fr)' : 'minmax(0, 1fr)')).join(' '));
    const svg = s('svg', { class: 'edges', 'aria-hidden': 'true', focusable: 'false' });
    chart.append(svg);
    const elements = new Map();
    const columns = [];
    for (const { col, c } of shown) {
      const column = h('div', { class: 'col', role: 'group', 'aria-label': COLUMNS[c] }, h('p', { class: 'col-title', 'aria-hidden': 'true' }, COLUMNS[c]));
      for (const node of col) {
        const chip = chartNode(node, model, byKey);
        elements.set(node.key, chip);
        column.append(chip);
      }
      columns.push({ el: column, nodes: col });
      chart.append(column);
    }
    const rows = h('div', { class: 'drows', role: 'group', 'aria-label': 'Light one decision’s paths' });
    decisions.forEach((d, i) => {
      if (!d.paths.length) return;
      const st = stateOf(d);
      rows.append(h('button', {
        class: 'drow ' + (st.cls === 'done' ? 'done' : 'waiting'), type: 'button', 'aria-pressed': 'false', 'data-d': String(i),
        title: d.said.replace(/`/g, ''), onclick: () => lightDecision(i),
      }, mark(st.mark, st.cls === 'done' ? 'success' : 'decision'), h('span', { class: 'num' }, String(i + 1)), h('span', { class: 'said' }, said(d.said, true))));
    });
    const inspect = h('div', { class: 'inspect', role: 'status', 'aria-live': 'polite' });
    const note = h('div', { class: 'list-note', hidden: true });
    chartState = { model, chart, svg, elements, columns, inspect, note, rows, byKey, active: null, decision: null, detail: null };
    resetInspect();
    if (typeof ResizeObserver === 'function') new ResizeObserver(() => drawEdges()).observe(chart);
    window.requestAnimationFrame(drawEdges);
    return addStop('chart', 'The flow chart', h('section', { class: 'stop chart-stop', id: 'chart', 'aria-labelledby': 'chart-h', onkeydown: chartKeys },
      stopHead('chart', 'The change as a flow chart'),
      h('p', { class: 'about' }, 'Everything this change touches, from who calls it to the data it reads and returns: what it changed, the paths of its decisions and what it newly reaches.'),
      chartKey(model),
      rows.childNodes.length ? h('div', { class: 'chart-bar' }, h('p', { class: 'bar-label', 'aria-hidden': 'true' }, 'Light a decision’s paths'), rows) : null,
      inspect,
      h('div', { class: 'chart-frame' }, note, chart)));
  }

  // The chart is a list when its frame is too narrow for its columns.
  const listed = () => Boolean(chartState) && getComputedStyle(chartState.svg).display === 'none';

  function drawEdges() {
    if (!chartState) return;
    const { model, chart, svg, elements, columns } = chartState;
    svg.replaceChildren();
    for (const el of elements.values()) {
      const label = el.querySelector('.label');
      const cut = label.scrollWidth > label.clientWidth + 1;
      el.classList.toggle('cut', cut);
      if (cut) { el.setAttribute('data-full', label.textContent); el.setAttribute('title', label.textContent); }
      else { el.removeAttribute('data-full'); el.removeAttribute('title'); }
    }
    if (!listed()) {
      const box = chart.getBoundingClientRect();
      const width = chart.clientWidth;
      const height = chart.clientHeight;
      svg.setAttribute('viewBox', '0 0 ' + Math.max(1, width) + ' ' + Math.max(1, height));
      const laid = columns.map(({ nodes }) => ({
        nodes: nodes.map((n) => {
          const r = elements.get(n.key).getBoundingClientRect();
          return { key: n.key, x0: r.left - box.left, y0: r.top - box.top, x1: r.right - box.left, y1: r.bottom - box.top };
        }),
      }));
      const routes = Route.lay(laid, model.edges.map((e, i) => ({ id: String(i), from: e.from, to: e.to })), width);
      model.edges.forEach((e, i) => {
        const route = routes.get(String(i));
        if (!route) return;
        const pts = route.points.map((p) => p.slice());
        const tip = pts[pts.length - 1].slice();
        const way = route.enter === 'left' ? 1 : -1;
        pts[pts.length - 1][0] -= way * 4;
        const head = 'M' + tip[0] + ' ' + tip[1] + 'L' + (tip[0] - way * 6) + ' ' + (tip[1] - 3.5) + 'V' + (tip[1] + 3.5) + 'Z';
        svg.append(s('g', { class: 'edge' + (e.change === 'removed' ? ' gone' : ''), 'data-from': e.from, 'data-to': e.to, 'data-ds': [...e.decisions].join(' ') },
          s('path', { class: 'line', d: Route.path(pts, 6) }), s('path', { class: 'head', d: head })));
      });
    }
    paint();
    // The details move between the line above the chart and the list only
    // when the chart changes between the two.
    const mode = listed();
    if (mode !== chartState.mode) { chartState.mode = mode; showDetail(); }
  }

  // Pointing at or tabbing to a declaration lights what it connects to,
  // unless a declaration or a decision is already lit; then it waits.
  function lightNear(key) {
    if (!chartState || chartState.active || chartState.decision != null) return;
    paint(key);
  }

  // Lights what one declaration connects to, a decision's paths, or
  // neither, and keeps the lit lines over the rest.
  function paint(hover) {
    if (!chartState) return;
    const { model, elements, svg, note } = chartState;
    const key = hover || chartState.active;
    const decision = key ? null : chartState.decision;
    const near = new Set();
    let lit = () => false;
    if (key) {
      near.add(key);
      for (const e of model.edges) {
        if (e.from === key) near.add(e.to);
        if (e.to === key) near.add(e.from);
      }
      lit = (g) => g.dataset.from === key || g.dataset.to === key;
    } else if (decision != null) {
      for (const [k, ds] of model.onPaths) if (ds.has(decision)) near.add(k);
      const want = String(decision);
      lit = (g) => g.dataset.ds.split(' ').includes(want);
    }
    const focus = Boolean(key) || decision != null;
    for (const [k, el] of elements) {
      el.classList.toggle('dim', focus && !near.has(k));
      el.classList.toggle('off', decision != null && !near.has(k));
      el.classList.toggle('lit', k === key);
      el.classList.toggle('on-path', decision != null && near.has(k));
      el.setAttribute('aria-pressed', String(k === chartState.active));
    }
    const over = [];
    for (const g of [...svg.children]) {
      const on = focus && lit(g);
      g.classList.toggle('lit', on && Boolean(key));
      g.classList.toggle('on-path', on && !key);
      g.classList.toggle('dim', focus && !on);
      if (on) over.push(g);
    }
    for (const g of over) svg.append(g);
    note.hidden = decision == null;
    if (decision != null && chartState.noteFor !== decision) {
      chartState.noteFor = decision;
      note.replaceChildren();
      add(note, [h('span', null, 'Only decision ' + (decision + 1) + '’s path is shown.'),
        h('button', { class: 'show-all', type: 'button', onclick: () => clearChart(true) }, 'Show all ' + elements.size)]);
    }
    if (decision == null) chartState.noteFor = null;
  }

  function syncRows() {
    for (const row of chartState.rows.querySelectorAll('.drow')) row.setAttribute('aria-pressed', String(Number(row.dataset.d) === chartState.decision));
  }

  function lightDecision(i) {
    if (!chartState) return;
    chartState.decision = chartState.decision === i ? null : i;
    chartState.active = null;
    syncRows();
    paint();
    showDetail();
  }

  function clearChart(focusRows) {
    chartState.active = null;
    chartState.decision = null;
    syncRows();
    paint();
    showDetail();
    if (focusRows) { const row = chartState.rows.querySelector('.drow'); if (row) row.focus(); }
  }

  const keysOn = (i) => new Set([...chartState.model.onPaths].filter(([, ds]) => ds.has(i)).map(([k]) => k));

  // The line above the chart: how to use it, the lit decision's paths, or
  // the lit declaration's connections, its source and its select toggle.
  function resetInspect() {
    const { inspect } = chartState;
    inspect.replaceChildren();
    const i = chartState.decision;
    if (i != null) {
      const d = decisions[i];
      const keys = keysOn(i);
      const same = decisions.findIndex((other, j) => {
        if (j === i || !other.paths.length) return false;
        const theirs = keysOn(j);
        return theirs.size === keys.size && [...keys].every((k) => theirs.has(k));
      });
      const steps = [...keys].filter((k) => !k.startsWith('actor ')).length;
      const paths = d.paths.length === 1 ? 'Its path runs' : 'Its ' + (d.more_paths ? d.paths.length + ' shortest paths run' : d.paths.length + ' paths run');
      add(inspect, [
        h('span', { class: 'lead' }, toDecision(i)),
        h('span', null, paths + ' through ' + plural(steps, 'declaration') + (d.more_paths ? '; ' + plural(d.more_paths, 'longer one isn’t', 'longer ones aren’t') + ' drawn.' : '.')),
        same >= 0 ? h('span', { class: 'muted' }, 'Decision ' + (same + 1) + ' takes the same path.') : null]);
    } else {
      add(inspect, h('span', { class: 'muted' }, 'Choose a decision to light its paths, or a declaration to light what it connects to. The arrow keys move between declarations; x selects one for your request.'));
    }
    inspect.classList.toggle('idle', i == null);
    inspect.classList.remove('node-view');
  }

  function activate(key) {
    if (!chartState) return;
    chartState.active = chartState.active === key ? null : key;
    chartState.decision = null;
    syncRows();
    paint();
    showDetail();
  }

  // The lit declaration's details: in the line above the chart, or, when
  // the chart is a list, under the declaration itself.
  function showDetail() {
    if (chartState.detail) { chartState.detail.remove(); chartState.detail = null; }
    const node = chartState.byKey.get(chartState.active);
    if (!node || listed()) resetInspect();
    if (!node) return;
    const { ins, outs } = linksOf(node.key);
    const change = changeOf(node);
    const actor = node.kind === 'actor';
    const single = !listed();
    const what = actor ? h('span', { class: 'who' }, node.name) : [h('span', { class: 'muted' }, kindWord(node.kind)), ' ', h('code', { class: 'name' }, single ? node.name : breakable(node.name))];
    const chg = change ? h('span', { class: CHANGE_CLASS[change] }, CHANGE_WORD[change]) : null;
    const from = ins.length ? [h('span', { class: 'muted' }, 'from '), nameList(ins, 3, single)] : null;
    const to = outs.length ? [h('span', { class: 'muted' }, 'to '), nameList(outs, 3, single)] : null;
    const place = node.file ? placeLink(node.file, node.lines && node.lines[0], { key: node.key }) : null;
    const pick = actor ? null : pickButton({ kind: 'node', key: node.key }, node.name);
    if (listed()) {
      chartState.detail = add(h('div', { class: 'node-detail' }), [h('span', { class: 'lead' }, what), chg, from && h('span', null, from), to && h('span', null, to), place, pick]);
      chartState.elements.get(node.key).after(chartState.detail);
      return;
    }
    // Above the chart, two rows that never grow: what it is, its source and
    // its select toggle, then what it connects to, each cut short with an
    // ellipsis rather than wrapping, so lighting it never moves the chart.
    const { inspect } = chartState;
    inspect.replaceChildren();
    add(inspect, [
      h('div', { class: 'ins-row' }, h('span', { class: 'lead', title: node.name }, what), chg, h('span', { class: 'ins-end' }, place, pick)),
      from || to ? h('div', { class: 'ins-row ins-links' }, from, from && to ? h('span', { class: 'muted' }, ' · ') : null, to) : null,
    ]);
    inspect.classList.remove('idle');
    inspect.classList.add('node-view');
  }

  // The chart's own keys: the arrows move between declarations, and
  // Escape puts out what is lit.
  function chartKeys(event) {
    if (!chartState || event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === 'Escape') {
      if (!drawer.hidden || !(chartState.active || chartState.decision != null)) return;
      clearChart(false);
      event.preventDefault();
      return;
    }
    const from = event.target.closest && event.target.closest('.chart button.node');
    const move = { ArrowUp: -1, ArrowDown: 1, ArrowLeft: -2, ArrowRight: 2 }[event.key];
    if (!from || !move) return;
    const cols = chartState.columns.map(({ el }) => [...el.querySelectorAll('button.node')].filter((b) => b.offsetParent));
    const c = cols.findIndex((list) => list.includes(from));
    if (c < 0) return;
    const i = cols[c].indexOf(from);
    let next = null;
    if (Math.abs(move) === 1 || listed()) {
      const all = cols.flat();
      next = all[all.indexOf(from) + Math.sign(move)];
    } else {
      const side = cols[c + Math.sign(move)];
      if (side && side.length) {
        const y = from.getBoundingClientRect().top + from.offsetHeight / 2;
        next = side.reduce((best, b) => {
          const d = Math.abs(b.getBoundingClientRect().top + b.offsetHeight / 2 - y);
          return !best || d < best.d ? { b, d } : best;
        }, null).b;
      }
    }
    if (i >= 0 && next) { next.focus(); event.preventDefault(); }
  }

  // --- other behaviour ---------------------------------------------------------------------

  function renderOther() {
    const list = h('div', { class: 'sections' });
    for (const section of SECTIONS) {
      const items = otherItems(section.key);
      const id = 'other-' + section.key;
      const what = items.length
        ? h('span', { class: 'what' }, (section.counts && section.counts.length ? section.counts : [plural(items.length, 'change')]).join(', '))
        : h('span', { class: 'what quiet' }, section.note ? said(section.note) : 'no change');
      const body = h('div', { class: 'section-body', id, hidden: true });
      const button = h('button', {
        class: 'section-toggle', type: 'button', 'aria-expanded': 'false', 'aria-controls': id, disabled: !items.length,
        onclick: () => { const open = button.getAttribute('aria-expanded') !== 'true'; button.setAttribute('aria-expanded', String(open)); body.hidden = !open; },
      }, h('span', { class: 'label' }, section.label), what, items.length ? mark('chevron') : h('span'));
      if (items.length) {
        body.append(h('p', { class: 'section-title' }, section.title));
        for (const item of items.filter((x) => x.record)) body.append(diffBox(item, null, { lead: true }));
        const lines = items.filter((x) => !x.record);
        if (lines.length) {
          const rows = h('div', { class: 'rows' });
          for (const item of lines) {
            const sign = item.stands ? '–' : item.change === 'added' ? '+' : item.change === 'removed' ? '-' : '~';
            rows.append(h('div', { class: 'row' },
              h('span', { class: 'sign ' + (item.stands ? 'stands' : sign === '+' ? 'add' : sign === '-' ? 'del' : 'chg'), title: item.stands ? 'how things stand' : item.change }, sign),
              h('div', { class: 'main' }, said(item.said, true)),
              h('div', { class: 'tail' }, placeLink(item.file, item.line), item.key ? pickButton({ kind: 'node', key: item.key }, item.said.replace(/`/g, '')) : null)));
          }
          body.append(rows);
        }
      }
      list.append(h('div', { class: 'section-row' }, button, body));
    }
    const counted = [plural(otherChanges, 'change')];
    if (standing) counted.push(standing + ' standing');
    return addStop('other', 'Other behaviour', h('section', { class: 'stop', id: 'other', 'aria-labelledby': 'other-h' },
      stopHead('other', 'Other behaviour', counted.join(' · ')),
      h('p', { class: 'about' }, 'Everything else the change does, part by part, as the terminal counts it. A part that says no change was compared and nothing in it changed; a standing item, marked –, says how things are, whatever this change did.'),
      list));
  }

  // --- the source, by declaration ------------------------------------------------------------

  function renderChanges() {
    if (!source.length) return quietStop('changes', 'Source by declaration', 'No declaration changed.');
    const input = h('input', { type: 'search', id: 'filter', placeholder: 'Filter by name, kind or file', 'aria-label': 'Filter the declarations', autocomplete: 'off', spellcheck: 'false' });
    const count = h('span', { class: 'filter-count', role: 'status', 'aria-live': 'polite' });
    const groups = new Map();
    for (const c of source) {
      const domain = c.domain || '';
      if (!groups.has(domain)) groups.set(domain, []);
      groups.get(domain).push(c);
    }
    const order = [...groups.keys()].sort((a, b) => (a === '' ? 1 : b === '' ? -1 : a < b ? -1 : 1));
    const folded = source.length > 60;
    const rowsAll = [];
    const blocks = [];
    for (const domain of order) {
      const list = groups.get(domain);
      const tally = { '+': 0, '~': 0, '-': 0 };
      const rows = h('div', { class: 'rows', id: 'group-' + (domain || 'outside') });
      for (const c of list) {
        const sign = c.change === 'added' ? '+' : c.change === 'removed' ? '-' : '~';
        tally[sign]++;
        const lines = c.lines[0] === c.lines[1] ? String(c.lines[0]) : c.lines[0] + '–' + c.lines[1];
        const row = h('div', { class: 'row', 'data-filter': (c.kind + ' ' + c.name + ' ' + c.file + ' ' + c.change).toLowerCase() },
          h('span', { class: 'sign ' + (sign === '+' ? 'add' : sign === '-' ? 'del' : 'chg'), title: c.change }, sign),
          h('div', { class: 'main' }, h('span', { class: 'kind' }, kindWord(c.kind)), h('code', null, breakable(c.name)),
            c.renamed_from ? h('span', { class: 'muted' }, ' renamed from ', h('code', null, c.renamed_from)) : null),
          h('div', { class: 'tail' },
            h('a', { class: 'place', href: '#source', onclick: (event) => { event.preventDefault(); openSource(c.file, c.lines[0], { key: c.key, range: c.lines, change: c.change }); } }, breakable(c.file + ':' + lines)),
            c.key ? pickButton({ kind: 'node', key: c.key }, kindWord(c.kind) + ' ' + c.name) : null));
        rows.append(row);
        rowsAll.push(row);
      }
      rows.hidden = folded;
      const marks = [['+', 'add'], ['~', 'chg'], ['-', 'del']].filter(([m]) => tally[m]).map(([m, cls]) => h('span', { class: 'sign ' + cls }, m + tally[m]));
      const head = h('button', {
        class: 'group-head', type: 'button', 'aria-expanded': String(!folded), 'aria-controls': rows.id,
        onclick: () => { const open = head.getAttribute('aria-expanded') !== 'true'; head.setAttribute('aria-expanded', String(open)); rows.hidden = !open; },
      }, mark('chevron'), h('span', { class: 'domain' }, domain || 'outside the domains'), h('span', { class: 'muted' }, plural(list.length, 'declaration')), h('span', { class: 'tally' }, marks));
      blocks.push(h('div', { class: 'group' }, h('h3', null, head), rows));
    }
    input.addEventListener('input', () => {
      const q = input.value.trim().toLowerCase();
      let shown = 0;
      for (const row of rowsAll) {
        const on = !q || row.dataset.filter.includes(q);
        row.hidden = !on;
        if (on) shown++;
      }
      for (const block of blocks) {
        const rows = block.querySelector('.rows');
        const any = [...rows.children].some((row) => !row.hidden);
        block.hidden = !any;
        if (q && any) { rows.hidden = false; block.querySelector('.group-head').setAttribute('aria-expanded', 'true'); }
      }
      count.textContent = q ? plural(shown, 'declaration') + ' shown' : '';
    });
    return addStop('changes', 'Source', h('section', { class: 'stop', id: 'changes', 'aria-labelledby': 'changes-h' },
      stopHead('changes', 'Source by declaration', plural(source.length, 'declaration') + ' in ' + plural(files, 'file')),
      h('p', { class: 'about' }, 'Each declaration added, changed or removed, by domain rather than by file.' + (folded ? ' Open a domain to list it, or filter.' : '')),
      baseCaveat(),
      h('div', { class: 'filter-line' }, h('label', { class: 'filter' }, input, h('kbd', { 'aria-hidden': 'true' }, '/')), count),
      blocks));
  }

  // --- the close: the CLI's own decision block -------------------------------------------------------

  function renderClose() {
    const close = h('footer', { class: 'close', 'aria-label': 'What waits for a person' });
    if (!compared) {
      if (notices.length) {
        close.append(h('div', { class: 'block' },
          h('p', { class: 'outcome decision' }, mark('decision'), h('b', null, 'decision'), plural(notices.length, 'thing', 'things') + ' a person reads before they go in'),
          h('dl', { class: 'fields' }, h('dt', null, 'next'), h('dd', null, 'A person decides whether the app means each one. This passes either way, and they are compared as usual once a commit holds them. ', h('span', { class: 'owner' }, '(human)')))));
      }
      close.append(h('p', { class: 'colophon' }, 'Written by ', h('code', null, 'jadpo approval'), ' from the app as it stands. This page records nothing; the same report is ', h('code', null, 'approval.md'), ' and ', h('code', null, 'approval.json'), ', beside it.'));
      return close;
    }
    if (waiting) {
      const fields = h('dl', { class: 'fields' });
      for (const d of missing) fields.append(h('dt', null, 'ask'), h('dd', null, toDecision(decisions.indexOf(d)), ' ', said(d.said)));
      for (const d of reasonless) fields.append(h('dt', null, 'reason'), h('dd', null, toDecision(decisions.indexOf(d)), ' ', said(d.said), h('span', { class: 'muted' }, ' · '), placeLink(d.file, 1)));
      const entries = missing.map(entryOf).filter(entryOk);
      if (entries.length) {
        fields.append(h('dt', null, 'accept'), h('dd', null, h('pre', { class: 'entries' }, entries.join('\n')), copyButton(entries.join('\n') + '\n', plural(entries.length, 'acceptance entry', 'acceptance entries'))));
      }
      fields.append(h('dt', null, 'next'), h('dd', null, missing.length
        ? [command('jadpo acceptance new', '<purpose>', 'the command'), h('p', null, 'drafts one acceptance of them. Keep the lines you accept, then write why in your own words on a ', h('code', null, '///'), ' line above ', h('code', null, 'acceptance'), '. ', h('span', { class: 'owner' }, '(human)'))]
        : h('p', null, 'Write why you accept them, in your own words, on a ', h('code', null, '///'), ' line above ', h('code', null, 'acceptance'), ' in each file. ', h('span', { class: 'owner' }, '(human)'))));
      const counts = [];
      if (missing.length) counts.push(plural(missing.length, 'change waits', 'changes wait') + ' for a person’s acceptance');
      if (reasonless.length) counts.push(plural(reasonless.length, 'change waits', 'changes wait') + ' for a person’s reason');
      close.append(h('div', { class: 'block' }, h('p', { class: 'outcome decision' }, mark('decision'), h('b', null, 'decision'), counts.join(', ')), fields));
    } else {
      close.append(h('p', { class: 'outcome success' }, mark('success'), decisions.length ? 'Every decision has its acceptance' : 'Nothing waits for a person'));
    }
    close.append(h('p', { class: 'colophon' }, 'Written by ', h('code', null, 'jadpo approval'), ' from the two builds’ manifests; ', h('code', null, 'jadpo check'),
      ' fails until each decision has its acceptance. This page records nothing: acceptances are files, and approving the pull request is the decision. The same report is ', h('code', null, 'approval.md'), ' and ', h('code', null, 'approval.json'), ', beside this page.'));
    return close;
  }

  // --- the source, beside the stage ----------------------------------------------------------

  // Jadpo's words set apart by weight alone: colour in this page always
  // means something about the change.
  const KEYWORDS = new Set(['use', 'routes', 'route', 'prefix', 'action', 'query', 'function', 'library', 'entity', 'type', 'fails', 'var', 'return',
    'if', 'else', 'match', 'some', 'none', 'reject', 'attempt', 'assert', 'from', 'where', 'where_present', 'order', 'page', 'include', 'via', 'limit',
    'missing', 'policy', 'input', 'output', 'run', 'status', 'authentication', 'application', 'principal', 'schedule', 'every', 'subscriber',
    'event', 'emit', 'test', 'true', 'false', 'acceptance', 'changes', 'record', 'lifecycle', 'transitions', 'set', 'when', 'pick', 'for', 'in', 'and', 'or', 'not', 'decline']);

  function codeLine(text, into) {
    const re = /(\/\/.*$)|("(?:[^"\\]|\\.)*"?)|(\b[a-z_][a-z0-9_]*\b)/g;
    let at = 0;
    for (const m of text.matchAll(re)) {
      const cls = m[1] ? 'tok-c' : m[3] && KEYWORDS.has(m[3]) ? 'tok-k' : '';
      if (!cls) continue;
      if (m.index > at) reveal(text.slice(at, m.index), into);
      const span = doc.createElement('span');
      span.className = cls;
      reveal(m[0], span);
      into.append(span);
      at = m.index + m[0].length;
    }
    if (at < text.length) reveal(text.slice(at), into);
  }

  // The lines that differ between two texts: kept, removed and added
  // lines, by a longest common subsequence; a very large pair is shown
  // whole on each side.
  function lineDiff(a, b) {
    const n = a.length;
    const m = b.length;
    if (n * m > 400000) return [...a.map((t, i) => ['-', t, i + 1, null]), ...b.map((t, j) => ['+', t, null, j + 1])];
    const dp = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) dp[i][j] = a[i] === b[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
    const out = [];
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (a[i] === b[j]) { out.push([' ', a[i], i + 1, j + 1]); i++; j++; }
      else if (dp[i + 1][j] >= dp[i][j + 1]) { out.push(['-', a[i], i + 1, null]); i++; }
      else { out.push(['+', b[j], null, j + 1]); j++; }
    }
    while (i < n) { out.push(['-', a[i], i + 1, null]); i++; }
    while (j < m) { out.push(['+', b[j], null, j + 1]); j++; }
    return out;
  }

  // Where a wrapped line's continuation hangs: its own indent and four
  // more, set as a custom property the style reads on narrow screens.
  function hang(el, text) {
    const lead = (text.match(/^[ \t]*/) || [''])[0].replace(/\t/g, '    ').length;
    if (lead) el.style.setProperty('--lead', String(lead));
  }

  const textLines = (text) => { const lines = text.split('\n'); if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop(); return lines; };

  let drawerReturn = null;
  let drawerState = null;

  function openSource(file, line, opts) {
    if (!drawer.contains(doc.activeElement)) drawerReturn = doc.activeElement;
    const node = opts && opts.key ? NODES.get(opts.key) : null;
    const entry = SOURCES[file] || {};
    const change = (opts && opts.change) || (node && node.change);
    let view = 'now';
    if (change === 'removed' && entry.before != null) view = 'before';
    else if (entry.before != null && entry.now != null && (change === 'changed' || change === 'added' || (node && node.was) || !node)) view = 'changes';
    if (entry.now == null && entry.before != null) view = 'before';
    drawerState = { file, line: line ? Number(line) : null, opts: opts || {}, node, entry, view };
    drawSource();
    drawer.hidden = false;
    shell.classList.add('with-drawer');
    doc.body.classList.add('reading');
    (drawer.querySelector('.code') || drawer).focus({ preventScroll: true });
  }

  function drawSource() {
    const { file, line, node, entry, view } = drawerState;
    drawer.replaceChildren();
    const range = drawerState.opts.range || (node && node.lines) || null;
    const was = node && node.was ? node.was : null;
    const what = [];
    if (node) what.push(kindWord(node.kind) + ' ' + node.name);
    const change = changeOf(node);
    if (change) what.push(CHANGE_WORD[change]);
    if (drawerState.opts.heading) what.push(drawerState.opts.heading);
    const item = node && node.kind !== 'actor' ? { kind: 'node', key: node.key } : null;
    drawer.append(h('div', { class: 'drawer-head' },
      h('h2', { class: 'file' }, breakable(line ? file + ':' + line : file)),
      h('div', { class: 'tools' }, item ? pickButton(item, node.name) : null, copyButton(line ? file + ':' + line : file, 'the location'), editorLink(file, line),
        h('button', { class: 'tool', type: 'button', 'aria-label': 'Close the source (esc)', onclick: () => closeSource() }, mark('close'))),
      what.length ? h('p', { class: 'what' }, breakable(what.join(' · '))) : null));
    const views = [];
    if (entry.now != null) views.push(['now', 'Now']);
    if (entry.before != null && entry.now != null) views.push(['changes', 'Changes']);
    if (entry.before != null) views.push(['before', 'Before']);
    if (views.length > 1) {
      drawer.append(h('div', { class: 'views', role: 'group', 'aria-label': 'Which side' }, views.map(([id, label]) => h('button', {
        type: 'button', 'aria-pressed': view === id ? 'true' : 'false', onclick: () => { drawerState.view = id; drawSource(); },
      }, label))));
    }
    const code = h('div', { class: 'code' + (view === 'changes' ? ' diffed' : ''), tabindex: '0', role: 'region', 'aria-label': 'The source of ' + file });
    const list = h('ol', null);
    if (OMITTED.has(file) || (entry.now == null && entry.before == null)) {
      code.append(h('p', { class: 'empty' }, 'This file isn’t in the page. Open ', h('code', null, line ? file + ':' + line : file), ' in your editor.'));
    } else if (view === 'changes') {
      const rows = lineDiff(textLines(entry.before), textLines(entry.now));
      const keepRow = rows.map(() => false);
      rows.forEach((row, i) => { if (row[0] !== ' ') for (let k = Math.max(0, i - 3); k <= Math.min(rows.length - 1, i + 3); k++) keepRow[k] = true; });
      let gap = false;
      rows.forEach((row, i) => {
        if (!keepRow[i]) { gap = true; return; }
        if (gap) { list.append(h('li', { class: 'gap', 'aria-hidden': 'true' }, '⋯')); gap = false; }
        const [sign, text, before, after] = row;
        const kind = sign === '+' ? 'add' : sign === '-' ? 'del' : '';
        const body = h('span', { class: 'src' }, kind ? h('span', { class: 'visually-hidden' }, kind === 'add' ? 'added: ' : 'removed: ') : null);
        hang(body, text);
        codeLine(text, body);
        list.append(h('li', { class: (kind + (after && line && after === line ? ' hit' : '')).trim() || null },
          h('span', { class: 'no' }, before ? String(before) : ''), h('span', { class: 'no' }, after ? String(after) : ''),
          h('span', { class: 'sign', 'aria-hidden': 'true' }, kind ? sign : ''), body));
      });
      if (gap) list.append(h('li', { class: 'gap', 'aria-hidden': 'true' }, '⋯'));
      if (!rows.some((row) => row[0] !== ' ')) code.append(h('p', { class: 'empty' }, 'The two sides of this file are the same.'));
      code.append(list);
    } else {
      const lines = textLines(view === 'before' ? entry.before : entry.now);
      const span = view === 'before' && was ? was.lines : range;
      lines.forEach((t, i) => {
        const no = i + 1;
        const body = h('span', { class: 'src' });
        hang(body, t);
        codeLine(t, body);
        list.append(h('li', { class: [span && no >= span[0] && no <= span[1] ? 'in' : '', view !== 'before' && line === no ? 'hit' : ''].join(' ').trim() || null },
          h('span', { class: 'no' }, String(no)), h('span', { class: 'sign' }), body));
      });
      code.append(list);
    }
    drawer.append(code);
    window.requestAnimationFrame(() => {
      const hit = code.querySelector('.hit') || code.querySelector('.add, .del') || code.querySelector('.in');
      if (hit) hit.scrollIntoView({ block: 'center', behavior: 'instant' });
    });
  }

  // An editor's link, only when the page is where `jadpo approval` wrote it
  // inside the project, so the file beside it is the one shown.
  function editorLink(file, line) {
    if (location.protocol !== 'file:') return null;
    const at = location.pathname.lastIndexOf('/build/review/');
    if (at < 0 || !/^[A-Za-z0-9_\-./]+$/.test(file) || file.split('/').includes('..')) return null;
    const href = 'vscode://file' + location.pathname.slice(0, at) + '/' + file + (line ? ':' + line : '');
    return SAFE_HREF.test(href) ? h('a', { class: 'tool', href, title: 'Open it in VS Code' }, 'VS Code') : null;
  }

  function closeSource() {
    drawer.hidden = true;
    shell.classList.remove('with-drawer');
    doc.body.classList.remove('reading');
    drawerState = null;
    if (drawerReturn && doc.contains(drawerReturn)) drawerReturn.focus({ preventScroll: true });
  }

  // --- the request for your agent ----------------------------------------------------------------

  const tray = h('aside', { class: 'tray', 'aria-label': 'Ask your agent' });
  const trayBody = h('div', { class: 'tray-body', id: 'tray-body', hidden: true });
  const area = h('textarea', { id: 'request', rows: '3', placeholder: 'What should change, in your own words', spellcheck: 'true' });
  const pickedList = h('div', { class: 'picked', role: 'list', 'aria-label': 'Selected' });
  const preview = h('pre', { class: 'preview', tabindex: '0', 'aria-label': 'What the button copies' });
  const copyMain = h('button', { class: 'primary', type: 'button' }, mark('copy'), h('span', { class: 'label' }, 'Copy request'), h('kbd', { 'aria-hidden': 'true' }, 'c'));
  const trayToggle = h('button', { class: 'secondary', type: 'button', 'aria-expanded': 'false', 'aria-controls': 'tray-body' }, 'Write a request');
  const trayCount = h('span', { class: 'hint' });

  function renderTray() {
    area.value = words;
    add(trayBody, [
      h('div', { class: 'tray-words' }, h('label', { for: 'request' }, 'Your request'), area),
      h('div', { class: 'tray-picks' }, h('p', { class: 'picked-label' }, 'Selected'), pickedList),
      h('details', { class: 'tray-preview' }, h('summary', null, mark('chevron'), 'What gets copied'), preview),
      h('p', { class: 'tray-note' }, 'Only the keys of what you select and your own words are copied: nothing written in the change is.',
        h('span', { class: 'grow' }, h('button', { class: 'secondary', type: 'button', onclick: () => clearRequest() }, 'Clear'), copyMain)),
    ]);
    add(tray, [h('div', { class: 'tray-bar' }, h('span', { class: 'prompt', 'aria-hidden': 'true' }, '?'), h('span', { class: 'lead' }, 'Ask your agent'), trayCount, h('span', { class: 'grow' }, trayToggle)), trayBody]);
    doc.body.append(tray);
    area.addEventListener('input', () => { words = area.value; keep(); renderCount(); });
    trayToggle.addEventListener('click', () => openTray(trayBody.hidden));
    copyMain.addEventListener('click', () => copyRequest());
    renderPicked();
    measureTray();
  }

  function renderPicked() {
    pickedList.replaceChildren();
    if (!picked.size) {
      pickedList.append(h('span', { class: 'muted' }, 'Nothing yet: press ', h('kbd', null, 'x'), ' on a node or decision, or choose the square beside one.'));
    }
    for (const item of picked.values()) {
      const label = item.kind === 'node' ? item.key : item.entry;
      pickedList.append(h('span', { class: 'chip', role: 'listitem' }, h('span', null, label),
        h('button', { type: 'button', 'aria-label': 'Remove ' + label, onclick: () => toggle(item) }, mark('close'))));
    }
    renderCount();
  }

  function renderCount() {
    const p = compose(words, picked.values());
    preview.textContent = p.text;
    copyMain.disabled = !p.request && !p.keys && !p.entries;
    const bits = [];
    if (p.entries) bits.push(plural(p.entries, 'decision'));
    if (p.keys) bits.push(plural(p.keys, 'place'));
    trayCount.replaceChildren();
    if (bits.length) add(trayCount, [bits.join(' and ') + ' selected']);
    else add(trayCount, ['Select what should change with ', h('b', null, 'x'), ', say what you want, and copy it to your agent.']);
  }

  function openTray(open, focus = true) {
    trayBody.hidden = !open;
    trayToggle.setAttribute('aria-expanded', String(open));
    trayToggle.textContent = open ? 'Hide' : 'Write a request';
    measureTray();
    if (open && focus) area.focus();
  }

  function measureTray() {
    window.requestAnimationFrame(() => root.style.setProperty('--tray-h', Math.ceil(tray.getBoundingClientRect().height) + 'px'));
  }

  function askAbout(item) {
    if (usable(item) && !picked.has(pickId(item))) toggle(item);
    openTray(true);
  }

  async function copyRequest() {
    const p = compose(words, picked.values());
    if (!p.request && !p.keys && !p.entries) { openTray(true); return; }
    const label = copyMain.querySelector('.label');
    if (await copyText(p.text)) {
      copyMain.setAttribute('data-done', '');
      label.textContent = 'Copied';
      const bits = [];
      if (p.request) bits.push('your request');
      if (p.entries) bits.push(plural(p.entries, 'entry', 'entries'));
      if (p.keys) bits.push(plural(p.keys, 'key'));
      say('Copied ' + bits.join(', ') + ': paste it to your agent');
      window.setTimeout(() => { copyMain.removeAttribute('data-done'); label.textContent = 'Copy request'; }, 1800);
    } else {
      openTray(true, false);
      trayBody.querySelector('details').open = true;
      say('This browser won’t copy from a file; select the text under What gets copied');
    }
  }

  function clearRequest() {
    words = '';
    area.value = '';
    picked.clear();
    keep();
    syncPicks();
    renderPicked();
  }

  // --- the keys ----------------------------------------------------------------------------------------

  const keysDialog = h('dialog', { class: 'keys', 'aria-labelledby': 'keys-h' },
    h('h2', { id: 'keys-h' }, 'Keys'),
    h('dl', null,
      h('dt', null, 'j'), h('dd', null, 'The next stop: the next decision, then the rest of the change'),
      h('dt', null, 'k'), h('dd', null, 'The stop before'),
      h('dt', null, 'o'), h('dd', null, 'Open the source of the focused line, or of this stop'),
      h('dt', null, 'x'), h('dd', null, 'Select the focused node, or this decision, for your request'),
      h('dt', null, 'r'), h('dd', null, 'Write your request'),
      h('dt', null, 'c'), h('dd', null, 'Copy your request'),
      h('dt', null, '/'), h('dd', null, 'Filter the declarations'),
      h('dt', null, '?'), h('dd', null, 'These keys'),
      h('dt', null, 'esc'), h('dd', null, 'Close the source, the route or this')),
    h('p', { class: 'foot' }, 'Keys work everywhere but in a text box.'),
    h('button', { class: 'secondary', type: 'button', onclick: () => keysDialog.close() }, 'Close'));

  function openKeys() { if (!keysDialog.open) keysDialog.showModal(); }

  // --- moving through the walk -------------------------------------------------------------------------

  let current = 0;
  let heldUntil = 0;

  function stopIndex(id) { return stops.findIndex((stop) => stop.id === id); }

  function go(index, fromKey) {
    if (index < 0 || index >= stops.length) return;
    current = index;
    heldUntil = performance.now() + 900;
    const stop = stops[index];
    const behavior = fromKey || matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth';
    stop.el.scrollIntoView({ block: 'start', behavior });
    const heading = stop.el.querySelector('h2[tabindex], h3[tabindex]');
    if (heading) heading.focus({ preventScroll: true });
    markCurrent();
  }

  function markCurrent() {
    const id = stops[current] && stops[current].id;
    for (const stop of stops) stop.el.classList.toggle('current', stop.id === id);
    let link = null;
    for (const a of rail.querySelectorAll('a[data-stop]')) {
      if (a.dataset.stop === id) { a.setAttribute('aria-current', 'location'); link = a; } else a.removeAttribute('aria-current');
    }
    if (link && !railOpen()) {
      const r = link.getBoundingClientRect();
      const box = rail.getBoundingClientRect();
      if (r.top < box.top || r.bottom > box.bottom) link.scrollIntoView({ block: 'nearest' });
    }
  }

  // The stop being read: the last whose top has passed a line a third of
  // the way down, held for a moment after the reader moves on purpose.
  function spy() {
    let queued = false;
    const update = () => {
      queued = false;
      if (performance.now() < heldUntil) return;
      const line = window.innerHeight / 3;
      let found = 0;
      stops.forEach((stop, i) => { if (stop.el.getBoundingClientRect().top <= line) found = i; });
      if (found !== current) { current = found; markCurrent(); }
    };
    window.addEventListener('scroll', () => { if (!queued) { queued = true; window.requestAnimationFrame(update); } }, { passive: true });
  }

  function railOpen() { return rail.hasAttribute('data-open'); }

  function toggleRail(open) {
    const want = open == null ? !railOpen() : open;
    if (want) rail.setAttribute('data-open', ''); else rail.removeAttribute('data-open');
    const button = top.querySelector('.route-toggle');
    if (button) button.setAttribute('aria-expanded', String(want));
    if (want) { const link = rail.querySelector('a[aria-current]') || rail.querySelector('a'); if (link) link.focus(); }
    else if (button && getComputedStyle(button).display !== 'none') button.focus();
  }

  doc.addEventListener('keydown', (event) => {
    if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
    const typing = event.target.closest && event.target.closest('input, textarea, select, [contenteditable]');
    if (event.key === 'Escape') {
      if (typing) { event.target.blur(); return; }
      if (!drawer.hidden) { closeSource(); event.preventDefault(); return; }
      if (railOpen()) { toggleRail(false); event.preventDefault(); }
      return;
    }
    if (typing || keysDialog.open) return;
    const stop = stops[current];
    const focused = doc.activeElement;
    const focusedKey = focused && focused.dataset && focused.dataset.key && NODES.has(focused.dataset.key) ? focused.dataset.key : null;
    switch (event.key) {
      case 'j': go(current + 1, true); break;
      case 'k': go(current - 1, true); break;
      case 'o': {
        const node = focusedKey ? NODES.get(focusedKey) : null;
        if (node && node.file) { openSource(node.file, node.lines && node.lines[0], { key: node.key }); break; }
        const scope = (focused && focused.closest && focused.closest('.row, .decision-stop, .stop')) || (stop && stop.el);
        const link = scope && scope.querySelector('a.place');
        if (link) link.click();
        break;
      }
      case 'x': {
        if (focusedKey) { toggle({ kind: 'node', key: focusedKey }); break; }
        const row = focused && focused.closest && focused.closest('.row');
        const rowPick = row && row.querySelector(':scope > [data-pick], :scope > .tail > [data-pick]');
        if (rowPick) { rowPick.click(); break; }
        const inStop = (focused && focused.closest && focused.closest('.decision-stop')) || (stop && stop.el);
        const owner = stops.find((st) => st.el === inStop);
        if (owner && owner.decision) toggle({ kind: 'decision', entry: entryOf(owner.decision) });
        break;
      }
      case 'r': openTray(true); break;
      case 'c': copyRequest(); break;
      case '/': { const f = doc.getElementById('filter'); if (f) { f.scrollIntoView({ block: 'center', behavior: 'instant' }); f.focus(); } break; }
      case '?': openKeys(); break;
      default: return;
    }
    event.preventDefault();
  });

  // --- drawing it -------------------------------------------------------------------------------------------

  renderTop();
  stage.append(h('h1', { class: 'visually-hidden' }, 'Approval of this change' + (compared ? ', compared with ' + R.before.described : '')));
  stage.append(renderIntro());
  if (notices.length) add(stage, notices.map(renderNotice));
  if (compared) {
    if (decisions.length) add(stage, decisions.map(renderDecision));
    else stage.append(quietStop('decisions', 'Decisions', 'None: nothing this change does needs a person’s acceptance.'));
    stage.append(renderReachable());
    if (production) stage.append(renderProduction());
    stage.append(renderQueries(), renderChart(), renderOther(), renderChanges());
  }
  stage.append(renderClose());
  renderRail();
  renderTray();
  doc.body.append(keysDialog);
  spy();
  syncPicks();
  if (stops.length) markCurrent();
  window.addEventListener('resize', () => { measureTray(); drawEdges(); });

  // --- a source with errors -------------------------------------------------------------------------------

  function renderBlocked(blocked) {
    const errors = blocked.errors || [];
    doc.getElementById('app').append(
      h('header', { class: 'top' }, h('span', { class: 'brand' }, BRAND), h('span', { class: 'facts' }, PULL ? pullFacts() : 'not written'), h('span', { class: 'tools' }, themeButton())),
      h('main', { class: 'stage', id: 'walk', tabindex: '-1' },
        h('section', { class: 'intro' },
          h('h1', { class: 'headline' }, mark('failure', 'failure'), 'Approval not written: ' + plural(errors.length, 'error')),
          h('p', { class: 'lede' }, 'What a change does can only be worked out from a source that reads, so there is no report until these are fixed. Nothing on this page is from an earlier run.'),
          pullNotes()),
        h('div', { class: 'rows' }, errors.map((e) => h('div', { class: 'row' },
          h('span', { class: 'sign del', 'aria-hidden': 'true' }, mark('failure', 'failure')),
          h('div', { class: 'main' }, said(e.message, true), h('p', { class: 'detail' }, h('code', null, e.rule))),
          h('div', { class: 'tail' }, e.file ? h('span', { class: 'place static' }, breakable(e.line ? e.file + ':' + e.line : e.file)) : null)))),
        h('footer', { class: 'close plain' }, h('p', null, command('jadpo check', null, 'the command'), ' shows each error in full; then run ', h('code', null, PULL ? 'jadpo review ' + PULL.number : 'jadpo approval'), ' again.'))));
    doc.body.append(live, toast);
  }
})();
