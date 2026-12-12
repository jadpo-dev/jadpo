//! A provider's list walked by an action that makes outside calls (area
//! 12, "Items that make outside calls"; chunk J6), live against
//! PostgreSQL and a provider started in the test: a run whose `each:`
//! action sends each member of a club a welcome pack takes the list one
//! item at a time, each item a batch of its own, its call keyed from the
//! run and the member's `id`. The run asks for each page once, and keeps
//! the cursor of the page in hand and the `id`s of its members done.
//!
//! A run that dies at an item's boundary, before or after the item's
//! commit, asks for the page again and does the members whose `id` isn't
//! among those done: a member whose commit died is sent again under the
//! key it was first sent with, and one whose commit stood isn't sent
//! again. Members the provider adds, removes or takes off its list as
//! they are sent never make a member be sent twice or passed over, and
//! the run carries on; a member started and not committed is finished
//! first, from the page or, once the provider no longer lists it, from
//! the copy the run kept as its first call started, a call with no key
//! never sent again but `outcome_unknown`. A page that lists one member
//! twice ends the run `failed`.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use jadpo_drivers::package::JsonHttp;
use jadpo_host_native::fetch::NativeFetch;
use jadpo_host_native::{Postgres, Runtime};
use jadpo_interp::{Executor, Outcome, Prepared, Program};
use jadpo_runtime::batches::{BatchStart, Ran};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::runner::Deferred;
use jadpo_runtime::{Database, Isolation, LocalFuture, Row, SqlValue, StoreError, Transaction};
use jadpo_test::host::Harness;

use crate::support::fake_provider::{FakeProvider, Request};

/// The club's package, at `sandbox`, and a club domain whose run sends each
/// member a welcome pack and keeps it: under an idempotency key when
/// `keyed`, with none otherwise.
fn files(sandbox: &str, keyed: bool) -> Vec<(&'static str, String)> {
    vec![
        (
            "app.jadpo",
            r#"application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        clubs: {
            package: AcmeClubs.v1
            domains: [club]
            environment: config.clubs_environment
        }
    }
}
"#
            .to_string(),
        ),
        (
            "config.jadpo",
            "config {\n    clubs_environment: ProviderEnvironment\n}\n".to_string(),
        ),
        (
            "shared/providers/acme_clubs/v1/package.jadpo",
            "/// Acme Clubs' membership API.\npackage AcmeClubs.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n"
                .to_string(),
        ),
        (
            "shared/providers/acme_clubs/v1/provider.jadpo",
            format!(
                r#"/// Acme Clubs' membership API.
provider {{
    protocol: Protocol.json_http
    hosts: {{
        live: "https://api.acme-clubs.example"
        sandbox: "{sandbox}"
    }}
    idempotency: {{
        header: "Idempotency-Key"
        window: 24h
        max_length: 255
    }}
    error_code: "error.code"
}}
"#
            ),
        ),
        (
            "shared/providers/acme_clubs/v1/resources/members.jadpo",
            r#"public resource members {
    list: {
        method: HttpMethod.get
        path: "/v1/members"
        input: MembersAsked
        output: Page<Member>
        changes: false
        source: PackageSource.written
    }
}
"#
            .to_string(),
        ),
        (
            "shared/providers/acme_clubs/v1/resources/welcome_packs.jadpo",
            format!(
                r#"public resource welcome_packs {{
    create: {{
        method: HttpMethod.post
        path: "/v1/welcome-packs"
        input: WelcomePackAsked
        output: WelcomePack
        changes: true
{keyed}        source: PackageSource.written
    }}
}}
"#,
                keyed = if keyed { "        idempotent: true\n" } else { "" }
            ),
        ),
        (
            "shared/providers/acme_clubs/v1/types/member_id.jadpo",
            "/// The club's reference for a member.\npublic type MemberId = Text {\n    max_length: 40\n}\n"
                .to_string(),
        ),
        (
            "shared/providers/acme_clubs/v1/types/member.jadpo",
            "/// One member of the club.\npublic type Member = Object {\n    id: MemberId\n}\n"
                .to_string(),
        ),
        (
            "shared/providers/acme_clubs/v1/types/members_asked.jadpo",
            "/// Which page of the club's members to list.\npublic type MembersAsked = Object {\n    after: PageCursor? {\n        personal: none\n    }\n}\n"
                .to_string(),
        ),
        (
            "shared/providers/acme_clubs/v1/types/welcome_pack_asked.jadpo",
            "/// Which member a welcome pack goes to.\npublic type WelcomePackAsked = Object {\n    member: MemberId {\n        personal: none\n    }\n}\n"
                .to_string(),
        ),
        (
            "shared/providers/acme_clubs/v1/types/welcome_pack.jadpo",
            "/// A welcome pack on its way.\npublic type WelcomePack = Object {\n    id: Text\n}\n"
                .to_string(),
        ),
        (
            "domains/club/entities/welcome.jadpo",
            r#"/// A member's welcome pack, once sent.
entity Welcome {
    id: Uuid
    pack: Text

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
"#
            .to_string(),
        ),
        (
            "domains/club/actions/send_welcome.jadpo",
            r#"use app { clubs }
use club/entities { Welcome }
use shared/providers/acme_clubs

/// Sends one member a welcome pack, then keeps it: the call first, the
/// write after it.
action send_welcome(member: AcmeClubs.Member) -> Unit {
    var asked: AcmeClubs.WelcomePackAsked = AcmeClubs.WelcomePackAsked {
        member: member.id
    }
    var pack: AcmeClubs.WelcomePack = clubs.welcome_packs.create(asked)
    var welcome: Welcome = Welcome.create {
        set: {
            pack: pack.id
        }
    }
    assert welcome.pack == welcome.pack
}
"#
            .to_string(),
        ),
        (
            "domains/club/actions/send_welcome_packs.jadpo",
            r#"use app { clubs }
use club/actions { send_welcome }
use shared/providers/acme_clubs

/// Sends every member of the club a welcome pack, one at a time.
action send_welcome_packs() -> BatchRun {
    var asked_for: AcmeClubs.MembersAsked = AcmeClubs.MembersAsked {
        after: none
    }
    return batches.each(
        from: clubs.members.list(asked_for),
        each: member -> send_welcome(member)
    )
}
"#
            .to_string(),
        ),
    ]
}

fn root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("jadpo-j6-{name}-{}", std::process::id()))
}

fn jadpo(root: &Path, args: &[&str]) -> jadpo_cli::Output {
    let terminal = jadpo_term::Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", "1792504800")
        .with_cwd(root);
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    jadpo_cli::run(&args, &terminal)
}

/// Writes the project at `root` and its first migration.
fn project(root: &Path, sandbox: &str, keyed: bool) {
    let _ = std::fs::remove_dir_all(root);
    for (path, text) in files(sandbox, keyed) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
    let migrated = jadpo(root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
}

/// The project's program, with the club's sandbox chosen.
fn program(root: &Path) -> Program {
    let loaded = jadpo_db::load(root);
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:?}",
            problems.iter().map(|p| &p.message).collect::<Vec<_>>()
        )
    });
    let variables = |name: &str| -> Option<String> {
        match name {
            "CLUBS_ENVIRONMENT" => Some("sandbox".into()),
            _ => None,
        }
    };
    let values = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    Program::new(prepared).with_config(&values)
}

/// Where a run dies: at the `n`th transaction from now that writes its
/// position, before that transaction's commit, keeping nothing it did, or
/// just after it, the commit standing but its runner gone.
#[derive(Clone, Copy, Debug)]
enum Crash {
    Before(u32),
    After(u32),
}

/// The store, whose transactions may die as [`Crash`] says.
struct Crashing {
    db: Postgres,
    crash: Rc<Cell<Option<Crash>>>,
}

impl Database for Crashing {
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        let crash = Rc::clone(&self.crash);
        Box::pin(async move {
            let inner = self.db.begin_at(isolation).await?;
            Ok(Box::new(Dying {
                inner,
                advanced: false,
                crash,
            }) as Box<dyn Transaction>)
        })
    }

    fn query_once<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.db.query_once(sql, params)
    }
}

/// A transaction that may die at its commit.
struct Dying {
    inner: Box<dyn Transaction>,
    /// It wrote a run's position.
    advanced: bool,
    crash: Rc<Cell<Option<Crash>>>,
}

impl Transaction for Dying {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.inner.query(sql, params)
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        if sql.starts_with("UPDATE \"jadpo_batch_runs\" SET \"position\"") {
            self.advanced = true;
        }
        self.inner.execute(sql, params)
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
        let Dying {
            inner,
            advanced,
            crash,
        } = *self;
        Box::pin(async move {
            match crash.get().filter(|_| advanced) {
                Some(Crash::Before(left)) if left <= 1 => {
                    crash.set(None);
                    let _ = inner.rollback().await;
                    Err(StoreError::Unavailable)
                }
                Some(Crash::After(left)) if left <= 1 => {
                    crash.set(None);
                    inner.commit().await?;
                    Err(StoreError::Unavailable)
                }
                Some(Crash::Before(left)) => {
                    crash.set(Some(Crash::Before(left - 1)));
                    inner.commit().await
                }
                Some(Crash::After(left)) => {
                    crash.set(Some(Crash::After(left - 1)));
                    inner.commit().await
                }
                None => inner.commit().await,
            }
        })
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        self.inner.rollback()
    }
}

/// The time the test starts at, which a run's leases are counted from.
const START: i64 = 1_800_000_000_000;

/// One statement on its own, from another connection.
fn once(url: &str, sql: &str) -> Vec<Vec<SqlValue>> {
    let runtime = Runtime::new().expect("a runtime");
    let store = jadpo_host_native::postgres(url).expect("a store");
    runtime
        .block_on(store.query_once(sql, &[]))
        .unwrap_or_else(|error| panic!("{sql}: {error:?}"))
}

/// How many transactions other than its own are open on the database
/// `url` names by a client: the runtime's.
const OPEN: &str = "SELECT count(*)::int4 FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND backend_type = 'client backend' AND xact_start IS NOT NULL";

/// A project checked and migrated, its program, and a database of its
/// own.
struct Loaded {
    _root: PathBuf,
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

fn load(name: &str, provider: &FakeProvider) -> Option<Loaded> {
    load_as(name, provider, true)
}

/// [`load`], its welcome packs sent with no key unless `keyed`.
fn load_as(name: &str, provider: &FakeProvider, keyed: bool) -> Option<Loaded> {
    let root = root(name);
    project(&root, &provider.url, keyed);
    if !jadpo_test::live() {
        return None;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = program(&root);
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    Some(Loaded {
        _root: root,
        program,
        _databases: databases,
        url,
    })
}

/// The club's members as the provider lists them now, a page each: a
/// test changes them between a crash and the run taken up again. Page
/// `n` after the first is asked for with the cursor `p<n>`, which stays
/// that page however the others change, as a cursor does.
#[derive(Clone)]
struct Club {
    pages: Arc<Mutex<Vec<Vec<&'static str>>>>,
    /// The club lists only members not yet sent a pack, so sending one
    /// takes them off its list: a consuming walk.
    taking: bool,
}

impl Club {
    /// Serves `pages` at `provider`, and sends each welcome pack as
    /// `pack-<member>`.
    fn serve(provider: &FakeProvider, pages: Vec<Vec<&'static str>>) -> Club {
        Club::serve_as(provider, pages, false)
    }

    /// Serves `pages` as [`Club::serve`] does, taking each member off its
    /// list once sent a pack.
    fn serve_taking(provider: &FakeProvider, pages: Vec<Vec<&'static str>>) -> Club {
        Club::serve_as(provider, pages, true)
    }

    fn serve_as(provider: &FakeProvider, pages: Vec<Vec<&'static str>>, taking: bool) -> Club {
        let club = Club {
            pages: Arc::new(Mutex::new(pages)),
            taking,
        };
        let served = club.clone();
        provider.respond(move |request| {
            if request.method == "GET" {
                let pages = served.pages.lock().expect("pages");
                let at = after(request).map_or(0, |cursor| {
                    cursor
                        .trim_start_matches('p')
                        .parse::<usize>()
                        .expect("a cursor the club gave")
                        - 1
                });
                let items: Vec<serde_json::Value> = pages
                    .get(at)
                    .into_iter()
                    .flatten()
                    .map(|member| serde_json::json!({ "id": member }))
                    .collect();
                let next = if at + 1 < pages.len() {
                    serde_json::Value::from(format!("p{}", at + 2))
                } else {
                    serde_json::Value::Null
                };
                (
                    200,
                    serde_json::json!({ "items": items, "next": next }).to_string(),
                )
            } else {
                let member = request.json()["member"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                if served.taking {
                    for page in served.pages.lock().expect("pages").iter_mut() {
                        page.retain(|listed| *listed != member);
                    }
                }
                (
                    201,
                    serde_json::json!({ "id": format!("pack-{member}") }).to_string(),
                )
            }
        });
        club
    }

    /// Changes the first page to `members`.
    fn first_page(&self, members: Vec<&'static str>) {
        self.pages.lock().expect("pages")[0] = members;
    }
}

/// The cursor a request for a page of members was sent with.
fn after(request: &Request) -> Option<String> {
    let (_, query) = request.path.split_once('?')?;
    query.split('&').find_map(|pair| {
        pair.strip_prefix("after=")
            .filter(|cursor| !cursor.is_empty())
            .map(str::to_string)
    })
}

/// The stand a test runs on: the program, the harness over its store, the
/// crash it can arm, the host and the time it has reached.
struct Stand<'a> {
    loaded: &'a Loaded,
    runtime: Runtime,
    harness: Harness<Crashing>,
    crash: Rc<Cell<Option<Crash>>>,
    now: Cell<i64>,
}

impl<'a> Stand<'a> {
    fn new(loaded: &'a Loaded) -> Stand<'a> {
        let crash = Rc::new(Cell::new(None));
        let store = Crashing {
            db: jadpo_host_native::postgres(&loaded.url).expect("a store"),
            crash: Rc::clone(&crash),
        };
        Stand {
            loaded,
            runtime: Runtime::new().expect("a runtime"),
            harness: Harness::new(store).at(START).random_from(1),
            crash,
            now: Cell::new(START),
        }
    }

    fn host(&self) -> Faked<&Harness<Crashing>> {
        let driver: Rc<dyn Capability> = Rc::new(JsonHttp::new(NativeFetch::new()));
        Faked::new(&self.harness).with("clubs", driver)
    }

    /// Starts the run over every member, and runs it as far as one runner
    /// goes, dying where `crash` says.
    fn start(&self, crash: Option<Crash>) -> Ran {
        let host = self.host();
        let program = &self.loaded.program;
        let id = program
            .plan()
            .find("send_welcome_packs")
            .expect("the action");
        let mut ctx = self.harness.ctx_on(program, &host);
        let outcome = self.runtime.block_on(program.run(&mut ctx, id, Vec::new()));
        assert!(matches!(outcome, Outcome::Value(_)), "{outcome:?}");
        let started: Vec<BatchStart> = ctx
            .take_deferred()
            .into_iter()
            .filter_map(|work| match work {
                Deferred::Batch(start) => Some(start),
                _ => None,
            })
            .collect();
        let [started] = started.as_slice() else {
            panic!("one run left for after the action: {started:?}");
        };
        self.crash.set(crash);
        let (ran, _) = self
            .runtime
            .block_on(jadpo_runtime::batches::run(program, &host, started));
        ran
    }

    /// Takes the run up again once its lease has lapsed, as the tick does,
    /// dying where `crash` says.
    fn resume(&self, crash: Option<Crash>) -> Ran {
        let later = self.now.get() + jadpo_runtime::lease::LONGEST_MS + 1_000;
        self.now.set(later);
        self.harness.set_now(later);
        self.crash.set(crash);
        let host = self.host();
        let (resumed, _) = self.runtime.block_on(jadpo_runtime::batches::resume(
            &self.loaded.program,
            &host,
            later,
        ));
        let [(_, ran)] = resumed.as_slice() else {
            panic!("one run taken up: {resumed:?}");
        };
        ran.clone()
    }

    /// The run's state, items done and problems, as its row keeps them.
    fn kept(&self) -> Vec<SqlValue> {
        once(
            &self.loaded.url,
            "SELECT \"state\", \"items_done\"::int4, \"problems\"::int4 FROM \"jadpo_batch_runs\"",
        )
        .into_iter()
        .next()
        .expect("the run's row")
    }

    /// Each welcome pack sent and kept, `pack-<member>`, with how many
    /// times.
    fn welcomed(&self) -> Vec<(String, i32)> {
        once(
            &self.loaded.url,
            "SELECT \"pack\", count(*)::int4 FROM \"welcome\" GROUP BY \"pack\" ORDER BY \"pack\"",
        )
        .into_iter()
        .map(|row| match row.as_slice() {
            [SqlValue::Text(pack), SqlValue::Int4(times)] => (pack.clone(), *times),
            other => panic!("not a welcome: {other:?}"),
        })
        .collect()
    }
}

fn running(done: i32) -> Vec<SqlValue> {
    vec![
        SqlValue::Text("running".into()),
        SqlValue::Int4(done),
        SqlValue::Int4(0),
    ]
}

fn ended(state: &str, done: i32) -> Vec<SqlValue> {
    vec![
        SqlValue::Text(state.into()),
        SqlValue::Int4(done),
        SqlValue::Int4(0),
    ]
}

/// Each page of members the provider was asked for, by the cursor it was
/// asked with.
fn asked(provider: &FakeProvider) -> Vec<Option<String>> {
    provider
        .requests()
        .iter()
        .filter(|request| request.method == "GET")
        .map(after)
        .collect()
}

/// Each welcome pack sent: the member it went to and the key it was sent
/// under.
fn sent(provider: &FakeProvider) -> Vec<(String, String)> {
    provider
        .requests()
        .iter()
        .filter(|request| request.method == "POST")
        .map(|request| {
            (
                request.json()["member"]
                    .as_str()
                    .expect("a member")
                    .to_string(),
                request
                    .header("idempotency-key")
                    .expect("a keyed call")
                    .to_string(),
            )
        })
        .collect()
}

/// Whether each member's packs went under one key, a key of its own.
fn keyed_by_member(sent: &[(String, String)]) {
    for (member, key) in sent {
        for (other, other_key) in sent {
            assert_eq!(
                member == other,
                key == other_key,
                "{member} and {other} under {key} and {other_key}"
            );
        }
    }
}

fn members(sent: &[(String, String)]) -> Vec<&str> {
    sent.iter().map(|(member, _)| member.as_str()).collect()
}

fn welcomes(members: &[&str]) -> Vec<(String, i32)> {
    members
        .iter()
        .map(|member| (format!("pack-{member}"), 1))
        .collect()
}

/// Each page is asked for once, and each member's call goes out with no
/// transaction open, under a key of its own, its welcome committing with
/// the run's place before the next member's call.
#[test]
fn each_member_is_a_batch_of_its_own_from_the_page_in_hand() {
    let provider = FakeProvider::start();
    let Some(loaded) = load("items", &provider) else {
        return;
    };
    Club::serve(&provider, vec![vec!["m-1", "m-2"], vec!["m-3"]]);
    let open_while_out: Arc<Mutex<Vec<i32>>> = Arc::default();
    {
        let open_while_out = Arc::clone(&open_while_out);
        let url = loaded.url.clone();
        provider.hold(move |request| {
            if request.method == "POST" {
                let open = match once(&url, OPEN).first().and_then(|row| row.first()) {
                    Some(SqlValue::Int4(n)) => *n,
                    other => panic!("not a count: {other:?}"),
                };
                open_while_out.lock().expect("open").push(open);
            }
        });
    }
    let stand = Stand::new(&loaded);
    assert_eq!(stand.start(None), Ran::Finished);
    assert_eq!(
        asked(&provider),
        [None, Some("p2".to_string())],
        "each page asked for once"
    );
    let sent = sent(&provider);
    assert_eq!(members(&sent), ["m-1", "m-2", "m-3"]);
    keyed_by_member(&sent);
    assert_eq!(
        *open_while_out.lock().expect("open"),
        [0, 0, 0],
        "no transaction open while a member's call was out"
    );
    assert_eq!(stand.welcomed(), welcomes(&["m-1", "m-2", "m-3"]));
    assert_eq!(stand.kept(), ended("finished", 3));
}

/// A run that dies at each member's boundary, before its commit and then
/// after it, asks for the page again each time: the member whose commit
/// died is sent again under the key it was first sent with, and the one
/// whose commit stood isn't sent again (roadmap J6's "Done when").
#[test]
fn a_crash_at_each_items_boundary_sends_no_call_under_a_new_key() {
    let provider = FakeProvider::start();
    let Some(loaded) = load("crashes", &provider) else {
        return;
    };
    Club::serve(&provider, vec![vec!["m-1", "m-2"], vec!["m-3"]]);
    let stand = Stand::new(&loaded);
    let mut ran = stand.start(Some(Crash::Before(1)));
    for done in 0..3 {
        assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
        assert_eq!(stand.kept(), running(done), "its commit died");
        ran = stand.resume(Some(Crash::After(1)));
        assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
        assert_eq!(stand.kept(), running(done + 1), "its commit stood");
        if done < 2 {
            ran = stand.resume(Some(Crash::Before(1)));
        }
    }
    assert_eq!(stand.resume(None), Ran::Finished);
    let sent = sent(&provider);
    assert_eq!(
        members(&sent),
        ["m-1", "m-1", "m-2", "m-2", "m-3", "m-3"],
        "each member sent again only after its commit died"
    );
    keyed_by_member(&sent);
    let first = Some("p2".to_string());
    assert_eq!(
        asked(&provider),
        [None, None, None, None, first.clone(), first],
        "the page in hand asked for again by each runner taking the run up"
    );
    assert_eq!(stand.welcomed(), welcomes(&["m-1", "m-2", "m-3"]));
    assert_eq!(stand.kept(), ended("finished", 3));
}

/// Members the club adds or removes while the run is stopped never make
/// one be sent twice or passed over: a member sent again goes under its
/// first key wherever it has moved on the page, one who joined is sent a
/// pack wherever on the page they joined, and those who left take nothing
/// with them that is still to do.
#[test]
fn a_page_changed_between_crash_and_resume_does_no_member_twice() {
    let provider = FakeProvider::start();
    let Some(loaded) = load("changed", &provider) else {
        return;
    };
    let club = Club::serve(
        &provider,
        vec![vec!["m-1", "m-2", "m-3", "m-4"], vec!["m-5"]],
    );
    let stand = Stand::new(&loaded);
    // `m-2`'s call goes out and its commit dies.
    let ran = stand.start(Some(Crash::Before(2)));
    assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
    assert_eq!(stand.kept(), running(1));
    // A member joins at the front: by position the run would take `m-1`
    // for `m-2`.
    club.first_page(vec!["m-0", "m-1", "m-2", "m-3", "m-4"]);
    // `m-2` again first, the member started and not committed, then
    // `m-0`, whose commit stands as its runner dies.
    let ran = stand.resume(Some(Crash::After(2)));
    assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
    assert_eq!(stand.kept(), running(3));
    // Two members leave: by position the run would pass over `m-3`.
    club.first_page(vec!["m-0", "m-3", "m-4"]);
    assert_eq!(stand.resume(None), Ran::Finished);
    let sent = sent(&provider);
    assert_eq!(
        members(&sent),
        ["m-1", "m-2", "m-2", "m-0", "m-3", "m-4", "m-5"]
    );
    keyed_by_member(&sent);
    assert_eq!(
        stand.welcomed(),
        welcomes(&["m-0", "m-1", "m-2", "m-3", "m-4", "m-5"]),
        "each member once"
    );
    assert_eq!(stand.kept(), ended("finished", 6));
}

/// A consuming walk, over a list each item leaves as it is done, that dies
/// partway through a page: the page asked for again no longer lists the
/// members done, and the run carries on with those left, each member done
/// exactly once and the run finished.
#[test]
fn a_consuming_walk_taken_up_mid_page_does_each_member_once() {
    let provider = FakeProvider::start();
    let Some(loaded) = load("consuming", &provider) else {
        return;
    };
    Club::serve_taking(
        &provider,
        vec![vec!["m-1", "m-2", "m-3"], vec!["m-4", "m-5"]],
    );
    let stand = Stand::new(&loaded);
    // `m-2`'s commit stands as its runner dies, partway through the first
    // page, which now lists only `m-3`.
    let ran = stand.start(Some(Crash::After(2)));
    assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
    assert_eq!(stand.kept(), running(2));
    // `m-3`, then `m-4`, whose commit stands as its runner dies partway
    // through the second page.
    let ran = stand.resume(Some(Crash::After(2)));
    assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
    assert_eq!(stand.kept(), running(4));
    assert_eq!(stand.resume(None), Ran::Finished);
    let sent = sent(&provider);
    assert_eq!(members(&sent), ["m-1", "m-2", "m-3", "m-4", "m-5"]);
    keyed_by_member(&sent);
    let second = Some("p2".to_string());
    assert_eq!(
        asked(&provider),
        [None, None, second.clone(), second],
        "each page asked for again by the runner taking the run up"
    );
    assert_eq!(
        stand.welcomed(),
        welcomes(&["m-1", "m-2", "m-3", "m-4", "m-5"])
    );
    assert_eq!(stand.kept(), ended("finished", 5));
}

/// A consuming walk whose item's own call takes it off the list, its
/// runner dying after that call and before its commit: the page asked for
/// again no longer lists it, and the run finishes it from the copy kept
/// as its first call started, sending the call again under the key it was
/// first sent with, so its writes land and nothing is lost.
#[test]
fn an_item_its_own_call_took_off_the_list_is_finished_from_its_copy() {
    let provider = FakeProvider::start();
    let Some(loaded) = load("taken", &provider) else {
        return;
    };
    Club::serve_taking(&provider, vec![vec!["m-1", "m-2", "m-3"]]);
    let stand = Stand::new(&loaded);
    // `m-2`'s pack is sent, taking it off the list, and its commit dies.
    let ran = stand.start(Some(Crash::Before(2)));
    assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
    assert_eq!(stand.kept(), running(1));
    assert_eq!(stand.welcomed(), welcomes(&["m-1"]));
    assert_eq!(stand.resume(None), Ran::Finished);
    let sent = sent(&provider);
    assert_eq!(members(&sent), ["m-1", "m-2", "m-2", "m-3"]);
    keyed_by_member(&sent);
    assert_eq!(asked(&provider), [None, None]);
    assert_eq!(stand.welcomed(), welcomes(&["m-1", "m-2", "m-3"]));
    assert_eq!(stand.kept(), ended("finished", 3));
}

/// The same with a pack sent under no key: sent again, it could be sent
/// twice, so the member's call is never sent again blindly. It is the
/// item's problem, `outcome_unknown`, for an operator, and the run goes on.
#[test]
fn a_keyless_call_of_an_item_started_before_is_outcome_unknown() {
    let provider = FakeProvider::start();
    let Some(loaded) = load_as("keyless", &provider, false) else {
        return;
    };
    Club::serve_taking(&provider, vec![vec!["m-1", "m-2", "m-3"]]);
    let stand = Stand::new(&loaded);
    let ran = stand.start(Some(Crash::Before(2)));
    assert!(matches!(ran, Ran::Paused(_)), "{ran:?}");
    assert_eq!(stand.resume(None), Ran::Finished);
    let requests = provider.requests();
    let posts: Vec<&Request> = requests
        .iter()
        .filter(|request| request.method == "POST")
        .collect();
    assert_eq!(
        posts
            .iter()
            .map(|request| request.json()["member"]
                .as_str()
                .unwrap_or_default()
                .to_string())
            .collect::<Vec<_>>(),
        ["m-1", "m-2", "m-3"],
        "`m-2`'s pack sent once"
    );
    assert!(
        posts
            .iter()
            .all(|request| request.header("idempotency-key").is_none()),
        "no pack sent under a key"
    );
    assert_eq!(stand.welcomed(), welcomes(&["m-1", "m-3"]));
    assert_eq!(
        stand.kept(),
        vec![
            SqlValue::Text("finished".into()),
            SqlValue::Int4(3),
            SqlValue::Int4(1),
        ]
    );
    assert_eq!(
        once(&loaded.url, "SELECT \"rule\" FROM \"jadpo_batch_problems\""),
        [vec![SqlValue::Text("outcome_unknown".into())]]
    );
}

/// A page that lists one member twice ends the run `failed` before any
/// member is sent anything: its place and its keys couldn't tell the two
/// apart.
#[test]
fn a_page_listing_one_member_twice_ends_the_run_failed() {
    let provider = FakeProvider::start();
    let Some(loaded) = load("twice", &provider) else {
        return;
    };
    Club::serve(&provider, vec![vec!["m-1", "m-2", "m-1"]]);
    let stand = Stand::new(&loaded);
    assert_eq!(
        stand.start(None),
        Ran::Failed("`clubs.members.list` listed one item twice on a page".to_string())
    );
    assert!(sent(&provider).is_empty());
    assert_eq!(stand.kept(), ended("failed", 0));
}
