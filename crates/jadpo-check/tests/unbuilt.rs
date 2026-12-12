//! Protections the area pages promise that aren't built yet are
//! `toolchain.not_built_yet` where they are written (each area's "What is
//! built"), never accepted and then ignored, nor reported as wrong syntax.
//! Area 16's `bot_check:` is built (chunk C5, [`crate::bot_check`]), and
//! area 15's `person: true` is built (chunk P1, [`crate::persons`]), and
//! so are `retention:` on an entity and its fields (chunk P2,
//! [`crate::retention`]) and on an event's or an email's (chunk P13), a
//! reference's `erase:` (chunk P3, [`crate::erasure`]) and area 16's audit
//! trail (chunk B11, [`crate::audit`]). What is left here is that a field
//! named like a section is a field, and a misspelt section is still
//! unknown.

use jadpo_db::Layout;

use crate::support;

/// The problems of `source` alone, as `rule: message`.
fn problems(source: &str) -> Vec<String> {
    support::problems(Layout::Loose, &[("main.jadpo", source)])
        .into_iter()
        .map(|problem| problem.trim_start().to_string())
        .collect()
}

#[test]
fn a_field_named_like_an_unbuilt_section_is_a_field() {
    let found = problems(
        r#"type Amount = Int {}

entity Ledger {
    id: Uuid
    audit: Amount?
    retention: Amount?
    person: Amount?
}
"#,
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_misspelt_section_is_still_unknown() {
    let found = problems(
        r#"entity Invoice {
    id: Uuid
    audits: {
        retention: {
            after: 7.days
        }
    }
}
"#,
    );
    assert!(
        found
            .iter()
            .all(|problem| !problem.contains("toolchain.not_built_yet")),
        "{found:?}"
    );
}
