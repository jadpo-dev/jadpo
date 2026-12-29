// The script of a page that has something for it to do (area 22, "Pages with
// a script"). It is sent as it is written here, and every page works without
// it. No value of the page's is ever read as HTML, a selector or an address.
//
// - `data-start="name"`: work of the feature `name`, begun by the function it
//   gave `jadpo.start(name, begin)`. `begin(element)` may return what stops it.
// - `data-press`: the forms in it are sent from the page, without leaving it.
// - `jadpo.refresh()`: brings the page up to date.
// - `jadpo.component(name, begin)`: a component of the app's own, in an element
//   whose `data-given` says what it is given. Only its script calls this.
(() => {
  'use strict';
  const LIMIT = 20000; // How long an answer is waited for, in milliseconds.
  const drawn = document.currentScript.dataset.page; // What drew this page.
  const notice = document.querySelector('[data-notice]');
  const words = notice.dataset;
  const said = notice.querySelector('p');
  const load = notice.querySelector('button');
  const FIELDS = 'input:not([type=hidden]),select,textarea';

  const page = () => document.querySelector('main');
  const here = () => location.href.split('#')[0];
  // An answer called `closest` or `contains` hides its form's own.
  const up = (el, what) => Element.prototype.closest.call(el, what);
  const holds = (el, other) => Node.prototype.contains.call(el, other);
  const later = (error) => { setTimeout(() => { throw error; }); };

  // ---- What it says, in the server's words

  let saying;
  let offered;
  function say(text, shown, address) {
    clearTimeout(saying);
    if (shown && text === said.textContent && address === offered) return;
    offered = address;
    notice.toggleAttribute('data-shown', !!shown);
    load.hidden = !address;
    // Emptied first, so the same words are announced again.
    said.textContent = '';
    if (text) saying = setTimeout(() => { said.textContent = text; }, 50);
  }
  load.addEventListener('click', () => go(offered));

  let left = false;
  function go(address) {
    left = true;
    location.assign(address);
  }

  // ---- Features

  const features = new Map();
  const works = new Map();
  const served = new WeakMap(); // A component's element as the server drew it.
  function attempt(work, element) {
    try {
      return work(element);
    } catch (error) {
      later(error);
    }
  }
  function sweep() {
    for (const [el, stop] of works) {
      if (el.isConnected) continue;
      works.delete(el);
      if (typeof stop === 'function') attempt(stop);
    }
    for (const el of document.querySelectorAll('[data-start]')) {
      const begin = features.get(el.getAttribute('data-start'));
      if (!begin || works.has(el) || !el.isConnected) continue;
      if (el.hasAttribute('data-given')) served.set(el, el.outerHTML);
      works.set(el);
      works.set(el, attempt(begin, el));
    }
  }
  function start(name, begin) {
    if (features.has(name)) throw new Error(`${name} has started already`);
    features.set(name, begin);
    sweep();
  }

  // ---- What someone has filled in

  const base = new WeakMap(); // What a field held when its form was sent.
  const ticked = (field) => field.type === 'radio' || field.type === 'checkbox';
  function first(field) {
    if (base.has(field)) return base.get(field);
    if (ticked(field)) return field.defaultChecked;
    if (field.localName !== 'select') return field.defaultValue;
    const options = [...field.options];
    return (options.find((option) => option.defaultSelected) || options.find((option) => !option.disabled))?.value ?? '';
  }
  const now = (field) => (ticked(field) ? field.checked : field.value);
  const changed = (field) => now(field) !== first(field);
  // Half a date can't be read, so it can't be kept either.
  const halfway = (field) => field.validity.badInput || (field.type === 'file' && field.value);
  const fields = (root) => [...root.querySelectorAll(FIELDS)];
  const typed = () => fields(page()).some((field) => halfway(field) || changed(field));
  function fill(field, from) {
    const { value } = field;
    if (ticked(field)) field.checked = from.checked;
    else field.value = from.value;
    // A choice that isn't there any more can't be kept.
    if (field.selectedIndex < 0) field.value = value;
  }
  // A refusal is drawn with what was typed, which nobody else has.
  function keep(root) {
    if (!root.querySelector('.refused')) return;
    for (const field of fields(root)) if (first(field)) base.set(field, null);
  }

  // ---- Finding an element again in a newer page

  function called(el) {
    const id = el.getAttribute('id');
    if (id) return '#' + id;
    const name = el.getAttribute('name');
    if (name) return [el.localName, name, ticked(el) || el.localName === 'button' ? el.value : ''].join(' ');
    if (el.localName === 'a') return 'a ' + el.getAttribute('href');
    if (el.localName === 'summary') return 'summary ' + el.textContent;
    if (el.localName === 'details') return 'details ' + el.querySelector('summary')?.textContent;
    return '';
  }
  // Two called the same are left out: what is typed never goes to another.
  function index(root) {
    const found = new Map();
    for (const el of root.querySelectorAll(`[id],a,button,details,summary,${FIELDS}`)) {
      const name = called(el);
      if (name) found.set(name, found.has(name) ? null : el);
    }
    return found;
  }
  function pairs(old, next) {
    const [from, to] = [index(old), index(next)];
    return (el) => {
      const name = called(el);
      return (from.get(name) === el && to.get(name)) || null;
    };
  }

  // ---- Text marked on the page, by where it is

  function marked(root) {
    const selection = getSelection();
    if (selection.isCollapsed || !root.contains(selection.anchorNode) || !root.contains(selection.focusNode)) return null;
    const range = selection.getRangeAt(0);
    const before = document.createRange();
    before.setStart(root, 0);
    before.setEnd(range.startContainer, range.startOffset);
    return { from: before.toString().length, text: range.toString() };
  }
  function mark(root, { from, text }) {
    const to = from + text.length;
    if (root.textContent.slice(from, to) !== text) return;
    const range = document.createRange();
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let at = 0;
    for (let node; at < to && (node = walk.nextNode()); at += node.length) {
      if (from >= at && from < at + node.length) range.setStart(node, from - at);
      if (to <= at + node.length) range.setEnd(node, to - at);
    }
    getSelection().removeAllRanges();
    getSelection().addRange(range);
  }

  // ---- Putting a newer page in place of this one

  const owed = new Map(); // The key of each press nobody knows the end of.
  const pressed = (button) => button.name + ' ' + button.value;
  const keyOf = (form) => Element.prototype.querySelector.call(form, 'input[name="_key"]');

  function focus(el, options) {
    if (!el) return false;
    el.focus(options);
    if (document.activeElement !== el && !el.hasAttribute('tabindex')) {
      el.setAttribute('tabindex', '-1');
      el.focus(options);
    }
    return document.activeElement === el;
  }

  // Each component drawn just as it was: its element stays, so whatever
  // someone is doing in it isn't begun again.
  function same(old, next) {
    const drawnNow = [...next.querySelectorAll('[data-given]')];
    return [...old.querySelectorAll('[data-given]')].flatMap((mine) => {
      const theirs = drawnNow.find((el) => el.outerHTML === served.get(mine));
      return theirs ? [[mine, theirs]] : [];
    });
  }

  // `form` is the one just sent, when that is what brought `next`.
  function swap({ main: next, title }, form) {
    const old = page();
    const [heading, newer] = [old, next].map((root) => root.querySelector('h1')?.textContent);
    const text = old.textContent;
    const active = document.activeElement;
    const inside = old.contains(active);
    const mine = form && (!inside || holds(form, active));
    const caret = inside && active.selectionStart != null
      && [active.selectionStart, active.selectionEnd, active.selectionDirection];
    const selection = marked(old);
    const [left, top] = [scrollX, scrollY];
    const pair = pairs(old, next);
    const kept = same(old, next);
    const holding = (el) => kept.some(([mine]) => holds(mine, el));

    for (const field of fields(old)) {
      const twin = changed(field) && pair(field);
      if (twin) fill(twin, field);
    }
    for (const list of old.querySelectorAll('details')) {
      const twin = pair(list);
      if (twin) twin.open = list.open;
    }
    const scrolled = [...old.querySelectorAll(`[id],${FIELDS}`)]
      .filter((el) => el.scrollTop || el.scrollLeft)
      .concat(kept.flatMap(([mine]) => [...mine.querySelectorAll('*')].filter((el) => el.scrollTop || el.scrollLeft)))
      .map((el) => [holding(el) ? el : pair(el), el.scrollLeft, el.scrollTop]);
    for (const button of next.querySelectorAll('button')) {
      const key = button.form && owed.has(pressed(button)) && keyOf(button.form);
      if (key) key.value = owed.get(pressed(button));
    }
    // Why the last press was refused stays until the next one.
    const refused = !form && heading === newer && old.querySelector('.refused');
    if (refused && !next.querySelector('.refused')) {
      for (const wrong of old.querySelectorAll('.field .wrong')) {
        const field = up(wrong, '.field');
        const control = field.querySelector(FIELDS);
        const twin = control && pair(control);
        if (twin) up(twin, '.field')?.replaceWith(field);
      }
      refused.removeAttribute('role'); // It has been announced.
      next.prepend(refused);
    }

    for (const [mine, theirs] of kept) theirs.replaceWith(mine);
    old.replaceWith(next);
    document.title = title;
    if (form) keep(next);
    for (const [el, x, y] of scrolled) if (el) [el.scrollLeft, el.scrollTop] = [x, y];
    scrollTo({ left, top, behavior: 'instant' });

    const h1 = next.querySelector('h1');
    const why = mine && next.querySelector('.refused');
    if (why) {
      focus(next.querySelector(':is(input,select,textarea)[aria-invalid=true],[aria-invalid=true] input:enabled') || why);
    } else if (mine && heading !== newer) {
      focus(h1);
    } else if (inside) {
      // Where it was, or as near to that as there still is.
      const quiet = { preventScroll: true };
      let near = active;
      while (near && !focus(next.contains(near) ? near : pair(near), quiet)) near = near.parentElement;
      if (!near) focus(h1, quiet);
      else if (near === active && caret) document.activeElement.setSelectionRange(...caret);
    }
    if (selection) mark(next, selection);

    const news = next.textContent !== text && !why && !(mine && heading !== newer);
    say(news && (heading === newer ? words.updated : newer));
    sweep();
  }

  // ---- Asking the server

  async function ask(stop, sent) {
    const timer = setTimeout(() => stop.abort(), LIMIT);
    try {
      const answer = await fetch(here(), {
        headers: { accept: 'text/html' },
        mode: 'same-origin', // Another site's answer is never read.
        credentials: 'same-origin',
        cache: 'no-store',
        signal: stop.signal,
        ...sent,
      });
      const html = await answer.text();
      const address = answer.url.split('#')[0];
      const by = answer.headers.get('jadpo-page');
      // Nothing in it runs or loads until it is part of this page.
      const next = by && new DOMParser().parseFromString(html, 'text/html');
      return {
        address,
        by,
        moved: address !== here(),
        refused: answer.status >= 400,
        failed: answer.status >= 500,
        unsettled: answer.headers.has('jadpo-unsettled'),
        main: next && next.querySelector('main'),
        title: next && next.title,
      };
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
    }
  }
  // Another page, or this one from another release, is loaded whole.
  function leave(address) {
    if (typed()) say(words.changed, true, address);
    else go(address);
  }

  let pressing = null;
  let loading = null;
  let stale = false;
  let next = null;
  let last = Promise.resolve();

  // Asked for while one runs, it runs once more after it: that one may have
  // been answered before whatever this one is for.
  function refresh() {
    next ??= last = last.then(() => {
      next = null;
      return renew().catch((error) => { later(error); return false; });
    });
    return next;
  }
  // Whether taking the field away would break off what someone is doing.
  let composed = 0;
  const open = CSS.supports('selector(:open)') && ':is(select,input):open';
  const busy = () => Date.now() < composed || (open && document.activeElement?.matches(open));

  async function renew() {
    for (;;) {
      while (pressing || calling || busy()) await (pressing || (calling ? calls : new Promise((done) => { setTimeout(done, 250); })));
      // The answers of a form of several steps are nowhere but in the page.
      if (left || page().querySelector('[name="_step"]')) return false;
      loading = new AbortController();
      const got = await ask(loading);
      if (left) return false;
      if (pressing || calling || busy()) continue;
      stale = !got || got.refused;
      if (stale) say(words.stale, true);
      else if (got.moved || got.by !== drawn || !got.main) leave(got.address);
      else {
        const pair = pairs(page(), got.main);
        const kept = same(page(), got.main);
        const lost = fields(page()).filter((field) => !kept.some(([mine]) => holds(mine, field))).some((field) => halfway(field) || (changed(field) && !pair(field)));
        if (!lost) {
          swap(got);
          return true;
        }
        say(words.changed, true, here());
      }
      return false;
    }
  }

  // ---- Sending a form

  function body(form, button) {
    const data = new FormData(form, button);
    // A browser that doesn't know the second argument leaves it out.
    if (button?.name && !data.has(button.name)) data.append(button.name, button.value);
    const lines = (text) => text.replace(/\r\n?|\n/g, '\r\n');
    const out = new URLSearchParams();
    for (const [name, value] of data) out.append(lines(name), lines(value.name ?? value));
    return out;
  }

  async function send(form, button) {
    const sent = { method: 'POST', body: body(form, button) };
    const held = fields(page()).filter((field) => field.form === form).map((field) => [field, now(field)]);
    const key = button && keyOf(form);
    if (key) owed.set(pressed(button), key.value);
    say('');
    const slow = setTimeout(() => say(words.sending, true), 1000);
    form.setAttribute('aria-busy', 'true');
    button?.setAttribute('aria-disabled', 'true');
    const got = await ask(new AbortController(), sent);
    clearTimeout(slow);
    form.removeAttribute('aria-busy');
    button?.removeAttribute('aria-disabled');
    if (left) return;
    const why = got?.main?.querySelector('.refused');
    if (!got || (!got.moved && got.refused && (!got.main || (got.failed && !why)))) {
      say(words.lost, true);
      return;
    }
    if (button && !got.unsettled) owed.delete(pressed(button));
    for (const [field, value] of held) base.set(field, value);
    if (got.moved) go(got.address);
    else if (!got.refused && (got.by !== drawn || !got.main)) leave(got.address);
    else swap(got, form);
  }

  document.addEventListener('submit', (event) => {
    const { target: form, submitter: button } = event;
    // Any other form, and one of several steps, whose Back button goes from
    // step to step, is the browser's to send.
    if (event.defaultPrevented || !up(form, '[data-press]')
      || form.getAttribute('method')?.toLowerCase() !== 'post'
      || ['action', 'enctype', 'target'].some((name) => form.hasAttribute(name) || button?.hasAttribute('form' + name))
      || Element.prototype.querySelector.call(form, '[name="_step"]')) return;
    event.preventDefault();
    if (pressing) {
      say(words.sending, true);
      return;
    }
    const work = () => send(form, button);
    // Whatever a component was doing is done first, in the order it was asked.
    pressing = (calling ? calls.then(work) : work()).catch(later).finally(() => { pressing = null; });
    loading?.abort();
  });

  // ---- A component, and the calls it makes

  let calls = Promise.resolve(); // They go one at a time, as they were made.
  let calling = 0;
  const unsure = new Map(); // The key of each call nobody knows the end of.
  const refusals = new WeakSet();
  const fresh = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, '0')).join('');

  async function tell(sent) {
    const stop = new AbortController();
    const timer = setTimeout(() => stop.abort(), LIMIT);
    try {
      const answer = await fetch(here(), {
        method: 'POST',
        headers: { accept: 'application/json' },
        body: new URLSearchParams(sent),
        mode: 'same-origin',
        credentials: 'same-origin',
        cache: 'no-store',
        redirect: 'error',
        signal: stop.signal,
      });
      const text = await answer.text();
      // Anything else between here and the app answered in its place.
      if (!answer.headers.has('jadpo-page')) return null;
      return {
        status: answer.status,
        unsettled: answer.headers.has('jadpo-unsettled'),
        json: text ? JSON.parse(text) : undefined,
      };
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
    }
  }
  function refusal(message, more) {
    const error = Object.assign(new Error(message), more);
    refusals.add(error);
    return error;
  }
  async function make(sent, what) {
    const slow = setTimeout(() => say(words.sending, true), 1000);
    // Tried again, it is the same call, so the server does it once.
    const key = unsure.get(what) || fresh();
    unsure.set(what, key);
    const got = await tell({ ...sent, _key: key });
    clearTimeout(slow);
    if (said.textContent === words.sending) say('');
    if (!got) throw refusal(words.lost, { lost: true });
    if (!got.unsettled) unsure.delete(what);
    if (got.status < 400) return got.json;
    if (got.status === 401) leave(here()); // It asks them to sign in.
    const { code, message, details } = got.json?.error ?? {};
    throw refusal(message || words.lost, { code, details });
  }
  function component(name, begin) {
    start(name, (el) => {
      const given = JSON.parse(el.getAttribute('data-given'));
      const filled = (pieces) => (values = {}) => pieces.map((piece, at) => (at % 2 ? String(values[piece] ?? '') : piece)).join('');
      const texts = Object.entries(given.words).map(([word, text]) => [word, Array.isArray(text) ? filled(text) : text]);
      const call = given.calls.map((which) => [which, async (values = {}) => {
        const sent = { _call: which, _sent: JSON.stringify(values), ...(given.csrf && { _csrf: given.csrf }) };
        const before = pressing;
        const made = calls.then(() => before).then(() => make(sent, `${name} ${which} ${sent._sent}`));
        calling += 1;
        loading?.abort();
        calls = made.then(() => {}, () => {}).then(() => { calling -= 1; });
        return made;
      }]);
      return begin(el, {
        data: given.data,
        settings: Object.freeze(given.settings),
        words: Object.freeze(Object.fromEntries(texts)),
        call: Object.freeze(Object.fromEntries(call)),
      });
    });
  }
  // A refusal its script does nothing about is said, never passed over.
  addEventListener('unhandledrejection', ({ reason }) => {
    if (refusals.has(reason) && !left) say(reason.message, true);
  });

  for (const name of ['compositionstart', 'compositionupdate']) {
    document.addEventListener(name, () => { composed = Date.now() + 3000; });
  }
  document.addEventListener('compositionend', () => { composed = 0; });
  addEventListener('online', () => { if (stale) refresh(); });
  addEventListener('pagehide', () => {
    left = true;
    loading?.abort();
  });
  addEventListener('pageshow', (event) => {
    left = false;
    if (event.persisted) refresh();
  });

  keep(page());
  Object.defineProperty(window, 'jadpo', { value: Object.freeze({ start, refresh, component }) });
})();
