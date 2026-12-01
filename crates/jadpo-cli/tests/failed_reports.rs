//! What a failed test reports besides its failure (area 13, "What a
//! failed test reports"; chunk W3): what ran, the test's trace in short,
//! with each delivery between its steps; the clock it failed at, and
//! where it started once `clock.advance` moved it; and how each operation
//! its `fakes:` scripts was used. Both in the report people read and in
//! `--json`.
//!
//! A booking with a courier, faked, needs no database. A kitchen, whose
//! orders are cooked by a subscriber once a chef is on shift, runs against
//! live PostgreSQL: the server `JADPO_TEST_DATABASE_URL` names or one
//! started from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1`
//! skips it.

use std::path::{Path, PathBuf};

use super::http::{jadpo, tempdir, write};

const COURIERS: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            environment: config.couriers_environment
        }
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    couriers_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
"#,
    ),
    (
        "shared/providers/acme_couriers/v1/package.jadpo",
        r#"/// Acme Couriers' booking API.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
"#,
    ),
    (
        "shared/providers/acme_couriers/v1/provider.jadpo",
        r#"/// Acme Couriers' booking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    error_code: "error.code"
}
"#,
    ),
    (
        "shared/providers/acme_couriers/v1/resources/bookings.jadpo",
        r#"public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        failures: [SlotTaken]
        source: PackageSource.written
        docs: "https://docs.acme-couriers.example/bookings"
    }
}
"#,
    ),
    (
        "shared/providers/acme_couriers/v1/types/postcode.jadpo",
        "/// Where a collection is.\npublic type Postcode = Text {\n    max_length: 8\n}\n",
    ),
    (
        "shared/providers/acme_couriers/v1/types/booking_id.jadpo",
        "/// The courier's reference for a booking.\npublic type BookingId = Text {\n    max_length: 40\n}\n",
    ),
    (
        "shared/providers/acme_couriers/v1/types/create_booking.jadpo",
        "/// What booking a collection takes.\npublic type CreateBooking = Object {\n    postcode: Postcode {\n        personal: PersonalData.contact\n    }\n}\n",
    ),
    (
        "shared/providers/acme_couriers/v1/types/booking.jadpo",
        "/// A booked collection.\npublic type Booking = Object {\n    id: BookingId\n}\n",
    ),
    (
        "shared/providers/acme_couriers/v1/failures/slot_taken.jadpo",
        "/// The slot went before the booking arrived.\npublic type SlotTaken = Failure {\n    kind: FailureKind.conflict\n    message: \"That slot is taken.\"\n}\n",
    ),
    (
        "domains/shipping/failures/slot_gone.jadpo",
        "/// The slot the customer chose has gone.\ntype SlotGone = Failure {\n    kind: FailureKind.conflict\n    message: \"That slot has gone; choose another.\"\n}\n",
    ),
    (
        "domains/shipping/actions/book.jadpo",
        r#"use app { couriers }
use shipping/failures { SlotGone }
use shared/providers/acme_couriers

/// Books a collection with the courier.
action book(postcode: AcmeCouriers.Postcode) fails SlotGone -> AcmeCouriers.Booking {
    return attempt couriers.bookings.create(
        AcmeCouriers.CreateBooking {
            postcode: postcode
        }
    ) {
        slot_taken: SlotGone
    }
}
"#,
    ),
    (
        "domains/shipping/actions/book.test.jadpo",
        r#"use app { couriers }
use shared/providers/acme_couriers

test "a collection books after the morning rush" {
    clock: "2026-03-02T09:00:00Z"
    fakes: {
        couriers.bookings.create: [slot_taken]
    }
    clock.advance(5m)
    var booked: AcmeCouriers.Booking = attempt book("N1 9GU")
    assert booked.id == "b-1"
}
"#,
    ),
];

const KITCHEN: &[(&str, &str)] = &[
    ("app.jadpo", "application {}\n"),
    (
        "domains/kitchen/entities/order.jadpo",
        r#"/// A dinner order.
entity Order {
    id: Uuid
    cooked_at: Instant?

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
"#,
    ),
    (
        "domains/kitchen/entities/chef.jadpo",
        r#"/// A chef on shift.
entity Chef {
    id: Uuid
    on_shift: Bool

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
"#,
    ),
    (
        "domains/kitchen/events/order_placed.jadpo",
        "use kitchen/entities { Order }\n\n/// Someone placed an order.\ntype OrderPlaced = Event {\n    order_id: Order.id\n}\n",
    ),
    (
        "domains/kitchen/failures/no_chef.jadpo",
        "/// Nobody is on shift to cook.\ntype NoChef = Failure {\n    kind: FailureKind.unavailable\n    message: \"Nobody is cooking yet.\"\n}\n",
    ),
    (
        "domains/kitchen/queries/chefs.jadpo",
        r#"use kitchen/entities { Chef }

/// The chefs on shift.
query chefs() -> List<Chef> {
    from: Chef
    where: Chef.on_shift == true
    order: [Chef.id asc]
    limit: 10
}
"#,
    ),
    (
        "domains/kitchen/actions/place_order.jadpo",
        r#"use kitchen/entities { Order }
use kitchen/events { OrderPlaced }

/// Places an order; cooking it follows in a subscriber.
action place_order() -> Order {
    var order: Order = Order.create {
        set: {
            cooked_at: none
        }
    }
    emit OrderPlaced {
        order_id: order.id
    }
    return order
}
"#,
    ),
    (
        "domains/kitchen/actions/cook.jadpo",
        r#"use kitchen/entities { Order, OrderNotFound }
use kitchen/failures { NoChef }
use kitchen/queries { chefs }

/// Cooks an order, once a chef is on shift.
action cook(order_id: Order.id) fails OrderNotFound, NoChef -> Unit {
    if (list.count(chefs()) == 0) {
        reject NoChef {}
    }
    attempt Order.update(order_id) {
        set: {
            cooked_at: clock.now
        }
    }
}
"#,
    ),
    (
        "domains/kitchen/subscribers/cook_placed.jadpo",
        r#"use kitchen/actions { cook }
use kitchen/events { OrderPlaced }

/// Cooks each order placed.
subscriber cook_placed {
    on: OrderPlaced
    run: cook(event.order_id)
}
"#,
    ),
    (
        "domains/kitchen/actions/place_order.test.jadpo",
        r#"use kitchen/entities { Order }

test "an order is cooked once its retry comes round" {
    clock: "2026-10-20T18:00:00Z"
    var order: Order = place_order()
    clock.advance(30s)
    var cooked: Order = attempt Order.get(order.id)
    assert cooked.cooked_at == "2026-10-20T18:00:30Z"
}
"#,
    ),
];

fn project(name: &str, files: &[(&str, &str)]) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new(name);
    let root = dir.path().to_path_buf();
    for (path, text) in files {
        write(&root, path, text);
    }
    (dir, root)
}

/// `jadpo test`, which must fail one test: its plain report, and its
/// `--json` document's one failure.
fn failed(root: &Path) -> (String, serde_json::Value) {
    let ran = jadpo(root, &["test", "--seed", "1"]);
    assert_eq!(ran.code, 1, "{}{}", ran.stdout, ran.stderr);
    let ran_json = jadpo(root, &["test", "--seed", "1", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&ran_json.stdout).expect("json");
    let failure = json["data"]["tests"][0]["failure"].clone();
    assert!(failure.is_object(), "{json}");
    (ran.stdout, failure)
}

/// The lines of `report` from the one starting `label:` up to the next
/// label, each with its trailing spaces trimmed.
fn field<'r>(report: &'r str, label: &str) -> Vec<&'r str> {
    let start = format!("  {label}: ");
    let mut lines = report.lines().skip_while(|line| !line.starts_with(&start));
    let Some(first) = lines.next() else {
        return Vec::new();
    };
    let mut out = vec![first.trim_end()];
    out.extend(
        lines
            .take_while(|line| line.starts_with(&" ".repeat(start.len())))
            .map(str::trim_end),
    );
    out
}

#[test]
fn a_failed_tests_report_tells_what_ran_its_clock_and_its_fakes() {
    let (_dir, root) = project("failed-report-fakes", COURIERS);
    let (report, failure) = failed(&root);
    assert_eq!(failure["code"], "test.unexpected_failure", "{failure}");
    assert_eq!(
        field(&report, "what ran"),
        [
            "  what ran: action book                      failed slot_gone",
            "              call couriers.bookings.create  failed slot_taken",
        ],
        "{report}"
    );
    assert_eq!(
        field(&report, "clock"),
        ["  clock: 2026-03-02T09:05:00Z, moved on from 2026-03-02T09:00:00Z"],
        "{report}"
    );
    assert_eq!(
        field(&report, "fakes"),
        ["  fakes: couriers.bookings.create  1 scripted, 1 used"],
        "{report}"
    );
    // They come before the rule and the rerun.
    let at = |text: &str| {
        report
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {report}"))
    };
    assert!(at("  what ran:") < at("  clock:"), "{report}");
    assert!(at("  fakes:") < at("  rule:"), "{report}");

    let ran = failure["ran"].as_array().expect("ran");
    assert_eq!(ran.len(), 2, "{failure}");
    assert_eq!(ran[0]["kind"], "action");
    assert_eq!(ran[0]["name"], "book");
    assert_eq!(ran[0]["ended"], "failed");
    assert_eq!(ran[0]["code"], "slot_gone");
    assert_eq!(
        ran[0]["place"], "domains/shipping/actions/book.jadpo:6",
        "{failure}"
    );
    assert_eq!(ran[1]["depth"], 1);
    assert_eq!(ran[1]["kind"], "call");
    assert_eq!(ran[1]["name"], "couriers.bookings.create");
    assert_eq!(ran[1]["code"], "slot_taken");
    assert_eq!(failure["clock"]["at"], "2026-03-02T09:05:00Z");
    assert_eq!(failure["clock"]["from"], "2026-03-02T09:00:00Z");
    assert_eq!(
        failure["fakes"],
        serde_json::json!([{ "operation": "couriers.bookings.create", "scripted": 1, "called": 1 }])
    );
}

#[test]
fn a_fakes_own_failure_isnt_told_again_on_its_fakes_line() {
    let mut files: Vec<(&str, &str)> = COURIERS.to_vec();
    let test = files
        .iter_mut()
        .find(|(path, _)| path.ends_with("book.test.jadpo"))
        .expect("the test");
    test.1 = r#"use app { couriers }
use shipping/failures { SlotGone }

test "a taken slot is the app's own failure" {
    fakes: {
        couriers.bookings.create: [slot_taken, unavailable]
    }
    assert book("N1 9GU") fails SlotGone
}
"#;
    let (_dir, root) = project("failed-report-fake-unused", &files);
    let (report, failure) = failed(&root);
    assert_eq!(failure["code"], "test.fake_unused", "{failure}");
    assert!(field(&report, "fakes").is_empty(), "{report}");
    assert_eq!(field(&report, "clock"), ["  clock: 2000-01-01T00:00:00Z"]);
    assert!(failure.get("fakes").is_none(), "{failure}");
    assert_eq!(failure["ran"][1]["name"], "couriers.bookings.create");
}

#[test]
fn a_failed_tests_report_tells_each_delivery_between_its_steps() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project("failed-report-deliveries", KITCHEN);
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    let (report, failure) = failed(&root);
    assert_eq!(failure["code"], "test.assertion_failed", "{failure}");
    // The retry after the first attempt comes round with the clock, and
    // fails again, waiting twice as long.
    assert_eq!(
        field(&report, "what ran"),
        [
            "  what ran: action place_order    1 OrderPlaced emitted",
            "              write Order.create  1 row",
            "            then cook_placed      on OrderPlaced, retry at 18:00:30",
            "              action cook         failed no_chef",
            "                query chefs       0 rows",
            "            then cook_placed      on OrderPlaced, retry at 18:01:30",
            "              action cook         failed no_chef",
            "                query chefs       0 rows",
            "            query Order.get       1 row",
        ],
        "{report}"
    );
    assert_eq!(
        field(&report, "clock"),
        ["  clock: 2026-10-20T18:00:30Z, moved on from 2026-10-20T18:00:00Z"],
        "{report}"
    );
    let ran = failure["ran"].as_array().expect("ran");
    let then: Vec<&serde_json::Value> = ran.iter().filter(|step| step["kind"] == "then").collect();
    assert_eq!(then.len(), 2, "{failure}");
    assert_eq!(then[0]["name"], "cook_placed");
    assert_eq!(then[0]["event"], "OrderPlaced");
    assert_eq!(then[0]["ended"], "retrying");
    assert_eq!(then[0]["attempt"], 1);
    assert_eq!(then[0]["retryAt"], "2026-10-20T18:00:30Z");
    assert_eq!(then[1]["attempt"], 2);
    assert_eq!(then[1]["retryAt"], "2026-10-20T18:01:30Z");
    assert_eq!(
        ran[0]["emitted"],
        serde_json::json!([{ "event": "OrderPlaced", "count": 1 }])
    );
}
