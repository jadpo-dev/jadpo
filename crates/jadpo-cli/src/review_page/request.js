// What the review page copies for a coding agent (area 17, "The web
// view"): the page's own words around the keys and acceptance entries the
// reviewer selected and the request they typed, and nothing written in the
// change. A key is a kind's word and a born name (area 18, "Keys"); an
// entry is a subject and a change as an acceptance lists it. Anything not
// of those forms is never copied, whatever the page shows for it.
const Request = (() => {
  'use strict';

  const KINDS = new Set(['action', 'query', 'function', 'fixture', 'constant', 'entity', 'field', 'type', 'variant',
    'route', 'generated_route', 'schedule', 'subscriber', 'connection', 'operation', 'resource', 'package',
    'config_field', 'prompt', 'flag', 'rate_limit', 'principal', 'authentication_method', 'sign_in_provider',
    'translation_key', 'locale_set', 'migration_snapshot', 'host', 'lock_entry']);
  const DOTTED = /^[A-Za-z0-9_]+(\.[A-Za-z0-9_]+)*(@[0-9a-f]{8})?$/;
  const ROUTE = /^(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS) \/[A-Za-z0-9_\-./{}]*$/;
  const ENTRY = /^("[A-Za-z0-9_ ./{}>-]{1,200}"|[A-Za-z0-9_]+(\.[A-Za-z0-9_]+)*): [A-Z][A-Za-z]+\.[a-z][a-z_]*$/;

  function keyOk(key) {
    if (typeof key !== 'string' || key.length > 240) return false;
    const at = key.indexOf(' ');
    if (at < 0 || !KINDS.has(key.slice(0, at))) return false;
    const name = key.slice(at + 1);
    return DOTTED.test(name) || ROUTE.test(name);
  }

  function entryOk(entry) {
    return typeof entry === 'string' && entry.length <= 260 && ENTRY.test(entry);
  }

  // The text the button copies, from the reviewer's words and what they
  // selected, each `{ kind: 'node', key }` or `{ kind: 'decision', entry }`.
  function compose(words, items) {
    const keys = [];
    const entries = [];
    for (const item of items) {
      if (item && item.kind === 'node' && keyOk(item.key) && !keys.includes(item.key)) keys.push(item.key);
      if (item && item.kind === 'decision' && entryOk(item.entry) && !entries.includes(item.entry)) entries.push(item.entry);
    }
    const request = typeof words === 'string' ? words.trim() : '';
    const lines = ['A review request for this change, from its Jadpo review page.'];
    if (request) lines.push('', request);
    if (entries.length) {
      lines.push('', 'The decisions I mean, by their acceptance entries:');
      for (const entry of entries) lines.push('- ' + entry);
    }
    if (keys.length) {
      lines.push('', 'The places I mean, by their Jadpo keys (`jadpo inspect "<key>"` shows each):');
      for (const key of keys) lines.push('- ' + key);
    }
    return { text: lines.join('\n') + '\n', keys: keys.length, entries: entries.length, request: request.length > 0 };
  }

  return Object.freeze({ keyOk, entryOk, compose });
})();
