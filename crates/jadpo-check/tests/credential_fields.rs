//! A credential sent in the request body (area 11, "How the API is
//! reached" and "How provider calls are made"; chunk C5b):
//! `CredentialScheme.form_field` sends the connection's secret as the
//! field of a form-encoded body `credential_field:` names. It needs that
//! field, a name a form reader takes as one field, and `protocol:
//! Protocol.form_http`; `credential_field:` goes with it alone; and every
//! operation sends a body, none of its input's fields spelled as the
//! credential's.

use crate::support;

use jadpo_db::Layout;

const HOME: &str = "shared/providers/acme_shield/v1";

const PROVIDER: &str = "    protocol: Protocol.form_http\n    credential: CredentialScheme.form_field\n    credential_field: \"secret\"\n";

const OPERATION: &str = "        method: HttpMethod.post\n        path: \"/siteverify\"\n        input: VerifyRequest\n";

const REQUEST: &str = "    response: Text {\n        personal: none\n    }\n    remoteip: Text? {\n        personal: PersonalData.online\n    }\n";

/// The problems of a desk checking its tokens through Acme Shield, whose
/// `provider { }` holds `provider`, whose operation starts `operation`,
/// and whose request type holds `request`; but for unused declarations,
/// migrations and records, which it doesn't keep.
fn problems(provider: &str, operation: &str, request: &str) -> Vec<String> {
    let files: Vec<(String, String)> = vec![
        (
            "app.jadpo".into(),
            "application {\n    connections: {\n        shield: {\n            package: AcmeShield.v1\n            credential: config.shield_secret\n            host: config.shield_host\n        }\n    }\n    bot_check: {\n        connection: shield\n    }\n}\n".into(),
        ),
        (
            "config.jadpo".into(),
            "config {\n    shield_host: Url\n    shield_secret: Text {\n        secret: true\n    }\n}\n".into(),
        ),
        (
            format!("{HOME}/package.jadpo"),
            "/// Acme Shield.\npackage AcmeShield.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n".into(),
        ),
        (
            format!("{HOME}/provider.jadpo"),
            format!("/// Acme Shield's token check.\nprovider {{\n{provider}}}\n"),
        ),
        (
            format!("{HOME}/resources/siteverify.jadpo"),
            format!(
                "public resource siteverify {{\n    verify: {{\n{operation}        output: TokenVerdict\n        changes: false\n        source: PackageSource.written\n    }}\n}}\n"
            ),
        ),
        (
            format!("{HOME}/types/verify_request.jadpo"),
            format!("/// A token to check.\npublic type VerifyRequest = Object {{\n{request}}}\n"),
        ),
        (
            format!("{HOME}/types/token_verdict.jadpo"),
            "/// Whether the token passed.\npublic type TokenVerdict = Object {\n    success: Bool\n}\n".into(),
        ),
        (
            format!("{HOME}/provides/bot_check.jadpo"),
            "/// Checks each token.\nprovide bot_check {\n    check: {\n        call: siteverify.verify\n        input: {\n            response: check.token\n            remoteip: check.client_address\n        }\n        passed: response.success\n    }\n}\n".into(),
        ),
    ];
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

#[test]
fn a_credential_sent_as_a_form_field_checks() {
    assert_eq!(problems(PROVIDER, OPERATION, REQUEST), Vec::<String>::new());
}

#[test]
fn each_mistake_in_the_providers_credential_field_is_named() {
    let provider = format!("{HOME}/provider.jadpo");
    let cases: [(&str, &str); 5] = [
        (
            "    protocol: Protocol.form_http\n    credential: CredentialScheme.form_field\n",
            "`provider` doesn't give `credential_field:`",
        ),
        (
            "    protocol: Protocol.form_http\n    credential: CredentialScheme.bearer\n    credential_field: \"secret\"\n",
            "`credential_field:` goes with `CredentialScheme.form_field` alone",
        ),
        (
            "    protocol: Protocol.form_http\n    credential: CredentialScheme.form_field\n    credential_field: \"secret[key]\"\n",
            "`credential_field:` isn't a field the credential can go in",
        ),
        (
            "    protocol: Protocol.form_http\n    credential: CredentialScheme.form_field\n    credential_field: \"\"\n",
            "`credential_field:` isn't a field the credential can go in",
        ),
        (
            "    protocol: Protocol.json_http\n    credential: CredentialScheme.form_field\n    credential_field: \"secret\"\n",
            "`CredentialScheme.form_field` needs `protocol: Protocol.form_http`",
        ),
    ];
    for (body, message) in cases {
        assert_eq!(
            problems(body, OPERATION, REQUEST),
            [format!("{provider} package.provider_invalid: {message}")],
            "{body}"
        );
    }
}

/// The operation's problems in `found`: an operation that isn't read
/// leaves the mapping calling it unread too.
fn of_operations(found: Vec<String>) -> Vec<String> {
    found
        .into_iter()
        .filter(|problem| problem.contains(" package.operation_invalid:"))
        .collect()
}

#[test]
fn every_operation_sends_a_body_with_no_field_of_the_credentials_spelling() {
    let resources = format!("{HOME}/resources/siteverify.jadpo");
    let found = problems(
        PROVIDER,
        "        method: HttpMethod.get\n        path: \"/siteverify\"\n        input: VerifyRequest\n",
        REQUEST,
    );
    assert_eq!(
        of_operations(found),
        [format!(
            "{resources} package.operation_invalid: `siteverify.verify` is a `GET`, which sends no body for the credential"
        )]
    );
    let spelled = format!(
        "{REQUEST}    key: Text? {{\n        wire_name: \"secret\"\n        personal: none\n    }}\n"
    );
    let found = problems(PROVIDER, OPERATION, &spelled);
    assert_eq!(
        of_operations(found),
        [format!(
            "{resources} package.operation_invalid: `siteverify.verify`'s input has a field sent as `secret`, where the credential goes"
        )]
    );
}
