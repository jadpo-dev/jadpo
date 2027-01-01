//! An expense claim opened by people who are signed out (area 22, "Signing
//! in from a page"; chunk PG6b), on a compiled host: the form sends its
//! claimant to sign in by an email's code and brings them back, their
//! manager and finance come from a link to the claim by the email's own
//! link, and the claim reaches its end. The emails go to a mail server on
//! this machine. `magic_links.rs` holds the refusals.

use std::time::{Duration, Instant};

use crate::drawn_people::{deployed_files, heading, person, sends_a_claim, sent, values};
use crate::support::fake_smtp::{FakeSmtp, base64_text};

/// Where the claims are served, as their settings say.
pub(crate) const SITE: &str = "https://claims.example";

/// The claims as one deployable for `target`, whose people sign in by an
/// email sent through the server at `port`.
pub(crate) fn files(target: &str, port: u16) -> Vec<(&'static str, String)> {
    let mut files = deployed_files(target);
    let mail = format!(
        "    display_name: \"Claims\"\n    connections: {{\n        mail: {{\n            driver: Driver.smtp\n            host: \"127.0.0.1\"\n            port: {port}\n        }}\n"
    );
    for (path, from, to) in [
        ("app.jadpo", "    connections: {\n", mail.as_str()),
        (
            "app.jadpo",
            "    deployables: {\n",
            "    email: {\n        connection: mail\n        from: config.mail_sender\n    }\n    deployables: {\n",
        ),
        (
            "app.jadpo",
            "            serves: [main]\n",
            "            serves: [main]\n            runs: [Trigger.subscribers]\n",
        ),
        (
            "config.jadpo",
            "    database_url: PostgresUrl\n",
            "    database_url: PostgresUrl\n    mail_sender: Email {\n        default: \"hello@claims.example\"\n    }\n    site: Url\n",
        ),
        (
            "authentication.jadpo",
            "authentication {\n",
            "use claims/entities { Person }\n\nauthentication {\n",
        ),
        (
            "authentication.jadpo",
            "        cookie: \"claims_session\"\n    }\n",
            "        cookie: \"claims_session\"\n        origin: config.site\n    }\n    sign_in: {\n        magic_link: {\n            address: Person.handle\n            link: \"/sign-in/confirm\"\n        }\n    }\n",
        ),
        (
            "domains/claims/entities/person.jadpo",
            "    handle: Text {",
            "    handle: Email {",
        ),
        (
            "domains/claims/types/person_view.jadpo",
            "    handle: Text",
            "    handle: Email",
        ),
    ] {
        let (_, text) = files
            .iter_mut()
            .find(|(held, _)| *held == path)
            .expect("the file");
        assert_eq!(text.matches(from).count(), 1, "{path}: {from}\n{text}");
        *text = text.replace(from, to);
    }
    files
}

/// Sends a request and gives the status, the headers as `name: value`
/// lines and the body.
pub(crate) type Exchange<'a> =
    &'a dyn Fn(&str, &str, &[(&str, &str)], &str) -> (u16, String, String);

/// The value of each header `name`.
pub(crate) fn headers<'h>(head: &'h str, name: &str) -> Vec<&'h str> {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(held, _)| held.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
        .collect()
}

struct Browser<'a> {
    exchange: Exchange<'a>,
    cookies: String,
}

impl Browser<'_> {
    fn get(&self, path: &str) -> (u16, String, String) {
        (self.exchange)("GET", path, &[("cookie", &self.cookies)], "")
    }

    fn post(&self, path: &str, body: &str) -> (u16, String, String) {
        let sent = [
            ("cookie", self.cookies.as_str()),
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", SITE),
        ];
        (self.exchange)("POST", path, &sent, body)
    }

    /// Opens `path` signed out and asks for an email to `address`: what the
    /// address of the sign-in page brings back to.
    fn asks(&self, path: &str, address: &str) -> String {
        let (status, head, html) = self.get(path);
        assert_eq!(status, 303, "{html}");
        let to = headers(&head, "location").concat();
        let back = to
            .strip_prefix("/sign-in?")
            .expect("to sign in")
            .to_string();
        let (status, _, html) = self.get(&to);
        assert_eq!((status, heading(&html)), (200, "Sign in"), "{html}");
        let (status, _, html) = self.post("/sign-in", &format!("{back}&address={address}"));
        assert_eq!(
            (status, heading(&html)),
            (200, "Check your email"),
            "{html}"
        );
        back
    }

    /// Signs in with `body` at `path`, which leads back to `to`.
    fn signs_in(&mut self, path: &str, body: &str, to: &str) {
        let (status, head, html) = self.post(path, body);
        assert_eq!(status, 303, "{html}");
        assert_eq!(headers(&head, "location"), [to]);
        let cookies: Vec<&str> = headers(&head, "set-cookie")
            .into_iter()
            .filter_map(|cookie| cookie.split(';').next())
            .filter(|pair| !pair.ends_with('='))
            .collect();
        self.cookies = cookies.join("; ");
    }
}

/// The text of the `count`th email, once it has arrived.
pub(crate) fn mail(server: &FakeSmtp, count: usize) -> String {
    let started = Instant::now();
    loop {
        if let Some(mail) = server.received().get(count - 1) {
            let (_, part) = mail
                .data
                .split_once("Content-Type: text/plain")
                .expect("a text part");
            let (_, part) = part.split_once("\r\n\r\n").expect("its text");
            let (part, _) = part.split_once("\r\n--").expect("its end");
            return base64_text(part);
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "no email {count}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn after<'t>(text: &'t str, mark: &str, length: usize) -> &'t str {
    let (_, rest) = text
        .split_once(mark)
        .unwrap_or_else(|| panic!("no `{mark}`: {text}"));
    rest.get(..length).expect("all of it")
}

/// The whole of one claim, by three people who all start signed out.
/// `url` is the host's own database.
pub(crate) fn a_claim_reaches_its_end(exchange: Exchange<'_>, server: &FakeSmtp, url: &str) {
    let send = |method: &str, path: &str, headers: &[(&str, &str)], body: &str| {
        let (status, _, text) = exchange(method, path, headers, body);
        (status, text)
    };
    let (ann, _) = person(&send, "ann");
    let (bo, _) = person(&send, "bo");
    let (cy, _) = person(&send, "cy");
    crate::drawn_people::changed(
        url,
        &format!(
            "INSERT INTO finance_member (id, person_id, role) VALUES (gen_random_uuid(), '{cy}', 'payer')"
        ),
    );
    let signed_out = || Browser {
        exchange,
        cookies: String::new(),
    };

    // Ann types the code.
    let mut browser = signed_out();
    let back = browser.asks("/claims", "ann%40claims.example");
    let code = after(&mail(server, 1), "code: ", 6).to_string();
    browser.signs_in(
        "/sign-in",
        &format!("{back}&address=ann%40claims.example&code={code}"),
        "/claims",
    );
    let signed = [("cookie", browser.cookies.as_str())];
    sends_a_claim(SITE, &send, &signed, (&ann, &bo));
    let claims = crate::deployable::rows(url, "SELECT id::text FROM claim");
    let claim = format!("{claims:?}");
    let claim = claim
        .split(|letter: char| !(letter.is_ascii_hexdigit() || letter == '-'))
        .find(|part| part.len() == 36)
        .unwrap_or_else(|| panic!("no claim: {claim}"));
    let page = format!("/claims/{claim}");
    let (_, _, html) = browser.get(&page);
    assert_eq!(heading(&html), "Waiting for your manager", "{html}");

    // A press once the session has ended asks for a new one, and does
    // nothing.
    let (status, head, html) = signed_out().post(&page, "_press=submitted.approve");
    assert_eq!(status, 303, "{html}");
    // The Workers test reads headers in lower case.
    let to = headers(&head, "location").concat().to_lowercase();
    assert!(to.starts_with("/sign-in?return_to=%2fclaims%2f"), "{to}");

    // Bo and Cy open the email's link, and each presses what is theirs.
    for (count, who, shown, press) in [
        (2, "bo", "Can you approve this?", "submitted.approve"),
        (3, "cy", "Ready to pay", "approved.pay"),
    ] {
        let mut browser = signed_out();
        browser.asks(&page, &format!("{who}%40claims.example"));
        let token = after(&mail(server, count), "/sign-in/confirm?token=", 64).to_string();
        let (status, _, html) = browser.get(&format!("/sign-in/confirm?token={token}"));
        assert_eq!((status, heading(&html)), (200, "Sign in"), "{html}");
        assert_eq!(values(&html, "token"), [token.as_str()]);
        browser.signs_in("/sign-in/confirm", &format!("token={token}"), &page);
        let (status, _, html) = browser.get(&page);
        assert_eq!((status, heading(&html)), (200, shown), "{html}");
        let (status, _, html) = browser.post(&page, &sent(&html, press));
        assert_eq!(status, 303, "{html}");
    }
    let (_, _, html) = browser.get(&page);
    assert_eq!(heading(&html), "Paid", "{html}");
}
