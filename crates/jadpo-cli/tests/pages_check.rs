//! `jadpo pages check` (area 22, "Checking your own pages"; chunk PG19): an
//! app's own pages, served to a headless Chrome and held to being quick to
//! load and usable by everyone.
//!
//! The first app keeps nothing, so most of these need no database. Those
//! that do use the server `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::path::{Path, PathBuf};

use jadpo_cli::Output;
use jadpo_runtime::capability::Faked;
use jadpo_runtime::looking::Looking;
use jadpo_runtime::{Database, Host, SqlValue};

use crate::dev_provider_calls::desk;
use crate::http::tempdir;
use crate::support::cli::Jadpo;
use crate::support::fake_provider::FakeProvider;

const HUTS: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    theme: {\n        colours: {\n            faint: {\n                light: \"#cccccc\"\n                dark: \"#eeeeee\"\n            }\n        }\n        sizes: {\n            poster: 640\n        }\n    }\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "policy.jadpo",
        "use trails\n\npolicy {\n    actions: {\n        trails.list_huts: [Access.public]\n        trails.show_hut: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/trails/types/hut_view.jadpo",
        "/// A hut to sleep in.\ntype HutView = Output {\n    slug: Slug\n    title: Slug\n    beds: Int\n}\n",
    ),
    (
        "domains/trails/actions/list_huts.jadpo",
        "use trails/actions { show_hut }\nuse trails/types { HutView }\n\n/// Every hut.\naction list_huts() -> List<HutView> {\n    return [show_hut(\"corrie\"), show_hut(\"glen\"), show_hut(\"loch\"), show_hut(\"moor\")]\n}\n",
    ),
    (
        "domains/trails/actions/show_hut.jadpo",
        "use trails/types { HutView }\n\n/// One of them.\naction show_hut(slug: Slug) -> HutView {\n    return HutView {\n        slug: slug\n        title: slug\n        beds: 8\n    }\n}\n",
    ),
    (
        "domains/trails/routes/api_huts.jadpo",
        "use trails/actions { list_huts, show_hut }\nuse trails/types { HutView }\n\n/// Huts.\nroutes ApiHuts {\n    prefix: /api/huts\n\n    /// Every one.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<HutView>\n        run: list_huts()\n    }\n\n    /// One of them.\n    GET /{slug: Slug} {\n        authentication: RouteAuthentication.none\n        output: HutView\n        run: show_hut(slug)\n    }\n}\n",
    ),
    (
        "domains/trails/pages/see_huts.jadpo",
        "/// Every hut.\npage SeeHuts {\n    path: /huts\n    load: GET /api/huts\n    each: {\n        goes_to: /huts/{slug}\n    }\n}\n",
    ),
    (
        "domains/trails/pages/show_hut_page.jadpo",
        "/// One hut.\npage ShowHutPage {\n    path: /huts/{slug}\n    load: GET /api/huts/{slug}\n    show: [beds]\n}\n",
    ),
    (
        "domains/trails/pages/show_plan.jadpo",
        "/// A hut's plan, which nothing links to.\npage ShowPlan {\n    path: /plans/{slug}\n    load: GET /api/huts/{slug}\n    show: [beds]\n}\n",
    ),
    (
        "domains/trails/pages/about.jadpo",
        "/// About the huts.\npage About {\n    path: /about\n    sections: [open]\n}\n",
    ),
    (
        "domains/trails/translations/en_gb.jadpo",
        "translations {\n    see_huts: \"Huts\" {\n        each: \"{title}\"\n        none: \"No huts.\"\n    }\n    show_hut_page: \"{title}\" {\n        show: {\n            beds: \"Beds\"\n        }\n    }\n    show_plan: \"{title}\" {\n        show: {\n            beds: \"Beds\"\n        }\n    }\n    about: \"About\" {\n        sections: {\n            open: \"Always open\" {\n                say: \"No door is locked.\"\n            }\n        }\n    }\n}\n",
    ),
];

fn said(output: &Output) -> String {
    format!("{}{}", output.stdout, output.stderr)
}

/// `jadpo` with the cache this repository's tests share, so axe-core is
/// fetched once.
fn cached() -> Jadpo {
    let held = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    Jadpo::default()
        .dated()
        .var("XDG_CACHE_HOME", &held.to_string_lossy())
        .forwarding("AXE")
}

fn jadpo(root: &Path, args: &[&str]) -> Output {
    cached().run(root, args)
}

/// `files` with `css` as its own look.
fn project(files: &[(&str, &str)], css: &str) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("pages-check");
    let root = dir.path().join("app");
    for (path, text) in files.iter().copied().chain([("app.css", css)]) {
        crate::http::write(&root, path, text);
    }
    if files.iter().any(|(path, _)| path.contains("/entities/")) {
        let migrated = jadpo(&root, &["migrate", "new", "initial"]);
        assert_eq!(migrated.code, 0, "{}", said(&migrated));
    }
    let updated = jadpo(&root, &["records", "update"]);
    assert_eq!(updated.code, 0, "{}", said(&updated));
    (dir, root)
}

const PLAIN: &str = "h1 {\n    max-width: 20ch;\n}\n";

#[test]
fn a_clean_app_passes_and_pages_only_linked_to_are_checked() {
    let (_dir, root) = project(HUTS, PLAIN);
    let done = jadpo(&root, &["pages", "check"]);
    let out = said(&done);
    assert_eq!(done.code, 0, "{out}");
    // Four huts are linked to, and three of them are enough.
    for page in [
        "/about",
        "/huts",
        "/huts/corrie",
        "/huts/glen",
        "/huts/loch",
    ] {
        assert!(out.contains(page), "{page}: {out}");
    }
    assert!(!out.contains("/huts/moor"), "{out}");
    // Nothing links to a plan, which is said, and isn't a fault.
    assert!(out.contains("ShowPlan"), "{out}");
    assert!(out.contains("jadpo pages check /plans/"), "{out}");

    let done = jadpo(&root, &["pages", "check", "--json"]);
    assert_eq!(done.code, 0, "{}", said(&done));
    let told: serde_json::Value = serde_json::from_str(&done.stdout).expect("JSON");
    let data = &told["data"];
    assert_eq!(data["faults"], serde_json::json!([]), "{told}");
    assert_eq!(data["pages"].as_array().map(Vec::len), Some(5), "{told}");
    assert_eq!(data["notChecked"][0]["page"], "ShowPlan", "{told}");
}

#[test]
fn text_too_pale_names_its_page_its_element_and_both_colours() {
    let (_dir, root) = project(HUTS, ".rows a {\n    color: var(--faint);\n}\n");
    let done = jadpo(&root, &["pages", "check"]);
    let out = said(&done);
    assert_eq!(done.code, 1, "{out}");
    for told in [
        "SeeHuts",
        "/huts",
        ">corrie</a>",
        "#cccccc",
        "#ffffff",
        "4.5",
        "phone",
    ] {
        assert!(out.contains(told), "{told}: {out}");
    }
    // It is pale in the light alone, and on the one page with a list.
    assert!(!out.contains("page: About"), "{out}");
    let done = jadpo(&root, &["pages", "check", "/huts", "--json"]);
    assert_eq!(done.code, 1, "{}", said(&done));
    let told: serde_json::Value = serde_json::from_str(&done.stdout).expect("JSON");
    let data = &told["data"];
    assert_eq!(data["pages"].as_array().map(Vec::len), Some(1), "{told}");
    let fault = &data["faults"][0];
    assert_eq!(fault["check"], "color-contrast", "{told}");
    assert_eq!(fault["colours"]["text"], "#cccccc", "{told}");
    assert_eq!(fault["colours"]["needed"], "4.5:1", "{told}");
    assert_eq!(fault["pages"][0]["page"], "SeeHuts", "{told}");
}

#[test]
fn a_page_that_scrolls_sideways_names_what_is_too_wide() {
    let (_dir, root) = project(HUTS, ".page-about h2 {\n    width: var(--poster);\n}\n");
    let done = jadpo(&root, &["pages", "check"]);
    let out = said(&done);
    assert_eq!(done.code, 1, "{out}");
    for told in [
        "sideways",
        "About",
        "/about",
        "<h2>Always open</h2>",
        "phone",
    ] {
        assert!(out.contains(told), "{told}: {out}");
    }
    assert!(!out.contains("page: SeeHuts"), "{out}");
}

#[test]
fn an_address_that_is_no_page_is_refused() {
    let (_dir, root) = project(HUTS, PLAIN);
    for (address, told) in [
        ("/nowhere", "/nowhere"),
        ("/api/huts", "/api/huts"),
        ("about", "about"),
        (
            "https://elsewhere.example/about",
            "https://elsewhere.example/about",
        ),
    ] {
        let done = jadpo(&root, &["pages", "check", address]);
        let out = said(&done);
        assert_eq!(done.code, 2, "{out}");
        assert!(out.contains(told), "{out}");
        assert!(out.contains("cli.pages_arguments"), "{out}");
    }
    let done = jadpo(&root, &["pages", "look"]);
    assert_eq!(done.code, 2, "{}", said(&done));
    let done = jadpo(&root, &["pages", "check", "--as", "ann"]);
    assert_eq!(done.code, 2, "{}", said(&done));
}

#[test]
fn with_no_chrome_it_says_how_to_name_one() {
    let (_dir, root) = project(HUTS, PLAIN);
    let done = Jadpo::default()
        .var("CHROME", "/nowhere/chrome")
        .run(&root, &["pages", "check"]);
    let out = said(&done);
    assert_eq!(done.code, 1, "{out}");
    assert!(out.contains("pages.no_browser"), "{out}");
    assert!(out.contains("CHROME"), "{out}");
}

#[test]
fn with_no_copy_of_axe_it_says_so() {
    let (_dir, root) = project(HUTS, PLAIN);
    let done = Jadpo::default()
        .var("AXE", "/nowhere/axe.js")
        .run(&root, &["pages", "check"]);
    let out = said(&done);
    assert_eq!(done.code, 1, "{out}");
    assert!(out.contains("pages.axe_unavailable"), "{out}");
    assert!(out.contains("/nowhere/axe.js"), "{out}");
}

const ANN: &str = "0192f0c4-7c1e-7a2b-9d3e-4f5a6b7c8da7";

/// Notes only their owner opens, and a counter anyone does, whose script
/// presses its own button as it starts and whose route's action writes.
const NOTES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "use notes/entities { Person }\n\napplication {\n    theme: {\n        colours: {\n            faint: {\n                light: \"#cccccc\"\n                dark: \"#eeeeee\"\n            }\n        }\n    }\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nprincipal {\n    user: {\n        subject: Person.handle\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "authentication.jadpo",
        "authentication {\n    browser_session: {\n        cookie: \"notes_session\"\n    }\n}\n",
    ),
    (
        "domains/notes/entities/person.jadpo",
        "/// Someone with notes.\nentity Person {\n    id: Uuid\n    handle: Text {\n        unique: true\n    }\n\n    policy: {\n        create: [Access.system]\n        read: [Access.authenticated]\n    }\n}\n",
    ),
    (
        "domains/notes/entities/note.jadpo",
        "use notes/entities { Person }\n\n/// Something to remember.\nentity Note {\n    id: Uuid\n    person_id: Person.id {\n        on_delete: OnDelete.cascade\n    }\n    title: Text\n\n    policy: {\n        read: [person_id]\n    }\n}\n",
    ),
    (
        "domains/notes/entities/counter.jadpo",
        "/// How many came.\nentity Counter {\n    id: Uuid\n    title: Text\n    visits: Int\n\n    policy: {\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/notes/types/note_view.jadpo",
        "use notes/entities { Note }\n\n/// A note.\ntype NoteView = Output {\n    pick: [Note.id, Note.title]\n}\n",
    ),
    (
        "domains/notes/types/counter_view.jadpo",
        "use notes/entities { Counter }\n\n/// A counter.\ntype CounterView = Output {\n    pick: [Counter.id, Counter.title, Counter.visits]\n}\n",
    ),
    (
        "domains/notes/queries/my_notes.jadpo",
        "use notes/entities { Note }\nuse notes/types { NoteView }\n\n/// The caller's notes.\nquery my_notes() -> List<NoteView> {\n    from: Note\n    order: [Note.title asc]\n    limit: 20\n}\n",
    ),
    (
        "domains/notes/queries/all_counters.jadpo",
        "use notes/entities { Counter }\nuse notes/types { CounterView }\n\n/// Every counter.\nquery all_counters() -> List<CounterView> {\n    from: Counter\n    order: [Counter.title asc]\n    limit: 20\n}\n",
    ),
    (
        "domains/notes/actions/count_visit.jadpo",
        "use notes/entities { Counter, CounterNotFound }\n\n/// One more.\naction count_visit(counter_id: Counter.id) fails CounterNotFound {\n    var counter: Counter = attempt Counter.get(counter_id)\n    Counter.update(counter) {\n        set: {\n            visits: counter.visits + 1\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/routes/api_notes.jadpo",
        "use notes/queries { my_notes }\nuse notes/types { NoteView }\n\n/// Notes.\nroutes ApiNotes {\n    prefix: /api/notes\n\n    /// The caller's.\n    GET / {\n        output: List<NoteView>\n        run: my_notes()\n    }\n}\n",
    ),
    (
        "domains/notes/routes/api_counters.jadpo",
        "use notes/actions { count_visit }\nuse notes/entities { Counter }\nuse notes/queries { all_counters }\nuse notes/types { CounterView }\n\n/// Counters.\nroutes ApiCounters {\n    prefix: /api/counters\n\n    /// Every one.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<CounterView>\n        run: all_counters()\n    }\n\n    /// One more came.\n    POST /{counter_id: Counter.id} {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: count_visit(counter_id)\n    }\n}\n",
    ),
    (
        "domains/notes/components/counters.jadpo",
        "use notes/types { CounterView }\n\n/// Counts who came.\ncomponent Counters {\n    takes: [CounterView]\n    calls: {\n        count: [counter_id]\n    }\n}\n",
    ),
    (
        "domains/notes/components/counters.html",
        "{{ for counter in data }}\n<p data-counter=\"{{ counter.id }}\">{{ counter.title }}</p>\n{{ /for }}\n",
    ),
    (
        "domains/notes/components/counters.js",
        "function start(el, { call }) {\n  for (const one of el.querySelectorAll('[data-counter]')) {\n    call.count({ counter_id: one.dataset.counter }).then(() => { one.textContent = 'Counted'; }, () => {});\n  }\n}\n",
    ),
    (
        "domains/notes/pages/see_notes.jadpo",
        "/// Your notes.\npage SeeNotes {\n    path: /notes\n    load: GET /api/notes\n}\n",
    ),
    (
        "domains/notes/pages/see_counters.jadpo",
        "use notes/components { Counters }\n\n/// Who came.\npage SeeCounters {\n    path: /counters\n    load: GET /api/counters\n    component: Counters {\n        calls: {\n            count: POST /api/counters/{counter_id}\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/translations/en_gb.jadpo",
        "translations {\n    see_notes: \"Your notes\" {\n        each: \"{title}\"\n        none: \"No notes.\"\n    }\n    see_counters: \"Who came\" {\n        none: \"Nobody.\"\n    }\n    counter_not_found: \"That counter isn't there.\"\n}\n",
    ),
];

/// Each row `sql` gives, as text.
fn rows(url: &str, sql: &str) -> Vec<Vec<String>> {
    let store = jadpo_host_native::postgres(url).expect("store");
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begin");
        let rows = transaction.query(sql, &[]).await.expect("query");
        transaction.commit().await.expect("commit");
        rows.into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|value| match value {
                        SqlValue::Text(text) => text,
                        other => format!("{other:?}"),
                    })
                    .collect()
            })
            .collect()
    })
}

/// The notes' app with a database of its own, migrated, with Ann, her note
/// and a counter; or `None` when live PostgreSQL is skipped.
fn notes(name: &str) -> Option<(tempdir::Dir, PathBuf, String)> {
    let (dir, root) = project(NOTES, ".rows span {\n    color: var(--faint);\n}\n");
    if !jadpo_test::live() {
        return None;
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server
        .create_database(&format!("pages_check_{name}"))
        .expect("a database");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}", said(&applied));
    for sql in [
        format!("INSERT INTO person (id, handle) VALUES ('{ANN}', 'ann')"),
        format!("INSERT INTO note (id, person_id, title) VALUES ('{ANN}', '{ANN}', 'Buy milk')"),
        format!("INSERT INTO counter (id, title, visits) VALUES ('{ANN}', 'The door', 0)"),
    ] {
        rows(&url, &sql);
    }
    Some((dir, root, url))
}

#[test]
fn a_page_for_someone_signed_in_is_checked_as_them_and_no_session_is_left() {
    let Some((_dir, root, url)) = notes("signed_in") else {
        return;
    };
    // Nobody is signed in, so the notes can't be opened, which is said.
    let done = jadpo(&root, &["pages", "check", "--url", &url]);
    let out = said(&done);
    assert_eq!(done.code, 0, "{out}");
    assert!(out.contains("SeeNotes"), "{out}");
    assert!(out.contains("--as <user id>"), "{out}");
    // Ann's note is too pale, which only Ann's own page shows.
    let done = jadpo(&root, &["pages", "check", "--url", &url, "--as", ANN]);
    let out = said(&done);
    assert_eq!(done.code, 1, "{out}");
    assert!(out.contains("<span>Buy milk</span>"), "{out}");
    assert!(!out.contains("notes_session"), "{out}");
    let held = rows(&url, "SELECT count(*)::text FROM jadpo_sessions");
    assert_eq!(held, [["0"]]);
    // Nobody has this id.
    let nobody = ANN.replace("8da7", "8da8");
    let done = jadpo(&root, &["pages", "check", "--url", &url, "--as", &nobody]);
    assert_eq!(done.code, 2, "{}", said(&done));
}

#[test]
fn what_a_pages_script_sends_changes_nothing() {
    let Some((_dir, root, url)) = notes("posts") else {
        return;
    };
    let done = jadpo(&root, &["pages", "check", "/counters", "--url", &url]);
    let held = rows(&url, "SELECT visits::text FROM counter");
    assert_eq!(held, [["0"]], "{}", said(&done));
    assert_eq!(done.code, 0, "{}", said(&done));
}

#[test]
fn a_database_that_is_elsewhere_or_behind_is_refused() {
    let (_dir, root) = project(NOTES, PLAIN);
    let elsewhere = "postgresql://ada@db.example/notes";
    let done = jadpo(&root, &["pages", "check", "--url", elsewhere]);
    let out = said(&done);
    assert_eq!(done.code, 1, "{out}");
    assert!(out.contains("pages.production_refused"), "{out}");
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server
        .create_database("pages_check_behind")
        .expect("a database");
    let done = jadpo(&root, &["pages", "check", "--url", &url]);
    let out = said(&done);
    assert_eq!(done.code, 1, "{out}");
    assert!(out.contains("pages.unavailable"), "{out}");
    assert!(out.contains("1 migration"), "{out}");
}

/// What opens a page writes nothing, whichever way a store is asked to
/// write: in a transaction, in one statement alone or in several at once.
#[test]
fn nothing_written_while_pages_are_looked_at_is_kept() {
    let Some((_dir, _root, url)) = notes("undone") else {
        return;
    };
    let store = jadpo_host_native::postgres(&url).expect("store");
    let host = Faked::new(jadpo_host_native::NativeHost::new())
        .looking_as(Looking::new("made-up".to_string(), None).with_store("main", Box::new(store)));
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    let one_more = "UPDATE counter SET visits = visits + 1 RETURNING visits::text";
    runtime.block_on(async {
        let database = host.database("main").expect("the store");
        let mut transaction = database.begin().await.expect("begin");
        let rows = transaction.query(one_more, &[]).await.expect("written");
        assert_eq!(rows.len(), 1);
        transaction.commit().await.expect("as though it were kept");
        database.query_once(one_more, &[]).await.expect("written");
        assert!(database.write_all(&[(one_more, Vec::new())]).await.is_ok());
    });
    assert!(host.database("other").is_none());
    assert!(
        host.outbound().is_none(),
        "no address is asked for anything"
    );
    assert_eq!(rows(&url, "SELECT visits::text FROM counter"), [["0"]]);
}

/// A page of the courier desk's that reads a booking from the courier.
const BOOKED: &[(&str, &str)] = &[
    (
        "policy.jadpo",
        "use shipping\n\npolicy {\n    actions: {\n        shipping.book: [Access.public]\n        shipping.last_booked: [Access.public]\n    }\n}\n",
    ),
    (
        "shared/providers/acme_couriers/v1/types/booking_lookup.jadpo",
        "/// Which booking to read.\npublic type BookingLookup = Object {\n    id: BookingId {\n        personal: none\n    }\n}\n",
    ),
    (
        "shared/providers/acme_couriers/v1/resources/bookings.jadpo",
        "public resource bookings {\n    create: {\n        method: HttpMethod.post\n        path: \"/v1/bookings\"\n        input: CreateBooking\n        output: Booking\n        output_at: \"data\"\n        changes: true\n        idempotent: true\n        failures: [SlotTaken]\n        source: PackageSource.written\n        docs: \"https://docs.acme-couriers.example/bookings\"\n    }\n    retrieve: {\n        method: HttpMethod.get\n        path: \"/v1/bookings/{id}\"\n        input: BookingLookup\n        output: Booking\n        output_at: \"data\"\n        changes: false\n        source: PackageSource.written\n        docs: \"https://docs.acme-couriers.example/bookings\"\n    }\n}\n",
    ),
    (
        "domains/shipping/actions/last_booked.jadpo",
        "use app { couriers }\nuse shipping/types { Booked }\nuse shared/providers/acme_couriers\n\n/// The last collection booked, as the courier has it.\naction last_booked() -> Booked {\n    var booking: AcmeCouriers.Booking = couriers.bookings.retrieve(AcmeCouriers.BookingLookup {\n        id: \"last\"\n    })\n    return Booked {\n        id: booking.id\n    }\n}\n",
    ),
    (
        "domains/shipping/routes/newest_booking.jadpo",
        "use shipping/actions { last_booked }\nuse shipping/types { Booked }\n\n/// What was booked.\nroutes NewestBooking {\n    prefix: /newest-booking\n\n    /// The last one.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: Booked\n        run: last_booked()\n    }\n}\n",
    ),
    (
        "domains/shipping/pages/show_booked.jadpo",
        "/// The last collection booked.\npage ShowBooked {\n    path: /booked\n    load: GET /newest-booking\n    show: [id]\n}\n",
    ),
    (
        "domains/shipping/translations/en_gb.jadpo",
        "translations {\n    slot_gone: \"That slot has gone.\"\n    show_booked: \"The last booked\" {\n        show: {\n            id: \"Reference\"\n        }\n    }\n}\n",
    ),
];

/// A page that asks a provider for something is answered by its fake, also
/// where the app lets that call through to the provider's sandbox.
#[test]
fn a_page_asks_nothing_of_a_provider() {
    let provider = FakeProvider::start();
    let root = desk(
        "pages-check",
        &provider.url,
        "            development: {\n                sandbox: [bookings]\n            }\n",
    );
    for (path, text) in BOOKED {
        crate::http::write(&root, path, text);
    }
    let app = std::fs::read_to_string(root.join("app.jadpo")).expect("read");
    let locales = "\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n";
    crate::http::write(&root, "app.jadpo", &format!("{app}{locales}"));
    let updated = jadpo(&root, &["records", "update"]);
    assert_eq!(updated.code, 0, "{}", said(&updated));
    let done = cached()
        .var("COURIERS_API_KEY", "sandbox-key")
        .run(&root, &["pages", "check", "/booked"]);
    let out = said(&done);
    assert_eq!(done.code, 0, "{out}");
    assert!(out.contains("ShowBooked"), "{out}");
    assert!(provider.requests().is_empty(), "{out}");
}

/// Another program on this machine that finds the check's server is told
/// nothing, whoever the pages are opened as. It is asked from the browser the
/// check starts, which knows where the server is.
#[cfg(unix)]
#[test]
fn nothing_but_the_checks_own_browser_is_answered() {
    use std::os::unix::fs::PermissionsExt as _;
    let Some((dir, root, url)) = notes("others") else {
        return;
    };
    let browser = jadpo_test::pages::installed().expect("Chrome, which `CHROME` can name");
    let asks = dir.path().join("asks.sh");
    let told = dir.path().join("told");
    let script = format!(
        "#!/bin/sh\nat=$(printf '%s\\n' \"$@\" | sed -n 's/.*MAP \\(127[0-9.:]*\\) .*/\\1/p')\ncurl -s -i --cookie notes_session=guessed \"http://$at/notes\" </dev/null >'{told}'\ncurl -s -i -H 'Host: localhost' \"http://$at/counters\" </dev/null >>'{told}'\nexec '{browser}' \"$@\"\n",
        told = told.display(),
        browser = browser.display(),
    );
    std::fs::write(&asks, script).expect("write");
    std::fs::set_permissions(&asks, std::fs::Permissions::from_mode(0o700)).expect("runs");
    let done = cached().var("CHROME", &asks.to_string_lossy()).run(
        &root,
        &["pages", "check", "/notes", "--url", &url, "--as", ANN],
    );
    let out = said(&done);
    // The check itself opened Ann's page.
    assert!(out.contains("Buy milk"), "{out}");
    let told = std::fs::read_to_string(&told).expect("it asked");
    assert_eq!(told.matches("HTTP/1.1 403").count(), 2, "{told}");
    assert!(!told.contains("Buy milk"), "{told}");
    assert!(!told.contains("Who came"), "{told}");
}

/// A list that leads to more addresses with nothing to check than one run
/// asks for is given up on, which is said.
#[test]
fn a_run_stops_after_asking_for_so_many_addresses() {
    let gone: String = (0..400)
        .map(|at| {
            format!("        HutView {{\n            slug: \"gone-{at}\"\n            title: \"gone-{at}\"\n            beds: 8\n        }},\n")
        })
        .collect();
    let list = format!(
        "use trails/types {{ HutView }}\n\n/// Every hut there was.\naction list_huts() -> List<HutView> {{\n    return [\n{gone}    ]\n}}\n"
    );
    let words = HUTS
        .iter()
        .find(|(path, _)| path.ends_with("en_gb.jadpo"))
        .map(|(_, text)| {
            text.replacen(
                "translations {\n",
                "translations {\n    hut_not_found: \"No hut has this name.\"\n",
                1,
            )
        })
        .expect("its words");
    let changed: &[(&str, &str)] = &[
        ("domains/trails/translations/en_gb.jadpo", &words),
        ("domains/trails/actions/list_huts.jadpo", &list),
        (
            "domains/trails/failures/hut_not_found.jadpo",
            "/// No hut has this name.\ntype HutNotFound = Failure {\n    kind: FailureKind.not_found\n    message: \"No hut has this name.\"\n}\n",
        ),
        (
            "domains/trails/actions/show_hut.jadpo",
            "use trails/failures { HutNotFound }\nuse trails/types { HutView }\n\n/// One of them.\naction show_hut(slug: Slug) fails HutNotFound -> HutView {\n    if (slug != \"corrie\") {\n        reject HutNotFound {}\n    }\n    return HutView {\n        slug: slug\n        title: slug\n        beds: 8\n    }\n}\n",
        ),
    ];
    let kept = HUTS
        .iter()
        .filter(|(path, _)| !changed.iter().any(|(other, _)| other == path));
    let files: Vec<(&str, &str)> = kept.chain(changed).copied().collect();
    let (_dir, root) = project(&files, PLAIN);
    let done = jadpo(&root, &["pages", "check"]);
    let out = said(&done);
    assert!(
        out.contains("stopped after asking for 300 addresses"),
        "{out}"
    );
    assert!(out.contains("ShowHutPage"), "{out}");
    let done = jadpo(&root, &["pages", "check", "--json"]);
    let told: serde_json::Value = serde_json::from_str(&done.stdout).expect("JSON");
    assert_eq!(
        told["data"]["stopped"], "stopped after asking for 300 addresses",
        "{told}"
    );
}

/// Every file under `at`, with what it holds.
fn held(at: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(held(&path));
        } else {
            out.push((path.clone(), std::fs::read(&path).expect("read")));
        }
    }
    out.sort();
    out
}

/// A project of its own with a database of its own, migrated.
fn migrated(name: &str, files: &[(&str, &str)]) -> Option<(tempdir::Dir, PathBuf, String)> {
    let (dir, root) = project(files, PLAIN);
    if !jadpo_test::live() {
        return None;
    }
    let url = jadpo_test::database::server()
        .expect("a PostgreSQL server")
        .create_database(&format!("pages_check_{name}"))
        .expect("a database");
    let applied = jadpo(&root, &["migrate", "apply", "--url", &url]);
    assert_eq!(applied.code, 0, "{}", said(&applied));
    Some((dir, root, url))
}

/// A page whose route emits an event, for which a subscriber sends an email.
const GREETED: &[(&str, &str)] = &[
    (
        "policy.jadpo",
        "use members\n\npolicy {\n    actions: {\n        members.join: [Access.public]\n        members.show_greeting: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/members/events/greeting_shown.jadpo",
        "use members/types { MemberName }\n\n/// Someone was greeted.\ntype GreetingShown = Event {\n    name: MemberName\n}\n",
    ),
    (
        "domains/members/actions/show_greeting.jadpo",
        "use members/events { GreetingShown }\nuse members/types { Joined }\n\n/// Greets Ada, and says so.\naction show_greeting() -> Joined {\n    emit GreetingShown {\n        name: \"Ada\"\n    }\n    return Joined {\n        name: \"Ada\"\n    }\n}\n",
    ),
    (
        "domains/members/actions/send_greeting.jadpo",
        "use members/emails { WelcomeEmail }\nuse members/types { MemberName }\n\n/// Writes to whoever was greeted.\naction send_greeting(name: MemberName) -> Unit {\n    emit WelcomeEmail {\n        to: \"ada@notes.example\"\n        locale: Locale.en_gb\n        name: name\n        start_link: config.app_url\n    }\n}\n",
    ),
    (
        "domains/members/subscribers/write_after_greeting.jadpo",
        "use members/actions { send_greeting }\nuse members/events { GreetingShown }\n\n/// Writes after each greeting.\nsubscriber write_after_greeting {\n    on: GreetingShown\n    run: send_greeting(event.name)\n}\n",
    ),
    (
        "domains/members/routes/greeting.jadpo",
        "use members/actions { show_greeting }\nuse members/types { Joined }\n\nroutes Greeting {\n    prefix: /greeting\n\n    /// Greets whoever comes.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: Joined\n        run: show_greeting()\n    }\n}\n",
    ),
    (
        "domains/members/pages/show_welcome.jadpo",
        "/// A greeting.\npage ShowWelcome {\n    path: /welcome\n    load: GET /greeting\n    show: [name]\n}\n",
    ),
    (
        "domains/members/translations/en_gb.jadpo",
        "translations {\n    welcome_email: \"Welcome, {name}\"\n    show_welcome: \"Welcome\" {\n        show: {\n            name: \"Name\"\n        }\n    }\n}\n",
    ),
];

/// What opening a page sets off, an event and the email it leads to, leaves
/// nothing in the database or the inbox.
#[test]
fn a_page_that_leads_to_an_email_sends_and_keeps_none() {
    let kept = crate::dev_inbox::FILES
        .iter()
        .filter(|(path, _)| !GREETED.iter().any(|(other, _)| other == path));
    let files: Vec<(&str, &str)> = kept.chain(GREETED).copied().collect();
    let Some((_dir, root, url)) = migrated("mail", &files) else {
        return;
    };
    let done = jadpo(&root, &["pages", "check", "/welcome", "--url", &url]);
    let out = said(&done);
    assert_eq!(done.code, 0, "{out}");
    assert!(out.contains("ShowWelcome"), "{out}");
    for table in ["jadpo_outbox", "jadpo_deliveries"] {
        let count = rows(&url, &format!("SELECT count(*)::text FROM {table}"));
        assert_eq!(count, [["0"]], "{table}");
    }
    assert!(!root.join("build/dev/inbox").exists());
}

/// A page with a link to a file leaves the files as they were: what signs the
/// link isn't made and kept for it.
#[test]
fn a_page_with_a_file_on_it_writes_no_file() {
    let mut files = crate::file_downloads::files("/var/lib/bakery/sheets");
    for (path, text) in &mut files {
        if path == "app.jadpo" {
            text.push_str(
                "\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
            );
        }
        if path == "domains/bakery/routes/sheets.jadpo" {
            *text = text
                .replace(
                    "use bakery/types { NewSheet, SheetView }\n",
                    "use bakery/queries { all_sheets }\nuse bakery/types { NewSheet, SheetView }\n",
                )
                .replace(
                    "    POST / {",
                    "    GET / {\n        authentication: RouteAuthentication.none\n        output: List<SheetView>\n        run: all_sheets()\n    }\n\n    POST / {",
                );
        }
    }
    let more = [
        (
            "domains/bakery/queries/all_sheets.jadpo",
            "use bakery/entities { PriceSheet }\nuse bakery/types { SheetView }\n\n/// Every sheet.\nquery all_sheets() -> List<SheetView> {\n    from: PriceSheet\n    order: [PriceSheet.supplier asc]\n    limit: 20\n}\n",
        ),
        (
            "domains/bakery/pages/see_sheets.jadpo",
            "/// The price sheets.\npage SeeSheets {\n    path: /price-sheets\n    load: GET /sheets\n    each: {\n        show: [sheet]\n    }\n}\n",
        ),
        (
            "domains/bakery/translations/en_gb.jadpo",
            "translations {\n    sheet_not_kept: \"There was no room to keep the sheet.\"\n    see_sheets: \"Price sheets\" {\n        each: \"{supplier}\" {\n            show: {\n                sheet: \"Sheet\"\n            }\n        }\n        none: \"No sheets.\"\n    }\n}\n",
        ),
    ];
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .chain(more)
        .collect();
    let Some((_dir, root, url)) = migrated("files", &files) else {
        return;
    };
    let input = r#"{"input":{"supplier":"Millers","sheet_text":"flour,1.20\n"}}"#;
    let kept = jadpo(
        &root,
        &["call", "keep_sheet", "--input", input, "--url", &url],
    );
    assert_eq!(kept.code, 0, "{}", said(&kept));
    let stores = root.join(".jadpo/files");
    let _ = std::fs::remove_file(stores.join("sheets/link-key"));
    let before = held(&stores);
    assert!(!before.is_empty(), "a sheet was kept");
    let done = jadpo(&root, &["pages", "check", "--url", &url]);
    let out = said(&done);
    assert_eq!(done.code, 0, "{out}");
    assert!(out.contains("SeeSheets"), "{out}");
    assert_eq!(held(&stores), before);
}

/// A map's own pictures, which a check can't reach, are no fault of the page.
#[test]
fn a_page_with_a_map_on_it_passes() {
    let (_dir, root) = project(crate::drawn_maps::FILES, PLAIN);
    let done = jadpo(&root, &["pages", "check"]);
    let out = said(&done);
    assert_eq!(done.code, 0, "{out}");
    assert!(out.contains("FindShops"), "{out}");
}
