// The generated client against the golden todo running under `jadpo dev`:
// every call the web client makes, its failures, a write whose answer is
// lost, and a token renewed. Runs on Node and on Bun.
//
//   JADPO_API_URL  the API's address, such as http://127.0.0.1:3000/
//   JADPO_TOKEN    an API token of an active user
//   JADPO_USER_ID  that user's id
//
// `cargo test -p jadpo-cli --test integration client_ts::` starts the API
// on a database of its own and runs this file.

import assert from "node:assert/strict";
import { apiToken, createClient } from "../src/api/index.js";

const baseUrl = process.env.JADPO_API_URL;
const userId = process.env.JADPO_USER_ID;
let token = process.env.JADPO_TOKEN;
if (!baseUrl || !token || !userId) {
  console.error("Set JADPO_API_URL, JADPO_TOKEN and JADPO_USER_ID.");
  process.exit(2);
}

const renewals = [];
const store = {
  get: () => token,
  set: (renewed) => {
    renewals.push(renewed);
    token = renewed;
  },
};
const signedOut = [];
const make = (options = {}) =>
  createClient({
    baseUrl,
    signIn: apiToken(store),
    onSignedOut: (failure) => signedOut.push(failure.code),
    ...options,
  });
const api = make();

const tests = [];
const test = (name, run) => tests.push({ name, run });
const ok = (result) => {
  if (!result.ok) assert.fail(`expected a value, got ${JSON.stringify(result.failure)}`);
  return result.value;
};
const soon = () => new Date(Date.now() + 86_400_000).toISOString();

test("the first answer renews the token, and the client keeps it", async () => {
  const first = token;
  ok(await api.todos.list());
  assert.equal(renewals.length, 1);
  assert.notEqual(token, first);
  ok(await api.todos.list());
  assert.equal(renewals.length, 1, "a renewed token isn't renewed again within the delay");
});

test("a todo is created, read, changed and deleted", async () => {
  const made = ok(await api.todos.create({ input: { title: "Buy milk", due_at: soon() } }));
  assert.equal(made.title, "Buy milk");
  assert.equal(made.status, "open");
  const read = ok(await api.todos.get({ params: { todo_id: made.id } }));
  assert.equal(read.id, made.id);
  const done = ok(await api.todos.update({ params: { todo_id: made.id }, input: { status: "done" } }));
  assert.equal(done.status, "done");
  const gone = await api.todos.delete({ params: { todo_id: made.id } });
  assert.deepEqual(gone, { ok: true, value: undefined });
  const missing = await api.todos.get({ params: { todo_id: made.id } });
  assert.equal(missing.ok, false);
  assert.equal(missing.failure.code, "todo_not_found");
  assert.equal(missing.failure.status, 404);
});

test("a user's own todos", async () => {
  const mine = ok(await api.users.list({ params: { user_id: userId } }));
  assert.equal(mine.id, userId);
  assert.ok(Array.isArray(mine.todos));
});

test("pages follow one another, filtered", async () => {
  for (const title of ["Page one", "Page two", "Page three"]) {
    ok(await api.todos.create({ input: { title } }));
  }
  const first = ok(await api.todos.list({ input: { status: "open", page_size: 2 } }));
  assert.equal(first.items.length, 2);
  assert.ok(first.next, "a second page");
  const second = ok(await api.todos.list({ input: { status: "open", page_size: 2, after: first.next } }));
  assert.ok(second.items.length >= 1);
  const seen = [];
  for await (const page of api.todos.list.pages({ input: { status: "open", page_size: 2 } })) {
    seen.push(...ok(page).items.map((item) => item.id));
  }
  assert.equal(new Set(seen).size, seen.length, "no todo twice");
  assert.ok(seen.length >= 3);
  const none = ok(await api.todos.list({ input: { status: "done" } }));
  assert.ok(none.items.every((item) => item.status === "done"));
});

test("a bad request is invalid_input, with each problem", async () => {
  const refused = await api.todos.create({ input: { title: "" } });
  assert.equal(refused.ok, false);
  assert.equal(refused.failure.code, "invalid_input");
  assert.equal(refused.failure.status, 422);
  assert.ok(refused.failure.details.problems.some((problem) => problem.field === "title"));
});

test("a declared failure is its code", async () => {
  const late = await api.todos.create({ input: { title: "Yesterday", due_at: "2020-01-01T00:00:00Z" } });
  assert.equal(late.ok, false);
  assert.equal(late.failure.code, "due_date_in_past");
});

test("a lost answer is retried with the same key, and makes one todo", async () => {
  const title = `Once only ${Date.now()}`;
  let lost = false;
  const keys = [];
  const losing = make({
    fetch: async (url, init) => {
      if (init.method === "POST") keys.push(init.headers["Idempotency-Key"]);
      const response = await fetch(url, init);
      if (init.method === "POST" && !lost) {
        lost = true;
        throw new TypeError("the connection closed before the answer");
      }
      return response;
    },
  });
  const made = ok(await losing.todos.create({ input: { title } }));
  assert.equal(made.title, title);
  assert.equal(keys.length, 2);
  assert.equal(keys[0], keys[1]);
  const all = [];
  for await (const page of api.todos.list.pages({ input: { page_size: 100 } })) {
    all.push(...ok(page).items);
  }
  assert.equal(all.filter((item) => item.title === title).length, 1);
});

test("a token the API doesn't know is signed out", async () => {
  const stranger = createClient({
    baseUrl,
    signIn: apiToken({ get: () => `jadpo_token_${"0".repeat(64)}`, set: () => {} }),
    onSignedOut: (failure) => signedOut.push(failure.code),
  });
  const refused = await stranger.todos.list();
  assert.equal(refused.ok, false);
  assert.equal(refused.failure.status, 401);
  assert.deepEqual(signedOut, [refused.failure.code]);
});

test("an API that isn't there is a network failure", async () => {
  const nowhere = createClient({ baseUrl: "http://127.0.0.1:9/", signIn: apiToken(store), retries: 0 });
  const got = await nowhere.todos.list();
  assert.equal(got.ok, false);
  assert.equal(got.failure.code, "network");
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
