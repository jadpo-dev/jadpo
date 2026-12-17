//! Caches over real HTTP (area 5, "Caches"; area 6, "Where a read comes
//! from"; area 7, "Write revisions"; chunk Q9): `jadpo dev` keeps a
//! query's cache in its own memory, against live PostgreSQL. A display
//! read is served from its cache, so a change made behind the app's back
//! isn't seen; a request carrying a later revision skips it and keeps what
//! it read instead; a write answers with its revision as a header and a
//! cookie, and clears every cached result that reads what it changed, a
//! list's and one record's alike. What a change clears (chunk Q15): area
//! 5's projects run with records, each cached read served or not as the
//! page says; under `jadpo dev`, a change to a product leaves another
//! category's page served from its cache, a move clears both, an action
//! that rolls back clears nothing and a cascade clears every page; a
//! change to one record leaves another's copy; and two moves of one
//! product racing each read, in their own statement, the category the
//! other left it in.

use std::path::{Path, PathBuf};

use super::http::{Dev, jadpo, tempdir, write};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    connections: {\n        cache: {\n            driver: Driver.redis\n            url: config.redis_url\n        }\n    }\n}\n",
    ),
    ("config.jadpo", "config {\n    redis_url: RedisUrl\n}\n"),
    (
        "domains/planning/actions/create_todo.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoTitle, TodoView }

action create_todo(input: CreateTodo) -> TodoView {
    var todo: Todo = Todo.create {
        set: {
            title: input.title
        }
    }
    return TodoView {
        id: todo.id
        title: todo.title
    }
}

/// What creating a todo takes.
type CreateTodo = Input {
    title: TodoTitle
}
"#,
    ),
    (
        "domains/planning/actions/rename_todo.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoTitle, TodoView }
use planning/failures { TodoNotFound }

action rename_todo(todo_id: Todo.id, input: RenameTodo) fails TodoNotFound -> TodoView {
    var todo: Todo = attempt Todo.update(todo_id) {
        set: {
            title: input.title
        }
    }
    return TodoView {
        id: todo.id
        title: todo.title
    }
}

/// What renaming a todo takes.
type RenameTodo = Input {
    title: TodoTitle
}
"#,
    ),
    (
        "domains/planning/entities/todo.jadpo",
        r#"use planning/types { TodoTitle }

entity Todo {
    id: Uuid
    title: TodoTitle

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }
}
"#,
    ),
    (
        "domains/planning/failures/todo_not_found.jadpo",
        r#"use planning/entities { Todo }

type TodoNotFound = Failure {
    kind: FailureKind.not_found
    message: "Todo not found."
    client: {
        todo_id: Todo.id
    }
}
"#,
    ),
    (
        "domains/planning/queries/find_todo.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoView }
use planning/failures { TodoNotFound }

query find_todo(todo_id: Todo.id) fails TodoNotFound -> TodoView {
    from: Todo
    where: Todo.id == todo_id
    missing: TodoNotFound {
        todo_id: todo_id
    }
    cache: {
        store: cache
        keep: 10m
    }
}
"#,
    ),
    (
        "domains/planning/queries/list_todos.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoView }

/// Todos, by title.
query list_todos() -> List<TodoView> {
    from: Todo
    order: [Todo.title asc]
    limit: 20
    cache: {
        store: cache
        keep: 1h
    }
}
"#,
    ),
    (
        "domains/planning/routes/todos.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoView }
use planning/actions { CreateTodo, RenameTodo, create_todo, rename_todo }
use planning/queries { find_todo, list_todos }

/// Todos: making one, renaming it and reading them back.
routes Todos {
    prefix: /todos

    /// Creates a todo.
    POST / {
        authentication: RouteAuthentication.none
        input: CreateTodo
        output: TodoView
        status: SuccessStatus.created
        run: create_todo(input)
    }

    /// Todos, by title.
    GET / {
        authentication: RouteAuthentication.none
        output: List<TodoView>
        run: list_todos()
    }

    /// One todo.
    GET /{todo_id: Todo.id} {
        authentication: RouteAuthentication.none
        output: TodoView
        run: find_todo(todo_id)
    }

    /// Renames a todo.
    PATCH /{todo_id: Todo.id} {
        authentication: RouteAuthentication.none
        input: RenameTodo
        output: TodoView
        run: rename_todo(todo_id, input)
    }
}
"#,
    ),
    (
        "domains/planning/types/todo_title.jadpo",
        r#"type TodoTitle = Text {
    min_length: 1
    max_length: 200
}
"#,
    ),
    (
        "domains/planning/types/todo_view.jadpo",
        r#"use planning/entities { Todo }

/// A todo as clients see it.
type TodoView = Output {
    pick: [Todo.id, Todo.title]
}
"#,
    ),
];

/// The project, migrated and recorded, checking cleanly, its Redis address
/// one no one listens at, which `jadpo dev` never asks.
fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("caches");
    let root = dir.path().to_path_buf();
    for (path, text) in FILES {
        write(&root, path, text);
    }
    write(&root, ".env.local", "REDIS_URL=redis://127.0.0.1:9\n");
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"][..],
        &["check"][..],
    ] {
        let ran = jadpo(&root, args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
    }
    (dir, root)
}

/// Renames todo `id` to `title` behind the app's back, as another program
/// writing to its database would.
fn renamed_behind(url: &str, id: &str, title: &str) {
    let rows = crate::deployable::rows(
        url,
        &format!(
            "UPDATE \"todo\" SET \"title\" = '{title}' WHERE \"id\" = '{id}' RETURNING \"title\""
        ),
    );
    assert_eq!(rows.len(), 1, "{rows:?}");
}

fn title(dev: &Dev, path: &str, headers: &[(&str, &str)]) -> String {
    let read = dev.send("GET", path, headers, "");
    assert_eq!(read.status, 200, "{read:?}");
    let json = read.json();
    let one = if json.is_array() { &json[0] } else { &json };
    one["title"].as_str().expect("a title").to_string()
}

#[test]
fn a_display_read_is_served_from_its_cache_until_a_change_clears_it() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    let dev = Dev::start(&root);
    let created = dev.send("POST", "/todos", &[], r#"{"title":"Buy milk"}"#);
    assert_eq!(created.status, 201, "{created:?}");
    // A write's revision, as a header and as a cookie lasting the longest
    // `keep:`, an hour.
    let revision: i64 = created
        .header("jadpo-revision")
        .expect("a revision")
        .parse()
        .expect("a number");
    let cookie = created
        .headers("set-cookie")
        .into_iter()
        .find(|cookie| cookie.starts_with("jadpo_revision="))
        .expect("a revision cookie")
        .to_string();
    assert_eq!(
        cookie,
        format!(
            "jadpo_revision={revision}; Path=/; Max-Age=3600; HttpOnly; Secure; SameSite=Strict"
        )
    );
    let id = created.json()["id"].as_str().expect("an id").to_string();
    let one = format!("/todos/{id}");

    // Read once, then kept: a change behind the app's back isn't seen.
    assert_eq!(title(&dev, &one, &[]), "Buy milk");
    assert_eq!(title(&dev, "/todos", &[]), "Buy milk");
    renamed_behind(dev.url(), &id, "Buy oat milk");
    assert_eq!(title(&dev, &one, &[]), "Buy milk", "served from the cache");
    assert_eq!(
        title(&dev, "/todos", &[]),
        "Buy milk",
        "served from the cache"
    );
    // A revision kept before the entry was read is older than it.
    let older = revision.to_string();
    assert_eq!(title(&dev, &one, &[("Jadpo-Revision", &older)]), "Buy milk");

    // A request carrying a later revision skips the cache, by header or by
    // cookie, and keeps what it read for everyone after it.
    let later = (revision + 3_600_000).to_string();
    assert_eq!(
        title(&dev, &one, &[("Jadpo-Revision", &later)]),
        "Buy oat milk"
    );
    assert_eq!(title(&dev, &one, &[]), "Buy oat milk");
    let cookie = format!("jadpo_revision={later}");
    assert_eq!(
        title(&dev, "/todos", &[("Cookie", &cookie)]),
        "Buy oat milk"
    );

    // A write through the app clears every cached result reading todos.
    renamed_behind(dev.url(), &id, "Stale");
    assert_eq!(title(&dev, &one, &[]), "Buy oat milk");
    let renamed = dev.send("PATCH", &one, &[], r#"{"title":"Buy cream"}"#);
    assert_eq!(renamed.status, 200, "{renamed:?}");
    assert!(renamed.header("jadpo-revision").is_some(), "{renamed:?}");
    assert_eq!(title(&dev, &one, &[]), "Buy cream");
    assert_eq!(title(&dev, "/todos", &[]), "Buy cream");
    // A read sends no revision back.
    let read = dev.send("GET", &one, &[], "");
    assert!(read.header("jadpo-revision").is_none(), "{read:?}");
}

/// A project whose queries' caches name what isn't a cache, or keep their
/// entries too long, is refused where each is written.
#[test]
fn a_cache_names_a_cache_and_keeps_for_a_day_at_most() {
    let dir = tempdir::Dir::new("caches-refused");
    let root: &Path = dir.path();
    for (path, text) in FILES {
        write(root, path, text);
    }
    write(
        root,
        "domains/planning/queries/list_todos.jadpo",
        r#"use planning/entities { Todo }
use planning/types { TodoView }

/// Todos, by title.
query list_todos() -> List<TodoView> {
    from: Todo
    order: [Todo.title asc]
    limit: 20
    cache: {
        store: main
        keep: 2d
    }
}
"#,
    );
    jadpo(root, &["records", "update"]);
    let checked = jadpo(root, &["check", "--json"]);
    assert_eq!(checked.code, 1, "{}", checked.stdout);
    let document: serde_json::Value = serde_json::from_str(&checked.stdout).expect("JSON");
    let rules: Vec<&str> = document["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter_map(|diagnostic| diagnostic["rule"].as_str())
        .filter(|rule| rule.starts_with("query."))
        .collect();
    assert_eq!(
        rules,
        ["query.cache_invalid", "query.cache_invalid"],
        "{}",
        checked.stdout
    );
}

/// A person's erasure clears every cache (area 15, "What erasure reaches";
/// chunk Q9): a public list of reviews, cached, is read once with Ada's
/// review in it, and after Ada closes her account reads without it, where
/// a cached copy surviving the erasure would still show it.
const ERASED: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use accounts/entities { User }

application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
        erasures: {
            driver: Driver.postgres
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}

principal {
    user: {
        subject: User.email
    }
}

authentication {
    api_token: {}
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    redis_url: RedisUrl
}
"#,
    ),
    (
        "domains/accounts/entities/user.jadpo",
        r#"/// Someone with an account, who may erase only themselves.
entity User {
    id: Uuid
    email: Email {
        unique: true
        personal: PersonalData.contact
    }

    policy: {
        create: [Access.public]
        read: [id]
        delete: [id]
    }

    person: true
}
"#,
    ),
    (
        "domains/accounts/types/review_text.jadpo",
        r#"/// What a review says.
type ReviewText = Text {
    max_length: 500
}
"#,
    ),
    (
        "domains/accounts/entities/review.jadpo",
        r#"use accounts/entities { User }
use accounts/types { ReviewText }

/// What someone thought of the tea, which anyone may read.
entity Review {
    id: Uuid
    author_id: User.id {
        on_delete: OnDelete.restricted
        erase: Erasure.deleted
    }
    text: ReviewText

    policy: {
        create: [author_id]
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/accounts/types/review_card.jadpo",
        r#"use accounts/entities { Review }

/// A review as the list shows it.
type ReviewCard = Output {
    pick: [Review.text]
}
"#,
    ),
    (
        "domains/accounts/queries/all_reviews.jadpo",
        r#"use accounts/entities { Review }
use accounts/types { ReviewCard }

/// Every review, newest words first.
query all_reviews() -> List<ReviewCard> {
    from: Review
    order: [Review.text asc]
    limit: 20
    cache: {
        store: cache
        keep: 1h
    }
}
"#,
    ),
    (
        "domains/accounts/routes/reviews.jadpo",
        r#"use accounts/types { ReviewCard }
use accounts/queries { all_reviews }

routes Reviews {
    prefix: /reviews

    GET / {
        authentication: RouteAuthentication.none
        output: List<ReviewCard>
        run: all_reviews()
    }
}
"#,
    ),
    (
        "domains/accounts/failures/email_taken.jadpo",
        r#"/// Someone has that address already.
type EmailTaken = Failure {
    kind: FailureKind.conflict
}
"#,
    ),
    (
        "domains/accounts/actions/sign_up.jadpo",
        r#"use accounts/entities { User }
use accounts/failures { EmailTaken }

/// Adds a user.
action sign_up(email: User.email) fails EmailTaken -> User {
    return attempt User.create {
        set: {
            email: email
        }
        conflict: {
            User.email: EmailTaken
        }
    }
}
"#,
    ),
    (
        "domains/accounts/actions/write_review.jadpo",
        r#"use accounts/entities { Review }

/// Adds a review.
action write_review(me: Principal.user, words: Review.text) -> Review {
    return Review.create {
        set: {
            author_id: me.id
            text: words
        }
    }
}
"#,
    ),
    (
        "domains/accounts/actions/close_account.jadpo",
        r#"use accounts/entities { User, UserNotFound }

/// Erases the signed-in user, and their reviews with them.
action close_account(me: Principal.user) fails UserNotFound -> Unit {
    attempt User.erase(me.id)
}
"#,
    ),
    (
        "domains/accounts/routes/reviews.test.jadpo",
        r#"use accounts/entities { Review, User }
use accounts/types { ReviewCard }
use accounts/actions { close_account, sign_up, write_review }

test "erasing someone takes their reviews out of the cached list" {
    var ada: User = attempt sign_up("ada@example.com")
    var me: Principal.user = Principal.user(ada)
    var review: Review = write_review(me, "Lovely tea")
    assert review.text == "Lovely tea"
    var before: Response = request {
        method: HttpMethod.get
        path: "/reviews"
    }
    assert before.output == [
        ReviewCard {
            text: "Lovely tea"
        }
    ]
    attempt close_account(me)
    var after: Response = request {
        method: HttpMethod.get
        path: "/reviews"
    }
    var none_left: List<ReviewCard> = []
    assert after.output == none_left
}
"#,
    ),
];

#[test]
fn an_erasure_leaves_no_cached_copy() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("caches-erased");
    let root: &Path = dir.path();
    for (path, text) in ERASED {
        write(root, path, text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"][..],
        &["check"][..],
        &["test", "--seed", "1"][..],
    ] {
        let ran = jadpo(root, args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
    }
}

/// The rules `jadpo check --json` reports for the project at `root` once
/// its records are written, but a migration's.
fn rules(root: &Path) -> Vec<String> {
    jadpo(root, &["records", "update"]);
    let checked = jadpo(root, &["check", "--json"]);
    let document: serde_json::Value = serde_json::from_str(&checked.stdout).expect("JSON");
    document["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter_map(|diagnostic| diagnostic["rule"].as_str())
        .filter(|rule| !rule.starts_with("migration."))
        .map(str::to_string)
        .collect()
}

/// `Driver.memory` keeps a cache in each server's own memory: refused
/// until a person declines it, and on Workers whatever is declined, since
/// every deployable keeps or clears each cache.
#[test]
fn a_cache_in_memory_is_declined_and_never_on_workers() {
    let dir = tempdir::Dir::new("caches-memory");
    let root: &Path = dir.path();
    for (path, text) in FILES {
        write(root, path, text);
    }
    let memory = |declined: &str, deployables: &str| {
        format!(
            "application {{\n    connections: {{\n{declined}        cache: {{\n            driver: Driver.memory\n        }}\n    }}\n{deployables}}}\n"
        )
    };
    write(root, "config.jadpo", "config {}\n");
    write(root, "app.jadpo", &memory("", ""));
    assert_eq!(rules(root), ["connection.memory_cache"]);
    let declined = "        decline connection.memory_cache: \"The app runs on one server.\"\n";
    write(root, "app.jadpo", &memory(declined, ""));
    assert_eq!(rules(root), Vec::<String>::new());
    let edge = "    deployables: {\n        edge: {\n            serves: [main]\n            target: Target.wasm\n        }\n    }\n    rate_limits: {\n        store: limits\n    }\n";
    let app = memory(declined, edge).replace(
        "    connections: {\n",
        "    connections: {\n        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
    );
    write(root, "app.jadpo", &app);
    assert_eq!(rules(root), ["deployable.target_unsupported"]);
}

/// A desk's notes, each cached whole by `id` and read by its owner alone
/// (area 5, "A record cache"; chunk Q9b), its staff signing in with tokens
/// from `jadpo dev`'s local issuer.
const RECORDS: &[(&str, &str)] = &[
    (
        "config.jadpo",
        r#"config {
    issuer: Url {
        default: "https://id.lending.example/"
    }
    audience: Text {
        default: "lending-desk"
    }
    redis_url: RedisUrl
}
"#,
    ),
    (
        "app.jadpo",
        r#"use desk/entities { Librarian }

application {
    apis: {
        main: {
            prefix: /
            authentication: [AuthenticationMethod.browser_session]
        }
        staff: {
            prefix: /staff
            authentication: [AuthenticationMethod.external_token]
        }
    }
    connections: {
        main: {
            driver: Driver.postgres
        }
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
}

principal {
    user: {
        subject: Librarian.subject
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    browser_session: {
        cookie: "desk_session"
    }
    external_token: {
        issuer: config.issuer
        audience: config.audience
    }
}
"#,
    ),
    (
        "domains/desk/entities/librarian.jadpo",
        r#"entity Librarian {
    id: Uuid
    subject: Text {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
    }
}
"#,
    ),
    (
        "domains/desk/entities/note.jadpo",
        r#"use desk/entities { Librarian }

/// Something a librarian wrote down for themselves.
entity Note {
    id: Uuid
    owner_id: Librarian.id {
        on_delete: OnDelete.cascade
    }
    title: Text

    policy: {
        create: [owner_id]
        read: [owner_id]
        update: [owner_id]
    }
    caches: {
        records: {
            store: cache
            keep: 1h
        }
    }
}
"#,
    ),
    (
        "domains/desk/types/note_view.jadpo",
        r#"use desk/entities { Note }

/// A note as its owner sees it.
type NoteView = Output {
    pick: [Note.id, Note.title]
}
"#,
    ),
    (
        "domains/desk/types/retitle.jadpo",
        r#"use desk/entities { Note }

/// A note's new title.
type Retitle = Input {
    title: Note.title
}
"#,
    ),
    (
        "domains/desk/queries/find_note.jadpo",
        r#"use desk/entities { Note, NoteNotFound }
use desk/types { NoteView }

/// One note, by its `id`.
query find_note(note_id: Note.id) fails NoteNotFound -> NoteView {
    from: Note
    where: Note.id == note_id
    missing: NoteNotFound
}
"#,
    ),
    (
        "domains/desk/actions/retitle_note.jadpo",
        r#"use desk/entities { Note, NoteNotFound }
use desk/types { NoteView, Retitle }

/// Gives a note a new title.
action retitle_note(note_id: Note.id, input: Retitle) fails NoteNotFound -> NoteView {
    var note: Note = attempt Note.update(note_id) {
        set: {
            title: input.title
        }
    }
    return NoteView {
        id: note.id
        title: note.title
    }
}
"#,
    ),
    (
        "domains/desk/routes/staff.jadpo",
        r#"use desk/entities { Note }
use desk/types { NoteView, Retitle }
use desk/queries { find_note }
use desk/actions { retitle_note }

/// A librarian's notes.
routes Staff {
    api: staff
    prefix: /staff

    GET /notes/{note_id: Note.id} {
        output: NoteView
        run: find_note(note_id)
    }

    PATCH /notes/{note_id: Note.id} {
        input: Retitle
        output: NoteView
        run: retitle_note(note_id, input)
    }
}
"#,
    ),
];

/// A row `insert` makes in the session's database, giving its `id`.
fn inserted(url: &str, insert: &str) -> String {
    let rows = crate::deployable::rows(url, insert);
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows[0][0].clone()
}

/// A record is cached whole, one copy for every caller, under `jadpo dev`
/// against live PostgreSQL: its owner reads it from the cache, so a change
/// behind the app's back isn't seen; someone else is refused it from that
/// copy, as policy is applied each time it is read; a later revision
/// skips the copy; and a write through the app clears it, and no other
/// record's copy. The query report says where the route reads from, and
/// that its copies are kept apart by record.
#[test]
fn a_record_is_cached_whole_and_held_to_policy_each_time_it_is_read() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("caches-records");
    let root = dir.path().join("desk");
    for (path, text) in RECORDS {
        write(&root, path, text);
    }
    write(&root, ".env.local", "REDIS_URL=redis://127.0.0.1:9\n");
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"][..],
        &["check"][..],
    ] {
        let ran = jadpo(&root, args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
    }
    let report = std::fs::read_to_string(root.join("build/report/queries.md")).expect("the report");
    assert!(
        report.contains("`Note`'s record cache in `cache`, up to `1h` old, else the store"),
        "{report}"
    );
    assert!(report.contains("| record: `Note.id` | – |"), "{report}");
    let dev = Dev::start(&root);
    let token = |id: &str| {
        let all = ["dev", "token", id, "--url", dev.url()].map(str::to_string);
        let printed = jadpo_cli::run(&all, &jadpo_term::Environment::empty().with_cwd(&root));
        assert_eq!(printed.code, 0, "{}{}", printed.stdout, printed.stderr);
        format!("Bearer {}", printed.stdout.trim_end())
    };
    let ann = inserted(
        dev.url(),
        "INSERT INTO librarian (id, subject) VALUES (gen_random_uuid(), 'google-ann') RETURNING id::text",
    );
    let bo = inserted(
        dev.url(),
        "INSERT INTO librarian (id, subject) VALUES (gen_random_uuid(), 'google-bo') RETURNING id::text",
    );
    let note = inserted(
        dev.url(),
        &format!(
            "INSERT INTO note (id, owner_id, title) VALUES (gen_random_uuid(), '{ann}', 'Buy tea') RETURNING id::text"
        ),
    );
    let ann_id = ann.clone();
    let (ann, bo) = (token(&ann), token(&bo));
    let path = format!("/staff/notes/{note}");
    let read = |authorization: &str, more: &[(&str, &str)]| {
        let mut headers = vec![("authorization", authorization)];
        headers.extend_from_slice(more);
        dev.send("GET", &path, &headers, "")
    };
    let title = |authorization: &str, more: &[(&str, &str)]| {
        let answer = read(authorization, more);
        assert_eq!(answer.status, 200, "{answer:?}");
        answer.json()["title"]
            .as_str()
            .expect("a title")
            .to_string()
    };
    assert_eq!(title(&ann, &[]), "Buy tea");
    // Kept whole: a change behind the app's back isn't seen.
    let changed = crate::deployable::rows(
        dev.url(),
        &format!("UPDATE note SET title = 'Buy green tea' WHERE id = '{note}' RETURNING title"),
    );
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(title(&ann, &[]), "Buy tea", "served from the record cache");
    // One copy, held to policy as it is read: someone else finds nothing.
    let refused = read(&bo, &[]);
    assert_eq!(refused.status, 404, "{refused:?}");
    // A later revision skips the copy, and keeps what it read.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_millis();
    let later = (now + 3_600_000).to_string();
    assert_eq!(title(&ann, &[("Jadpo-Revision", &later)]), "Buy green tea");
    assert_eq!(title(&ann, &[]), "Buy green tea");
    // Another note of Ann's, kept too.
    let other = inserted(
        dev.url(),
        &format!(
            "INSERT INTO note (id, owner_id, title) VALUES (gen_random_uuid(), '{ann_id}', 'Buy milk') RETURNING id::text"
        ),
    );
    let other_path = format!("/staff/notes/{other}");
    let other_title = || {
        let answer = dev.send("GET", &other_path, &[("authorization", &ann)], "");
        assert_eq!(answer.status, 200, "{answer:?}");
        answer.json()["title"]
            .as_str()
            .expect("a title")
            .to_string()
    };
    assert_eq!(other_title(), "Buy milk");
    crate::deployable::rows(
        dev.url(),
        &format!("UPDATE note SET title = 'Stale milk' WHERE id = '{other}' RETURNING title"),
    );
    // A write through the app clears its record's copy, and no other.
    crate::deployable::rows(
        dev.url(),
        &format!("UPDATE note SET title = 'Stale' WHERE id = '{note}' RETURNING title"),
    );
    let retitled = dev.send(
        "PATCH",
        &path,
        &[("authorization", &ann)],
        r#"{"title":"Buy oolong"}"#,
    );
    assert_eq!(retitled.status, 200, "{retitled:?}");
    assert_eq!(title(&ann, &[]), "Buy oolong");
    assert_eq!(read(&bo, &[]).status, 404);
    assert_eq!(other_title(), "Buy milk", "another record's copy is kept");
}

// --- what a change clears (chunk Q15) --------------------------------------------

/// Area 5's project `project`, from the page, migrated and recorded, in a
/// folder of its own, with `extra` files beside the page's.
fn page_project(project: &str, extra: &[(&str, &str)]) -> (tempdir::Dir, PathBuf) {
    let files = crate::syntax_examples::projects()
        .into_iter()
        .find(|(name, _)| *name == format!("docs/language/05-data.md {project}"))
        .map(|(_, files)| files)
        .unwrap_or_else(|| panic!("area 5's `{project}`"));
    let dir = tempdir::Dir::new(project);
    let root = dir.path().to_path_buf();
    for (path, text) in &files {
        write(&root, path, text);
    }
    for (path, text) in extra {
        write(&root, path, text);
    }
    write(&root, ".env.local", "REDIS_URL=redis://127.0.0.1:9\n");
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"][..],
    ] {
        let ran = jadpo(&root, args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
    }
    (dir, root)
}

/// What each cached read of each of the project's own tests at `root` did,
/// in order, as its record says, run with records as the differential run
/// runs it: `served`, or why not.
fn cached_reads(root: &Path) -> Vec<(String, Vec<String>)> {
    let ran = jadpo_test::run(jadpo_test::Options {
        cwd: root.to_path_buf(),
        target: Some(".".into()),
        seed: Some(1),
        record: true,
        ..jadpo_test::Options::default()
    });
    let jadpo_test::Ran::Done(run) = ran else {
        panic!("it runs: {ran:?}")
    };
    let mut reads: Vec<(String, Vec<String>)> = run
        .results
        .iter()
        .filter(|result| !result.test.generated())
        .map(|result| {
            assert!(
                result.failure.is_none(),
                "{}: {:?}",
                result.test.name,
                result.failure
            );
            let lines = result
                .record
                .as_ref()
                .expect("a record")
                .lines()
                .iter()
                .filter(|line| line.starts_with("cache "))
                .map(|line| line.rsplit(' ').next().unwrap_or_default().to_string())
                .collect();
            (result.test.name.clone(), lines)
        })
        .collect();
    reads.sort();
    reads
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

/// Area 5's examples, run with records: renaming a product leaves the
/// other category's page served from its cache, moving one clears both,
/// and a cascade clears the category's page; a chore added at one company
/// leaves the page Ada keeps, who belongs to another, and a membership's
/// change clears what reads memberships. The differential run holds
/// compiled code to these records line for line.
#[test]
fn the_pages_examples_clear_only_what_each_change_affects() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = page_project("change-clears", &[]);
    assert_eq!(
        cached_reads(&root),
        [
            (
                "a change clears its own category's page, and a move both".to_string(),
                words(&["no_copy", "served", "no_copy", "no_copy"]),
            ),
            (
                "closing a category clears its page through the cascade".to_string(),
                words(&["no_copy", "no_copy"]),
            ),
        ]
    );
    let report = std::fs::read_to_string(root.join("build/report/queries.md"));
    let report = report.unwrap_or_else(|_| {
        let checked = jadpo(&root, &["check"]);
        assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
        std::fs::read_to_string(root.join("build/report/queries.md")).expect("the report")
    });
    assert!(
        report.contains("| `products_in` | `Product.category_id`, from its arguments | – |"),
        "{report}"
    );
    let (_dir, root) = page_project("change-clears-tenants", &[]);
    assert_eq!(
        cached_reads(&root),
        [(
            "a chore added in one company clears nothing of another's".to_string(),
            words(&["no_copy", "no_copy", "served", "no_copy", "no_copy"]),
        )]
    );
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    let report = std::fs::read_to_string(root.join("build/report/queries.md")).expect("the report");
    assert!(
        report.contains("| `my_chores` | tenant: `Chore.company_id` | `CompanyMembership` |"),
        "{report}"
    );
}

/// Routes that change area 5's shop: a rename, a move, a move its action
/// refuses after making it, and closing a category; and a move that reads
/// the product first.
const SHOP: &[(&str, &str)] = &[
    (
        "domains/shop/types/renaming.jadpo",
        r#"use shop/types { Label }

/// What renaming a product takes.
type Renaming = Input {
    name: Label
}
"#,
    ),
    (
        "domains/shop/types/moving.jadpo",
        r#"use shop/entities { Category }

/// What moving a product takes.
type Moving = Input {
    category_id: Category.id
}
"#,
    ),
    (
        "domains/shop/failures/move_refused.jadpo",
        r#"type MoveRefused = Failure {
    kind: FailureKind.conflict
    message: "That move was refused."
}
"#,
    ),
    (
        "domains/shop/actions/rename.jadpo",
        r#"use shop/entities { Product, ProductNotFound }
use shop/types { ProductCard, Renaming }
use shop/actions { rename_product }

/// Renames a product for a request.
action rename(product_id: Product.id, input: Renaming) fails ProductNotFound -> ProductCard {
    var product: Product = attempt rename_product(product_id, input.name)
    return ProductCard {
        id: product.id
        name: product.name
    }
}
"#,
    ),
    (
        "domains/shop/actions/move.jadpo",
        r#"use shop/entities { CategoryNotFound, Product, ProductNotFound }
use shop/types { Moving, ProductCard }
use shop/actions { move_product }

/// Moves a product for a request.
action move(
    product_id: Product.id,
    input: Moving
) fails CategoryNotFound, ProductNotFound -> ProductCard {
    var product: Product = attempt move_product(product_id, input.category_id)
    return ProductCard {
        id: product.id
        name: product.name
    }
}
"#,
    ),
    (
        "domains/shop/actions/move_then_refuse.jadpo",
        r#"use shop/entities { CategoryNotFound, Product, ProductNotFound }
use shop/types { Moving, ProductCard }
use shop/failures { MoveRefused }
use shop/actions { move_product }

/// Moves a product, then refuses: nothing it wrote is kept.
action move_then_refuse(
    product_id: Product.id,
    input: Moving
) fails CategoryNotFound, MoveRefused, ProductNotFound -> ProductCard {
    var product: Product = attempt move_product(product_id, input.category_id)
    if (product.category_id == input.category_id) {
        reject MoveRefused
    }
    return ProductCard {
        id: product.id
        name: product.name
    }
}
"#,
    ),
    (
        "domains/shop/actions/move_loaded.jadpo",
        r#"use shop/entities { Category, CategoryNotFound, Product, ProductNotFound }

/// Reads a product, then moves it.
action move_loaded(
    product_id: Product.id,
    category_id: Category.id
) fails CategoryNotFound, ProductNotFound -> Product {
    var product: Product = attempt Product.get(product_id)
    return attempt Product.update(product) {
        set: {
            category_id: category_id
        }
    }
}
"#,
    ),
    (
        "domains/shop/routes/shop.jadpo",
        r#"use shop/entities { Category, Product }
use shop/types { Moving, ProductCard, Renaming }
use shop/actions { close_category, move, move_then_refuse, rename }

/// Changing products and categories.
routes Shop {
    prefix: /shop

    /// Renames a product.
    PATCH /products/{product_id: Product.id}/name {
        authentication: RouteAuthentication.none
        input: Renaming
        output: ProductCard
        run: rename(product_id, input)
    }

    /// Moves a product to another category.
    PATCH /products/{product_id: Product.id}/category {
        authentication: RouteAuthentication.none
        input: Moving
        output: ProductCard
        run: move(product_id, input)
    }

    /// Moves a product, then refuses.
    PATCH /products/{product_id: Product.id}/refused {
        authentication: RouteAuthentication.none
        input: Moving
        output: ProductCard
        run: move_then_refuse(product_id, input)
    }

    /// Closes a category.
    DELETE /categories/{category_id: Category.id} {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: close_category(category_id)
    }
}
"#,
    ),
];

/// A product's row the session's database holds, made behind the app's
/// back: its `id`.
fn product(url: &str, category: &str, name: &str) -> String {
    inserted(
        url,
        &format!(
            "INSERT INTO product (id, category_id, name) VALUES (gen_random_uuid(), '{category}', '{name}') RETURNING id::text"
        ),
    )
}

/// The names on category `category`'s page.
fn shelf(dev: &Dev, category: &str) -> Vec<String> {
    let read = dev.send("GET", &format!("/categories/{category}/products"), &[], "");
    assert_eq!(read.status, 200, "{read:?}");
    read.json()
        .as_array()
        .expect("a list")
        .iter()
        .map(|card| card["name"].as_str().expect("a name").to_string())
        .collect()
}

/// Under `jadpo dev` against live PostgreSQL, a change behind the app's
/// back shows whether a page is served from its cache: renaming a product
/// through the app clears its own category's page and leaves the other's
/// served; moving one clears both; a move its action refuses after making
/// it rolls back and clears nothing; and closing a category, which
/// deletes its products through the cascade, clears every page.
#[test]
fn a_change_to_a_product_clears_only_its_categories_pages() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = page_project("change-clears", SHOP);
    let dev = Dev::start(&root);
    let category = |name: &str| {
        inserted(
            dev.url(),
            &format!(
                "INSERT INTO category (id, name) VALUES (gen_random_uuid(), '{name}') RETURNING id::text"
            ),
        )
    };
    let (drinks, snacks, toys) = (category("Drinks"), category("Snacks"), category("Toys"));
    let tea = product(dev.url(), &drinks, "Tea");
    let crisps = product(dev.url(), &snacks, "Crisps");
    let behind = |id: &str, name: &str| {
        let changed = crate::deployable::rows(
            dev.url(),
            &format!("UPDATE product SET name = '{name}' WHERE id = '{id}' RETURNING name"),
        );
        assert_eq!(changed.len(), 1, "{changed:?}");
    };
    assert_eq!(shelf(&dev, &drinks), ["Tea"]);
    assert_eq!(shelf(&dev, &snacks), ["Crisps"]);
    assert_eq!(shelf(&dev, &toys), Vec::<String>::new());
    behind(&crisps, "Stale crisps");
    // A rename in drinks: snacks' page is served from its cache still.
    let renamed = dev.send(
        "PATCH",
        &format!("/shop/products/{tea}/name"),
        &[],
        r#"{"name":"Green tea"}"#,
    );
    assert_eq!(renamed.status, 200, "{renamed:?}");
    assert_eq!(shelf(&dev, &drinks), ["Green tea"]);
    assert_eq!(shelf(&dev, &snacks), ["Crisps"], "served from the cache");
    assert_eq!(shelf(&dev, &toys), Vec::<String>::new());
    // A move refused after it was made rolls back: nothing is cleared.
    behind(&tea, "Stale tea");
    let refused = dev.send(
        "PATCH",
        &format!("/shop/products/{tea}/refused"),
        &[],
        &format!(r#"{{"category_id":"{snacks}"}}"#),
    );
    assert_eq!(refused.status, 409, "{refused:?}");
    assert_eq!(shelf(&dev, &drinks), ["Green tea"], "served from the cache");
    assert_eq!(shelf(&dev, &snacks), ["Crisps"], "served from the cache");
    // A move clears the category it left and the one it joined, and no
    // other.
    let moved = dev.send(
        "PATCH",
        &format!("/shop/products/{tea}/category"),
        &[],
        &format!(r#"{{"category_id":"{snacks}"}}"#),
    );
    assert_eq!(moved.status, 200, "{moved:?}");
    assert_eq!(shelf(&dev, &drinks), Vec::<String>::new());
    assert_eq!(shelf(&dev, &snacks), ["Stale crisps", "Stale tea"]);
    // Closing snacks deletes its products through the cascade, which the
    // database makes: every page of products is cleared.
    let other = product(dev.url(), &toys, "Kite");
    assert_eq!(
        shelf(&dev, &toys),
        Vec::<String>::new(),
        "served from the cache"
    );
    let closed = dev.send("DELETE", &format!("/shop/categories/{snacks}"), &[], "");
    assert_eq!(closed.status, 204, "{closed:?}");
    assert_eq!(shelf(&dev, &snacks), Vec::<String>::new());
    assert_eq!(shelf(&dev, &toys), ["Kite"], "every page cleared: {other}");
}

/// Two moves of one product at once, each its own request on its own
/// connection, the second's update waiting for the first's lock: at read
/// committed, where a move that reads nothing first runs, the second reads
/// the category the first left the product in, in its own statement, so
/// its clear reaches that category's page; at repeatable read, where a
/// move that reads the product first runs, the second runs again and reads
/// it then.
#[test]
fn two_moves_at_once_each_read_the_category_the_other_left() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = page_project("change-clears", SHOP);
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = jadpo_interp::Program::load(&loaded.db, loaded.project).expect("it checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let id = |rows: Vec<Vec<String>>| rows[0][0].clone();
    let category = |name: &str| {
        id(crate::deployable::rows(
            &url,
            &format!(
                "INSERT INTO category (id, name) VALUES (gen_random_uuid(), '{name}') RETURNING id::text"
            ),
        ))
    };
    let (drinks, snacks, toys) = (category("Drinks"), category("Snacks"), category("Toys"));
    let uuid = |text: &str| {
        let hex: String = text.chars().filter(|c| *c != '-').collect();
        let mut out = [0u8; 16];
        for (at, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).expect("hex");
        }
        jadpo_runtime::SqlValue::Uuid(out)
    };
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    for (action, level) in [
        ("move_product", jadpo_runtime::Isolation::ReadCommitted),
        ("move_loaded", jadpo_runtime::Isolation::RepeatableRead),
    ] {
        let tea = id(crate::deployable::rows(
            &url,
            &format!(
                "INSERT INTO product (id, category_id, name) VALUES (gen_random_uuid(), '{drinks}', 'Tea') RETURNING id::text"
            ),
        ));
        let args = |to: &str| vec![jadpo_value::Value::uuid(&tea), jadpo_value::Value::uuid(to)];
        let ((first, second), attempts, waited, (first_rows, second_rows)) = runtime.block_on(
            crate::writes::race_between(&program, &url, action, (args(&snacks), args(&toys))),
        );
        assert!(waited, "{action}: the second waited for the first's lock");
        for outcome in [first, second] {
            crate::writes::value(outcome);
        }
        assert_eq!(attempts[0].1[0], level, "{action}");
        // Each update's row ends with the category it replaced, read in
        // its own statement.
        let before = |rows: &[Vec<jadpo_runtime::Row>]| {
            rows.last()
                .and_then(|rows| rows.first())
                .and_then(|row| row.last())
                .cloned()
                .expect("an update's row")
        };
        assert_eq!(before(&first_rows), uuid(&drinks), "{action}");
        assert_eq!(
            before(&second_rows),
            uuid(&snacks),
            "{action}: the second read where the first left it"
        );
        if level == jadpo_runtime::Isolation::RepeatableRead {
            assert_eq!(attempts[1].0, 2, "{action}: the second ran again");
        }
    }
    databases.release(copy, false);
}
