//! Passwords hold no snapshot (area 6, "Passwords hold no snapshot";
//! chunk 9.2b), live against PostgreSQL: an action loads a member, checks
//! their password, then keeps a new one's hash. What it read closes before
//! the password is checked, its write holds the member to the row version
//! it was loaded at, and a change made while the password was being checked
//! runs the whole action again. A password after a write still runs, in
//! the transaction that wrote.
//!
//! The host looks at the database from another connection while it is given
//! the work. The server is the one `JADPO_TEST_DATABASE_URL` names or one
//! started from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1`
//! skips them.

use std::cell::RefCell;

use jadpo_drivers::postgres::Postgres;
use jadpo_host_native::Runtime;
use jadpo_interp::{Executor, Outcome, Prepared, Program};
use jadpo_runtime::{Aside, Clock, Ctx, Database, Env, Host, LocalFuture, SqlValue};
use jadpo_value::Value;

const FILES: &[(&str, &str)] = &[
    ("app.jadpo", "application {}\n"),
    (
        "domains/club/types/member_password.jadpo",
        "/// What a member signs in with.\ntype MemberPassword = Password {}\n",
    ),
    (
        "domains/club/types/nickname.jadpo",
        "/// What a member is called.\ntype Nickname = Text {\n    max_length: 40\n}\n",
    ),
    (
        "domains/club/failures/wrong_password.jadpo",
        "type WrongPassword = Failure {\n    kind: FailureKind.invalid_value\n    message: \"That password is wrong.\"\n}\n",
    ),
    (
        "domains/club/entities/member.jadpo",
        "use club/types { Nickname }\n\n/// Someone who signs in.\nentity Member {\n    id: Uuid\n    nickname: Nickname\n    password_hash: PasswordHash\n\n    policy: {\n        create: [Access.public, Access.system]\n        read: [Access.public, Access.system]\n        update: [Access.public, Access.system]\n    }\n}\n",
    ),
    (
        "domains/club/actions/join.jadpo",
        "use club/entities { Member }\nuse club/types { MemberPassword, Nickname }\n\n/// Adds a member.\naction join(nickname: Nickname, password: MemberPassword) -> Member {\n    return Member.create {\n        set: {\n            nickname: nickname\n            password_hash: crypto.hash_password(password)\n        }\n    }\n}\n",
    ),
    (
        "domains/club/actions/rename.jadpo",
        "use club/entities { Member, MemberNotFound }\nuse club/failures { WrongPassword }\nuse club/types { MemberPassword, Nickname }\n\n/// Renames a member who gives their password: the read comes before the\n/// check, the write after it.\naction rename(member_id: Member.id, password: MemberPassword, nickname: Nickname) fails MemberNotFound, WrongPassword -> Member {\n    var member: Member = attempt Member.get(member_id)\n    if (crypto.verify_password(password, member.password_hash) == PasswordCheck.wrong) {\n        reject WrongPassword\n    }\n    return attempt Member.update(member.id) {\n        set: {\n            nickname: nickname\n        }\n    }\n}\n",
    ),
    (
        "domains/club/actions/rename_first.jadpo",
        "use club/entities { Member, MemberNotFound }\nuse club/failures { WrongPassword }\nuse club/types { MemberPassword, Nickname }\n\n/// As `rename`, with the write before the check, which undoes it.\naction rename_first(member_id: Member.id, password: MemberPassword, nickname: Nickname) fails MemberNotFound, WrongPassword -> Member {\n    var member: Member = attempt Member.update(member_id) {\n        set: {\n            nickname: nickname\n        }\n    }\n    if (crypto.verify_password(password, member.password_hash) == PasswordCheck.wrong) {\n        reject WrongPassword\n    }\n    return member\n}\n",
    ),
];

/// How many transactions other than its own a client has open on the
/// database.
const OPEN: &str = "SELECT count(*)::int4 FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND backend_type = 'client backend' AND xact_start IS NOT NULL";

/// One statement on its own, from another connection, on a thread of its
/// own since the action's runtime is busy on this one.
fn once(url: &str, sql: &str) -> Vec<Vec<SqlValue>> {
    std::thread::scope(|scope| {
        let ran = scope.spawn(|| {
            let runtime = Runtime::new().expect("a runtime");
            let store = jadpo_host_native::postgres(url).expect("a store");
            runtime
                .block_on(store.query_once(sql, &[]))
                .unwrap_or_else(|error| panic!("{sql}: {error:?}"))
        });
        ran.join().expect("ran")
    })
}

/// A host that, as it is given a password's work, counts the transactions
/// open and runs the next of `changes`. It has no clock, so a rerun is
/// never out of time.
struct Watching {
    store: Postgres,
    url: String,
    open: RefCell<Vec<SqlValue>>,
    changes: RefCell<Vec<String>>,
}

impl Host for Watching {
    fn database(&self, _store: &str) -> Option<&dyn Database> {
        Some(&self.store)
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        bytes.fill(7);
        true
    }

    fn aside(&self, work: Aside) -> LocalFuture<'_, ()> {
        let open = once(&self.url, OPEN);
        self.open.borrow_mut().extend(open.into_iter().flatten());
        if let Some(sql) = self.changes.borrow_mut().pop() {
            once(&self.url, &sql);
        }
        work();
        Box::pin(std::future::ready(()))
    }
}

#[test]
fn a_password_holds_no_snapshot_and_a_change_meanwhile_reruns_the_action() {
    let root = std::env::temp_dir().join(format!("jadpo-9.2b-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in FILES {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
    let terminal = jadpo_term::Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", "1792504800")
        .with_cwd(&root);
    let migrated = jadpo_cli::run(
        &["migrate".to_string(), "new".into(), "initial".into()],
        &terminal,
    );
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    if !jadpo_test::live() {
        return;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::new(Prepared::load(&loaded.db, loaded.project).unwrap_or_else(
        |problems| {
            panic!(
                "the project checks: {:?}",
                problems.iter().map(|p| &p.message).collect::<Vec<_>>()
            )
        },
    ));
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let runtime = Runtime::new().expect("a runtime");
    let host = Watching {
        store: jadpo_host_native::postgres(&url).expect("a store"),
        url: url.clone(),
        open: RefCell::default(),
        changes: RefCell::default(),
    };
    // Each run its own seed, so the records it makes have their own ids.
    let run = |seed: u64, name: &str, args: Vec<Value>| {
        let id = program.plan().find(name).expect("the action");
        let env = Env {
            seed: Some(seed),
            clock: Clock::TEST,
        };
        let mut ctx = Ctx::of(&program, &host, env);
        let outcome = runtime.block_on(program.run(&mut ctx, id, args));
        (outcome, host.open.take())
    };
    let member = |outcome: Outcome, field: &str| match outcome {
        Outcome::Value(Value::Record(member)) => member.get(field).expect("the field").clone(),
        other => panic!("{other:?}"),
    };
    let password = || Value::text("correct horse battery staple");
    let (joined, _) = run(1, "join", vec![Value::text("Ada"), password()]);
    let id = member(joined, "id");
    let Value::Uuid(bytes) = &id else {
        panic!("an id");
    };
    let update =
        format!("UPDATE \"member\" SET \"nickname\" = 'Countess' WHERE \"id\" = '{bytes}'");
    let stored = || {
        let sql = format!("SELECT \"nickname\" FROM \"member\" WHERE \"id\" = '{bytes}'");
        once(&url, &sql)
    };
    let named = |name: &str| vec![vec![SqlValue::Text(name.into())]];
    let given = |password: Value, name: &str| vec![id.clone(), password, Value::text(name)];

    // Nothing changes meanwhile: the read closed, and one check.
    let (renamed, open) = run(2, "rename", given(password(), "Bea"));
    assert_eq!(member(renamed, "nickname"), Value::text("Bea"));
    assert_eq!(open, [SqlValue::Int4(0)], "no transaction held");

    // The member changes while the password is checked: the write finds the
    // row changed since it was loaded, and the action runs again.
    host.changes.borrow_mut().push(update);
    let (renamed, open) = run(3, "rename", given(password(), "Cat"));
    assert_eq!(member(renamed, "nickname"), Value::text("Cat"));
    assert_eq!(open, [SqlValue::Int4(0), SqlValue::Int4(0)], "ran again");
    assert_eq!(stored(), named("Cat"));

    // The password itself changes meanwhile: the rerun checks the new one,
    // so the old one is refused though it was right when first read.
    host.changes.borrow_mut().push(format!(
        "UPDATE \"member\" SET \"password_hash\" = '$argon2id$v=19$m=8,t=1,p=1$c29tZXNhbHQ$AAAAAAAAAAAAAAAAAAAAAA' WHERE \"id\" = '{bytes}'"
    ));
    let (refused, open) = run(4, "rename", given(password(), "Dot"));
    assert!(matches!(refused, Outcome::Failed(_)), "{refused:?}");
    assert_eq!(open.len(), 2);
    assert_eq!(stored(), named("Cat"));

    // A password after a write is checked in the transaction that wrote,
    // and a wrong one undoes the write.
    let (refused, open) = run(5, "rename_first", given(password(), "Eve"));
    assert!(matches!(refused, Outcome::Failed(_)), "{refused:?}");
    assert_eq!(open, [SqlValue::Int4(1)], "the write's transaction");
    assert_eq!(stored(), named("Cat"));
    let _ = std::fs::remove_dir_all(&root);
}
