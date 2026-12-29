//! `application { keeps: }` in the checker (area 22, "Kept between
//! visits"; chunk PG10): what a browser holds is made without asking
//! anyone anything, and fills a placeholder the app's routes have.

use jadpo_db::Layout;

use crate::support;

const APP: &str = "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n    keeps: {\n        hamper_id: {\n            made_by: POST /api/hampers\n            lasts: 30d\n        }\n    }\n}\n";
const ROUTES: &str = "use picnic/actions { clear_hamper, start_hamper }\nuse picnic/entities { Hamper }\nuse picnic/types { HamperMade }\n\n/// Hampers.\nroutes ApiHampers {\n    prefix: /api/hampers\n\n    /// A new one.\n    POST / {\n        authentication: RouteAuthentication.none\n        output: HamperMade\n        run: start_hamper()\n    }\n\n    /// Takes everything out.\n    POST /{hamper_id: Hamper.id}/clear {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: clear_hamper(hamper_id)\n    }\n}\n";

fn problems(app: &str, routes: &str) -> Vec<String> {
    with_id(
        app,
        routes,
        "Uuid",
        "Uuid(\"00000000-0000-4000-8000-000000000001\")",
    )
}

fn with_id(app: &str, routes: &str, ty: &str, value: &str) -> Vec<String> {
    let entity = format!(
        "/// What someone is choosing.\nentity Hamper {{\n    id: {ty}\n\n    policy: {{\n        read: [Access.public]\n    }}\n}}\n"
    );
    let makes = format!(
        "use picnic/entities {{ Hamper }}\nuse picnic/types {{ HamperMade }}\n\n/// Makes one.\naction start_hamper() -> HamperMade {{\n    return HamperMade {{\n        id: Hamper.id({value})\n    }}\n}}\n"
    );
    let mut found = support::problems(
        Layout::Project,
        &[
            ("app.jadpo", app),
            ("domains/picnic/entities/hamper.jadpo", &entity),
            (
                "domains/picnic/types/hamper_made.jadpo",
                "use picnic/entities { Hamper }\n\n/// A new hamper.\ntype HamperMade = Output {\n    id: Hamper.id\n}\n",
            ),
            ("domains/picnic/actions/start_hamper.jadpo", &makes),
            (
                "domains/picnic/actions/clear_hamper.jadpo",
                "use picnic/entities { Hamper }\n\n/// Takes everything out.\naction clear_hamper(hamper_id: Hamper.id) -> Unit {}\n",
            ),
            (
                "policy.jadpo",
                "use picnic\n\npolicy {\n    actions: {\n        picnic.clear_hamper: [Access.public]\n        picnic.start_hamper: [Access.public]\n    }\n}\n",
            ),
            ("domains/picnic/routes/api_hampers.jadpo", routes),
        ],
    );
    found.retain(|line| !line.contains("record.out_of_date"));
    found
}

#[test]
fn what_a_route_makes_for_anyone_is_kept() {
    let found = problems(APP, ROUTES);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn anything_else_is_refused() {
    for (old, new, title) in [
        (
            "        hamper_id: {",
            "        hamper: {",
            "No route has `{hamper}` in its path",
        ),
        (
            "POST /api/hampers\n",
            "POST /api/hampers/{hamper_id}/clear\n",
            "`POST /api/hampers/{hamper_id}/clear` needs `{hamper_id}` in its path",
        ),
        (
            "lasts: 30d",
            "lasts: 5m",
            "`lasts:` isn't from an hour to 400 days",
        ),
        (
            "lasts: 30d",
            "lasts: 401d",
            "`lasts:` isn't from an hour to 400 days",
        ),
        (
            "            lasts: 30d\n",
            "",
            "`hamper_id` has no `lasts:`",
        ),
        (
            "lasts: 30d\n",
            "lasts: 30d\n            renewed_on: [HamperLost]\n",
            "No route is refused with `HamperLost`",
        ),
    ] {
        assert!(APP.contains(old), "{old}");
        let found = problems(&APP.replacen(old, new, 1), ROUTES);
        assert_eq!(
            found,
            [format!("app.jadpo page.kept_invalid: {title}")],
            "{new}"
        );
    }
    let empty = APP.replacen(
        "{\n        hamper_id: {\n            made_by: POST /api/hampers\n            lasts: 30d\n        }\n    }",
        "{}",
        1,
    );
    assert_eq!(
        problems(&empty, ROUTES),
        ["app.jadpo page.kept_invalid: `keeps:` names nothing"]
    );
}

#[test]
fn what_someone_signed_in_has_isnt_kept_in_a_browser() {
    let routes = ROUTES.replacen(
        "        authentication: RouteAuthentication.none
",
        "",
        1,
    );
    let found = problems(APP, &routes);
    assert!(
        found.iter().any(|line| line
            == "app.jadpo page.kept_invalid: `POST /api/hampers` needs someone signed in"),
        "{found:?}"
    );
}

/// Anyone who has the `id` may use what is kept, so it can't be one that is
/// guessed by counting or chosen by whoever makes it.
#[test]
fn only_an_id_nobody_can_guess_is_kept() {
    for (ty, value) in [("Int", "7"), ("Text", "\"seven\"")] {
        let found = with_id(APP, ROUTES, ty, value);
        let wanted = "app.jadpo page.kept_invalid: `POST /api/hampers` makes something whose `id` isn't a `Uuid`";
        assert!(found.iter().any(|line| line == wanted), "{ty}: {found:?}");
    }
}

/// What an app that keeps a hamper has besides, to count what is in it.
const COUNTED: [(&str, &str); 7] = [
    (
        "domains/picnic/entities/hamper.jadpo",
        "/// What someone is choosing.\nentity Hamper {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/picnic/types/hamper_view.jadpo",
        "use picnic/entities { Hamper }\n\n/// A hamper.\ntype HamperView = Output {\n    id: Hamper.id\n    note: Text\n    pot_count: Int\n}\n",
    ),
    (
        "domains/picnic/actions/start_hamper.jadpo",
        "use picnic/entities { Hamper }\nuse picnic/types { HamperView }\n\n/// Makes one.\naction start_hamper() -> HamperView {\n    return HamperView {\n        id: Hamper.id(Uuid(\"00000000-0000-4000-8000-000000000001\"))\n        note: \"\"\n        pot_count: 0\n    }\n}\n",
    ),
    (
        "domains/picnic/actions/show_hamper.jadpo",
        "use picnic/entities { Hamper }\nuse picnic/types { HamperView }\n\n/// One hamper.\naction show_hamper(hamper_id: Hamper.id) -> HamperView {\n    return HamperView {\n        id: hamper_id\n        note: \"\"\n        pot_count: 1\n    }\n}\n",
    ),
    (
        "domains/picnic/routes/api_hampers.jadpo",
        "use picnic/actions { show_hamper, start_hamper }\nuse picnic/entities { Hamper }\nuse picnic/types { HamperView }\n\n/// Hampers.\nroutes ApiHampers {\n    prefix: /api/hampers\n\n    /// A new one.\n    POST / {\n        authentication: RouteAuthentication.none\n        output: HamperView\n        run: start_hamper()\n    }\n\n    /// One of them.\n    GET /{hamper_id: Hamper.id} {\n        authentication: RouteAuthentication.none\n        output: HamperView\n        run: show_hamper(hamper_id)\n    }\n\n    /// One someone shared.\n    GET /shared/{box_id: Hamper.id} {\n        authentication: RouteAuthentication.none\n        output: HamperView\n        run: show_hamper(box_id)\n    }\n}\n",
    ),
    (
        "domains/picnic/pages/see_hamper.jadpo",
        "/// What is in it.\npage SeeHamper {\n    path: /hamper\n    load: GET /api/hampers/{hamper_id}\n    links: {\n        again: /hamper\n    }\n}\n",
    ),
    (
        "domains/picnic/translations/en_gb.jadpo",
        "translations {\n    see_hamper: \"Your hamper\" {\n        none: \"Nothing in it\"\n        links: {\n            again: \"Look again\"\n        }\n    }\n}\n",
    ),
];

const HEADER: &str = "    site: {\n        header: {\n            hamper: {\n                goes_to: /hamper\n                count: {\n                    from: GET /api/hampers/{hamper_id}\n                    name: HamperView.pot_count\n                }\n            }\n        }\n    }\n";
const CALLED: &str = "translations {\n    site: \"Picnics\" {\n        header: {\n            hamper: \"Hamper\" {\n                count: \"Hamper ({pot_count})\"\n            }\n        }\n    }\n}\n";

/// The problems once each of `changes` is made to an app whose header says
/// how many pots are in the hamper.
fn counted(changes: &[(&str, &str)]) -> Vec<String> {
    let app = APP.replacen("application {\n", &format!("application {{\n{HEADER}"), 1);
    let app = format!(
        "use picnic/types {{ HamperView }}\n\n{app}\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
    );
    let mut files: Vec<(&str, String)> = COUNTED
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    files.push(("app.jadpo", app));
    files.push(("shared/translations/en_gb.jadpo", CALLED.to_string()));
    files.push((
        "policy.jadpo",
        "use picnic\n\npolicy {\n    actions: {\n        picnic.show_hamper: [Access.public]\n        picnic.start_hamper: [Access.public]\n    }\n}\n".to_string(),
    ));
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
    found.retain(|line| !line.contains("jadpo_record` is missing"));
    found
}

#[test]
fn a_link_on_every_page_says_how_many() {
    assert_eq!(counted(&[]), Vec::<String>::new());
    // Its words with a number are asked for beside those without one.
    let unsaid = counted(&[(
        " {\n                count: \"Hamper ({pot_count})\"\n            }",
        "",
    )]);
    assert_eq!(unsaid.len(), 1, "{unsaid:?}");
    assert!(
        unsaid[0].contains("`site.header.hamper.count` has no"),
        "{unsaid:?}"
    );
}

#[test]
fn what_a_link_counts_is_a_number_every_page_can_ask_for() {
    let from = "from: GET /api/hampers/{hamper_id}\n                    name";
    let count = "                count: {\n                    from: GET /api/hampers/{hamper_id}\n                    name: HamperView.pot_count\n                }\n";
    for (old, new, told) in [
        (
            "name: HamperView.pot_count",
            "name: HamperView.note",
            "app.jadpo page.link_invalid: `count:` isn't a number",
        ),
        (
            "name: HamperView.pot_count",
            "name: HamperView.pots",
            "app.jadpo page.link_invalid: `count:` isn't a number",
        ),
        (
            from,
            "from: GET /api/hampers/shared/{box_id}\n                    name",
            "app.jadpo page.link_invalid: Nothing gives `hamper` its `{box_id}`",
        ),
        (
            from,
            "from: POST /api/hampers\n                    name",
            "app.jadpo journey.route_invalid: `from:` only reads, and `POST` may change something",
        ),
        (
            "                    name: HamperView.pot_count\n",
            "",
            "app.jadpo page.link_invalid: `count:` doesn't say what is counted",
        ),
    ] {
        let found = counted(&[(old, new)]);
        assert!(found.iter().any(|line| line == told), "{told}\n{found:?}");
    }
    // A page's own links are drawn with what the page loaded, and count
    // nothing.
    let own = format!("again: {{\n            goes_to: /hamper\n{count}        }}");
    let found = counted(&[("again: /hamper", &own)]);
    assert!(
        found
            .iter()
            .any(|line| line.contains("A link doesn't take `count`")),
        "{found:?}"
    );
}
