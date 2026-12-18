import { useEffect, useState, type FormEvent } from "react";
import type { PageCursor, TodoStatus, TodoView, TodosListFailure } from "./api/index.js";
import { api, tokenStore } from "./client.js";
import { useCall } from "./useCall.js";

type Filter = "all" | TodoStatus;

/** What a person reads for a failure: the API's own message, or what to do. */
function said(failure: { code: string; message: string }): string {
  if (failure.code === "network") return "The API couldn't be reached. Check `jadpo dev` is running.";
  if (failure.code === "unexpected") return "The API answered with something this page can't read.";
  return failure.message;
}

export function App() {
  const [token, setToken] = useState(tokenStore.get());
  useEffect(() => {
    const signedOut = () => setToken(null);
    window.addEventListener("signed-out", signedOut);
    return () => window.removeEventListener("signed-out", signedOut);
  }, []);
  if (!token) {
    return (
      <SignIn
        onSignedIn={(given) => {
          tokenStore.set(given);
          setToken(given);
        }}
      />
    );
  }
  return (
    <Todos
      onSignOut={() => {
        tokenStore.clear();
        setToken(null);
      }}
    />
  );
}

function SignIn({ onSignedIn }: { onSignedIn: (token: string) => void }) {
  const [token, setToken] = useState("");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (token.trim()) onSignedIn(token.trim());
  };
  return (
    <main className="page">
      <h1>Todos</h1>
      <form className="sign-in" onSubmit={submit}>
        <label htmlFor="token">API token</label>
        <input
          id="token"
          type="password"
          autoComplete="off"
          value={token}
          onChange={(event) => setToken(event.target.value)}
        />
        <p className="hint">
          Run <code>jadpo dev token &lt;user-id&gt;</code> beside the app for one.
        </p>
        <button type="submit" disabled={!token.trim()}>
          Sign in
        </button>
      </form>
    </main>
  );
}

function Todos({ onSignOut }: { onSignOut: () => void }) {
  const [filter, setFilter] = useState<Filter>("all");
  const [round, setRound] = useState(0);
  const [more, setMore] = useState<TodoView[]>([]);
  const [next, setNext] = useState<PageCursor<"todos.list"> | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const status = filter === "all" ? undefined : filter;
  const first = useCall(
    (signal) => api.todos.list({ input: { status, page_size: 20 }, signal }),
    [status, round],
  );
  useEffect(() => {
    setMore([]);
    setNext(first.status === "done" ? first.value.next : null);
  }, [first]);
  const reload = () => setRound((n) => n + 1);
  const run = async (call: Promise<{ ok: boolean; failure?: { code: string; message: string } }>) => {
    setProblem(null);
    const result = await call;
    if (!result.ok && result.failure) setProblem(said(result.failure));
    else reload();
  };
  const loadMore = async () => {
    if (!next) return;
    const page = await api.todos.list({ input: { status, page_size: 20, after: next } });
    if (!page.ok) return setProblem(said(page.failure));
    setMore((shown) => [...shown, ...page.value.items]);
    setNext(page.value.next);
  };
  const items = first.status === "done" ? [...first.value.items, ...more] : [];
  return (
    <main className="page">
      <header className="top">
        <h1>Todos</h1>
        <button type="button" className="quiet" onClick={onSignOut}>
          Sign out
        </button>
      </header>
      <AddTodo onAdd={(title, due) => run(api.todos.create({ input: { title, due_at: due } }))} />
      <fieldset className="filter">
        <legend>Show</legend>
        {(["all", "open", "done"] as const).map((value) => (
          <label key={value}>
            <input
              type="radio"
              name="filter"
              value={value}
              checked={filter === value}
              onChange={() => setFilter(value)}
            />
            {value === "all" ? "All" : value === "open" ? "Open" : "Done"}
          </label>
        ))}
      </fieldset>
      {problem && (
        <p className="problem" role="alert">
          {problem}
        </p>
      )}
      <List
        state={first}
        items={items}
        onToggle={(todo) =>
          run(
            api.todos.update({
              params: { todo_id: todo.id },
              input: { status: todo.status === "done" ? "open" : "done" },
            }),
          )
        }
        onDelete={(todo) => run(api.todos.delete({ params: { todo_id: todo.id } }))}
      />
      {next && first.status === "done" && (
        <button type="button" className="quiet more" onClick={() => void loadMore()}>
          Show more
        </button>
      )}
    </main>
  );
}

function AddTodo({ onAdd }: { onAdd: (title: string, due: string | null) => Promise<void> }) {
  const [title, setTitle] = useState("");
  const [due, setDue] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    await onAdd(title.trim(), due ? new Date(due).toISOString() : null);
    setBusy(false);
    setTitle("");
    setDue("");
  };
  return (
    <form className="add" onSubmit={(event) => void submit(event)}>
      <label htmlFor="title">New todo</label>
      <input id="title" value={title} maxLength={200} onChange={(event) => setTitle(event.target.value)} />
      <label htmlFor="due">Due</label>
      <input id="due" type="datetime-local" value={due} onChange={(event) => setDue(event.target.value)} />
      <button type="submit" disabled={busy || !title.trim()}>
        Add
      </button>
    </form>
  );
}

function List({
  state,
  items,
  onToggle,
  onDelete,
}: {
  state: { status: "loading" } | { status: "done" } | { status: "failed"; failure: TodosListFailure };
  items: TodoView[];
  onToggle: (todo: TodoView) => void;
  onDelete: (todo: TodoView) => void;
}) {
  if (state.status === "loading") {
    return (
      <p className="quiet-text" aria-busy="true">
        Loading todos…
      </p>
    );
  }
  if (state.status === "failed") {
    return (
      <p className="problem" role="alert">
        {said(state.failure)}
      </p>
    );
  }
  if (items.length === 0) {
    return <p className="quiet-text">Nothing here. Add a todo above.</p>;
  }
  return (
    <ul className="todos">
      {items.map((todo) => (
        <li key={todo.id} className={todo.status === "done" ? "done" : undefined}>
          <label>
            <input type="checkbox" checked={todo.status === "done"} onChange={() => onToggle(todo)} />
            <span className="title">{todo.title}</span>
          </label>
          {todo.due_at && (
            <time dateTime={todo.due_at}>
              {new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" }).format(
                new Date(todo.due_at),
              )}
            </time>
          )}
          <button type="button" className="quiet" onClick={() => onDelete(todo)} aria-label={`Delete ${todo.title}`}>
            Delete
          </button>
        </li>
      ))}
    </ul>
  );
}
