//! Signing in through a provider in `jadpo dev` (area 8, "Providers", "In
//! `jadpo dev`"; area 14, `jadpo dev`; chunk A7c): with none of Google's
//! settings given, the session starts, the start route sends the browser
//! to the local issuer's account-chooser page, and choosing or adding a
//! test account there comes back to the callback signed in, as Google's
//! own page would; cancelling there comes back refused. The test accounts
//! are kept under `build/dev/` for the next session.

use std::path::PathBuf;

use super::http::{Dev, Reply, jadpo, tempdir, write};

/// The browser session's origin, as `config.site` gives it.
const SITE: &str = "http://localhost:3000";

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use desk/entities { Librarian }

application {
    display_name: "Lending desk"
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        google: {
            driver: Driver.oidc
            issuer: config.google_issuer
            client_id: config.google_client_id
            credential: config.google_client_secret
        }
    }
}

principal {
    user: {
        subject: Librarian.email
        active: Librarian.active == true
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    database_url: PostgresUrl
    google_client_id: Text
    google_client_secret: Text {
        secret: true
    }
    google_issuer: Url
    site: Url {
        default: "http://localhost:3000"
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"use desk

authentication {
    browser_session: {
        cookie: "desk_session"
        origin: config.site
    }
    sign_in: {
        providers: [google]
    }
    on_first_sign_in: desk.link_staff
}
"#,
    ),
    (
        "domains/desk/entities/librarian.jadpo",
        r#"entity Librarian {
    id: Uuid
    email: Email {
        unique: true
    }
    name: Text
    active: Bool

    policy: {
        create: [Access.system]
        read: [id, Access.system]
    }
}
"#,
    ),
    (
        "domains/desk/failures/not_on_the_staff.jadpo",
        r#"/// The person isn't on the staff.
type NotOnTheStaff = Failure {
    kind: FailureKind.not_found
}
"#,
    ),
    (
        "domains/desk/types/librarian_card.jadpo",
        r#"use desk/entities { Librarian }

type LibrarianCard = Output {
    pick: [Librarian.id, Librarian.name]
}
"#,
    ),
    (
        "domains/desk/queries/staff_member.jadpo",
        r#"use desk/entities { Librarian }
use desk/failures { NotOnTheStaff }

/// The member of staff with an address.
query staff_member(address: Email) fails NotOnTheStaff -> Librarian {
    from: Librarian
    where: Librarian.email == address
    missing: NotOnTheStaff
}
"#,
    ),
    (
        "domains/desk/actions/link_staff.jadpo",
        r#"use desk/entities { Librarian }
use desk/failures { NotOnTheStaff }
use desk/queries { staff_member }

/// Links a Google account to the member of staff with its address, once
/// Google has verified it.
action link_staff(first: FirstSignIn) fails NotOnTheStaff -> Librarian.id {
    if (first.method != SignInMethod.google or not first.address_verified) {
        reject NotOnTheStaff {}
    }
    match first.address {
        none -> {
            reject NotOnTheStaff {}
        }
        some(address) -> {
            var librarian: Librarian = attempt staff_member(address)
            return librarian.id
        }
    }
}
"#,
    ),
    (
        "domains/desk/queries/me.jadpo",
        r#"use desk/entities { Librarian }
use desk/types { LibrarianCard }
use desk/failures { NotOnTheStaff }

/// The signed-in member of staff.
query me(user: Principal.user) fails NotOnTheStaff -> LibrarianCard {
    from: Librarian
    where: Librarian.id == user.id
    missing: NotOnTheStaff
}
"#,
    ),
    (
        "domains/desk/routes/staff.jadpo",
        r#"use desk/types { LibrarianCard }
use desk/queries { me }

/// What a signed-in member of staff reaches.
routes Staff {
    prefix: /staff
    GET /me {
        output: LibrarianCard
        run: me(current_principal.user)
    }
}
"#,
    ),
];

fn project() -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("dev-provider-sign-in");
    let root = dir.path().join("desk");
    for (path, text) in FILES {
        write(&root, path, text);
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    (dir, root)
}

/// A librarian taken on under `email`, written straight into the
/// session's database.
fn librarian(url: &str, email: &str, name: &str) {
    use jadpo_runtime::{Database, SqlValue};
    let database = jadpo_host_native::postgres(url).expect("the database");
    let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
    runtime
        .block_on(database.query_once(
            "INSERT INTO librarian (id, email, name, active) VALUES (gen_random_uuid(), $1, $2, true)",
            &[
                SqlValue::Text(email.to_string()),
                SqlValue::Text(name.to_string()),
            ],
        ))
        .expect("inserted");
}

/// The value `reply` sets cookie `name` to.
fn cookie(reply: &Reply, name: &str) -> Option<String> {
    reply.headers("set-cookie").into_iter().find_map(|value| {
        let (key, value) = value.split(';').next()?.split_once('=')?;
        (key.trim() == name && !value.is_empty()).then(|| value.to_string())
    })
}

/// A sign-in started from the app's own page: the chooser's path and
/// query, and the binding cookie.
fn start(dev: &Dev) -> (String, String) {
    let started = dev.send(
        "POST",
        "/auth/google/start",
        &[("origin", SITE)],
        r#"{"return_to":"/books"}"#,
    );
    assert_eq!(started.status, 200, "{started:?}");
    let address = started.json()["address"]
        .as_str()
        .expect("an address")
        .to_string();
    let page = dev.sign_in_page();
    let path = address
        .strip_prefix(&page)
        .unwrap_or_else(|| panic!("{address} isn't on the chooser at {page}"))
        .to_string();
    assert!(path.starts_with("/google/authorize?"), "{path}");
    let binding = cookie(&started, "desk_session_provider").expect("the binding cookie");
    (path, binding)
}

/// The choice `form` posted from the chooser page itself, answered with
/// a `303` back to the app: the callback's path and query.
fn choose(dev: &Dev, path: &str, form: &str) -> String {
    let query = path.split_once('?').expect("a query").1;
    let origin = dev.sign_in_page();
    let chosen = dev.send_sign_in(
        "POST",
        "/google/authorize",
        &[
            ("origin", origin.as_str()),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        &format!("{query}&{form}"),
    );
    assert_eq!(chosen.status, 303, "{chosen:?}");
    let location = chosen.header("location").expect("back to the app");
    location
        .strip_prefix(SITE)
        .unwrap_or_else(|| panic!("{location} isn't the app's callback"))
        .to_string()
}

#[test]
fn jadpo_dev_signs_a_member_of_staff_in_with_google_through_the_chooser() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = project();
    // No Google settings at all: the session starts with stand-ins and
    // its local issuer in Google's place.
    let dev = Dev::start(&root);
    let page = dev.sign_in_page();
    assert!(page.starts_with("http://localhost:"), "{page}");
    librarian(dev.url(), "ann@desk.example", "Ann");

    // The first time, there is no test account: the page offers to add one.
    let (path, binding) = start(&dev);
    let empty = dev.send_sign_in("GET", &path, &[], "");
    assert_eq!(empty.status, 200, "{empty:?}");
    assert!(
        empty
            .body()
            .contains("No test accounts for <code>google</code> yet"),
        "{}",
        empty.body()
    );
    let callback = choose(
        &dev,
        &path,
        "choice=add&name=Ann%20Example&email=ann%40desk.example&email_verified=true&subject=104829365172093846251",
    );
    assert!(
        callback.starts_with("/auth/google/callback?code="),
        "{callback}"
    );
    let back = dev.send(
        "GET",
        &callback,
        &[("cookie", &format!("desk_session_provider={binding}"))],
        "",
    );
    assert_eq!(back.status, 303, "{back:?}");
    assert_eq!(back.header("location"), Some("/books"));
    let session = cookie(&back, "desk_session").expect("a browser session");
    let me = dev.send(
        "GET",
        "/staff/me",
        &[("cookie", &format!("desk_session={session}"))],
        "",
    );
    assert_eq!(me.status, 200, "{me:?}");
    assert_eq!(me.json()["name"], "Ann");
    let kept = std::fs::read_to_string(root.join("build/dev/accounts.json")).expect("kept");
    assert!(kept.contains("104829365172093846251"), "{kept}");

    // The next time Ann is on the page, and choosing her signs in through
    // the link the first sign-in made.
    let (path, binding) = start(&dev);
    let listed = dev.send_sign_in("GET", &path, &[], "");
    assert!(listed.body().contains("Ann Example"), "{}", listed.body());
    let callback = choose(&dev, &path, "account=104829365172093846251");
    let back = dev.send(
        "GET",
        &callback,
        &[("cookie", &format!("desk_session_provider={binding}"))],
        "",
    );
    assert_eq!(back.header("location"), Some("/books"), "{back:?}");
    assert!(cookie(&back, "desk_session").is_some(), "{back:?}");

    // Cancelling comes back refused, as the provider's own refusal does.
    let (path, binding) = start(&dev);
    let callback = choose(&dev, &path, "choice=cancel");
    assert!(callback.contains("error=access_denied"), "{callback}");
    let back = dev.send(
        "GET",
        &callback,
        &[("cookie", &format!("desk_session_provider={binding}"))],
        "",
    );
    assert_eq!(
        back.header("location"),
        Some("/books?error=sign_in_provider_failed"),
        "{back:?}"
    );
    assert!(cookie(&back, "desk_session").is_none(), "{back:?}");

    // A choice from another site's page is refused, and nothing comes back.
    let (path, _) = start(&dev);
    let query = path.split_once('?').expect("a query").1;
    let forged = dev.send_sign_in(
        "POST",
        "/google/authorize",
        &[
            ("origin", "http://evil.example"),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        &format!("{query}&account=104829365172093846251"),
    );
    assert_eq!(forged.status, 403, "{forged:?}");
    assert!(forged.header("location").is_none());
    drop(dev);

    // The accounts outlast the session.
    let kept = std::fs::read_to_string(root.join("build/dev/accounts.json")).expect("kept");
    assert!(kept.contains("ann@desk.example"), "{kept}");
    crate::page_quality::hold();
}

/// The desk with pages of its own to sign in from, whose files `changed`
/// may alter.
fn pages_project(name: &str, changed: fn(&str, String) -> String) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new(name);
    let root = dir.path().join("desk");
    for (path, text) in FILES {
        write(&root, path, &changed(path, (*text).to_string()));
    }
    for (path, text) in crate::magic_links::loans() {
        write(
            &root,
            &path.replace("domains/notes", "domains/desk"),
            &text
                .replace("use notes/", "use desk/")
                .replace("Member", "Librarian"),
        );
    }
    write(
        &root,
        "domains/desk/translations/en_gb.jadpo",
        &format!(
            "translations {{\n{}    not_on_the_staff: \"You aren't on the staff.\"\n}}\n",
            crate::magic_links::LOAN_WORDS
        ),
    );
    let (_, app) = FILES
        .iter()
        .find(|(path, _)| *path == "app.jadpo")
        .expect("app.jadpo");
    write(
        &root,
        "app.jadpo",
        &format!(
            "{}\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n",
            changed("app.jadpo", (*app).to_string())
        ),
    );
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    (dir, root)
}

/// Jadpo's own sign-in page offers the company (area 22, "Signing in from a
/// page"; chunk PG6b), and what goes wrong there is said on it.
#[test]
fn a_page_signs_someone_in_with_google_and_brings_them_back() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = pages_project("dev-provider-pages", |_, text| text);
    let dev = Dev::start(&root);
    librarian(dev.url(), "ann@desk.example", "Ann");

    let away = dev.send("GET", "/loans", &[], "");
    assert_eq!(away.status, 303, "{away:?}");
    let page = away.header("location").expect("to sign in").to_string();
    assert_eq!(page, "/sign-in?return_to=%2Floans");
    // There is no app to bring back from a provider, so one that asks is told
    // of nowhere to go.
    let told = dev.send("GET", "/loans", &[crate::page_quality::AS_DATA], "");
    let says: serde_json::Value = serde_json::from_str(told.body()).expect("JSON");
    assert_eq!(told.status, 401, "{says}");
    assert!(says.get("sign_in").is_none(), "{says}");
    let page = dev.send("GET", &page, &[], "");
    assert!(
        page.body()
            .contains("value=\"0\">Continue with Google</button>"),
        "{}",
        page.body()
    );
    assert!(!page.body().contains("name=\"address\""), "{page:?}");

    let press = || {
        let pressed = dev.send(
            "POST",
            "/sign-in",
            &[
                ("origin", SITE),
                ("content-type", "application/x-www-form-urlencoded"),
            ],
            "return_to=%2Floans&with=0",
        );
        assert_eq!(pressed.status, 200, "{pressed:?}");
        let sent = pressed.header("refresh").expect("sent on").to_string();
        let path = sent
            .strip_prefix(&format!("0;url={}", dev.sign_in_page()))
            .unwrap_or_else(|| panic!("{sent} isn't the chooser"))
            .to_string();
        let binding = cookie(&pressed, "desk_session_provider").expect("the binding cookie");
        (path, format!("desk_session_provider={binding}"))
    };
    let (path, binding) = press();
    let callback = choose(
        &dev,
        &path,
        "choice=add&name=Ann%20Example&email=ann%40desk.example&email_verified=true&subject=104829365172093846251",
    );
    let back = dev.send("GET", &callback, &[("cookie", &binding)], "");
    assert_eq!(back.header("location"), Some("/loans"), "{back:?}");
    let session = format!(
        "desk_session={}",
        cookie(&back, "desk_session").expect("a browser session")
    );
    // The browser leaves a `SameSite=Strict` cookie out of what the company
    // led to, so the page is opened again before anyone is asked twice.
    let cross = [("sec-fetch-site", "cross-site")];
    let first = dev.send("GET", "/loans", &cross, "");
    assert_eq!(first.header("refresh"), Some("0;url=/loans"), "{first:?}");
    let link = "<a class=\"link\" href=\"/loans\">Continue</a>";
    assert!(first.body().contains(link), "{}", first.body());
    let form = dev.send("GET", "/loans", &[("cookie", &session)], "");
    assert_eq!(form.status, 200, "{form:?}");

    // Turned away there, they are told so where they can try again.
    let (path, binding) = press();
    let callback = choose(&dev, &path, "choice=cancel");
    let back = dev.send("GET", &callback, &[("cookie", &binding)], "");
    let refused = back.header("location").expect("back").to_string();
    let first = dev.send("GET", &refused, &cross, "");
    let again = first.header("refresh").expect("again").to_string();
    let again = again.strip_prefix("0;url=").expect("an address");
    let away = dev.send("GET", again, &[], "");
    let page = away.header("location").expect("to sign in").to_string();
    assert_eq!(
        page,
        "/sign-in?return_to=%2Floans&error=sign_in_provider_failed"
    );
    let page = dev.send("GET", &page, &[], "");
    assert!(
        page.body().contains(
            "class=\"refused\" role=\"alert\">We couldn&#39;t sign you in with that account. Try again.</p>"
        ),
        "{}",
        page.body()
    );
    crate::page_quality::hold();
}

/// The same, for the desk's own Android app, which a provider is the only
/// way into (area 22, "Signing in from an app"; chunk PG25). The browser
/// that comes back only leads to the app, and only the app that started a
/// sign-in can end it.
#[test]
fn an_app_signs_someone_in_with_google_and_keeps_a_token() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, root) = pages_project("dev-provider-app", |path, text| {
        match path {
        "app.jadpo" => text.replacen(
            "application {\n",
            "application {\n    phone_apps: {\n        android: {\n            application_id: \"com.desk.loans\"\n        }\n    }\n",
            1,
        ),
        "authentication.jadpo" => text.replacen(
            "authentication {\n",
            "authentication {\n    api_token: {}\n",
            1,
        ),
        _ => text,
    }
    });
    let dev = Dev::start(&root);
    librarian(dev.url(), "ann@desk.example", "Ann");
    let json = |reply: &Reply| -> serde_json::Value {
        serde_json::from_str(reply.body()).unwrap_or_else(|_| panic!("{reply:?}"))
    };
    let ask = |path: &str, sent: Option<&str>, token: Option<&str>| {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut headers = vec![(
            "accept",
            "application/vnd.jadpo.page+json; version=1; platform=android",
        )];
        headers.extend(bearer.iter().map(|held| ("authorization", held.as_str())));
        let method = if sent.is_some() { "POST" } else { "GET" };
        if sent.is_some() {
            headers.push(("content-type", "application/x-www-form-urlencoded"));
        }
        let reply = dev.send(method, path, &headers, sent.unwrap_or_default());
        assert!(reply.headers("set-cookie").is_empty(), "{reply:?}");
        (reply.status, json(&reply))
    };
    let form = |sends: &serde_json::Value| -> String {
        let all = sends.as_array().expect("what to send").iter();
        let all: Vec<String> = all
            .map(|one| {
                let text = |name: &str| one[name].as_str().expect("text").replace('/', "%2F");
                format!("{}={}", text("name"), text("value"))
            })
            .collect();
        all.join("&")
    };

    // An app on an iPhone has no name to be brought back to.
    let told = json(&dev.send("GET", "/loans", &[crate::page_quality::AS_DATA], ""));
    assert!(told.get("sign_in").is_none(), "{told}");

    let (status, told) = ask("/loans", None, None);
    let page = "/sign-in?return_to=%2Floans";
    assert_eq!((status, &told["sign_in"]), (401, &page.into()), "{told}");
    let (_, page) = ask(page, None, None);
    let button = &page["parts"][0]["buttons"][0];
    assert_eq!(button["words"], "Continue with Google", "{page}");
    assert_eq!(page["parts"].as_array().map(Vec::len), Some(1), "{page}");

    // Pressed, it has the app open Google's page, and keep what ends this.
    let press = || {
        let (status, away) = ask("/sign-in", Some(&form(&button["sends"])), None);
        assert_eq!(status, 200, "{away}");
        let to = away["leaves_for"].as_str().expect("Google's page");
        let path = to.strip_prefix(&dev.sign_in_page()).expect("the chooser");
        assert_eq!(away["comes_back"]["to"], "/sign-in", "{away}");
        (path.to_string(), form(&away["comes_back"]["sends"]))
    };
    // The browser signs nobody in: it opens the app, by its name.
    let back = |callback: &str| {
        let back = dev.send("GET", callback, &[], "");
        assert_eq!(back.status, 200, "{back:?}");
        assert!(back.headers("set-cookie").is_empty(), "{back:?}");
        assert_eq!(back.header("cache-control"), Some("no-store"));
        let to = back
            .header("refresh")
            .and_then(|to| to.strip_prefix("0;url="));
        let to = to.expect("to the app");
        let link = to.replace('&', "&amp;");
        assert!(
            back.body()
                .contains(&format!("href=\"{link}\">Open in the app</a>")),
            "{}",
            back.body()
        );
        let said = to.strip_prefix("intent://signed-in?").and_then(|to| {
            to.strip_suffix("#Intent;scheme=com.desk.loans;package=com.desk.loans;end")
        });
        said.unwrap_or_else(|| panic!("{to}")).to_string()
    };
    let add = "choice=add&name=Ann%20Example&email=ann%40desk.example&email_verified=true&subject=104829365172093846251";
    let (path, kept) = press();
    let said = back(&choose(&dev, &path, add));
    let (status, went) = ask("/sign-in", Some(&format!("{kept}&{said}")), None);
    assert_eq!(
        (status, &went["goes_to"]),
        (200, &"/loans".into()),
        "{went}"
    );
    let token = went["token"].as_str().expect("a token");
    assert!(token.starts_with("jadpo_token_"), "{went}");
    let (status, loans) = ask("/loans", None, Some(token));
    assert_eq!(status, 200, "{loans}");

    // Once used, it is no more use.
    let refused = |sent: &str| {
        let (status, page) = ask("/sign-in", Some(sent), None);
        assert!((400..500).contains(&status), "{status} {page}");
        let why = "We couldn't sign you in with that account. Try again.";
        assert_eq!(page["refused"], why, "{page}");
        assert!(page.get("token").is_none(), "{page}");
    };
    refused(&format!("{kept}&{said}"));

    // Someone who learns what the browser was told can't end it, and neither
    // can an app that started another.
    let known = "account=104829365172093846251";
    let (path, _) = press();
    let (_, other) = press();
    let callback = choose(&dev, &path, known);
    refused(&format!("{other}&{}", back(&callback)));
    // Nor can a browser, whose own cookie holds what an app keeps.
    let (path, kept) = press();
    let callback = choose(&dev, &path, known);
    let binding = kept.split("binding=").nth(1).expect("the binding");
    let cookie = format!("desk_session_provider={binding}");
    let reply = dev.send("GET", &callback, &[("cookie", &cookie)], "");
    assert!(reply.headers("set-cookie").is_empty(), "{reply:?}");

    // Turned away there, they can try again.
    let (path, kept) = press();
    let said = back(&choose(&dev, &path, "choice=cancel"));
    assert!(said.contains("error=access_denied"), "{said}");
    refused(&format!("{kept}&{said}"));
    crate::page_quality::hold();
}
