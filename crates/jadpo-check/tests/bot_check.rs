//! Bot protection (area 16, "Bot protection"; chunk C5): `application {
//! bot_check: { connection: } }` names a connection to a package that
//! provides `bot_check`, mapping the check onto one of its operations in
//! `provides/bot_check.jadpo`; a route asks for the check with
//! `bot_check: true`, which with no connection named is an error naming
//! the setting to add; and a test scripts the check with `fakes: {
//! bot_check: [...] }`.

use crate::support;

use jadpo_db::Layout;

const HOME: &str = "shared/providers/acme_shield/v1";

const CONFIG: &str = "config {\n    shield_host: Url\n    shield_key: Text {\n        secret: true\n    }\n    shield_site: Text\n}\n";

/// The app: one bot-check connection and `bot_check:` as written.
fn app(bot_check: &str, extra: &str) -> String {
    format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        shield: {{\n            package: AcmeShield.v1\n            credential: config.shield_key\n            host: config.shield_host\n            site_key: config.shield_site\n{extra}        }}\n    }}\n{bot_check}}}\n"
    )
}

const BOT_CHECK: &str = "    bot_check: {\n        connection: shield\n    }\n";

const PROVIDER: &str = "/// Acme Shield's token check.\nprovider {\n    protocol: Protocol.json_http\n    credential: CredentialScheme.bearer\n    error_code: \"code\"\n    settings: {\n        site_key: Text\n        score_threshold: Decimal {\n            default: 0.5\n        }\n    }\n}\n";

const MAPPING: &str = "/// Checks each token, with the address it came from.\nprovide bot_check {\n    check: {\n        call: siteverify.verify\n        input: {\n            response: check.token\n            remoteip: check.client_address\n            sitekey: settings.site_key\n        }\n        passed: response.token_valid\n        score: response.score\n        threshold: settings.score_threshold\n    }\n}\n";

fn package(mapping: &str) -> Vec<(String, String)> {
    vec![
        (
            format!("{HOME}/package.jadpo"),
            "/// Acme Shield.\npackage AcmeShield.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n".to_string(),
        ),
        (format!("{HOME}/provider.jadpo"), PROVIDER.to_string()),
        (
            format!("{HOME}/resources/siteverify.jadpo"),
            "public resource siteverify {\n    verify: {\n        method: HttpMethod.post\n        path: \"/siteverify\"\n        input: VerifyRequest\n        output: TokenVerdict\n        changes: false\n        source: PackageSource.written\n    }\n}\n".to_string(),
        ),
        (
            format!("{HOME}/types/verify_request.jadpo"),
            "/// A token to check.\npublic type VerifyRequest = Object {\n    response: Text {\n        personal: none\n    }\n    remoteip: Text? {\n        personal: PersonalData.online\n    }\n    sitekey: Text {\n        personal: none\n    }\n}\n".to_string(),
        ),
        (
            format!("{HOME}/types/token_verdict.jadpo"),
            "/// Whether the token passed.\npublic type TokenVerdict = Object {\n    token_valid: Bool\n    score: Decimal?\n}\n".to_string(),
        ),
        (format!("{HOME}/provides/bot_check.jadpo"), mapping.to_string()),
    ]
}

const ROUTES: &str = "use sales/actions { request_demo }\nuse sales/types { DemoForm, DemoReceived }\n\n/// Demo requests.\nroutes DemoRequests {\n    prefix: /demo-requests\n\n    POST / {\n        authentication: RouteAuthentication.none\n        input: DemoForm\n        output: DemoReceived\n        status: SuccessStatus.created\n        run: request_demo(input)\n        bot_check: true\n    }\n}\n";

/// Each problem as `path rule: message`, but for unused declarations,
/// migrations and records, which these projects don't keep.
fn problems(app_text: &str, mapping: &str, routes: &str, test: Option<&str>) -> Vec<String> {
    let mut files = vec![
        ("app.jadpo".to_string(), app_text.to_string()),
        ("config.jadpo".to_string(), CONFIG.to_string()),
        (
            "policy.jadpo".to_string(),
            "use sales\n\npolicy {\n    actions: {\n        sales.request_demo: [Access.public]\n    }\n}\n".to_string(),
        ),
        (
            "domains/sales/types/demo_form.jadpo".to_string(),
            "/// A demo request.\ntype DemoForm = Input {\n    company: Text {\n        max_length: 80\n    }\n}\n".to_string(),
        ),
        (
            "domains/sales/types/demo_received.jadpo".to_string(),
            "/// A demo request taken.\ntype DemoReceived = Output {\n    company: Text {\n        max_length: 80\n    }\n}\n".to_string(),
        ),
        (
            "domains/sales/actions/request_demo.jadpo".to_string(),
            "use sales/types { DemoForm, DemoReceived }\n\n/// Takes a demo request.\naction request_demo(enquiry: DemoForm) -> DemoReceived {\n    return DemoReceived {\n        company: enquiry.company\n    }\n}\n".to_string(),
        ),
        (
            "domains/sales/routes/demo_requests.jadpo".to_string(),
            routes.to_string(),
        ),
    ];
    if let Some(test) = test {
        files.push((
            "domains/sales/routes/demo_requests.test.jadpo".to_string(),
            test.to_string(),
        ));
    }
    files.extend(package(mapping));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            !["import.unused", "layout.unused_declaration"]
                .iter()
                .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

/// Whether every problem in `found` but a connection's `domains:`, which
/// a connection `bot_check:` doesn't name needs, is `rule`'s.
fn only(found: &[String], rule: &str) {
    let found: Vec<&String> = found
        .iter()
        .filter(|problem| !problem.contains(" connection.key_missing:"))
        .collect();
    assert!(
        !found.is_empty()
            && found
                .iter()
                .all(|problem| problem.contains(&format!(" {rule}:"))),
        "{found:?}"
    );
}

#[test]
fn a_route_checked_through_a_package_checks() {
    assert_eq!(
        problems(&app(BOT_CHECK, ""), MAPPING, ROUTES, None),
        Vec::<String>::new()
    );
    // A connection may let requests through while its provider is down.
    let open = "    bot_check: {\n        connection: shield\n        pass_when_unreachable: true\n    }\n";
    assert_eq!(
        problems(&app(open, ""), MAPPING, ROUTES, None),
        Vec::<String>::new()
    );
    // Each connection sets its own threshold.
    assert_eq!(
        problems(
            &app(BOT_CHECK, "            score_threshold: 0.7\n"),
            MAPPING,
            ROUTES,
            None
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_routes_check_with_no_connection_names_the_setting_to_add() {
    let found = problems(&app("", ""), MAPPING, ROUTES, None);
    only(&found, "bot_check.settings_invalid");
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("`bot_check: true` has no connection to check through")),
        "{found:?}"
    );
}

#[test]
fn a_routes_check_is_a_flag() {
    let routes = ROUTES.replace("bot_check: true", "bot_check: always");
    let found = problems(&app(BOT_CHECK, ""), MAPPING, &routes, None);
    only(&found, "bot_check.settings_invalid");
}

#[test]
fn the_application_names_a_connection_that_checks_tokens() {
    let found = problems(
        &app("    bot_check: {\n        connection: main\n    }\n", ""),
        MAPPING,
        ROUTES,
        None,
    );
    only(&found, "bot_check.settings_invalid");
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("`connection: main` checks no tokens")),
        "{found:?}"
    );
    let found = problems(
        &app(
            "    bot_check: {\n        connection: shield\n        fail_open: true\n    }\n",
            "",
        ),
        MAPPING,
        ROUTES,
        None,
    );
    only(&found, "bot_check.settings_invalid");
    let found = problems(
        &app(
            "    bot_check: {\n        pass_when_unreachable: true\n    }\n",
            "",
        ),
        MAPPING,
        ROUTES,
        None,
    );
    only(&found, "bot_check.settings_invalid");
}

#[test]
fn a_mapping_is_data_checked_against_the_package() {
    // The token must be given.
    let found = problems(
        &app(BOT_CHECK, ""),
        &MAPPING.replace(
            "            response: check.token\n",
            "            response: \"x\"\n",
        ),
        ROUTES,
        None,
    );
    only(&found, "package.provider_invalid");
    // The verdict is a `Bool`.
    let found = problems(
        &app(BOT_CHECK, ""),
        &MAPPING.replace("passed: response.token_valid", "passed: response.score"),
        ROUTES,
        None,
    );
    only(&found, "package.provider_invalid");
    // A score needs its threshold.
    let found = problems(
        &app(BOT_CHECK, ""),
        &MAPPING.replace("        threshold: settings.score_threshold\n", ""),
        ROUTES,
        None,
    );
    only(&found, "package.provider_invalid");
    // Nothing is computed.
    let found = problems(
        &app(BOT_CHECK, ""),
        &MAPPING.replace("check.client_address", "check.address"),
        ROUTES,
        None,
    );
    only(&found, "package.provider_invalid");
}

#[test]
fn a_test_scripts_the_checks_answers() {
    let test = "/// Checks a demo request for bots.\ntest \"a request a bot sent is refused\" {\n    fakes: {\n        bot_check: [bot_check_failed, passed, unavailable]\n    }\n    assert true\n}\n";
    assert_eq!(
        problems(&app(BOT_CHECK, ""), MAPPING, ROUTES, Some(test)),
        Vec::<String>::new()
    );
    let misspelt = test.replace("passed,", "pased,");
    let found = problems(&app(BOT_CHECK, ""), MAPPING, ROUTES, Some(&misspelt));
    only(&found, "semantic.fake_invalid");
    // No connection, no script.
    let found = problems(
        &app("", ""),
        MAPPING,
        &ROUTES.replace("        bot_check: true\n", ""),
        Some(test),
    );
    only(&found, "semantic.fake_invalid");
}
