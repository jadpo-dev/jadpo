# A project and your first route
<!-- topic: learn-first-route -->

By the end of this page you'll send a todo to your own app with `curl`,
and the app will send it back as JSON. It won't store the todo yet. That
comes on page 4.

You need the `todo-app` folder that `jadpo new` made on page 1. In it,
you will:

1. delete the starter code;
2. describe the JSON that comes in and goes out;
3. write an action, the code that does the work;
4. add a route, so an HTTP request can reach the action;
5. say who may run the action;
6. run the app and send it a request.

## Delete the starter code

`jadpo new` wrote a small example app. You'll write your own version of
each part, so delete the example. Run this inside `todo-app/`:

```sh
rm -r domains/hello api policy.jadpo
jadpo check
```

```text
checked: 2 files
```

The two Jadpo files left, `app.jadpo` and `config.jadpo`, hold settings. You don't need to change either on this page. [The rest of the
project folder](#the-rest-of-the-project-folder), at the end, says what
they and the other files are for.

## Where your code goes

Your code goes in domains. A domain is a folder for one part of your
app's business. A shop might have `orders` and `billing`. This app has
one domain, `todos`, and you'll write four files in it:

```text
todo-app/
  domains/
    todos/
      types/new_todo.jadpo
      types/todo_view.jadpo
      actions/add_todo.jadpo
      routes/todos.jadpo
```

The folder names `types`, `actions` and `routes` are fixed. Each file
holds one declaration, such as one type or one action, and is named after
it, in lower case with underscores. The type `NewTodo` goes in
`new_todo.jadpo`.

Above each code block is the path of the file it goes in, starting from
`todo-app/`. Create the file at that path and copy the block into it.

## Describe what comes in and what goes out

A type describes the shape of some data: a name, and the fields it has.
You need two. The first is the JSON a caller sends.

`domains/todos/types/new_todo.jadpo`:

```jadpo check project=learn-todo-02 file=domains/todos/types/new_todo.jadpo
/// What a caller sends to add a todo.
type NewTodo = Input {
    title: Text
}
```

| Line | What it does |
|---|---|
| `/// What a caller sends…` | Describes the type. Your editor and the generated API description show it. |
| `type NewTodo = Input {` | Names the type. `Input` means a request may send it. |
| `title: Text` | Gives it one field, `title`, which holds text. |

The second type is the JSON your app sends back. `Output` means a
response may send it, and `Bool` is `true` or `false`.

`domains/todos/types/todo_view.jadpo`:

```jadpo check project=learn-todo-02 file=domains/todos/types/todo_view.jadpo
/// A todo, as the app sends it back.
type TodoView = Output {
    title: Text
    done: Bool
}
```

A title can be any text for now. Page 3 adds rules, such as a maximum
length.

## Write an action

An action is a piece of your app's work, written much like a TypeScript
function. This one takes a new todo and returns it, marked as not done.

`domains/todos/actions/add_todo.jadpo`:

```jadpo check project=learn-todo-02 file=domains/todos/actions/add_todo.jadpo
use todos/types { NewTodo, TodoView }

/// Adds a todo. For now it only sends the todo back.
action add_todo(input: NewTodo) -> TodoView {
    return TodoView {
        title: input.title
        done: false
    }
}
```

| Line | What it does |
|---|---|
| `use todos/types { NewTodo, TodoView }` | Brings in the two types from the `types/` folder of the `todos` domain. Built-in names, such as `Text`, don't need this. |
| `action add_todo(input: NewTodo) -> TodoView {` | Names the action. It takes one value, `input`, which is a `NewTodo`, and returns a `TodoView`. |
| `return TodoView {` | Builds a `TodoView` and returns it. |
| `title: input.title` | Copies the title from the todo that came in. |
| `done: false` | Marks the todo as not done. |

## Add a route

A route lets an HTTP request run an action. Routes whose paths start the
same way go together in one file, called a group.

`domains/todos/routes/todos.jadpo`:

```jadpo check project=learn-todo-02 file=domains/todos/routes/todos.jadpo
use todos/types { NewTodo, TodoView }
use todos/actions { add_todo }

/// The todo list.
routes Todos {
    prefix: /todos

    /// Adds a todo.
    POST / {
        authentication: RouteAuthentication.none
        input: NewTodo
        output: TodoView
        run: add_todo(input)
    }
}
```

| Line | What it does |
|---|---|
| `use todos/actions { add_todo }` | Brings in the action, as the line above it brings in the types. |
| `routes Todos {` | Starts a group of routes, named `Todos`. |
| `prefix: /todos` | Starts every path in the group with `/todos`. |
| `POST / {` | Adds a route for `POST` requests. With the prefix, its path is `/todos`. |
| `authentication: RouteAuthentication.none` | Lets people call the route without signing in. |
| `input: NewTodo` | Checks the request's JSON body against `NewTodo` before the action runs. |
| `output: TodoView` | Sends the result as a `TodoView`. |
| `run: add_todo(input)` | Runs the action with the checked body. |

If you leave out `authentication:`, a route answers only people who are
signed in. This app has no sign-in yet, so it needs the line for now.
Page 10 adds signed-in users and takes the line out.

## Say who may run the action

Ask `jadpo` to check the project:

```sh
jadpo check
```

```text
Wrote api/main.jadpo_record

error: `POST /todos` runs `add_todo`, which nobody may call
 --> domains/todos/routes/todos.jadpo:9:5
  |
9 |     POST / {
  |     ^^^^^^ reaches no entity
  reason: An action takes its permission from the entities it reaches, and `add_todo` reaches none, so it is refused to everyone unless root `policy { }` lists who may call it under `actions:`.
  next: List `todos.add_todo: [...]` under `actions:` in `policy.jadpo` (human)
  rule: policy.effect_ungranted
  help: https://jadpo.dev/docs/errors/policy.effect_ungranted

check failed: 1 error, 6 files
```

This error is expected. In Jadpo, nobody may run an action until your app
says who may, and you haven't said yet.

The `next:` line tells you the fix: list the action in `policy.jadpo`. It
ends with `(human)` because who may run an action is your decision, so a
coding agent stops here and asks you.

For now, let anyone add a todo. Create `policy.jadpo` next to
`app.jadpo`.

`policy.jadpo`:

```jadpo check project=learn-todo-02 file=policy.jadpo
use todos

policy {
    actions: {
        todos.add_todo: [Access.public]
    }
}
```

| Line | What it does |
|---|---|
| `use todos` | Brings in the whole `todos` domain, so you can write `todos.add_todo`. |
| `policy {` | Starts the permission rules for the whole app. |
| `actions: {` | Starts the list of actions and who may run each one. |
| `todos.add_todo: [Access.public]` | Lets anyone run `add_todo`. |

You've now opened the app in two places, and a request needs both. The
route's `authentication:` decides whether a caller must be signed in.
Policy decides whether that caller may run the action. They are separate
because an action can also run without a request, such as on a schedule,
and policy still applies then.

The error also mentions entities. An entity is a kind of stored record,
and most actions get their permission from the ones they use. `add_todo`
stores nothing yet, so it needs its own line. Page 4 moves this rule onto
the stored todo.

## Check it again

```sh
jadpo check
jadpo fmt
```

```text
Wrote access.jadpo_record

checked: 7 files

next: git diff  shows what it wrote, to commit with the code
formatted: 7 unchanged
```

The project has no errors now. `jadpo fmt` puts every file into Jadpo's
one code layout, and adds or removes `use` lines to match what the file
uses. Run it whenever you've edited a file.

`jadpo check` also wrote two files, called records. Commit them with your
code, and never edit them by hand:

- `api/main.jadpo_record` lists what your API's clients can see: its
  routes, their fields and their statuses.
- `access.jadpo_record` lists who may do what. Page 12 reads it.

When a change affects either one, a reviewer sees it in the diff.
`jadpo check` updates them on your machine. In CI it doesn't write the
API record, and fails if that record is out of date.

This is the API record it wrote, for you to read, not to copy.

`api/main.jadpo_record` (written by `jadpo check`):

```jadpo check project=learn-todo-02 file=api/main.jadpo_record
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

GET /openapi.json
    generated openapi
    authentication none
    status 200

POST /todos
    authentication none
    input NewTodo (body)
    output TodoView
    status 200

input NewTodo
    title: Text

output TodoView
    done: Bool
    title: Text
```

It lists two routes. You wrote `POST /todos`. Jadpo added
`GET /openapi.json`, which serves an OpenAPI description of your API that
you can open in any OpenAPI viewer or generate a client from. The record
is called `main` because that is the name of an app's API when you
haven't named one.

## Run the app and send it a todo

Start the app:

```sh
jadpo dev
```

```text
jadpo dev, started 21:06:47
listening on http://localhost:3000
    routes   2 routes
    console  http://localhost:3001 · what each request did
serving: saves reload, press ctrl-c to quit
```

Leave it running. It reloads each time you save a file. In another
terminal, add a todo:

```sh
curl -i -X POST http://localhost:3000/todos \
  -H 'content-type: application/json' \
  -d '{"title": "Buy milk"}'
```

```text
HTTP/1.1 200 OK
content-type: application/json
x-request-id: req_6089fae44fe4cb29
content-length: 33
date: Thu, 29 Oct 2026 21:07:14 GMT

{"title":"Buy milk","done":false}
```

The last line is your todo, sent back as a `TodoView`.

## See a bad request refused

Send another request, with `title` spelt wrong:

```sh
curl -i -X POST http://localhost:3000/todos \
  -H 'content-type: application/json' \
  -d '{"titel": "Buy milk"}'
```

```text
HTTP/1.1 422 Unprocessable Entity
content-type: application/json
x-request-id: req_6b1ec7d0df1524b8
content-length: 210
date: Thu, 29 Oct 2026 21:07:14 GMT

{"error":{"code":"invalid_input","message":"Request input is invalid.","request_id":"req_6b1ec7d0df1524b8","details":{"problems":[{"field":"title","rule":"required"},{"field":"titel","rule":"unknown_field"}]}}}
```

The app refused it with a 422, and `add_todo` never ran. You wrote no
code for this. The route says its input is a `NewTodo`, so Jadpo refuses
a body that has no `title`, or that has a field `NewTodo` doesn't.

Every error your app sends has this shape: an `error` with a `code`, a
`message`, a `request_id` and any `details`.

The first terminal now shows a line for each request. Each line starts
with the beginning of the `request_id`, so you can match it to its
response:

```text
req_6089  POST /todos                        200   11 ms   127.0.0.1
req_6b1e  POST /todos                        422 invalid_input   0 ms   127.0.0.1
```

Press ctrl-c to stop the app.

Next, on page 3, you give the todo's title rules, so the app refuses an
empty or very long one.

## The rest of the project folder

You don't need this to carry on. It says what the other files
`jadpo new` wrote are for.

| File | What it's for |
|---|---|
| `app.jadpo` | Settings for the whole app. `jadpo` finds your project by looking for this file. |
| `config.jadpo` | Settings the app reads from its environment. It has none until page 9. |
| `build/` | Reports `jadpo` writes. `.gitignore` keeps them out of git. |
| `.gitattributes` | Keeps the files Jadpo generates readable in a diff. |
| `AGENTS.md` | Tells a coding agent what Jadpo is and where its docs are. |
| `.github/workflows/jadpo.yml` | Runs every check, test and build each time you push to GitHub. |

`app.jadpo` (written by `jadpo new`):

```jadpo check project=learn-todo-02 file=app.jadpo
application {
    jadpo: "X.Y"
}

suggestions {
    project_token: "e305757434158f902ea271ba8a8b9379"
}
```

`jadpo: "X.Y"` is the Jadpo release line your app is written for. Yours
shows real numbers, from the `jadpo` you installed. Later pages leave
this line out when they show `app.jadpo`, so keep yours. `project_token`
is random, and different in your project. It is all Jadpo's makers learn
about your project if you ever share
[suggestions](../language/14-tooling.md#suggestions) with them.

`config.jadpo` (written by `jadpo new`):

```jadpo check project=learn-todo-02 file=config.jadpo
// The settings the app reads from its environment, one field each.

config {}
```
