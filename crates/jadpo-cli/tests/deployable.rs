//! Native deployables, built and run against live PostgreSQL (roadmap
//! chunks 8.1o and 8.1o2; docs/compiler-runtime.md §2.6, "A native
//! deployable"): `jadpo build` writes teaching example 23, the repair
//! café, as one binary in `build/target/app/`, holding none of the testing
//! machinery. Started with its settings from the environment and nothing
//! else, it refuses to start without its database's address and against a
//! database that hasn't applied its last migration, naming each in a
//! `runtime.startup_failed` event that carries the build stamp; once the
//! database is up to date it starts, books a repair through `POST
//! /repairs`, waiting for the subscribers that find it a bench, answers its
//! health check, and on SIGTERM stops accepting, drains and ends.
//!
//! Then the café declares two deployables (chunk 8.1o2): a kiosk serving
//! the `main` API and running the subscribers, and an office serving a
//! `staff` API and running a schedule that sweeps every second. `jadpo
//! build` writes both, each beside only its own API's document and each
//! compiled from only what it reaches (chunk 8.1o3): the kiosk's binary
//! holds no sweeping, the office's no booking. The kiosk books a repair
//! but doesn't know the staff's route and, ticking, runs no schedule; the
//! office lists the repair's notes but doesn't book, and runs its
//! schedule, logging each tick as `runtime.ticked` with the store it
//! couldn't work in once a table it sweeps is gone (chunk 8.4c). Once
//! `schedules: { trigger: ScheduleTrigger.external }`
//! leaves its ticks to another scheduler (chunk 8.2g), the office's server
//! never ticks, and `office tick` reads its settings, runs the schedule due
//! once, logs `runtime.ticked` and ends.
//!
//! A deployable carries the locale data of its app's supported locales
//! only (chunk 8.2c; area 10, "Locales"): a shop supporting `en_gb` and
//! `fr_fr` is built with CLDR's words for those and not for German or
//! Spanish, and answers exactly what `jadpo dev`, holding every locale,
//! answers: dates, zones, relative times, money, currencies, numbers,
//! units, a language's name, a plural message, a locale it doesn't list
//! written in one it does, a list sorted in Swedish, which it doesn't
//! list, in its default's order (chunk 8.4i), and Turkish capitals, which
//! take any locale. Since chunk 8.4a it answers its limits as `jadpo
//! dev` does too, on its workers' own stacks: a thousand frames of a
//! plain recursion and of a heavy one, four hundred inline functions
//! running at once, a level more of each the `recursion_limit` fault, the
//! server serving on; and work that never waits, in an action's loops, a
//! function's and inline functions, stopped at its one-second deadline.
//!
//! Two projects share one build of the runtime (chunk 8.4g;
//! docs/compiler-runtime.md §2.5, "Keeping rustc time down"): two small
//! greeters built into one cache, the second compiling none of the
//! runtime the first compiled, each binary holding its own greeting and
//! never the other's however their builds alternate, and neither the
//! path of its project nor of the cache.
//!
//! The projects are kept beside the build's own folders
//! (`target/jadpo-compiled/deployable/`), and their builds in the cache
//! there (`target/jadpo-compiled/cache/`, the shop in one of its own, as
//! no other project here carries its locales), so a second run compiles
//! only what changed. The database is the one `JADPO_TEST_DATABASE_URL` names
//! or one started from the machine's PostgreSQL tools;
//! `JADPO_SKIP_POSTGRES=1` skips it, and the release builds with it.
//! Nothing leaves this machine.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use jadpo_cli::run;
use jadpo_term::Environment;
use serde_json::{Value, json};

use crate::support::probes;

/// Makes the folder `to` hold what `from` holds, over what is there, but
/// `build/` and `.jadpo/`, which a run keeps: what an earlier run added is
/// removed, and a file left as it was keeps its time, so cargo builds only
/// what changed.
pub(crate) fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("folders");
    for entry in fs::read_dir(to).expect("a folder") {
        let entry = entry.expect("an entry");
        let name = entry.file_name();
        if (name == ".jadpo" || name == "build") && to.join("app.jadpo").exists() {
            continue;
        }
        if !from.join(&name).exists() {
            let path = entry.path();
            if path.is_dir() {
                fs::remove_dir_all(&path).expect("removed");
            } else {
                fs::remove_file(&path).expect("removed");
            }
        }
    }
    for entry in fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            if entry.file_name() != ".jadpo" && entry.file_name() != "build" {
                copy_folder(&path, &target);
            }
        } else if fs::read(&target).ok() != fs::read(&path).ok() {
            fs::copy(&path, &target).expect("a copy");
        }
    }
}

/// Teaching example 23, copied where its build is kept between runs.
fn repair_cafe() -> PathBuf {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/23-repair-cafe");
    copy_folder(&examples.join("23-repair-cafe"), &root);
    root
}

/// A shop supporting `en_gb` and `fr_fr` whose one route shows its text
/// in the locale asked for, over every kind of locale data the standard
/// library reads; and, from chunk 8.4a, the routes that probe a
/// deployable's limits ([`probes`]), whose actions its policy
/// ([`shop`]) opens to anyone.
const SHOP: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb, Locale.fr_fr]
}
"#,
    ),
    (
        "api/main.jadpo_record",
        r#"// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

GET /openapi.json
    generated openapi
    authentication none
    status 200

POST /shown
    authentication none
    input ShowRequest (body)
    output ShopText
    status 200

output ShopText
    count: PresentationText
    currency: PresentationText
    day_month: PresentationText
    in_canadian_french: PresentationText
    in_german: PresentationText
    language: PresentationText
    parcels: PresentationText
    placed: PresentationText
    placed_short: PresentationText
    price: PresentationText
    share: PresentationText
    since: PresentationText
    swedish_order: List<Text { max_length: 80 }>
    took: PresentationText
    turkish_capitals: Text
    weekday: PresentationText

input ShowRequest
    reader: Locale
"#,
    ),
    (
        "translations/fr_fr.jadpo",
        r#"translations {
    jadpo: {
        deadline_exceeded: "Le délai est dépassé."
        idempotency_key_reused: "Cette clé a déjà servi."
        internal_fault: "Une erreur interne est survenue."
        invalid_input: "Les données sont invalides."
        invalid_request: "La requête est invalide."
        method_not_allowed: "Cette méthode n'est pas permise."
        precondition_failed: "La condition de la requête ne peut pas être remplie."
        rate_limited: "Trop de requêtes."
        request_too_large: "La requête est trop grande."
        route_not_found: "Cette adresse n'existe pas."
        unavailable: "Le service est indisponible."
    }
}
"#,
    ),
    (
        "domains/shop/types/show_request.jadpo",
        r#"/// What the shop's text is shown for: its reader's locale.
type ShowRequest = Input {
    reader: Locale
}
"#,
    ),
    (
        "domains/shop/types/day_month.jadpo",
        r#"/// A day and its month, as "27 Sept".
type DayMonth = TimeFormat {
    day: ComponentStyle.numeric
    month: ComponentStyle.short
}
"#,
    ),
    (
        "domains/shop/types/product_name.jadpo",
        r#"/// A product's name on a shelf.
type ProductName = Text {
    max_length: 80
}
"#,
    ),
    (
        "domains/shop/types/shelf_label.jadpo",
        r#"/// A product's name in capitals, for a shelf edge.
type ShelfLabel = Text {}
"#,
    ),
    (
        "domains/shop/types/shop_text.jadpo",
        r#"use shop/types { ProductName, ShelfLabel }

/// The shop's text for one reader.
type ShopText = Output {
    placed: PresentationText
    placed_short: PresentationText
    day_month: PresentationText
    since: PresentationText
    price: PresentationText
    currency: PresentationText
    share: PresentationText
    count: PresentationText
    took: PresentationText
    weekday: PresentationText
    language: PresentationText
    parcels: PresentationText
    in_german: PresentationText
    in_canadian_french: PresentationText
    swedish_order: List<ProductName>
    turkish_capitals: ShelfLabel
}
"#,
    ),
    (
        "domains/shop/translations/parcels.jadpo",
        r#"/// How many parcels an order has.
type Parcels = Message {
    count: PluralCount
}
"#,
    ),
    (
        "domains/shop/translations/en_gb.jadpo",
        r#"translations {
    parcels: {
        one: "{count} parcel"
        other: "{count} parcels"
    }
}
"#,
    ),
    (
        "domains/shop/translations/fr_fr.jadpo",
        r#"translations {
    parcels: {
        one: "{count} colis"
        many: "{count} colis"
        other: "{count} colis"
    }
}
"#,
    ),
    (
        "domains/shop/actions/show.jadpo",
        r#"use shop/types { DayMonth, ProductName, ShelfLabel, ShopText }

/// A locale saved before the shop stopped listing it.
function saved_german() -> Locale {
    return Locale.de_de
}

/// The shop's text in the reader's locale, over every kind of locale data.
action show(reader: Locale) -> ShopText {
    var placed_at: Instant = "2026-09-24T13:30:05Z"
    var german: Locale = saved_german()
    var canadian: Locale = Locale.fr_ca
    var oat: ProductName = "Oat"
    var zopf: ProductName = "Zopf"
    var oland: ProductName = "Ölandsbröd"
    return ShopText {
        placed: text.format(
            placed_at,
            zone: Zone.europe_paris,
            locale: reader,
            format: TimeFormat.date_time_full
        )
        placed_short: text.format(
            placed_at,
            zone: Zone.asia_tokyo,
            locale: reader,
            format: TimeFormat.date_time_short
        )
        day_month: text.format(placed_at, zone: Zone.europe_paris, locale: reader, format: DayMonth)
        since: temporal.format_relative(
            placed_at,
            now: "2026-09-25T09:00:00Z",
            zone: Zone.europe_paris,
            locale: reader
        )
        price: text.format(money.from_minor(123450, Currency.eur), locale: reader)
        currency: text.format(Currency.jpy, locale: reader)
        share: text.format(12.5%, locale: reader)
        count: text.format(1234567.891, locale: reader)
        took: text.format(90m, locale: reader)
        weekday: text.format(Weekday.thursday, locale: reader)
        language: text.format(Locale.de_de, locale: reader)
        parcels: translations.shop.parcels(count: 3, locale: reader)
        in_german: text.format(
            placed_at,
            zone: Zone.europe_paris,
            locale: german,
            format: TimeFormat.date_long
        )
        in_canadian_french: text.format(
            placed_at,
            zone: Zone.america_toronto,
            locale: canadian,
            format: TimeFormat.date_long
        )
        swedish_order: list.sort_by([zopf, oland, oat], name -> name, locale: Locale.sv_se)
        turkish_capitals: ShelfLabel(text.upper("istanbul", locale: Locale.tr_tr))
    }
}
"#,
    ),
    (
        "domains/shop/actions/show.test.jadpo",
        r#"use shop/types { ShopText }

test "the shop's text in British English" {
    var shown: ShopText = show(Locale.en_gb)
    assert shown.placed == "Thursday, 24 September 2026 at 15:30:05 Central European Summer Time"
    assert shown.placed_short == "24/09/2026, 22:30"
    assert shown.day_month == "24 Sept"
    assert shown.since == "Yesterday at 15:30"
    assert shown.price == "€1,234.50"
    assert shown.currency == "Japanese Yen"
    assert shown.share == "12.5%"
    assert shown.count == "1,234,567.891"
    assert shown.took == "1 hour, 30 minutes"
    assert shown.weekday == "Thursday"
    assert shown.language == "German (Germany)"
    assert shown.parcels == "3 parcels"
}

test "the shop's text in French" {
    var shown: ShopText = show(Locale.fr_fr)
    assert shown.placed == "jeudi 24 septembre 2026 à 15:30:05 heure d’été d’Europe centrale"
    assert shown.since == "Hier à 15:30"
    assert shown.currency == "yen japonais"
    assert shown.weekday == "jeudi"
    assert shown.language == "allemand (Allemagne)"
    assert shown.parcels == "3 colis"
}

test "a locale the shop doesn't list is written in one it does" {
    var shown: ShopText = show(Locale.en_gb)
    assert shown.in_german == "24 September 2026"
    assert shown.in_canadian_french == "24 septembre 2026"
}

test "sorting in a locale the shop doesn't list uses one it does, and capitals take any" {
    var shown: ShopText = show(Locale.en_gb)
    assert shown.swedish_order == ["Oat", "Ölandsbröd", "Zopf"]
    assert shown.turkish_capitals == "İSTANBUL"
}
"#,
    ),
    (
        "domains/shop/routes/shown.jadpo",
        r#"use shop/types { ShopText, ShowRequest }
use shop/actions { show }

/// The shop's text for a reader.
routes Shown {
    prefix: /shown

    /// The text in the locale the request names.
    POST / {
        authentication: RouteAuthentication.none
        input: ShowRequest
        output: ShopText
        run: show(input.reader)
    }
}
"#,
    ),
];

/// The shop with its probes, written where its build is kept between
/// runs, a file left as it was keeping its time, its API's record brought
/// up to date.
fn shop() -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/locale-shop");
    let policy = format!(
        "use probe\nuse shop\n\npolicy {{\n    actions: {{\n{}        shop.show: [Access.public]\n    }}\n}}\n",
        probes::POLICY
    );
    let files = SHOP
        .iter()
        .chain(probes::FILES)
        .copied()
        .chain([("policy.jadpo", policy.as_str())]);
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        if fs::read_to_string(&path).ok().as_deref() != Some(text) {
            fs::write(&path, text).expect("written");
        }
    }
    jadpo(&root, &["records", "update"]);
    root
}

/// What a probe answered: its status, its error's code when it gave one,
/// and how long it took.
type Probed = (u16, Option<String>, Duration);

/// Each walk of [`probes::WALKS`] and each spin of [`probes::SPINS`] sent
/// by `send` (a method, a path and a body, giving the status and the
/// body), each answered as it should be: a walk within the limits with
/// its depth, one past them `internal_fault`; an `Int` sent as text
/// ([`probes::INTS_AS_TEXT`]) 422 with `type` at its field; a spin at its one-second
/// deadline with `deadline_exceeded`, well before its work would end.
/// What each answered, in order.
fn probed(send: impl Fn(&str, &str, &str) -> (u16, String)) -> Vec<Probed> {
    let code = |body: &str| {
        serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|body| body["error"]["code"].as_str().map(str::to_string))
    };
    let mut answered = Vec::new();
    for (path, depth, expected) in probes::WALKS {
        let started = std::time::Instant::now();
        let (status, body) = send("POST", path, &probes::walk(*depth));
        match expected {
            Ok(()) => {
                assert_eq!(status, 200, "{path} {depth}: {body}");
                let walked: Value = serde_json::from_str(&body).expect("JSON");
                assert_eq!(walked["depth"], *depth, "{path} {depth}");
            }
            Err(expected) => {
                assert_eq!(status, 500, "{path} {depth}: {body}");
                assert_eq!(code(&body).as_deref(), Some(*expected), "{path} {depth}");
            }
        }
        answered.push((status, code(&body), started.elapsed()));
    }
    // An `Int` is read in the form Jadpo writes it (area 2, "Numbers in
    // JSON"): its text is refused as the wrong type, a route's input and
    // a list's item alike.
    for (path, body, field) in probes::INTS_AS_TEXT {
        let started = std::time::Instant::now();
        let (status, answer) = send("POST", path, body);
        assert_eq!(status, 422, "{path} {body}: {answer}");
        let problems =
            serde_json::from_str::<Value>(&answer).expect("JSON")["error"]["details"]["problems"]
                .clone();
        assert_eq!(
            problems,
            serde_json::json!([{ "field": field, "rule": "type" }]),
            "{path} {body}"
        );
        answered.push((status, code(&answer), started.elapsed()));
    }
    for path in probes::SPINS {
        let started = std::time::Instant::now();
        let (status, body) = send("POST", path, &probes::spin());
        let took = started.elapsed();
        assert_eq!(status, 504, "{path}: {body}");
        assert_eq!(code(&body).as_deref(), Some("deadline_exceeded"), "{path}");
        assert!(
            took < Duration::from_secs(10),
            "{path} stopped at its one-second deadline, not when its work ended: {took:?}"
        );
        answered.push((status, code(&body), took));
    }
    answered
}

/// A connection the test server gives, as the URL a `PostgresUrl` holds:
/// the disposable server answers with `host=… dbname=…` pairs, an
/// external one with a URL. A database named on the admin connection's
/// pairs is the last `dbname=`, as libpq reads it.
pub(crate) fn as_url(connection: &str) -> String {
    if connection.starts_with("postgres") {
        return connection.to_string();
    }
    let part = |key: &str| {
        connection
            .split_whitespace()
            .rev()
            .find_map(|pair| pair.strip_prefix(&format!("{key}=")))
            .map(|value| value.trim_matches('\'').to_string())
            .unwrap_or_default()
    };
    format!(
        "postgresql://{}@/{}?host={}&port={}",
        part("user"),
        part("dbname"),
        part("host"),
        part("port")
    )
}

/// The migrations of the project at `root`, store `main`'s, in order.
pub(crate) fn migrations(root: &Path) -> Vec<jadpo_std::Migration> {
    let loaded = jadpo_db::load(root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    steps.get("main").cloned().expect("store main's migrations")
}

/// Applies `migrations` to the database at `connection`.
pub(crate) fn apply(connection: &str, migrations: &[jadpo_std::Migration]) {
    let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
    let database = jadpo_host_native::postgres(connection).expect("a store");
    runtime
        .block_on(jadpo_runtime::migrate(&database, migrations))
        .expect("applied");
}

/// A test owns its server even if an assertion or readiness check panics.
/// Killing and waiting also closes inherited gate output pipes.
pub(crate) struct OwnedChild(Child);
impl std::ops::Deref for OwnedChild {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.0
    }
}
impl std::ops::DerefMut for OwnedChild {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.0
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
#[test]
fn an_owned_deployable_is_stopped_and_reaped_when_a_test_panics() {
    let child = Command::new("/bin/sh")
        .args(["-c", "exec sleep 30"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let id = child.id();
    let result = std::panic::catch_unwind(move || {
        let _owned = OwnedChild(child);
        panic!("exercise failure cleanup");
    });
    assert!(result.is_err());
    assert!(
        !Command::new("kill")
            .args(["-0", &id.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
}

/// The deployable at `binary` started with only `variables` in its
/// environment, and its log lines as they come.
pub(crate) fn start(binary: &Path, variables: &[(&str, &str)]) -> (OwnedChild, Receiver<Value>) {
    start_with(binary, &[], variables)
}

/// The deployable at `binary` started with `arguments` and only
/// `variables` in its environment, and its log lines as they come.
fn start_with(
    binary: &Path,
    arguments: &[&str],
    variables: &[(&str, &str)],
) -> (OwnedChild, Receiver<Value>) {
    let mut command = Command::new(binary);
    command
        .args(arguments)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    for (name, value) in variables {
        command.env(name, value);
    }
    let mut child = OwnedChild(command.spawn().expect("it starts"));
    let stdout = child.stdout.take().expect("its output");
    let (lines, read) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let event: Value = serde_json::from_str(&line)
                .unwrap_or_else(|_| panic!("a log line is one JSON object: {line}"));
            if lines.send(event).is_err() {
                break;
            }
        }
    });
    (child, read)
}

/// The next log event but a tick's, within `seconds`: a server logs each
/// tick its timer runs (chunk 8.4c), whenever the timer comes round.
pub(crate) fn next(lines: &Receiver<Value>, seconds: u64) -> Value {
    let until = Instant::now() + Duration::from_secs(seconds);
    loop {
        let event = lines
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .expect("a log line in time");
        if event["event"] != "runtime.ticked" {
            return event;
        }
    }
}

/// The first tick logged that `wanted` holds of, within `seconds`,
/// passing over any other line.
/// The next event that isn't a failure's own `failure.rejected`, which any
/// refused request adds to the log before what the test is waiting for.
fn next_after_failures(lines: &Receiver<Value>, seconds: u64) -> Value {
    loop {
        let event = next(lines, seconds);
        if event["event"] != "failure.rejected" {
            return event;
        }
    }
}

#[track_caller]
fn ticked(lines: &Receiver<Value>, seconds: u64, wanted: impl Fn(&Value) -> bool) -> Value {
    let until = Instant::now() + Duration::from_secs(seconds);
    loop {
        let event = lines
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .expect("a tick logged in time");
        if event["event"] == "runtime.ticked" && wanted(&event) {
            return event;
        }
    }
}

/// Waits for `child` to end, within `seconds`: its exit code.
pub(crate) fn ended(child: &mut Child, seconds: u64) -> Option<i32> {
    for _ in 0..seconds * 20 {
        if let Some(status) = child.try_wait().expect("its status") {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    panic!("the deployable didn't end within {seconds} s");
}

/// One HTTP/1.1 exchange with the server at `address`: the status and the
/// body.
pub(crate) fn exchange(address: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    let (status, _, body) = exchanged(address, method, path, body);
    (status, body)
}

/// [`exchange`], with the answer's head as well.
fn exchanged(address: &str, method: &str, path: &str, body: &str) -> (u16, String, String) {
    exchanged_with(address, method, path, &[], body)
}

/// [`exchanged`], with `headers` sent as well.
pub(crate) fn exchanged_with(
    address: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String, String) {
    let mut stream = TcpStream::connect(address).expect("it accepts");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a timeout");
    let extra: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let typed = headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
    let kind = if typed {
        ""
    } else {
        "Content-Type: application/json\r\n"
    };
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\n{kind}Content-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("sent");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    let status = answer
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("an HTTP answer: {answer}"));
    let (head, body) = answer
        .split_once("\r\n\r\n")
        .map_or((answer.as_str(), ""), |(head, body)| (head, body));
    (status, head.to_string(), body.to_string())
}

/// What a symbol naming `names`, a path in a crate, holds, legacy and v0
/// mangling alike: each name its length, then its text (as
/// `tools/checks/deployable.py` reads them).
fn path(names: &[&str]) -> Vec<u8> {
    names
        .iter()
        .map(|name| format!("{}{name}", name.len()))
        .collect::<String>()
        .into_bytes()
}

fn holds(binary: &[u8], symbol: &[u8]) -> bool {
    binary.windows(symbol.len()).any(|window| window == symbol)
}

/// The stamp's part of an event, as the build said it of `deployable`,
/// one of the deployables it built.
fn stamped(event: &Value, built: &Value, deployable: &Value) {
    for key in ["commit", "modified", "compiler"] {
        assert_eq!(event[key], built[key], "{key} in {event}");
    }
    for key in ["build", "deployable", "target"] {
        assert_eq!(event[key], deployable[key], "{key} in {event}");
    }
}

/// The deployable `name` a build's data lists.
fn deployable<'a>(built: &'a Value, name: &str) -> &'a Value {
    built["deployables"]
        .as_array()
        .expect("deployables")
        .iter()
        .find(|deployable| deployable["deployable"] == name)
        .unwrap_or_else(|| panic!("`{name}` built: {built}"))
}

/// The rows `sql` gives against the database at `connection`, each cell
/// as text.
pub(crate) fn rows(connection: &str, sql: &str) -> Vec<Vec<String>> {
    use jadpo_runtime::Database;
    let store = jadpo_host_native::postgres(connection).expect("a store");
    let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begun");
        let rows = transaction.query(sql, &[]).await.expect("queried");
        transaction.commit().await.expect("committed");
        rows.into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|value| match value {
                        jadpo_std::SqlValue::Text(text) => text,
                        jadpo_std::SqlValue::Int8(n) => n.to_string(),
                        other => format!("{other:?}"),
                    })
                    .collect()
            })
            .collect()
    })
}

/// How many rows the table `table` holds.
pub(crate) fn count(connection: &str, table: &str) -> i64 {
    rows(connection, &format!("SELECT count(*) FROM {table}"))[0][0]
        .parse()
        .expect("a count")
}

/// The cache folder the tests' builds share, as a user's builds share
/// theirs (chunk 8.4g): `XDG_CACHE_HOME` for `jadpo build`.
pub(crate) fn shared_cache() -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/cache")
}

/// The environment `jadpo` is run in at `root`: nothing but the cache.
pub(crate) fn at(root: &Path, cache: &Path) -> Environment {
    Environment::empty()
        .with_cwd(root)
        .with_var("XDG_CACHE_HOME", &cache.to_string_lossy())
}

/// Gives the project at `root`, kept between runs with its build, the
/// migrations its schema needs: its first, or, once Jadpo's own tables
/// have changed since an earlier run wrote them, one more, so the build
/// kept changes only by that.
pub(crate) fn migrated(root: &Path) {
    let migrate = |name: &str| {
        let output = run(
            &["migrate".to_string(), "new".to_string(), name.to_string()],
            &at(root, &shared_cache()),
        );
        assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    };
    if !root.join("database/migrations").exists() {
        migrate("initial");
        return;
    }
    let checked = run(
        &["check".to_string(), "--json".to_string()],
        &at(root, &shared_cache()),
    );
    if checked.stdout.contains("migration.out_of_date") {
        migrate("keep_up");
    }
}

/// `jadpo` with `args` in `root`, which must succeed.
fn jadpo(root: &Path, args: &[&str]) -> jadpo_cli::Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let output = run(&args, &at(root, &shared_cache()));
    assert_eq!(
        output.code, 0,
        "{args:?}: {}{}",
        output.stdout, output.stderr
    );
    output
}

/// What the café adds to declare its kiosk and its office: a `staff` API
/// with a route listing a repair's notes, and a schedule sweeping every
/// second, with the migration that keeps its state and the API's record.
fn declare(root: &Path) {
    let files = [
        (
            "app.jadpo",
            "application {\n    apis: {\n        main: {\n            prefix: /\n        }\n        staff: {\n            prefix: /staff\n        }\n    }\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n    events: {\n        store: main\n    }\n    deployables: {\n        kiosk: {\n            serves: [main]\n            runs: [Trigger.subscribers]\n            target: Target.native\n        }\n        office: {\n            serves: [staff]\n            runs: [Trigger.schedules]\n            target: Target.native\n        }\n    }\n}\n",
        ),
        (
            "domains/cafe/types/pinned_note.jadpo",
            "use cafe/types { ThanksText }\n\n/// A thank-you note as the staff see it.\ntype PinnedNote = Output {\n    note: ThanksText\n}\n",
        ),
        (
            "domains/cafe/queries/notes_for.jadpo",
            "use cafe/entities { Repair, ThankYouNote }\nuse cafe/types { PinnedNote }\n\nquery notes_for(repair_id: Repair.id) -> List<PinnedNote> {\n    from: ThankYouNote\n    where: ThankYouNote.repair_id == repair_id\n    order: [ThankYouNote.id asc]\n    limit: 20\n}\n",
        ),
        (
            "domains/cafe/routes/staff.jadpo",
            "use cafe/entities { Repair }\nuse cafe/types { PinnedNote }\nuse cafe/queries { notes_for }\n\n/// The staff's view of the café.\nroutes Staff {\n    prefix: /staff\n    api: staff\n\n    /// The notes pinned up for a repair.\n    GET /{repair_id: Repair.id} {\n        authentication: RouteAuthentication.none\n        output: List<PinnedNote>\n        run: notes_for(repair_id)\n    }\n}\n",
        ),
        (
            "domains/cafe/actions/sweep_up.jadpo",
            "/// Sweeps the floor, which leaves nothing behind.\naction sweep_up() -> Unit {\n    assert 1 == 1\n}\n",
        ),
        (
            "domains/cafe/schedules/sweep.jadpo",
            "use cafe/actions { sweep_up }\n\n/// Sweeps the floor every second.\nschedule sweep {\n    every: 1s\n    run: sweep_up()\n}\n",
        ),
    ];
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        if fs::read_to_string(&path).ok().as_deref() != Some(text) {
            fs::write(&path, text).expect("written");
        }
    }
    jadpo(root, &["migrate", "new", "run_schedules"]);
    jadpo(root, &["records", "update"]);
}

/// Serves the café with a total of one database connection, which it says
/// leaves it one worker, and has it answer 40 requests at once: PostgreSQL
/// never has more than one session of it, and each is answered (chunk 9.8).
#[cfg(unix)]
fn within_a_total(binary: &Path, connection: &str, settings: &[(&str, &str)]) {
    let mut settings = settings.to_vec();
    settings.push(("JADPO_DATABASE_CONNECTIONS", "1"));
    let (mut child, lines) = start(binary, &settings);
    let mut started = next(&lines, 60);
    if std::thread::available_parallelism().map_or(1, usize::from) > 1 {
        assert_eq!(started["event"], "runtime.workers_limited", "{started}");
        assert_eq!(started["workers"], 1, "{started}");
        started = next(&lines, 60);
    }
    assert_eq!(started["event"], "runtime.started", "{started}");
    assert_eq!(started["workers"], 1, "{started}");
    assert_eq!(started["database_connections"], 1, "{started}");
    let address = started["address"].as_str().expect("its address");
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watching = scope.spawn(|| {
            use jadpo_runtime::Database;
            let store = jadpo_host_native::postgres(connection).expect("a store");
            let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
            let mut most = 0;
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                // Every session of the café's database but this one.
                let found = runtime.block_on(store.query_once(
                    "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid()",
                    &[],
                ));
                match found.expect("counted").first().map(Vec::as_slice) {
                    Some([jadpo_std::SqlValue::Int8(now)]) => most = most.max(*now),
                    other => panic!("a count gave {other:?}"),
                }
            }
            most
        });
        let asking: Vec<_> = (0..40)
            .map(|at| {
                scope.spawn(move || {
                    if at % 2 == 0 {
                        return exchange(address, "GET", "/health/ready", "").0;
                    }
                    let body = r#"{"item":"lamp","symptom":"flickers when the shade is touched"}"#;
                    exchange(address, "POST", "/repairs", body).0
                })
            })
            .collect();
        // The watch ends whether or not one wasn't answered.
        let asked: Vec<_> = asking.into_iter().map(|asked| asked.join()).collect();
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        for status in asked {
            let status = status.expect("answered");
            assert!(matches!(status, 200..=202 | 429), "{status}");
        }
        assert_eq!(watching.join().expect("watched"), 1);
    });
    child.kill().expect("killed");
    child.wait().expect("ended");
}

#[cfg(unix)]
#[test]
fn a_teaching_example_is_built_refuses_to_start_out_of_date_serves_and_drains_then_as_two_deployables()
 {
    if !jadpo_test::live() {
        return;
    }
    let root = repair_cafe();
    let output = run(
        &["build".to_string(), "--json".to_string()],
        &at(&root, &shared_cache()),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let document: Value = serde_json::from_str(&output.stdout).expect("JSON");
    let built = &document["data"];
    let app = deployable(built, "app");
    assert_eq!(
        built["deployables"].as_array().map(Vec::len),
        Some(1),
        "{built}"
    );
    assert_eq!(app["target"], "native", "{built}");
    assert_eq!(built["compiler"], env!("CARGO_PKG_VERSION"), "{built}");
    let id = app["build"].as_str().expect("a build id");
    assert!(
        id.len() == 14 && id.starts_with("b_") && id[2..].chars().all(|c| c.is_ascii_hexdigit()),
        "{id}"
    );
    assert_eq!(app["binary"], "build/target/app/app", "{built}");
    assert_eq!(built["settings"], serde_json::json!(["DATABASE_URL"]));
    let binary = root.join("build/target/app/app");
    assert!(
        root.join("build/target/app/openapi/main.json").is_file(),
        "the API's document is beside the binary"
    );
    assert!(root.join("build/rust/app/rust-toolchain.toml").is_file());
    // The manifest `jadpo check` wrote names the same build.
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(root.join("build/manifest.json")).expect("read"))
            .expect("JSON");
    assert_eq!(manifest["deployables"]["app"]["build"], id, "{manifest}");

    // Built without the `testing` feature: it reaches none of the fakes,
    // recordings, crash points, records or a test's steps, but it is a
    // deployable, with the runtime's HTTP component and the driver factory.
    let bytes = fs::read(&binary).expect("the binary");
    for absent in [
        path(&["jadpo_runtime", "testing", "fakes"]),
        path(&["ai", "fake"]),
        path(&["capability", "Faked"]),
        path(&["jadpo_runtime", "testing", "looking"]),
        path(&["jadpo_runtime", "testing", "recorded"]),
        path(&["jadpo_runtime", "testing", "prompt_recordings"]),
        path(&["jadpo_runtime", "testing", "crashes"]),
        path(&["jadpo_runtime", "testing", "record"]),
        path(&["jadpo_runtime", "testing", "test_steps"]),
    ] {
        assert!(
            !holds(&bytes, &absent),
            "it holds {}",
            String::from_utf8_lossy(&absent)
        );
    }
    for present in [
        path(&["jadpo_runtime", "http"]),
        path(&["jadpo_drivers", "factory"]),
    ] {
        assert!(
            holds(&bytes, &present),
            "it lacks {}",
            String::from_utf8_lossy(&present)
        );
    }

    // Without its database's address it doesn't start, naming the
    // setting and its variable.
    let (mut child, lines) = start(&binary, &[("HOST", "127.0.0.1"), ("PORT", "0")]);
    let failed = next(&lines, 30);
    assert_eq!(failed["event"], "runtime.startup_failed", "{failed}");
    stamped(&failed, built, app);
    assert_eq!(
        failed["problems"][0]["problem"], "setting_missing",
        "{failed}"
    );
    assert_eq!(
        failed["problems"][0]["variable"], "DATABASE_URL",
        "{failed}"
    );
    assert_eq!(ended(&mut child, 30), Some(1));

    // Against a database that hasn't applied the last migration, it
    // doesn't start either, naming it.
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server.create_database("deployable").expect("a database");
    let url = as_url(&connection);
    let migrations = migrations(&root);
    let (last, earlier) = migrations.split_last().expect("migrations");
    apply(&connection, earlier);
    let settings = [
        ("DATABASE_URL", url.as_str()),
        ("HOST", "127.0.0.1"),
        ("PORT", "0"),
    ];
    let (mut child, lines) = start(&binary, &settings);
    let failed = next(&lines, 60);
    assert_eq!(failed["event"], "runtime.startup_failed", "{failed}");
    let problem = &failed["problems"][0];
    assert_eq!(problem["problem"], "migrations_pending", "{failed}");
    assert_eq!(problem["store"], "main", "{failed}");
    assert_eq!(
        problem["pending"],
        serde_json::json!([last.name]),
        "{failed}"
    );
    assert_eq!(ended(&mut child, 30), Some(1));

    // Up to date, it still doesn't start on a total of database
    // connections that isn't one, whatever is wrong with it.
    apply(&connection, &migrations);
    for wrong in ["0", "-3", "many", "1001"] {
        let mut settings = settings.to_vec();
        settings.push(("JADPO_DATABASE_CONNECTIONS", wrong));
        let (mut child, lines) = start(&binary, &settings);
        let failed = next(&lines, 60);
        assert_eq!(failed["event"], "runtime.startup_failed", "{failed}");
        assert_eq!(
            failed["problems"],
            serde_json::json!([{
                "problem": "database_connections_invalid",
                "message": "`JADPO_DATABASE_CONNECTIONS` isn't a number of connections: it is a whole number from 1 to 1000.",
            }]),
            "{failed}"
        );
        assert_eq!(ended(&mut child, 30), Some(1));
    }
    within_a_total(&binary, &connection, &settings);

    // It starts, serves and ticks.
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    stamped(&started, built, app);
    assert_eq!(started["unbuilt"], serde_json::json!([]), "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let (status, body) = exchange(
        &address,
        "POST",
        "/repairs",
        r#"{"item":"lamp","symptom":"flickers when the shade is touched"}"#,
    );
    assert!(status == 201 || status == 202, "{status}: {body}");
    let ticket: Value = serde_json::from_str(&body).expect("a ticket");
    assert_eq!(ticket["item"], "lamp", "{ticket}");
    let (status, body) = exchange(&address, "GET", "/health/ready", "");
    assert_eq!(status, 200, "{body}");

    // SIGTERM while a booking is on its way: the request it is reading
    // is still answered, then it drains and ends.
    let body = r#"{"item":"bike","symptom":"the chain slips on every hill"}"#;
    let (head, rest) = body.split_at(20);
    let mut in_flight = TcpStream::connect(&address).expect("it accepts");
    in_flight
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a timeout");
    write!(
        in_flight,
        "POST /repairs HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{head}",
        body.len()
    )
    .expect("sent");
    in_flight.flush().expect("sent");
    std::thread::sleep(Duration::from_millis(300));
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    std::thread::sleep(Duration::from_millis(300));
    in_flight.write_all(rest.as_bytes()).expect("the rest sent");
    let mut answer = String::new();
    in_flight.read_to_string(&mut answer).expect("an answer");
    assert!(
        answer.starts_with("HTTP/1.1 201") || answer.starts_with("HTTP/1.1 202"),
        "{answer}"
    );
    let last = next_after_failures(&lines, 30);
    assert_eq!(last["event"], "runtime.stopped", "{last}");
    stamped(&last, built, app);
    assert_eq!(ended(&mut child, 30), Some(0));
    assert!(
        TcpStream::connect(&address).is_err(),
        "nothing listens once it has stopped"
    );

    // Once a later build's migration is applied it doesn't start again,
    // unless the migration is recorded as one it needn't know of.
    rows(
        &connection,
        "INSERT INTO jadpo_migrations (name, digest) VALUES ('29991231T0000_add_shelf', 'later')",
    );
    let (mut child, lines) = start(&binary, &settings);
    let failed = next(&lines, 60);
    assert_eq!(failed["event"], "runtime.startup_failed", "{failed}");
    assert_eq!(
        failed["problems"][0]["problem"], "migrations_diverged",
        "{failed}"
    );
    assert_eq!(ended(&mut child, 30), Some(1));
    rows(
        &connection,
        "UPDATE jadpo_migrations SET older_builds = true WHERE digest = 'later'",
    );
    let (mut child, lines) = start(&binary, &settings);
    let ahead = next(&lines, 60);
    assert_eq!(ahead["event"], "runtime.store_ahead", "{ahead}");
    assert_eq!(ahead["store"], "main", "{ahead}");
    assert_eq!(
        ahead["migrations"],
        serde_json::json!(["29991231T0000_add_shelf"]),
        "{ahead}"
    );
    assert_eq!(next(&lines, 60)["event"], "runtime.started");
    child.kill().expect("killed");
    child.wait().expect("ended");
    rows(
        &connection,
        "DELETE FROM jadpo_migrations WHERE digest = 'later'",
    );

    // Declared: a kiosk serving `main` and running the subscribers, and
    // an office serving `staff` and running the schedules, each built
    // beside only its own API's document.
    declare(&root);
    let output = jadpo(&root, &["build", "--json"]);
    let document: Value = serde_json::from_str(&output.stdout).expect("JSON");
    let built = &document["data"];
    let kiosk = deployable(built, "kiosk");
    let office = deployable(built, "office");
    assert_eq!(kiosk["serves"], serde_json::json!(["main"]), "{built}");
    assert_eq!(kiosk["runs"], serde_json::json!(["subscribers"]), "{built}");
    assert_eq!(office["serves"], serde_json::json!(["staff"]), "{built}");
    assert_eq!(office["runs"], serde_json::json!(["schedules"]), "{built}");
    assert_ne!(kiosk["build"], office["build"]);
    assert_eq!(
        kiosk["openapi"],
        serde_json::json!(["build/target/kiosk/openapi/main.json"]),
        "{built}"
    );
    assert_eq!(
        office["openapi"],
        serde_json::json!(["build/target/office/openapi/staff.json"]),
        "{built}"
    );
    // Each is compiled from only what it reaches (chunk 8.1o3): the
    // kiosk holds the booking but not the office's sweeping, the office
    // the other way round.
    let kiosk_binary = fs::read(root.join("build/target/kiosk/kiosk")).expect("the kiosk");
    let office_binary = fs::read(root.join("build/target/office/office")).expect("the office");
    assert!(holds(&kiosk_binary, b"action book_repair"));
    assert!(!holds(&kiosk_binary, b"action sweep_up"));
    assert!(holds(&office_binary, b"action sweep_up"));
    assert!(!holds(&office_binary, b"action book_repair"));
    apply(&connection, &self::migrations(&root));

    // The kiosk books, waiting for its subscribers, but has no staff
    // route; it ticks, and runs no schedule.
    let (mut child, lines) = start(&root.join("build/target/kiosk/kiosk"), &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    stamped(&started, built, kiosk);
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let (status, body) = exchange(
        &address,
        "POST",
        "/repairs",
        r#"{"item":"toaster","symptom":"pops up before the bread browns"}"#,
    );
    assert!(status == 201 || status == 202, "{status}: {body}");
    let ticket: Value = serde_json::from_str(&body).expect("a ticket");
    let repair = ticket["id"].as_str().expect("its id").to_string();
    let (status, body) = exchange(&address, "GET", &format!("/staff/{repair}"), "");
    assert_eq!(status, 404, "{body}");
    std::thread::sleep(Duration::from_millis(2_500));
    assert_eq!(
        count(&connection, "jadpo_schedules"),
        0,
        "the kiosk ran a schedule"
    );
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert_eq!(next_after_failures(&lines, 30)["event"], "runtime.stopped");
    assert_eq!(ended(&mut child, 30), Some(0));

    // The office lists the repair's notes but doesn't book, and runs its
    // schedule each second.
    let (mut child, lines) = start(&root.join("build/target/office/office"), &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    stamped(&started, built, office);
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let (status, body) = exchange(&address, "GET", &format!("/staff/{repair}"), "");
    assert_eq!(status, 200, "{body}");
    let (status, body) = exchange(
        &address,
        "POST",
        "/repairs",
        r#"{"item":"lamp","symptom":"hums when it is switched on"}"#,
    );
    assert_eq!(status, 404, "{body}");
    let mut ran = 0;
    for _ in 0..80 {
        ran = count(&connection, "jadpo_schedule_runs");
        if ran > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(ran > 0, "the office ran no schedule");
    // Each tick its timer runs is logged, as `office tick` logs its one,
    // by the schedule's name (chunk 8.4c).
    let line = ticked(&lines, 30, |line| {
        line["ran"].as_array().is_some_and(|ran| !ran.is_empty())
    });
    stamped(&line, built, office);
    assert_eq!(line["ran"][0]["schedule"], "sweep", "{line}");
    assert_eq!(line["problems"], serde_json::json!([]), "{line}");
    assert_eq!(line["unbuilt"], serde_json::json!([]), "{line}");
    // A store the tick can't work in is logged too: here the table of
    // idempotency keys the hourly pass sweeps, gone for a moment, then made
    // due: a tick between the two the other way round would sweep it.
    rows(
        &connection,
        "ALTER TABLE jadpo_idempotency_keys RENAME TO jadpo_idempotency_keys_away",
    );
    rows(
        &connection,
        "UPDATE jadpo_housekeeping SET last_cleaned_at = NULL",
    );
    let line = ticked(&lines, 30, |line| {
        line["problems"]
            .as_array()
            .is_some_and(|problems| !problems.is_empty())
    });
    rows(
        &connection,
        "ALTER TABLE jadpo_idempotency_keys_away RENAME TO jadpo_idempotency_keys",
    );
    let problem = &line["problems"][0];
    assert_eq!(problem["problem"], "store_failed", "{line}");
    assert_eq!(problem["store"], "main", "{line}");
    assert!(
        problem["message"]
            .as_str()
            .is_some_and(|message| message.starts_with("`main` couldn't be ticked: ")),
        "{line}"
    );
    assert!(
        !line.to_string().contains(&url),
        "the log holds its address: {line}"
    );
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert_eq!(next_after_failures(&lines, 30)["event"], "runtime.stopped");
    assert_eq!(ended(&mut child, 30), Some(0));

    // Ticked by another scheduler (area 12, question 16; chunk 8.2g): the
    // office's server never ticks, and `office tick` runs one tick and
    // ends, as often as the build says.
    let app = fs::read_to_string(root.join("app.jadpo")).expect("read");
    let external = app.replace(
        "    events: {\n        store: main\n    }\n",
        "    events: {\n        store: main\n    }\n    schedules: {\n        trigger: ScheduleTrigger.external\n    }\n",
    );
    assert_ne!(app, external);
    fs::write(root.join("app.jadpo"), external).expect("written");
    let output = jadpo(&root, &["build", "office", "--json"]);
    let document: Value = serde_json::from_str(&output.stdout).expect("JSON");
    let built = &document["data"];
    let office = deployable(built, "office");
    assert_eq!(
        office["tick"],
        serde_json::json!({ "command": "build/target/office/office tick", "every_ms": 1000 }),
        "{built}"
    );
    let binary = root.join("build/target/office/office");
    let before = count(&connection, "jadpo_schedule_runs");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    assert_eq!(started["trigger"], "external", "{started}");
    std::thread::sleep(Duration::from_millis(2_500));
    assert_eq!(
        count(&connection, "jadpo_schedule_runs"),
        before,
        "the office's server ticked"
    );
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert_eq!(next_after_failures(&lines, 30)["event"], "runtime.stopped");
    assert_eq!(ended(&mut child, 30), Some(0));

    // A tick reads its settings as serving does.
    let (mut child, lines) = start_with(&binary, &["tick"], &[]);
    let failed = next(&lines, 30);
    assert_eq!(failed["event"], "runtime.startup_failed", "{failed}");
    assert_eq!(
        failed["problems"][0]["variable"], "DATABASE_URL",
        "{failed}"
    );
    assert_eq!(ended(&mut child, 30), Some(1));

    // One tick runs the schedule due, says so, and ends.
    let (mut child, lines) = start_with(&binary, &["tick"], &[("DATABASE_URL", url.as_str())]);
    let ticked = ticked(&lines, 60, |_| true);
    assert_eq!(ticked["event"], "runtime.ticked", "{ticked}");
    stamped(&ticked, built, office);
    assert_eq!(ticked["ran"][0]["schedule"], "sweep", "{ticked}");
    assert_eq!(ticked["ran"][0]["outcome"], "succeeded", "{ticked}");
    assert_eq!(ticked["problems"], serde_json::json!([]), "{ticked}");
    assert_eq!(ended(&mut child, 30), Some(0));
    assert_eq!(count(&connection, "jadpo_schedule_runs"), before + 1);

    // A database that takes the connection and never answers holds
    // neither a start nor a tick past SIGTERM (chunk 8.4d).
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port on this machine");
    let silent = format!(
        "postgres://app@127.0.0.1:{}/app",
        silent.local_addr().expect("its address").port()
    );
    for arguments in [&[][..], &["tick"][..]] {
        let (mut child, lines) = start_with(
            &binary,
            arguments,
            &[
                ("DATABASE_URL", silent.as_str()),
                ("HOST", "127.0.0.1"),
                ("PORT", "0"),
            ],
        );
        std::thread::sleep(Duration::from_millis(1_000));
        Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .expect("kill runs");
        let stopped = next(&lines, 5);
        assert_eq!(
            stopped["event"], "runtime.stopped",
            "{arguments:?}: {stopped}"
        );
        assert_eq!(ended(&mut child, 5), Some(0), "{arguments:?}");
    }

    // Anything else is no command.
    let (mut child, lines) = start_with(&binary, &["ticks"], &[]);
    let failed = next(&lines, 30);
    assert_eq!(
        failed["problems"][0]["problem"], "command_unknown",
        "{failed}"
    );
    assert_eq!(ended(&mut child, 30), Some(2));
}

#[cfg(unix)]
#[test]
fn a_deployable_carries_its_supported_locales_and_answers_what_dev_answers() {
    if !jadpo_test::live() {
        return;
    }
    let root = shop();
    let tested = run(&["test".to_string()], &Environment::empty().with_cwd(&root));
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);

    // `jadpo dev`, with every locale, answers first.
    let readers = ["en-GB", "fr-FR"];
    let body = |reader: &str| format!(r#"{{"reader":"{reader}"}}"#);
    let dev = super::http::Dev::start_without_database(&root);
    let expected: Vec<Value> = readers
        .iter()
        .map(|reader| {
            let reply = dev.send("POST", "/shown", &[], &body(reader));
            assert_eq!(reply.status, 200, "{reader}: {reply:?}");
            reply.json()
        })
        .collect();
    // Its limits, probed (chunk 8.4a): the interpreter's, which the
    // deployable's compiled code must match below.
    let dev_probed = probed(|method, path, body| {
        let reply = dev.send(method, path, &[], body);
        (reply.status, reply.body().to_string())
    });
    drop(dev);
    assert_eq!(expected[0]["weekday"], "Thursday", "{}", expected[0]);
    assert_eq!(expected[1]["weekday"], "jeudi", "{}", expected[1]);

    let cache = root.with_file_name("locale-shop-cache");
    // Builds are kept per copy of `jadpo`, so a cache CI restores holds an
    // earlier copy's folder beside this one's; start from this copy alone.
    let _ = fs::remove_dir_all(cache.join("jadpo/builds"));
    let output = run(
        &["build".to_string(), "--json".to_string()],
        &at(&root, &cache),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    // Each locale's failure wording for client apps is beside the API's
    // document, as the check wrote it (area 7).
    for locale in ["en_gb", "fr_fr"] {
        let name = format!("main.failures.{locale}.json");
        let checked = fs::read_to_string(root.join("build/openapi").join(&name)).expect(&name);
        assert_eq!(
            fs::read_to_string(root.join("build/target/app/openapi").join(&name)).ok(),
            Some(checked),
            "{name} is beside the binary"
        );
    }

    // The data it was built with, the one locale set in its cache, holds
    // English and French month names, and no other language's.
    let carried: Vec<PathBuf> = within(&cache.join("jadpo/builds"), 3)
        .into_iter()
        .filter(|folder| {
            folder
                .parent()
                .is_some_and(|parent| parent.ends_with("locales"))
        })
        .collect();
    assert_eq!(carried.len(), 1, "{carried:?}");
    // A cargo cache restore can leave the digest folder but prune mod.rs.
    // Build again against the same cargo target: repair must happen before
    // ICU4X's include! reads its generated data, not merely before export.
    fs::remove_file(carried[0].join("mod.rs")).expect("pruned locale module");
    let rebuilt = run(
        &["build".to_string(), "--json".to_string()],
        &at(&root, &cache),
    );
    assert_eq!(rebuilt.code, 0, "{}{}", rebuilt.stdout, rebuilt.stderr);
    assert!(carried[0].join("mod.rs").is_file());
    let months = fs::read_to_string(carried[0].join("datetime_names_month_gregorian_v1.rs.data"))
        .expect("the carried month names");
    for word in ["September", "septembre"] {
        assert!(months.contains(word), "{word} carried");
    }
    for word in ["septiembre", "settembre", "Oktober"] {
        assert!(!months.contains(word), "{word} not carried");
    }
    // Nor does the binary: Thursday is there in English and French, not
    // in German or Spanish.
    let binary = root.join("build/target/app/app");
    let bytes = fs::read(&binary).expect("the binary");
    for word in ["Thursday", "jeudi"] {
        assert!(holds(&bytes, word.as_bytes()), "{word} in the binary");
    }
    for word in ["Donnerstag", "jueves"] {
        assert!(!holds(&bytes, word.as_bytes()), "{word} not in the binary");
    }

    // It answers each reader exactly as `jadpo dev` did.
    let (mut child, lines) = start(&binary, &[("HOST", "127.0.0.1"), ("PORT", "0")]);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    for (reader, expected) in readers.iter().zip(&expected) {
        let (status, answer) = exchange(&address, "POST", "/shown", &body(reader));
        assert_eq!(status, 200, "{reader}: {answer}");
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        assert_eq!(&answer, expected, "{reader}");
    }
    // Its limits answer as `jadpo dev`'s did, on its workers' own stacks
    // (chunk 8.4a): a thousand frames of any of the walks, four hundred
    // inline functions, and a level more of each the `recursion_limit`
    // fault, logged as such, the server serving on; and work that never
    // waits stopped at its deadline, in loops and in inline functions.
    let deployable_probed = probed(|method, path, body| exchange(&address, method, path, body));
    let answers = |probed: &[Probed]| {
        probed
            .iter()
            .map(|(status, code, _)| (*status, code.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(answers(&deployable_probed), answers(&dev_probed));
    let mut limits = 0;
    while limits < 3 {
        let event = next(&lines, 30);
        if event["classification"] == "recursion_limit" {
            limits += 1;
        }
    }
    let (status, _) = exchange(&address, "POST", "/shown", &body("en-GB"));
    assert_eq!(status, 200, "it serves on");
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A route's and an API's own `rate_limit:`, in compiled code (chunk G4):
/// the deployable answers the requests `jadpo dev` answers, the same way
/// (`route_limits.rs`).
#[test]
fn a_deployable_counts_a_routes_own_limit_as_dev_does() {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/route-limits");
    super::route_limits::project_at(&root, &super::route_limits::native_application());
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/desk/desk");
    let (mut child, lines) = start(&binary, &[("HOST", "127.0.0.1"), ("PORT", "0")]);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    super::route_limits::answers_as_every_host_does(|method, path| {
        let (status, head, _) = exchanged(&address, method, path, "");
        (status, head)
    });
    // `rate_limit: none` (chunk B18): a thousand a minute, compiled.
    super::route_limits::takes_a_thousand_as_every_host_does(|method, path| {
        let (status, head, _) = exchanged(&address, method, path, "");
        (status, head)
    });
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A journey's page (area 22, "Who sees what"; chunk PG6) compiled: each
/// person reads what they read on `jadpo dev` (`drawn_people.rs`).
#[test]
fn a_deployable_draws_a_page_for_each_person() {
    if !jadpo_test::live() {
        return;
    }
    let root = super::drawn_people::built("deployable/pages", "native");
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    // Its pages have a script, which no feature gives one yet (chunk PG8).
    let build = at(&root, &shared_cache()).with_page_script(&["ClaimMoney"]);
    let output = run(&["build".to_string(), "--json".to_string()], &build);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("pages").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &root.join("build/target/claims/claims"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    super::drawn_people::reads_as_on_every_host(
        &format!("http://{address}"),
        &|method, path, headers, body| {
            let (status, _, text) = exchanged_with(address, method, path, headers, body);
            (status, text)
        },
        &|sql| super::drawn_people::changed(&url, sql),
    );
    let get = |path: &str| exchanged_with(address, "GET", path, &[], "");
    let (_, head, html) = get(super::drawn_people::PAGE);
    super::page_script::has_it(&html, &head, &get);
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// General pages (area 22; chunk PG7) compiled: a list is searched and
/// walked as on `jadpo dev` (`drawn_lists.rs`).
#[test]
fn a_deployable_draws_a_list() {
    if !jadpo_test::live() {
        return;
    }
    let root = super::drawn_people::built_from(
        "deployable/lists",
        &super::drawn_lists::files(Some("native")),
    );
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("lists").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &root.join("build/target/recipes/recipes"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    super::drawn_lists::a_recipe_is_found_and_cooked(
        &format!("http://{address}"),
        &|method, path, headers, body| {
            let (status, _, text) = exchanged_with(address, method, path, headers, body);
            (status, text)
        },
        &|sql| super::drawn_people::changed(&url, sql),
    );
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// Choices that depend on an earlier answer, and an agreed price (area 22;
/// chunk PG10) compiled: a coat is bought as on `jadpo dev`
/// (`drawn_choices.rs`).
#[test]
fn a_deployable_sells_a_coat() {
    if !jadpo_test::live() {
        return;
    }
    let root = super::drawn_people::built_from(
        "deployable/choices",
        &super::drawn_choices::files(Some("native")),
    );
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("choices").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &root.join("build/target/coats/coats"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    super::drawn_choices::a_coat_is_chosen_and_bought(
        &format!("http://{address}"),
        &|method, path, headers, body| {
            let (status, _, text) = exchanged_with(address, method, path, headers, body);
            (status, text)
        },
    );
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// An app's own component (area 22; chunk PG8) compiled: a board is drawn
/// and its errands moved as on `jadpo dev` (`components.rs`).
#[test]
fn a_deployable_draws_a_component() {
    if !jadpo_test::live() {
        return;
    }
    let root = super::drawn_people::built_from(
        "deployable/components",
        &super::components::files(Some("native")),
    );
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("components").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &root.join("build/target/errands/errands"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    let origin = format!("http://{address}");
    let send: super::components::Send<'_> =
        &|method, path, headers, body| exchanged_with(address, method, path, headers, body);
    super::components::a_board_is_drawn_and_its_errands_are_moved(&origin, send, &|sql| {
        super::drawn_people::changed(&url, sql);
    });
    super::components::a_call_too_large_is_answered_as_one(&origin, send);
    super::components::a_journey_and_a_long_list_have_components(&origin, send, &|sql| {
        super::drawn_people::changed(&url, sql);
    });
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A picture of each record (area 22, "Photos"), compiled, from a store
/// with an address of its own (`drawn_photos.rs`).
#[test]
fn a_deployable_shows_pictures() {
    if !jadpo_test::live() {
        return;
    }
    let root = super::drawn_people::built_from(
        "deployable/photos",
        &super::drawn_photos::files(true, Some("native")),
    );
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("photos").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let s3 = crate::support::fake_s3::FakeS3::start(
        super::drawn_photos::BUCKET,
        super::drawn_photos::KEY_ID,
        super::drawn_photos::SECRET,
    );
    let host = s3.address();
    let [site, at, key_id, secret] = super::drawn_photos::settings(&host);
    let (mut child, lines) = start(
        &root.join("build/target/gallery/gallery"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            site,
            at,
            key_id,
            secret,
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    let send: super::components::Send<'_> =
        &|method, path, headers, body| exchanged_with(address, method, path, headers, body);
    super::drawn_photos::each_page_shows_its_picture(
        send,
        &|sql| super::drawn_people::changed(&url, sql),
        Some(&host),
        &format!("http://{address}"),
    );
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A file sent from a page (area 22, "Sending a file"; chunk PG14),
/// compiled, to a store on S3 (`drawn_files.rs`).
#[test]
fn a_deployable_takes_a_file_from_a_page() {
    if !jadpo_test::live() {
        return;
    }
    let root = super::drawn_people::built_from(
        "deployable/files",
        &super::drawn_files::files(Some("native")),
    );
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server
        .create_database("page_files_built")
        .expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let s3 = crate::support::fake_s3::FakeS3::start(
        super::drawn_photos::BUCKET,
        super::drawn_photos::KEY_ID,
        super::drawn_photos::SECRET,
    );
    let host = s3.address();
    let [_, at, key_id, secret] = super::drawn_photos::settings(&host);
    let (mut child, lines) = start(
        &root.join("build/target/club/club"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            at,
            key_id,
            secret,
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    let send: super::components::Send<'_> =
        &|method, path, headers, body| exchanged_with(address, method, path, headers, body);
    super::drawn_files::a_file_is_sent_to_s3(send, &format!("http://{address}"), &s3);
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A shop's pages, as an app of its own is told them, compiled: it does all
/// a customer does with no browser (`phone_apps.rs`).
#[test]
fn a_deployable_serves_an_app_of_its_own() {
    if !jadpo_test::live() {
        return;
    }
    let mail = crate::support::fake_smtp::FakeSmtp::start();
    let root = super::drawn_people::built_from(
        "deployable/phone_app",
        &super::phone_apps::files("native", mail.port),
    );
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("phone_app").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &root.join("build/target/shop/shop"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            ("SITE", super::phone_apps::SITE),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    super::phone_apps::a_customer_does_it_all(
        &|method, path, headers, body| exchanged_with(address, method, path, headers, body),
        &mail,
        &url,
    );
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
    // The token is only ever in the answer that gave it.
    let logged: Vec<Value> = lines.iter().collect();
    assert!(!logged.is_empty());
    for line in logged {
        assert!(!line.to_string().contains("jadpo_token_"), "{line}");
    }
}

/// Signing in from a page (area 22; chunk PG6b) compiled: an expense claim
/// goes from its form to its end (`drawn_sign_in.rs`).
#[test]
fn a_deployable_signs_people_in_from_a_page() {
    if !jadpo_test::live() {
        return;
    }
    let mail = crate::support::fake_smtp::FakeSmtp::start();
    let root = super::drawn_people::built_from(
        "deployable/signing_in",
        &super::drawn_sign_in::files("native", mail.port),
    );
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("signing_in").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &root.join("build/target/claims/claims"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            ("SITE", super::drawn_sign_in::SITE),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    super::drawn_sign_in::a_claim_reaches_its_end(
        &|method, path, headers, body| exchanged_with(address, method, path, headers, body),
        &mail,
        &url,
    );
    // None of its pages needs a script, so it holds none.
    let get = |path: &str| exchanged_with(address, "GET", path, &[], "");
    let (_, head, html) = get("/sign-in");
    super::page_script::has_none(&html, &head, &get);
    let program = std::fs::read(root.join("build/target/claims/claims")).expect("the program");
    let script = jadpo_runtime::http::SCRIPT.as_bytes();
    let line = &script[..64];
    assert!(!program.windows(line.len()).any(|held| held == line));
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// What goes wrong on a page compiled (area 17, "A page's report"; chunk
/// PG12): the workshop of `page_reports.rs`, its requests sent at once so
/// several worker threads answer some, logs each fault's report once.
#[test]
fn a_deployable_reports_each_fault_on_a_page_once() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/page_reports");
    super::sockets::write_at(&root, &super::page_reports::deployed_files("native"));
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("page_reports").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    super::drawn_people::changed(&url, &super::page_reports::repairs());
    let (mut child, lines) = start(
        &root.join("build/target/workshop/workshop"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    // Eight at once of each, one kind after another.
    for (method, path, body) in super::page_reports::going_wrong() {
        std::thread::scope(|scope| {
            for sender in 0..8 {
                let (address, path) = (&address, &path);
                scope.spawn(move || {
                    let origin = format!("http://{address}");
                    let headers = [
                        ("Host", address.as_str()),
                        ("Origin", origin.as_str()),
                        ("Content-Type", "application/x-www-form-urlencoded"),
                    ];
                    // Eight people's, not one sent eight times.
                    let body = body.replace("typed-key-", &format!("typed-key-{sender}-"));
                    let (status, _, text) = exchanged_with(address, method, path, &headers, &body);
                    assert_eq!(status, 500, "{method} {path}: {text}");
                });
            }
        });
    }
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
    let logged: Vec<Value> = lines.iter().collect();
    let text = super::page_reports::log_text(&logged);
    super::page_reports::says_nothing_private(&text);
    let reports = super::page_reports::reports(&logged);
    assert_eq!(reports.len(), 4, "{reports:#?}");
    super::page_reports::says_what_was_done(&reports);
    let failed: Vec<Value> = logged
        .into_iter()
        .filter(|event| event["event"] == "operation.failed")
        .collect();
    assert_eq!(failed.len(), 32);
    super::page_reports::events_name_the_route(&root, &failed, &reports);
    super::page_reports::captured_from_event(&failed[0]);
    super::page_reports::replays_each(&root, &reports, &text);
}

/// Analytics compiled (area 16, "Analytics"; chunk AN1): with nothing written
/// but the line, a deployable keeps what it answered, after it answered.
#[test]
fn a_deployable_keeps_what_it_answered() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/analytics");
    super::sockets::write_at(&root, &super::analytics::deployed_files("native"));
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("analytics").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    super::drawn_people::changed(&url, &super::page_reports::repairs());
    let (mut child, lines) = start(
        &root.join("build/target/workshop/workshop"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    for (method, path) in super::analytics::asked() {
        let mut headers = vec![("Host", address)];
        headers.extend(super::analytics::ASKED_WITH);
        let (status, _, text) = exchanged_with(address, method, &path, &headers, "");
        assert_eq!(status, 200, "{method} {path}: {text}");
    }
    super::analytics::kept_by_a_deployable(&url);
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A button that leaves for a payment site (area 22, "Leaving for another
/// site"; chunk PG11), compiled: as on `jadpo dev` (`drawn_payments.rs`).
#[test]
fn a_deployable_takes_someone_to_pay_and_back() {
    use super::drawn_payments::{
        Answered, PAY_KEY, PAY_SECRET, PAY_SITE, Till, built, header, pays_as_on_every_host,
    };
    if !jadpo_test::live() {
        return;
    }
    let till = Till::start();
    let root = built("deployable/payments", "native");
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("payments").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &root.join("build/target/shop/shop"),
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            ("PAY_HOST", till.url()),
            ("PAY_KEY", PAY_KEY),
            ("PAY_SITE", PAY_SITE),
            ("PAY_WEBHOOK_SECRET", PAY_SECRET),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("its address");
    pays_as_on_every_host(
        &format!("http://{address}"),
        &|method, path, headers, body| {
            let (status, head, body) = exchanged_with(address, method, path, headers, body);
            Answered {
                status,
                location: header(&head, "location"),
                policy: header(&head, "content-security-policy"),
                body,
            }
        },
        &till,
        &|sql| super::drawn_people::changed(&url, sql),
    );
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// Channels on a native deployable (area 12, "Channels"; chunk WS2): two
/// servers of one compiled deployable on one database, a lamp's socket
/// held by one and its commands switched on the other, do what `jadpo dev`
/// does in `channels.rs`: the command reaches that lamp's socket only, a
/// switch that rolled back sends nothing, a command too long for `NOTIFY`
/// comes from its row, another hub is refused the socket and a hub that
/// gives its lamp away has the socket closed with 1008 within a minute.
/// Each logs when the connection it listens on drops.
#[test]
fn two_servers_on_one_database_send_a_lamp_its_commands() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/channels");
    let mut files = super::channels::files(super::channels::NATIVE_APPLICATION);
    files.push(("config.jadpo", super::sockets::NATIVE_CONFIG.to_string()));
    super::sockets::write_at(&root, &files);
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/app/app");
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("channels").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let mut servers = Vec::new();
    for _ in 0..2 {
        let (child, lines) = start(
            &binary,
            &[
                ("DATABASE_URL", url.as_str()),
                ("HOST", "127.0.0.1"),
                ("PORT", "0"),
            ],
        );
        let started = next(&lines, 60);
        assert_eq!(started["event"], "runtime.started", "{started}");
        let address = started["address"]
            .as_str()
            .expect("its address")
            .to_string();
        servers.push((child, address, lines));
    }
    super::channels::lamps_hear_their_commands(&servers[0].1, &servers[1].1);
    // The connection each listens on is dropped, which each logs.
    assert!(super::channels::stop_listening(&url) > 0);
    for (_, _, lines) in &servers {
        let line = loop {
            let line = next(lines, 30);
            if line["event"] == "channels.listen_failed" {
                break line;
            }
        };
        assert_eq!(line["connection"], "main", "{line}");
    }
    for (mut child, ..) in servers {
        let stopped = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .expect("kill runs");
        assert!(stopped.success());
        assert_eq!(ended(&mut child, 30), Some(0));
    }
}

/// WebSocket routes on a native deployable (area 7, "WebSockets"; chunk
/// WS1): compiled, the hubs of `sockets.rs` do what they do on `jadpo
/// dev`, a device signing in with its key, its report answered, its
/// repeat answered the same and its socket closed with 1008 within a
/// minute of the key's revocation, its `opened:` and `closed:` marking the
/// lamp online and offline. Told to stop, the server closes an open socket
/// with 1001, runs its `closed:` within the drain, and exits.
#[test]
fn a_deployable_holds_websockets_and_closes_them_when_it_stops() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/sockets");
    let mut files = super::sockets::files(super::sockets::NATIVE_APPLICATION);
    files.push(("config.jadpo", super::sockets::NATIVE_CONFIG.to_string()));
    super::sockets::write_at(&root, &files);
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/app/app");
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("sockets").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let (mut child, lines) = start(
        &binary,
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    super::sockets::a_device_reports_repeats_and_is_closed_once_revoked(&address);

    // The drain: an open socket is closed with 1001, and the server exits.
    let (bearer, lamp) = super::sockets::hub_and_lamp(&address, "Kitchen");
    let mut live = crate::support::socket::open(
        &address,
        &format!("/lamps/{lamp}/live"),
        &[("authorization", &bearer)],
    )
    .unwrap_or_else(|answer| panic!("{answer:?}"));
    assert_eq!(
        live.ask(r#"{"id": "k-1", "data": {"on": true}}"#)["type"],
        "reply"
    );
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(
        live.next(),
        crate::support::socket::Frame::Close(1001, "going_away".to_string())
    );
    assert_eq!(ended(&mut child, 30), Some(0));
    // Its `closed:` ran before the server exited.
    assert_eq!(
        rows(
            &url,
            &format!("SELECT online::text, closes, last_close FROM lamp WHERE id = '{lamp}'")
        ),
        [["false", "1", "1001"]]
    );
}

/// The `telemetry:` section on a native deployable (area 16, "Telemetry";
/// chunk O1): compiled, the greeter of `telemetry.rs` sends the collector
/// double on this machine what `jadpo dev --export-telemetry` sends it,
/// interpreted, carrying no value from its requests. Then the collector
/// goes down (chunk O6): every request is answered, the payloads are kept
/// on disk below `JADPO_TELEMETRY_BUFFER`, and they are sent once it is
/// back.
#[test]
fn a_deployable_sends_spans_metrics_and_logs_to_the_collector() {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/telemetry");
    super::telemetry::project_at(&root, super::telemetry::APPLICATION);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/app/app");
    let collector = super::telemetry::Collector::start();
    let buffer = target.join(format!("telemetry-unsent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&buffer);
    let (mut child, lines) = start(
        &binary,
        &[
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            ("COLLECTOR", collector.address.as_str()),
            ("JADPO_TELEMETRY_BUFFER", &buffer.to_string_lossy()),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    super::telemetry::reaches_the_collector(&collector, |method, path, headers, body| {
        exchanged_with(&address, method, path, headers, body).0
    });
    let resource = collector.received();
    let traces = resource
        .iter()
        .find(|one| one.path == "/v1/traces")
        .expect("a trace");
    assert!(traces.body.contains("\"jadpo.target\""), "{}", traces.body);
    assert!(traces.body.contains("\"native\""), "{}", traces.body);
    super::telemetry::outlasts_an_outage(
        &collector,
        Some(&buffer),
        |method, path, headers, body| exchanged_with(&address, method, path, headers, body).0,
    );
    let _ = std::fs::remove_dir_all(&buffer);
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// Background work in telemetry on a native deployable (area 16, "What is
/// sent"; area 12, "Watching schedules"; chunk O7): compiled, the household
/// of `background_telemetry.rs`, ticked by its `tick` command as another
/// scheduler would, sends the collector double on this machine its
/// schedules' runs, its delivery, the tick's metrics and its alert before
/// each tick ends, carrying no value from its data.
#[test]
fn a_deployable_s_tick_sends_its_background_work_to_the_collector() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/background-telemetry");
    super::background_telemetry::project_at(&root, super::background_telemetry::NATIVE);
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/app/app");
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("background").expect("a database");
    apply(&database, &migrations(&root));
    let url = as_url(&database);
    let collector = super::telemetry::Collector::start();
    let buffer = target.join(format!("background-unsent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&buffer);
    let settings = [
        ("DATABASE_URL", url.as_str()),
        ("COLLECTOR", collector.address.as_str()),
        ("JADPO_TELEMETRY_BUFFER", &buffer.to_string_lossy()),
    ];
    super::background_telemetry::reaches_the_collector(&collector, &database, &url, || {
        let (mut child, lines) = start_with(&binary, &["tick"], &settings);
        let line = ticked(&lines, 60, |_| true);
        assert_eq!(line["problems"], serde_json::json!([]), "{line}");
        assert_eq!(ended(&mut child, 30), Some(0));
    });
    let _ = std::fs::remove_dir_all(&buffer);
}

/// Path IDs on a native deployable (area 16, "Path IDs"; chunk E1):
/// compiled, the lobby of `path_ids.rs` sends each request's path and
/// key on its root span, and `jadpo path` draws each against the
/// deployable's build what it draws against `jadpo dev`'s, the same way
/// with the same key. Set to record its failing requests (area 17,
/// "Replaying a production request"; chunk E1b), it logs the refusal of
/// nobody as `request.recorded`, and not the welcomes, and `jadpo replay`
/// runs that request on this machine with the same status, code and path.
#[test]
fn a_deployable_s_paths_draw_as_jadpo_dev_s_do() {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/path-ids");
    // Only this run's domains: a source kept from an earlier run would
    // add its routes.
    let _ = fs::remove_dir_all(root.join("domains"));
    super::path_ids::project_at(&root, super::path_ids::SENDING);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/app/app");
    let collector = super::telemetry::Collector::start();
    let (mut child, lines) = start(
        &binary,
        &[
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            ("COLLECTOR", collector.address.as_str()),
            (jadpo_runtime::recording::VARIABLE, "true"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let mut ids = Vec::new();
    for (name, status, _) in super::path_ids::REQUESTS {
        let (answered, head, _) = exchanged_with(
            &address,
            "POST",
            "/lobby",
            &[],
            &format!("{{\"name\": \"{name}\"}}"),
        );
        assert_eq!(answered, status, "{name}");
        let id = head
            .lines()
            .find_map(|line| {
                let (header, value) = line.split_once(':')?;
                header
                    .eq_ignore_ascii_case("x-request-id")
                    .then(|| value.trim().to_string())
            })
            .expect("a request id");
        ids.push(id);
    }
    let received = collector.wait_for(|received| {
        let payloads: Vec<Value> = received
            .iter()
            .filter(|one| one.path == "/v1/traces")
            .filter_map(|one| serde_json::from_str(&one.body).ok())
            .collect();
        super::path_ids::roots(&payloads).len() >= 3
    });
    let payloads: Vec<Value> = received
        .iter()
        .filter(|one| one.path == "/v1/traces")
        .filter_map(|one| serde_json::from_str(&one.body).ok())
        .collect();
    let build = payloads[0]["resourceSpans"][0]["resource"]["attributes"]
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|attribute| attribute["key"] == "jadpo.build")
        })
        .and_then(|attribute| attribute["value"]["stringValue"].as_str())
        .expect("the build")
        .to_string();
    assert!(build.starts_with("b_"), "{build}");
    let paths = super::path_ids::paths_of(&super::path_ids::roots(&payloads), &ids);
    super::path_ids::each_draws_its_way(&root, &build, &paths);
    // Read against `jadpo dev`'s build, whose route table is the same,
    // each number is the way the interpreter records, with the same key.
    for (path, key) in &paths {
        let (code, out, err) = super::path_ids::jadpo(&root, &["path", "dev", path, "--json"]);
        assert_eq!(code, 0, "{out}{err}");
        let document: Value = serde_json::from_str(&out).expect("JSON");
        assert_eq!(document["data"]["key"], key.as_str(), "{out}");
    }
    // The refusal of nobody alone is recorded, and replays as it went.
    let mut logged = Vec::new();
    while let Ok(event) = lines.recv_timeout(Duration::from_secs(2)) {
        logged.push(event);
    }
    let recorded: Vec<&Value> = logged
        .iter()
        .filter(|event| event["event"] == "request.recorded")
        .collect();
    assert_eq!(recorded.len(), 1, "{logged:#?}");
    assert_eq!(recorded[0]["request_id"], ids[2].as_str(), "{logged:#?}");
    assert_eq!(recorded[0]["build"], build.as_str(), "{logged:#?}");
    let log: String = logged.iter().map(|event| format!("{event}\n")).collect();
    fs::write(root.join("production.log"), log).expect("the log");
    let (code, out, err) = super::path_ids::jadpo(&root, &["replay", "production.log", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let document: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(document["data"]["same"], true, "{out}");
    assert_eq!(
        document["data"]["replayed"]["key"],
        paths[2].1.as_str(),
        "{out}"
    );
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A webhook's path on a native deployable (area 16, "Path IDs"; chunk
/// E1c): compiled, the shop of `webhooks.rs` sends Acme Pay's signed
/// payment and a forged one each on its payments connection's path, the
/// runtime's own answer with none of the app's code, which `jadpo path`
/// draws against the deployable's build as against `jadpo dev`'s, with
/// the same key the interpreter gives there.
#[test]
fn a_deployable_s_webhook_carries_its_connections_path() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/webhook-paths");
    let _ = fs::remove_dir_all(root.join("domains"));
    for (path, text) in super::webhooks::files() {
        let text = match path.as_str() {
            // Its records' database named, which a deployable reads its
            // address for, and its telemetry sent to the collector.
            "app.jadpo" => text
                .replacen(
                    "application {\n",
                    "application {\n    telemetry: {\n        endpoint: config.collector\n    }\n",
                    1,
                )
                .replacen(
                    "    connections: {\n",
                    "    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n",
                    1,
                ),
            "config.jadpo" => text.replacen(
                "config {\n",
                "config {\n    collector: Url\n    database_url: PostgresUrl\n",
                1,
            ),
            _ => text,
        };
        let at = root.join(&path);
        fs::create_dir_all(at.parent().expect("a folder")).expect("folders");
        if fs::read_to_string(&at).ok().as_deref() != Some(text.as_str()) {
            fs::write(&at, text).expect("written");
        }
    }
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/app/app");
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server.create_database("webhook_paths").expect("a database");
    apply(&connection, &migrations(&root));
    let url = as_url(&connection);
    let collector = super::telemetry::Collector::start();
    let (mut child, lines) = start(
        &binary,
        &[
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
            ("DATABASE_URL", url.as_str()),
            ("COLLECTOR", collector.address.as_str()),
            ("PAYMENTS_KEY", "key_test"),
            ("PAYMENTS_ENVIRONMENT", "sandbox"),
            ("PAYMENTS_WEBHOOK_SECRET", super::webhooks::PAY_SECRET),
            ("MAIL_KEY", "key_test"),
            ("MAIL_ADDRESS", "https://mail.example"),
            ("MAIL_WEBHOOK_SECRET", super::webhooks::MAIL_SECRET),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs();
    let body = super::webhooks::payment("evt_native", "pi_native", now as i64);
    let signed = |secret: &str| {
        let mac = super::webhooks::hmac(secret.as_bytes(), format!("{now}.{body}").as_bytes());
        format!("t={now},v1={}", super::webhooks::hex(&mac))
    };
    let mut ids = Vec::new();
    for (secret, status) in [
        (super::webhooks::PAY_SECRET, 204),
        ("whsec_someone_else", 401),
    ] {
        let signature = signed(secret);
        let (answered, head, _) = exchanged_with(
            &address,
            "POST",
            "/webhooks/payments",
            &[("Stripe-Signature", signature.as_str())],
            &body,
        );
        assert_eq!(answered, status, "{head}");
        let id = head
            .lines()
            .find_map(|line| {
                let (header, value) = line.split_once(':')?;
                header
                    .eq_ignore_ascii_case("x-request-id")
                    .then(|| value.trim().to_string())
            })
            .expect("a request id");
        ids.push(id);
    }
    let received = collector.wait_for(|received| {
        let payloads: Vec<Value> = received
            .iter()
            .filter(|one| one.path == "/v1/traces")
            .filter_map(|one| serde_json::from_str(&one.body).ok())
            .collect();
        super::path_ids::roots(&payloads).len() >= 2
    });
    let payloads: Vec<Value> = received
        .iter()
        .filter(|one| one.path == "/v1/traces")
        .filter_map(|one| serde_json::from_str(&one.body).ok())
        .collect();
    let build = payloads[0]["resourceSpans"][0]["resource"]["attributes"]
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|attribute| attribute["key"] == "jadpo.build")
        })
        .and_then(|attribute| attribute["value"]["stringValue"].as_str())
        .expect("the build")
        .to_string();
    let paths = super::path_ids::paths_of(&super::path_ids::roots(&payloads), &ids);
    // Kept or forged, the same way: the runtime's own answer.
    assert_eq!(paths[0], paths[1]);
    for build in [build.as_str(), "dev"] {
        let (code, out, err) =
            super::path_ids::jadpo(&root, &["path", build, &paths[0].0, "--json"]);
        assert_eq!(code, 0, "{out}{err}");
        let document: Value = serde_json::from_str(&out).expect("JSON");
        assert_eq!(document["data"]["key"], paths[0].1.as_str(), "{out}");
        assert_eq!(
            document["data"]["route"]["id"], "route POST /webhooks/payments",
            "{out}"
        );
    }
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// Two servers counting their rate limits in one Redis store (area 16,
/// "Where the counts are kept"; chunk Q8): the requests of
/// `route_limits.rs` sent to each in turn get the answers one server gives,
/// since they share one count, here in the Redis double and then in a real
/// Redis server when the run has one.
#[test]
fn two_deployables_share_one_count_in_redis() {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/route-limits-redis");
    super::route_limits::redis_project_at(&root, "native");
    jadpo(&root, &["records", "update"]);
    jadpo(&root, &["build", "--json"]);
    let binary = root.join("build/target/desk/desk");
    let double = jadpo_drivers::redis::testing::TcpDouble::start(
        jadpo_drivers::redis::testing::Double::signing_in(None, "desk"),
    );
    let real = jadpo_drivers::redis::testing::real(2);
    let mut stores = vec![("the double", double.url(Some("desk")))];
    stores.extend(real.iter().map(|real| ("real Redis", real.url.clone())));
    for (store, url) in stores {
        let servers: Vec<_> = (0..2)
            .map(|_| {
                let (child, lines) = start(
                    &binary,
                    &[("HOST", "127.0.0.1"), ("PORT", "0"), ("REDIS_URL", &url)],
                );
                let started = next(&lines, 60);
                assert_eq!(started["event"], "runtime.started", "{store}: {started}");
                let address = started["address"]
                    .as_str()
                    .expect("its address")
                    .to_string();
                (child, lines, address)
            })
            .collect();
        let turn = std::cell::Cell::new(0);
        super::route_limits::answers_as_every_host_does(|method, path| {
            let (_, _, address) = &servers[turn.get() % 2];
            turn.set(turn.get() + 1);
            let (status, head, _) = exchanged(address, method, path, "");
            (status, head)
        });
        for (mut child, lines, _) in servers {
            let stopped = Command::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .status()
                .expect("kill runs");
            assert!(stopped.success());
            assert_eq!(ended(&mut child, 30), Some(0));
            let logged: Vec<Value> = lines.try_iter().collect();
            assert!(
                logged
                    .iter()
                    .all(|event| event["event"] != "rate_limits.fallback"),
                "{store}: the store counted every request: {logged:?}"
            );
        }
    }
    let keys = double.keys();
    assert!(
        !keys.is_empty()
            && keys
                .iter()
                .all(|key| key.starts_with(jadpo_drivers::redis::RATE_LIMIT_PREFIX)),
        "{keys:?}"
    );
}

/// A refused magic link or address check says which limit it was over, as
/// on `jadpo dev` (`generated_limits.rs`): `generate_routes`' own routes,
/// and the app's own routes over the same operations.
#[test]
fn a_deployable_says_a_generated_routes_limit_as_dev_does() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let base = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/generated-limits");
    type Files = fn(&Path) -> Vec<(String, String)>;
    let projects: [(&str, Files); 2] = [
        ("generated", super::generated_limits::generated_files),
        ("own", super::generated_limits::own_files),
    ];
    for (name, files) in projects {
        let root = base.join(name);
        let vault = base.join(format!("{name}-vault"));
        let files = super::generated_limits::with_a_database_setting(files(&vault));
        super::generated_limits::write_all(&root, &files);
        // Made afresh each run, so a cached project's old migration can't
        // disagree with what this test has since gained.
        let _ = fs::remove_dir_all(root.join("database"));
        jadpo(&root, &["migrate", "new", "initial"]);
        jadpo(&root, &["records", "update"]);
        let built = run(
            &["build".to_string(), "--json".to_string()],
            &at(&root, &shared_cache()),
        );
        assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
        let server = jadpo_test::postgres::Server::start().expect("a server");
        let connection = server
            .create_database(&format!("limits_{name}"))
            .expect("a database");
        apply(&connection, &migrations(&root));
        let url = as_url(&connection);
        let settings = [
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ];
        let binary = root.join("build/target/app/app");
        let (mut child, lines) = start(&binary, &settings);
        let started = next(&lines, 60);
        assert_eq!(started["event"], "runtime.started", "{started}");
        let address = started["address"]
            .as_str()
            .expect("its address")
            .to_string();
        let send = |method: &str, path: &str, body: &str| {
            let headers = [("Origin", "https://notes.example")];
            let (status, head, _) = exchanged_with(&address, method, path, &headers, body);
            (status, head)
        };
        if name == "own" {
            super::generated_limits::own_routes_say_their_limit(send);
        } else {
            super::generated_limits::generated_routes_say_their_limit(send);
            super::generated_limits::file_addresses_say_their_limit(send);
        }
        terminate(&child);
        assert_eq!(ended(&mut child, 30), Some(0));
    }
}

/// The folders `depth` levels below `folder`, but those whose names start
/// with a dot.
fn within(folder: &Path, depth: usize) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.expect("an entry").path();
        let hidden = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with('.'));
        if !path.is_dir() || hidden {
            continue;
        }
        if depth == 1 {
            found.push(path);
        } else {
            found.extend(within(&path, depth - 1));
        }
    }
    found
}

/// A small project whose one route greets with `words`, written at `name`
/// beside the other projects, its API's record brought up to date.
fn greeter(name: &str, words: &str) -> PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable")
        .join(name);
    let action = format!(
        "use greeting/types {{ Hello, Words }}\n\n/// Greets whoever asks.\naction greet() -> Hello {{\n    return Hello {{\n        words: Words(\"{words}\")\n    }}\n}}\n"
    );
    let files = [
        ("app.jadpo", "application {}\n"),
        (
            "policy.jadpo",
            "use greeting\n\npolicy {\n    actions: {\n        greeting.greet: [Access.public]\n    }\n}\n",
        ),
        (
            "domains/greeting/types/words.jadpo",
            "/// What the greeting says.\ntype Words = Text {}\n",
        ),
        (
            "domains/greeting/types/hello.jadpo",
            "use greeting/types { Words }\n\n/// A greeting.\ntype Hello = Output {\n    words: Words\n}\n",
        ),
        ("domains/greeting/actions/greet.jadpo", action.as_str()),
        (
            "domains/greeting/routes/greeting.jadpo",
            "use greeting/types { Hello }\nuse greeting/actions { greet }\n\n/// The greeting.\nroutes Greeting {\n    prefix: /greeting\n\n    /// Greets.\n    POST / {\n        authentication: RouteAuthentication.none\n        output: Hello\n        run: greet()\n    }\n}\n",
        ),
    ];
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        if fs::read_to_string(&path).ok().as_deref() != Some(text) {
            fs::write(&path, text).expect("written");
        }
    }
    jadpo(&root, &["records", "update"]);
    root
}

/// The runtime's libraries in the shared cache's native targets, each
/// with when it was written.
fn runtime_libraries() -> Vec<(PathBuf, std::time::SystemTime)> {
    let mut found = Vec::new();
    for target in within(&shared_cache().join("jadpo/builds"), 3) {
        let deps = target.join("release/deps");
        let native = target
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("native-"));
        let Ok(entries) = fs::read_dir(&deps) else {
            continue;
        };
        if !native {
            continue;
        }
        for entry in entries {
            let path = entry.expect("an entry").path();
            let name = path.file_name().expect("a name").to_string_lossy();
            if name.starts_with("libjadpo_runtime-") && name.ends_with(".rlib") {
                let written = fs::metadata(&path)
                    .and_then(|meta| meta.modified())
                    .expect("a time");
                found.push((path, written));
            }
        }
    }
    found
}

/// Two projects built into one cache share one build of the runtime
/// (chunk 8.4g; docs/compiler-runtime.md §2.5, "Keeping rustc time
/// down"): the second compiles none of what the first compiled of it,
/// neither keeps a target or locale data of its own, and each binary
/// holds its own greeting, never the other's, however their builds
/// alternate, though both build a deployable `app` from packages of the
/// same names; and neither binary holds its project's path or the
/// cache's, so where a project is built doesn't change what it builds.
#[cfg(unix)]
#[test]
fn projects_share_one_build_of_the_runtime_and_never_each_others_program() {
    if !jadpo_test::live() {
        return;
    }
    let one = greeter("greeter-one", "Hello from one");
    let two = greeter("greeter-two", "Hello from two");
    jadpo(&one, &["build"]);
    let compiled = runtime_libraries();
    assert!(!compiled.is_empty(), "the runtime compiled in the cache");
    jadpo(&two, &["build"]);
    let after = runtime_libraries();
    for library in &compiled {
        assert!(after.contains(library), "{library:?} compiled again");
    }
    // The first again, changing nothing: its program is the one the
    // other's build didn't leave behind.
    jadpo(&one, &["build"]);
    let cache = shared_cache();
    for (root, own, other) in [
        (&one, "Hello from one", "Hello from two"),
        (&two, "Hello from two", "Hello from one"),
    ] {
        for leftover in ["build/rust/target", "build/rust/cldr"] {
            assert!(!root.join(leftover).exists(), "{leftover} kept");
        }
        let binary = fs::read(root.join("build/target/app/app")).expect("the binary");
        assert!(holds(&binary, own.as_bytes()), "{own} in its binary");
        assert!(!holds(&binary, other.as_bytes()), "{other} in its binary");
        for folder in [root.as_path(), cache.as_path()] {
            let path = folder.to_string_lossy();
            assert!(!holds(&binary, path.as_bytes()), "{path} in its binary");
        }
    }
}

/// A role with no background runners can own hourly cleanup, so its
/// compiled plan must retain every store's history independently of bodies.
#[test]
fn a_pruned_deployable_cleans_schedule_and_batch_history_before_the_jobs_role() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/cleanup-roles");
    let _ = fs::remove_dir_all(&root);
    let files = [
        (
            "app.jadpo",
            r#"application {
    connections: {
        main: { driver: Driver.postgres url: config.main_url }
        state: { driver: Driver.postgres url: config.state_url }
    }
    schedules: { store: state trigger: ScheduleTrigger.external }
    deployables: {
        web: { serves: [main] target: Target.native }
        jobs: { runs: [Trigger.schedules] target: Target.native }
    }
}
"#,
        ),
        (
            "config.jadpo",
            "config { main_url: PostgresUrl state_url: PostgresUrl }\n",
        ),
        (
            "policy.jadpo",
            "use desk\npolicy { actions: { desk.ready: [Access.public] } }\n",
        ),
        (
            "domains/desk/entities/item.jadpo",
            "entity Item { id: Uuid store: main policy: { read: [Access.system] } }\n",
        ),
        (
            "domains/desk/types/health_status.jadpo",
            "type HealthStatus = Output { okay: Bool }\n",
        ),
        (
            "domains/desk/actions/ready.jadpo",
            "use desk/types { HealthStatus }\naction ready() -> HealthStatus { return HealthStatus { okay: true } }\n",
        ),
        (
            "domains/desk/routes/health.jadpo",
            "use desk/actions { ready }\nuse desk/types { HealthStatus }\nroutes Health { prefix: /health\n POST / { authentication: RouteAuthentication.none output: HealthStatus run: ready() } }\n",
        ),
        (
            "domains/desk/types/item_page.jadpo",
            "type ItemPage = Input { after: PageCursor { optional: true } }\n",
        ),
        (
            "domains/desk/queries/items.jadpo",
            "use desk/entities { Item }\nuse desk/types { ItemPage }\nquery items(page: ItemPage) -> Page<Item> { from: Item order: [Item.id asc] page: { size: 10 after: page.after } }\n",
        ),
        (
            "domains/desk/actions/check_item.jadpo",
            "use desk/entities { Item }\naction check_item(item: Item) -> Unit { assert item.id == item.id }\n",
        ),
        (
            "domains/desk/actions/checked.jadpo",
            "action checked(summary: ImportSummary) -> Unit { assert summary.items >= 0 }\n",
        ),
        (
            "domains/desk/actions/sweep.jadpo",
            "use desk/queries { items }\nuse desk/types { ItemPage }\nuse desk/actions { check_item, checked }\naction sweep() -> Unit { var run: BatchRun = batches.each(from: items(ItemPage {}), each: item -> check_item(item), finished: summary -> checked(summary))\n    assert run == run\n}\n",
        ),
        (
            "domains/desk/schedules/nightly.jadpo",
            "use desk/actions { sweep }\nschedule nightly { every: 1d run: sweep() }\n",
        ),
    ];
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("source");
    }
    migrated(&root);
    jadpo(&root, &["records", "update"]);
    let loaded = jadpo_db::load(&root);
    let deployables = jadpo_check::deployables::deployables(&loaded.db, loaded.project);
    let web = jadpo_plan::Plan::for_deployable(
        &loaded.db,
        loaded.project,
        deployables.get("web").expect("web"),
    )
    .expect("web plan");
    assert!(!web.runtime().runs.schedules && !web.runtime().runs.subscribers);
    assert!(web.runtime().schedules.schedules.is_empty());
    assert!(web.runtime().schedules.store.is_none());
    assert!(web.runtime().batches.is_empty());
    assert_eq!(web.runtime().schedules.cleanup_schedules, ["state"]);
    assert_eq!(web.runtime().schedules.cleanup_batches, ["main"]);
    assert!(
        !web.callables()
            .iter()
            .any(|body| body.key.as_str() == "action sweep")
    );
    assert_eq!(
        web.runtime()
            .connections
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["main", "state"]
    );
    assert_eq!(
        web.runtime()
            .config
            .fields
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["main_url", "state_url"]
    );
    let bytes = web.runtime().encode_deployable().expect("encoded");
    let decoded = jadpo_std::RuntimePlan::decode(&bytes).expect("decoded");
    assert_eq!(decoded.schedules, web.runtime().schedules);
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("server");
    let main = server.create_database("cleanup_main").expect("main");
    let state = server.create_database("cleanup_state").expect("state");
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main, &steps["main"]);
    apply(&state, &steps["state"]);
    let (main_url, state_url) = (as_url(&main), as_url(&state));
    let settings = [
        ("MAIN_URL", main_url.as_str()),
        ("STATE_URL", state_url.as_str()),
    ];
    rows(
        &state,
        "INSERT INTO jadpo_schedule_runs (id, schedule, due_slot, started_at, ended_at, outcome) VALUES ('00000000-0000-0000-0000-000000000001', 'old', now()-interval '31 days', now()-interval '31 days', now()-interval '31 days', 'succeeded')",
    );
    rows(
        &state,
        "INSERT INTO jadpo_operator_actions (id, kind, item, action, acted_at, target, was, operator, role) VALUES ('00000000-0000-0000-0000-000000000002', 'schedule_run', '00000000-0000-0000-0000-000000000001', 'dismiss', now()-interval '31 days', 'old', 'succeeded', 'test', 'operator')",
    );
    rows(
        &main,
        "INSERT INTO jadpo_batch_runs (id, batch, shape, captured, state, read_all, items_done, problems, started_at, stepped_at, finished_at) VALUES ('00000000-0000-0000-0000-000000000003', 'old', '', '{}', 'finished', true, 0, 0, now()-interval '31 days', now()-interval '31 days', now()-interval '31 days')",
    );
    rows(
        &main,
        "INSERT INTO jadpo_batch_problems (run_id, \"row\", \"column\", rule) VALUES ('00000000-0000-0000-0000-000000000003', 1, '', 'old')",
    );
    rows(
        &main,
        "INSERT INTO jadpo_batch_cancels (run_id, requested_at) VALUES ('00000000-0000-0000-0000-000000000003', now()-interval '31 days'), ('00000000-0000-0000-0000-000000000004', now()-interval '31 days')",
    );
    let (mut child, lines) = start_with(&root.join("build/target/web/web"), &["tick"], &settings);
    let line = ticked(&lines, 60, |_| true);
    assert_eq!(line["problems"], serde_json::json!([]), "{line}");
    assert_eq!(line["ran"], serde_json::json!([]), "{line}");
    assert_eq!(ended(&mut child, 30), Some(0));
    for (connection, table) in [
        (&state, "jadpo_schedule_runs"),
        (&state, "jadpo_operator_actions"),
        (&main, "jadpo_batch_runs"),
        (&main, "jadpo_batch_problems"),
        (&main, "jadpo_batch_cancels"),
    ] {
        assert_eq!(count(connection, table), 0, "web left {table}");
    }
    assert_eq!(
        count(&state, "jadpo_schedules"),
        0,
        "web must not start the schedule"
    );
    let completed = rows(
        &state,
        "SELECT last_cleaned_at::text FROM jadpo_housekeeping",
    );
    assert_eq!(completed.len(), 1, "state-only store was cleaned");
    let (mut child, lines) = start_with(&root.join("build/target/jobs/jobs"), &["tick"], &settings);
    let line = ticked(&lines, 60, |_| true);
    assert_eq!(line["problems"], serde_json::json!([]), "{line}");
    assert_eq!(ended(&mut child, 30), Some(0));
    assert_eq!(
        rows(
            &state,
            "SELECT last_cleaned_at::text FROM jadpo_housekeeping"
        ),
        completed,
        "jobs must skip the completed hourly pass"
    );
    assert_eq!(
        count(&state, "jadpo_schedules"),
        1,
        "jobs retains its prompt schedule work"
    );
}

/// SIGTERM to `child`.
fn terminate(child: &Child) {
    Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
}

/// Flags decided by tenant in compiled code (area 16, "A flag for each
/// tenant"; chunk B17): the deployable answers what `jadpo dev` answers
/// (`tenant_flags.rs`), one company's members all getting the value set
/// for it, in a route and a subscriber, and anyone else's `GET /flags`
/// leaving it out.
#[test]
fn a_deployable_gives_one_companys_members_its_flag() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/tenant-flags");
    let _ = fs::remove_dir_all(root.join("database"));
    for (path, text) in crate::tenant_flags::files() {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("source");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let built = jadpo(&root, &["build", "--json"]);
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let server = jadpo_test::postgres::Server::start().expect("server");
    let main = server.create_database("tenant_flags").expect("main");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main, &steps["main"]);
    let url = as_url(&main);
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = start(&binary, &[("PORT", "0"), ("DATABASE_URL", url.as_str())]);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("an address").to_string();
    crate::tenant_flags::one_company_gets_its_flag(&root, &url, &|method, path, token, body| {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let headers: Vec<(&str, &str)> = bearer
            .as_deref()
            .map(|bearer| vec![("authorization", bearer)])
            .unwrap_or_default();
        let (status, _, body) = exchanged_with(&address, method, path, &headers, body);
        (status, body)
    });
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A compiled deployable takes an erased person out of both flag tables
/// (area 16, "The log"): with the flags beside the member, by the response.
#[test]
fn a_deployable_takes_an_erased_person_out_of_the_flag_tables() {
    erased_from_the_flags_in("main");
}

/// With the flags in another store, by the generated subscriber.
#[test]
fn a_deployable_takes_an_erased_person_out_of_flag_tables_in_another_store() {
    erased_from_the_flags_in("archive");
}

/// A member erased through a compiled deployable's routes, with the flags
/// in `store`, has no row of theirs in either table, and the other member
/// named in them keeps theirs.
fn erased_from_the_flags_in(store: &str) {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join(format!("jadpo-compiled/deployable/erasure-flags-{store}"));
    let _ = fs::remove_dir_all(root.join("database"));
    let application = format!(
        "    connections: {{
        main: {{
            driver: Driver.postgres
            url: config.main_url
        }}
        archive: {{
            driver: Driver.postgres
            url: config.archive_url
        }}
        erasures: {{
            driver: Driver.postgres
            url: config.erasures_url
        }}
    }}
    flags: {{
        store: {store}
    }}
    privacy: {{
        erasure_log: {{
            store: erasures
        }}
    }}
"
    );
    let config =
        "    main_url: PostgresUrl\n    archive_url: PostgresUrl\n    erasures_url: PostgresUrl\n";
    let mut files = crate::erasure_stores::served_files(&application, config);
    files.push((
        "flags.jadpo".to_string(),
        crate::erasure_stores::FLAGS_FILE.to_string(),
    ));
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("source");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let built = jadpo(&root, &["build", "--json"]);
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let server = jadpo_test::postgres::Server::start().expect("server");
    let main = server
        .create_database(&format!("flagged_{store}_main"))
        .expect("main");
    let archive = server
        .create_database(&format!("flagged_{store}_archive"))
        .expect("archive");
    let erasures = server
        .create_database(&format!("flagged_{store}_log"))
        .expect("the log");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main, &steps["main"]);
    apply(&archive, &steps["archive"]);
    apply(&erasures, &steps["erasures"]);
    let (main_url, archive_url, erasures_url) =
        (as_url(&main), as_url(&archive), as_url(&erasures));
    let settings = [
        ("PORT", "0"),
        ("MAIN_URL", main_url.as_str()),
        ("ARCHIVE_URL", archive_url.as_str()),
        ("ERASURES_URL", erasures_url.as_str()),
    ];
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("an address").to_string();
    let joined = |handle: &str| {
        let (status, body) = exchange(
            &address,
            "POST",
            "/members",
            &format!(r#"{{"handle":"{handle}"}}"#),
        );
        assert_eq!(status, 201, "{body}");
        let joined: Value = serde_json::from_str(&body).expect("JSON");
        joined["id"].as_str().expect("an id").to_string()
    };
    let (ada, bob) = (joined("ada"), joined("bob"));
    let flags = if store == "main" { &main } else { &archive };
    for row in crate::erasure_stores::flag_rows(&ada, &bob) {
        rows(flags, &row);
    }
    let (status, body) = exchange(&address, "POST", &format!("/members/{ada}/close"), "");
    assert_eq!(status, 200, "{body}");
    assert_eq!(count(&main, "member"), 1, "gone with the response");
    // In another store its subscriber runs after the response.
    let waited = std::time::Instant::now();
    let names = |sql: &str| rows(flags, sql).concat().join("").contains(&ada);
    while names(crate::erasure_stores::FLAG_STATE) || names(crate::erasure_stores::FLAG_LOG) {
        assert!(
            store != "main" && waited.elapsed() < Duration::from_secs(30),
            "not applied: {:?}",
            rows(
                &main,
                "SELECT subscriber, status, last_failure::text FROM jadpo_deliveries"
            )
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let state = rows(flags, crate::erasure_stores::FLAG_STATE);
    let log = rows(flags, crate::erasure_stores::FLAG_LOG);
    assert_eq!(state.len(), 2, "{state:?}");
    assert!(state[0][0].contains(&bob), "{state:?}");
    assert!(state[1][0].starts_with("old_page none"), "{state:?}");
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log[0][0].contains(&bob), "{log:?}");
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A native deployable replays the erasure log before it listens (area 15,
/// "What erasure doesn't rewrite"; chunk P4c): a member erased through its
/// routes is gone from `main`, then from the archive and logged by the
/// subscribers its own commit set off; a restore of both databases, which
/// leaves the log, brings them back, and the next start says so and erases
/// them before it answers anything; and a start with nothing to do says
/// nothing and changes nothing.
#[test]
fn a_deployable_erases_across_stores_and_replays_the_log_as_it_starts() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/erasure-log");
    let _ = fs::remove_dir_all(root.join("database"));
    let application = "    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        archive: {
            driver: Driver.postgres
            url: config.archive_url
        }
        erasures: {
            driver: Driver.postgres
            url: config.erasures_url
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
";
    let config =
        "    main_url: PostgresUrl\n    archive_url: PostgresUrl\n    erasures_url: PostgresUrl\n";
    for (path, text) in crate::erasure_stores::served_files(application, config) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("source");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let built = jadpo(&root, &["build", "--json"]);
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let server = jadpo_test::postgres::Server::start().expect("server");
    let main = server.create_database("erased_main").expect("main");
    let archive = server.create_database("erased_archive").expect("archive");
    let erasures = server.create_database("erased_log").expect("the log");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main, &steps["main"]);
    apply(&archive, &steps["archive"]);
    apply(&erasures, &steps["erasures"]);
    let (main_url, archive_url, erasures_url) =
        (as_url(&main), as_url(&archive), as_url(&erasures));
    let settings = [
        ("PORT", "0"),
        ("MAIN_URL", main_url.as_str()),
        ("ARCHIVE_URL", archive_url.as_str()),
        ("ERASURES_URL", erasures_url.as_str()),
    ];
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("an address").to_string();
    let (status, body) = exchange(&address, "POST", "/members", r#"{"handle":"ada"}"#);
    assert_eq!(status, 201, "{body}");
    let joined: Value = serde_json::from_str(&body).expect("JSON");
    let id = joined["id"].as_str().expect("an id").to_string();
    let ticket = format!(r#"{{"owner_id":"{id}","title":"The heating"}}"#);
    let (status, body) = exchange(&address, "POST", "/members/tickets", &ticket);
    assert_eq!(status, 201, "{body}");
    let (status, body) = exchange(&address, "POST", &format!("/members/{id}/close"), "");
    assert_eq!(status, 200, "{body}");
    assert_eq!(count(&main, "member"), 0, "gone with the response");
    // Its subscribers run after the response, each in its own store.
    let waited = std::time::Instant::now();
    while count(&archive, "ticket") > 0 || count(&erasures, "jadpo_erasure_log") == 0 {
        assert!(
            waited.elapsed() < Duration::from_secs(30),
            "not applied: {:?}",
            rows(
                &main,
                "SELECT subscriber, status, last_failure::text FROM jadpo_deliveries"
            )
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let logged = rows(
        &erasures,
        "SELECT entity, person_id::text FROM jadpo_erasure_log",
    );
    assert_eq!(logged, [["Member".to_string(), id.clone()]]);
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));

    // A restore of each database, which takes the outbox back too.
    rows(
        &main,
        &format!("INSERT INTO member (id, handle) VALUES ('{id}', 'ada')"),
    );
    rows(&main, "DELETE FROM jadpo_outbox");
    rows(
        &archive,
        &format!(
            "INSERT INTO ticket (id, owner_id, title) VALUES (gen_random_uuid(), '{id}', 'The heating')"
        ),
    );
    let (mut child, lines) = start(&binary, &settings);
    let replayed = next(&lines, 60);
    assert_eq!(replayed["event"], "runtime.erasures_replayed", "{replayed}");
    assert_eq!(replayed["logged"], 1, "{replayed}");
    assert_eq!(
        replayed["erased"], 2,
        "her record and her ticket: {replayed}"
    );
    assert_eq!(count(&main, "member"), 0, "erased before anything else");
    assert_eq!(count(&archive, "ticket"), 0);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));

    // Nothing to do: nothing said and nothing new in any outbox.
    let kept = count(&main, "jadpo_outbox");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    assert_eq!(count(&main, "jadpo_outbox"), kept);
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A native deployable serves the erasure log to the backup service's own
/// key (area 15, "What a backup service reads"; chunk O5): the key or the one
/// it replaced, a page at a time in the log's order, each entry its three
/// fields; no key or another is refused, before anything is read.
#[test]
fn a_deployable_serves_the_log_to_the_backup_services_key() {
    if !jadpo_test::live() {
        return;
    }
    use crate::erasure_stores::{OLD_READER_KEY, READER_KEY, assert_page, bearer};
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/erasure-reader");
    let _ = fs::remove_dir_all(root.join("database"));
    let application = "    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        archive: {
            driver: Driver.postgres
            url: config.archive_url
        }
        erasures: {
            driver: Driver.postgres
            url: config.erasures_url
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
            reader: config.erasure_log_reader
        }
    }
";
    let config = "    archive_url: PostgresUrl\n    erasure_log_reader: SigningKey\n    erasures_url: PostgresUrl\n    main_url: PostgresUrl\n";
    for (path, text) in crate::erasure_stores::served_files(application, config) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("source");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let built = jadpo(&root, &["build", "--json"]);
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let server = jadpo_test::postgres::Server::start().expect("server");
    let main = server.create_database("reader_main").expect("main");
    let archive = server.create_database("reader_archive").expect("archive");
    let erasures = server.create_database("reader_log").expect("the log");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main, &steps["main"]);
    apply(&archive, &steps["archive"]);
    apply(&erasures, &steps["erasures"]);
    // 150 people erased before, then one through its routes.
    let earlier: Vec<String> = (0..150)
        .map(|at| format!("0190f4c2-6a8b-7c3d-9e1f-{at:012x}"))
        .collect();
    for id in &earlier {
        rows(
            &erasures,
            &format!(
                "INSERT INTO jadpo_erasure_log (entity, person_id, erased_at) VALUES ('Member', '{id}', '2026-11-01T09:00:00Z')"
            ),
        );
    }
    let (main_url, archive_url, erasures_url) =
        (as_url(&main), as_url(&archive), as_url(&erasures));
    let settings = [
        ("PORT", "0"),
        ("MAIN_URL", main_url.as_str()),
        ("ARCHIVE_URL", archive_url.as_str()),
        ("ERASURES_URL", erasures_url.as_str()),
        ("ERASURE_LOG_READER", READER_KEY),
        ("ERASURE_LOG_READER_PREVIOUS", OLD_READER_KEY),
    ];
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("an address").to_string();
    let (status, body) = exchange(&address, "POST", "/members", r#"{"handle":"ada"}"#);
    assert_eq!(status, 201, "{body}");
    let joined: Value = serde_json::from_str(&body).expect("JSON");
    let id = joined["id"].as_str().expect("an id").to_string();
    let (status, body) = exchange(&address, "POST", &format!("/members/{id}/close"), "");
    assert_eq!(status, 200, "{body}");
    let waited = std::time::Instant::now();
    while count(&erasures, "jadpo_erasure_log") < 151 {
        assert!(waited.elapsed() < Duration::from_secs(30), "not logged");
        std::thread::sleep(Duration::from_millis(50));
    }
    let read = |path: &str, key: Option<&str>| {
        let headers = bearer(key);
        let headers: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let (status, head, body) = exchanged_with(&address, "GET", path, &headers, "");
        (status, head, body)
    };
    let log = "/privacy/erasure-log";
    for key in [None, Some("not-the-backup-services-key-0123456789")] {
        let (status, _, body) = read(log, key);
        assert_eq!(status, 401, "{body}");
        assert!(body.contains("authentication_required"), "{body}");
    }
    let mut all: Vec<&str> = earlier.iter().map(String::as_str).collect();
    all.push(&id);
    all.sort_unstable();
    // The key it replaced reads it too, while a deployment rotates it.
    for key in [READER_KEY, OLD_READER_KEY] {
        let (status, head, body) = read(log, Some(key));
        assert_eq!(status, 200, "{body}");
        assert!(
            head.to_ascii_lowercase()
                .contains("cache-control: no-store"),
            "{head}"
        );
        let first: Value = serde_json::from_str(&body).expect("JSON");
        assert_page(&first, &all[..100], true);
        let next = first["next"].as_str().expect("next").to_string();
        let (status, _, body) = read(&format!("{log}?after={next}"), Some(key));
        assert_eq!(status, 200, "{body}");
        assert_page(
            &serde_json::from_str(&body).expect("JSON"),
            &all[100..],
            false,
        );
    }
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A native deployable logs each failure as `failure.rejected`, a marked
/// field held only as a hash under `JADPO_LOG_HASH_KEY`, and a read of a
/// sensitive field as an access record (area 4, "Logging"; area 15,
/// "Marked fields in logs" and "Access records"): the same event the
/// runtime wrote into a test's record, from a real server's standard
/// output.
#[test]
fn a_deployable_logs_marked_fields_hashed_and_access_records() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/marked-logs");
    let _ = fs::remove_dir_all(root.join("database"));
    for (path, text) in crate::marked_logs::files() {
        let text = if path == "app.jadpo" {
            text.replace(
                "main: {\n            driver: Driver.postgres\n",
                "main: {\n            driver: Driver.postgres\n            url: config.main_url\n",
            )
            .replace(
                "erasures: {\n            driver: Driver.postgres\n",
                "erasures: {\n            driver: Driver.postgres\n            url: config.erasures_url\n",
            )
        } else {
            text
        };
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("source");
    }
    fs::write(
        root.join("config.jadpo"),
        "config {\n    main_url: PostgresUrl\n    erasures_url: PostgresUrl\n}\n",
    )
    .expect("config");
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let built = jadpo(&root, &["build", "--json"]);
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let server = jadpo_test::postgres::Server::start().expect("server");
    let main = server.create_database("marked_main").expect("main");
    let erasures = server.create_database("marked_log").expect("the log");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    apply(&main, &steps["main"]);
    apply(&erasures, &steps["erasures"]);
    let (main_url, erasures_url) = (as_url(&main), as_url(&erasures));
    let key = "a key only this test knows, long enough";
    let settings = [
        ("PORT", "0"),
        ("MAIN_URL", main_url.as_str()),
        ("ERASURES_URL", erasures_url.as_str()),
        ("JADPO_LOG_HASH_KEY", key),
    ];
    let id = "0192f3a4-0000-7000-8000-000000000001";
    rows(
        &main,
        &format!(
            "INSERT INTO patient (id, handle, born_on, condition) VALUES ('{id}', 'ann', '1990-03-01', 'asthma')"
        ),
    );
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    assert_eq!(started["log_hash_key"], "variable", "{started}");
    let address = started["address"].as_str().expect("an address").to_string();
    let body = format!(r#"{{"patient_id":"{id}","note":"a line about ann"}}"#);
    let (status, answered) = exchange(&address, "POST", "/care/check", &body);
    assert_eq!(status, 409, "{answered}");
    let wanted = |name: &str| loop {
        let event = next(&lines, 30);
        if event["event"] == name {
            return event;
        }
    };
    let read = wanted("privacy.read");
    assert_eq!(read["entity"], "Patient", "{read}");
    assert_eq!(read["fields"], json!(["condition"]), "{read}");
    assert_eq!(read["person_id"], id, "{read}");
    assert_eq!(read["kept"], "long", "{read}");
    assert_eq!(read["by"], "no_caller", "{read}");
    assert!(!read.to_string().contains("asthma"), "{read}");
    let rejected = wanted("failure.rejected");
    let hash = |text: &str| {
        let mac = jadpo_value::crypto::mac(key.as_bytes(), &[text.as_bytes()]);
        let hex: String = mac.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("hmac-sha256:{hex}")
    };
    assert_eq!(rejected["code"], "check_failed", "{rejected}");
    assert_eq!(
        rejected["trace"],
        json!(["action check", "route POST /care/check"]),
        "{rejected}"
    );
    assert_eq!(
        rejected["internal"]["born_on"],
        hash("1990-03-01"),
        "{rejected}"
    );
    assert_eq!(
        rejected["internal"]["note"],
        hash("a line about ann"),
        "{rejected}"
    );
    assert_eq!(rejected["internal"]["patient_id"], id, "{rejected}");
    assert_eq!(rejected["internal"]["visits"], 3, "{rejected}");
    let line = rejected.to_string();
    assert!(
        !line.contains("1990-03-01") && !line.contains("about ann"),
        "{line}"
    );
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));
}

/// A native deployable keeps a `Driver.disk` store's files at its `path:`
/// (area 16, "The disk driver"; chunk B2): the folder made the app's
/// user's alone as it starts, a put sheet landing there under its key,
/// `0600` in `0700` folders, and read back in as the sheet's prices; a put
/// to a store below its `free_space_floor:` answers `storage_full`,
/// writing nothing; the manifest records that it runs on one server; and
/// a store whose folder other users can write to isn't built, listed as
/// it starts.
#[cfg(unix)]
#[test]
fn a_deployable_keeps_a_disk_stores_files_at_its_path() {
    use std::os::unix::fs::PermissionsExt;
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let base = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable");
    let root = base.join("disk-bakery");
    let kept = base.join("disk-bakery-files");
    let _ = fs::remove_dir_all(&kept);
    let (sheets, full) = (kept.join("sheets"), kept.join("full"));
    crate::disk_files::write_all(&root, &crate::disk_files::bakery(&sheets, &full));
    // Made afresh each run, so a cached project's old migration can't
    // disagree with entities this test has since gained.
    let _ = fs::remove_dir_all(root.join("database"));
    jadpo(&root, &["migrate", "new", "initial"]);
    jadpo(&root, &["records", "update"]);
    let output = run(
        &["build".to_string(), "--json".to_string()],
        &at(&root, &shared_cache()),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(root.join("build/manifest.json")).expect("read"))
            .expect("JSON");
    assert_eq!(
        manifest["deployables"]["app"]["one_server"],
        serde_json::json!(["full", "sheets"]),
        "{manifest}"
    );
    assert!(!kept.exists(), "building makes no store's folder");

    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server.create_database("disk_bakery").expect("a database");
    apply(&connection, &migrations(&root));
    let url = as_url(&connection);
    let settings = [
        ("DATABASE_URL", url.as_str()),
        ("HOST", "127.0.0.1"),
        ("PORT", "0"),
    ];
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    assert_eq!(started["unbuilt"], serde_json::json!([]), "{started}");
    for folder in [&sheets, &full] {
        let meta = fs::metadata(folder).expect("made as it starts");
        assert_eq!(meta.permissions().mode() & 0o777, 0o700, "{folder:?}");
    }
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();

    let (status, body) = exchange(&address, "POST", "/sheets", crate::disk_files::SHEET);
    assert_eq!(status, 201, "{body}");
    let file = crate::disk_files::kept_file(&sheets);
    assert_eq!(fs::read(&file).expect("kept"), b"code\nA1\nB2\n");
    assert_eq!(
        fs::metadata(&file).expect("kept").permissions().mode() & 0o777,
        0o600
    );
    let shard = file.parent().expect("a shard");
    assert_eq!(
        fs::metadata(shard).expect("a shard").permissions().mode() & 0o777,
        0o700
    );
    // The record holds the file's key, which is where it is kept.
    let key = rows(&connection, "SELECT sheet->>'key' FROM price_sheet");
    assert_eq!(sheets.join(&key[0][0]), file, "{key:?}");
    assert!(
        crate::disk_files::eventually(30, || count(&connection, "price_line") == 2),
        "the sheet's two prices were read back in from the disk"
    );

    // A download, served from the disk by the compiled program.
    let (status, body) = exchange(&address, "POST", "/sheets/linked", crate::disk_files::SHEET);
    assert_eq!(status, 201, "{body}");
    let answered: Value = serde_json::from_str(&body).expect("JSON");
    let sent = |method: &str, path: &str, headers: &[(&str, &str)]| {
        let (status, head, body) = exchanged_with(&address, method, path, headers, "");
        let all = head
            .lines()
            .skip(1)
            .filter_map(|line| line.split_once(": "))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.to_string()))
            .collect();
        (status, all, body.into_bytes())
    };
    crate::file_downloads::serves_a_file(&answered, &sent, &sheets);

    // An upload, streamed to the disk by the compiled program, its whole
    // path over real HTTP; and one that goes over its slot's limit part-way
    // through, which is cut off there.
    let uploaded = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        let (status, head, body) = exchanged_with(
            &address,
            method,
            path,
            headers,
            &String::from_utf8_lossy(body),
        );
        let all = head
            .lines()
            .skip(1)
            .filter_map(|line| line.split_once(": "))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.to_string()))
            .collect();
        (status, all, body.into_bytes())
    };
    crate::file_uploads::serves_an_upload(&uploaded, &sheets);
    crate::file_uploads::a_chunked_upload_stops_at_its_limit(&address, &uploaded, &sheets);
    crate::file_uploads::serves_an_upload_in_parts(&address, &uploaded, &sheets);

    let (status, body) = exchange(
        &address,
        "POST",
        "/sheets/overflow",
        crate::disk_files::SHEET,
    );
    assert_eq!(status, 503, "{body}");
    let answer: Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(answer["error"]["code"], "sheet_not_kept", "{body}");
    assert_eq!(crate::disk_files::files_under(&full), 0);
    assert_eq!(count(&connection, "overflow_sheet"), 0);
    let stopped = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(ended(&mut child, 30), Some(0));

    // A store whose folder other users can write to isn't built: it is
    // listed as the deployable starts, which serves on.
    fs::set_permissions(&sheets, fs::Permissions::from_mode(0o777)).expect("opened up");
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let unbuilt = started["unbuilt"].as_array().expect("unbuilt");
    assert_eq!(unbuilt.len(), 1, "{started}");
    assert_eq!(unbuilt[0]["connection"], "sheets", "{started}");
    assert!(
        unbuilt[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("other users")),
        "{started}"
    );
    let _ = child.kill();
    let _ = ended(&mut child, 30);
    let _ = fs::remove_dir_all(&kept);
}

#[test]
fn a_deployable_keeps_a_sealed_field_sealed() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/sealed-clinic");
    crate::encrypted_fields::project_at(
        &root,
        "    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n",
    );
    let output = run(
        &["build".to_string(), "--json".to_string()],
        &at(&root, &shared_cache()),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server.create_database("sealed_clinic").expect("a database");
    apply(&connection, &migrations(&root));
    let url = as_url(&connection);
    let binary = root.join("build/target/app/app");

    // Without its key, it doesn't start.
    let (mut child, lines) = start(
        &binary,
        &[
            ("DATABASE_URL", url.as_str()),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let refused = next(&lines, 60);
    assert_eq!(refused["event"], "runtime.startup_failed", "{refused}");
    assert!(
        refused.to_string().contains("FIELD_ENCRYPTION_KEY"),
        "{refused}"
    );
    let _ = ended(&mut child, 10);

    let settings = [
        ("DATABASE_URL", url.as_str()),
        ("FIELD_ENCRYPTION_KEY", crate::encrypted_fields::FIRST_KEY),
        ("HOST", "127.0.0.1"),
        ("PORT", "0"),
    ];
    let (mut child, lines) = start(&binary, &settings);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let (status, body) = exchange(
        &address,
        "POST",
        "/consultations",
        r#"{"notes":"Allergic to penicillin."}"#,
    );
    assert_eq!(status, 201, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("JSON")["notes"],
        "Allergic to penicillin."
    );
    // The column holds only sealed bytes, and the answer reads back from it.
    let kept = rows(
        &connection,
        "SELECT encode(\"notes\", 'hex'), \"id\"::text FROM \"consultation\"",
    );
    let (hex, id) = (&kept[0][0], &kept[0][1]);
    assert!(hex.starts_with("0101"), "the sealed format: {hex}");
    let plain: String = b"penicillin"
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert!(!hex.contains(&plain), "the column holds the value");
    let (status, body) = exchange(&address, "GET", &format!("/consultations/{id}"), "");
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("JSON")["notes"],
        "Allergic to penicillin."
    );
    child.kill().expect("stopped");
    let _ = child.wait();

    // A restore given a new key and not the one its values were sealed
    // with doesn't start, naming the field and the variable to give it in;
    // given that key as `_PREVIOUS`, it serves (area 15, "What a restore
    // needs"; chunk O5).
    let (mut child, lines) = start(
        &binary,
        &[
            ("DATABASE_URL", url.as_str()),
            ("FIELD_ENCRYPTION_KEY", crate::encrypted_fields::SECOND_KEY),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let refused = next(&lines, 60);
    assert_eq!(refused["event"], "runtime.startup_failed", "{refused}");
    let problem = &refused["problems"][0];
    assert_eq!(problem["problem"], "field_key_missing", "{refused}");
    assert_eq!(problem["field"], "Consultation.notes", "{refused}");
    let said = refused.to_string();
    assert!(said.contains("FIELD_ENCRYPTION_KEY_PREVIOUS"), "{said}");
    assert!(
        !said.contains(crate::encrypted_fields::FIRST_KEY)
            && !said.contains(crate::encrypted_fields::SECOND_KEY),
        "{said}"
    );
    assert_eq!(ended(&mut child, 10), Some(1));
    let (mut child, lines) = start(
        &binary,
        &[
            ("DATABASE_URL", url.as_str()),
            ("FIELD_ENCRYPTION_KEY", crate::encrypted_fields::SECOND_KEY),
            (
                "FIELD_ENCRYPTION_KEY_PREVIOUS",
                crate::encrypted_fields::FIRST_KEY,
            ),
            ("HOST", "127.0.0.1"),
            ("PORT", "0"),
        ],
    );
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    child.kill().expect("stopped");
    let _ = child.wait();
}

/// Work that only emits, writing no record (area 12, "Events"), run by a
/// native deployable as the interpreter runs it: the tick runs a schedule
/// whose action only emits, its event kept in the outbox and its
/// subscriber's delivery, which only emits too, made; and a route whose
/// action only emits answers, its event kept.
#[test]
fn a_deployable_keeps_what_work_that_writes_nothing_emits() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/emit-only");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in crate::compiled::EMIT_ONLY {
        let text = match *path {
            "app.jadpo" => {
                "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n    }\n    events: {\n        store: main\n    }\n}\n"
            }
            _ => text,
        };
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("source");
    }
    fs::write(
        root.join("config.jadpo"),
        "config {\n    database_url: PostgresUrl\n}\n",
    )
    .expect("config");
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        jadpo(&root, args);
    }
    jadpo(&root, &["build", "--json"]);
    let server = jadpo_test::postgres::Server::start().expect("server");
    let main = server.create_database("emit_only").expect("main");
    apply(&main, &migrations(&root));
    let url = as_url(&main);
    let binary = root.join("build/target/app/app");
    let tick = || {
        let (mut child, lines) = start_with(&binary, &["tick"], &[("DATABASE_URL", url.as_str())]);
        let line = ticked(&lines, 60, |_| true);
        assert_eq!(line["problems"], serde_json::json!([]), "{line}");
        assert_eq!(ended(&mut child, 30), Some(0));
        line
    };
    // The first tick sees the schedule; made due, the next runs it.
    tick();
    rows(
        &main,
        "UPDATE jadpo_schedules SET next_run_at = now() - interval '3 minutes' RETURNING 1",
    );
    let line = tick();
    assert_eq!(line["ran"][0]["schedule"], "round", "{line}");
    assert_eq!(line["ran"][0]["outcome"], "succeeded", "{line}");
    assert_eq!(
        rows(&main, "SELECT outcome FROM jadpo_schedule_runs"),
        vec![vec!["succeeded".to_string()]]
    );
    let kept = |event: &str| {
        rows(
            &main,
            &format!(
                "SELECT payload->>'chore' FROM jadpo_outbox WHERE event LIKE '%{event}' ORDER BY emitted_at"
            ),
        )
    };
    assert_eq!(kept("ChoreDue"), vec![vec!["sweep".to_string()]]);
    assert_eq!(kept("ReminderSent"), vec![vec!["sweep".to_string()]]);
    assert_eq!(
        rows(&main, "SELECT status FROM jadpo_deliveries"),
        vec![vec!["succeeded".to_string()]],
        "the reminder, which only emits, was delivered"
    );
    // A route whose action only emits answers, its event kept.
    let (mut child, lines) = start(&binary, &[("PORT", "0"), ("DATABASE_URL", url.as_str())]);
    let started = next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"].as_str().expect("an address").to_string();
    let (status, body) = exchange(&address, "POST", "/rounds", "");
    assert_eq!(status, 200, "{body}");
    terminate(&child);
    assert_eq!(ended(&mut child, 30), Some(0));
    assert_eq!(
        kept("ChoreDue"),
        vec![vec!["sweep".to_string()], vec!["dust".to_string()]]
    );
}

/// The first event named `name` that `wanted` holds of, within `seconds`,
/// passing over any other line.
fn event_of(
    lines: &Receiver<Value>,
    name: &str,
    seconds: u64,
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let until = Instant::now() + Duration::from_secs(seconds);
    loop {
        let event = lines
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| panic!("`{name}` logged in time"));
        if event["event"] == name && wanted(&event) {
            return event;
        }
    }
}

/// A print desk whose own integration, Acme's PDF service, runs as a
/// container beside it (chunk K11b), kept where its build is.
fn print_desk() -> PathBuf {
    let fresh = crate::services::desk(
        "deployable-desk",
        &crate::services::runs(crate::services::IMAGE, crate::services::ASKS),
        crate::services::GRANTS,
    );
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/print-desk");
    copy_folder(&fresh, &root);
    jadpo(&root, &["records", "update"]);
    root
}

/// A native deployable supervises its services (area 11, "Services"; area
/// 14, "A native deployable"; chunk K11b): `jadpo build` writes the
/// Compose file that runs each one beside it; started, the deployable
/// starts its service through the engine before it listens, its call
/// reaches it, what the service writes is in its log under its name, and
/// one that stops by itself is started again, as `jadpo services
/// --deployable` restarting it does; stopping removes what it started. A
/// service `docker compose up` already runs is used as it is and left
/// running. Granted a host, the service reaches it through the egress
/// gateway the deployable starts first and is its DNS, which the Compose
/// file runs too (chunk K11c). The engine is a double, so nothing is
/// pulled or run.
#[cfg(unix)]
#[test]
fn a_deployable_runs_restarts_and_removes_its_service() {
    if !jadpo_test::live() {
        return;
    }
    let image = crate::services::IMAGE;
    let root = print_desk();
    let built = jadpo(&root, &["build", "--json"]);
    let document: Value = serde_json::from_str(&built.stdout).expect("JSON");
    let app = &document["data"]["deployables"][0];
    assert_eq!(app["compose"], "build/target/app/compose.yaml", "{app}");
    assert_eq!(
        app["services"],
        json!([{"service": "pdfs", "image": image}])
    );
    let compose = fs::read_to_string(root.join("build/target/app/compose.yaml")).expect("written");
    for line in [
        "name: \"jadpo-print-desk-app\"".to_string(),
        format!("    image: \"{image}\""),
        "    container_name: \"jadpo-print-desk-app-pdfs\"".to_string(),
        "      - \"127.0.0.1::3000\"".to_string(),
        "    privileged: false".to_string(),
        "    cap_drop: [\"NET_RAW\"]".to_string(),
        "      com.docker.network.bridge.enable_ip_masquerade: \"false\"".to_string(),
        "  \"jadpo-gateway\":".to_string(),
        "    container_name: \"jadpo-print-desk-app--gateway\"".to_string(),
        format!(
            "    image: \"${{JADPO_GATEWAY_IMAGE:-ghcr.io/jadpo-dev/gateway:{}}}\"",
            env!("CARGO_PKG_VERSION")
        ),
        "    command: [\"--through\", \"jadpo-print-desk-app--way-out\", \"jadpo-print-desk-app-pdfs=fonts.example.com\"]".to_string(),
        "        aliases: [\"fonts.example.com\"]".to_string(),
        "    command: [\"--from\", \"jadpo-print-desk-app--gateway\", \"jadpo-print-desk-app-pdfs=fonts.example.com\"]".to_string(),
        "    name: \"jadpo-print-desk-app--egress\"".to_string(),
    ] {
        assert!(
            compose.lines().any(|written| written == line),
            "{line}: {compose}"
        );
    }
    let binary = root.join("build/target/app/app");
    let engine = crate::support::fake_engine::FakeEngine::start(
        "deployable",
        r#"{"text": "Rendered by the service"}"#,
    );
    let sockets = std::env::temp_dir().join(format!("jk11b-{}-deployable", std::process::id()));
    let _ = fs::remove_dir_all(&sockets);
    let sockets_text = sockets.display().to_string();
    let variables = [
        ("HOST", "127.0.0.1"),
        ("PORT", "0"),
        ("DOCKER_HOST", engine.host.as_str()),
        ("JADPO_SERVICES_SOCKETS", sockets_text.as_str()),
    ];
    let (mut child, lines) = start(&binary, &variables);
    let gateway = event_of(&lines, "gateway.started", 30, |_| true);
    assert_eq!(gateway["hosts"], json!(["fonts.example.com"]), "{gateway}");
    assert_eq!(gateway["adopted"], false, "{gateway}");
    let started = event_of(&lines, "service.started", 30, |_| true);
    assert_eq!(started["service"], "pdfs", "{started}");
    assert_eq!(started["adopted"], false, "{started}");
    let listening = event_of(&lines, "runtime.started", 30, |_| true);
    assert_eq!(listening["services"][0]["service"], "pdfs", "{listening}");
    assert_eq!(listening["services"][0]["state"], "running", "{listening}");
    let address = listening["address"]
        .as_str()
        .expect("an address")
        .to_string();
    let container = "jadpo-print-desk-app-pdfs";
    assert_eq!(
        engine.containers(),
        [
            "jadpo-print-desk-app--gateway",
            "jadpo-print-desk-app--way-out",
            container
        ]
    );
    let created = engine.created(container);
    assert_eq!(created["HostConfig"]["Privileged"], false);
    assert_eq!(created["HostConfig"]["CapDrop"], json!(["NET_RAW"]));
    assert_eq!(created["HostConfig"]["NetworkMode"], "jadpo-print-desk-app");
    assert_eq!(
        created["HostConfig"]["Dns"],
        json!([gateway["address"].as_str().expect("an address")])
    );
    let (status, body) = exchange(&address, "POST", "/pages", r#"{"line": "Hello"}"#);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("Rendered by the service"), "{body}");

    // What it writes joins the deployable's log under its name.
    engine.say(container, "rendered page 1");
    let output = event_of(&lines, "service.output", 30, |event| {
        event["line"] == "rendered page 1"
    });
    assert_eq!(output["service"], "pdfs", "{output}");
    assert_eq!(output["stream"], "stdout", "{output}");

    // One that stops by itself is started again.
    engine.crash(container, 1);
    let restarted = event_of(&lines, "service.restarted", 30, |_| true);
    assert_eq!(restarted["restarts"], 1, "{restarted}");
    assert_eq!(restarted["exit_code"], 1, "{restarted}");
    assert_eq!(restarted["why"], "exited", "{restarted}");
    let (status, body) = exchange(&address, "POST", "/pages", r#"{"line": "Again"}"#);
    assert_eq!(status, 200, "{body}");

    // `jadpo services` asks the deployable, never the engine.
    let env = at(&root, &shared_cache()).with_var("JADPO_SERVICES_SOCKETS", &sockets_text);
    let ask = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        run(&args, &env)
    };
    let listed = ask(&["services", "--deployable", "app", "--json"]);
    assert_eq!(listed.code, 0, "{}", listed.stdout);
    let listed: Value = serde_json::from_str(&listed.stdout).expect("JSON");
    assert_eq!(
        listed["data"]["services"][0]["state"], "running",
        "{listed}"
    );
    assert_eq!(listed["data"]["services"][0]["restarts"], 1, "{listed}");
    let asked = engine.requests().len();
    let restart = ask(&["services", "restart", "pdfs", "--deployable", "app"]);
    assert_eq!(restart.code, 0, "{}", restart.stdout);
    let restarted = event_of(&lines, "service.restarted", 30, |_| true);
    assert_eq!(restarted["restarts"], 2, "{restarted}");
    assert_eq!(restarted["why"], "asked", "{restarted}");
    assert!(engine.requests().len() > asked);
    let shell = ask(&["services", "logs", "pdfs", "--deployable", "app"]);
    assert_eq!(shell.code, 0, "{}", shell.stdout);
    assert!(shell.stdout.contains("listening"), "{}", shell.stdout);

    terminate(&child);
    event_of(&lines, "runtime.stopped", 30, |_| true);
    assert_eq!(ended(&mut child, 30), Some(0));
    assert_eq!(engine.containers(), Vec::<String>::new());
    assert_eq!(engine.networks(), Vec::<String>::new());

    // Already running under its name, as Compose leaves it, it is used
    // as it is, and left running.
    engine.compose_up(container, image, 3000, "jadpo-print-desk-app");
    let creates = |engine: &crate::support::fake_engine::FakeEngine| {
        engine
            .requests()
            .iter()
            .filter(|request| request.path.starts_with("/containers/create"))
            .count()
    };
    let before = creates(&engine);
    let (mut child, lines) = start(&binary, &variables);
    let started = event_of(&lines, "service.started", 30, |_| true);
    assert_eq!(started["adopted"], true, "{started}");
    let listening = event_of(&lines, "runtime.started", 30, |_| true);
    let address = listening["address"]
        .as_str()
        .expect("an address")
        .to_string();
    let (status, body) = exchange(&address, "POST", "/pages", r#"{"line": "Hello"}"#);
    assert_eq!(status, 200, "{body}");
    assert_eq!(creates(&engine), before);
    terminate(&child);
    event_of(&lines, "runtime.stopped", 30, |_| true);
    assert_eq!(ended(&mut child, 30), Some(0));
    assert_eq!(engine.containers(), [container]);
    let _ = fs::remove_dir_all(&sockets);
}
