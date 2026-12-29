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
      const button = make('button', { type: 'button', class: by < 0 ? 'less' : 'more', tabindex: '-1', 'aria-hidden': 'true' });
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

  // ---- Beginning each, once

  const KINDS = [
    ['textarea[data-counted]', counted],
    ['input[data-min]', stepped],
  ];
  const begun = new WeakMap();
  const each = (work) => {
    for (const [what, begin] of KINDS) for (const el of document.querySelectorAll(what)) work(el, begin);
  };
  const begin = () => each((el, work) => { if (!begun.has(el)) begun.set(el, work(el)); });
  begin();
  // The page's own script puts a newer page in place of this one.
  new MutationObserver(begin).observe(document.body, { childList: true });
  addEventListener('pageshow', () => each((el) => begun.get(el)?.()));
})();
