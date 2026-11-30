//! Area 15, "What a backup service reads" (chunk O5): `erasure_log: {
//! reader: }` names the backup service's own key, a `SigningKey` setting
//! nothing else in the application reads, since a key that also signed
//! sessions, tokens or a `crypto` call would give the service more than the
//! log (`data.erasure_log_reader_invalid`); and the runtime answers the log's
//! path itself, so a route of the application's own there is
//! `route.path_overlap`.

use jadpo_db::Layout;

use crate::support;

const APP: &str = "application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        erasures: {
            driver: Driver.postgres
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
            reader: config.erasure_log_reader
        }
    }
}
";

const CONFIG: &str = "config {
    erasure_log_reader: SigningKey
    note_key: Text {
        secret: true
    }
}
";

const MEMBER: &str = "/// Someone in the club.
entity Member {
    id: Uuid
    decline data.personal_unread: \"Only the log is under test\"
    email: Email {
        personal: PersonalData.contact
    }

    person: true
}
";

const MEMBER_PATH: &str = "domains/club/entities/member.jadpo";

fn files<'a>(changed: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut out: Vec<(&str, &str)> = vec![
        ("app.jadpo", APP),
        ("config.jadpo", CONFIG),
        (MEMBER_PATH, MEMBER),
    ];
    for (path, text) in changed {
        out.retain(|(at, _)| at != path);
        if !text.is_empty() {
            out.push((path, text));
        }
    }
    out
}

fn problems(changed: &[(&str, &str)]) -> Vec<String> {
    support::problems(Layout::Project, &files(changed))
}

fn rules(changed: &[(&str, &str)]) -> Vec<String> {
    support::rules(Layout::Project, &files(changed))
}

const NONE: [&str; 0] = [];

#[test]
fn a_reader_reads_a_signing_key_of_its_own() {
    assert_eq!(problems(&[]), NONE);
    // With a store of files too.
    let files_log = APP
        .replace(
            "        erasures: {\n            driver: Driver.postgres\n        }",
            "        erasures: {\n            driver: Driver.disk\n            path: \"/var/lib/club/erasures\"\n        }",
        );
    assert_eq!(problems(&[("app.jadpo", &files_log)]), NONE);
}

#[test]
fn a_reader_that_isnt_a_signing_key_setting_is_refused() {
    let written = APP.replace(
        "reader: config.erasure_log_reader",
        "reader: \"a-key-written-in-the-source-0123456789\"",
    );
    assert_eq!(
        rules(&[("app.jadpo", &written)]),
        ["data.erasure_log_reader_invalid"]
    );
    let text = APP.replace("config.erasure_log_reader", "config.note_key");
    let found = problems(&[("app.jadpo", &text)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("data.erasure_log_reader_invalid"),
        "{found:?}"
    );
    assert!(found[0].contains("SigningKey"), "{found:?}");
}

#[test]
fn a_reader_read_anywhere_else_is_refused() {
    let signing = "use club/types { BodySignature, SignedBody }

/// The signature on what the club sends.
action sign_body(body: SignedBody) -> BodySignature {
    return BodySignature(crypto.hmac(body, key: config.erasure_log_reader))
}
";
    let body = "/// What the club sends.\ntype SignedBody = Text {\n    max_length: 10000\n}\n";
    let signature = "/// What the club signs it with.\ntype BodySignature = Bytes {}\n";
    let found = problems(&[
        ("domains/club/actions/sign_body.jadpo", signing),
        ("domains/club/types/signed_body.jadpo", body),
        ("domains/club/types/body_signature.jadpo", signature),
    ]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("data.erasure_log_reader_invalid"),
        "{found:?}"
    );
    assert!(
        found[0].starts_with("app.jadpo"),
        "where `reader:` is: {found:?}"
    );
    // The same setting signing the application's API tokens.
    let auth = "authentication {\n    api_token: {\n        signing_key: config.erasure_log_reader\n    }\n}\n";
    let found = rules(&[("authentication.jadpo", auth)]);
    assert!(
        found.contains(&"data.erasure_log_reader_invalid".to_string()),
        "{found:?}"
    );
}

#[test]
fn a_reader_is_no_setting_of_anything_else_in_the_log() {
    let unknown = APP.replace("reader:", "readers:");
    assert!(
        rules(&[("app.jadpo", &unknown)]).contains(&"data.erasure_log_store".to_string()),
        "{:?}",
        rules(&[("app.jadpo", &unknown)])
    );
}

#[test]
fn a_route_at_the_logs_path_is_the_runtimes() {
    let routes = "use club/actions { say_notice }
use club/types { LogNotice }

/// Something at the log's path.
routes Privacy {
    prefix: /privacy

    GET /erasure-log {
        authentication: RouteAuthentication.none
        output: LogNotice
        run: say_notice()
    }
}
";
    let action = "use club/types { LogNotice }

/// Says something.
action say_notice() -> LogNotice {
    return LogNotice {
        okay: true
    }
}
";
    let notice = "/// Something said.\ntype LogNotice = Output {\n    okay: Bool\n}\n";
    let policy = "use club\n\npolicy {\n    actions: {\n        club.say_notice: [Access.public]\n    }\n}\n";
    let with_route = [
        ("domains/club/routes/privacy.jadpo", routes),
        ("domains/club/actions/say_notice.jadpo", action),
        ("domains/club/types/log_notice.jadpo", notice),
        ("policy.jadpo", policy),
    ];
    assert_eq!(rules(&with_route), ["route.path_overlap"]);
    // With no reader, the path is the application's own.
    let unread = APP.replace("            reader: config.erasure_log_reader\n", "");
    let mut no_reader = with_route.to_vec();
    no_reader.push(("app.jadpo", &unread));
    // Only the API's record, which a route of its own needs, is left.
    assert_eq!(rules(&no_reader), ["record.out_of_date"]);
}
