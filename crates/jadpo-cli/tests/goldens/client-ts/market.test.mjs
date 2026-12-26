// The market's generated client (crates/jadpo-cli/tests/fixtures/client-ts-market)
// driven with an injected fetch, as React Native's, expo/fetch or Tauri's
// HTTP plugin are given: what each call sends, and what it makes of each
// answer, one that can't stream included. Runs on Node and on Bun:
// `node market.test.mjs`, `bun market.test.mjs`.

import assert from "node:assert/strict";
import wording from "./market/failures/en_gb.json" with { type: "json" };
import {
  apiToken,
  browserSession,
  contract,
  createClient,
  decimal,
  largeInt,
  wordFailure,
} from "./market/index.js";

const BASE = "https://market.example/v1/";
const tests = [];
const test = (name, run) => tests.push({ name, run });

/** A fetch that answers from `answer(request)` and keeps every request. */
function fake(answer) {
  const sent = [];
  const fetch = async (url, init = {}) => {
    const request = {
      url: new URL(url),
      method: init.method,
      headers: Object.fromEntries(Object.entries(init.headers || {}).map(([k, v]) => [k.toLowerCase(), v])),
      body: init.body,
      credentials: init.credentials,
      signal: init.signal,
    };
    sent.push(request);
    return answer(request, sent.length);
  };
  return { fetch, sent };
}

const json = (status, body, headers = {}) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", ...headers },
  });

const envelope = (code, extra = {}) => ({
  error: { code, message: `It failed: ${code}.`, request_id: "req_1", ...extra },
});

const stall = {
  id: "00000000-0000-4000-8000-000000000001",
  name: "Cheese",
  price: "7.50",
  stock: "90000000000000000",
  kind: { tag: "pop_up", until: "2026-12-24" },
};

let keys = 0;
const client = (answer, options = {}) => {
  const { fetch, sent } = fake(answer);
  const api = createClient({
    baseUrl: BASE,
    fetch,
    createKey: () => `key-${++keys}`,
    retries: 1,
    ...options,
  });
  return { api, sent };
};

test("the contract is the record's hash", () => {
  assert.match(contract, /^[0-9a-f]{12}$/);
});

test("only misconfiguration throws, and only in createClient", () => {
  assert.throws(() => createClient({}), /baseUrl/);
  assert.throws(() => createClient({ baseUrl: "/relative" }), /absolute/);
  assert.throws(() => createClient({ baseUrl: BASE, fetch: async () => json(200, {}), signIn: { kind: "magic" } }), /signIn/);
  assert.throws(() => createClient({ baseUrl: BASE, fetch: 42 }), /fetch|baseUrl/);
  assert.throws(() => apiToken({ get: () => "t" }), /store/);
});

test("decimal and largeInt check their text", () => {
  assert.equal(decimal("12.50"), "12.50");
  assert.equal(largeInt("90000000000000000"), "90000000000000000");
  assert.throws(() => decimal("12,50"));
  assert.throws(() => largeInt("1e17"));
});

test("a page and the next, through the cursor in the query", async () => {
  const { api, sent } = client((request) =>
    request.url.searchParams.get("after") === "c1"
      ? json(200, { items: [{ ...stall, name: "Bread" }], next: null })
      : json(200, { items: [stall], next: "c1" }),
  );
  const first = await api.stalls.list({ input: { page_size: 1 } });
  assert.equal(first.ok, true);
  assert.equal(first.value.items[0].stock, "90000000000000000");
  assert.equal(first.value.next, "c1");
  const names = [];
  for await (const page of api.stalls.list.pages({ input: { page_size: 1 } })) {
    assert.equal(page.ok, true);
    names.push(...page.value.items.map((item) => item.name));
  }
  assert.deepEqual(names, ["Cheese", "Bread"]);
  assert.equal(sent[0].url.pathname, "/v1/stalls");
  assert.equal(sent[0].url.searchParams.get("page_size"), "1");
  assert.equal(sent[0].method, "GET");
  assert.equal(sent[0].body, undefined);
  assert.equal(sent[2].url.searchParams.get("after"), "c1");
});

test("a write's body, its header field and its Idempotency-Key", async () => {
  const { api, sent } = client(() => json(201, stall));
  const made = await api.stalls.create({
    input: { name: "Cheese", price: decimal("7.50"), kind: "food", till: "till-2" },
  });
  assert.equal(made.ok, true);
  assert.equal(made.value.kind.tag, "pop_up");
  assert.equal(sent[0].method, "POST");
  assert.equal(sent[0].headers["x-till"], "till-2");
  assert.equal(sent[0].headers["idempotency-key"], `key-${keys}`);
  assert.equal(sent[0].headers["content-type"], "application/json");
  assert.deepEqual(JSON.parse(sent[0].body), { name: "Cheese", price: "7.50", kind: "food" });
  await api.stalls.create({ input: { name: "Fish", price: decimal("9"), kind: "food" }, idempotencyKey: "queued-7" });
  assert.equal(sent[1].headers["idempotency-key"], "queued-7");
});

test("a lost answer is retried with the same key", async () => {
  const { api, sent } = client((request, count) => {
    if (count === 1) throw new TypeError("network down");
    return json(201, stall);
  });
  const made = await api.stalls.create({ input: { name: "Cheese", price: decimal("7.50"), kind: "food" } });
  assert.equal(made.ok, true);
  assert.equal(sent.length, 2);
  assert.equal(sent[0].headers["idempotency-key"], sent[1].headers["idempotency-key"]);
});

test("a write whose key is still running waits and asks again", async () => {
  const { api, sent } = client((request, count) =>
    count === 1 ? json(409, envelope("conflict")) : json(200, stall),
  );
  const kept = await api.stalls.put_sheet({
    params: { stall_id: stall.id },
    input: { sheet: "upl_1" },
  });
  assert.equal(kept.ok, true);
  assert.equal(sent.length, 2);
});

test("a path placeholder is filled and escaped", async () => {
  const { api, sent } = client(() => json(200, stall));
  await api.stalls.get({ params: { stall_id: "a/b" } });
  assert.equal(sent[0].url.pathname, "/v1/stalls/a%2Fb");
});

test("a confirmed route sends its confirmation, and answers 204 with nothing", async () => {
  const { api, sent } = client(() => new Response(null, { status: 204 }));
  const closed = await api.stalls.post_close({ params: { stall_id: stall.id }, confirmation: "eyJpZCI6InBrIn0" });
  assert.deepEqual(closed, { ok: true, value: undefined });
  assert.equal(sent[0].headers["x-jadpo-confirmation"], "eyJpZCI6InBrIn0");
  assert.equal(sent[0].body, undefined);
  const missing = await api.stalls.post_close({ params: { stall_id: stall.id } });
  assert.equal(missing.ok, false);
  assert.equal(missing.failure.code, "unexpected");
  assert.equal(missing.failure.status, 0);
  assert.equal(sent.length, 1);
});

test("a declared failure, with its details, and its words", async () => {
  const { api } = client(() => json(422, envelope("price_too_low", { details: { floor: "5.00" } })));
  const refused = await api.stalls.create({ input: { name: "Cheese", price: decimal("1"), kind: "food" } });
  assert.equal(refused.ok, false);
  assert.equal(refused.failure.code, "price_too_low");
  assert.equal(refused.failure.status, 422);
  assert.equal(refused.failure.details.floor, "5.00");
  assert.equal(wordFailure(refused.failure, wording, "en-GB"), "Pitches cost at least £5.00 a day.");
});

test("an HTML page from a proxy is unexpected", async () => {
  const { api } = client(
    () => new Response("<html>Bad gateway</html>", { status: 502, headers: { "content-type": "text/html" } }),
  );
  const got = await api.stalls.get({ params: { stall_id: stall.id } });
  assert.equal(got.failure.code, "unexpected");
  assert.equal(got.failure.status, 502);
  assert.match(got.failure.body, /Bad gateway/);
});

test("a code a newer server added is unexpected", async () => {
  const { api } = client(() => json(409, envelope("stall_moved")));
  const got = await api.stalls.get({ params: { stall_id: stall.id } });
  assert.equal(got.failure.code, "unexpected");
  assert.match(got.failure.message, /stall_moved/);
});

test("an unreachable API is a network failure, and a stopped call says so", async () => {
  const { api } = client(() => {
    throw new TypeError("offline");
  });
  const got = await api.stalls.get({ params: { stall_id: stall.id } });
  assert.equal(got.failure.code, "network");
  assert.equal(got.failure.aborted, false);
  const controller = new AbortController();
  controller.abort();
  const { api: stopped } = client((request) => {
    if (request.signal.aborted) throw new DOMException("stopped", "AbortError");
    return json(200, stall);
  });
  const halted = await stopped.stalls.get({ params: { stall_id: stall.id }, signal: controller.signal });
  assert.equal(halted.failure.code, "network");
  assert.equal(halted.failure.aborted, true);
});

test("a token is sent, renewed, and the latest revision sent back", async () => {
  let token = "jadpo_token_first";
  const { api, sent } = client(
    (request, count) =>
      count === 1
        ? json(201, stall, { "x-jadpo-token": "jadpo_token_renewed", "jadpo-revision": "1792504800000" })
        : json(200, stall),
    { signIn: apiToken({ get: () => token, set: (renewed) => (token = renewed) }) },
  );
  await api.stalls.create({ input: { name: "Cheese", price: decimal("7.50"), kind: "food" } });
  await api.stalls.get({ params: { stall_id: stall.id } });
  assert.equal(sent[0].headers.authorization, "Bearer jadpo_token_first");
  assert.equal(sent[0].credentials, "omit");
  assert.equal(token, "jadpo_token_renewed");
  assert.equal(sent[1].headers.authorization, "Bearer jadpo_token_renewed");
  assert.equal(sent[1].headers["jadpo-revision"], "1792504800000");
});

test("a 401 is a value, and says the caller is signed out", async () => {
  const seen = [];
  const { api } = client(() => json(401, envelope("authentication_required")), {
    signIn: apiToken({ get: () => "jadpo_token_old", set: () => {} }),
    onSignedOut: (failure) => seen.push(failure.code),
  });
  const got = await api.stalls.post_close({ params: { stall_id: stall.id }, confirmation: "eyJ9" });
  assert.equal(got.ok, false);
  assert.equal(got.failure.code, "authentication_required");
  assert.equal(got.failure.status, 401);
  // A route anyone may call never answers 401 itself: a proxy's is still said.
  const proxied = await api.stalls.post_sheet_slot();
  assert.equal(proxied.failure.code, "unexpected");
  assert.deepEqual(seen, ["authentication_required", "unexpected"]);
});

test("a browser session sends its cookie, and its CSRF token on writes", async () => {
  const { api, sent } = client(
    (request, count) => json(count === 1 ? 200 : 201, stall, count === 1 ? { "x-jadpo-csrf": "from-header" } : {}),
    { signIn: browserSession() },
  );
  await api.stalls.get({ params: { stall_id: stall.id } });
  await api.stalls.create({ input: { name: "Cheese", price: decimal("7.50"), kind: "food" } });
  assert.equal(sent[0].credentials, "include");
  assert.equal(sent[0].headers["x-jadpo-csrf"], undefined);
  assert.equal(sent[1].headers["x-jadpo-csrf"], "from-header");
  // On the API's own site the page reads the session's CSRF cookie.
  globalThis.document = { cookie: "theme=dark; market_session_csrf=from-cookie" };
  try {
    await api.stalls.create({ input: { name: "Fish", price: decimal("9"), kind: "food" } });
    assert.equal(sent[2].headers["x-jadpo-csrf"], "from-cookie");
  } finally {
    delete globalThis.document;
  }
});

const events = [
  'event: piece\ndata: {"text":"The hall opens "}\n\n',
  'event: piece\ndata: {"text":"at eight."}\n\n',
  "event: done\ndata: {}\n\n",
];

const streamed = (chunks) =>
  new Response(
    new ReadableStream({
      start(controller) {
        for (const chunk of chunks) controller.enqueue(new TextEncoder().encode(chunk));
        controller.close();
      },
    }),
    { status: 200, headers: { "content-type": "text/event-stream" } },
  );

async function read(answer) {
  const out = [];
  for await (const event of answer) out.push(event.type === "piece" ? event.text : event.type);
  return out;
}

test("a model's answer streams piece by piece", async () => {
  const { api } = client(() => streamed([events[0], events[1].slice(0, 10), events[1].slice(10), events[2]]));
  const answer = await api.questions.create({ input: { question: "When?" } });
  assert.equal(answer.ok, true);
  assert.deepEqual(await read(answer.value), ["The hall opens ", "at eight.", "done"]);
});

test("a fetch that can't stream gives the same events at the end", async () => {
  const text = events.join("");
  const { api } = client(() => ({
    ok: true,
    status: 200,
    headers: new Headers({ "content-type": "text/event-stream" }),
    body: null,
    text: async () => text,
  }));
  const answer = await api.questions.create({ input: { question: "When?" } });
  assert.deepEqual(await read(answer.value), ["The hall opens ", "at eight.", "done"]);
});

test("a stream that fails part-way ends with its failure", async () => {
  const { api } = client(() =>
    streamed([events[0], `event: error\ndata: ${JSON.stringify(envelope("unavailable"))}\n\n`]),
  );
  const answer = await api.questions.create({ input: { question: "When?" } });
  const out = [];
  for await (const event of answer.value) out.push(event);
  assert.equal(out[1].type, "error");
  assert.equal(out[1].failure.code, "unavailable");
});

test("a failure before the first piece is the ordinary failure", async () => {
  const { api } = client(() => json(503, envelope("hall_unavailable")));
  const answer = await api.questions.create({ input: { question: "When?" } });
  assert.equal(answer.ok, false);
  assert.equal(answer.failure.code, "hall_unavailable");
});

test("leaving the stream early stops the request, and the model", async () => {
  let signal;
  const { api } = client((request) => {
    signal = request.signal;
    return streamed(events);
  });
  const answer = await api.questions.create({ input: { question: "When?" } });
  for await (const event of answer.value) {
    assert.equal(event.type, "piece");
    break;
  }
  assert.equal(signal.aborted, true);
});

test("a file goes to its slot with no credentials", async () => {
  const { api, sent } = client(() => new Response(null, { status: 204 }), {
    signIn: apiToken({ get: () => "jadpo_token_x", set: () => {} }),
  });
  const file = new File(["name,price\ncheese,7.50\n"], "prices.csv", { type: "text/csv" });
  const sentFile = await api.uploadFile({ url: "/files/sheets/uploads/upl_1", token: "upl_1", max_size: 5000000 }, file);
  assert.deepEqual(sentFile, { ok: true, value: "upl_1" });
  assert.equal(sent[0].method, "PUT");
  assert.equal(sent[0].url.pathname, "/v1/files/sheets/uploads/upl_1");
  assert.equal(sent[0].credentials, "omit");
  assert.equal(sent[0].headers.authorization, undefined);
  assert.equal(sent[0].headers["content-type"], "text/csv");
  assert.match(sent[0].headers["content-disposition"], /prices\.csv/);
});

test("a large file goes in parts, numbered from 1", async () => {
  const { api, sent } = client(() => new Response(null, { status: 204 }));
  const blob = new Blob(["0123456789"]);
  const progress = [];
  const done = await api.uploadFile(
    { token: "upl_2", max_size: 200000000, part_size: 4, parts_url: "/files/sheets/uploads/upl_2/parts" },
    blob,
    { onProgress: (sentBytes) => progress.push(sentBytes) },
  );
  assert.equal(done.value, "upl_2");
  assert.deepEqual(sent.map((request) => request.url.pathname.split("/").pop()), ["1", "2", "3"]);
  assert.deepEqual(sent.map((request) => request.body.size), [4, 4, 2]);
  assert.deepEqual(progress, [4, 8, 10]);
});

test("an upload's refusal is its failure", async () => {
  const { api } = client(() => json(413, envelope("file_too_large")));
  const refused = await api.uploadFile({ url: "/files/sheets/uploads/upl_3", token: "upl_3", max_size: 1 }, new Blob(["xx"]));
  assert.equal(refused.ok, false);
  assert.equal(refused.failure.code, "file_too_large");
});

/** A WebSocket the test drives: it keeps what the client sends, and opens, answers and drops when told. */
class FakeSocket {
  static made = [];
  constructor(url, init) {
    this.url = new URL(url);
    this.init = init;
    this.sent = [];
    this.readyState = 0;
    FakeSocket.made.push(this);
  }
  send(text) {
    this.sent.push(JSON.parse(text));
  }
  close(code) {
    this.dropped(code || 1000, "");
  }
  opened() {
    this.readyState = 1;
    this.onopen();
  }
  hear(message) {
    this.onmessage({ data: JSON.stringify(message) });
  }
  dropped(code, reason) {
    this.readyState = 3;
    this.onclose({ code, reason });
  }
}

test("a typed socket sends, hears its channel and opens again after it drops", async () => {
  FakeSocket.made = [];
  const { api } = client(() => json(500, {}), { WebSocket: FakeSocket });
  const heard = [];
  const closes = [];
  const live = api.stalls.get_live(
    { params: { stall_id: stall.id } },
    {
      onMessage: (message, id) => heard.push([message, id]),
      onClose: (closed) => closes.push(closed),
    },
  );
  const [first] = FakeSocket.made;
  assert.equal(first.url.toString(), `wss://market.example/v1/stalls/${stall.id}/live`);
  // A message sent while it opens goes once it is open.
  const replied = live.send({ stock: "12" });
  assert.deepEqual(first.sent, []);
  first.opened();
  assert.equal(live.open, true);
  assert.deepEqual(first.sent[0].data, { stock: "12" });
  first.hear({ type: "reply", id: first.sent[0].id, data: { stock: "12" } });
  assert.deepEqual(await replied, { ok: true, value: { stock: "12" } });
  // The channel's messages, by the `type` they carry.
  const id = "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e";
  first.hear({ type: "market.StockChanges", id, data: { stock: "11" } });
  first.hear({ type: "something.Else", id, data: {} });
  assert.deepEqual(heard, [[{ stock: "11" }, id]]);
  // A failure is the message's.
  const failing = live.send({ stock: "-1" });
  first.hear({ type: "failure", id: first.sent[1].id, error: { code: "invalid_input", message: "No.", request_id: "req_2" } });
  const failed = await failing;
  assert.equal(failed.ok, false);
  assert.equal(failed.failure.code, "invalid_input");
  // Dropped, it opens again within a second; a reply it was owed fails.
  const owed = live.send({ stock: "10" });
  first.dropped(1006, "");
  assert.equal((await owed).failure.code, "network");
  assert.deepEqual(closes[0], { code: 1006, reason: "", reconnecting: true });
  await new Promise((resolve) => setTimeout(resolve, 1100));
  assert.equal(FakeSocket.made.length, 2);
  // Closed with 1008, it isn't opened again.
  FakeSocket.made[1].opened();
  FakeSocket.made[1].dropped(1008, "not_permitted");
  assert.equal(closes[1].reconnecting, false);
  await new Promise((resolve) => setTimeout(resolve, 1100));
  assert.equal(FakeSocket.made.length, 2);
  live.close();
});

let failed = 0;
for (const { name, run } of tests) {
  try {
    await run();
    console.log(`ok - ${name}`);
  } catch (error) {
    failed += 1;
    console.log(`not ok - ${name}`);
    console.log(error);
  }
}
console.log(`${tests.length - failed} passed, ${failed} failed`);
if (failed > 0) process.exit(1);
