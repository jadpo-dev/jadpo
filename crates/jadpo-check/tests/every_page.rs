//! What a link on every page may say of who sees it, and the buttons there
//! (area 22, "A header and footer").

use jadpo_db::Layout;

use crate::support;
use crate::support::claims::{ENGLISH, FILES};

const SITE: &str = "application {\n    site: {\n        header: {\n            about: /about\n            leave: {\n                on_press: POST /api/session/end\n                goes_to: /about\n                shown_to: Viewer.signed_in\n            }\n        }\n    }\n";

/// The problems of the claims with a header, once each of `changes` is made.
fn problems(changes: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (path, from, to) in [
        ("app.jadpo", "application {\n", SITE),
        (
            ENGLISH,
            "    claim_moved_on:",
            "    about: \"About us\"\n    claim_moved_on:",
        ),
    ] {
        let mut held = files.iter_mut().filter(|(held, _)| *held == path);
        let (_, text) = held.next().expect("the file");
        *text = text.replacen(from, to, 1);
    }
    for (path, text) in [
        (
            "shared/translations/en_gb.jadpo",
            "translations {\n    site: \"Claims\" {\n        header: {\n            about: \"About\"\n            leave: \"Sign out\"\n        }\n    }\n}\n",
        ),
        (
            "domains/claims/pages/about.jadpo",
            "/// About us.\npage About {\n    path: /about\n}\n",
        ),
        (
            "domains/claims/types/why_input.jadpo",
            "/// Why someone goes.\ntype WhyInput = Input {\n    why: Text\n}\n",
        ),
        (
            "domains/claims/actions/sign_out.jadpo",
            "use claims/types { WhyInput }\n\n/// Signs someone out of this browser.\naction sign_out() -> Unit {\n    sessions.end()\n}\n\n/// Says why first.\naction sign_out_saying(input: WhyInput) -> Unit {\n    sessions.end()\n}\n",
        ),
        (
            "domains/claims/routes/api_session.jadpo",
            "use claims/actions { sign_out, sign_out_saying }\nuse claims/types { WhyInput }\n\n/// Being signed in.\nroutes ApiSession {\n    prefix: /api/session\n\n    /// Signs out.\n    POST /end {\n        status: SuccessStatus.no_content\n        run: sign_out()\n    }\n\n    /// Signs out, saying why.\n    POST /end-saying {\n        input: WhyInput\n        status: SuccessStatus.no_content\n        run: sign_out_saying(input)\n    }\n}\n",
        ),
    ] {
        files.push((path, text.to_string()));
    }
    for (from, to) in changes {
        let mut held = files.iter_mut().filter(|(_, text)| text.contains(from));
        let (_, text) = held.next().unwrap_or_else(|| panic!("nothing has {from}"));
        *text = text.replacen(from, to, 1);
        assert!(held.next().is_none(), "{from}");
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|line| line.contains("page.") || line.contains("journey.route"));
    found
}

#[test]
fn a_header_is_for_whoever_is_signed_in_and_signs_them_out() {
    assert_eq!(problems(&[]), Vec::<String>::new());
    assert_eq!(
        problems(&[("Viewer.signed_in", "Viewer.signed_out")]),
        Vec::<String>::new()
    );
}

#[test]
fn a_button_on_every_page_needs_nothing_said() {
    let press = "on_press: POST /api/session/end\n";
    for (from, to, told) in [
        (
            press,
            "on_press: POST /api/claims/{claim_id}/withdraw\n",
            "app.jadpo page.link_invalid: Nothing gives `leave` its `claim_id`",
        ),
        (
            press,
            "on_press: POST /api/session/end-saying\n",
            "app.jadpo page.link_invalid: Nothing gives `leave` its `why`",
        ),
        (
            "                goes_to: /about\n",
            "",
            "app.jadpo page.link_invalid: `leave` doesn't say which page comes next",
        ),
        (
            "Viewer.signed_in",
            "Viewer.known",
            "app.jadpo page.link_invalid: `shown_to:` doesn't say who sees it",
        ),
        (
            "Viewer.signed_in",
            "signed_in",
            "app.jadpo page.link_invalid: `shown_to:` doesn't say who sees it",
        ),
        (
            "    browser_session: {\n        cookie: \"claims_session\"\n    }\n",
            "    api_token: {}\n",
            "app.jadpo page.link_invalid: Nobody is signed in on this app's pages",
        ),
    ] {
        assert_eq!(problems(&[(from, to)]), [told], "{to}");
    }
    // What only reads is a link's to open.
    let reads = problems(&[(press, "on_press: GET /api/claims/{claim_id}\n")]);
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert!(reads[0].contains("journey.route_invalid"), "{reads:?}");
}

#[test]
fn a_way_round_leads_to_pages_there_are() {
    let site = "    site: {\n";
    let with = |more: &str| format!("    site: {{\n{more}");
    let sidebar = with("        sidebar: {\n            more: /about\n        }\n");
    let words = (
        "site: \"Claims\" {\n",
        "site: \"Claims\" {\n        sidebar: {\n            more: \"More\"\n        }\n",
    );
    assert_eq!(
        problems(&[(site, sidebar.as_str()), words]),
        Vec::<String>::new()
    );
    for (more, told) in [
        (
            "        breadcrumbs: Viewer.signed_in\n",
            "app.jadpo page.link_invalid: `breadcrumbs:` is `true` or `false`",
        ),
        (
            "        search: /nowhere\n",
            "app.jadpo page.link_invalid: The page at `/nowhere` can't be searched from the others",
        ),
        (
            "        search: /about\n",
            "app.jadpo page.link_invalid: The page at `/about` can't be searched from the others",
        ),
        (
            "        sidebar: {\n            more: /nowhere\n        }\n",
            "app.jadpo page.link_invalid: No page of the app is at `/nowhere`",
        ),
    ] {
        let site_with = with(more);
        let found = problems(&[(site, site_with.as_str())]);
        assert!(
            found.iter().any(|line| line.starts_with(told)),
            "{more}: {found:?}"
        );
    }
    let on = with("        breadcrumbs: true\n");
    assert_eq!(problems(&[(site, on.as_str())]), Vec::<String>::new());
}
