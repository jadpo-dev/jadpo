//! Declared deployables (area 14, "Deployables"; area 11, question 24;
//! roadmap chunk 8.1o2): `application { deployables: { } }` names each
//! program the app is built into, what it serves and runs and its
//! target; an app that declares none has one, `app`, with no target. A
//! deployable that declares a target is refused each connection it
//! reaches whose driver that target can't run, naming the alternative.

use crate::support;

use jadpo_db::{Database, Layout};
use jadpo_std::{DeployTarget, Runs};

/// The café's two APIs, its database, a disk for sheets and the Redis
/// connection its rate limits are counted in, and `deployables`, written
/// inside `application { }`.
fn app(deployables: &str, more: &str) -> String {
    format!(
        "application {{\n    apis: {{\n        main: {{\n            prefix: /\n        }}\n        staff: {{\n            prefix: /sheets\n        }}\n    }}\n    connections: {{\n        cache: {{\n            driver: Driver.redis\n        }}\n        main: {{\n            driver: Driver.postgres\n        }}\n        sheets: {{\n            driver: Driver.disk\n            path: \"/var/lib/cafe/sheets\"\n        }}\n{more}    }}\n    events: {{\n        store: main\n    }}\n    rate_limits: {{\n        store: cache\n    }}\n{deployables}}}\n"
    )
}

/// `main` serves notes, which emit `NoteAdded`, heard by a subscriber;
/// `staff` keeps sheets on the disk; a schedule tidies up nightly.
const CAFE: &[(&str, &str)] = &[
    (
        "policy.jadpo",
        "use cafe\n\npolicy {\n    actions: {\n        cafe.keep_sheet: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/cafe/types/note_text.jadpo",
        "type NoteText = Text {\n    max_length: 200\n}\n",
    ),
    (
        "domains/cafe/types/new_note.jadpo",
        "use cafe/types { NoteText }\n\ntype NewNote = Input {\n    text: NoteText\n}\n",
    ),
    (
        "domains/cafe/types/note_view.jadpo",
        "use cafe/entities { Note }\nuse cafe/types { NoteText }\n\ntype NoteView = Output {\n    id: Note.id\n    text: NoteText\n}\n",
    ),
    (
        "domains/cafe/types/sheet_view.jadpo",
        "use cafe/types { NoteText }\n\ntype SheetView = Output {\n    text: NoteText\n}\n",
    ),
    (
        "domains/cafe/entities/note.jadpo",
        "use cafe/types { NoteText }\n\nentity Note {\n    id: Uuid\n    text: NoteText\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public, Access.system]\n    }\n}\n",
    ),
    (
        "domains/cafe/failures/no_room.jadpo",
        "type NoRoom = Failure {\n    kind: FailureKind.unavailable\n}\n",
    ),
    (
        "domains/cafe/events/note_added.jadpo",
        "use cafe/types { NoteText }\n\n/// A note was added.\ntype NoteAdded = Event {\n    text: NoteText\n}\n",
    ),
    (
        "domains/cafe/actions/add_note.jadpo",
        "use cafe/entities { Note }\nuse cafe/events { NoteAdded }\nuse cafe/types { NewNote, NoteView }\n\naction add_note(input: NewNote) -> NoteView {\n    var note: Note = Note.create {\n        set: {\n            text: input.text\n        }\n    }\n    emit NoteAdded {\n        text: input.text\n    }\n    return NoteView {\n        id: note.id\n        text: note.text\n    }\n}\n",
    ),
    (
        "domains/cafe/actions/pin_note.jadpo",
        "use cafe/types { NoteText }\n\naction pin_note(pinned: NoteText) -> Unit {\n    assert pinned == pinned\n}\n",
    ),
    (
        "domains/cafe/actions/keep_sheet.jadpo",
        "use app { sheets }\nuse cafe/failures { NoRoom }\nuse cafe/types { NewNote, SheetView }\n\naction keep_sheet(input: NewNote) fails NoRoom -> SheetView {\n    var sheet: File = attempt sheets.put(encoding.to_utf8(input.text), FileType.csv) {\n        storage_full: NoRoom\n    }\n    return SheetView {\n        text: input.text\n    }\n}\n",
    ),
    (
        "domains/cafe/actions/tidy.jadpo",
        "action tidy() -> Unit {\n    assert 1 == 1\n}\n",
    ),
    (
        "domains/cafe/subscribers/pin_it.jadpo",
        "use cafe/actions { pin_note }\nuse cafe/events { NoteAdded }\n\n/// Pins each note up.\nsubscriber pin_it {\n    on: NoteAdded\n    run: pin_note(event.text)\n}\n",
    ),
    (
        "domains/cafe/schedules/nightly.jadpo",
        "use cafe/actions { tidy }\n\n/// Tidies up each night.\nschedule nightly {\n    every: 1d\n    run: tidy()\n}\n",
    ),
    (
        "domains/cafe/queries/note_for.jadpo",
        "use cafe/entities { Note, NoteNotFound }\nuse cafe/types { NoteView }\n\nquery note_for(note_id: Note.id) fails NoteNotFound -> NoteView {\n    from: Note\n    where: Note.id == note_id\n    missing: NoteNotFound\n}\n",
    ),
    ("domains/cafe/routes/notes.jadpo", NOTES),
    (
        "domains/cafe/routes/sheets.jadpo",
        "use cafe/types { NewNote, SheetView }\nuse cafe/actions { keep_sheet }\n\n/// The staff's sheets.\nroutes Sheets {\n    prefix: /sheets\n    api: staff\n\n    /// Keeps a sheet.\n    POST / {\n        authentication: RouteAuthentication.none\n        input: NewNote\n        output: SheetView\n        status: SuccessStatus.created\n        run: keep_sheet(input)\n    }\n}\n",
    ),
];

/// The notes board, its route answering at once.
const NOTES: &str = "use cafe/types { NewNote, NoteView }\nuse cafe/actions { add_note }\n\n/// The notes board.\nroutes Notes {\n    prefix: /notes\n\n    /// Adds a note.\n    POST / {\n        authentication: RouteAuthentication.none\n        input: NewNote\n        output: NoteView\n        status: SuccessStatus.created\n        run: add_note(input)\n    }\n}\n";

/// The kiosk serves `main` and runs the subscribers; the office serves
/// `staff` and runs the schedules.
fn declared(kiosk: &str, office: &str) -> String {
    format!(
        "    deployables: {{\n        kiosk: {{\n            serves: [main]\n            runs: [Trigger.subscribers]\n{kiosk}        }}\n        office: {{\n            serves: [staff]\n            runs: [Trigger.schedules]\n{office}        }}\n    }}\n"
    )
}

const NATIVE: &str = "            target: Target.native\n";
const WASM: &str = "            target: Target.wasm\n";

/// The café's problems with `app.jadpo` as `application`, but for the
/// unused imports and declarations, migrations and records these
/// projects don't keep, and a variable the sheet's action doesn't read.
fn problems_with(application: &str, more: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<(&str, &str)> = vec![("app.jadpo", application)];
    files.extend_from_slice(CAFE);
    // A file given again replaces the café's.
    files.retain(|(path, _)| !more.iter().any(|(again, _)| again == path));
    files.extend_from_slice(more);
    let mut found: Vec<String> = support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            ![
                "import.unused",
                "layout.unused_declaration",
                "semantic.unused_variable",
            ]
            .iter()
            .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect();
    found.sort();
    found
}

fn problems(deployables: &str) -> Vec<String> {
    problems_with(&app(deployables, ""), &[])
}

const CLEAN: &[&str] = &[];

/// The deployables the café declares with `deployables`.
fn read(deployables: &str) -> jadpo_check::deployables::Deployables {
    let db = Database::default();
    let application = app(deployables, "");
    let mut files: Vec<(&str, &str)> = vec![("app.jadpo", application.as_str())];
    files.extend_from_slice(CAFE);
    let project = support::project(&db, Layout::Project, &files);
    jadpo_check::deployables::deployables(&db, project).clone()
}

/// The connections each of the café's deployables reaches, by name.
fn reached(deployables: &str) -> Vec<(String, Vec<String>)> {
    let db = Database::default();
    let application = app(deployables, "");
    let mut files: Vec<(&str, &str)> = vec![("app.jadpo", application.as_str())];
    files.extend_from_slice(CAFE);
    let project = support::project(&db, Layout::Project, &files);
    let list = &jadpo_check::deployables::deployables(&db, project).list;
    list.iter()
        .zip(jadpo_check::deployables::reaches(&db, project))
        .map(|(deployable, reached)| {
            (
                deployable.name.clone(),
                reached.connections.keys().cloned().collect(),
            )
        })
        .collect()
}

#[test]
fn an_app_that_declares_none_has_one_deployable_with_no_target() {
    assert_eq!(problems(""), CLEAN);
    let read = read("");
    assert!(!read.declared);
    let [app] = read.list.as_slice() else {
        panic!("{read:?}")
    };
    assert_eq!(app.name, "app");
    assert_eq!(app.serves, ["main", "staff"]);
    assert_eq!(app.runs, Runs::EVERYTHING);
    assert_eq!(app.target, None);
    assert_eq!(app.builds_for(), DeployTarget::Native);
    // It reaches the disk, and counts its rate limits in Redis, but with
    // no target nothing is refused.
    assert_eq!(
        reached(""),
        [(
            "app".to_string(),
            vec!["cache".to_string(), "sheets".to_string()]
        )]
    );
}

#[test]
fn each_declared_deployable_serves_and_runs_what_it_says() {
    let deployables = declared(NATIVE, NATIVE);
    assert_eq!(problems(&deployables), CLEAN);
    let read = read(&deployables);
    assert!(read.declared);
    assert_eq!(read.names(), ["kiosk", "office"]);
    let kiosk = read.get("kiosk").expect("kiosk");
    assert_eq!(kiosk.serves, ["main"]);
    assert_eq!(
        kiosk.runs,
        Runs {
            schedules: false,
            subscribers: true
        }
    );
    assert_eq!(
        kiosk.target.as_ref().map(|(target, _)| *target),
        Some(DeployTarget::Native)
    );
    // Only the office reaches the disk, through the staff's route; each
    // serves an API, so each counts its rate limits in Redis.
    assert_eq!(
        reached(&deployables),
        [
            ("kiosk".to_string(), vec!["cache".to_string()]),
            (
                "office".to_string(),
                vec!["cache".to_string(), "sheets".to_string()]
            )
        ]
    );
}

#[test]
fn a_target_is_checked_only_against_what_its_deployable_reaches() {
    // The kiosk doesn't reach the disk, so it can be built for Workers.
    assert_eq!(problems(&declared(WASM, NATIVE)), CLEAN);
    assert_eq!(
        problems(&declared(NATIVE, WASM)),
        [
            "app.jadpo deployable.target_unsupported: `office` can't use `sheets` on Workers, which has no disk"
        ]
    );
    // Without a target, nothing is held to one.
    assert_eq!(problems(&declared("", "")), CLEAN);
}

#[test]
fn what_a_deployable_lists_is_checked() {
    let one = |kiosk: &str| {
        format!(
            "    deployables: {{\n        kiosk: {{\n{kiosk}        }}\n        office: {{\n            serves: [staff]\n            runs: [Trigger.schedules, Trigger.subscribers]\n        }}\n    }}\n"
        )
    };
    let cases: [(&str, &[&str]); 9] = [
        (
            "            serves: [mian]\n",
            &["app.jadpo deployable.api_unknown: `mian` isn't one of the app's APIs"],
        ),
        (
            "            serves: [main]\n            runs: [Trigger.jobs]\n",
            &[
                "app.jadpo deployable.trigger_unknown: `Trigger.jobs` isn't background work a deployable runs",
            ],
        ),
        (
            "            serves: [main]\n            target: Target.workers\n",
            &["app.jadpo deployable.target_unknown: `Target.workers` isn't a target"],
        ),
        (
            "            serves: [main, main]\n",
            &["app.jadpo deployable.invalid: `kiosk`'s `serves:` lists `main` twice"],
        ),
        (
            "            serves: main\n",
            &["app.jadpo deployable.invalid: `kiosk`'s `serves:` isn't a list"],
        ),
        (
            "            serves: [main]\n            port: 8080\n",
            &["app.jadpo deployable.invalid: `port` isn't a setting of a deployable"],
        ),
        (
            "            serve: [main]\n",
            &["app.jadpo deployable.invalid: `serve` isn't a setting of a deployable"],
        ),
        (
            "",
            &["app.jadpo deployable.empty: `kiosk` serves nothing and runs nothing"],
        ),
        ("            serves: [main]\n", &[]),
    ];
    for (kiosk, expected) in cases {
        assert_eq!(problems(&one(kiosk)), expected, "{kiosk}");
    }
    assert_eq!(
        problems("    deployables: [kiosk]\n"),
        ["app.jadpo deployable.invalid: `deployables:` isn't a block"]
    );
    assert_eq!(
        problems("    deployables: {}\n"),
        ["app.jadpo deployable.invalid: `deployables:` names no deployable"]
    );
}

#[test]
fn every_api_and_all_background_work_needs_a_deployable() {
    let kiosk_only =
        "    deployables: {\n        kiosk: {\n            serves: [main]\n        }\n    }\n";
    assert_eq!(
        problems(kiosk_only),
        [
            "app.jadpo deployable.unserved: No deployable runs the app's schedules",
            "app.jadpo deployable.unserved: No deployable runs the app's subscribers",
            "app.jadpo deployable.unserved: No deployable serves the API `staff`",
        ]
    );
}

#[test]
fn a_route_that_waits_for_follow_on_work_is_served_where_subscribers_run() {
    let settling = NOTES
        .replace("use cafe/actions { add_note }", "use cafe/actions { add_note }\nuse cafe/queries { note_for }")
        .replace(
            "        run: add_note(input)\n",
            "        run: add_note(input)\n        settle: {\n            answer: note_for(result.id)\n            within: 2s\n        }\n",
        );
    let deployables = "    deployables: {\n        kiosk: {\n            serves: [main]\n        }\n        office: {\n            serves: [staff]\n            runs: [Trigger.schedules, Trigger.subscribers]\n        }\n    }\n";
    let found = problems_with(
        &app(deployables, ""),
        &[("domains/cafe/routes/notes.jadpo", settling.as_str())],
    );
    assert!(
        found.contains(
            &"app.jadpo deployable.settle_unrun: `POST /notes` waits for follow-on work `kiosk` doesn't run"
                .to_string()
        ),
        "{found:#?}"
    );
}

#[test]
fn a_cloudflare_queue_is_refused_in_a_native_deployable_that_receives_it() {
    let queue = "        warehouse: {\n            driver: Driver.cloudflare_queues\n            queue: \"warehouse-events\"\n            dead_letter_queue: \"warehouse-events-dead\"\n        }\n";
    let receiving = "    receiving: {\n        warehouse: {\n            type_at: \"type\"\n            id_at: \"message_id\"\n            events: [StockLow]\n        }\n    }\n";
    let low = (
        "domains/cafe/events/stock_low.jadpo",
        "/// A product is running out.\ntype StockLow = Event {\n    wire_name: \"stock.low\"\n    sku: Text {\n        max_length: 40\n    }\n}\n",
    );
    let application = |kiosk: &str| {
        app(&format!("{receiving}{}", declared(kiosk, NATIVE)), queue).replace(
            "application {",
            "use cafe/events { StockLow }\n\napplication {",
        )
    };
    assert_eq!(
        problems_with(&application(NATIVE), &[low]),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't receive `warehouse` natively: Cloudflare pushes it only to a Worker"
        ]
    );
    assert_eq!(problems_with(&application(WASM), &[low]), CLEAN);
}

/// A Kafka topic is read and published to natively only: a Worker that
/// receives it is refused, naming the alternative (chunk L2g).
#[test]
fn a_kafka_topic_is_refused_in_a_worker_that_receives_it() {
    let topic = "        warehouse: {\n            driver: Driver.kafka\n            brokers: \"localhost:9092\"\n            topic: \"warehouse-events\"\n            group: \"cafe\"\n        }\n";
    let receiving = "    receiving: {\n        warehouse: {\n            type_at: \"type\"\n            id_at: \"message_id\"\n            events: [StockLow]\n        }\n    }\n";
    let low = (
        "domains/cafe/events/stock_low.jadpo",
        "/// A product is running out.\ntype StockLow = Event {\n    wire_name: \"stock.low\"\n    sku: Text {\n        max_length: 40\n    }\n}\n",
    );
    let application = |kiosk: &str| {
        app(&format!("{receiving}{}", declared(kiosk, NATIVE)), topic).replace(
            "application {",
            "use cafe/events { StockLow }\n\napplication {",
        )
    };
    assert_eq!(
        problems_with(&application(WASM), &[low]),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't reach `warehouse` on Workers, which keeps no Kafka connection between invocations"
        ]
    );
    assert_eq!(problems_with(&application(NATIVE), &[low]), CLEAN);
}

/// A device's socket is held natively only: a Worker that reaches it is
/// refused, naming the alternative (chunk WS4).
#[test]
fn a_websocket_is_refused_in_a_worker_that_receives_it() {
    let hub = "        hub: {\n            driver: Driver.websocket\n            address: \"ws://localhost:9000/events\"\n        }\n";
    let receiving = "    receiving: {\n        hub: {\n            type_at: \"type\"\n            events: [StockLow]\n        }\n    }\n";
    let low = (
        "domains/cafe/events/stock_low.jadpo",
        "/// A product is running out.\ntype StockLow = Event {\n    wire_name: \"stock.low\"\n    sku: Text {\n        max_length: 40\n    }\n}\n",
    );
    let application = |kiosk: &str| {
        app(&format!("{receiving}{}", declared(kiosk, NATIVE)), hub).replace(
            "application {",
            "use cafe/events { StockLow }\n\napplication {",
        )
    };
    assert_eq!(
        problems_with(&application(WASM), &[low]),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't reach `hub` on Workers, which holds no socket open between invocations"
        ]
    );
    assert_eq!(problems_with(&application(NATIVE), &[low]), CLEAN);
}

/// An MQTT session is held natively only: a Worker that reaches the
/// broker is refused, naming the alternative (chunk WS5).
#[test]
fn an_mqtt_broker_is_refused_in_a_worker_that_receives_from_it() {
    let house = "        house: {\n            driver: Driver.mqtt\n            address: \"mqtt://localhost:1883\"\n            client_id: \"cafe\"\n        }\n";
    let receiving = "    receiving: {\n        house: {\n            topics: {\n                \"stock/{sku}\": {\n                    events: [StockLow]\n                }\n            }\n        }\n    }\n";
    let low = (
        "domains/cafe/events/stock_low.jadpo",
        "/// A product is running out.\ntype StockLow = Event {\n    sku: Text {\n        max_length: 40\n    }\n}\n",
    );
    let application = |kiosk: &str| {
        app(&format!("{receiving}{}", declared(kiosk, NATIVE)), house).replace(
            "application {",
            "use cafe/events { StockLow }\n\napplication {",
        )
    };
    assert_eq!(
        problems_with(&application(WASM), &[low]),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't reach `house` on Workers, which holds no session open between invocations"
        ]
    );
    assert_eq!(problems_with(&application(NATIVE), &[low]), CLEAN);
}

#[test]
fn a_cloudflare_queue_is_refused_in_a_native_deployable_that_publishes_to_it() {
    let queue = "        partner_queue: {\n            driver: Driver.cloudflare_queues\n            queue: \"stock-events\"\n        }\n";
    let publishing = "    publishing: {\n        partner_queue: {\n            events: [StockLow]\n        }\n    }\n";
    let low = (
        "domains/cafe/events/stock_low.jadpo",
        "/// A product is running out.\npublic type StockLow = Event {\n    wire_name: \"stock.low\"\n    sku: Text {\n        max_length: 40\n    }\n}\n",
    );
    let application = |kiosk: &str| {
        app(&format!("{publishing}{}", declared(kiosk, NATIVE)), queue).replace(
            "application {",
            "use cafe/events { StockLow }\n\napplication {",
        )
    };
    assert_eq!(
        problems_with(&application(NATIVE), &[low]),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't publish to `partner_queue` natively: a queue's producer binding is only a Worker's"
        ]
    );
    assert_eq!(problems_with(&application(WASM), &[low]), CLEAN);
}

/// A provider package whose API is a service Jadpo runs beside the app
/// (area 11, "Services").
const PDF: &[(&str, &str)] = &[
    (
        "shared/providers/acme_pdf/v1/package.jadpo",
        "/// Acme's PDF service.\npackage AcmePdf.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n",
    ),
    (
        "shared/providers/acme_pdf/v1/provider.jadpo",
        "/// Acme's PDF service, run beside the app.\nprovider {\n    protocol: Protocol.json_http\n    runs: {\n        image: \"acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b\"\n        port: 3000\n    }\n}\n",
    ),
    (
        "shared/providers/acme_pdf/v1/types/page_text.jadpo",
        "/// A page's text.\npublic type PageText = Text {\n    max_length: 200\n}\n",
    ),
    (
        "shared/providers/acme_pdf/v1/types/render_request.jadpo",
        "/// What a render takes.\npublic type RenderRequest = Object {\n    text: PageText {\n        personal: PersonalData.identifying\n    }\n}\n",
    ),
    (
        "shared/providers/acme_pdf/v1/resources/documents.jadpo",
        "/// Rendered documents.\npublic resource documents {\n    render: {\n        method: HttpMethod.post\n        path: \"/render\"\n        input: RenderRequest\n        output: RenderRequest\n        source: PackageSource.written\n    }\n}\n",
    ),
    (
        "domains/cafe/actions/pin_note.jadpo",
        "use app { pdf }\nuse cafe/types { NoteText }\nuse shared/providers/acme_pdf\n\naction pin_note(pinned: NoteText) -> Unit {\n    var page: AcmePdf.RenderRequest = pdf.documents.render(AcmePdf.RenderRequest {\n        text: AcmePdf.PageText(pinned)\n    })\n}\n",
    ),
];

#[test]
fn a_service_is_refused_on_workers_until_its_connection_gives_its_host() {
    let service =
        "        pdf: {\n            package: AcmePdf.v1\n            domains: [cafe]\n        }\n";
    let kiosk = |target: &str, connection: &str| {
        problems_with(&app(&declared(target, NATIVE), connection), PDF)
    };
    assert_eq!(kiosk(NATIVE, service), CLEAN);
    assert_eq!(
        kiosk(WASM, service),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't call `pdf` on Workers, which runs no containers"
        ]
    );
    // Hosted elsewhere, its connection says where, and Workers reaches it
    // as any HTTP API.
    let hosted = "        pdf: {\n            package: AcmePdf.v1\n            domains: [cafe]\n            host: config.pdf_url\n        }\n";
    let config = ("config.jadpo", "config {\n    pdf_url: Url\n}\n");
    let mut files = PDF.to_vec();
    files.push(config);
    assert_eq!(
        problems_with(&app(&declared(WASM, NATIVE), hosted), &files),
        CLEAN
    );
}

#[test]
fn on_workers_a_cap_on_calls_counts_per_instance() {
    let capped = "        pdf: {\n            package: AcmePdf.v1\n            domains: [cafe]\n            host: config.pdf_url\n            max_concurrent: 2\n        }\n";
    let config = ("config.jadpo", "config {\n    pdf_url: Url\n}\n");
    let mut files = PDF.to_vec();
    files.push(config);
    let caps = |kiosk: &str| {
        let db = Database::default();
        let application = app(&declared(kiosk, NATIVE), capped);
        let mut all: Vec<(&str, &str)> = vec![("app.jadpo", application.as_str())];
        all.extend(
            CAFE.iter()
                .filter(|(path, _)| !files.iter().any(|(again, _)| again == path)),
        );
        all.extend_from_slice(&files);
        let project = support::project(&db, Layout::Project, &all);
        jadpo_check::deployables::per_instance(&db, project)
    };
    assert_eq!(
        caps(WASM),
        [jadpo_check::deployables::PerInstance {
            connection: "pdf".to_string(),
            cap: 2,
            deployable: "kiosk".to_string(),
        }]
    );
    assert_eq!(caps(NATIVE), []);
}

#[test]
fn smtp_on_port_25_is_refused_where_workers_sends_the_email() {
    let mail = |port: &str| {
        format!(
            "        mail: {{\n            driver: Driver.smtp\n            host: \"smtp.cafe.example\"\n{port}        }}\n"
        )
    };
    let email =
        "    email: {\n        connection: mail\n        from: \"hello@cafe.example\"\n    }\n";
    let files: &[(&str, &str)] = &[
        (
            "domains/cafe/emails/thanks_email.jadpo",
            "/// Thanks someone for a note.\ntype ThanksEmail = EmailMessage {\n    name: Text\n}\n",
        ),
        (
            "domains/cafe/emails/thanks_email.txt",
            "Thanks, {{ name }}.\n",
        ),
        (
            "domains/cafe/translations/en_gb.jadpo",
            "translations {\n    no_room: \"There's no room for the sheet.\"\n    thanks_email: \"Thanks, {name}\"\n}\n",
        ),
    ];
    let application = |port: &str, kiosk: &str| {
        let text = app(&format!("{email}{}", declared(kiosk, NATIVE)), &mail(port));
        format!(
            "{}\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n",
            text.replace("application {", "application {\n    display_name: \"Cafe\"")
        )
    };
    let port_25 = "            port: 25\n";
    assert_eq!(
        problems_with(&application(port_25, WASM), files),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't send email through `mail` on port 25, which Workers blocks"
        ]
    );
    assert_eq!(problems_with(&application("", WASM), files), CLEAN);
    assert_eq!(problems_with(&application(port_25, NATIVE), files), CLEAN);
}

/// `rate_limits:` as the café writes it.
const CACHE_STORE: &str = "    rate_limits: {\n        store: cache\n    }\n";

/// Cloudflare's rate-limiting binding, numbered from namespace 1001.
const LIMITS: &str = "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n";

/// The café with its rate limits counted in `store` (none when empty),
/// `connection` among its connections.
fn counted_in(store: &str, connection: &str, deployables: &str) -> Vec<String> {
    let written = if store.is_empty() {
        String::new()
    } else {
        format!("    rate_limits: {{\n        store: {store}\n    }}\n")
    };
    let application = app(deployables, connection).replace(CACHE_STORE, &written);
    problems_with(&application, &[])
}

#[test]
fn on_workers_rate_limits_are_counted_in_a_store() {
    // A Worker that serves an API needs a store, since its instances share
    // no memory (area 16, "Rate limits").
    assert_eq!(
        counted_in("", "", &declared(WASM, NATIVE)),
        [
            "app.jadpo rate_limits.store_required: `kiosk` has nowhere to count its rate limits on Workers"
        ]
    );
    // Natively, and without a target, memory counts them.
    assert_eq!(counted_in("", "", &declared(NATIVE, NATIVE)), CLEAN);
    assert_eq!(counted_in("", "", &declared("", "")), CLEAN);
    // Cloudflare's binding counts them for the Worker; a native server
    // has none.
    assert_eq!(counted_in("limits", LIMITS, &declared(WASM, "")), CLEAN);
    assert_eq!(
        counted_in("limits", LIMITS, &declared(WASM, NATIVE)),
        [
            "app.jadpo deployable.target_unsupported: `office` can't count its rate limits in `limits` natively: Cloudflare's rate-limiting binding is only a Worker's"
        ]
    );
    // Redis counts them on every target, a Worker's instances sharing one
    // count (chunk Q8), so a Redis store is no judgement call there.
    assert_eq!(counted_in("cache", "", &declared(NATIVE, NATIVE)), CLEAN);
    assert_eq!(counted_in("cache", "", &declared("", "")), CLEAN);
    assert_eq!(counted_in("cache", "", &declared(WASM, NATIVE)), CLEAN);
    // A `decline` of the rule Redis's driver retired names no unknown
    // rule: it is `decline.unused` once nothing else stands
    // (`declines.rs`), which the café's other findings here keep it from.
    let declined = declared(WASM, NATIVE).replacen(
        "        kiosk: {",
        "        decline rate_limits.counted_in_memory: \"One instance is enough for now\"\n        kiosk: {",
        1,
    );
    assert_ne!(declined, declared(WASM, NATIVE));
    assert_eq!(counted_in("cache", "", &declined), CLEAN);
}

#[test]
fn the_store_and_the_binding_are_checked() {
    let cases: [(&str, &str, &[&str]); 5] = [
        (
            "main",
            LIMITS,
            &["app.jadpo rate_limits.store_invalid: `store: main` can't count rate limits"],
        ),
        (
            "limts",
            LIMITS,
            &["app.jadpo rate_limits.store_invalid: `store: limts` isn't a connection"],
        ),
        (
            "limits",
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n        }\n",
            &["app.jadpo connection.key_missing: `limits` doesn't give `namespace:`"],
        ),
        (
            "limits",
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 0\n        }\n",
            &[
                "app.jadpo connection.value_invalid: `limits`'s `namespace:` must be a whole number of at least 1",
            ],
        ),
        (
            "limits",
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n            period: 60\n        }\n",
            &[
                "app.jadpo connection.key_invalid: A connection with `driver: Driver.cloudflare_rate_limits` takes no `period:`",
            ],
        ),
    ];
    for (store, connection, expected) in cases {
        assert_eq!(
            counted_in(store, connection, &declared(WASM, "")),
            expected,
            "{store} {connection}"
        );
    }
    let written = |rate_limits: &str| {
        problems_with(
            &app(&declared(WASM, ""), LIMITS).replace(CACHE_STORE, rate_limits),
            &[],
        )
    };
    assert_eq!(
        written("    rate_limits: {\n        stor: limits\n    }\n"),
        ["app.jadpo rate_limits.store_invalid: `stor` isn't a rate-limits setting"]
    );
    assert_eq!(
        written("    rate_limits: {}\n"),
        ["app.jadpo rate_limits.store_invalid: `rate_limits:` names no `store:`"]
    );
    assert_eq!(
        written("    rate_limits: limits\n"),
        ["app.jadpo rate_limits.store_invalid: `rate_limits:` holds no block"]
    );
}

/// The plan's store: on Cloudflare's binding, one binding for each limit
/// the app counts, numbered from the connection's namespace.
#[test]
fn the_plan_names_a_binding_for_each_limit() {
    let db = Database::default();
    let application = app(&declared(WASM, ""), LIMITS).replace(
        CACHE_STORE,
        "    rate_limits: {\n        store: limits\n    }\n",
    );
    let mut files: Vec<(&str, &str)> = vec![("app.jadpo", application.as_str())];
    files.extend_from_slice(CAFE);
    let project = support::project(&db, Layout::Project, &files);
    let store = jadpo_check::rate_limits::store_plan(&db, project).expect("a store");
    assert_eq!(store.connection, "limits");
    let bindings: Vec<(&str, u32, u32, u32)> = store
        .bindings
        .iter()
        .map(|binding| {
            (
                binding.name.as_str(),
                binding.namespace,
                binding.limit.requests,
                binding.limit.window_ms,
            )
        })
        .collect();
    assert_eq!(
        bindings,
        [
            ("LIMITS_120_PER_60S", 1001, 120, 60_000),
            ("LIMITS_600_PER_60S", 1002, 600, 60_000)
        ]
    );
    // Redis takes no bindings.
    let db = Database::default();
    let application = app(&declared(WASM, ""), "");
    let mut files: Vec<(&str, &str)> = vec![("app.jadpo", application.as_str())];
    files.extend_from_slice(CAFE);
    let project = support::project(&db, Layout::Project, &files);
    let store = jadpo_check::rate_limits::store_plan(&db, project).expect("a store");
    assert_eq!(
        (store.connection.as_str(), store.bindings.len()),
        ("cache", 0)
    );
}

#[test]
fn a_schedule_more_often_than_a_minute_is_refused_where_workers_runs_it() {
    // The kiosk runs the schedules and the subscribers; the office serves
    // the staff's sheets natively.
    let deployables = |kiosk: &str| {
        format!(
            "    deployables: {{\n        kiosk: {{\n            serves: [main]\n            runs: [Trigger.subscribers, Trigger.schedules]\n{kiosk}        }}\n        office: {{\n            serves: [staff]\n            target: Target.native\n        }}\n    }}\n"
        )
    };
    let every = |every: &str| {
        format!(
            "use cafe/actions {{ tidy }}\n\n/// Tidies up.\nschedule nightly {{\n    every: {every}\n    run: tidy()\n}}\n"
        )
    };
    let found = |kiosk: &str, written: &str| {
        let schedule = every(written);
        problems_with(
            &app(&deployables(kiosk), ""),
            &[("domains/cafe/schedules/nightly.jadpo", schedule.as_str())],
        )
    };
    assert_eq!(
        found(WASM, "30s"),
        [
            "domains/cafe/schedules/nightly.jadpo deployable.target_unsupported: `kiosk` can't run `nightly` every 30 seconds on Workers, whose cron runs once a minute"
        ]
    );
    assert_eq!(
        found(WASM, "1s"),
        [
            "domains/cafe/schedules/nightly.jadpo deployable.target_unsupported: `kiosk` can't run `nightly` every second on Workers, whose cron runs once a minute"
        ]
    );
    // A minute, or 60 seconds, is as often as the cron runs.
    assert_eq!(found(WASM, "1m"), CLEAN);
    assert_eq!(found(WASM, "60s"), CLEAN);
    // Natively, or with no target, a server's own timer runs it.
    assert_eq!(found(NATIVE, "30s"), CLEAN);
    assert_eq!(found("", "30s"), CLEAN);
    // A Worker that doesn't run the schedules doesn't reach it.
    let elsewhere = "    deployables: {\n        kiosk: {\n            serves: [main]\n            runs: [Trigger.subscribers]\n            target: Target.wasm\n        }\n        office: {\n            serves: [staff]\n            runs: [Trigger.schedules]\n            target: Target.native\n        }\n    }\n";
    let schedule = every("30s");
    assert_eq!(
        problems_with(
            &app(elsewhere, ""),
            &[("domains/cafe/schedules/nightly.jadpo", schedule.as_str())],
        ),
        CLEAN
    );
}

#[test]
fn a_client_address_other_than_cloudflares_is_refused_for_a_worker() {
    // Area 10, "Client addresses": on Workers the address is Cloudflare's
    // `CF-Connecting-IP` and nothing else (chunk 8.2m).
    let found = |source: &str, kiosk: &str| {
        let client = format!("    client_address: {{\n        source: {source}\n    }}\n");
        problems(&format!("{client}{}", declared(kiosk, NATIVE)))
    };
    let forwarded_for = "ClientAddressSource.forwarded_for\n        hops: 1";
    assert_eq!(
        found(forwarded_for, WASM),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't read the client's address from `X-Forwarded-For` on Workers"
        ]
    );
    assert_eq!(
        found("ClientAddressSource.forwarded\n        hops: 2", WASM),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't read the client's address from `Forwarded` on Workers"
        ]
    );
    assert_eq!(
        found("ClientAddressSource.connection", WASM),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't read the client's address from the connection on Workers"
        ]
    );
    // Cloudflare's own header is what a Worker reads, and a server reads
    // any source.
    assert_eq!(found("ClientAddressSource.cloudflare", WASM), CLEAN);
    assert_eq!(found(forwarded_for, NATIVE), CLEAN);
    assert_eq!(found(forwarded_for, ""), CLEAN);
    // A declaration with a problem of its own is reported once, as that.
    assert_eq!(
        found("ClientAddressSource.forwarded_for", WASM),
        ["app.jadpo configuration.client_address_hops_invalid: `forwarded_for` needs `hops:`"]
    );
}

#[test]
fn a_worker_may_keep_files_in_s3_where_it_may_not_on_disk() {
    let on_disk = app(&declared(NATIVE, WASM), "");
    let in_s3 = on_disk.replace(
        "            driver: Driver.disk\n            path: \"/var/lib/cafe/sheets\"\n",
        "            driver: Driver.s3\n            host: \"https://cafe.r2.cloudflarestorage.com\"\n            region: \"auto\"\n            bucket: \"sheets\"\n            credential: {\n                key_id: config.files_key_id\n                secret: config.files_secret\n            }\n",
    );
    let config = (
        "config.jadpo",
        "config {\n    files_key_id: Text\n    files_secret: Text {\n        secret: true\n    }\n}\n",
    );
    assert_eq!(problems_with(&in_s3, &[config]), CLEAN);
    // The same store on disk is refused, naming the driver it can use.
    assert_eq!(
        problems_with(&on_disk, &[config]),
        [
            "app.jadpo deployable.target_unsupported: `office` can't use `sheets` on Workers, which has no disk"
        ]
    );
}

/// The café's Matter connection, `home`, which the café's domain calls,
/// and its setting.
const HOME: &str = "        home: {\n            driver: Driver.matter\n            fabric: config.home_fabric\n            domains: [cafe]\n        }\n";

const HOME_CONFIG: (&str, &str) = (
    "config.jadpo",
    "config {\n    /// The fabric's keys.\n    home_fabric: Matter.Fabric\n}\n",
);

/// An action looking at the fabric's devices, which each note added runs
/// on the kiosk and, with `nightly`, a schedule on the office.
fn looking(nightly: bool) -> Vec<(&'static str, &'static str)> {
    let mut files = vec![
        HOME_CONFIG,
        (
            "policy.jadpo",
            "use cafe\n\npolicy {\n    actions: {\n        cafe.keep_sheet: [Access.public]\n        cafe.look_devices: [Access.system]\n    }\n}\n",
        ),
        (
            "domains/cafe/actions/look_devices.jadpo",
            "use app { home }\n\n/// Looks at the fabric's devices.\naction look_devices() -> Unit {\n    var page: Page<Matter.Device> = home.devices.list()\n}\n",
        ),
        (
            "domains/cafe/subscribers/look_on_note.jadpo",
            "use cafe/actions { look_devices }\nuse cafe/events { NoteAdded }\n\n/// Looks at the devices when a note is added.\nsubscriber look_on_note {\n    on: NoteAdded\n    run: look_devices()\n}\n",
        ),
    ];
    if nightly {
        files.push((
            "domains/cafe/schedules/look_nightly.jadpo",
            "use cafe/actions { look_devices }\n\n/// Looks at the devices each night.\nschedule look_nightly {\n    every: 1d\n    run: look_devices()\n}\n",
        ));
    }
    files
}

/// A Worker that calls `home.devices` is refused: the controller runs
/// natively (area 11, "Where it runs"; chunk MT3).
#[test]
fn a_worker_that_calls_the_devices_is_refused() {
    let more = looking(false);
    let application = |kiosk: &str| app(&declared(kiosk, NATIVE), HOME);
    assert_eq!(
        problems_with(&application(WASM), &more),
        [
            "app.jadpo deployable.target_unsupported: `kiosk` can't reach `home` on Workers, which can't reach the devices' network"
        ]
    );
    assert_eq!(problems_with(&application(NATIVE), &more), CLEAN);
    // The deployable that calls it keeps the connection; the other
    // doesn't.
    let reached = reached_connections(&declared(NATIVE, NATIVE), HOME, &more);
    assert!(reached[0].contains(&"home".to_string()), "{reached:?}");
    assert!(!reached[1].contains(&"home".to_string()), "{reached:?}");
}

/// One deployable holds the fabric: a second that reaches it is
/// refused (`deployable.matter_shared`).
#[test]
fn one_deployable_reaches_the_fabric() {
    let application = app(&declared(NATIVE, NATIVE), HOME);
    assert_eq!(
        problems_with(&application, &looking(true)),
        [
            "app.jadpo deployable.matter_shared: `kiosk` and `office` both reach `home`, whose fabric one deployable holds"
        ]
    );
}

/// Where deployables are declared, a border router no one of them reaches
/// is refused, once each API is served and each trigger run: until then
/// what isn't may be what reaches it (area 11, "Jadpo as a border router").
#[test]
fn a_border_router_no_deployable_reaches_is_refused() {
    let routing = HOME.replace(
        "            domains: [cafe]\n",
        "            domains: [cafe]\n            thread: {\n                dataset: config.thread_dataset\n                radio: config.thread_radio\n                border_router: true\n            }\n",
    );
    let config = (
        "config.jadpo",
        "config {\n    /// The fabric's keys.\n    home_fabric: Matter.Fabric\n    /// The Thread network.\n    thread_dataset: Matter.ThreadDataset\n    /// Its radio.\n    thread_radio: FilePath\n}\n",
    );
    let both = declared(NATIVE, NATIVE);
    assert_eq!(
        problems_with(&app(&both, &routing), &[config]),
        [
            "app.jadpo connection.border_router_unused: `home` makes Jadpo a border router, and no code the app runs reaches `home`"
        ]
    );
    let mut looked = looking(false);
    looked.retain(|(path, _)| *path != "config.jadpo");
    looked.push(config);
    assert_eq!(problems_with(&app(&both, &routing), &looked), CLEAN);
    // The subscriber that reaches it is run by no deployable, which is
    // said alone.
    let unrun = both.replace("            runs: [Trigger.subscribers]\n", "");
    let found = problems_with(&app(&unrun, &routing), &looked);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains(" deployable.unserved:")),
        "{found:#?}"
    );
    assert!(
        !found
            .iter()
            .any(|problem| problem.contains(" connection.border_router_unused:")),
        "{found:#?}"
    );
}

/// A border router needs Linux, so a build on another system is refused
/// for the deployable that holds the fabric, and for no other (area 11,
/// "Jadpo as a border router"; chunk MT16).
#[test]
fn a_border_router_is_built_for_linux_alone() {
    let routing = HOME.replace(
        "            domains: [cafe]\n",
        "            domains: [cafe]\n            thread: {\n                dataset: config.thread_dataset\n                radio: config.thread_radio\n                border_router: true\n            }\n",
    );
    let refused = |connection: &str, os: &str| -> Vec<Option<String>> {
        let db = Database::default();
        let application = app(&declared(NATIVE, NATIVE), connection);
        let config = "config {\n    /// The fabric's keys.\n    home_fabric: Matter.Fabric\n    /// The Thread network.\n    thread_dataset: Matter.ThreadDataset\n    /// Its radio.\n    thread_radio: FilePath\n}\n";
        let more = looking(false);
        let mut files: Vec<(&str, &str)> = vec![
            ("app.jadpo", application.as_str()),
            ("config.jadpo", config),
        ];
        files.extend(more.iter().filter(|(path, _)| *path != "config.jadpo"));
        files.extend(
            CAFE.iter()
                .filter(|(path, _)| !more.iter().any(|(again, _)| again == path)),
        );
        let project = support::project(&db, Layout::Project, &files);
        jadpo_check::deployables::deployables(&db, project)
            .list
            .iter()
            .map(|one| {
                let found = jadpo_check::deployables::border_router_refused(&db, project, one, os)?;
                assert_eq!(found.rule.id, "deployable.target_unsupported");
                Some(found.message)
            })
            .collect()
    };
    assert_eq!(
        refused(&routing, "macos"),
        [
            Some("`kiosk` can't be a border router on macOS, which this build is for".to_string()),
            None
        ]
    );
    assert_eq!(refused(&routing, "linux"), [None, None]);
    assert_eq!(refused(HOME, "macos"), [None, None]);
}

/// The connections each deployable reaches, by name, with `more` files.
fn reached_connections(
    deployables: &str,
    connections: &str,
    more: &[(&str, &str)],
) -> Vec<Vec<String>> {
    let db = Database::default();
    let application = app(deployables, connections);
    let mut files: Vec<(&str, &str)> = vec![("app.jadpo", application.as_str())];
    files.extend_from_slice(CAFE);
    files.retain(|(path, _)| !more.iter().any(|(again, _)| again == path));
    files.extend_from_slice(more);
    let project = support::project(&db, Layout::Project, &files);
    jadpo_check::deployables::reaches(&db, project)
        .iter()
        .map(|reached| reached.connections.keys().cloned().collect())
        .collect()
}

/// A record of a sheet, kept on the disk, which `read` alone reads.
const KEPT: &[(&str, &str)] = &[
    (
        "domains/cafe/entities/sheet.jadpo",
        "use app { sheets }\n\nentity Sheet {\n    id: Uuid\n    paper: File {\n        store: sheets\n        max_size: 1mb\n        types: [FileType.csv]\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/cafe/queries/kept_sheet.jadpo",
        "use cafe/entities { Sheet, SheetNotFound }\nuse cafe/types { KeptSheet }\n\nquery kept_sheet(sheet_id: Sheet.id) fails SheetNotFound -> KeptSheet {\n    from: Sheet\n    where: Sheet.id == sheet_id\n    missing: SheetNotFound\n}\n",
    ),
];

const KEPT_ROUTE: (&str, &str) = (
    "domains/cafe/routes/kept.jadpo",
    "use cafe/entities { Sheet }\nuse cafe/queries { kept_sheet }\n\n/// The sheets kept.\nroutes Kept {\n    prefix: /kept\n\n    /// One of them.\n    GET /{sheet_id: Sheet.id} {\n        authentication: RouteAuthentication.none\n        output: KeptSheet\n        run: kept_sheet(sheet_id)\n    }\n}\n",
);

/// A deployable that only reads records holding files still signs their
/// links, so it reaches the stores they are kept in, though nothing it
/// runs names one; one whose answers hold no file doesn't.
#[test]
fn a_deployable_that_only_sends_links_reaches_the_files() {
    let kiosk = |output: &'static str| {
        let mut more = KEPT.to_vec();
        more.push(("domains/cafe/types/kept_sheet.jadpo", output));
        more.push(KEPT_ROUTE);
        let quiet = declared("", "").replace("            runs: [Trigger.subscribers]\n", "");
        let more: Vec<(&str, &str)> = more;
        reached_connections(&quiet, "", &more)[0].clone()
    };
    assert_eq!(
        kiosk(
            "use cafe/entities { Sheet }\n\ntype KeptSheet = Output {\n    id: Sheet.id\n    paper: File\n}\n"
        ),
        ["cache", "sheets"]
    );
    assert_eq!(
        kiosk("use cafe/entities { Sheet }\n\ntype KeptSheet = Output {\n    id: Sheet.id\n}\n"),
        ["cache"]
    );
}

/// The files no record holds any more are deleted where subscribers run,
/// so that deployable reaches the stores records keep them in.
#[test]
fn a_deployable_that_runs_subscribers_reaches_the_files_records_hold() {
    let output = (
        "domains/cafe/types/kept_sheet.jadpo",
        "use cafe/entities { Sheet }\n\ntype KeptSheet = Output {\n    id: Sheet.id\n}\n",
    );
    let mut more = KEPT.to_vec();
    more.push(output);
    assert_eq!(
        reached_connections(&declared("", ""), "", &more)[0],
        ["cache", "sheets"]
    );
}
