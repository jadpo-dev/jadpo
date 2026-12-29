//! Includes on live PostgreSQL (area 6, "Children and parents";
//! docs/compiler-runtime.md §2.6): however many a read has, those of one
//! level take one round trip, and what is read, and which problem is
//! reported, is what reading them one after another gives.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! live part.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::Output;
use jadpo_interp::Program;
use jadpo_runtime::{
    Clock, Ctx, Database, Env, Executor, Isolation, LocalFuture, Outcome, Row, SqlValue,
    StoreError, Transaction,
};
use jadpo_test::host::Harness;
use jadpo_test::wire::{Reaches, Sent, Wire};
use jadpo_value::Value;

use crate::support::cli::Jadpo;

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    Jadpo::default()
        .dated()
        .test_database()
        .without_run_time()
        .run(cwd, args)
}

/// A project's people and todos, and a todo's own person and remarks.
const BOARD: &[(&str, &str)] = &[
    (
        "types/label.jadpo",
        r#"/// What a person, a project or a todo is called.
type Label = Text {
    min_length: 1
    max_length: 40
}
"#,
    ),
    (
        "entities/person.jadpo",
        r#"use planning/types { Label }

/// Someone who has todos.
entity Person {
    id: Uuid
    name: Label

    policy: {
        read: [Access.public]
    }
}
"#,
    ),
    (
        "entities/project.jadpo",
        r#"use planning/entities { Person }
use planning/types { Label }

/// Todos done together.
entity Project {
    id: Uuid
    owner_id: Person.id {
        on_delete: OnDelete.restricted
    }
    second_id: Person.id? {
        on_delete: OnDelete.cleared
    }
    name: Label

    policy: {
        read: [Access.public]
    }
}
"#,
    ),
    (
        "entities/todo.jadpo",
        r#"use planning/entities { Person, Project }
use planning/types { Label }

/// Something to do.
entity Todo {
    id: Uuid
    project_id: Project.id {
        on_delete: OnDelete.cascade
    }
    asked_by: Person.id {
        on_delete: OnDelete.restricted
    }
    title: Label

    policy: {
        read: [Access.public]
    }
}
"#,
    ),
    (
        "entities/remark.jadpo",
        r#"use planning/entities { Todo }
use planning/types { Label }

/// What someone said of a todo.
entity Remark {
    id: Uuid
    todo_id: Todo.id {
        on_delete: OnDelete.cascade
    }
    body: Label

    policy: {
        read: [Access.public]
    }
}
"#,
    ),
    (
        "types/person_view.jadpo",
        r#"use planning/entities { Person }

/// A person, briefly.
type PersonView = Output {
    pick: [Person.name]
}
"#,
    ),
    (
        "types/remark_view.jadpo",
        r#"use planning/entities { Remark }

/// A remark, briefly.
type RemarkView = Output {
    pick: [Remark.body]
}
"#,
    ),
    (
        "types/todo_view.jadpo",
        r#"use planning/entities { Todo }
use planning/types { PersonView, RemarkView }

/// A todo with who asked for it and what was said.
type TodoView = Output {
    pick: [Todo.title]
    asked: PersonView
    remarks: List<RemarkView>
}
"#,
    ),
    (
        "types/project_view.jadpo",
        r#"use planning/entities { Project }
use planning/types { PersonView, TodoView }

/// A project with its people and its todos.
type ProjectView = Output {
    pick: [Project.name]
    owner: PersonView
    second: PersonView?
    todos: List<TodoView>
}
"#,
    ),
    (
        "queries/projects.jadpo",
        r#"use planning/entities { Project, Remark, Todo }
use planning/types { ProjectView }

/// Every project with all below it.
query projects() -> List<ProjectView> {
    from: Project
    order: [Project.name asc]
    limit: 20
    include: {
        owner: Project.owner_id
        second: Project.second_id
        todos: {
            via: Todo.project_id
            order: [Todo.title asc]
            limit: 3
            include: {
                asked: Todo.asked_by
                remarks: {
                    via: Remark.todo_id
                    order: [Remark.body asc]
                    limit: 2
                }
            }
        }
    }
}
"#,
    ),
    (
        "queries/people.jadpo",
        r#"use planning/entities { Person }
use planning/types { PersonView }

/// Everyone, by name.
query people() -> List<PersonView> {
    from: Person
    order: [Person.name asc]
    limit: 20
}
"#,
    ),
    (
        "types/which_people.jadpo",
        r#"/// Which page of the people.
type WhichPeople = Input {
    page_size: Int {
        min: 1
        max: 20
        default: 1
    }
    after: PageCursor {
        optional: true
    }
}
"#,
    ),
    (
        "queries/people_page.jadpo",
        r#"use planning/entities { Person }
use planning/types { PersonView, WhichPeople }

/// Everyone, a page at a time.
query people_page(input: WhichPeople) -> Page<PersonView> {
    from: Person
    order: [Person.name asc, Person.id asc]
    page: {
        size: input.page_size
        after: input.after
    }
}
"#,
    ),
    (
        "actions/list_people.jadpo",
        r#"use planning/queries { people }
use planning/types { PersonView }

/// Everyone, by name.
action list_people() -> List<PersonView> {
    return people()
}
"#,
    ),
    (
        "routes/board.jadpo",
        r#"use planning/actions { list_people }
use planning/queries { people, people_page, projects }
use planning/types { PersonView, ProjectView, WhichPeople }

/// The board, for a page of it.
routes Board {
    prefix: /board

    /// Everyone on it.
    GET /people {
        authentication: RouteAuthentication.none
        output: List<PersonView>
        run: people()
    }

    /// The first of them.
    GET /people/first {
        authentication: RouteAuthentication.none
        input: WhichPeople
        output: Page<PersonView>
        run: people_page(input)
    }

    /// Everyone on it, as an action lists them.
    GET /people/listed {
        authentication: RouteAuthentication.none
        output: List<PersonView>
        run: list_people()
    }

    /// Every project with all below it.
    GET /projects {
        authentication: RouteAuthentication.none
        output: List<ProjectView>
        run: projects()
    }
}
"#,
    ),
    (
        "actions/list_projects.jadpo",
        r#"use planning/queries { projects }
use planning/types { ProjectView }

/// Every project with all below it.
action list_projects() -> List<ProjectView> {
    return projects()
}
"#,
    ),
];

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("includes-{name}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("a folder");
    fs::write(root.join("app.jadpo"), "application {}\n").expect("write");
    for (path, text) in BOARD {
        let path = root.join("domains/planning").join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        fs::write(path, text).expect("write");
    }
    for args in [
        &["fmt"][..],
        &["migrate", "new", "initial"],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}\n{}{}", done.stdout, done.stderr);
    }
    root
}

/// A store whose transactions, unless they read `together`, run each read
/// by itself, as those of one that can't send several do.
struct Store {
    inner: jadpo_host_native::Postgres,
    together: bool,
}

struct OneByOneTransaction(Box<dyn Transaction>);

impl Database for Store {
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        Box::pin(async move {
            let inner = self.inner.begin_at(isolation).await?;
            if self.together {
                return Ok(inner);
            }
            Ok(Box::new(OneByOneTransaction(inner)) as Box<dyn Transaction>)
        })
    }
}

impl Transaction for OneByOneTransaction {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.0.query(sql, params)
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        self.0.execute(sql, params)
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        self.0.batch(sql)
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.0.savepoint()
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.0.release_savepoint()
    }

    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.0.rollback_to_savepoint()
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.0.commit()
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.0.rollback()
    }
}

/// What listing the projects gives, with the statements and the round
/// trips it took on a connection already open.
fn listed(program: &Program, url: &str, together: bool) -> (Outcome, Vec<String>, usize) {
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    let (inner, seen) = Wire::store(url, Reaches::Hyperdrive).expect("store");
    let id = program.plan().find("list_projects").expect("the action");
    runtime.block_on(async {
        inner
            .query_once("SELECT 1", &[])
            .await
            .expect("a connection");
        let host = Harness::new(Store { inner, together });
        seen.sent();
        seen.trips();
        let env = Env {
            seed: Some(1),
            clock: Clock::TEST,
        };
        let mut ctx = Ctx::of(program, &host, env);
        let outcome = program.run(&mut ctx, id, vec![]).await;
        let statements = seen
            .sent()
            .into_iter()
            .filter_map(|sent| match sent {
                Sent::Parse(_, sql) => Some(sql),
                _ => None,
            })
            .collect();
        (outcome, statements, seen.trips())
    })
}

/// What `GET path` answers, and the round trips it took on a connection
/// already open.
fn got(program: &Program, url: &str, path: &str) -> (u16, String, usize) {
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    let (store, seen) = Wire::store(url, Reaches::Hyperdrive).expect("store");
    runtime.block_on(async {
        store
            .query_once("SELECT 1", &[])
            .await
            .expect("a connection");
        let host = Harness::new(store);
        seen.trips();
        let env = Env {
            seed: Some(1),
            clock: Clock::TEST,
        };
        let mut ctx = Ctx::of(program, &host, env);
        let request = jadpo_runtime::http::Request {
            method: "GET".to_string(),
            path: path.to_string(),
            ..Default::default()
        };
        let response =
            jadpo_runtime::http::handle(&program.app(), program, &mut ctx, &request, "req_1").await;
        let body = String::from_utf8_lossy(&response.body).into_owned();
        (response.status, body, seen.trips())
    })
}

/// A `GET` running a query of one statement waits on the store once, its
/// transaction ended with it; one that reads more, or runs an action, whose
/// code may, ends it once that is done.
#[test]
fn a_get_of_one_statement_takes_one_round_trip() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("lone");
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server.create_database("lone_reads").expect("database");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    let loaded = jadpo_db::load(&root);
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    let store = jadpo_host_native::postgres(&url).expect("store");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begin");
        transaction
            .batch(
                "INSERT INTO person (id, name) VALUES ('00000001-0000-4000-8000-000000000001', 'Ada'), ('00000001-0000-4000-8000-000000000002', 'Grace');
                 INSERT INTO project (id, owner_id, name) VALUES ('00000002-0000-4000-8000-000000000001', '00000001-0000-4000-8000-000000000002', 'Compiler');",
            )
            .await
            .expect("the statements");
        transaction.commit().await.expect("commit");
    });
    assert_eq!(
        got(&program, &url, "/board/people"),
        (200, r#"[{"name":"Ada"},{"name":"Grace"}]"#.to_string(), 1)
    );
    let (status, page, trips) = got(&program, &url, "/board/people/first");
    assert_eq!((status, trips), (200, 1), "{page}");
    assert!(
        page.starts_with(r#"{"items":[{"name":"Ada"}],"next":""#),
        "{page}"
    );
    assert_eq!(
        got(&program, &url, "/board/people/listed"),
        (200, r#"[{"name":"Ada"},{"name":"Grace"}]"#.to_string(), 2)
    );
    assert_eq!(
        got(&program, &url, "/board/projects"),
        (
            200,
            r#"[{"name":"Compiler","owner":{"name":"Grace"},"second":null,"todos":[]}]"#
                .to_string(),
            3
        ),
        "the projects, what they include, and the end"
    );
}

#[test]
fn a_level_of_includes_takes_one_round_trip_and_reads_what_one_by_one_does() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("levels");
    let server = jadpo_test::database::server().unwrap_or_else(|e| panic!("{e}"));
    let url = server.create_database("includes").expect("database");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    let loaded = jadpo_db::load(&root);
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let run = |sql: &str| {
        let runtime = jadpo_host_native::Runtime::new().expect("runtime");
        let store = jadpo_host_native::postgres(&url).expect("store");
        runtime.block_on(async {
            let mut transaction = store.begin().await.expect("begin");
            transaction.batch(sql).await.expect("the statements");
            transaction.commit().await.expect("commit");
        });
    };

    // Nothing to include by: the one statement.
    let (nothing, statements, trips) = listed(&program, &url, true);
    assert_eq!(nothing, Outcome::Value(Value::list(vec![])));
    assert_eq!((statements.len(), trips), (1, 2));

    // Twelve projects sharing three owners, every third with a second
    // person, and none to five todos each, two people asking for them.
    run(
        "CREATE FUNCTION made(kind int, n int) RETURNS uuid LANGUAGE sql AS $$ SELECT format('%s-0000-4000-8000-%s', lpad(kind::text, 8, '0'), lpad(n::text, 12, '0'))::uuid $$;
         INSERT INTO person (id, name) SELECT made(1, n), 'person ' || n FROM generate_series(1, 5) n;
         INSERT INTO project (id, owner_id, second_id, name) SELECT made(2, n), made(1, n % 3 + 1), CASE WHEN n % 3 = 0 THEN made(1, 4) END, 'project ' || lpad(n::text, 2, '0') FROM generate_series(1, 12) n;
         INSERT INTO todo (id, project_id, asked_by, title) SELECT made(3, n * 10 + t), made(2, n), made(1, t % 2 + 4), 'todo ' || t FROM generate_series(1, 12) n, generate_series(1, n % 6) t;
         INSERT INTO remark (id, todo_id, body) SELECT made(4, row_number() OVER ()::int), todo.id, 'remark ' || r FROM todo, generate_series(1, 3) r WHERE todo.title <> 'todo 1'",
    );
    let (read, statements, trips) = listed(&program, &url, true);
    assert_eq!(statements.len(), 6, "{statements:?}");
    assert_eq!(trips, 4, "the projects, each level, and the end");
    let (one_by_one, sent, trips) = listed(&program, &url, false);
    assert_eq!(sent, statements, "the same statements in the same order");
    assert_eq!(trips, 7, "one for each");
    let Outcome::Value(Value::List(projects)) = &read else {
        panic!("{read:?}");
    };
    assert_eq!(projects.len(), 12);
    assert_eq!(read, one_by_one);
    // Down to the text of each value.
    assert_eq!(format!("{read:?}"), format!("{one_by_one:?}"));
    let text = format!("{:?}", projects[1]);
    let at = |part: &str| {
        text.find(part)
            .unwrap_or_else(|| panic!("no `{part}` in {text}"))
    };
    assert!(at("project 02") < at("person 3"), "{text}");
    assert!(at("person 3") < at("todo 1"), "{text}");
    assert!(at("todo 1") < at("todo 2"), "{text}");
    assert_eq!(text.matches("remark ").count(), 2, "{text}");

    // Two stored values break their field's rule. The one below the first
    // include that holds one is reported, though it was read after the
    // other: a todo's remark, before nothing; an owner, before either.
    let broken = |outcome: &Outcome| match outcome {
        Outcome::Fault(fault) => format!("{fault:?}"),
        other => panic!("{other:?}"),
    };
    run("ALTER TABLE remark DROP CONSTRAINT IF EXISTS remark_body_check;
         DO $$ DECLARE c record; BEGIN FOR c IN SELECT conrelid::regclass AS t, conname FROM pg_constraint WHERE contype = 'c' AND conrelid IN ('remark'::regclass, 'todo'::regclass, 'person'::regclass) LOOP EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', c.t, c.conname); END LOOP; END $$;
         UPDATE remark SET body = '' WHERE body = 'remark 1';
         UPDATE todo SET title = ''");
    for together in [true, false] {
        let (outcome, _, _) = listed(&program, &url, together);
        let why = broken(&outcome);
        assert!(why.contains("Remark.body"), "{why}");
    }
    run("UPDATE person SET name = '' WHERE name = 'person 1'");
    for together in [true, false] {
        let (outcome, _, _) = listed(&program, &url, together);
        let why = broken(&outcome);
        assert!(why.contains("Person.name"), "{why}");
    }

    // A level's second statement refused: its own reason, and the rule an
    // include before it broke is still found first.
    run("ALTER TABLE todo RENAME COLUMN title TO heading");
    for together in [true, false] {
        let (outcome, _, _) = listed(&program, &url, together);
        let why = broken(&outcome);
        assert!(why.contains("Person.name"), "{why}");
    }
    run("UPDATE person SET name = 'person 1' WHERE name = ''");
    let refused: Vec<String> = [true, false]
        .map(|together| broken(&listed(&program, &url, together).0))
        .to_vec();
    assert!(refused[0].contains("42703"), "{}", refused[0]);
    assert_eq!(refused[0], refused[1]);
}
