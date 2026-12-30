// The script of a page with an answer that is easier to give with one (area
// 22, "What each answer is asked with"). It is sent as it is written here,
// and every answer can be given without it: the browser's own control is on
// the page already, and keeps the answer. What it adds to one is drawn from
// attributes, so the page's words stay as the server wrote them.
(() => {
  'use strict';
  const numbers = new Intl.NumberFormat(document.documentElement.lang || undefined);

  function make(tag, attributes) {
    const el = document.createElement(tag);
    for (const [name, value] of Object.entries(attributes)) el.setAttribute(name, value);
    return el;
  }

  // Each returns what draws it again, once the browser fills in the page
  // someone comes back to.

  // ---- How many characters are left

  function counted(box) {
    const most = document.getElementById(`${box.id}-most`);
    const says = make('p', { role: 'status', class: 'first' });
    most.after(says);
    let pause;
    const words = () => {
      // Counted as the server does, which a character of two halves is one of.
      const left = most.dataset.count - [...box.value.trim()].length;
      most.toggleAttribute('data-over', left < 0);
      return most.dataset.says.replace('{count}', numbers.format(left));
    };
    const draw = () => { most.dataset.now = words(); };
    box.addEventListener('input', () => {
      draw();
      clearTimeout(pause);
      pause = setTimeout(() => { says.textContent = words(); }, 1000);
    });
    box.addEventListener('blur', () => {
      clearTimeout(pause);
      says.textContent = '';
    });
    draw();
    return draw;
  }

  // ---- A number to step up and down

  function stepped(field) {
    const [min, max] = [Number(field.dataset.min), Number(field.dataset.max)];
    const now = () => (/^\s*-?\d+\s*$/.test(field.value) ? Number(field.value) : null);
    // What the arrow keys do, so nobody needs the buttons to be read out.
    field.setAttribute('role', 'spinbutton');
    field.setAttribute('aria-valuemin', min);
    field.setAttribute('aria-valuemax', max);
    const buttons = [-1, 1].map((by) => {
      const button = make('button', { type: 'button', class: by < 0 ? 'minus' : 'plus', tabindex: '-1', 'aria-hidden': 'true' });
      button.addEventListener('click', () => step(by));
      return button;
    });
    const draw = () => {
      const at = now();
      if (at === null) field.removeAttribute('aria-valuenow');
      else field.setAttribute('aria-valuenow', at);
      buttons[0].disabled = at !== null && at <= min;
      buttons[1].disabled = at !== null && at >= max;
    };
    function step(by) {
      const at = now();
      field.value = at === null ? min : Math.min(max, Math.max(min, at + by));
      field.dispatchEvent(new Event('input', { bubbles: true }));
    }
    field.addEventListener('input', draw);
    field.addEventListener('keydown', (event) => {
      const by = { ArrowUp: 1, ArrowDown: -1 }[event.key];
      if (!by) return;
      event.preventDefault();
      step(by);
    });
    field.before(buttons[0]);
    field.after(buttons[1]);
    draw();
    return draw;
  }

  // ---- A slider, and the two ends of a range

  function slid(field) {
    const label = field.labels[0];
    const pair = field.closest('.range')?.querySelectorAll('input[type=range]') ?? [field];
    const [low, high] = pair;
    // How far along the track is within the answer.
    const along = (end) => `${((end.value - end.min) / (end.max - end.min)) * 100}%`;
    const draw = () => {
      pair[0].style.setProperty('--low', high ? along(low) : '0%');
      pair[0].style.setProperty('--high', along(high ?? field));
      label.dataset.now = numbers.format(field.valueAsNumber);
      // Both at the most, only the low one has anywhere to go.
      if (high) low.classList.toggle('over', low.valueAsNumber > (Number(low.min) + Number(low.max)) / 2);
    };
    field.addEventListener('input', () => {
      if (high && field === low) low.value = Math.min(low.valueAsNumber, high.valueAsNumber);
      if (field === high) high.value = Math.max(low.valueAsNumber, high.valueAsNumber);
      draw();
    });
    draw();
    return draw;
  }

  // ---- A code in boxes

  // A space it was copied with has no box.
  function boxed(field) {
    const draw = () => { if (/\s/.test(field.value)) field.value = field.value.replace(/\s/g, ''); };
    field.addEventListener('input', draw);
    draw();
    return draw;
  }

  // ---- A file

  // One that is too large is said to be before it is sent, not after.
  function chosen(field) {
    const says = make('p', { role: 'status', class: 'wrong', hidden: '' });
    field.before(says);
    const draw = () => {
      const over = [...field.files].some((file) => file.size > Number(field.dataset.most));
      if (over) field.value = '';
      says.textContent = over ? field.dataset.over : '';
      says.hidden = !over;
    };
    field.addEventListener('change', draw);
    draw();
    return draw;
  }

  // A file takes a while to send: the button says it is going, and a second
  // press of it sends nothing.
  const sending = new Set();
  addEventListener('submit', (event) => {
    const { target: form, submitter: button } = event;
    if (event.defaultPrevented || ![...form.querySelectorAll('input[type=file]')].some((field) => field.files.length)) return;
    if (form.hasAttribute('aria-busy')) {
      event.preventDefault();
      return;
    }
    for (const el of [form, button]) {
      if (!el) continue;
      el.setAttribute('aria-busy', 'true');
      sending.add(el);
    }
  });
  addEventListener('pageshow', () => {
    for (const el of sending) el.removeAttribute('aria-busy');
    sending.clear();
  });

  // ---- A long list to search

  // Without its accents and capitals, so either finds the other.
  const plain = (text) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().trim();

  function searched(select) {
    const id = `${select.id}-search`;
    const field = make('input', { type: 'text', id, role: 'combobox', autocomplete: 'off', autocapitalize: 'none', spellcheck: 'false', 'aria-autocomplete': 'list', 'aria-expanded': 'false', 'aria-controls': `${id}-list` });
    for (const name of ['aria-describedby', 'aria-invalid']) {
      if (select.hasAttribute(name)) field.setAttribute(name, select.getAttribute(name));
    }
    const list = make('ul', { id: `${id}-list`, role: 'listbox', hidden: '' });
    const none = make('p', { role: 'status', class: 'none', hidden: '' });
    const [first, ...choices] = select.options;
    const label = select.labels[0];
    list.setAttribute('aria-label', label.textContent);
    field.placeholder = first.text;
    let at = -1; // Which of those shown the arrow keys are on.

    // The answer stays in the browser's own list, which is what is sent.
    const draw = () => {
      field.value = select.value ? select.selectedOptions[0].text : '';
      field.defaultValue = field.value;
    };
    const mark = (to) => {
      list.children[at]?.classList.remove('at');
      at = to;
      const item = list.children[at];
      item?.classList.add('at');
      item?.scrollIntoView({ block: 'nearest' });
      if (item) field.setAttribute('aria-activedescendant', item.id);
      else field.removeAttribute('aria-activedescendant');
    };
    const close = () => {
      mark(-1);
      list.hidden = none.hidden = true;
      list.textContent = none.textContent = '';
      field.setAttribute('aria-expanded', 'false');
    };
    const pick = (choice) => {
      const changed = select.value !== choice.value;
      select.value = choice.value;
      draw();
      close();
      if (changed) select.dispatchEvent(new Event('change', { bubbles: true }));
    };
    const open = (typed) => {
      const words = plain(typed).split(/\s+/);
      const found = choices.filter((choice) => words.every((word) => plain(choice.text).includes(word)));
      mark(-1);
      list.replaceChildren(...found.map((choice, place) => {
        const item = make('li', { id: `${id}-${place}`, role: 'option', 'aria-selected': choice.selected });
        item.textContent = choice.text;
        if (choice.disabled) item.setAttribute('aria-disabled', 'true');
        else item.addEventListener('click', () => pick(choice));
        return item;
      }));
      list.hidden = !found.length;
      none.hidden = !!found.length;
      none.textContent = found.length ? '' : select.dataset.search;
      field.setAttribute('aria-expanded', String(!!found.length));
      if (!typed) list.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' });
    };
    // Those that can be chosen, from where the arrow keys are.
    const move = (by) => {
      const items = [...list.children];
      let to = at < 0 && by < 0 ? items.length : at;
      do to += by; while (items[to]?.hasAttribute('aria-disabled'));
      if (items[to]) mark(to);
    };

    // Pressing in the list leaves the focus where it is.
    list.addEventListener('mousedown', (event) => event.preventDefault());
    field.addEventListener('click', () => { if (list.hidden) open(''); });
    field.addEventListener('input', () => open(field.value));
    field.addEventListener('focus', () => field.select());
    field.addEventListener('blur', () => {
      // What was typed whole is chosen, and nothing takes the answer away.
      const typed = plain(field.value);
      const choice = typed ? choices.find((choice) => !choice.disabled && plain(choice.text) === typed) : first;
      if (choice && choice.value !== select.value) pick(choice);
      else draw();
      close();
    });
    field.addEventListener('keydown', (event) => {
      const opened = !list.hidden;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        if (!opened) open('');
        move(event.key === 'ArrowDown' ? 1 : -1);
      } else if (event.key === 'Enter' && opened) {
        event.preventDefault();
        if (at >= 0) list.children[at].click();
      } else if (event.key === 'Escape' && (opened || !none.hidden)) {
        event.preventDefault();
        draw();
        close();
      }
    });

    const inside = document.activeElement === select;
    select.after(field, list, none);
    select.hidden = true;
    label.htmlFor = id;
    draw();
    if (inside) field.focus();
    return draw;
  }

  // ---- Beginning each, once

  const KINDS = [
    ['textarea[data-counted]', counted],
    ['input[data-min]', stepped],
    ['input[type=range]', slid],
    ['input.code', boxed],
    ['input[type=file]', chosen],
    ['select[data-search]', searched],
  ];
  const begun = new WeakMap();
  const each = (work) => {
    for (const [what, begin] of KINDS) for (const el of document.querySelectorAll(what)) work(el, begin);
  };
  const begin = () => each((el, work) => { if (!begun.has(el)) begun.set(el, work(el)); });
  begin();
  // The page's own script puts a newer page in place of this one, and can't
  // give the focus back to a list this has yet to make.
  let focused;
  addEventListener('focusin', ({ target }) => { if (!focused || focused.isConnected) focused = target; });
  new MutationObserver(() => {
    const lost = focused && !focused.isConnected && focused.getAttribute('role') === 'combobox' && focused.id;
    begin();
    if (lost) document.getElementById(lost)?.focus({ preventScroll: true });
    focused = document.activeElement;
  }).observe(document.body, { childList: true });
  addEventListener('pageshow', () => each((el) => begun.get(el)?.()));
})();
