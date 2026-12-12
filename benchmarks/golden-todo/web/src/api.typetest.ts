// Mistakes the generated client refuses to compile. `tsc --noEmit` checks
// this file: each `@ts-expect-error` fails the check if its line compiles.

import { apiToken, browserSession, createClient, type PageCursor } from "./api/index.js";

const store = { get: () => "token", set: (_token: string) => {} };
const api = createClient({ baseUrl: "http://localhost:3000", signIn: apiToken(store) });

// @ts-expect-error: a client needs its address.
createClient({ signIn: browserSession() });

// @ts-expect-error: a todo's id goes in `params`.
void api.todos.get();

// @ts-expect-error: the id is text.
void api.todos.get({ params: { todo_id: 42 } });

// @ts-expect-error: a new todo needs a title.
void api.todos.create({ input: { due_at: null } });

// @ts-expect-error: a todo is `open` or `done`.
void api.todos.list({ input: { status: "closed" } });

// @ts-expect-error: a cursor comes from a page's `next`, never from text.
void api.todos.list({ input: { after: "eyJpZCI6MX0" } });

declare const elsewhere: PageCursor<"users.list">;
// @ts-expect-error: another route's cursor.
void api.todos.list({ input: { after: elsewhere } });

// @ts-expect-error: there is no such route.
void api.todos.archive;

export async function narrowing() {
  const got = await api.todos.get({ params: { todo_id: "0b1e" } });
  // @ts-expect-error: the value is there only once `ok` says so.
  void got.value.title;
  if (got.ok) {
    const title: string = got.value.title;
    void title;
    return;
  }
  const failure = got.failure;
  if (failure.code === "todo_not_found") {
    const status: number = failure.status;
    void status;
  }
  if (failure.code === "invalid_input") {
    const fields: string[] = failure.details.problems.map((problem) => problem.field);
    void fields;
  }
  // @ts-expect-error: `todos.get` never fails with `due_date_in_past`.
  if (failure.code === "due_date_in_past") return;

  const page = await api.todos.list();
  if (page.ok && page.value.next) {
    // The page's own cursor is the next page's `after`.
    void api.todos.list({ input: { after: page.value.next } });
  }
  for await (const each of api.todos.list.pages({ input: { status: "open" } })) {
    if (!each.ok) break;
    void each.value.items.length;
  }
}
