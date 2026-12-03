//! When the other app changes (area 11; area 14, "`jadpo package update`
//! and `remove`"; chunk K10): the shop's package of the depot's API made
//! again by `jadpo package update`, the next minor version for an additive
//! change and a new major beside it for a breaking one; the shop's `jadpo
//! check` saying when its package is out of date; and, in one repository,
//! the depot's `jadpo check` naming the shop's call a change to its API
//! breaks, until the shop's package is made again and the call moved.
//!
//! The depot is area 12's publishing app and the shop area 11's, whose
//! `send_parcel` calls the depot, as `app_packages` sets them up.

use std::path::Path;

use crate::app_packages::{depot, jadpo, ok, shop};
use crate::http::{tempdir, write};

/// What `jadpo package update depot` prints once the depot's `ShipRequest`
/// gains a field callers may leave out.
const MINOR: &str = "Updated Depot.v1 from 1.0.0 to 1.1.0
    folder  packages/depot/v1
    source  app ../depot
    read    exactly, from its x-jadpo fields

  Changes since 1.0.0
    ~ type ShipRequest  used by the app

package updated: Depot.v1 1.1.0, 1 changed

next: jadpo check  checks the app against 1.1.0
";

/// Area 11's screen, plain: the update once `ShipRequest` gains a field
/// callers must send.
const BESIDE: &str = "Added Depot.v2 2.0.0 beside Depot.v1
    folder  packages/depot/v2
    source  app ../depot
    read    exactly, from its x-jadpo fields

  Breaks since Depot.v1 1.0.0
    + ShipRequest.weight_grams  callers must send it

  Calls to move to Depot.v2
    ~ depot.parcels.create      domains/orders/actions/send_parcel.jadpo:6

package added: Depot.v2 2.0.0, 1 break, 1 call to move

next: jadpo check  lists what to move to Depot.v2
";

/// Area 11's error, plain: the depot's check naming the shop's call.
const BROKEN: &str = "error: This change breaks `../shop`'s call to `parcels.create`
 --> ../shop/domains/orders/actions/send_parcel.jadpo:6:5
  |
6 |     depot.parcels.create(request)
  |     ^^^^^^^^^^^^^^^^^^^^ through Depot.v1 1.0.0
  reason: `../shop` calls it through the package it made from this app's API, and callers must now send `ShipRequest.weight_grams`.
  next: Keep the API as it was, or run `jadpo package update depot` in `../shop` and move this call to the new major version it adds, in this change (agent)
  rule: install.call_broken
  help: https://jadpo.dev/docs/errors/install.call_broken
";

/// Area 11's alert, plain.
const OUT_OF_DATE: &str = "alert: `Depot.v1` 1.0.0 is out of date: `../depot`'s API has changed since it was made, and `jadpo package update depot` makes it again\n";

/// The depot's `ShipRequest` with `weight_grams`, which callers must send
/// when `required` and may leave out otherwise.
fn weigh_parcels(depot: &Path, required: bool) {
    let optional = if required {
        ""
    } else {
        "        optional: true\n"
    };
    write(
        depot,
        "domains/shipping/types/ship_request.jadpo",
        &format!(
            "use shipping/types {{ TrackingCode }}

/// A parcel to ship.
type ShipRequest = Input {{
    tracking_code: TrackingCode
    /// How heavy the parcel is, in grams.
    weight_grams: Int {{
        min: 1
{optional}    }}
}}
"
        ),
    );
    // Its API record, as the depot's own check would write it.
    ok(depot, &["api", "update"]);
}

/// The depot and the shop in `dir`, the shop with the depot's package
/// added and checking.
fn both(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let depot = depot(dir);
    let (shop, _) = shop(dir);
    ok(&shop, &["package", "add", "../depot"]);
    ok(&shop, &["migrate", "new", "initial"]);
    ok(&shop, &["records", "update"]);
    ok(&shop, &["check"]);
    (depot, shop)
}

fn lock(root: &Path) -> String {
    std::fs::read_to_string(root.join("jadpo.lock")).expect("a lock")
}

/// Runs git in `dir`, as a person sets up one repository holding both
/// apps.
fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.test")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// An additive change to the depot's API: the shop's check passes and says
/// its package is out of date, and the update makes it again as the next
/// minor version, in place, after which nothing is out of date.
#[test]
fn an_additive_change_is_the_next_minor_version() {
    let dir = tempdir::Dir::new("app-changes-minor");
    let (depot, shop) = both(dir.path());
    let same = jadpo(&shop, &["package", "update", "depot"]);
    assert_eq!(same.stdout, "Depot.v1 is up to date: 1.0.0, app ../depot\n");

    weigh_parcels(&depot, false);
    let checked = jadpo(&shop, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    assert!(checked.stdout.contains(OUT_OF_DATE), "{}", checked.stdout);

    let updated = jadpo(&shop, &["package", "update", "depot"]);
    assert_eq!(updated.code, 0, "{}{}", updated.stdout, updated.stderr);
    assert_eq!(updated.stdout, MINOR);
    let locked = jadpo_db::parse_lock(&lock(&shop)).expect("a lock that reads");
    assert_eq!(locked.len(), 1, "{locked:?}");
    assert!(
        matches!(&locked[0].source, jadpo_db::Source::App { version, from, .. } if version == "1.1.0" && from == "../depot"),
        "{locked:?}"
    );
    let checked = jadpo(&shop, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    assert!(!checked.stdout.contains("alert:"), "{}", checked.stdout);
    let again = jadpo(&shop, &["package", "update", "depot"]);
    assert_eq!(
        again.stdout,
        "Depot.v1 is up to date: 1.1.0, app ../depot\n"
    );
}

/// The done condition: in one repository, a breaking change to the
/// depot's API names the shop's call in the depot's check, an acceptance
/// or not; the shop's update adds `Depot.v2` beside `Depot.v1`, listing
/// the call to move; and once the shop has moved, the depot checks.
#[test]
fn a_breaking_change_names_the_other_apps_call() {
    let dir = tempdir::Dir::new("app-changes-major");
    let (depot, shop) = both(dir.path());
    git(dir.path(), &["init", "-q", "-b", "main"]);
    // Nothing broken while the shop's package is the depot's API.
    ok(&depot, &["check"]);

    weigh_parcels(&depot, true);
    let checked = jadpo(&depot, &["check"]);
    assert_eq!(checked.code, 1, "{}{}", checked.stdout, checked.stderr);
    let said = format!("{}{}", checked.stdout, checked.stderr);
    assert!(said.contains(BROKEN), "{said}");
    assert_eq!(said.matches("rule: ").count(), 1, "{said}");

    let planned = jadpo(&shop, &["package", "update", "depot", "--plan"]);
    assert_eq!(planned.code, 0, "{}{}", planned.stdout, planned.stderr);
    assert!(
        planned
            .stdout
            .starts_with("Would add Depot.v2 2.0.0 beside Depot.v1\n"),
        "{}",
        planned.stdout
    );
    assert!(!dir.path().join("shop/packages/depot/v2").exists());

    let updated = jadpo(&shop, &["package", "update", "depot"]);
    assert_eq!(updated.code, 0, "{}{}", updated.stdout, updated.stderr);
    assert_eq!(updated.stdout, BESIDE);
    let locked = jadpo_db::parse_lock(&lock(&shop)).expect("a lock that reads");
    let held: Vec<(&str, &str)> = locked
        .iter()
        .filter_map(|line| match &line.source {
            jadpo_db::Source::App { version, from, .. } if from == "../depot" => {
                Some((line.package.as_str(), version.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(held, vec![("Depot.v1", "1.0.0"), ("Depot.v2", "2.0.0")]);
    // Still broken: the shop's call goes through `Depot.v1`.
    let still = jadpo(&depot, &["check"]);
    assert_eq!(still.code, 1, "{}{}", still.stdout, still.stderr);
    // The older version, held while callers move, is meant to be behind.
    let moving = jadpo(&shop, &["check"]);
    assert!(
        !moving.stdout.contains("alert: `Depot.v1`"),
        "{}",
        moving.stdout
    );

    // The shop moves: its connection to `Depot.v2`, then `Depot.v1` gone.
    let app = std::fs::read_to_string(shop.join("app.jadpo")).expect("app.jadpo");
    write(
        &shop,
        "app.jadpo",
        &app.replace("package: Depot.v1", "package: Depot.v2"),
    );
    ok(&shop, &["package", "remove", "Depot.v1"]);
    ok(&shop, &["check"]);
    let fixed = jadpo(&depot, &["check"]);
    assert_eq!(fixed.code, 0, "{}{}", fixed.stdout, fixed.stderr);
}

/// The depot's API gone altogether breaks every call through its package.
#[test]
fn an_api_gone_breaks_every_call() {
    let dir = tempdir::Dir::new("app-changes-gone");
    let (depot, _) = both(dir.path());
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for gone in ["routes/parcels.jadpo", "types/ship_request.jadpo"] {
        std::fs::remove_file(depot.join("domains/shipping").join(gone)).expect("removed");
    }
    let _ = jadpo(&depot, &["check"]);
    let checked = jadpo(&depot, &["check"]);
    let said = format!("{}{}", checked.stdout, checked.stderr);
    assert_eq!(checked.code, 1, "{said}");
    assert!(said.contains("rule: install.call_broken"), "{said}");
    assert!(said.contains("`POST /parcels` is gone"), "{said}");
}
