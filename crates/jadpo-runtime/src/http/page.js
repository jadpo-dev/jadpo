// The script of a page that has something for it to do (area 22, "Pages with
// a script"). It is sent as it is written here, and every page works without
// it. No value of the page's is ever read as HTML or a selector, and none but
// `data-live` as an address, which is always one of this site.
//
// - `data-start="name"`: work of the feature `name`, begun by the function it
//   gave `jadpo.start(name, begin)`. `begin(element)` may return what stops it,
//   or `{ stop, renew }`: `renew(theirs)` is then given the element a newer page
//   has in its place, so it stays and only what differs in it changes.
// - `data-press`: the forms in it are sent from the page, without leaving it.
// - `data-csrf`, on `main`: whose session drew it, as its forms send it back.
// - `data-keep`, on such a form: a press the connection loses is kept, and sent
//   once there is one again.
// - `data-now`, on such a form: what the press does is shown straight away. It is
//   in the `template` whose `data-then` is the button's value, drawn by the
//   server, and stays until the server has answered.
// - `jadpo.refresh()`: brings the page up to date.
// - `jadpo.component(name, begin)`: a component of the app's own, in an element
//   whose `data-given` says what it is given. Only its script calls this.
(() => {
  'use strict';
  const LIMIT = 20000; // How long an answer is waited for, in milliseconds.
  const { page: drawn, sent: opened } = document.currentScript.dataset; // What drew this page, and its first answer.
  const notice = document.querySelector('[data-notice]');
  const words = notice.dataset;
  const said = notice.querySelector('p');
  const load = notice.querySelector('button');
  const FIELDS = 'input:not([type=hidden]),select,textarea';
  const ticked = (field) => field.type === 'radio' || field.type === 'checkbox';

  const AROUND = ['.site', '.sidebar', '.foot']; // What every page has, outside `main`.

  const page = () => document.querySelector('main');
  const here = () => location.href.split('#')[0];
  // An answer called `closest` or `contains` hides its form's own.
  const up = (el, what) => Element.prototype.closest.call(el, what);
  const holds = (el, other) => Node.prototype.contains.call(el, other);
  const later = (error) => { setTimeout(() => { throw error; }); };

  // ---- What was done here, kept in case something goes wrong

  // It leaves the page only in a report of a fault of this script's or a
  // component's, or of an answer older than the one it had. What is typed is
  // never in it: each letter is an x there, and each digit a 1.
  // This page's id, when what it shows was drawn, a digest of what from, and how
  // often it is checked.
  let [seen, made, from, often] = (opened ?? '').split(' ');
  const began = Date.now();
  const steps = [];
  const secrets = []; // What was typed, so that no error's words repeat it.
  const faults = new Set();
  const unsent = [];
  let dropped = 0;
  let asks = 0;
  let shows = 0; // The ask that what it shows answered.
  let shown; // What it said as the server drew it.
  let writing; // The field being typed in.
  let wrote = 0;
  function note(...step) {
    if (!seen) return;
    writing = null;
    steps.push([Date.now() - began, ...step]);
    if (steps.length > 100) {
      steps.shift();
      dropped += 1;
    }
  }
  // An element by its place, from the body down.
  function place(el) {
    const at = [];
    for (let on = el; on.parentElement && on !== document.body; on = on.parentElement) at.unshift([...on.parentElement.children].indexOf(on));
    return `${at.join('/')} ${el.localName}`;
  }
  function mask(text) {
    if (/^\d{4}-\d\d-\d\d$/.test(text)) return Date.parse(text) > Date.now() ? '2999-11-11' : '1999-11-11';
    if (/^[0.]*$/.test(text)) return text;
    return text.slice(0, 1000).normalize('NFD').replace(/\p{Lu}/gu, 'X').replace(/(?!X)\p{L}/gu, 'x').replace(/\p{N}/gu, '1').normalize('NFC');
  }
  const secret = (word) => secrets.some((text) => text.toLowerCase().includes(word.toLowerCase()));
  // What a call sends: a word of the app's own stays, unless it was typed.
  function hidden(value) {
    if (Array.isArray(value)) return value.map(hidden);
    if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([name, held]) => [name, hidden(held)]));
    const text = String(value);
    if (typeof value === 'number') return secret(text) ? +mask(text) || 0 : value;
    return typeof value !== 'string' || (/^[a-z\d_-]{1,64}$/.test(text) && !secret(text)) ? value : mask(text);
  }
  function report(what, error, file, on) {
    // An error is this page's own when it began in a script the app serves.
    // An extension's is nobody's business here.
    const found = [...String(error?.stack).matchAll(/(?:^|[\s(@])([^\s()@]+):(\d+):(\d+)\)?$/gm)].map(([, ...at]) => at);
    const at = (found.length || !file ? found : [file]).slice(0, 20).map(([url, line, column]) => [url, +line, +column]);
    const ours = `${location.origin}/_jadpo/`;
    if (!seen || (error && !at[0]?.[0].startsWith(ours))) return;
    const which = [what, error?.name, at[0], on].join();
    if (faults.has(which) || faults.size > 4) return;
    faults.add(which);
    const sent = {
      what,
      page: seen,
      path: location.pathname,
      on,
      name: error?.name,
      message: error && String(error.message).slice(0, 500).replace(/[\p{L}\p{N}_$]+/gu, (word) => (secret(word) ? mask(word) : word)),
      at: at.filter(([url]) => url.startsWith(ours)).map(([url, ...rest]) => [new URL(url).pathname, ...rest]),
      zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
      language: navigator.language,
      screen: [screen.width, screen.height],
      window: [innerWidth, innerHeight],
      steps,
      dropped,
    };
    const text = JSON.stringify(sent);
    post(text.length < 20000 ? text : JSON.stringify({ ...sent, steps: [], dropped: dropped + steps.length }));
  }
  // What can't be sent now is once there is a connection again.
  const post = (text) => fetch('/_jadpo/report', { method: 'POST', body: text, keepalive: true }).catch(() => unsent.push(text));
  addEventListener('error', ({ error, filename, lineno, colno }) => {
    if (filename) report('script', error || { name: 'Error', message: '' }, [filename, lineno, colno]);
  });
  // One from the keyboard has no count, and a label's own press makes another:
  // what led to either is here already.
  let labelled;
  addEventListener('click', ({ target, detail }) => {
    if (detail && target !== labelled) note('click', place(target));
    const control = up(target, 'label')?.control;
    labelled = control !== target && control;
  }, true);
  for (const name of ['dragstart', 'drop']) addEventListener(name, ({ target }) => { if (target.localName) note(name, place(target)); }, true);
  addEventListener('keydown', ({ target, key }) => {
    if (target.localName && (/^(Enter|Escape|Tab|Arrow\w+|Home|End|Page\w+)$/.test(key) || (key === ' ' && !target.matches('input,textarea')))) note('key', place(target), key);
  }, true);
  addEventListener('input', ({ target }) => {
    wrote = Date.now();
    if (!seen || !target.matches?.(FIELDS) || ticked(target) || target.type === 'file') return;
    const { value } = target;
    if (writing === target) {
      steps.pop();
      secrets.pop();
    }
    const chosen = target.localName === 'select';
    secrets.push(chosen ? '' : value);
    note('typed', place(target), chosen ? value : mask(value), target.getAttribute('name') ?? '');
    writing = target;
  }, true);

  // ---- What it says, in the server's words

  let saying;
  let offered;
  function say(text, shown, address) {
    clearTimeout(saying);
    if (shown && text === said.textContent && address === offered) return;
    offered = address;
    // Nothing outside an open dialog can be seen or read out.
    const over = asking();
    if (notice.parentElement !== over) over.append(notice);
    notice.toggleAttribute('data-shown', !!shown);
    load.hidden = !address;
    // Emptied first, so the same words are announced again.
    said.textContent = '';
    if (text) saying = setTimeout(() => { said.textContent = text; }, 50);
  }
  load.addEventListener('click', () => go(offered));

  // ---- Dialogs

  // The server draws a dialog that asks again already open. Opened from here,
  // it also keeps the keyboard inside it, and the page behind it still.
  const asking = () => [...document.querySelectorAll('dialog[open]')].pop() || document.body;
  function askIn(dialog, again) {
    dialog.toggleAttribute('data-again', !!again); // It is there already, so it doesn't move.
    dialog.removeAttribute('open');
    dialog.showModal();
  }
  // A browser that knows nothing of `command` is told what it means.
  if (!('commandForElement' in HTMLButtonElement.prototype)) {
    document.addEventListener('click', (event) => {
      const button = event.target.closest?.('button[commandfor]');
      const dialog = button && document.getElementById(button.getAttribute('commandfor'));
      if (!dialog) return;
      if (button.getAttribute('command') === 'close') dialog.close();
      else if (!dialog.open) askIn(dialog);
    });
  }
  // Nor does every browser close one when what is around it is pressed.
  if (!('closedBy' in HTMLDialogElement.prototype)) {
    const around = ({ target, clientX: x, clientY: y }) => {
      if (target.localName !== 'dialog') return false;
      const { left, right, top, bottom } = target.getBoundingClientRect();
      return x < left || x > right || y < top || y > bottom;
    };
    let began = false; // Not one that was let go of there, having begun inside.
    document.addEventListener('pointerdown', (event) => { began = around(event); });
    document.addEventListener('click', (event) => { if (began && around(event)) event.target.close(); });
  }
  // The tab that is open stays so, however it is pressed. On a phone tabs fold.
  document.addEventListener('click', (event) => {
    const open = event.target.closest?.('.tabs > details[open] > summary');
    if (open && getComputedStyle(open).pointerEvents === 'none') event.preventDefault();
  });
  const menuButton = (menu) => [...document.querySelectorAll('button[popovertarget]')].find((el) => el.getAttribute('popovertarget') === menu.id);
  document.addEventListener('close', ({ target }) => {
    if (target.localName !== 'dialog') return;
    target.removeAttribute('data-again');
    if (holds(target, notice)) document.body.append(notice);
    // What opened it was drawn anew while it was open, or is in a menu that
    // closed.
    const at = document.activeElement;
    if (at !== document.body && at.checkVisibility()) return;
    const opener = [...document.querySelectorAll('button[commandfor]')].find((el) => el.getAttribute('commandfor') === target.id);
    const menu = opener && up(opener, '[popover]');
    (menu ? menuButton(menu) : opener)?.focus();
  }, true);

  let left = false;
  let going = 0; // Until when another page may be on its way.
  function go(address) {
    left = true;
    location.assign(address);
  }

  // ---- Features

  const features = new Map();
  const works = new Map();
  const served = new WeakMap(); // What has `data-given`, as the server drew it.
  function attempt(work, element) {
    try {
      return work(element);
    } catch (error) {
      later(error);
    }
  }
  function sweep() {
    for (const [el, work] of works) {
      if (el.isConnected) continue;
      works.delete(el);
      const stop = work?.stop ?? work;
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
    // A choice's id is its place in the list, and what it is may move.
    if (id) return ticked(el) ? ['#' + id.replace(/\d+$/, ''), el.name, el.value].join(' ') : '#' + id;
    const name = el.getAttribute('name');
    if (name) return [el.localName, name, ticked(el) || el.localName === 'button' ? el.value : ''].join(' ');
    if (el.localName === 'a') return 'a ' + el.getAttribute('href');
    if (el.localName === 'summary') return 'summary ' + el.textContent;
    if (el.localName === 'details') return 'details ' + el.querySelector('summary')?.textContent;
    return '';
  }
  // Two called the same are left out: what is typed never goes to another.
  // So is what is in `kept`, which stays where it is.
  function index(root, kept) {
    const found = new Map();
    for (const el of root.querySelectorAll(`[id],a,button,details,summary,${FIELDS}`)) {
      if (kept.some((one) => holds(one, el))) continue;
      const name = called(el);
      if (name) found.set(name, found.has(name) ? null : el);
    }
    return found;
  }
  function pairs(old, next, kept) {
    const [from, to] = [old, next].map((root, at) => index(root, kept.map((pair) => pair[at])));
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
  const keyOf = (form) => Element.prototype.querySelector.call(form, 'input[name="_key"]');
  // Which button it is: rows of a list have the same one, each for its row.
  const pressed = (button) => [button.name, button.value, ...[...Element.prototype.querySelectorAll.call(button.form, 'input[name^="_row."]')].map((row) => `${row.name}=${row.value}`)].join(' ');

  function focus(el, options) {
    if (!el) return false;
    el.focus(options);
    if (document.activeElement !== el && !el.hasAttribute('tabindex')) {
      el.setAttribute('tabindex', '-1');
      el.focus(options);
    }
    return document.activeElement === el;
  }

  // Each component drawn just as it was, and each that can show what is new:
  // its element stays, so whatever someone is doing in it isn't begun again.
  function same(old, next) {
    const [before, now] = [old, next].map((root) => [...root.querySelectorAll('[data-given]')]);
    const taken = new Set();
    return before.flatMap((mine) => {
      let theirs = now.find((el) => !taken.has(el) && el.outerHTML === served.get(mine));
      if (!theirs && works.get(mine)?.renew) {
        const [ours, newer] = [before, now].map((all) => all.filter((el) => el.dataset.start === mine.dataset.start));
        const el = ours.length === newer.length && newer[ours.indexOf(mine)];
        if (el && !taken.has(el) && el.dataset.given === mine.dataset.given) theirs = el;
      }
      taken.add(theirs);
      return theirs ? [[mine, theirs]] : [];
    });
  }
  function renewed(kept) {
    for (const [mine, theirs] of kept) {
      const html = theirs.outerHTML;
      if (html === served.get(mine)) continue;
      served.set(mine, html);
      attempt(works.get(mine).renew, theirs);
    }
  }

  // The first answer `next` asks for that the button just pressed, in `form`,
  // didn't: some of what a button asks for waits for an earlier answer.
  function added(form, next) {
    const of = (el) => el && Element.prototype.querySelector.call(el, 'button[name="_press"]');
    const button = of(form);
    const twin = button && [...next.querySelectorAll('button[name="_press"]')].find((el) => el.form && pressed(el) === pressed(button));
    const had = new Set([...form.elements].map((field) => field.name));
    return twin && fields(next).find((field) => field.form === twin.form && !had.has(field.name));
  }

  // A time is drawn in UTC, since only the browser knows where its reader is.
  // It is written as the server writes it, so only the hour and zone change.
  function local(root) {
    let format;
    for (const el of root.querySelectorAll('time[data-local]')) {
      try {
        format ??= new Intl.DateTimeFormat(document.documentElement.lang, {
          day: 'numeric', month: 'long', year: 'numeric', hour: 'numeric', minute: '2-digit', timeZoneName: 'short',
        });
        el.textContent = format.format(new Date(el.dateTime));
      } catch { /* It says it is in UTC. */ }
    }
  }

  // The photo that follows a choice shows what someone has chosen, or the
  // page's own while that is nothing or has no picture.
  function follow(root) {
    for (const el of root.querySelectorAll('[data-follows]')) {
      const chosen = [...root.querySelectorAll('input[type=radio]:checked')].find((field) => field.name === el.dataset.follows);
      const theirs = (chosen && up(chosen, '.choice')?.querySelector('img.photo')) || el.querySelector('template').content.querySelector('img');
      const mine = el.querySelector('img');
      if (mine && mine.dataset.file === theirs?.dataset.file) {
        mine.alt = theirs.alt;
        continue;
      }
      mine?.remove();
      if (theirs) el.prepend(theirs.cloneNode());
      up(el, '#photos')?.scrollTo(0, 0); // It is the first of several.
    }
  }

  // ---- What a press will do, shown before the server has answered

  let latest; // The page as the server last drew it, while a press may need it.
  const remember = (main) => { latest = main.querySelector('template[data-then]') && main.outerHTML; };
  // Puts what each press on its way will do in `next`, over what the server says
  // is so. Nothing in it can be pressed until the server has answered.
  function foretell(next) {
    for (const { which, now } of kept) {
      const button = now && [...next.querySelectorAll('button[name="_press"]')].find((el) => el.form && pressed(el) === which);
      for (let at = button; at && at !== next.parentNode; at = at.parentNode) {
        const then = [...at.children].find((el) => el.localName === 'template' && el.dataset.then === button.value);
        if (!then) continue;
        const drawn = then.content.cloneNode(true);
        for (const el of drawn.querySelectorAll('button[name="_press"]')) {
          el.setAttribute('aria-disabled', 'true');
          up(el, 'form').setAttribute('data-foretold', '');
        }
        local(drawn);
        if (at === next) {
          const h1 = next.querySelector('h1');
          while (h1.nextSibling) h1.nextSibling.remove();
          h1.replaceWith(drawn);
        } else {
          drawn.firstElementChild?.setAttribute('data-unsure', '');
          at.replaceWith(drawn);
        }
        break;
      }
    }
  }
  function redraw() {
    if (!latest) return;
    const next = new DOMParser().parseFromString(latest, 'text/html').querySelector('main');
    swap({ main: next, title: document.title, around: [], number: shows, drew: made, held: from });
  }

  // What every page has is replaced only when someone signs in or out. A link
  // that only counts more says so where it is.
  function surround(theirs, at) {
    const mine = document.querySelector(AROUND[at]);
    if (!mine || !theirs) return;
    const [old, next] = [mine, theirs].map((root) => [...root.querySelectorAll('a,button,summary,[name=_csrf]')]);
    if (old.length === next.length && old.every((el, n) => el.cloneNode().isEqualNode(next[n].cloneNode()))) {
      old.forEach((el, n) => { if (el.textContent !== next[n].textContent) el.textContent = next[n].textContent; });
      return;
    }
    const on = old.indexOf(document.activeElement);
    if (mine.querySelector('.opens')?.open) theirs.querySelector('.opens')?.setAttribute('open', '');
    mine.replaceWith(theirs);
    if (on >= 0) next[Math.min(on, next.length - 1)]?.focus({ preventScroll: true });
  }

  // What is open behind a button closes on Escape, which leaves whoever was in
  // it on the button, and on a press anywhere else.
  const shut = (keep) => document.querySelectorAll('.opens[open]').forEach((el) => { if (!keep?.(el)) el.open = false; });
  document.addEventListener('click', (event) => shut((el) => el.contains(event.target)));
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    const on = document.activeElement?.closest('.opens[open]');
    shut();
    on?.querySelector('summary').focus();
  });

  // What the row someone was on is called or, once that is gone, the row that has
  // its place. Never a button: it may be another row's.
  function row(active, rows, next) {
    const on = active.id || active.getAttribute('aria-describedby')?.split(' ').pop();
    const at = rows.indexOf(on);
    const named = [...next.querySelectorAll('[id^="row-"]')];
    return at < 0 ? null : named.find((el) => el.id === on) || named[Math.min(at, named.length - 1)];
  }

  // `form` is the one just sent, when that is what brought `next`.
  function swap({ main: next, title, around, number, drew, held, several }, form) {
    // One made before what is here. Two servers' clocks may be a little apart.
    if (number < shows || drew < made - 2000) report('order');
    [shows, made, from, shown] = [number, drew, held, next.textContent];
    remember(next);
    foretell(next);
    const old = page();
    const was = look(old);
    const saved = seen && form && !next.querySelector('.refused') ? fields(old).filter((field) => field.form === form && !ticked(field) && field.name && field.value) : [];
    const [heading, newer] = [old, next].map((root) => root.querySelector('h1')?.textContent);
    const text = old.textContent;
    const kept = same(old, next);
    const pair = pairs(old, next, kept);
    renewed(kept);
    const active = document.activeElement;
    const inside = old.contains(active);
    const mine = form && (!inside || holds(form, active));
    const rows = inside && [...old.querySelectorAll('[id^="row-"]')].map((el) => el.id);
    const caret = inside && active.selectionStart != null
      && [active.selectionStart, active.selectionEnd, active.selectionDirection];
    const selection = marked(old);
    const [left, top] = [scrollX, scrollY];
    // A row's button is found by the row it is for, wherever that is now.
    const again = (el) => el.name === '_press' && el.form && [...next.querySelectorAll('button[name="_press"]')].find((held) => held.form && pressed(held) === pressed(el));
    // Something added to a basket has a count in its place, and something taken
    // out can be added again.
    const moved = (el) => {
      const [, does, id] = (el.name === '_go' && el.form && el.value.match(/^(add|remove):(.+)$/)) || [];
      const button = id && Element.prototype.querySelector.call(el.form, 'button[name="_press"]');
      const form = button && again(button)?.form;
      return form && [...Element.prototype.querySelectorAll.call(form, 'input,button')].find((held) => (does === 'add' ? held.name === id : held.value === `add:${id}`));
    };
    const holding = (el) => kept.some(([mine]) => holds(mine, el));

    for (const field of fields(old)) {
      const twin = changed(field) && pair(field);
      if (twin) fill(twin, field);
    }
    // A size is another record in each colour, so it stays by its name.
    const says = (field) => up(field, '.choice')?.querySelector('label')?.firstChild?.textContent.trim();
    for (const field of picking ? fields(old) : []) {
      if (field.type !== 'radio' || !field.checked || pair(field)) continue;
      const twin = fields(next).filter((el) => el.name === field.name && !el.disabled && says(el) === says(field));
      if (twin.length === 1) twin[0].checked = true;
    }
    for (const list of old.querySelectorAll('details')) {
      const twin = pair(list);
      if (twin) twin.open = list.open;
    }
    const asked = form ? [] : [...old.querySelectorAll('dialog[open]')].map(pair).filter(Boolean);
    const opened = form ? [] : [...old.querySelectorAll('[popover]')].filter((el) => el.matches(':popover-open')).map(pair).filter(Boolean);
    const scrolled = [...old.querySelectorAll(`[id],${FIELDS}`)]
      .filter((el) => el.scrollTop || el.scrollLeft)
      .concat(kept.flatMap(([mine]) => [...mine.querySelectorAll('*')].filter((el) => el.scrollTop || el.scrollLeft)))
      .map((el) => [holding(el) ? el : pair(el), el.scrollLeft, el.scrollTop]);
    for (const button of next.querySelectorAll('button')) {
      const key = button.form && owed.has(pressed(button)) && keyOf(button.form);
      if (key) key.value = owed.get(pressed(button));
    }
    // What the last press did is said for as long as it would have been.
    const did = !form && old.querySelector(':scope>.done');
    if (did && !next.querySelector(':scope>.done') && did.getAnimations().some((shown) => shown.playState !== 'finished')) next.prepend(did);
    // Why the last press was refused stays until the next one. Of several sent
    // one after another, each that was refused says why.
    const told = !form && heading === newer ? [...old.querySelectorAll('.refused')].filter((el) => !over.has(el)).reverse() : [];
    const anew = next.querySelector('.refused');
    for (const refused of told) {
      if (anew && (!several || anew.textContent === refused.textContent)) continue;
      for (const wrong of old.querySelectorAll('.field .wrong')) {
        const field = up(wrong, '.field');
        const control = field.querySelector(FIELDS);
        const twin = control && pair(control);
        if (twin) up(twin, '.field')?.replaceWith(field);
      }
      refused.removeAttribute('role'); // It has been announced.
      const dialog = up(refused, 'dialog');
      if (anew) anew.after(refused);
      else ((dialog && pair(dialog)) || next).prepend(refused);
    }

    follow(next);
    // A picture already here isn't loaded again: only its link is new.
    const pictures = [...old.querySelectorAll('img[data-file]')].filter((img) => !holding(img));
    for (const img of next.querySelectorAll('img[data-file]')) {
      const at = pictures.findIndex((mine) => mine.dataset.file === img.dataset.file && mine.naturalWidth);
      if (at < 0) continue;
      const [mine] = pictures.splice(at, 1);
      mine.alt = img.alt;
      img.replaceWith(mine);
    }
    for (const [mine, theirs] of kept) theirs.replaceWith(mine);
    if (holds(old, notice)) document.body.append(notice);
    // Nothing arrives twice: it was here already.
    document.documentElement.dataset.still = '';
    old.replaceWith(next);
    for (const menu of opened) menu.showPopover({ source: menuButton(menu) });
    for (const dialog of new Set([...asked, ...next.querySelectorAll('dialog[open]')])) askIn(dialog, true);
    document.title = title;
    around.forEach(surround);
    if (form) keep(next);
    for (const [el, x, y] of scrolled) if (el) [el.scrollLeft, el.scrollTop] = [x, y];
    scrollTo({ left, top, behavior: 'instant' });

    const h1 = next.querySelector('h1');
    const why = mine && next.querySelector('.refused');
    const more = mine && !why && added(form, next);
    if (why) {
      focus(next.querySelector(':is(input,select,textarea)[aria-invalid=true],[aria-invalid=true] input:enabled') || why);
    } else if (mine && heading !== newer) {
      focus(h1);
    } else if (more) {
      focus(more);
    } else if (inside) {
      // Where it was, or as near to that as there still is.
      const quiet = { preventScroll: true };
      let near = active;
      while (near && !focus(next.contains(near) ? near : pair(near) || again(near) || moved(near), quiet)) near = near.parentElement;
      if (!near) focus(row(active, rows, next) || h1, quiet);
      else if (near === active && caret) document.activeElement.setSelectionRange(...caret);
    }
    if (selection) mark(next, selection);

    const news = next.textContent !== text && !why && !(mine && heading !== newer);
    const done = form && next.querySelector(':scope>.done');
    if (done) done.removeAttribute('role'); // It is said here.
    say(done ? done.textContent : news && (heading === newer ? words.updated : newer));
    // On the machine it is developed on, its name starts without `__Host-`.
    if (done) for (const start of ['__Host-', '']) document.cookie = `${start}jadpo_done=; Path=/; Max-Age=0; Secure; SameSite=Lax`;
    waiting();
    sweep();
    if (seen) check(was, saved.map((field) => [field.name, field.value]));
  }

  // ---- Whether it is right, though nothing failed

  // Each component as the server drew it, and what it said then.
  const look = (root) => [...root.querySelectorAll('[data-given]')].map((el) => [el, el.dataset.start, served.get(el)]);
  const plain = (html) => new DOMParser().parseFromString(html, 'text/html').body.textContent;
  let turn = 0;
  let heard = 0; // How often it was told that something changed.
  let hears = false;
  let checked = 0;
  async function check(was, saved) {
    const mine = turn += 1;
    const [at, before] = [Date.now(), heard];
    const wait = (ms) => new Promise((done) => { setTimeout(done, ms); });
    // Nothing has happened to it since, and nobody is in the middle of anything.
    const still = () => mine === turn && wrote < at && before === heard && !(left || next || pressing || calling || document.hidden || busy());
    await wait(500);
    if (!still()) return;
    // A component that says what it did before, though it was drawn anew.
    look(page()).forEach(([el, name, html], nth) => {
      const [, then, drew] = was[nth] ?? [];
      if (then !== name || !drew || !html || el.textContent !== plain(drew) || plain(drew) === plain(html)) return;
      report('old', null, null, [place(el), name]);
    });
    // A box that has lost what was saved from it.
    const lost = (root) => saved.forEach(([name, value]) => {
      const [[box, two], [theirs, more]] = [page(), root].map((held) => fields(held).filter((field) => field.name === name));
      if (box && theirs && !two && !more && first(theirs) === value && now(box) !== value) report('lost', null, null, [place(box), name]);
    });
    lost(page());
    // What it was sent may itself be old, which only another copy can say.
    // `often` is over 1 where a report is done again, with nothing to hear.
    if (Math.random() >= often || (often < 1 && Date.now() - checked < 60000)) return;
    checked = Date.now();
    const copy = async () => {
      const got = await ask(new AbortController(), null, here(), true);
      return still() && got && !got.moved && !got.refused && got.by === drawn && got.main ? got : null;
    };
    const one = await copy();
    if (!one) return;
    lost(one.main);
    // Another person may have changed it. A page that hears of that is updated
    // by now; one that doesn't can't tell.
    if (one.held === from || !(hears || often > 1)) return;
    await wait(3000);
    const two = still() && await copy();
    if (two && two.held === one.held && two.main.textContent !== shown) report('stale');
  }

  // ---- Asking the server

  // Which open page asks, so what it is sent can be found if it goes wrong.
  const known = () => seen && { 'jadpo-seen': seen };
  function arrived(number, answer) {
    const [id, ...drew] = (answer.headers.get('jadpo-sent') ?? '').split(' ');
    note('got', number, id);
    return drew;
  }

  async function ask(stop, sent, to = here(), checks) {
    const timer = setTimeout(() => stop.abort(), LIMIT);
    const number = asks += 1;
    note('ask', number, sent ? 'press' : checks ? 'check' : 'refresh', sent?.body.get('_press'));
    try {
      const answer = await fetch(to, {
        headers: { accept: 'text/html', ...known(), ...(checks && { 'jadpo-check': '1' }) },
        mode: 'same-origin', // Another site's answer is never read.
        credentials: 'same-origin',
        cache: 'no-store',
        signal: stop.signal,
        ...sent,
      });
      const html = await answer.text();
      const [drew, held] = arrived(number, answer);
      const address = answer.url.split('#')[0];
      const by = answer.headers.get('jadpo-page');
      // Nothing in it runs or loads until it is part of this page.
      const next = by && new DOMParser().parseFromString(html, 'text/html');
      if (next) local(next);
      return {
        address,
        by,
        number,
        drew,
        held,
        moved: address !== to,
        refused: answer.status >= 400,
        failed: answer.status >= 500,
        unsettled: answer.headers.has('jadpo-unsettled'),
        main: next && next.querySelector('main'),
        title: next && next.title,
        around: next && AROUND.map((what) => next.querySelector(what)),
      };
    } catch {
      note('lost', number);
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
  const listed = '[role=combobox][aria-expanded=true]'; // A long list being searched.
  const busy = () => Date.now() < composed || !!document.activeElement?.matches(open ? `${open},${listed}` : listed);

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
      if (stale) {
        // Safari ends every request once another page has been asked for.
        if (!waiting() && !(!got && Date.now() < going)) say(words.stale, true);
      }
      else if (got.moved || got.by !== drawn || !got.main) leave(got.address);
      else {
        const kept = same(page(), got.main);
        const pair = pairs(page(), got.main, kept);
        const lost = fields(page()).filter((field) => !kept.some(([mine]) => holds(mine, field))).some((field) => halfway(field) || (changed(field) && !pair(field) && !(picking && ticked(field))));
        if (!lost) {
          swap(got);
          flush(); // There is a connection.
          return true;
        }
        say(words.changed, true, here());
      }
      return false;
    }
  }

  // What someone chooses where the page starts with a choice is in its address,
  // which the server draws what depends on it for.
  let picking = 0;
  function choose(field) {
    const form = up(field, '[data-opens]');
    if (!form || !field.value || field.name !== Element.prototype.getAttribute.call(form, 'data-opens')) return;
    const address = new URL(location);
    address.searchParams.set(field.name, field.value);
    history.replaceState(history.state, '', address);
    picking += 1;
    refresh().finally(() => { picking -= 1; });
  }

  // ---- Rows that slide

  // The arrows of each row, while it has more than fits, and only the ways it
  // can still go.
  function arrows() {
    for (const held of document.querySelectorAll('.across > .arrows')) {
      const row = held.previousElementSibling;
      const more = row.scrollWidth - row.clientWidth;
      held.hidden = more < 2;
      const at = Math.abs(row.scrollLeft);
      held.firstChild.disabled = at < 2;
      held.lastChild.disabled = at > more - 2;
    }
  }
  function slide(button) {
    const row = button.parentElement.previousElementSibling;
    const way = getComputedStyle(row).direction === 'rtl' ? -button.value : +button.value;
    const still = matchMedia('(prefers-reduced-motion:reduce)').matches;
    row.scrollBy({ left: way * row.clientWidth * 0.9, behavior: still ? 'instant' : 'smooth' });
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

  // ---- Presses kept until there is a connection

  // Each has the key it was first pressed with, so whichever try arrives, and
  // however many do, it is done once. They outlive the page being loaded again,
  // and are the tab's own.
  const KEPT = 'jadpo-kept ';
  const HELD = KEPT + location.pathname;
  // The server remembers their keys for 8 days: later, the same press might be
  // done again. With nobody signed in, nothing tells one person at this device
  // from the next, so they are let go of sooner.
  const recent = ({ at }) => Date.now() - at < (page().dataset.csrf ? 604800000 : 72000000);
  // Pressed in the session that is here now, which nobody else shares.
  const ours = ({ body: sent }) => (new URLSearchParams(sent).get('_csrf') ?? '') === (page().dataset.csrf ?? '');
  const knows = () => 'press' in page().dataset;
  function read(key) {
    try {
      return JSON.parse(sessionStorage.getItem(key)) || [];
    } catch { return []; }
  }
  function write(key, presses) {
    try {
      if (presses.length) sessionStorage.setItem(key, JSON.stringify(presses));
      else sessionStorage.removeItem(key);
    } catch { /* They are kept until the page is left. */ }
  }
  let kept = read(HELD).map((press) => ({ ...press, keep: true }));
  const over = new WeakSet(); // Each refusal said before the last press.
  const store = () => write(HELD, kept.filter(({ keep }) => keep));
  // Lets go of every press that is too old, or of another session, whichever
  // page it was made on.
  function tidy() {
    if (!knows()) return;
    const still = (press) => recent(press) && ours(press);
    let keys = [];
    try {
      keys = Object.keys(sessionStorage).filter((key) => key.startsWith(KEPT) && key !== HELD);
    } catch { /* This browser keeps nothing. */ }
    for (const key of keys) write(key, read(key).filter(still));
    if (kept.every(still)) return;
    kept = kept.filter(still);
    store();
    say(words.lost, true);
  }
  // What was typed for them isn't left behind for whoever uses this device next.
  document.addEventListener('submit', ({ submitter }) => {
    if (!submitter?.value.endsWith('.sign_out')) return;
    try {
      Object.keys(sessionStorage).filter((key) => key.startsWith(KEPT)).forEach((key) => sessionStorage.removeItem(key));
    } catch { /* This browser keeps nothing. */ }
    setTimeout(() => { if (!left) store(); }, LIMIT); // They stayed after all.
  });
  // Says that some wait, and on which buttons.
  function waiting() {
    tidy();
    for (const form of page().querySelectorAll('form[data-keep]')) {
      const button = Element.prototype.querySelector.call(form, 'button[name="_press"]');
      const held = !!button && kept.some(({ which }) => which === pressed(button));
      if (held === form.hasAttribute('data-kept')) continue;
      form.toggleAttribute('data-kept', held);
      if (held) button.setAttribute('aria-disabled', 'true');
      else button.removeAttribute('aria-disabled');
    }
    if (kept.some(({ now, late }) => !now || late) && !flushing) say(words.waiting, true);
    return kept.length > 0;
  }
  function hold(form, button) {
    const which = pressed(button);
    const [keep, ahead] = ['data-keep', 'data-now'].map((name) => form.hasAttribute(name));
    if (!kept.some((held) => held.which === which)) {
      if (!kept.length) page().querySelectorAll('.refused').forEach((el) => over.add(el));
      kept.push({ which, to: here(), at: Date.now(), body: String(body(form, button)), tries: 0, keep, now: ahead, says: button.textContent });
      for (const field of fields(form)) base.set(field, now(field));
      store();
      if (ahead) redraw();
    }
    waiting();
    flush();
  }
  let flushing = false;
  let again;
  let pause = 1000;
  async function flush() {
    if (flushing || left || !kept.length) return;
    flushing = true;
    clearTimeout(again);
    let over = true;
    try {
      while (over && kept.length && !left) {
        const [{ now: ahead }, had] = [kept[0], kept.length];
        tidy();
        if (ahead && kept.length < had) redraw();
        if (!kept.length) waiting();
        else if (!knows()) over = false;
        else if (pressing) await pressing;
        else {
          const [press] = kept;
          // After whatever a component was doing, as any press is.
          pressing = (calling ? calls.then(() => deliver(press)) : deliver(press)).catch((error) => { later(error); return false; });
          over = await pressing;
          pressing = null;
        }
      }
    } finally {
      flushing = false;
      store();
    }
    if (over) pause = 1000;
    else if (!left) {
      waiting();
      again = setTimeout(flush, pause);
      pause = Math.min(60000, pause * 2);
    }
  }
  // Whether it is known what became of it.
  async function deliver(press) {
    const slow = setTimeout(() => say(words.sending, true), 1000);
    // One whose result is here already is sent even if its page is left.
    const got = await ask(new AbortController(), { method: 'POST', body: new URLSearchParams(press.body), keepalive: !!press.now }, press.to);
    clearTimeout(slow);
    if (left) return false;
    const settled = got && (got.moved || !(got.unsettled || (got.refused && !got.main)));
    if (!settled) {
      press.late = true;
      press.tries += 1;
      if (press.keep ? !got || press.tries < 5 : got && press.tries < 5) return false;
    }
    if (!got) {
      // It isn't one to send later, so what was shown is taken back. Pressed
      // again, it is the same press.
      owed.set(press.which, new URLSearchParams(press.body).get('_key'));
      kept.shift();
      stale = true;
      redraw();
      say(words.lost, true);
      return true;
    }
    const why = press.now && got.main?.querySelector('.refused');
    if (why) {
      // The row it was on is as it was, so it says what didn't happen.
      const what = document.createElement('b');
      what.textContent = press.says;
      why.prepend(what, document.createElement('br'));
    }
    kept.shift();
    store();
    if (got.moved || !got.main) say(words.lost, true, got.address);
    else if (got.by !== drawn) leave(got.address);
    else if (press.to === here()) {
      swap({ ...got, several: press.now });
      keep(page());
    }
    waiting();
    return true;
  }

  document.addEventListener('submit', (event) => {
    const { target: form, submitter: button } = event;
    // Any other form is the browser's to send. So is one of several steps, whose
    // Back button goes from step to step, and one that ends at another site,
    // whose answer this could never read.
    if (event.defaultPrevented || !up(form, '[data-press]') || form.hasAttribute('data-leaves')
      || form.getAttribute('method')?.toLowerCase() !== 'post'
      || ['action', 'enctype', 'target'].some((name) => form.hasAttribute(name) || button?.hasAttribute('form' + name))
      || Element.prototype.querySelector.call(form, '[name="_step"]')) return;
    event.preventDefault();
    if (form.hasAttribute('data-foretold')) {
      say(words.sending, true);
      return;
    }
    if (button && (form.hasAttribute('data-keep') || form.hasAttribute('data-now'))) {
      hold(form, button);
      return;
    }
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
    const number = asks += 1;
    note('ask', number, 'call', sent._call, hidden(JSON.parse(sent._sent)));
    try {
      const answer = await fetch(here(), {
        method: 'POST',
        headers: { accept: 'application/json', ...known() },
        body: new URLSearchParams(sent),
        mode: 'same-origin',
        credentials: 'same-origin',
        cache: 'no-store',
        redirect: 'error',
        signal: stop.signal,
      });
      const text = await answer.text();
      arrived(number, answer);
      // Anything else between here and the app answered in its place.
      if (!answer.headers.has('jadpo-page')) return null;
      return {
        status: answer.status,
        unsettled: answer.headers.has('jadpo-unsettled'),
        json: text ? JSON.parse(text) : undefined,
      };
    } catch {
      note('lost', number);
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
  function component(name, work) {
    const begin = (...given) => {
      const stop = work(...given);
      return typeof stop === 'function' ? stop : undefined;
    };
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
      const more = {
        data: given.data,
        settings: Object.freeze(given.settings),
        words: Object.freeze(Object.fromEntries(texts)),
        call: Object.freeze(Object.fromEntries(call)),
      };
      if (!el.hasAttribute('data-asks')) return begin(el, more);
      // It stands in for the choices beside it, which hold the answer. They
      // are looked for each time, since a newer page has its own.
      const choices = () => [...el.parentElement.querySelectorAll(':scope > .choices input')];
      more.answer = (id) => {
        if (id === undefined) return choices().find((choice) => choice.checked)?.value ?? '';
        const choice = choices().find((held) => held.value === String(id) && !held.disabled);
        if (choice) choice.checked = true;
        return Boolean(choice);
      };
      // None of its buttons is the form's.
      el.addEventListener('click', (event) => {
        if (event.target.closest?.('button')?.type === 'submit') event.preventDefault();
      });
      el.hidden = false;
      try {
        return begin(el, more);
      } catch (error) {
        el.hidden = true;
        throw error;
      }
    });
  }
  // A refusal its script does nothing about is said, never passed over.
  addEventListener('unhandledrejection', ({ reason }) => {
    if (!refusals.has(reason)) report('script', reason instanceof Error ? reason : {});
    else if (!left) say(reason.message, true);
  });

  for (const name of ['compositionstart', 'compositionupdate']) {
    document.addEventListener(name, () => { composed = Date.now() + 3000; });
  }
  document.addEventListener('compositionend', () => { composed = 0; });
  addEventListener('online', () => {
    unsent.splice(0).forEach(post);
    if (kept.length) flush();
    else if (stale) refresh();
  });
  addEventListener('beforeunload', (event) => {
    going = Date.now() + LIMIT;
    // One that is on its way, with its result shown, arrives all the same.
    if (kept.some(({ now, late }, at) => at || late || !now) && !left) event.preventDefault();
  });
  addEventListener('pagehide', () => {
    left = true;
    loading?.abort();
  });
  addEventListener('pageshow', (event) => {
    [left, going] = [false, 0];
    follow(page()); // A browser may have ticked what was chosen before.
    if (event.persisted) refresh();
  });

  // ---- Pages that update by themselves

  // `data-live`, on `main`, is the address of a socket of this site. Every
  // message on it only says that something changed: what it holds is never
  // read, and the page is asked for again as whoever is looking at it.
  const sockets = new Map();
  function listen(address) {
    let socket;
    let ping;
    let again;
    let due;
    let tries = 0;
    let last = 0;
    let missed = false;
    const tell = () => {
      heard += 1;
      // Nobody is looking, so it waits until somebody is.
      if (document.hidden) missed = true;
      else due ??= setTimeout(() => {
        [due, last, missed] = [undefined, Date.now(), false];
        refresh();
      }, Math.max(0, last + 1000 - Date.now()));
    };
    const seen = () => { if (missed && !document.hidden) tell(); };
    const open = () => {
      clearTimeout(again);
      socket = new WebSocket(location.origin.replace(/^http/, 'ws') + address);
      socket.onopen = () => {
        tries = 0;
        hears = true;
        ping = setInterval(() => socket.send('{"type":"ping"}'), 30000);
        tell(); // Something may have changed before it was listening.
      };
      socket.onmessage = ({ data }) => { if (data !== '{"type":"pong"}') tell(); };
      socket.onclose = ({ code }) => {
        clearInterval(ping);
        socket = undefined;
        hears = false;
        // They may no longer hear it, so the page says what is so now.
        if (code === 1008) tell();
        else if (!left) again = setTimeout(open, Math.min(60000, 1000 * 2 ** tries++) * (0.5 + Math.random() / 2));
      };
    };
    const back = () => { if (!socket) open(); };
    document.addEventListener('visibilitychange', seen);
    // On a connection that is back, or a page that is shown again.
    for (const name of ['online', 'pageshow']) addEventListener(name, back);
    open();
    return () => {
      for (const timer of [again, due]) clearTimeout(timer);
      clearInterval(ping);
      document.removeEventListener('visibilitychange', seen);
      for (const name of ['online', 'pageshow']) removeEventListener(name, back);
      if (!socket) return;
      socket.onopen = socket.onmessage = socket.onclose = null;
      socket.close();
    };
  }
  start('live', (el) => {
    const address = el.dataset.live;
    if (!sockets.has(address)) sockets.set(address, listen(address));
    // A newer page has a `main` of its own, begun just after this one stops.
    return () => {
      setTimeout(() => {
        if (page().dataset.live === address) return;
        sockets.get(address)?.();
        sockets.delete(address);
      });
    };
  });

  document.addEventListener('change', ({ target }) => {
    follow(page());
    if (target.matches?.(FIELDS)) choose(target);
  });
  document.addEventListener('click', ({ target }) => {
    if (target.matches?.('.arrows > button')) slide(target);
  });
  document.addEventListener('scroll', ({ target }) => {
    if (target.matches?.('.across > ul')) arrows();
  }, true);
  addEventListener('resize', arrows);
  addEventListener('load', arrows);
  arrows();
  keep(page());
  for (const dialog of page().querySelectorAll('dialog[open]')) askIn(dialog, true);
  follow(page());
  local(page());
  remember(page());
  tidy();
  if (kept.some(({ now }) => now)) redraw();
  waiting();
  flush();
  Object.defineProperty(window, 'jadpo', { value: Object.freeze({ start, refresh, component }) });
})();
