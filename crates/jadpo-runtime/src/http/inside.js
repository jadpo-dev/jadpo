// What starts a component inside an app of its own (area 22, "An app's own
// components"; chunk PG27), where the page around it is the phone's. The
// document holds the component's element, this, and the component's script.
//
// It and the app tell each other, as JSON:
// - `{ call, sent, key, number }`: a call, which the app sends to the page's
//   address as itself, and answers with `jadpo.answer(number, got)`. `got` is
//   its `status`, `unsettled` and `json`, or nothing when none came back.
// - `{ height }`: how high the component is.
// - `{ said }`: a refusal the component's script did nothing about.
(() => {
  'use strict';
  const send = (what) => {
    const text = JSON.stringify(what);
    if (window.jadpoApp) window.jadpoApp.postMessage(text);
    else window.webkit?.messageHandlers?.jadpoApp?.postMessage(text);
  };
  const lost = document.currentScript.dataset.lost;
  const main = document.querySelector('main');
  const el = main.querySelector('[data-start]');

  let calls = Promise.resolve(); // They go one at a time, as they were made.
  let number = 0;
  const waiting = new Map(); // What goes on with the answer to each call.
  const unsure = new Map(); // The key of each call nobody knows the end of.
  const refusals = new WeakSet();
  const fresh = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, '0')).join('');

  function refusal(message, more) {
    const error = Object.assign(new Error(message), more);
    refusals.add(error);
    return error;
  }
  async function make(call, sent) {
    // Tried again, it is the same call, so the server does it once.
    const what = `${call} ${sent}`;
    const key = unsure.get(what) || fresh();
    unsure.set(what, key);
    number += 1;
    const got = await new Promise((done) => {
      waiting.set(number, done);
      send({ call, sent, key, number });
    });
    if (!got) throw refusal(lost, { lost: true });
    if (!got.unsettled) unsure.delete(what);
    if (got.status < 400) return got.json ?? undefined;
    const { code, message, details } = got.json?.error ?? {};
    throw refusal(message || lost, { code, details });
  }
  function component(name, work) {
    if (!el || el.dataset.start !== name) return;
    const given = JSON.parse(el.dataset.given);
    const filled = (pieces) => (values = {}) => pieces.map((piece, at) => (at % 2 ? String(values[piece] ?? '') : piece)).join('');
    const texts = Object.entries(given.words).map(([word, text]) => [word, Array.isArray(text) ? filled(text) : text]);
    const call = given.calls.map((which) => [which, async (values = {}) => {
      const sent = JSON.stringify(values);
      const made = calls.then(() => make(which, sent));
      calls = made.then(() => {}, () => {});
      return made;
    }]);
    work(el, {
      data: given.data,
      settings: Object.freeze(given.settings),
      words: Object.freeze(Object.fromEntries(texts)),
      call: Object.freeze(Object.fromEntries(call)),
    });
  }
  function answer(which, got) {
    waiting.get(which)?.(got);
    waiting.delete(which);
  }
  window.jadpo = Object.freeze({ component, answer });

  addEventListener('unhandledrejection', ({ reason }) => {
    if (refusals.has(reason)) send({ said: reason.message });
  });
  new ResizeObserver(() => send({ height: Math.ceil(main.getBoundingClientRect().height) })).observe(main);
})();
