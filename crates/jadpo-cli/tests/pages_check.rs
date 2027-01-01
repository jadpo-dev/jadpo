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
    assert_eq!(done.code, 0, "{}", said(&done));
    let held = rows(&url, "SELECT visits::text FROM counter");
    assert_eq!(held, [["0"]]);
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
    assert!(host.outbound().is_none(), "no address is asked for anything");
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
        "domains/shipping/routes/last_booked.jadpo",
        "use shipping/actions { last_booked }\nuse shipping/types { Booked }\n\n/// What was booked.\nroutes LastBooked {\n    prefix: /last-booked\n\n    /// The last one.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: Booked\n        run: last_booked()\n    }\n}\n",
    ),
    (
        "domains/shipping/pages/show_booked.jadpo",
        "/// The last collection booked.\npage ShowBooked {\n    path: /booked\n    load: GET /last-booked\n    show: [id]\n}\n",
    ),
    (
        "domains/shipping/translations/en_gb.jadpo",
        "translations {\n    show_booked: \"The last booked\" {\n        show: {\n            id: \"Reference\"\n        }\n    }\n}\n",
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
