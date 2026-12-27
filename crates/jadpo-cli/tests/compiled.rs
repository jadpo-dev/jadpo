//! Compiled code (roadmap chunks 8.1f to 8.1j; docs/compiler-runtime.md
//! §2.5, "Compiled code" and "Differential test"). Every project of the
//! specification corpus, the language pages' and the teaching examples',
//! written by `jadpo-codegen` as modules of one crate, one rustc
//! invocation, beside one harness built with cargo, and run beside the
//! interpreter: every test gives the same record both ways, a failed
//! assertion's values among them. Area 7's `todos` project, a route that
//! creates a todo and one that reads it back, is the first route. Its
//! route tests and teaching example 23's run inside workerd too, on each
//! one's compiled program built for wasm32, with the same records (chunk
//! 8.2e). The gate runs it as a group of its own, `compiled`, which CI
//! runs as a job of its own (chunk 8.1j).
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! live part.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use jadpo_cli::Output;
use jadpo_test::compiled::{Compared, Problem, differential_all};

use crate::support::cli::Jadpo;
use crate::syntax_examples as examples;

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    Jadpo::default().dated().without_run_time().run(cwd, args)
}

/// A project of the specification corpus with `files`, written into a
/// folder of its own, `folder`, with its migration and its API's record
/// when it is laid out as a project, as the page's checker writes them;
/// `None` when it doesn't check, so nothing runs it.
fn corpus_project(files: &[(String, String)], folder: &str) -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("write");
    }
    // A project with errors writes no migration, and is left out below.
    if files.iter().any(|(path, _)| path == "app.jadpo") {
        for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
            if jadpo(&root, args).code != 0 {
                return None;
            }
        }
    }
    let loaded = jadpo_db::load(&root);
    let blocked = jadpo_check::check(&loaded.db, loaded.project)
        .iter()
        .any(jadpo_check::blocks_running);
    (!blocked).then_some(root)
}

/// Copies the folder `from` into `to`, every file but what a run keeps
/// beside it (`.jadpo/`).
fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("folders");
    for entry in fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            if ![".jadpo", "node_modules"].contains(&entry.file_name().to_string_lossy().as_ref()) {
                copy_folder(&path, &target);
            }
        } else {
            fs::copy(&path, &target).expect("a copy");
        }
    }
}

/// The teaching example `name` (`examples/<name>/`), copied whole into a
/// folder of its own, `folder`, with its migrations, prompts, templates,
/// recordings and lock as committed, rather than its `.jadpo` files alone;
/// `None` when it doesn't check.
fn example_project(name: &str, folder: &str) -> Option<PathBuf> {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let _ = fs::remove_dir_all(&root);
    copy_folder(&examples.join(name), &root);
    let loaded = jadpo_db::load(&root);
    let blocked = jadpo_check::check(&loaded.db, loaded.project)
        .iter()
        .any(jadpo_check::blocks_running);
    (!blocked).then_some(root)
}

/// A route test of the golden todo's own, which the benchmark keeps none
/// of: a todo added, edited, read and listed, each through its route as
/// its owner, so the routes run inside the test Worker past their sign-in.
const GOLDEN_ROUTES: &str = r#"use todo/entities { User }
use todo/types { CreateTodo, ListTodos, PatchTodo }
use todo/fixtures { alice }

test "a todo is added, edited, read and listed over HTTP" {
    clock: "2026-01-15T12:00:00Z"
    var owner: User = alice()
    var added: Response = request {
        method: HttpMethod.post
        path: "/todos"
        input: CreateTodo {
            title: "Buy milk"
            due_at: "2026-02-01T00:00:00Z"
        }
        as: Principal.user(owner)
    }
    match added.output {
        none -> {
            assert added.status == 201
        }
        some(item) -> {
            var edited: Response = request {
                method: HttpMethod.patch
                path: "/todos/{todo_id}"
                params: {
                    todo_id: item.id
                }
                input: PatchTodo {
                    title: "Buy oat milk"
                    due_at: none
                }
                as: Principal.user(owner)
            }
            assert edited.status == 200
            var read: Response = request {
                method: HttpMethod.get
                path: "/todos/{todo_id}"
                params: {
                    todo_id: item.id
                }
                as: Principal.user(owner)
            }
            assert read.status == 200
        }
    }
    var listed: Response = request {
        method: HttpMethod.get
        path: "/todos"
        input: ListTodos {}
        as: Principal.user(owner)
    }
    assert listed.status == 200
    var theirs: Response = request {
        method: HttpMethod.get
        path: "/users/{user_id}/todos"
        params: {
            user_id: owner.id
        }
        as: Principal.user(owner)
    }
    assert theirs.status == 200
}
"#;

/// The golden todo (`benchmarks/golden-todo/`), its Jadpo project copied
/// whole into a folder of its own, `folder`, without its TypeScript twin
/// and with a route test ([`GOLDEN_ROUTES`]); `None` when it doesn't check.
fn golden_todo(folder: &str) -> Option<PathBuf> {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/golden-todo");
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let _ = fs::remove_dir_all(&root);
    copy_folder(&from, &root);
    for twin in ["typescript", "build"] {
        let _ = fs::remove_dir_all(root.join(twin));
    }
    fs::write(
        root.join("domains/todo/routes/todos.test.jadpo"),
        GOLDEN_ROUTES,
    )
    .expect("a test");
    let loaded = jadpo_db::load(&root);
    let blocked = jadpo_check::check(&loaded.db, loaded.project)
        .iter()
        .any(jadpo_check::blocks_running);
    (!blocked).then_some(root)
}

/// Where the harness for `project` is kept between runs: beside the
/// build's own folders, so a second run compiles only what changed.
fn harness_folder(project: &str) -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled")
        .join(project)
}

/// The corpus's projects whose names start with one of `prefixes` and that
/// check, each written into a folder of its own: their names and folders.
fn corpus_projects(prefixes: &[&str]) -> Vec<(String, PathBuf)> {
    let projects: Vec<(String, Vec<(String, String)>)> = examples::projects()
        .into_iter()
        .filter(|(name, _)| prefixes.iter().any(|prefix| name.starts_with(prefix)))
        .collect();
    // Written and migrated a few at a time.
    let next = AtomicUsize::new(0);
    let mut written: Vec<(usize, String, PathBuf)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some((name, files)) = projects.get(at) else {
                            break;
                        };
                        let folder = format!("compiled-corpus-{at}");
                        let written = match name.strip_prefix("examples ") {
                            Some(example) => example_project(example, &folder),
                            None => corpus_project(files, &folder),
                        };
                        if let Some(folder) = written {
                            done.push((at, name.clone(), folder));
                        }
                    }
                    done
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a worker"))
            .collect()
    });
    written.sort_by_key(|(at, _, _)| *at);
    written
        .into_iter()
        .map(|(_, name, folder)| (name, folder))
        .collect()
}

/// Every project in `projects` compiled into one crate of a harness kept
/// at `work` and compared: each one's name with what it compared, and the
/// names of those a developer's server can't migrate (an extension missing
/// or too old: skipped, saying so, but never under CI). Any other problem
/// fails the test, named by its project, a form the generator refused
/// among them (chunk 8.1i).
fn compared(projects: &[(String, PathBuf)], work: &str) -> (Vec<(String, Compared)>, Vec<String>) {
    let folders: Vec<PathBuf> = projects.iter().map(|(_, folder)| folder.clone()).collect();
    let results = differential_all(&folders, &harness_folder(work))
        .unwrap_or_else(|problem| panic!("{problem}"));
    let mut problems = Vec::new();
    let mut done = Vec::new();
    let mut skipped = Vec::new();
    for ((name, _), result) in projects.iter().zip(results) {
        match result {
            Ok(compared) => done.push((name.clone(), compared)),
            Err(Problem::Unserved(why)) => {
                jadpo_test::skip_for_version(format_args!("{name}: {why}"));
                skipped.push(name.clone());
            }
            Err(problem) => problems.push(format!("{name}: {problem}")),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
    (done, skipped)
}

/// A `return` inside an inline function, which the checker allows in a
/// `match` arm's block there: it leaves the function, as it does anywhere
/// else, rather than giving the item's value.
const RETURNS: &str = r#"type Count = Int {}

function picked(counts: List<Count>) -> List<Count> {
    return list.map(counts, count -> match count > 3 {
        true -> {
            return counts
        }
        false -> count
    })
}
"#;

/// Its tests, one failing so its assertion's values are compared too.
const RETURNS_TEST: &str = r#"test "a return inside an inline function leaves the function" {
    assert picked([1, 5]) == [1, 5]
    assert picked([1, 2]) == [1, 2]
}

test "a failed assertion shows its values" {
    assert picked([1, 2]) == [2, 1]
}
"#;

/// Work that only emits, writing no record (area 12, "Events"): a
/// schedule's action, a subscriber's and a route's, each emitting an
/// event and nothing else, in the store `events: { store: }` names, which
/// holds no entity. Its event reaches the outbox there compiled as
/// interpreted, and the subscriber's delivery runs.
pub(crate) const EMIT_ONLY: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n    }\n    events: {\n        store: main\n    }\n}\n",
    ),
    (
        "policy.jadpo",
        "use home\n\npolicy {\n    actions: {\n        home.call_now: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/home/events/chore_due.jadpo",
        "/// A chore came due.\ntype ChoreDue = Event {\n    chore: Text {\n        max_length: 40\n    }\n}\n",
    ),
    (
        "domains/home/events/reminder_sent.jadpo",
        "/// Someone was reminded of a chore.\ntype ReminderSent = Event {\n    chore: Text {\n        max_length: 40\n    }\n}\n",
    ),
    (
        "domains/home/types/round_called.jadpo",
        "/// What calling round answers.\ntype RoundCalled = Output {\n    called: Bool\n}\n",
    ),
    (
        "domains/home/actions/call_round.jadpo",
        "use home/events { ChoreDue }\n\n/// Says the sweeping is due, and writes nothing.\naction call_round() -> Unit {\n    emit ChoreDue {\n        chore: \"sweep\"\n    }\n}\n",
    ),
    (
        "domains/home/actions/remind.jadpo",
        "use home/events { ChoreDue, ReminderSent }\n\n/// Reminds someone of a chore, and writes nothing.\naction remind(event: ChoreDue) -> Unit {\n    emit ReminderSent {\n        chore: event.chore\n    }\n}\n",
    ),
    (
        "domains/home/actions/call_now.jadpo",
        "use home/events { ChoreDue }\nuse home/types { RoundCalled }\n\n/// Says the dusting is due, and writes nothing.\naction call_now() -> RoundCalled {\n    emit ChoreDue {\n        chore: \"dust\"\n    }\n    return RoundCalled {\n        called: true\n    }\n}\n",
    ),
    (
        "domains/home/schedules/round.jadpo",
        "use home/actions { call_round }\n\n/// Calls round every minute.\nschedule round {\n    every: 1m\n    run: call_round()\n}\n",
    ),
    (
        "domains/home/subscribers/reminders.jadpo",
        "use home/actions { remind }\nuse home/events { ChoreDue }\n\n/// Reminds whoever each chore is due for.\nsubscriber reminders {\n    on: ChoreDue\n    run: remind(event)\n}\n",
    ),
    (
        "domains/home/routes/rounds.jadpo",
        "use home/actions { call_now }\nuse home/types { RoundCalled }\n\n/// Calling round by hand.\nroutes Rounds {\n    prefix: /rounds\n\n    /// Calls round now.\n    POST / {\n        authentication: RouteAuthentication.none\n        output: RoundCalled\n        run: call_now()\n    }\n}\n",
    ),
    (
        "domains/home/schedules/round.test.jadpo",
        "use home/events { ChoreDue, ReminderSent }\n\ntest \"a round that writes nothing says the sweeping is due\" {\n    round.run()\n    assert emitted ChoreDue {\n        chore: \"sweep\"\n    }\n    assert emitted ReminderSent {\n        chore: \"sweep\"\n    }\n}\n",
    ),
    (
        "domains/home/routes/rounds.test.jadpo",
        "use home/events { ChoreDue, ReminderSent }\n\ntest \"a round called by hand says the dusting is due\" {\n    var response: Response = request {\n        method: HttpMethod.post\n        path: \"/rounds\"\n    }\n    assert response.code == none\n    assert emitted ChoreDue {\n        chore: \"dust\"\n    }\n    assert emitted ReminderSent {\n        chore: \"dust\"\n    }\n}\n",
    ),
];

/// [`EMIT_ONLY`]'s files, owned.
pub(crate) fn emit_only() -> Vec<(String, String)> {
    EMIT_ONLY
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

/// A package's action whose failure the calling action handles with an
/// outcome `match` after reading a plan, so its snapshot is open: the call
/// runs in a savepoint its failure returns to, compiled as interpreted
/// (chunk 8.4a), the failing and the succeeding call alike.
const PACKAGE_CAUGHT: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        pay: {
            package: AcmePay.v1
            domains: [billing]
            credential: config.pay_api_key
            environment: config.pay_environment
        }
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    pay_api_key: Text {
        secret: true
    }
    pay_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
"#,
    ),
    (
        "shared/providers/acme_pay/v1/package.jadpo",
        r#"/// Acme Pay's payments API.
package AcmePay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
"#,
    ),
    (
        "shared/providers/acme_pay/v1/provider.jadpo",
        r#"/// Acme Pay's payments API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-pay.example"
        sandbox: "https://sandbox.acme-pay.example"
    }
    credential: CredentialScheme.bearer
    error_code: "error.code"
}
"#,
    ),
    (
        "shared/providers/acme_pay/v1/types/pay_request.jadpo",
        "/// What each call takes.\npublic type PayRequest = Object {\n    reference: Reference {\n        personal: none\n    }\n}\n",
    ),
    (
        "shared/providers/acme_pay/v1/types/pay_reply.jadpo",
        "/// What each call gives.\npublic type PayReply = Object {\n    id: Reference\n}\n",
    ),
    (
        "shared/providers/acme_pay/v1/types/reference.jadpo",
        "/// Acme Pay's reference for a record.\npublic type Reference = Text {\n    max_length: 40\n}\n",
    ),
    (
        "shared/providers/acme_pay/v1/failures/declined_card.jadpo",
        "/// The card was declined.\npublic type DeclinedCard = Failure {\n    kind: FailureKind.rejected\n    message: \"The card was declined.\"\n}\n",
    ),
    (
        "shared/providers/acme_pay/v1/resources/cards.jadpo",
        r#"resource cards {
    attach: {
        method: HttpMethod.post
        path: "/v1/cards"
        input: PayRequest
        output: PayReply
        failures: [DeclinedCard]
        source: PackageSource.written
    }
}
"#,
    ),
    (
        "shared/providers/acme_pay/v1/actions/check_card.jadpo",
        r#"/// Checks the card on file for a reference.
public action check_card(input: PayRequest) fails DeclinedCard -> PayReply {
    return attempt cards.attach(input)
}
"#,
    ),
    (
        "domains/billing/types/reference.jadpo",
        // This domain's name is valid beside AcmePay.Reference. Both its
        // create and its post-provider update must retain their SQL plans.
        "type Reference = Text { max_length: 40 }\n",
    ),
    (
        "domains/billing/types/card_state.jadpo",
        "/// What the card on a plan did.\ntype CardState = Enum {\n    unchecked\n    accepted\n    declined\n}\n",
    ),
    (
        "domains/billing/entities/plan.jadpo",
        r#"use billing/types { CardState, Reference }
use shared/providers/acme_pay

entity Plan {
    id: Uuid
    tier: AcmePay.Reference
    own_tier: Reference
    card: CardState

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
"#,
    ),
    (
        "domains/billing/actions/add_plan.jadpo",
        r#"use billing/entities { Plan }
use billing/types { CardState, Reference }
use shared/providers/acme_pay

/// Adds a plan whose card isn't checked yet.
action add_plan(tier: AcmePay.Reference) -> Plan {
    return Plan.create {
        set: {
            tier: tier
            own_tier: Reference(tier)
            card: CardState.unchecked
        }
    }
}
"#,
    ),
    (
        "domains/billing/actions/check_plan.jadpo",
        r#"use app { pay }
use billing/entities { Plan, PlanNotFound }
use billing/types { CardState }
use shared/providers/acme_pay

/// Checks a plan's card, keeping whether it went through: a declined card
/// is handled here, not passed on.
action check_plan(plan_id: Plan.id) fails PlanNotFound -> Plan {
    var plan: Plan = attempt Plan.get(plan_id)
    var state: CardState = match pay.check_card(
        AcmePay.PayRequest {
            reference: plan.tier
        }
    ) {
        success -> CardState.accepted
        AcmePay.DeclinedCard -> CardState.declined
    }
    return Plan.update(plan) {
        set: {
            card: state
        }
    }
}
"#,
    ),
    (
        "domains/billing/actions/check_plan.test.jadpo",
        r#"use app { pay }
use billing/entities { Plan }
use billing/types { CardState }
use billing/actions { add_plan }

test "a declined card is kept on the plan" {
    fakes: {
        pay.cards.attach: [declined_card]
    }
    var plan: Plan = add_plan("gold")
    var checked: Plan = attempt check_plan(plan.id)
    assert checked.card == CardState.declined
    assert checked.own_tier == "gold"
}

test "an accepted card is kept on the plan" {
    var plan: Plan = add_plan("gold")
    var checked: Plan = attempt check_plan(plan.id)
    assert checked.card == CardState.accepted
    assert checked.own_tier == "gold"
}
"#,
    ),
];

/// The action that keeps a price sheet in `store` as `file_type`, named
/// `name` (chunk B1).
fn keeping(name: &str, store: &str, file_type: &str) -> String {
    format!(
        "use app {{ {store} }}\nuse bakery/entities {{ PriceSheet }}\nuse bakery/types {{ SheetText, SupplierName }}\nuse bakery/failures {{ SheetNotKept }}\n\n/// Keeps a price sheet in `{store}` as `FileType.{file_type}`.\naction {name}(supplier: SupplierName, sheet_text: SheetText) fails SheetNotKept -> PriceSheet {{\n    var sheet: File = attempt {store}.put(encoding.to_utf8(sheet_text), FileType.{file_type}) {{\n        storage_full: SheetNotKept\n    }}\n    return PriceSheet.create {{\n        set: {{\n            supplier: supplier\n            sheet: sheet\n        }}\n    }}\n}}\n"
    )
}

/// A `File` held to its field (area 16, "What a write checks"; chunk
/// B1): a sheet that fits is kept, and one larger than `max_size:`, one
/// of a type `types:` doesn't list and one in another store are each the
/// `file_refused` fault at the write, its site compared both ways.
pub(crate) fn file_held() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = [
        (
            "app.jadpo",
            "application {\n    connections: {\n        sheets: {\n            driver: Driver.disk\n            path: \"/var/lib/bakery/sheets\"\n        }\n        notes: {\n            driver: Driver.disk\n            path: \"/var/lib/bakery/notes\"\n        }\n    }\n}\n",
        ),
        (
            "domains/bakery/types/sheet_text.jadpo",
            "/// A price sheet as a supplier sends it.\ntype SheetText = Text {\n    min_length: 1\n    max_length: 100000\n}\n",
        ),
        (
            "domains/bakery/types/supplier_name.jadpo",
            "/// Who sent a price sheet.\ntype SupplierName = Text {\n    min_length: 1\n    max_length: 80\n}\n",
        ),
        (
            "domains/bakery/failures/sheet_not_kept.jadpo",
            "/// The store had no room for a sheet.\ntype SheetNotKept = Failure {\n    kind: FailureKind.unavailable\n    message: \"There was no room to keep the sheet.\"\n}\n",
        ),
        (
            "domains/bakery/entities/price_sheet.jadpo",
            "use bakery/types { SupplierName }\n\n/// A supplier's price sheet, kept as it was sent.\nentity PriceSheet {\n    id: Uuid\n    supplier: SupplierName\n    sheet: File {\n        store: sheets\n        max_size: 20b\n        types: [FileType.csv]\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n    }\n}\n",
        ),
        (
            "domains/bakery/actions/keep_prices.test.jadpo",
            r#"use bakery/entities { PriceSheet }
use bakery/actions { keep_as_pdf, keep_in_notes }

test "a sheet that fits its field is kept" {
    var kept: PriceSheet = attempt keep_prices("Millers", "flour,1.20")
    assert kept.supplier == "Millers"
}

test "a sheet larger than its field holds isn't kept" {
    var kept: PriceSheet = attempt keep_prices("Millers", "flour,1.20\nrye,2.40\nspelt,3.10\n")
    assert kept.supplier == "Millers"
}

test "a sheet of a type its field doesn't take isn't kept" {
    var kept: PriceSheet = attempt keep_as_pdf("Millers", "flour,1.20")
    assert kept.supplier == "Millers"
}

test "a sheet in another store isn't kept" {
    var kept: PriceSheet = attempt keep_in_notes("Millers", "flour,1.20")
    assert kept.supplier == "Millers"
}
"#,
        ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_string(), text.to_string()))
    .collect();
    for (name, store, file_type) in [
        ("keep_prices", "sheets", "csv"),
        ("keep_as_pdf", "sheets", "pdf"),
        ("keep_in_notes", "notes", "csv"),
    ] {
        files.push((
            format!("domains/bakery/actions/{name}.jadpo"),
            keeping(name, store, file_type),
        ));
    }
    files
}

/// A recursion to the limits (area 3, "Recursion"; chunk 8.4a): a
/// thousand frames, and four hundred inline functions running at once,
/// each a level through `list.map`; one level more is the
/// `recursion_limit` fault, its site and stack compared both ways.
const RECURSION: &str = r#"type Depth = Int {}

/// One frame a level.
function down(depth: Depth) -> Depth {
    if (depth == 0) {
        return 0
    }
    return Depth(down(Depth(depth - 1)) + 1)
}

/// One frame a level, each through an inline function.
function down_mapped(depth: Depth) -> Depth {
    if (depth == 0) {
        return 0
    }
    return Depth(list.sum(list.map([depth], level -> down_mapped(Depth(level - 1)))) + 1)
}
"#;

/// Its tests, the test's own frame the first of the thousand.
const RECURSION_TEST: &str = r#"test "a thousand frames are the most a recursion takes" {
    assert down(998) == 998
}

test "a frame more is the recursion limit" {
    assert down(999) == 999
}

test "four hundred inline functions are the most running at once" {
    assert down_mapped(400) == 400
}

test "one more is the recursion limit" {
    assert down_mapped(401) == 401
}
"#;

/// Area 19's export (`docs/language/19-standard-library.md csv-export`)
/// with what a test of it needs: a loaf added, a price list started, and
/// a test that starts the export. The differential run runs each batch a
/// test started to its end (chunk 8.1h), so each loaf's row is worked out
/// by compiled code and its file and `finished:` compared.
const EXPORT: &[(&str, &str)] = &[
    (
        "domains/bakery/actions/add_loaf.jadpo",
        r#"use bakery/entities { Loaf }
use bakery/types { LoafCode, LoafPrice }

/// Adds a loaf to the bakery's list.
action add_loaf(code: LoafCode, price: LoafPrice) -> Loaf {
    return Loaf.create {
        set: {
            code: code
            price: price
        }
    }
}
"#,
    ),
    (
        "domains/bakery/actions/new_price_list.jadpo",
        r#"use bakery/entities { PriceList }

/// Starts a price list, not written yet.
action new_price_list() -> PriceList {
    return PriceList.create {
        set: {
            list_file: none
            list_run: none
            loaves_listed: none
        }
    }
}
"#,
    ),
    (
        "domains/bakery/actions/list_prices.test.jadpo",
        r#"use bakery/entities { Loaf, PriceList }
use bakery/actions { add_loaf, new_price_list }

test "a price list's export starts" {
    var rye: Loaf = add_loaf("rye", 3.50)
    var spelt: Loaf = add_loaf("spelt", 4.20)
    var sour: Loaf = add_loaf("=sour", 5.00)
    var price_list: PriceList = new_price_list()
    var listed: PriceList = attempt list_prices(price_list.id)
    assert list.count([rye.id, spelt.id, sour.id]) == 3
    assert listed.list_run != none
}
"#,
    ),
];

/// Each kind of choice the path numbers count (chunk 9.3): an `if` chain,
/// a `match` on a value and on a call's outcome, an `and` whose right side
/// chooses, a loop's turns left through a `return`, an inline function's
/// runs, and a body with more ways than a number holds, cut into segments;
/// each run both ways with the same paths.
const PATHS: &str = r#"type Count = Int {}

type Shade = Enum {
    red
    green
    blue
}

type Refused = Failure {
    kind: FailureKind.rejected
}

/// Refuses a large count.
function checked(count: Count) fails Refused -> Count {
    if (count > 50) {
        reject Refused
    }
    return count
}

/// Each kind of choice.
function chosen(count: Count, shade: Shade) -> Count {
    var mut out: Count = 0
    if (count > 10) {
        out = 1
    } else if (count > 5 and match shade {
        Shade.red -> true
        Shade.green -> count > 7
        Shade.blue -> false
    }) {
        out = 2
    }
    for step in [1, 2, 3, count] {
        if (step > 20) {
            return Count(out + step)
        }
        out = Count(out + step)
    }
    var safe: Count = match checked(count) {
        success(value) -> value
        Refused -> 0
    }
    return Count(list.sum(list.map([out, safe], each -> match each > 4 {
        true -> each
        false -> Count(0)
    })))
}
"#;

/// The project's own file: [`PATHS`], and a body with more ways than a
/// number holds, seventy conditions one after another.
fn paths_main() -> String {
    let checks: String = (0..70)
        .map(|n| format!("    if (count == {n}) {{\n        out = Count(out + {n})\n    }}\n"))
        .collect();
    format!(
        "{PATHS}\n/// More ways than a number holds.\nfunction many(count: Count) -> Count {{\n    var mut out: Count = 0\n{checks}    return out\n}}\n"
    )
}

/// Its tests: each way through `chosen`, and the body cut into segments.
const PATHS_TEST: &str = r#"test "every way through each choice" {
    assert chosen(12, Shade.red) == 31
    assert chosen(6, Shade.red) == 20
    assert chosen(6, Shade.green) == 18
    assert chosen(8, Shade.green) == 24
    assert chosen(3, Shade.red) == 9
    assert chosen(30, Shade.blue) == 37
    assert chosen(60, Shade.blue) == 67
}

test "a body cut into segments" {
    assert many(3) == 3
    assert many(69) == 69
}
"#;

/// The projects chunk 8.4a compares: a package's action caught, and a
/// recursion to the limits; with a `File` held to its field (chunk B1),
/// a person's erasure (chunk P3, `crate::erasure`), a file's bytes
/// deleted once no record holds them, the bytes each store keeps among
/// the records (chunk B3, `crate::file_deletes`), and held from two
/// databases (chunk B14), and held inside a structured value, a file downloaded and exported (chunks B4 and
/// B14, `crate::file_downloads`), a file uploaded (chunk B5,
/// `crate::file_uploads`), files sent as attachments and to a provider
/// (chunk B14, `crate::file_sends`), any of the app's objects sent to a
/// provider (`crate::any_object`), the audit trail (chunk B11,
/// `crate::audit`) and what it keeps (chunk B16, `crate::audit_kept`), a principal's subject kept in several columns and
/// as JSON (chunk N1b, `crate::token_subjects`), and tokens narrowed to
/// their scopes (chunk N2, `crate::scopes`).
fn parity_projects() -> Vec<(String, PathBuf)> {
    let caught: Vec<(String, String)> = PACKAGE_CAUGHT
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    let recursion = [
        ("main.jadpo".to_string(), RECURSION.to_string()),
        ("main.test.jadpo".to_string(), RECURSION_TEST.to_string()),
    ];
    vec![
        (
            "a package's action caught".into(),
            corpus_project(&caught, "compiled-package-caught").expect("it checks"),
        ),
        (
            "a recursion to the limits".into(),
            corpus_project(&recursion, "compiled-recursion").expect("it checks"),
        ),
        (
            "work that only emits".into(),
            corpus_project(&emit_only(), "compiled-emit-only").expect("it checks"),
        ),
        (
            "data builders without policy".into(),
            corpus_project(&crate::policy::builders(), "compiled-builders").expect("it checks"),
        ),
        (
            "a file held to its field".into(),
            corpus_project(&file_held(), "compiled-file-held").expect("it checks"),
        ),
        (
            "bulk mail".into(),
            corpus_project(&crate::bulk_mail::files(), "compiled-bulk-mail").expect("it checks"),
        ),
        (
            "documents rendered to HTML".into(),
            corpus_project(&crate::documents::files(), "compiled-documents").expect("it checks"),
        ),
        (
            "documents as PDFs".into(),
            corpus_project(&crate::documents_pdf::files(), "compiled-documents-pdf")
                .expect("it checks"),
        ),
        (
            "an erasure".into(),
            corpus_project(&crate::erasure::files(), "compiled-erasure").expect("it checks"),
        ),
        (
            "data requests".into(),
            corpus_project(
                &crate::privacy_requests::files(),
                "compiled-privacy-requests",
            )
            .expect("it checks"),
        ),
        (
            "data requests with the application's own emails and sending".into(),
            corpus_project(
                &crate::privacy_requests::own_mail_files(),
                "compiled-privacy-own-mail",
            )
            .expect("it checks"),
        ),
        (
            "data requests with no mail connection".into(),
            corpus_project(
                &crate::privacy_requests::no_mail_files(),
                "compiled-privacy-no-mail",
            )
            .expect("it checks"),
        ),
        (
            "a data request a provider holds up".into(),
            corpus_project(
                &crate::privacy_requests::provider_files(),
                "compiled-privacy-provider",
            )
            .expect("it checks"),
        ),
        (
            "what jadpo why reads: a record concealed, one hidden, a cache and a subscriber".into(),
            corpus_project(&crate::why::files(), "compiled-why").expect("it checks"),
        ),
        (
            "a refused grant through a route, as jadpo call answers it".into(),
            corpus_project(&crate::call::files(), "compiled-call").expect("it checks"),
        ),
        (
            "a captured test replaying a request jadpo dev kept".into(),
            corpus_project(&crate::captured_tests::files(), "compiled-captured-test")
                .expect("it checks"),
        ),
        (
            "a kept record".into(),
            corpus_project(&crate::erasure::kept_files(), "compiled-kept-record")
                .expect("it checks"),
        ),
        (
            "an erasure across stores".into(),
            corpus_project(&crate::erasure_stores::files(), "compiled-erasure-stores")
                .expect("it checks"),
        ),
        (
            "an erasure at providers".into(),
            corpus_project(
                &crate::erasure_providers::files(),
                "compiled-erasure-providers",
            )
            .expect("it checks"),
        ),
        (
            "an erasure logged in a store of files".into(),
            corpus_project(
                &crate::erasure_stores::files_with_log("scans"),
                "compiled-erasure-log-in-files",
            )
            .expect("it checks"),
        ),
        (
            "a model asked through Gemini's package".into(),
            corpus_project(&crate::ai_packages::gemini_files(), "compiled-gemini")
                .expect("it checks"),
        ),
        (
            "a search in an engine".into(),
            corpus_project(&crate::search_engines::files(), "compiled-search-engines")
                .expect("it checks"),
        ),
        (
            "ai calls kept".into(),
            corpus_project(&crate::kept_ai_calls::files(), "compiled-kept-ai-calls")
                .expect("it checks"),
        ),
        (
            "a person's export".into(),
            corpus_project(
                &crate::personal_data_export::files(),
                "compiled-personal-data-export",
            )
            .expect("it checks"),
        ),
        (
            "an event published outward".into(),
            corpus_project(&crate::publishing::files(), "compiled-publishing").expect("it checks"),
        ),
        (
            "bot checks".into(),
            corpus_project(&crate::bot_checks::files(), "compiled-bot-checks").expect("it checks"),
        ),
        (
            "an event published to a Cloudflare queue".into(),
            corpus_project(
                &crate::publishing::queue_files(),
                "compiled-queue-publishing",
            )
            .expect("it checks"),
        ),
        (
            "an event published through a package".into(),
            corpus_project(
                &crate::publishing_packages::files(),
                "compiled-package-publishing",
            )
            .expect("it checks"),
        ),
        (
            "addresses customers register".into(),
            corpus_project(
                &crate::outgoing_webhooks::files(),
                "compiled-outgoing-webhooks",
            )
            .expect("it checks"),
        ),
        (
            "a Matter command held to its record".into(),
            corpus_project(
                &crate::matter_commands::records_files(),
                "compiled-matter-records",
            )
            .expect("it checks"),
        ),
        (
            "a file's bytes deleted".into(),
            corpus_project(&crate::file_deletes::files(), "compiled-file-deletes")
                .expect("it checks"),
        ),
        (
            "a file held from two databases".into(),
            corpus_project(
                &crate::file_deletes::two_database_files(),
                "compiled-file-two-databases",
            )
            .expect("it checks"),
        ),
        (
            "a file held inside a structured value".into(),
            corpus_project(&crate::file_deletes::nested_files(), "compiled-file-nested")
                .expect("it checks"),
        ),
        (
            "a file a structured value holds in a second database".into(),
            corpus_project(
                &crate::file_deletes::nested_two_database_files(),
                "compiled-file-nested-two-databases",
            )
            .expect("it checks"),
        ),
        (
            "files sent elsewhere".into(),
            corpus_project(&crate::file_sends::files(), "compiled-file-sends").expect("it checks"),
        ),
        (
            "any of the app's objects sent to a provider".into(),
            corpus_project(&crate::any_object::files(), "compiled-any-object").expect("it checks"),
        ),
        (
            "a file downloaded".into(),
            corpus_project(
                &crate::file_downloads::files("/var/lib/bakery/sheets"),
                "compiled-file-downloads",
            )
            .expect("it checks"),
        ),
        (
            "a file uploaded".into(),
            corpus_project(
                &crate::file_uploads::files("/var/lib/bakery/sheets"),
                "compiled-file-uploads",
            )
            .expect("it checks"),
        ),
        (
            "an audit trail".into(),
            corpus_project(&crate::audit::files(), "compiled-audit").expect("it checks"),
        ),
        (
            "what an audit trail keeps".into(),
            corpus_project(&crate::audit_kept::files(), "compiled-audit-kept").expect("it checks"),
        ),
        (
            "a subject kept in several columns".into(),
            corpus_project(
                &crate::token_subjects::several_columns(),
                "compiled-subject-columns",
            )
            .expect("it checks"),
        ),
        (
            "a subject kept as JSON".into(),
            corpus_project(
                &crate::token_subjects::kept_as_json(),
                "compiled-subject-json",
            )
            .expect("it checks"),
        ),
        (
            "tokens narrowed to their scopes".into(),
            corpus_project(&crate::scopes::notebook(), "compiled-scopes").expect("it checks"),
        ),
        (
            "a person looked up by email".into(),
            corpus_project(&crate::lookup_by_email::files(), "compiled-lookup-by-email")
                .expect("it checks"),
        ),
        (
            "a company joined by an invitation".into(),
            corpus_project(&crate::invitations::files(), "compiled-invitations")
                .expect("it checks"),
        ),
        (
            "a member who left signs in again".into(),
            corpus_project(
                &crate::signing_out_on_delete::files(),
                "compiled-signing-out",
            )
            .expect("it checks"),
        ),
        (
            "marked fields in logs".into(),
            corpus_project(&crate::marked_logs::files(), "compiled-marked-logs")
                .expect("it checks"),
        ),
        (
            "a GET running actions".into(),
            corpus_project(&crate::read_only_get::files(), "compiled-read-only-get")
                .expect("it checks"),
        ),
        (
            "a route sending raw bytes".into(),
            corpus_project(&crate::sends::files(), "compiled-sends").expect("it checks"),
        ),
        (
            "a signed-off password sent to a provider".into(),
            corpus_project(
                &crate::secret_boundaries::files(),
                "compiled-password-signed-off",
            )
            .expect("it checks"),
        ),
        (
            "runs kept in several stores".into(),
            corpus_project(&crate::batch_stores::files(), "compiled-batch-stores")
                .expect("it checks"),
        ),
        (
            "the system writing a server-only field".into(),
            corpus_project(&crate::server_only_writes::files(), "compiled-server-only")
                .expect("it checks"),
        ),
    ]
}

/// The fuzzed bodies the run asks for (chunk 9.3): `JADPO_FUZZ_BODIES` from
/// `JADPO_FUZZ_SEED`, `tools/verify.py --fuzz`'s, or the gate's bounded
/// run; each project written into a folder of its own, and each one
/// checking, since a body the generator made that doesn't check is the
/// generator's mistake.
fn fuzzed_projects() -> Vec<(String, PathBuf)> {
    let (seed, bodies) = jadpo_test::fuzz::asked();
    jadpo_test::fuzz::made(seed, bodies)
        .into_iter()
        .enumerate()
        .map(|(n, (name, files))| {
            let folder = corpus_project(&files, &format!("compiled-fuzzed-{n}"))
                .unwrap_or_else(|| panic!("{name} checks"));
            (name, folder)
        })
        .collect()
}

/// The export project, written into a folder of its own.
fn export_project() -> PathBuf {
    let mut files = examples::projects()
        .into_iter()
        .find(|(name, _)| name == "docs/language/19-standard-library.md csv-export")
        .map(|(_, files)| files)
        .expect("area 19's export");
    files.extend(
        EXPORT
            .iter()
            .map(|(path, text)| (path.to_string(), text.to_string())),
    );
    corpus_project(&files, "compiled-export").expect("it checks")
}

/// A route test of area 7's todos that fails after its action wrote and
/// its query read, so its compiled run's trace has both (chunk E5): added
/// to the routes' own test file, whose `use` lines it reads.
const KEPT_TRACE_TEST: &str = r#"
test "a todo read back is not found" {
    var basil: TodoView = create_todo(
        CreateTodo {
            title: "Water the basil"
        }
    )
    var response: Response = request {
        method: HttpMethod.get
        path: "/todos/{todo_id}"
        params: {
            todo_id: basil.id
        }
    }
    assert response.status == 404
}
"#;

/// Area 7's todos with [`KEPT_TRACE_TEST`] among its own route tests,
/// written into a folder of its own, `folder`.
fn kept_trace_project(folder: &str) -> PathBuf {
    let mut files = examples::projects()
        .into_iter()
        .find(|(name, _)| name == "docs/language/07-http.md todos")
        .map(|(_, files)| files)
        .expect("area 7's todos");
    let (_, tests) = files
        .iter_mut()
        .find(|(path, _)| path == "domains/planning/routes/todos.test.jadpo")
        .expect("its route tests");
    tests.push_str(KEPT_TRACE_TEST);
    corpus_project(&files, folder).expect("it checks")
}

/// The trace the differential run kept in the project at `folder` for
/// [`KEPT_TRACE_TEST`] run `ran` (`compiled` or `workerd`), as `jadpo
/// trace` shows it (area 13, "Keeping a failed test's database:
/// `--keep-failed`"; chunk E5).
fn kept_trace_shown(folder: &Path, ran: &str) -> String {
    let kept: Vec<serde_json::Value> = fs::read_dir(folder.join("build/test/traces"))
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| fs::read_to_string(entry.path()).ok())
                .filter_map(|text| serde_json::from_str(&text).ok())
                .collect()
        })
        .unwrap_or_default();
    let document = kept
        .iter()
        .find(|document| {
            document["test"]["name"] == "a todo read back is not found"
                && document["test"]["ran"] == ran
        })
        .unwrap_or_else(|| panic!("no {ran} trace kept: {kept:?}"));
    let id = document["traceId"].as_str().expect("its id");
    let shown = jadpo(folder, &["trace", id]);
    assert_eq!(shown.code, 0, "{}{}", shown.stdout, shown.stderr);
    let shown = shown.stdout;
    assert!(
        shown.starts_with("test \"a todo read back is not found\""),
        "{shown}"
    );
    assert!(
        shown.contains("  test      domains/planning/routes/todos.test.jadpo:"),
        "{shown}"
    );
    assert!(shown.contains("create_todo"), "{shown}");
    assert!(shown.contains("Todo.create"), "{shown}");
    assert!(shown.contains("TodoView.get"), "{shown}");
    shown
}

/// Every project of the specification corpus, the pages' and the
/// teaching examples', built as modules of one crate (chunk 8.1j) and
/// compared (chunks 8.1f to 8.1i): every one compiles (since chunk 8.1i,
/// translations, provider operations with their fakes and a package's
/// actions, a store's files, prompts, `ai.*` with the `ai` fake and email
/// templates among them), gives the same records both ways, and every
/// teaching example's tests pass. Area 7's first routes pass as they did,
/// and named projects of each area pass compiled.
#[test]
fn the_corpus_passes_compiled_with_the_interpreters_records() {
    if !jadpo_test::live() {
        return;
    }
    let mut projects = corpus_projects(&["docs/language/", "docs/errors/", "examples "]);
    let returns = [
        ("main.jadpo".to_string(), RETURNS.to_string()),
        ("main.test.jadpo".to_string(), RETURNS_TEST.to_string()),
    ];
    projects.push((
        "a return inside an inline function".into(),
        corpus_project(&returns, "compiled-returns").expect("it checks"),
    ));
    let export = export_project();
    projects.push(("an export run to its end".into(), export.clone()));
    projects.extend(parity_projects());
    let paths = [
        ("main.jadpo".to_string(), paths_main()),
        ("main.test.jadpo".to_string(), PATHS_TEST.to_string()),
    ];
    projects.push((
        "each kind of choice's paths".into(),
        corpus_project(&paths, "compiled-paths").expect("it checks"),
    ));
    // A `Jwk` kept without `key_ops`, as a row from before encoding 2
    // reads after its migration (chunk A3; `jwk_upgrade`), kept and read
    // back: the fixture's sources, migrated afresh.
    let key_ops: Vec<(String, String)> = crate::jwk_upgrade::files(&crate::jwk_upgrade::fixture())
        .into_iter()
        .filter(|(path, _)| !path.starts_with("database/"))
        .collect();
    projects.push((
        "a key kept without key_ops".into(),
        corpus_project(&key_ops, "compiled-jwk-key-ops").expect("it checks"),
    ));
    // A route test that fails, whose compiled run keeps its trace (chunk
    // E5).
    let kept_trace = kept_trace_project("compiled-kept-trace");
    projects.push(("a failed test's kept trace".into(), kept_trace.clone()));
    let fuzzed = fuzzed_projects();
    projects.extend(fuzzed.iter().cloned());
    let (done, skipped) = compared(&projects, "corpus");
    // Sessions, tokens and keys, a test's passkeys, callers made from
    // their records, a test's clock, a batch started, read and run to its
    // end with a schedule run by hand (chunk 8.1h); translations, provider
    // operations with a test's fakes and their failures mapped by code, a
    // package's action, a store's put and read, `ai.*` with the `ai` fake
    // and `.requests`, email templates and prompts (chunk 8.1i); records a
    // data builder makes and `assert emitted` (chunk W1): each passing
    // compiled.
    for name in [
        "docs/language/08-identity.md sign-in",
        "docs/language/08-identity.md tokens-and-keys",
        "docs/language/08-identity.md passkeys",
        "docs/language/08-identity.md confirmation",
        "docs/language/08-identity.md first-token",
        "docs/language/08-identity.md google-staff",
        "docs/language/09-policy.md policy-end-to-end",
        "docs/language/09-policy.md tenant-references",
        "docs/language/09-policy.md listed-query",
        // An agent who may change a ticket but not delete one can't bring
        // one back from the bin, compiled as interpreted (chunk 10.7a).
        "docs/language/09-policy.md restore-by-role",
        "docs/language/10-configuration-and-time.md deliveries",
        "docs/language/13-testing.md events-in-tests",
        "docs/language/13-testing.md lending",
        "docs/language/10-configuration-and-time.md translation-messages",
        "docs/language/12-jobs-and-events.md several-steps",
        "docs/language/12-jobs-and-events.md batches-provider-list",
        "docs/language/13-testing.md fakes-in-tests",
        "docs/language/13-testing.md overdue-reminders",
        "docs/language/15-personal-data.md erasure",
        "docs/language/15-personal-data.md kept-record",
        "docs/language/15-personal-data.md other-stores",
        "docs/language/16-built-in-services.md audit-people",
        // A flag decided by tenant read for an invoice's company, in a
        // route and in a subscriber with no caller (chunk B17).
        "docs/language/16-built-in-services.md feature-flags-tenant",
        // An invoice rendered to HTML in its layout, its values escaped
        // and its `Html` sanitised (chunk C6).
        "docs/language/16-built-in-services.md documents-invoice",
        "documents rendered to HTML",
        // An invoice rendered to a PDF by a subscriber through a package's
        // fake and kept with `put` (chunk C6b).
        "docs/language/16-built-in-services.md documents-pdf",
        "documents as PDFs",
        "docs/language/21-ai.md ai-embed",
        "a key kept without key_ops",
        "an erasure",
        "a kept record",
        "an erasure across stores",
        "an erasure logged in a store of files",
        "a person's export",
        "ai calls kept",
        // Each way a command reaches a record's endpoint refused to whoever
        // may not update the record.
        "a Matter command held to its record",
        "a file's bytes deleted",
        "an audit trail",
        "what an audit trail keeps",
        "a subject kept in several columns",
        "a subject kept as JSON",
        "tokens narrowed to their scopes",
        "a person looked up by email",
        "a member who left signs in again",
        "marked fields in logs",
        "examples 11-cake-shop",
        "examples 12-recipe-book",
        "examples 15-parcel-tracker",
        "examples 22-plant-helpline",
        "examples 24-seed-library",
        "examples 25-allotment-rents",
        "examples 26-delivery-desk",
        "examples 27-guest-house",
        "examples 28-lost-property",
    ] {
        if skipped.iter().any(|skipped| skipped == name) {
            continue;
        }
        let compared = done
            .iter()
            .find(|(done, _)| done == name)
            .map(|(_, compared)| *compared);
        assert!(
            compared
                .is_some_and(|compared| compared.tests > 0 && compared.passed == compared.tests),
            "{name}: {compared:?}"
        );
    }
    // Every teaching example's tests pass, both ways.
    let failing: Vec<&(String, Compared)> = done
        .iter()
        .filter(|(name, compared)| {
            name.starts_with("examples ") && compared.passed != compared.tests
        })
        .collect();
    assert!(failing.is_empty(), "{failing:?}");
    let pages = done
        .iter()
        .filter(|(name, _)| name.starts_with("docs/language/"))
        .count();
    assert!(pages > 200, "{done:?}");
    // Tests compared and passed, by project.
    let counted = |project: &str| {
        done.iter()
            .find(|(name, _)| name == project)
            .map(|(_, compared)| (compared.tests, compared.passed))
    };
    // Its three route tests and the five generated for its routes (area
    // 13, "Tests generated for each route").
    assert_eq!(counted("docs/language/07-http.md todos"), Some((8, 8)));
    // Bulk mail (chunk L2e): sent through its own connection, a reader's
    // unsubscribe posted and honoured as the next issue is sent, and a link
    // the app didn't sign refused, compiled as interpreted.
    let bulk = counted("bulk mail");
    assert!(
        bulk.is_some_and(|(tests, passed)| tests >= 3 && tests == passed),
        "{bulk:?}"
    );
    assert_eq!(counted("a return inside an inline function"), Some((2, 1)));
    assert_eq!(counted("an export run to its end"), Some((1, 1)));
    assert_eq!(counted("a package's action caught"), Some((2, 2)));
    assert_eq!(counted("a recursion to the limits"), Some((4, 2)));
    // A schedule's, a subscriber's and a route's action that only emit,
    // in a store that holds no entity, their events kept and delivered.
    assert_eq!(counted("work that only emits"), Some((4, 4)));
    // A data builder in a test runs without policy, on an entity whose
    // `create:` grants no one, and a route after it with policy (chunk
    // 10.4d).
    assert_eq!(counted("data builders without policy"), Some((6, 6)));
    // A sheet that fits is kept; each setting broken is a fault (chunk
    // B1).
    assert_eq!(counted("a file held to its field"), Some((4, 1)));
    // Each way a file's bytes go, and bytes kept while a record holds
    // them, the bytes left compared too (chunk B3).
    assert_eq!(counted("a file's bytes deleted"), Some((6, 6)));
    // Bytes held from two databases, a file's attachments and bytes sent
    // to a provider, each passing both ways (chunk B14).
    assert_eq!(counted("a file held from two databases"), Some((2, 2)));
    // A file held only inside a structured value, in one database and in
    // a second with no `File` field of its own.
    assert_eq!(
        counted("a file held inside a structured value"),
        Some((3, 3))
    );
    assert_eq!(
        counted("a file a structured value holds in a second database"),
        Some((1, 1))
    );
    assert_eq!(counted("files sent elsewhere"), Some((3, 3)));
    // A run in either of two stores found by its status, a page above
    // 1,000 items split, and a cancel kept beside the events stopping a
    // run over a provider's list kept in the other store (chunk J2).
    assert_eq!(counted("runs kept in several stores"), Some((2, 2)));
    assert_eq!(counted("each kind of choice's paths"), Some((2, 2)));
    // Area 7's tests and the one that fails, whose natively compiled run
    // kept its trace for `jadpo trace` (chunk E5).
    assert_eq!(counted("a failed test's kept trace"), Some((9, 8)));
    let shown = kept_trace_shown(&kept_trace, "compiled");
    assert!(shown.contains("  ran       natively compiled"), "{shown}");
    // A fixture file read, and a store told to fail a read and a write
    // (area 13, "Files").
    assert_eq!(
        counted("docs/language/13-testing.md fixture-files"),
        Some((3, 3))
    );
    // Every fuzzed body's tests compared (chunk 9.3).
    for (name, _) in &fuzzed {
        assert!(
            counted(name).is_some_and(|(tests, _)| tests > 0),
            "{name}: {:?}",
            counted(name)
        );
    }
    // Every route's typed entry read requests and wrote values as the
    // codec walk does (chunk 8.1p): the first route's among them.
    let todos = done
        .iter()
        .find(|(name, _)| name == "docs/language/07-http.md todos")
        .map(|(_, compared)| compared.requests);
    assert!(todos.is_some_and(|requests| requests > 50), "{todos:?}");
    exported_to_its_end(&export);
    let tests: usize = done.iter().map(|(_, compared)| compared.tests).sum();
    assert!(tests > 500, "{done:?}");
    let requests: usize = done.iter().map(|(_, compared)| compared.requests).sum();
    println!(
        "compared {} projects, {tests} tests, {requests} requests read and values written by typed entries; skipped for the server's extensions: {}",
        done.len(),
        skipped.len()
    );
    // The teaching examples on their own: how many pass both ways.
    let examples: Vec<&Compared> = done
        .iter()
        .filter(|(name, _)| name.starts_with("examples "))
        .map(|(_, compared)| compared)
        .collect();
    println!(
        "teaching examples: {} compared, {} with every test passing both ways ({} tests)",
        examples.len(),
        examples
            .iter()
            .filter(|compared| compared.passed == compared.tests)
            .count(),
        examples
            .iter()
            .map(|compared| compared.tests)
            .sum::<usize>(),
    );
    for name in &skipped {
        println!("  skipped: {name}");
    }
}

/// What each of area 7's route tests did is in its record as one span
/// for each action, read and write, in the order each started (chunk
/// 10.3c): the spans the differential runs above hold compiled code to,
/// natively and inside workerd, line for line.
#[test]
fn a_route_tests_spans_are_in_its_record() {
    if !jadpo_test::live() {
        return;
    }
    let files = examples::projects()
        .into_iter()
        .find(|(name, _)| name == "docs/language/07-http.md todos")
        .map(|(_, files)| files)
        .expect("area 7's todos");
    let folder = corpus_project(&files, "spans-todos").expect("it checks");
    let ran = jadpo_test::run(jadpo_test::Options {
        cwd: folder,
        target: Some(".".into()),
        seed: Some(1),
        record: true,
        ..jadpo_test::Options::default()
    });
    let jadpo_test::Ran::Done(run) = ran else {
        panic!("it runs: {ran:?}")
    };
    // The route tests the page writes, not those generated for its routes.
    let mut spans: Vec<(String, Vec<String>)> = run
        .results
        .iter()
        .filter(|result| !result.test.generated())
        .map(|result| {
            let record: Vec<String> = result
                .record
                .as_ref()
                .expect("a record")
                .lines()
                .iter()
                .filter(|line| line.starts_with("span "))
                .cloned()
                .collect();
            (result.test.name.clone(), record)
        })
        .collect();
    spans.sort();
    let action =
        "span action domains/planning/actions/create_todo.jadpo:9  action create_todo | value";
    let write = "span write domains/planning/actions/create_todo.jadpo:10  action create_todo | rows 1 | value";
    assert_eq!(
        spans,
        [
            (
                "a todo is created".to_string(),
                vec![action.to_string(), write.to_string()],
            ),
            (
                "a todo is read back by its id".to_string(),
                vec![
                    action.to_string(),
                    write.to_string(),
                    "span read entry | rows 1 | value".to_string(),
                ],
            ),
            (
                "a todo that isn't there is not found".to_string(),
                vec!["span read entry | failed todo_not_found".to_string()],
            ),
        ],
        "{spans:#?}"
    );
}

/// The share of a deployable's WebAssembly stack, in percent, that the
/// deepest callable entry of any route test run in the test Worker may have
/// in use (docs/compiler-runtime.md §2.6, "Route tests on workerd").
const STACK_SHARE_PERCENT: usize = 50;

/// Area 7's `todos` and teaching example 23, the repair café: each
/// project's route tests run on its compiled program inside workerd,
/// built for wasm32 with the `testing` feature behind a test Worker that
/// runs one test by its key, against a copy of its database on a server
/// the Worker reaches over `connect()`, and each test's record the
/// interpreter's (chunk 8.2e): the café's through `settle:`'s subscribers,
/// what a request leaves for after its answer delivered before the test's
/// next line, and its fixtures. Teaching example 27, the guest house,
/// registers and signs in with `test_passkeys` there, the test
/// authenticator and the passkey ceremonies built for wasm32 (area 8,
/// "Passkeys"), and area 8's payout is confirmed with one. The tests the
/// compiler generates run there too (chunk W2b): each route's, its
/// requests sent to the Worker as data, and a person's, its records made
/// and erased by the Worker's own runtime. The Worker has a deployable's
/// stack, and each project's deepest use of it, the guest house's first
/// sign-in and the golden todo's routes among them, is held to
/// [`STACK_SHARE_PERCENT`] of it. Area 7's lamps open sockets in their
/// route tests there, and hear their channel's commands (chunk WS3).
#[test]
fn route_tests_on_workerd_give_the_interpreters_records() {
    if !jadpo_test::live() {
        return;
    }
    let started = std::time::Instant::now();
    let corpus = examples::projects();
    let page = |wanted: &str| {
        corpus
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, files)| files.clone())
            .unwrap_or_else(|| panic!("{wanted}"))
    };
    let files = page("docs/language/07-http.md todos");
    // Area 9's unique rules and founding within a tenant (chunks 10.3a and
    // 10.3b), whose constraint and founding conditions are the plan's SQL.
    let tenant_keys = page("docs/language/09-policy.md tenant-keys");
    // Area 8's first sign-in by external token (chunk A7): the local
    // issuer's token for a subject no one holds runs `on_first_sign_in:`
    // under the advisory lock and links the newcomer it takes on.
    let first_token = page("docs/language/08-identity.md first-token");
    // Area 8's staff signing in with Google (chunk A7b): both provider
    // routes with the local issuer as the provider, the link and the
    // session. Its three tests sign in through the provider alone, and
    // each is a route test (chunk A6).
    let google_staff = page("docs/language/08-identity.md google-staff");
    // Area 8's payout a treasurer confirms with a passkey (chunk R1): the
    // route's `…/confirmation`, the ceremony built for wasm32 and the
    // challenge taken once, each refusal with the interpreter's record.
    let confirmation = page("docs/language/08-identity.md confirmation");
    // Area 2's fields and variants named with reserved words, over the wire
    // and in the database (chunk G1).
    let reserved_names = page("docs/language/02-values-and-types.md reserved-names");
    // Area 7's sockets in a route test (chunks WS1 and WS2): a lamp's
    // socket opened, sent its reports and closed, its `opened:` and
    // `closed:` run, and the commands its channel is sent received, inside
    // workerd as a Worker's sockets are (chunk WS3).
    let websocket_lamps = page("docs/language/07-http.md websocket-lamps");
    let lamp_commands = page("docs/language/07-http.md lamp-commands");
    let projects = [
        ("area 7's todos", corpus_project(&files, "workerd-todos")),
        (
            "area 9's tenant keys",
            corpus_project(&tenant_keys, "workerd-tenant-keys"),
        ),
        (
            "the repair café",
            example_project("23-repair-cafe", "workerd-repair-cafe"),
        ),
        (
            "a write after an outside call",
            corpus_project(
                &crate::call_snapshots::compiled_route_files(),
                "workerd-version-write",
            ),
        ),
        (
            "the guest house",
            example_project("27-guest-house", "workerd-guest-house"),
        ),
        ("the golden todo", golden_todo("workerd-golden-todo")),
        (
            "area 8's first sign-in by token",
            corpus_project(&first_token, "workerd-first-token"),
        ),
        (
            "area 8's staff signing in with Google",
            corpus_project(&google_staff, "workerd-google-staff"),
        ),
        (
            "area 8's payout confirmed with a passkey",
            corpus_project(&confirmation, "workerd-confirmation"),
        ),
        (
            "area 2's names from reserved words",
            corpus_project(&reserved_names, "workerd-reserved-names"),
        ),
        (
            "a route sending raw bytes",
            corpus_project(&crate::sends::files(), "workerd-sends"),
        ),
        (
            "the system writing a server-only field",
            corpus_project(&crate::server_only_writes::files(), "workerd-server-only"),
        ),
        // A person no test erases, made with a record of each kind of
        // theirs and erased by the test generated for them (chunk W2b).
        (
            "a person no test erases",
            corpus_project(&crate::generated_erasure::files(), "workerd-person"),
        ),
        // A route test that fails, whose run inside workerd keeps its
        // trace (chunk E5).
        (
            "a failed test's kept trace",
            Some(kept_trace_project("workerd-kept-trace")),
        ),
        // The golden todo with its `main` store on D1, each test's
        // database its own on the local D1 (chunk Q20), its schedule's run
        // and its subscribers' deliveries among them (chunk Q20c).
        (
            "the golden todo on D1",
            Some(crate::d1::golden_todo_on_d1("workerd-golden-d1")),
        ),
        (
            "area 7's lamps on sockets",
            corpus_project(&websocket_lamps, "workerd-websocket-lamps"),
        ),
        (
            "area 7's lamps hearing their commands",
            corpus_project(&lamp_commands, "workerd-lamp-commands"),
        ),
    ];
    let folders: Vec<PathBuf> = projects
        .iter()
        .map(|(name, folder)| folder.clone().unwrap_or_else(|| panic!("{name} checks")))
        .collect();
    let results = jadpo_test::workerd::differential_all(&folders, &harness_folder("workerd"))
        .unwrap_or_else(|problem| panic!("{problem}"));
    let compared: Vec<Compared> = projects
        .iter()
        .zip(results)
        .map(|((name, _), result)| result.unwrap_or_else(|problem| panic!("{name}: {problem}")))
        .collect();
    let counts: Vec<(usize, usize)> = compared
        .iter()
        .map(|compared| (compared.tests, compared.passed))
        .collect();
    // The test Worker is linked with the stack a deployable is, and each
    // project's routes, the guest house's first sign-in and the golden
    // todo's among them, are held to a share of it, so a frame that grows
    // is caught here long before production runs out (docs/compiler-runtime.md
    // §2.6, "Route tests on workerd").
    let headroom = jadpo_runtime::WASM_STACK_BYTES * STACK_SHARE_PERCENT / 100;
    for ((name, _), compared) in projects.iter().zip(&compared) {
        println!(
            "{name}: {} tests, {} KiB of the stack in use at most",
            compared.tests,
            compared.stack / 1024
        );
    }
    for ((name, _), compared) in projects.iter().zip(&compared) {
        assert!(
            compared.stack <= headroom,
            "{name}'s tests had {} KiB of the test Worker's stack in use, past the {} KiB, \
             {STACK_SHARE_PERCENT}% of a deployable's, that its routes are held to",
            compared.stack / 1024,
            headroom / 1024
        );
    }
    let measured = |wanted: &str| {
        projects
            .iter()
            .zip(&compared)
            .find(|((name, _), _)| *name == wanted)
            .map_or(0, |(_, compared)| compared.stack)
    };
    assert!(
        measured("the guest house") > 0,
        "the guest house's stack wasn't measured"
    );
    assert!(
        measured("the golden todo") > 0,
        "the golden todo's stack wasn't measured"
    );
    // Each project's route and schedule tests and the tests generated for
    // it.
    assert_eq!(
        counts,
        [
            (8, 8),
            (10, 10),
            (8, 8),
            (4, 4),
            (12, 12),
            (19, 19),
            (4, 4),
            (6, 6),
            (5, 5),
            (3, 3),
            (6, 6),
            (4, 4),
            (1, 1),
            (9, 8),
            (21, 21),
            (3, 3),
            (1, 1)
        ]
    );
    // Its run inside workerd kept its trace for `jadpo trace` (chunk E5).
    let kept_trace = projects
        .iter()
        .find(|(name, _)| *name == "a failed test's kept trace")
        .and_then(|(_, folder)| folder.clone())
        .expect("its folder");
    let shown = kept_trace_shown(&kept_trace, "workerd");
    assert!(shown.contains("  ran       inside workerd"), "{shown}");
    println!(
        "compared on workerd: {} route, schedule and generated tests of {} projects with the interpreter's records, every one passing but the one meant to fail, in {:.0?}",
        counts.iter().map(|(tests, _)| tests).sum::<usize>(),
        counts.len(),
        started.elapsed()
    );
}

/// The export's test, run interpreted as the differential run runs it:
/// its run went to its end, each loaf's row written and `finished:`
/// keeping the file, all in the test's record, so compiled code's rows are
/// compared, not skipped.
fn exported_to_its_end(folder: &Path) {
    let ran = jadpo_test::run(jadpo_test::Options {
        cwd: folder.to_path_buf(),
        target: Some(".".into()),
        seed: Some(1),
        record: true,
        ..jadpo_test::Options::default()
    });
    let jadpo_test::Ran::Done(run) = ran else {
        panic!("the export's test ran: {ran:?}");
    };
    let record = run
        .results
        .first()
        .and_then(|result| result.record.as_ref())
        .expect("its record");
    let lines = record.lines();
    let finished = lines.iter().any(|line| {
        line.starts_with("row ") && line.contains("jadpo_batch_runs") && line.contains("finished")
    });
    let listed = lines.iter().any(|line| {
        line.starts_with("row ") && line.contains("price_list") && line.contains("prices.csv")
    });
    assert!(finished && listed, "{}", lines.join("\n"));
}
