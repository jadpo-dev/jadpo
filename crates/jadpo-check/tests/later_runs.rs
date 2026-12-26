//! `later.run` and `later.cancel` in the checker (area 12, "Running an
//! action later"; chunk SC1): only an action calls them; `run:` is one
//! call of an action of the same domain, its arguments and the key saved
//! with the run; `after:` is above zero; and the action run, as the
//! system, is held to what lets the system in.

use crate::support;

use jadpo_db::{Database, Layout};

const HEATER: &str = r#"/// A heater the app switches.
entity Heater {
    id: Uuid
    switched_on: Bool

    policy: {
        create: [Access.system]
        read: [Access.system]
        update: [Access.system]
    }
}
"#;

const END: &str = r#"use home/entities { Heater, HeaterNotFound }

/// Switches a heater off once its boost is over.
action end_boost(heater_id: Heater.id) fails HeaterNotFound -> Heater {
    return attempt Heater.update(heater_id) {
        set: {
            switched_on: false
        }
    }
}
"#;

const BOOST_PATH: &str = "domains/home/actions/boost_heater.jadpo";

/// `boost_heater` asking for `later` after switching the heater on.
fn boost(later: &str) -> String {
    format!(
        r#"use home/entities {{ Heater, HeaterNotFound }}
use home/actions {{ end_boost }}

/// Switches a heater on, and off again later.
action boost_heater(heater_id: Heater.id) fails HeaterNotFound -> Heater {{
    var heater: Heater = attempt Heater.update(heater_id) {{
        set: {{
            switched_on: true
        }}
    }}
    {later}
    return heater
}}
"#
    )
}

fn files<'a>(changed: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut out: Vec<(&str, &str)> = vec![
        ("app.jadpo", "application {}\n"),
        ("domains/home/entities/heater.jadpo", HEATER),
        ("domains/home/actions/end_boost.jadpo", END),
    ];
    for (path, text) in changed {
        match out.iter_mut().find(|(known, _)| known == path) {
            Some(file) => file.1 = text,
            None => out.push((path, text)),
        }
    }
    out
}

fn rules(changed: &[(&str, &str)]) -> Vec<String> {
    support::rules(Layout::Project, &files(changed))
}

#[test]
fn a_later_run_is_kept_beside_the_asking_actions_events() {
    let text = boost("later.run(after: 1h, key: heater_id, run: end_boost(heater_id))");
    let changed = [(BOOST_PATH, text.as_str())];
    assert_eq!(rules(&changed), Vec::<String>::new());
    let db = Database::default();
    let project = support::project(&db, Layout::Project, &files(&changed));
    let calling = jadpo_check::later::calling(&db, project);
    assert!(calling.contains("boost_heater"), "{calling:?}");
    let targets = jadpo_check::later::targets(&db, project);
    assert_eq!(
        targets.iter().map(|key| key.name()).collect::<Vec<_>>(),
        ["end_boost"]
    );
    let schema = jadpo_check::data::schema(&db, project);
    let main = schema.stores.get("main").expect("main");
    for table in ["jadpo_later", "jadpo_outbox", "jadpo_deliveries"] {
        assert!(main.tables.contains_key(table), "{table}");
    }
    // Without a key, the same.
    let unkeyed = boost("later.run(after: 30m, run: end_boost(heater_id))");
    assert_eq!(
        rules(&[(BOOST_PATH, unkeyed.as_str())]),
        Vec::<String>::new()
    );
}

#[test]
fn only_an_action_asks_for_a_later_run() {
    let function = r#"use home/entities { Heater }
use home/actions { end_boost }

function soon(heater_id: Heater.id) -> Unit {
    later.cancel(heater_id)
}
"#;
    let found = rules(&[("domains/home/functions/soon.jadpo", function)]);
    assert!(found.contains(&"later.context".to_string()), "{found:?}");
}

#[test]
fn a_later_run_is_one_call_of_an_action_after_a_delay() {
    for (later, rule) in [
        (
            "later.run(after: 0s, run: end_boost(heater_id))",
            "later.after_invalid",
        ),
        ("later.run(after: 1h, run: end_boost)", "later.run_invalid"),
        ("later.run(after: 1h, run: 1)", "later.run_invalid"),
    ] {
        let text = boost(later);
        let found = rules(&[(BOOST_PATH, text.as_str())]);
        assert!(found.contains(&rule.to_string()), "{later}: {found:?}");
    }
    let missing = boost("later.run(after: 1h)");
    let found = rules(&[(BOOST_PATH, missing.as_str())]);
    assert!(
        found.contains(&"later.run_invalid".to_string()),
        "{found:?}"
    );
}

#[test]
fn a_later_run_from_an_action_writing_no_store_has_nowhere_to_wait() {
    let idle = r#"use home/entities { Heater }
use home/actions { end_boost }

/// Asks for the boost to end, writing nothing itself.
action plan_end(heater_id: Heater.id) -> Unit {
    later.run(after: 1h, run: end_boost(heater_id))
}
"#;
    let found = rules(&[("domains/home/actions/plan_end.jadpo", idle)]);
    assert_eq!(found, ["event.store_required"], "{found:?}");
}

#[test]
fn a_later_run_reaching_what_the_system_isnt_let_in_to_is_refused() {
    let people = HEATER.replace("update: [Access.system]", "update: [Access.authenticated]");
    let text = boost("later.run(after: 1h, key: heater_id, run: end_boost(heater_id))");
    let found = rules(&[
        ("domains/home/entities/heater.jadpo", people.as_str()),
        (BOOST_PATH, text.as_str()),
    ]);
    assert!(
        found.contains(&"policy.system_grant_missing".to_string()),
        "{found:?}"
    );
}
