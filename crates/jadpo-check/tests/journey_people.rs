//! Area 22's pages that know who is looking, in the checker: sign-in and
//! who may open a page follow from its routes and policy, a stage speaks
//! to the person whose turn it is, and every button is one that somebody
//! on the page may use.

use jadpo_db::Layout;

use crate::support;
use crate::support::claims::{ENGLISH, FILES, JOURNEY};

/// The problems with each change made in the one file that holds it.
fn with(changes: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (from, to) in changes {
        let mut held = files.iter_mut().filter(|(_, text)| text.contains(from));
        let (_, text) = held.next().expect(from);
        assert_eq!(text.matches(from).count(), 1, "{from}");
        *text = text.replace(from, to);
        assert!(held.next().is_none(), "{from}");
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

fn one(changes: &[(&str, &str)], rule: &str, message: &str) {
    assert_eq!(with(changes), [format!("{JOURNEY} {rule}: {message}")]);
}

const MADE_FOR: &str = "    made_for: Claim.claimant_id\n";

#[test]
fn a_page_three_kinds_of_people_open_has_no_problems() {
    assert_eq!(with(&[]), Vec::<String>::new());
}

#[test]
fn a_page_says_whom_its_words_are_for() {
    one(
        &[(MADE_FOR, "")],
        "journey.person_invalid",
        "The page doesn't say whom its words are for",
    );
    one(
        &[(
            "made_for: Claim.claimant_id",
            "made_for: FinanceRole.auditor",
        )],
        "journey.person_invalid",
        "`FinanceRole.auditor` can't open this page",
    );
    one(
        &[("made_for: Claim.claimant_id", "made_for: Claim.stage")],
        "journey.person_invalid",
        "`made_for:` doesn't name a kind of person",
    );
}

#[test]
fn whoever_a_stage_waits_for_reads_words_of_their_own() {
    for (from, key) in [
        (
            "                    manager_id: \"Can you approve this?\"\n",
            "submitted.seen_by.manager_id",
        ),
        (
            "                    others: \"Waiting for a manager\"\n",
            "submitted.seen_by.others",
        ),
        (
            "                    others: \"This claim is finished\"\n",
            "paid.seen_by.others",
        ),
    ] {
        assert_eq!(
            with(&[(from, "")]),
            [format!(
                "{ENGLISH} translation.wording_missing: `claim_money.stages.{key}` has no wording in `{ENGLISH}`"
            )]
        );
    }
    // Someone it isn't waiting for may have words of their own too.
    assert_eq!(
        with(&[(
            "                    others: \"This claim is finished\"\n",
            "                    others: \"This claim is finished\"\n                    payer: \"You've paid this\"\n"
        )]),
        Vec::<String>::new()
    );
}

#[test]
fn whoever_a_stage_waits_for_can_do_it_there() {
    one(
        &[("Claim.manager_id: 2d", "FinanceRole.auditor: 2d")],
        "journey.person_invalid",
        "`submitted` waits for `FinanceRole.auditor`, who can't open this page",
    );
    one(
        &[("Claim.manager_id: 2d", "FinanceRole.payer: 2d")],
        "journey.person_invalid",
        "`submitted` waits for `FinanceRole.payer`, and nothing on the page lets them move it on",
    );
    one(
        &[("Claim.manager_id: 2d", "Claim.stage: 2d")],
        "journey.person_invalid",
        "`Claim.stage` isn't a kind of person",
    );
}

#[test]
fn a_button_nobody_on_the_page_may_use_is_refused() {
    let found = with(&[(
        "claims.pay_claim: [FinanceRole.payer]",
        "claims.pay_claim: [FinanceRole.auditor]",
    )]);
    assert!(
        found.contains(&format!(
            "{JOURNEY} journey.button_unusable: Nobody who may open this page may use `pay`"
        )),
        "{found:?}"
    );
}

#[test]
fn a_page_anyone_may_open_has_no_button_that_needs_signing_in() {
    let found = with(&[
        (
            "        output: ClaimView\n        run: claim_by_id(claim_id)",
            "        authentication: RouteAuthentication.none\n        output: ClaimView\n        run: claim_by_id(claim_id)",
        ),
        (
            "read: [claimant_id, manager_id, FinanceRole.payer]",
            "read: [Access.public]",
        ),
    ]);
    assert!(
        found.contains(&format!(
            "{JOURNEY} journey.button_unusable: `withdraw` needs someone signed in, and this page never asks"
        )),
        "{found:?}"
    );
}

#[test]
fn only_narrows_who_may_open_a_page() {
    // Kept to finance, the page speaks to them, and the others' buttons
    // would show to nobody.
    let found = with(&[(MADE_FOR, "    only: [FinanceRole.payer]\n")]);
    assert!(
        found.contains(&format!(
            "{JOURNEY} journey.button_unusable: Nobody who may open this page may use `approve`"
        )),
        "{found:?}"
    );
    let only = |written: &str| with(&[(MADE_FOR, &format!("{MADE_FOR}    only: {written}\n"))]);
    for (written, message) in [
        (
            "[FinanceRole.auditor]",
            "`only:` lets in `FinanceRole.auditor`, and `GET /api/claims/{claim_id}` refuses them",
        ),
        ("[Claim.manager_id]", "`Claim.manager_id` isn't a role"),
        ("[]", "`only:` names nobody"),
    ] {
        let found = only(written);
        assert!(
            found.contains(&format!("{JOURNEY} journey.only_invalid: {message}")),
            "{found:?}"
        );
    }
}
