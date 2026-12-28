# Call your API from a web app
<!-- topic: guide-call-your-api-from-a-web-app -->

By the end of this guide a React app will list the todos in your
API, through a client that Jadpo writes for you. The client has a
function for each route, with its input, its answer and its failures typed, so
a typo in a field or a failure you forgot to handle shows in your editor rather
than in production.

The API is in a folder of its own, `todo-api/`, and the web app is a React
app in `web/`, beside it, made with Vite or any other bundler.

## The API

The API lists todos a page at a time and adds one. Its files are below, and
[Build an API](01-build-an-api.md) and [Query records](03-query-records.md)
say how each part works.

```jadpo check project=guide-web-client file=app.jadpo hidden
application {}
```

A todo is a stored record, an entity, that anyone may add and read:

`todo-api/domains/todos/entities/todo.jadpo`:

```jadpo check project=guide-web-client file=domains/todos/entities/todo.jadpo
/// Something to do.
entity Todo {
    id: Uuid
    title: Text {
        min_length: 1
        max_length: 200
    }
    done: Bool
    added_at: Instant {
        generated: Generated.on_create
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

What the API sends for a todo:

`todo-api/domains/todos/types/todo_view.jadpo`:

```jadpo check project=guide-web-client file=domains/todos/types/todo_view.jadpo
use todos/entities { Todo }

/// A todo, as the API sends it.
type TodoView = Output {
    pick: [Todo.id, Todo.title, Todo.done]
}
```

What adding one takes:

`todo-api/domains/todos/types/new_todo.jadpo`:

```jadpo check project=guide-web-client file=domains/todos/types/new_todo.jadpo
use todos/entities { Todo }

/// What adding a todo takes.
type NewTodo = Input {
    title: Todo.title
}
```

What a caller may ask for when listing them, with the page size and the cursor of the page before:

`todo-api/domains/todos/types/todo_filter.jadpo`:

```jadpo check project=guide-web-client file=domains/todos/types/todo_filter.jadpo
use todos/entities { Todo }

/// What a caller may ask for when listing todos.
type TodoFilter = Input {
    done: Todo.done {
        optional: true
    }
    page_size: PageSize {
        default: 25
    }
    after: PageCursor {
        optional: true
    }
}
```

The list, newest first:

`todo-api/domains/todos/queries/list_todos.jadpo`:

```jadpo check project=guide-web-client file=domains/todos/queries/list_todos.jadpo
use todos/entities { Todo }
use todos/types { TodoFilter, TodoView }

/// Todos, newest first, a page at a time.
query list_todos(filter: TodoFilter) -> Page<TodoView> {
    from: Todo
    where_present: Todo.done == filter.done
    order: [Todo.added_at desc]
    page: {
        size: filter.page_size
        after: filter.after
    }
}
```

Adding one:

`todo-api/domains/todos/actions/add_todo.jadpo`:

```jadpo check project=guide-web-client file=domains/todos/actions/add_todo.jadpo
use todos/entities { Todo }
use todos/types { NewTodo, TodoView }

/// Adds a todo.
action add_todo(input: NewTodo) -> TodoView {
    var todo: Todo = Todo.create {
        set: {
            title: input.title
            done: false
        }
    }
    return TodoView {
        id: todo.id
        title: todo.title
        done: todo.done
    }
}
```

And the routes that serve them:

`todo-api/domains/todos/routes/todos.jadpo`:

```jadpo check project=guide-web-client file=domains/todos/routes/todos.jadpo
use todos/types { NewTodo, TodoFilter, TodoView }
use todos/actions { add_todo }
use todos/queries { list_todos }

/// The list of things to do.
routes Todos {
    prefix: /todos

    /// Lists todos, newest first.
    GET / {
        authentication: RouteAuthentication.none
        input: TodoFilter
        output: Page<TodoView>
        run: list_todos(input)
    }

    /// Adds a todo.
    POST / {
        authentication: RouteAuthentication.none
        input: NewTodo
        output: TodoView
        run: add_todo(input)
    }
}
```

## Write the client

In the web app, give the command the API's folder and a folder of the
client's own:

```sh
jadpo client ts ../todo-api --out src/api
```

```text
Wrote the TypeScript client to src/api
    from      ../../../todo-api
    api       main
    contract  59d372079f54

client written: 3 routes, 6 files
```

It reads the OpenAPI document `jadpo check` writes for the API, so the
client says exactly what the API does, and the third route is the one that
serves that document. It writes plain JavaScript with
TypeScript declarations beside it, and nothing to install:

```text
src/api/
  package.json         "type": "module", no dependencies
  index.js             createClient and a function for each route
  index.d.ts           their types
  runtime.js           requests, retries, sign-in and pages, the same in every client
  runtime.d.ts
  jadpo-client.json    where it came from, and each file's digest
```

Commit the folder with the web app, and never edit it: the next run writes
it again. An API whose failures have wording for people adds
`failures/<locale>.json` too.

## Call a route

Make the client once, in a file the rest of the web app imports.

`web/src/client.ts`:

```ts
import { createClient } from "./api/index.js";

export const api = createClient({ baseUrl: new URL("/api/", location.origin) });
```

`baseUrl` is the API's address, here `/api/` on the site the page came from.

Each route is a function, grouped by its route group. A call never throws. It
resolves to `{ ok: true, value }`, or to `{ ok: false, failure }`, and
TypeScript makes you check which before you read either:

```ts
const added = await api.todos.create({ input: { title: "Buy milk" } });
if (added.ok) {
  console.log(added.value.id);
} else if (added.failure.code === "invalid_input") {
  console.log(added.failure.details.problems);
} else {
  console.log(added.failure.message);
}
```

| Line | What it does |
|---|---|
| `const added = await api.todos.create({ input: { title: "Buy milk" } });` | Calls `POST /todos`. `input:` is the route's input, and a path's placeholders would go in `params:`. |
| `if (added.ok) {` | Checks that it worked, which gives you `added.value`, the todo. |
| `} else if (added.failure.code === "invalid_input") {` | Picks out one failure. TypeScript then knows it has `details`. |
| `console.log(added.failure.message);` | Handles the rest, since every failure has a `message`. |

A failure's `code` is one of those the route can fail with, as the API
declares them, or one of three others: `invalid_input` for a request the API
refused, `network` when no answer came, and `unexpected` for an answer the
client can't read.

A list comes a page at a time, as `{ items, next }`. Pass `next` back as
`after` for the following page, or let `.pages()` follow them for you:

```ts
for await (const page of api.todos.list.pages({ input: { done: false } })) {
  if (!page.ok) break;
  show(page.value.items);
}
```

## Call it from React

The client is plain functions, so a component calls one in an effect. A
small hook keeps each call's state and stops the request when the
component goes:

`web/src/useCall.ts`:

```ts
import { useEffect, useState } from "react";
import type { Result } from "./api/index.js";

export type CallState<T, F> =
  | { status: "loading" }
  | { status: "done"; value: T }
  | { status: "failed"; failure: F };

export function useCall<T, F>(
  call: (signal: AbortSignal) => Promise<Result<T, F>>,
  deps: readonly unknown[],
): CallState<T, F> {
  const [state, setState] = useState<CallState<T, F>>({ status: "loading" });
  useEffect(() => {
    const controller = new AbortController();
    setState({ status: "loading" });
    void call(controller.signal).then((result) => {
      if (controller.signal.aborted) return;
      setState(result.ok ? { status: "done", value: result.value } : { status: "failed", failure: result.failure });
    });
    return () => controller.abort();
  }, deps);
  return state;
}
```

| Line | What it does |
|---|---|
| `export type CallState<T, F> =` | Lists the three states a call can be in: loading, done with a value, or failed with a failure. |
| `call: (signal: AbortSignal) => Promise<Result<T, F>>,` | Takes the call to make. `Result` is the client's type for what a call resolves to. |
| `const controller = new AbortController();` | Makes the signal that can stop the request. |
| `void call(controller.signal).then((result) => {` | Makes the call, and keeps its answer in the state. |
| `return () => controller.abort();` | Stops the request when the component goes, or when `deps` change. |

A component then handles each of the three states:

`web/src/Todos.tsx`:

```tsx
import { api } from "./client.js";
import { useCall } from "./useCall.js";

export function Todos() {
  const todos = useCall((signal) => api.todos.list({ input: { done: false }, signal }), []);
  if (todos.status === "loading") return <p>Loading…</p>;
  if (todos.status === "failed") return <p role="alert">{todos.failure.message}</p>;
  return (
    <ul>
      {todos.value.items.map((todo) => (
        <li key={todo.id}>{todo.title}</li>
      ))}
    </ul>
  );
}
```

### With TanStack Query

TanStack Query caches answers and refetches them for you. It expects a
query to throw when it fails, so pass the failure on as the error:

```tsx
import { useQuery } from "@tanstack/react-query";
import { api } from "./client.js";

export function useTodos(done?: boolean) {
  return useQuery({
    queryKey: ["todos", done],
    queryFn: async ({ signal }) => {
      const page = await api.todos.list({ input: { done }, signal });
      if (!page.ok) throw page.failure;
      return page.value;
    },
  });
}
```

`queryKey` names the cached answer, `signal` lets TanStack Query stop the
request, and `throw page.failure` is what makes the failure the query's error.

A mutation does the same with `api.todos.create`. Each write the client
sends carries an `Idempotency-Key`, and a retry sends the same one, so a
write retried after a lost answer still adds one todo.

## Sign in

A client signs in the way its app does, with `signIn:`.

- `browserSession()` for a web page: the browser sends the session's
  cookie, and the client adds the token that guards each write from other
  sites.
- `apiToken({ get, set })` for a desktop or mobile app: the client sends
  the token, and calls `set` with each renewed one the API sends back.

```ts
import { browserSession, createClient } from "./api/index.js";

export const api = createClient({
  baseUrl: new URL("/api/", location.origin),
  signIn: browserSession(),
  onSignedOut: () => location.assign("/sign-in"),
});
```

`signIn: browserSession()` is all a web page needs. `onSignedOut` runs when the
API refuses a call for want of sign-in, here sending the person to the sign-in
page. The call itself still gives a failure like any other.

A web app served from another origin than
the API's, such as Vite's `http://localhost:5173`, needs that origin in the
API's `allowed_origins:`
([Calls from another origin](../language/07-http.md#calls-from-another-origin)),
or a proxy in its development server that sends `/api` to the API.

## Keep it up to date

When the API changes, write the client again with the same command. Where
the web app and the API share a repository, `jadpo check` in the API says
when it is due:

```text
alert: The TypeScript client in `../web/src/api` is out of date: the API `main` has changed since it was written, and `jadpo client ts . --api main --out ../web/src/api` writes it again
```

It refuses a client edited by hand. Put what you would have changed in
code of the web app's own, beside the client.

## Read more

[A TypeScript client](../language/07-http.md#a-typescript-client),
[`jadpo client`](../language/14-tooling.md#jadpo-client),
[Idempotent writes](../language/07-http.md#idempotent-writes) and
[How failures reach the client](../language/07-http.md#how-failures-reach-the-client).
