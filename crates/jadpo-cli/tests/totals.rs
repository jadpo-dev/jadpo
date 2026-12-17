//! Totals the runtime keeps (area 5, "Totals the runtime keeps"; chunk
//! Q17), against live PostgreSQL, where a total can drift: two requests
//! adding records at once, each on its own connection, the second waiting
//! for the first's lock, count both, and with a bound the second is
//! refused as the failure its `conflict:` arm names; a move racing a
//! delete of the same record leaves both totals right, whichever goes
//! first; a cascade, a purge and an action that fails after adding records
//! leave each total what a full recount gives; and a migration adding a
//! total to records already there works it out to what a full recount
//! gives, and is refused, by count, while a worked-out total would pass its
//! bound. The page's own tests (the cheer count through a create, a move, a
//! delete, a cascade and an erasure) run interpreted and compiled in the
//! differential run.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_cli::{Output, run};
use jadpo_host_native::{Postgres, Runtime, postgres};
use jadpo_interp::Program;
use jadpo_runtime::schedules::tick;
use jadpo_runtime::{
    Clock, Ctx, Database, Env, Executor, Isolation, LocalFuture, Outcome, Row, SqlValue,
    StoreError, Transaction,
};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    let mut output = run(&args, &env.with_cwd(cwd));
    output.stdout = crate::support::without_run_time(&output.stdout);
    output
}

fn ok(out: &Output) {
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
}

const TYPES: &[(&str, &str)] = &[
    ("app.jadpo", "application {}\n"),
    (
        "domains/news/types/name.jadpo",
        "/// What something is called.\ntype Name = Text {\n    max_length: 80\n}\n",
    ),
    (
        "domains/news/types/count.jadpo",
        "/// How many of something.\ntype Count = Int {\n    min: 0\n}\n",
    ),
    (
        "domains/news/types/todo_count.jadpo",
        "/// How many todos a project holds: at most three.\ntype TodoCount = Int {\n    min: 0\n    max: 3\n}\n",
    ),
    (
        "domains/news/failures/project_full.jadpo",
        "/// The project holds all the todos it may.\ntype ProjectFull = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
];

const STORY: &str = "use news/entities { Cheer, Vote }
use news/types { Count, Name }

/// A story readers cheer and vote on.
entity Story {
    id: Uuid
    headline: Name
    cheers: Count {
        total: count(Cheer.story_id)
    }
    loud: Count {
        total: count(Cheer.story_id, Cheer.loud == true)
    }
    votes: Count {
        total: count(Vote.story_id)
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
";

const FILES: &[(&str, &str)] = &[
    (
        "domains/news/entities/reader.jadpo",
        "use news/types { Name }

/// Someone who cheers.
entity Reader {
    id: Uuid
    name: Name

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }
}
",
    ),
    (
        "domains/news/entities/cheer.jadpo",
        "use news/entities { Reader, Story }

/// A reader's cheer for a story.
entity Cheer {
    id: Uuid
    story_id: Story.id {
        on_delete: OnDelete.cascade
    }
    reader_id: Reader.id {
        on_delete: OnDelete.cascade
    }
    loud: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }
}
",
    ),
    (
        "domains/news/entities/vote.jadpo",
        "use news/entities { Story }

/// A vote on a story, hidden when withdrawn and purged 30 days later.
entity Vote {
    id: Uuid
    story_id: Story.id {
        on_delete: OnDelete.restricted
    }
    withdrawn_at: Instant?

    lifecycle: {
        visible: withdrawn_at == none
        transitions: {
            delete: {
                when: withdrawn_at == none
                set: {
                    withdrawn_at: clock.now
                }
            }
        }
        purge: {
            after: 30d
            since: withdrawn_at
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }
}
",
    ),
    (
        "domains/news/entities/project.jadpo",
        "use news/entities { Todo }
use news/types { Name, TodoCount }

/// A project of at most three todos.
entity Project {
    id: Uuid
    name: Name
    todo_count: TodoCount {
        total: count(Todo.project_id)
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/news/entities/todo.jadpo",
        "use news/entities { Project }
use news/types { Name }

/// Something to do in a project.
entity Todo {
    id: Uuid
    project_id: Project.id {
        on_delete: OnDelete.cascade
    }
    title: Name

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/news/actions/add_story.jadpo",
        "use news/entities { Story }

/// Adds a story.
action add_story(headline: Story.headline) -> Story {
    return Story.create {
        set: {
            headline: headline
        }
    }
}
",
    ),
    (
        "domains/news/actions/add_reader.jadpo",
        "use news/entities { Reader }

/// Adds a reader.
action add_reader(name: Reader.name) -> Reader {
    return Reader.create {
        set: {
            name: name
        }
    }
}
",
    ),
    (
        "domains/news/actions/cheer_story.jadpo",
        "use news/entities { Cheer, Reader, ReaderNotFound, Story, StoryNotFound }

/// A reader cheers a story.
action cheer_story(
    story_id: Story.id,
    reader_id: Reader.id,
    loud: Cheer.loud
) fails StoryNotFound, ReaderNotFound -> Cheer {
    return attempt Cheer.create {
        set: {
            story_id: story_id
            reader_id: reader_id
            loud: loud
        }
    }
}
",
    ),
    (
        "domains/news/actions/move_cheer.jadpo",
        "use news/entities { Cheer, CheerNotFound, Story, StoryNotFound }

/// Moves a cheer to another story.
action move_cheer(cheer_id: Cheer.id, story_id: Story.id) fails CheerNotFound, StoryNotFound -> Cheer {
    return attempt Cheer.update(cheer_id) {
        set: {
            story_id: story_id
        }
    }
}
",
    ),
    (
        "domains/news/actions/quieten.jadpo",
        "use news/entities { Cheer, CheerNotFound }

/// Makes a cheer quiet.
action quieten(cheer_id: Cheer.id) fails CheerNotFound -> Cheer {
    return attempt Cheer.update(cheer_id) {
        set: {
            loud: false
        }
    }
}
",
    ),
    (
        "domains/news/actions/take_back.jadpo",
        "use news/entities { Cheer, CheerNotFound }

/// Takes a cheer back.
action take_back(cheer_id: Cheer.id) fails CheerNotFound -> Unit {
    attempt Cheer.delete(cheer_id)
}
",
    ),
    (
        "domains/news/actions/remove_reader.jadpo",
        "use news/entities { Reader, ReaderNotFound }

/// Removes a reader, and their cheers with them.
action remove_reader(reader_id: Reader.id) fails ReaderNotFound -> Unit {
    attempt Reader.delete(reader_id)
}
",
    ),
    (
        "domains/news/actions/cast_vote.jadpo",
        "use news/entities { Story, StoryNotFound, Vote }

/// Votes on a story.
action cast_vote(story_id: Story.id) fails StoryNotFound -> Vote {
    return attempt Vote.create {
        set: {
            story_id: story_id
        }
    }
}
",
    ),
    (
        "domains/news/actions/withdraw_vote.jadpo",
        "use news/entities { Vote, VoteNotFound }

/// Withdraws a vote, which stays hidden until it is purged.
action withdraw_vote(vote_id: Vote.id) fails VoteNotFound -> Unit {
    attempt Vote.delete(vote_id)
}
",
    ),
    (
        "domains/news/actions/add_project.jadpo",
        "use news/entities { Project }

/// Adds a project.
action add_project(name: Project.name) -> Project {
    return Project.create {
        set: {
            name: name
        }
    }
}
",
    ),
    (
        "domains/news/actions/add_todo.jadpo",
        "use news/entities { Project, ProjectNotFound, Todo }
use news/failures { ProjectFull }

/// Adds a todo to a project, refused once it holds three.
action add_todo(project_id: Project.id, title: Todo.title) fails ProjectNotFound, ProjectFull -> Todo {
    return attempt Todo.create {
        set: {
            project_id: project_id
            title: title
        }
        conflict: {
            Project.todo_count: ProjectFull
        }
    }
}
",
    ),
    (
        "domains/news/actions/add_two_todos.jadpo",
        "use news/entities { Project, ProjectNotFound, Todo }
use news/failures { ProjectFull }

/// Adds two todos to a project, or neither.
action add_two_todos(project_id: Project.id) fails ProjectNotFound, ProjectFull -> Todo {
    attempt Todo.create {
        set: {
            project_id: project_id
            title: \"First\"
        }
        conflict: {
            Project.todo_count: ProjectFull
        }
    }
    return attempt Todo.create {
        set: {
            project_id: project_id
            title: \"Second\"
        }
        conflict: {
            Project.todo_count: ProjectFull
        }
    }
}
",
    ),
];

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("totals-q17-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in TYPES.iter().chain(FILES) {
        write(&root, path, text);
    }
    write(&root, "domains/news/entities/story.jadpo", STORY);
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    ok(&migrated);
    root
}

/// A seed for each invocation, so each makes identities of its own.
static SEEDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(7);

/// Runs `action` with `args` on `host`, as one invocation.
async fn call(
    program: &Program,
    host: &dyn jadpo_runtime::Host,
    action: &str,
    args: Vec<Value>,
) -> Outcome {
    let id = program.plan().find(action).expect("the action");
    let env = Env {
        seed: Some(SEEDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
        clock: Clock::TEST,
    };
    let mut ctx = Ctx::of(program, host, env);
    program.run(&mut ctx, id, args).await
}

fn value(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Value(value) => value,
        other => panic!("expected a value, got {other:?}"),
    }
}

fn id_of(value: &Value) -> Value {
    match value {
        Value::Record(record) => record.get("id").cloned().expect("an id"),
        other => panic!("not a record: {other:?}"),
    }
}

async fn rows(store: &Postgres, sql: &str) -> Vec<Row> {
    let mut transaction = store.begin().await.expect("begin");
    let rows = transaction.query(sql, &[]).await.expect("query");
    transaction.commit().await.expect("commit");
    rows
}

/// Each row's total in `column` beside what a full recount of `counted`
/// by `reference` gives, where `condition` holds, for every row of
/// `table`: what a total that never drifted holds.
async fn recounted(
    store: &Postgres,
    table: &str,
    column: &str,
    counted: &str,
    reference: &str,
    condition: &str,
) -> Vec<(i64, i64)> {
    let sql = format!(
        "SELECT t.\"{column}\"::bigint, (SELECT count(*) FROM \"{counted}\" c WHERE c.\"{reference}\" = t.\"id\" AND ({condition}))::bigint FROM \"{table}\" t ORDER BY t.\"id\""
    );
    rows(store, &sql)
        .await
        .into_iter()
        .map(|row| match row.as_slice() {
            [SqlValue::Int8(kept), SqlValue::Int8(counted)] => (*kept, *counted),
            other => panic!("not two counts: {other:?}"),
        })
        .collect()
}

/// Asserts every total of the project is what a full recount gives.
async fn every_total_recounted(store: &Postgres) {
    for (table, column, counted, reference, condition) in [
        ("story", "cheers", "cheer", "story_id", "true"),
        ("story", "loud", "cheer", "story_id", "c.\"loud\""),
        ("story", "votes", "vote", "story_id", "true"),
        ("project", "todo_count", "todo", "project_id", "true"),
    ] {
        for (kept, counted) in recounted(store, table, column, counted, reference, condition).await
        {
            assert_eq!(kept, counted, "`{table}.{column}` drifted from its recount");
        }
    }
}

// --- two requests at once -----------------------------------------------------

/// Waits until it is polled again: the other invocation gets its turn.
async fn pause() {
    let mut paused = false;
    std::future::poll_fn(|cx| {
        if paused {
            std::task::Poll::Ready(())
        } else {
            paused = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    })
    .await;
}

/// Runs `a` and `b` at once, on this thread, until both end.
async fn both<A: std::future::Future, B: std::future::Future>(
    a: A,
    b: B,
) -> (A::Output, B::Output) {
    let mut a = Box::pin(a);
    let mut b = Box::pin(b);
    let (mut from_a, mut from_b) = (None, None);
    std::future::poll_fn(|cx| {
        if from_a.is_none()
            && let std::task::Poll::Ready(value) = a.as_mut().poll(cx)
        {
            from_a = Some(value);
        }
        if from_b.is_none()
            && let std::task::Poll::Ready(value) = b.as_mut().poll(cx)
        {
            from_b = Some(value);
        }
        if from_a.is_some() && from_b.is_some() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    (from_a.expect("a ended"), from_b.expect("b ended"))
}

/// What two racing requests share.
struct Race {
    /// A third connection, which watches for a request waiting on a lock.
    watcher: Postgres,
    /// The first request's write has run, so it holds the locks it takes.
    written: Cell<bool>,
    /// The first request has ended.
    ended: Cell<bool>,
    /// The first request has committed once.
    released: Cell<bool>,
    /// The first request saw the second waiting for a lock before it
    /// committed.
    saw_waiting: Cell<bool>,
}

/// One of two requests racing, on a connection of its own: the first
/// holds its transaction open after its first write until the second is
/// seen waiting for a lock, and the second sends nothing until the first
/// has written.
struct Racer {
    store: Postgres,
    race: Rc<Race>,
    first: bool,
}

impl Database for Racer {
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        Box::pin(async move {
            let inner = self.store.begin_at(isolation).await?;
            Ok(Box::new(Raced {
                inner,
                race: Rc::clone(&self.race),
                first: self.first,
            }) as Box<dyn Transaction>)
        })
    }
}

struct Raced {
    inner: Box<dyn Transaction>,
    race: Rc<Race>,
    first: bool,
}

fn writes(sql: &str) -> bool {
    ["INSERT", "UPDATE", "DELETE", "WITH"]
        .iter()
        .any(|word| sql.starts_with(word))
}

impl Raced {
    async fn turn(&self) {
        while !self.first && !self.race.written.get() && !self.race.ended.get() {
            pause().await;
        }
    }
}

impl Transaction for Raced {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            self.turn().await;
            let rows = self.inner.query(sql, params).await;
            if self.first && writes(sql) {
                self.race.written.set(true);
            }
            rows
        })
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        Box::pin(async move {
            self.turn().await;
            let done = self.inner.execute(sql, params).await;
            if self.first && writes(sql) {
                self.race.written.set(true);
            }
            done
        })
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        self.inner.batch(sql)
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.inner.savepoint()
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.inner.release_savepoint()
    }

    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.inner.rollback_to_savepoint()
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        let Raced {
            inner, race, first, ..
        } = *self;
        Box::pin(async move {
            if first && !race.released.get() {
                race.released.set(true);
                race.saw_waiting
                    .set(waiting_for_a_lock(&race.watcher).await);
            }
            inner.commit().await
        })
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.inner.rollback()
    }
}

/// Whether, within ten seconds, another connection to this database is
/// waiting for a lock.
async fn waiting_for_a_lock(watcher: &Postgres) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(10) {
        let waiting = rows(
            watcher,
            "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .await;
        if waiting != vec![vec![SqlValue::Int8(0)]] {
            return true;
        }
        pause().await;
    }
    false
}

/// Runs `first` and `second`, each an action and its arguments, as two
/// requests at once, the second's write waiting for a lock the first's
/// holds until it commits: both outcomes, and whether the second was seen
/// waiting.
async fn race(
    program: &Program,
    url: &str,
    first: (&str, Vec<Value>),
    second: (&str, Vec<Value>),
) -> ((Outcome, Outcome), bool) {
    let shared = Rc::new(Race {
        watcher: postgres(url).expect("store"),
        written: Cell::new(false),
        ended: Cell::new(false),
        released: Cell::new(false),
        saw_waiting: Cell::new(false),
    });
    let racer = |first: bool| {
        Harness::new(Racer {
            store: postgres(url).expect("store"),
            race: Rc::clone(&shared),
            first,
        })
    };
    let (one, two) = (racer(true), racer(false));
    let outcomes = both(
        async {
            let outcome = call(program, &one, first.0, first.1).await;
            shared.ended.set(true);
            outcome
        },
        call(program, &two, second.0, second.1),
    )
    .await;
    (outcomes, shared.saw_waiting.get())
}

fn failed_with(outcome: &Outcome, failure: &str) -> bool {
    matches!(outcome, Outcome::Failed(found) if found.name == failure)
}

#[test]
fn a_bound_refuses_the_second_of_two_racing_creates_and_counts_drift_nowhere() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("race");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let store = postgres(&url).expect("store");
    let host = Harness::postgres(&url);
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        // A project holding two of its three todos: two requests add one
        // each at once. The second waits for the first's lock on the
        // project's row, then finds it full and is refused.
        let launch = value(call(&program, &host, "add_project", vec![Value::text("Launch")]).await);
        let launch_id = id_of(&launch);
        for title in ["Plan", "Build"] {
            value(call(&program, &host, "add_todo", vec![launch_id.clone(), Value::text(title)]).await);
        }
        let todo = |title: &str| ("add_todo", vec![launch_id.clone(), Value::text(title)]);
        let ((first, second), waited) = race(&program, &url, todo("Ship"), todo("Celebrate")).await;
        assert!(waited, "the second request waited for the first's lock");
        value(first);
        assert!(failed_with(&second, "ProjectFull"), "the second was refused: {second:?}");
        assert_eq!(
            rows(&store, "SELECT \"todo_count\"::bigint, (SELECT count(*) FROM \"todo\")::bigint FROM \"project\"").await,
            vec![vec![SqlValue::Int8(3), SqlValue::Int8(3)]],
            "three todos, counted three times"
        );

        // An action that adds two todos to a project with room for one
        // fails at the second, and the first goes with it.
        let small = value(call(&program, &host, "add_project", vec![Value::text("Small")]).await);
        let small_id = id_of(&small);
        for title in ["One", "Two"] {
            value(call(&program, &host, "add_todo", vec![small_id.clone(), Value::text(title)]).await);
        }
        let both_todos = call(&program, &host, "add_two_todos", vec![small_id.clone()]).await;
        assert!(failed_with(&both_todos, "ProjectFull"), "{both_todos:?}");

        // Two cheers at once on one story, with no bound: both count.
        let story = value(call(&program, &host, "add_story", vec![Value::text("Tide")]).await);
        let story_id = id_of(&story);
        let ann = id_of(&value(call(&program, &host, "add_reader", vec![Value::text("Ann")]).await));
        let cyd = id_of(&value(call(&program, &host, "add_reader", vec![Value::text("Cyd")]).await));
        let cheer = |reader: &Value| {
            (
                "cheer_story",
                vec![story_id.clone(), reader.clone(), Value::Bool(true)],
            )
        };
        let ((a, b), waited) = race(&program, &url, cheer(&ann), cheer(&cyd)).await;
        assert!(waited, "the second cheer waited for the first's lock");
        value(a);
        value(b);
        assert_eq!(
            rows(&store, "SELECT \"cheers\"::bigint, \"loud\"::bigint FROM \"story\"").await,
            vec![vec![SqlValue::Int8(2), SqlValue::Int8(2)]],
            "neither cheer lost"
        );
        every_total_recounted(&store).await;
    });
    drop(host);
    databases.release(copy, false);
}

#[test]
fn a_move_racing_a_delete_leaves_both_totals_right_whichever_goes_first() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("move-delete");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let store = postgres(&url).expect("store");
    let host = Harness::postgres(&url);
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        let tide = id_of(&value(call(&program, &host, "add_story", vec![Value::text("Tide")]).await));
        let moon = id_of(&value(call(&program, &host, "add_story", vec![Value::text("Moon")]).await));
        let ann = id_of(&value(call(&program, &host, "add_reader", vec![Value::text("Ann")]).await));
        let cheer = || async {
            id_of(&value(
                call(
                    &program,
                    &host,
                    "cheer_story",
                    vec![tide.clone(), ann.clone(), Value::Bool(true)],
                )
                .await,
            ))
        };
        let totals = || async {
            rows(&store, "SELECT \"headline\", \"cheers\"::bigint, \"loud\"::bigint FROM \"story\" ORDER BY \"headline\"").await
        };
        let none_left = vec![
            vec![SqlValue::Text("Moon".into()), SqlValue::Int8(0), SqlValue::Int8(0)],
            vec![SqlValue::Text("Tide".into()), SqlValue::Int8(0), SqlValue::Int8(0)],
        ];

        // The move first: the delete waits for it, then deletes the cheer
        // where the move left it, taking it off the moon.
        let first = cheer().await;
        let ((moved, deleted), waited) = race(
            &program,
            &url,
            ("move_cheer", vec![first.clone(), moon.clone()]),
            ("take_back", vec![first.clone()]),
        )
        .await;
        assert!(waited, "the delete waited for the move");
        value(moved);
        value(deleted);
        assert_eq!(totals().await, none_left, "the moved cheer taken off where it went");

        // The delete first: the move waits, then finds no cheer to move.
        let second = cheer().await;
        let ((deleted, moved), waited) = race(
            &program,
            &url,
            ("take_back", vec![second.clone()]),
            ("move_cheer", vec![second.clone(), moon.clone()]),
        )
        .await;
        assert!(waited, "the move waited for the delete");
        value(deleted);
        assert!(failed_with(&moved, "CheerNotFound"), "{moved:?}");
        assert_eq!(totals().await, none_left, "nothing moved onto the moon");

        // A cheer made quiet stays counted, and leaves the loud ones.
        let third = cheer().await;
        value(call(&program, &host, "quieten", vec![third]).await);
        assert_eq!(
            rows(&store, "SELECT \"cheers\"::bigint, \"loud\"::bigint FROM \"story\" WHERE \"headline\" = 'Tide'").await,
            vec![vec![SqlValue::Int8(1), SqlValue::Int8(0)]]
        );
        every_total_recounted(&store).await;
    });
    drop(host);
    databases.release(copy, false);
}

/// 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

#[test]
fn a_cascade_and_a_purge_take_their_records_off() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("cascade-purge");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let store = postgres(&url).expect("store");
    let host = Harness::postgres(&url).at(T0).random_from(0);
    let runtime = Runtime::new().expect("runtime");
    let story = runtime.block_on(async {
        let ctx_call = |action: &'static str, args: Vec<Value>| {
            let program = &program;
            let host = &host;
            async move {
                let id = program.plan().find(action).expect("the action");
                let mut ctx = host.ctx(program);
                value(program.run(&mut ctx, id, args).await)
            }
        };
        let tide = id_of(&ctx_call("add_story", vec![Value::text("Tide")]).await);
        let moon = id_of(&ctx_call("add_story", vec![Value::text("Moon")]).await);
        let ann = id_of(&ctx_call("add_reader", vec![Value::text("Ann")]).await);
        let cyd = id_of(&ctx_call("add_reader", vec![Value::text("Cyd")]).await);
        for (story, reader) in [(&tide, &ann), (&tide, &cyd), (&moon, &cyd), (&moon, &cyd)] {
            ctx_call(
                "cheer_story",
                vec![story.clone(), reader.clone(), Value::Bool(true)],
            )
            .await;
        }
        // Cyd goes, and the cascade takes their three cheers off both
        // stories.
        ctx_call("remove_reader", vec![cyd]).await;
        assert_eq!(
            rows(
                &store,
                "SELECT \"headline\", \"cheers\"::bigint FROM \"story\" ORDER BY \"headline\""
            )
            .await,
            vec![
                vec![SqlValue::Text("Moon".into()), SqlValue::Int8(0)],
                vec![SqlValue::Text("Tide".into()), SqlValue::Int8(1)],
            ]
        );
        // Two votes; one withdrawn, hidden but still counted until it is
        // purged.
        let first = id_of(&ctx_call("cast_vote", vec![tide.clone()]).await);
        ctx_call("cast_vote", vec![tide.clone()]).await;
        ctx_call("withdraw_vote", vec![first]).await;
        assert_eq!(
            rows(
                &store,
                "SELECT \"votes\"::bigint FROM \"story\" WHERE \"headline\" = 'Tide'"
            )
            .await,
            vec![vec![SqlValue::Int8(2)]],
            "a hidden vote still counts"
        );
        every_total_recounted(&store).await;
        tide
    });
    let _ = story;
    // The purge, thirty days and an hour on, takes the withdrawn vote, and
    // its total with it.
    for at in [T0, T0 + 30 * DAY + HOUR, T0 + 30 * DAY + 2 * HOUR] {
        host.set_now(at);
        runtime.block_on(tick(&program, &host, at));
    }
    runtime.block_on(async {
        assert_eq!(
            rows(&store, "SELECT count(*)::bigint FROM \"vote\"").await,
            vec![vec![SqlValue::Int8(1)]],
            "the withdrawn vote was purged"
        );
        assert_eq!(
            rows(
                &store,
                "SELECT \"votes\"::bigint FROM \"story\" WHERE \"headline\" = 'Tide'"
            )
            .await,
            vec![vec![SqlValue::Int8(1)]],
            "and taken off its story"
        );
        every_total_recounted(&store).await;
    });
    drop(host);
    databases.release(copy, false);
}

fn migrations(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
}

fn sql(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join(format!("database/migrations/{name}/postgres.sql")))
        .expect("postgres.sql")
}

/// Runs `sql` in a transaction of its own.
fn statement(url: &str, sql: &str) {
    let store = postgres(url).expect("store");
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begin");
        transaction.batch(sql).await.expect(sql);
        transaction.commit().await.expect("commit");
    });
}

fn counts(url: &str, sql: &str) -> Vec<Row> {
    let store = postgres(url).expect("store");
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(rows(&store, sql))
}

/// The story before it kept its cheers.
const UNCOUNTED: &str = "use news/types { Name }

/// A story readers cheer.
entity Story {
    id: Uuid
    headline: Name

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
";

#[test]
fn a_migration_works_a_total_out_from_the_records_there() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("totals-q17-migration");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in TYPES.iter().filter(|(path, _)| {
        !path.contains("todo_count")
            && !path.contains("project_full")
            && !path.ends_with("/count.jadpo")
    }) {
        write(&root, path, text);
    }
    write(&root, "domains/news/entities/story.jadpo", UNCOUNTED);
    for (path, text) in FILES.iter().filter(|(path, _)| {
        [
            "reader",
            "cheer.jadpo",
            "add_story",
            "add_reader",
            "cheer_story",
        ]
        .iter()
        .any(|kept| path.contains(kept))
    }) {
        write(&root, path, text);
    }
    ok(&jadpo(&root, &["migrate", "new", "initial"]));
    let url = if jadpo_test::live() {
        let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
        let url = server
            .create_database("totals_q17_migration")
            .expect("database");
        ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
        // Records written before any total: three cheers on one story,
        // one loud, and a story with none.
        statement(
            &url,
            "INSERT INTO reader (id, name) VALUES ('0192f0c4-0000-7000-8000-000000000001', 'Ann');
             INSERT INTO story (id, headline) VALUES ('0192f0c4-0000-7000-8000-00000000000a', 'Tide'), ('0192f0c4-0000-7000-8000-00000000000b', 'Moon');
             INSERT INTO cheer (id, story_id, reader_id, loud) VALUES
               (gen_random_uuid(), '0192f0c4-0000-7000-8000-00000000000a', '0192f0c4-0000-7000-8000-000000000001', true),
               (gen_random_uuid(), '0192f0c4-0000-7000-8000-00000000000a', '0192f0c4-0000-7000-8000-000000000001', false),
               (gen_random_uuid(), '0192f0c4-0000-7000-8000-00000000000a', '0192f0c4-0000-7000-8000-000000000001', false);",
        );
        Some(url)
    } else {
        None
    };

    // The story keeps its cheers from now on: a step of its own locks the
    // cheers against writes, makes the function and its triggers, and
    // works each total out from the cheers there.
    let counted = "use news/entities { Cheer }
use news/types { Count, Name }

/// A story readers cheer.
entity Story {
    id: Uuid
    headline: Name
    cheers: Count {
        total: count(Cheer.story_id)
    }
    loud: Count {
        total: count(Cheer.story_id, Cheer.loud == true)
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
";
    write(&root, "domains/news/entities/story.jadpo", counted);
    write(
        &root,
        "domains/news/types/count.jadpo",
        "/// How many of something.\ntype Count = Int {\n    min: 0\n}\n",
    );
    ok(&jadpo(&root, &["migrate", "new", "count_cheers"]));
    let names = migrations(&root);
    assert_eq!(names.len(), 2, "{names:?}");
    let added = sql(&root, names.last().expect("a migration"));
    for line in [
        "ALTER TABLE \"story\" ADD COLUMN \"cheers\" bigint NOT NULL DEFAULT 0;",
        "-- step: keep each total of a table there before, working it out with the table locked against writes\nLOCK TABLE \"cheer\" IN SHARE ROW EXCLUSIVE MODE;\nCREATE OR REPLACE FUNCTION \"jadpo_cheer_totals\"()",
        "CREATE TRIGGER \"jadpo_totals_insert\" AFTER INSERT ON \"cheer\" REFERENCING NEW TABLE AS \"jadpo new\" FOR EACH STATEMENT EXECUTE FUNCTION \"jadpo_cheer_totals\"();",
        "UPDATE \"story\" AS \"jadpo total\" SET \"loud\" = coalesce((SELECT count(*) FROM \"cheer\" WHERE \"cheer\".\"story_id\" = \"jadpo total\".\"id\" AND (\"loud\" = TRUE)), 0)",
    ] {
        assert!(added.contains(line), "{line}\n{added}");
    }
    ok(&jadpo(&root, &["check"]));
    let Some(url) = url else {
        return;
    };
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    let recount = "SELECT s.\"headline\", s.\"cheers\"::bigint, (SELECT count(*) FROM cheer c WHERE c.story_id = s.id)::bigint, s.\"loud\"::bigint, (SELECT count(*) FROM cheer c WHERE c.story_id = s.id AND c.loud)::bigint FROM story s ORDER BY s.\"headline\"";
    assert_eq!(
        counts(&url, recount),
        vec![
            vec![
                SqlValue::Text("Moon".into()),
                SqlValue::Int8(0),
                SqlValue::Int8(0),
                SqlValue::Int8(0),
                SqlValue::Int8(0)
            ],
            vec![
                SqlValue::Text("Tide".into()),
                SqlValue::Int8(3),
                SqlValue::Int8(3),
                SqlValue::Int8(1),
                SqlValue::Int8(1)
            ],
        ],
        "each total worked out to its recount"
    );
    // From then on the trigger keeps it, whoever writes: a statement
    // written around Jadpo, as a server on the build before writes, moves
    // it too.
    statement(
        &url,
        "UPDATE cheer SET story_id = '0192f0c4-0000-7000-8000-00000000000b' WHERE loud;
         INSERT INTO story (id, headline) VALUES ('0192f0c4-0000-7000-8000-00000000000c', 'Sun');",
    );
    assert_eq!(
        counts(&url, recount)
            .into_iter()
            .map(|row| (
                row[1].clone(),
                row[2].clone(),
                row[3].clone(),
                row[4].clone()
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                SqlValue::Int8(1),
                SqlValue::Int8(1),
                SqlValue::Int8(1),
                SqlValue::Int8(1)
            ),
            (
                SqlValue::Int8(0),
                SqlValue::Int8(0),
                SqlValue::Int8(0),
                SqlValue::Int8(0)
            ),
            (
                SqlValue::Int8(2),
                SqlValue::Int8(2),
                SqlValue::Int8(0),
                SqlValue::Int8(0)
            ),
        ],
        "kept by the trigger"
    );

    // A bound the stored records would pass refuses the migration, by
    // count, and applies nothing of its step.
    write(
        &root,
        "domains/news/types/few.jadpo",
        "/// A few: at most one.\ntype Few = Int {\n    min: 0\n    max: 1\n}\n",
    );
    write(
        &root,
        "domains/news/entities/story.jadpo",
        &counted
            .replace("use news/types { Count, Name }", "use news/types { Count, Few, Name }")
            .replace(
                "    policy: {",
                "    quiet: Few {\n        total: count(Cheer.story_id, Cheer.loud == false)\n    }\n\n    policy: {",
            ),
    );
    // The actions that add and move cheers would map its bound; this
    // build has none.
    for action in ["cheer_story", "move_cheer"] {
        fs::remove_file(root.join(format!("domains/news/actions/{action}.jadpo")))
            .expect("removed");
    }
    ok(&jadpo(&root, &["migrate", "new", "count_quiet"]));
    let refused = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_ne!(refused.code, 0, "{}", refused.stdout);
    let said = format!("{}{}", refused.stdout, refused.stderr);
    assert!(
        said.contains("`Story.quiet` would be past its bound for 1 stored record"),
        "{said}"
    );
    statement(
        &url,
        "UPDATE cheer SET loud = true WHERE id = (SELECT id FROM cheer WHERE NOT loud ORDER BY id LIMIT 1)",
    );
    ok(&jadpo(&root, &["migrate", "apply", "--url", &url]));
    assert_eq!(
        counts(&url, "SELECT s.quiet::bigint, (SELECT count(*) FROM cheer c WHERE c.story_id = s.id AND NOT c.loud)::bigint FROM story s ORDER BY s.headline")
            .into_iter()
            .filter(|row| row[0] != row[1])
            .count(),
        0,
        "worked out to its recount"
    );
}
