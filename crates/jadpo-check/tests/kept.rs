//! `application { keeps: }` in the checker (area 22, "Kept between
//! visits"; chunk PG10): what a browser holds is made without asking
//! anyone anything, and fills a placeholder the app's routes have.

use jadpo_db::Layout;

use crate::support;

const APP: &str = "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n    keeps: {\n        hamper_id: {\n            made_by: POST /api/hampers\n            lasts: 30d\n        }\n    }\n}\n";
const ROUTES: &str = "use picnic/actions { clear_hamper, start_hamper }\nuse picnic/entities { Hamper }\nuse picnic/types { HamperMade }\n\n/// Hampers.\nroutes ApiHampers {\n    prefix: /api/hampers\n\n    /// A new one.\n    POST / {\n        authentication: RouteAuthentication.none\n        output: HamperMade\n        run: start_hamper()\n    }\n\n    /// Takes everything out.\n    POST /{hamper_id: Hamper.id}/clear {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: clear_hamper(hamper_id)\n    }\n}\n";

fn problems(app: &str, routes: &str) -> Vec<String> {
    with_id(app, routes, "Uuid", "Uuid(\"00000000-0000-4000-8000-000000000001\")")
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
            (
                "domains/picnic/entities/hamper.jadpo",
                &entity,
            ),
            (
                "domains/picnic/types/hamper_made.jadpo",
                "use picnic/entities { Hamper }\n\n/// A new hamper.\ntype HamperMade = Output {\n    id: Hamper.id\n}\n",
            ),
            (
                "domains/picnic/actions/start_hamper.jadpo",
                &makes,
            ),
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
