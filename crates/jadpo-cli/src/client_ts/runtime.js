// Jadpo's client runtime, protocol 1: one file per Jadpo release, the
// same in every client `jadpo client ts` writes. It speaks the protocol
// every Jadpo API speaks: the failure envelope, sign-in, CSRF, the
// Idempotency-Key, X-Jadpo-Token renewal, Jadpo-Revision, uploads,
// streamed answers and WebSockets. Plain ES2020, using only fetch,
// TextDecoder, AbortSignal and WebSocket. Don't edit: `jadpo client ts`
// writes it again.

export const protocol = 1;

const TOKEN_HEADER = "x-jadpo-token";
const REVISION_HEADER = "jadpo-revision";
const CSRF_HEADER = "x-jadpo-csrf";

/** Sign in with the browser session's cookie. */
export function browserSession() {
  return { kind: "browser_session" };
}

/** Sign in with an API token, kept by `store`. */
export function apiToken(store) {
  if (!store || typeof store.get !== "function" || typeof store.set !== "function") {
    throw new TypeError("apiToken() needs a store with get() and set(token).");
  }
  return { kind: "api_token", store };
}

const DECIMAL = /^-?[0-9]+(\.[0-9]+)?$/;
const WHOLE = /^-?[0-9]+$/;

/** `text` as a Decimal, which the API sends and takes as text. */
export function decimal(text) {
  if (typeof text !== "string" || !DECIMAL.test(text)) {
    throw new TypeError(`${JSON.stringify(text)} isn't a decimal number written as text, such as "12.50".`);
  }
  return text;
}

/** `text` as a whole number too large for a JavaScript number. */
export function largeInt(text) {
  if (typeof text !== "string" || !WHOLE.test(text)) {
    throw new TypeError(`${JSON.stringify(text)} isn't a whole number written as text, such as "9007199254740993".`);
  }
  return text;
}

/**
 * The words for `failure` in one of the client's `failures/<locale>.json`
 * files, its placeholders filled from its details, numbers and dates
 * formatted for `locale`. A failure with no wording keeps its message.
 */
export function wordFailure(failure, wording, locale) {
  const entry = wording && failure && wording[failure.code];
  if (!entry || typeof entry.text !== "string") {
    return failure && typeof failure.message === "string" ? failure.message : "";
  }
  const details = (failure && failure.details) || {};
  const formats = entry.formats || {};
  return entry.text.replace(/\{([a-z0-9_]+)\}/g, (whole, name) => {
    if (!(name in details)) return whole;
    return formatted(details[name], formats[name], locale);
  });
}

function formatted(value, format, locale) {
  try {
    switch (format) {
      case "number":
        return new Intl.NumberFormat(locale).format(Number(value));
      case "decimal": {
        const places = String(value).split(".")[1];
        return new Intl.NumberFormat(locale, {
          minimumFractionDigits: places ? places.length : 0,
        }).format(Number(value));
      }
      case "date":
        return new Intl.DateTimeFormat(locale, { dateStyle: "long", timeZone: "UTC" }).format(
          new Date(`${value}T00:00:00Z`),
        );
      case "date_time":
        return new Intl.DateTimeFormat(locale, { dateStyle: "long", timeStyle: "short" }).format(
          new Date(value),
        );
      default:
        return String(value);
    }
  } catch {
    return String(value);
  }
}

/**
 * The calls of one API, for the generated `createClient`. `api` and
 * `routes` are what `jadpo client ts` read from the API's document.
 */
export function createRuntime(api, routes, options) {
  if (!options || typeof options !== "object") {
    throw new TypeError("createClient() needs its options: at least { baseUrl }.");
  }
  let base;
  try {
    base = new URL(String(options.baseUrl));
  } catch {
    throw new TypeError(`createClient()'s baseUrl ${JSON.stringify(options.baseUrl)} isn't an absolute address, such as "https://api.example.com".`);
  }
  if (base.protocol !== "https:" && base.protocol !== "http:") {
    throw new TypeError(`createClient()'s baseUrl must be http or https, not ${base.protocol}`);
  }
  if (!base.pathname.endsWith("/")) base.pathname += "/";
  const send = options.fetch || (typeof fetch === "function" ? fetch.bind(globalThis) : undefined);
  if (typeof send !== "function") {
    throw new TypeError("createClient() found no fetch: pass one as { fetch }.");
  }
  const createKey =
    options.createKey ||
    (typeof crypto !== "undefined" && crypto && typeof crypto.randomUUID === "function"
      ? () => crypto.randomUUID()
      : undefined);
  if (api.writes && typeof createKey !== "function") {
    throw new TypeError("createClient() found no crypto.randomUUID to make Idempotency-Keys with: pass one as { createKey }.");
  }
  const signIn = options.signIn;
  if (signIn !== undefined) {
    if (!signIn || (signIn.kind !== "browser_session" && signIn.kind !== "api_token")) {
      throw new TypeError("createClient()'s signIn is browserSession() or apiToken({ get, set }).");
    }
    if (signIn.kind === "browser_session" && !api.sessionCookie) {
      throw new TypeError("This API doesn't take a browser session: sign in with apiToken({ get, set }).");
    }
    if (signIn.kind === "api_token" && !api.bearer) {
      throw new TypeError("This API doesn't take a token: sign in with browserSession().");
    }
  }
  const retries = options.retries === undefined ? 2 : options.retries;
  if (!Number.isInteger(retries) || retries < 0) {
    throw new TypeError("createClient()'s retries is a whole number of times, 0 or more.");
  }
  const onSignedOut = typeof options.onSignedOut === "function" ? options.onSignedOut : undefined;
  let csrf = null;
  let revision = null;

  // A token is the only credential sent with it: a cookie beside it would
  // be two ways of signing in, which the API refuses.
  function credentials() {
    if (!signIn) return "same-origin";
    return signIn.kind === "browser_session" ? "include" : "omit";
  }

  function address(path) {
    return new URL(path.replace(/^\//, ""), base);
  }

  function csrfToken() {
    if (typeof document !== "undefined" && document && typeof document.cookie === "string") {
      const wanted = `${api.sessionCookie}_csrf=`;
      for (const part of document.cookie.split(";")) {
        const trimmed = part.trim();
        if (trimmed.startsWith(wanted)) return decodeURIComponent(trimmed.slice(wanted.length));
      }
    }
    return csrf;
  }

  async function headersFor(route, write) {
    const headers = { accept: "application/json" };
    if (signIn && signIn.kind === "api_token") {
      const token = await signIn.store.get();
      if (token) headers.authorization = `Bearer ${token}`;
      if (revision !== null) headers[REVISION_HEADER] = revision;
    }
    if (signIn && signIn.kind === "browser_session" && write) {
      const token = csrfToken();
      if (token) headers[CSRF_HEADER] = token;
    }
    return headers;
  }

  async function heard(response) {
    const headers = response.headers;
    if (signIn && signIn.kind === "api_token") {
      const renewed = headers.get(TOKEN_HEADER);
      if (renewed) await signIn.store.set(renewed);
      const said = headers.get(REVISION_HEADER);
      if (said && /^[0-9]+$/.test(said) && (revision === null || Number(said) > Number(revision))) {
        revision = said;
      }
    }
    if (signIn && signIn.kind === "browser_session") {
      const token = headers.get(CSRF_HEADER);
      if (token) csrf = token;
    }
  }

  function request(route, args) {
    const input = (args && args.input) || {};
    let path = route.path;
    const params = (args && args.params) || {};
    for (const name of route.params) {
      const value = params[name];
      if (value === undefined || value === null) return { missing: `params.${name}` };
      path = path.replace(`{${name}}`, encodeURIComponent(String(value)));
    }
    const url = address(path);
    const extra = {};
    for (const [field, header] of Object.entries(route.headers)) {
      const value = input[field];
      if (value !== undefined && value !== null) extra[header] = String(value);
    }
    for (const [option, header] of Object.entries(route.options)) {
      const value = args && args[option];
      if (value === undefined || value === null) return { missing: option };
      extra[header] = String(value);
    }
    let body;
    if (route.query) {
      for (const [field, value] of Object.entries(input)) {
        if (field in route.headers || value === undefined || value === null) continue;
        for (const one of Array.isArray(value) ? value : [value]) {
          url.searchParams.append(field, String(one));
        }
      }
    } else if (route.body) {
      const sent = {};
      for (const [field, value] of Object.entries(input)) {
        if (!(field in route.headers) && value !== undefined) sent[field] = value;
      }
      body = JSON.stringify(sent);
      extra["content-type"] = "application/json";
    }
    return { url, body, extra };
  }

  async function failureOf(route, response) {
    const text = await response.text().catch(() => "");
    let envelope;
    try {
      envelope = JSON.parse(text);
    } catch {
      envelope = undefined;
    }
    const error = envelope && typeof envelope === "object" ? envelope.error : undefined;
    const known = error && typeof error.code === "string" && route.codes.includes(error.code);
    const failure = known ? { ...error, status: response.status } : unexpected(response.status, text, error);
    if (response.status === 401 && onSignedOut) onSignedOut(failure);
    return failure;
  }

  function retryable(route, status, code) {
    if (route.result === "stream") return false;
    const write = route.method !== "GET";
    if (write && (!route.idempotency || route.idempotency.keeps === "request")) return false;
    if (status === 503) return true;
    return Boolean(route.idempotency) && status === 409 && code === route.idempotency.inUse;
  }

  async function wait(attempt, response, signal) {
    let ms = 250 * 2 ** attempt;
    const after = response && response.headers.get("retry-after");
    if (after && /^[0-9]+$/.test(after)) ms = Math.min(Number(after) * 1000, 5000);
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, ms);
      if (signal) {
        signal.addEventListener("abort", () => {
          clearTimeout(timer);
          resolve();
        }, { once: true });
      }
    });
  }

  async function exchange(route, args) {
    const signal = args && args.signal;
    const write = route.method !== "GET";
    const key = route.idempotency ? (args && args.idempotencyKey) || createKey() : undefined;
    const asked = request(route, args);
    if (asked.missing) {
      return { failure: unexpected(0, "", undefined, `${route.name} needs ${asked.missing}.`) };
    }
    const { url, body, extra } = asked;
    for (let attempt = 0; ; attempt += 1) {
      const headers = { ...(await headersFor(route, write)), ...extra };
      if (key) headers[route.idempotency.header] = key;
      let response;
      try {
        response = await send(url.toString(), {
          method: route.method,
          headers,
          body,
          signal,
          credentials: credentials(),
        });
      } catch (cause) {
        const aborted = Boolean(signal && signal.aborted);
        const retry = !aborted && attempt < retries && route.result !== "stream" &&
          (!write || (route.idempotency && route.idempotency.keeps !== "request"));
        if (retry) {
          await wait(attempt, undefined, signal);
          continue;
        }
        return { failure: network(cause, aborted) };
      }
      await heard(response);
      if (response.ok) return { response };
      if (attempt < retries && !(signal && signal.aborted)) {
        const code = await peekCode(response);
        if (retryable(route, response.status, code)) {
          await wait(attempt, response, signal);
          continue;
        }
      }
      return { failure: await failureOf(route, response) };
    }
  }

  async function peekCode(response) {
    try {
      const copy = response.clone();
      const envelope = await copy.json();
      return envelope && envelope.error && envelope.error.code;
    } catch {
      return undefined;
    }
  }

  async function valueOf(route, response) {
    if (route.result === "none" || response.status === 204) return { ok: true, value: undefined };
    if (route.result === "bytes") {
      const bytes = new Uint8Array(await response.arrayBuffer());
      return {
        ok: true,
        value: { contentType: response.headers.get("content-type") || "application/octet-stream", bytes },
      };
    }
    const text = await response.text();
    try {
      return { ok: true, value: JSON.parse(text) };
    } catch {
      return { ok: false, failure: unexpected(response.status, text) };
    }
  }

  async function call(route, args) {
    if (route.result === "stream") return stream(route, args);
    const { response, failure } = await exchange(route, args);
    if (failure) return { ok: false, failure };
    return valueOf(route, response);
  }

  function paged(route) {
    const one = (args) => call(route, args);
    one.pages = (args) => pages(route, args);
    return one;
  }

  async function* pages(route, args) {
    let after = args && args.input ? args.input[route.cursor] : undefined;
    for (;;) {
      const input = { ...((args && args.input) || {}) };
      if (after !== undefined && after !== null) input[route.cursor] = after;
      const result = await call(route, { ...(args || {}), input });
      yield result;
      if (!result.ok || result.value.next === null || result.value.next === undefined) return;
      after = result.value.next;
    }
  }

  async function stream(route, args) {
    const controller = new AbortController();
    const outer = args && args.signal;
    if (outer) {
      if (outer.aborted) controller.abort();
      else outer.addEventListener("abort", () => controller.abort(), { once: true });
    }
    const { response, failure } = await exchange(route, { ...(args || {}), signal: controller.signal });
    if (failure) return { ok: false, failure };
    return { ok: true, value: events(route, response, controller) };
  }

  function events(route, response, controller) {
    const iterator = read(route, response, controller);
    return {
      [Symbol.asyncIterator]() {
        return iterator;
      },
      abort() {
        controller.abort();
      },
    };
  }

  async function* read(route, response, controller) {
    let done = false;
    try {
      const reader = response.body && typeof response.body.getReader === "function"
        ? response.body.getReader()
        : null;
      const decoder = new TextDecoder();
      let buffer = "";
      const parse = function* (flush) {
        buffer = buffer.replace(/\r\n?/g, "\n");
        let end;
        while ((end = buffer.indexOf("\n\n")) >= 0 || (flush && buffer.trim() !== "")) {
          const block = end >= 0 ? buffer.slice(0, end) : buffer;
          buffer = end >= 0 ? buffer.slice(end + 2) : "";
          const event = streamEvent(route, block, response.status);
          if (event) {
            if (event.type !== "piece") done = true;
            yield event;
            if (done) return;
          }
        }
      };
      if (reader) {
        for (;;) {
          let chunk;
          try {
            chunk = await reader.read();
          } catch (cause) {
            yield { type: "error", failure: network(cause, controller.signal.aborted) };
            return;
          }
          if (chunk.done) break;
          buffer += decoder.decode(chunk.value, { stream: true });
          yield* parse(false);
          if (done) return;
        }
        buffer += decoder.decode();
      } else {
        // A fetch that can't stream, as React Native's: the whole answer
        // at once, then its events in order.
        try {
          buffer += await response.text();
        } catch (cause) {
          yield { type: "error", failure: network(cause, controller.signal.aborted) };
          return;
        }
      }
      yield* parse(true);
      if (!done) {
        done = true;
        yield { type: "error", failure: network(new Error("The stream ended before it was done."), false) };
      }
    } finally {
      if (!done) controller.abort();
    }
  }

  function streamEvent(route, block, status) {
    let name = "message";
    const data = [];
    for (const line of block.split("\n")) {
      if (line.startsWith(":")) continue;
      const colon = line.indexOf(":");
      const field = colon >= 0 ? line.slice(0, colon) : line;
      let value = colon >= 0 ? line.slice(colon + 1) : "";
      if (value.startsWith(" ")) value = value.slice(1);
      if (field === "event") name = value;
      if (field === "data") data.push(value);
    }
    let parsed;
    try {
      parsed = data.length ? JSON.parse(data.join("\n")) : {};
    } catch {
      return { type: "error", failure: unexpected(status, block) };
    }
    if (name === "piece") return { type: "piece", text: String(parsed.text) };
    if (name === "done") return { type: "done" };
    if (name === "error") {
      const error = parsed && parsed.error;
      if (error && typeof error.code === "string" && route.streamCodes.includes(error.code)) {
        return { type: "error", failure: { ...error, status } };
      }
      return { type: "error", failure: unexpected(status, data.join("\n"), error) };
    }
    return null;
  }

  async function uploadFile(slot, file, uploadOptions) {
    if (!slot || typeof slot.token !== "string") {
      return { ok: false, failure: unexpected(0, "", undefined, "uploadFile() needs the UploadSlot a route gave.") };
    }
    const signal = uploadOptions && uploadOptions.signal;
    const own = (where) => !/^[a-z][a-z0-9+.-]*:/i.test(where);
    const put = async (where, part) => {
      const headers = {};
      if (own(where)) {
        if (part.type) headers["content-type"] = part.type;
        if (typeof file.name === "string" && file.name) {
          headers["content-disposition"] = `attachment; filename*=UTF-8''${encodeURIComponent(file.name)}`;
        }
      }
      let response;
      try {
        response = await send(new URL(where.replace(/^\//, ""), base).toString(), {
          method: "PUT",
          headers,
          body: part,
          signal,
          credentials: "omit",
        });
      } catch (cause) {
        return network(cause, Boolean(signal && signal.aborted));
      }
      if (response.ok) return null;
      return failureOf({ codes: UPLOAD_CODES }, response);
    };
    if (typeof slot.parts_url === "string" && typeof slot.part_size === "number") {
      const count = Math.max(1, Math.ceil(file.size / slot.part_size));
      for (let n = 1; n <= count; n += 1) {
        const part = file.slice((n - 1) * slot.part_size, Math.min(n * slot.part_size, file.size), file.type);
        const failure = await put(`${slot.parts_url.replace(/\/$/, "")}/${n}`, part);
        if (failure) return { ok: false, failure };
        if (uploadOptions && typeof uploadOptions.onProgress === "function") {
          uploadOptions.onProgress(Math.min(n * slot.part_size, file.size), file.size);
        }
      }
    } else if (typeof slot.url === "string") {
      const failure = await put(slot.url, file);
      if (failure) return { ok: false, failure };
      if (uploadOptions && typeof uploadOptions.onProgress === "function") {
        uploadOptions.onProgress(file.size, file.size);
      }
    } else {
      return { ok: false, failure: unexpected(0, "", undefined, "uploadFile()'s slot has neither url nor parts_url.") };
    }
    return { ok: true, value: slot.token };
  }

  // A typed socket (area 7, "OpenAPI, the record and the client"): it
  // opens the route's socket, sends each message with an `id` of its own
  // and resolves with its reply or failure, hands each channel message to
  // `onMessage`, pings every 30 seconds so the server never closes it for
  // silence, and opens it again after it drops, waiting longer after
  // each failed try. It stops for good once closed, or closed with 1008,
  // which says the caller may no longer hold it. A browser's WebSocket
  // sends no `Authorization`, so there it signs in with the session's
  // cookie; elsewhere a token goes as a header, as Bun's and Node's
  // WebSocket take one.
  const Socket = options.WebSocket || (typeof WebSocket === "function" ? WebSocket : undefined);

  function socket(route, args, handlers) {
    if (typeof Socket !== "function") {
      throw new TypeError("createClient() found no WebSocket: pass one as { WebSocket }.");
    }
    const asked = request(route, args);
    if (asked.missing) throw new TypeError(`${route.name} needs ${asked.missing}.`);
    const url = asked.url;
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const on = handlers || {};
    const pending = new Map();
    const waiting = [];
    let live = null;
    let closed = false;
    let tries = 0;
    let pinging = null;
    let again = null;

    function settle(failure) {
      for (const resolve of pending.values()) resolve({ ok: false, failure });
      pending.clear();
    }

    async function connect() {
      if (closed) return;
      let opened;
      try {
        const token = signIn && signIn.kind === "api_token" ? await signIn.store.get() : undefined;
        opened = token
          ? new Socket(url.toString(), { headers: { authorization: `Bearer ${token}` } })
          : new Socket(url.toString());
      } catch (cause) {
        retry();
        return;
      }
      live = opened;
      opened.onopen = () => {
        tries = 0;
        pinging = setInterval(() => {
          if (opened.readyState === 1) opened.send(JSON.stringify({ type: "ping" }));
        }, 30000);
        for (const text of waiting.splice(0)) opened.send(text);
        if (on.onOpen) on.onOpen();
      };
      opened.onmessage = (event) => {
        let message;
        try {
          message = JSON.parse(typeof event.data === "string" ? event.data : "");
        } catch {
          return;
        }
        if (!message || typeof message !== "object") return;
        if (message.type === "reply" || message.type === "failure") {
          const resolve = message.id !== undefined ? pending.get(message.id) : undefined;
          if (typeof resolve !== "function") return;
          pending.delete(message.id);
          if (message.type === "reply") {
            resolve({ ok: true, value: message.data });
          } else {
            const error = message.error && typeof message.error === "object" ? message.error : {};
            resolve({ ok: false, failure: { ...error } });
          }
        } else if (route.channel && message.type === route.channel && on.onMessage) {
          on.onMessage(message.data, message.id);
        }
      };
      opened.onclose = (event) => {
        clearInterval(pinging);
        live = null;
        settle(network(undefined, closed));
        const stops = closed || event.code === 1008;
        if (on.onClose) on.onClose({ code: event.code, reason: event.reason, reconnecting: !stops });
        if (event.code === 1008 && onSignedOut && event.reason === "not_signed_in") {
          onSignedOut({ code: event.reason, message: "The socket's caller is no longer signed in.", status: 401 });
        }
        if (!stops) retry();
      };
    }

    function retry() {
      if (closed) return;
      const ms = Math.min(30000, 1000 * 2 ** tries) * (0.5 + Math.random() / 2);
      tries += 1;
      again = setTimeout(connect, ms);
    }

    connect();
    return {
      get open() {
        return Boolean(live) && live.readyState === 1;
      },
      send(input, sendOptions) {
        if (closed) {
          return Promise.resolve({ ok: false, failure: network(undefined, true) });
        }
        const id = (sendOptions && sendOptions.id) || (createKey ? createKey() : String(Date.now()));
        const text = JSON.stringify(input === undefined ? { id } : { id, data: input });
        return new Promise((resolve) => {
          pending.set(id, resolve);
          if (live && live.readyState === 1) live.send(text);
          else waiting.push(text);
        });
      },
      close() {
        closed = true;
        clearTimeout(again);
        clearInterval(pinging);
        if (live) live.close(1000);
        settle(network(undefined, true));
      },
    };
  }

  return {
    call: (name) => {
      const route = routes[name];
      return route.cursor ? paged(route) : (args) => call(route, args);
    },
    socket: (name) => (args, handlers) => socket(routes[name], args, handlers),
    uploadFile,
  };
}

const UPLOAD_CODES = [
  "link_invalid",
  "link_expired",
  "file_too_large",
  "file_type_refused",
  "content_encoding_refused",
  "upload_already_sent",
  "storage_full",
  "rate_limited",
  "internal_fault",
];

function network(cause, aborted) {
  return {
    code: "network",
    message: aborted ? "The request was stopped." : "The API couldn't be reached.",
    aborted,
    cause,
  };
}

function unexpected(status, body, error, said) {
  return {
    code: "unexpected",
    message:
      said ||
      (error && typeof error.code === "string"
        ? `The API answered with \`${error.code}\`, which this client doesn't know: generate it again.`
        : `The API answered ${status} with something that isn't a Jadpo answer.`),
    status,
    body: typeof body === "string" ? body.slice(0, 2000) : "",
  };
}
