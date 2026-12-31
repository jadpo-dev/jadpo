//! A file sent from a page Jadpo draws (area 22, "Sending a file"; chunk
//! PG14), as a browser with no JavaScript sends it, to `jadpo dev` over real
//! HTTP: what is kept, what is refused before a byte of it is, and who may
//! use one that waits between a form's steps.

use std::path::{Path, PathBuf};

use crate::components::Send;
use crate::drawn_forms::filled;
use crate::support::cli::Jadpo;
use crate::support::fake_s3::{self, FakeS3};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"application {
    connections: {
        papers: {
            driver: Driver.disk
            path: "/var/lib/club/papers"
        }
    }
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
"#,
    ),
    (
        "domains/club/types/stage.jadpo",
        "/// Where a claim is.\ntype Stage = Enum {\n    waiting\n    paid\n}\n",
    ),
    (
        "domains/club/entities/claim.jadpo",
        r#"use club/types { Stage }

/// Money a member asks for back.
entity Claim {
    id: Uuid
    title: Text
    receipt: File {
        store: papers
        max_size: 1kb
        types: [FileType.pdf, FileType.csv]
    }
    extra: File? {
        store: papers
        max_size: 1kb
        types: [FileType.pdf]
    }
    stage: Stage

    lifecycle: {
        initial: {
            stage: Stage.waiting
        }
        transitions: {
            pay: {
                when: stage == Stage.waiting
                set: {
                    stage: Stage.paid
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
"#,
    ),
    (
        "domains/club/types/new_claim.jadpo",
        "/// What someone claims.\ntype NewClaim = Input {\n    title: Text {\n        min_length: 1\n        max_length: 40\n    }\n    receipt: FileUpload\n}\n",
    ),
    (
        "domains/club/types/more_paper.jadpo",
        "/// One more paper.\ntype MorePaper = Input {\n    extra: FileUpload\n    note: Text {\n        max_length: 5\n    }\n}\n",
    ),
    (
        "domains/club/types/memo.jadpo",
        "/// A memo.\ntype Memo = Input {\n    extra: Text {\n        max_length: 50\n    }\n}\n",
    ),
    (
        "domains/club/actions/add_memo.jadpo",
        r#"use club/entities { Claim, ClaimNotFound }
use club/types { Memo }

/// Retitles a claim.
action add_memo(claim_id: Claim.id, input: Memo) fails ClaimNotFound -> Unit {
    attempt Claim.update(claim_id) {
        set: {
            title: input.extra
        }
    }
}
"#,
    ),
    (
        "domains/club/types/claim_view.jadpo",
        "use club/entities { Claim }\n\n/// A claim.\ntype ClaimView = Output {\n    pick: [Claim.id, Claim.title, Claim.receipt, Claim.extra, Claim.stage]\n}\n",
    ),
    (
        "domains/club/queries/claim_by_id.jadpo",
        "use club/entities { Claim, ClaimNotFound }\nuse club/types { ClaimView }\n\n/// One claim.\nquery claim_by_id(claim_id: Claim.id) fails ClaimNotFound -> ClaimView {\n    from: Claim\n    where: Claim.id == claim_id\n    missing: ClaimNotFound\n}\n",
    ),
    (
        "domains/club/actions/receipt_slot.jadpo",
        "use club/entities { Claim }\n\n/// Where a receipt goes.\naction receipt_slot() -> UploadSlot {\n    return Claim.receipt_upload()\n}\n",
    ),
    (
        "domains/club/actions/extra_slot.jadpo",
        "use club/entities { Claim }\n\n/// Where another paper goes.\naction extra_slot(claim_id: Claim.id) -> UploadSlot {\n    return Claim.extra_upload()\n}\n",
    ),
    (
        "domains/club/actions/make_claim.jadpo",
        r#"use club/entities { Claim }
use club/types { ClaimView, NewClaim }

/// Makes a claim.
action make_claim(input: NewClaim) -> ClaimView {
    var made: Claim = Claim.create {
        set: {
            title: input.title
            receipt: input.receipt
            extra: none
        }
    }
    return ClaimView {
        id: made.id
        title: made.title
        receipt: made.receipt
        extra: made.extra
        stage: made.stage
    }
}
"#,
    ),
    (
        "domains/club/actions/add_paper.jadpo",
        r#"use club/entities { Claim, ClaimNotFound }
use club/types { MorePaper }

/// Adds a paper to a claim.
action add_paper(claim_id: Claim.id, input: MorePaper) fails ClaimNotFound -> Unit {
    attempt Claim.update(claim_id) {
        set: {
            extra: input.extra
        }
    }
}
"#,
    ),
    (
        "domains/club/routes/api_claims.jadpo",
        r#"use club/actions { add_memo, add_paper, extra_slot, make_claim, receipt_slot }
use club/entities { Claim }
use club/queries { claim_by_id }
use club/types { ClaimView, Memo, MorePaper, NewClaim }

/// Claims.
routes ApiClaims {
    prefix: /api/claims

    /// Makes one.
    POST / {
        authentication: RouteAuthentication.none
        input: NewClaim
        output: ClaimView
        status: SuccessStatus.created
        run: make_claim(input)
    }

    /// Where its receipt goes.
    POST /slots {
        authentication: RouteAuthentication.none
        rate_limit: {
            requests: 15
            within: 1m
            by: RateLimitKey.ip
        }
        output: UploadSlot
        run: receipt_slot()
    }

    /// Where another of its papers goes.
    POST /{claim_id: Claim.id}/slots {
        authentication: RouteAuthentication.none
        output: UploadSlot
        run: extra_slot(claim_id)
    }

    /// Adds that paper.
    POST /{claim_id: Claim.id}/papers {
        authentication: RouteAuthentication.none
        input: MorePaper
        status: SuccessStatus.no_content
        run: add_paper(claim_id, input)
    }

    /// Retitles it.
    POST /{claim_id: Claim.id}/memos {
        authentication: RouteAuthentication.none
        input: Memo
        status: SuccessStatus.no_content
        run: add_memo(claim_id, input)
    }

    /// One of them.
    GET /{claim_id: Claim.id} {
        authentication: RouteAuthentication.none
        output: ClaimView
        run: claim_by_id(claim_id)
    }
}
"#,
    ),
    (
        "domains/club/journeys/claim_back.jadpo",
        r#"use club/entities { Claim }

/// Someone claims money back.
journey ClaimBack {
    path: /claims/{claim_id}
    load: GET /api/claims/{claim_id}

    form: {
        on_submit: POST /api/claims
        steps: {
            paper: {
                fields: {
                    receipt: {
                        from: POST /api/claims/slots
                    }
                }
            }
            about: {
                fields: [title]
            }
        }
    }

    stages: Claim.stage {
        waiting: {
            waits_for: {
                staff: 30d
            }
            actions: {
                memo: {
                    on_press: POST /api/claims/{claim_id}/memos
                    fields: [extra]
                }
                add: {
                    on_press: POST /api/claims/{claim_id}/papers
                    fields: {
                        note: {}
                        extra: {
                            from: POST /api/claims/{claim_id}/slots
                        }
                    }
                }
            }
        }
        paid: {
            ends: Ending.goal
        }
    }
}
"#,
    ),
    (
        "domains/club/translations/en_gb.jadpo",
        r#"translations {
    claim_back: {
        form: {
            steps: {
                paper: "Your receipt" {
                    fields: {
                        receipt: "The receipt"
                    }
                }
                about: "What was it for?" {
                    fields: {
                        title: "What you bought"
                    }
                }
            }
            check: "Check it" {
                send: "Claim"
            }
        }
        stages: {
            waiting: "{title} is waiting" {
                actions: {
                    memo: "Retitle" {
                        fields: {
                            extra: "New title"
                        }
                    }
                    add: "Add a paper" {
                        fields: {
                            note: "A note"
                            extra: "Another paper"
                        }
                    }
                }
            }
            paid: "{title} is paid"
        }
    }
    claim_not_found: "That claim isn't here."
}
"#,
    ),
];

/// One part of a form that was sent: a field, or a file with its name.
enum Part<'a> {
    Field(&'a str, &'a str),
    File(&'a str, &'a str, &'a str),
}

const EDGE: &str = "----club7d9f";

fn parts(parts: &[Part<'_>]) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            Part::Field(name, value) => out.push_str(&format!(
                "--{EDGE}\r\ncontent-disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )),
            Part::File(name, file, bytes) => out.push_str(&format!(
                "--{EDGE}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: application/pdf\r\n\r\n{bytes}\r\n"
            )),
        }
    }
    out.push_str(&format!("--{EDGE}--\r\n"));
    out
}

pub(crate) struct Club<'a> {
    /// Whether `jadpo dev` serves it.
    pub dev: bool,
    pub send: Send<'a>,
    pub origin: &'a str,
    /// How many files the store holds.
    pub held: &'a dyn Fn() -> usize,
    /// What a link to one of them gives.
    pub read: &'a dyn Fn(&str) -> String,
}

/// What a page answered: its status, its cookie, where it leads and itself.
struct Got {
    status: u16,
    head: String,
    html: String,
}

impl Got {
    fn header(&self, name: &str) -> &str {
        self.head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(held, _)| held.eq_ignore_ascii_case(name))
            .map_or("", |(_, value)| value.trim())
    }

    fn cookie(&self) -> &str {
        self.header("set-cookie").split(';').next().unwrap_or("")
    }

    fn field(&self, name: &str) -> Option<String> {
        filled(&self.html)
            .into_iter()
            .find(|(held, _)| held == name)
            .map(|(_, value)| value)
    }
}

impl Club<'_> {
    fn get(&self, path: &str) -> Got {
        let (status, head, html) = (self.send)("GET", path, &[], "");
        assert_eq!(status, 200, "{html}");
        Got { status, head, html }
    }

    fn post(&self, path: &str, cookie: &str, origin: &str, sent: &[Part<'_>]) -> Got {
        let kind = format!("multipart/form-data; boundary={EDGE}");
        let headers = [
            ("content-type", kind.as_str()),
            ("origin", origin),
            ("cookie", cookie),
        ];
        let headers = &headers[..if cookie.is_empty() { 2 } else { 3 }];
        let (status, head, html) = (self.send)("POST", path, headers, &parts(sent));
        Got { status, head, html }
    }

    /// The first step sent with `file`, as its own page asks.
    fn step(&self, cookie: &str, file: Part<'_>) -> Got {
        let page = self.get("/claims");
        let key = page.field("_key").expect("its key");
        let sent = [
            Part::Field("_step", "paper"),
            Part::Field("_key", &key),
            file,
            Part::Field("_go", "next"),
        ];
        self.post("/claims", cookie, self.origin, &sent)
    }
}

const PAPER: &str = "%PDF-1.7\nsix pounds";

pub(crate) fn a_file_is_sent_from_a_page(club: &Club<'_>) {
    refused_before_it_is_kept(club);
    wrong_ones_are_told_of(club);
    kept_between_steps(club);
    sent_by_a_button(club);
    too_many_are_refused(club);
}

/// Nothing is stored of a press that isn't let through.
fn refused_before_it_is_kept(club: &Club<'_>) {
    let before = (club.held)();
    let file = || Part::File("receipt", "bill.pdf", PAPER);
    let (step, go) = (
        || Part::Field("_step", "paper"),
        || Part::Field("_go", "next"),
    );
    let refused = |sent: &[Part<'_>], origin: &str| {
        let got = club.post("/claims", "", origin, sent);
        assert!((400..500).contains(&got.status), "{}", got.html);
        assert_eq!((club.held)(), before, "{}", got.html);
        got.status
    };
    // Sent from another site.
    assert_eq!(
        refused(&[step(), file(), go()], "https://elsewhere.test"),
        403
    );
    // Before it says which step it is for, for a step there isn't, or one
    // that asks for no file.
    refused(&[file(), step(), go()], club.origin);
    refused(&[Part::Field("_step", "none"), file(), go()], club.origin);
    refused(&[Part::Field("_step", "about"), file(), go()], club.origin);
    // For an answer that takes none, and one nothing asks for.
    refused(
        &[step(), Part::File("title", "a.pdf", PAPER), go()],
        club.origin,
    );
    refused(
        &[step(), Part::File("other", "a.pdf", PAPER), go()],
        club.origin,
    );
    // More than its answers may come to, and more parts than any form has.
    let long = "x".repeat(1_100_000);
    assert_eq!(
        refused(&[step(), Part::Field("title", &long)], club.origin),
        413
    );
    let many: Vec<Part<'_>> = (0..2_000).map(|_| Part::Field("title", "a")).collect();
    assert_eq!(refused(&many, club.origin), 413);
    // One that isn't what it says it is.
    let headers = [
        ("content-type", "multipart/form-data; boundary=none"),
        ("origin", club.origin),
    ];
    let (status, _, _) = (club.send)("POST", "/claims", &headers, &parts(&[step(), file()]));
    assert_eq!(status, 400);
    assert_eq!((club.held)(), before);
}

/// One the field doesn't take is said beside it, and isn't kept.
fn wrong_ones_are_told_of(club: &Club<'_>) {
    let before = (club.held)();
    let html = club.get("/claims").html;
    assert!(html.contains("enctype=\"multipart/form-data\""), "{html}");
    assert!(
        html.contains("type=\"file\" id=\"receipt\" name=\"receipt\" accept=\"application/pdf,.pdf,text/csv,.csv\""),
        "{html}"
    );
    assert!(html.contains("PDF, CSV. Up to 1 kB."), "{html}");
    let big = format!("%PDF-{}", "x".repeat(1_000));
    let wrong = |file: Part<'_>, words: &str| {
        let got = club.step("", file);
        assert_eq!(got.status, 422, "{}", got.html);
        assert!(got.html.contains(words), "{}", got.html);
        assert_eq!((club.held)(), before);
        assert!(got.field("receipt").is_none(), "{}", got.html);
    };
    wrong(
        Part::File("receipt", "bill.pdf", &big),
        "Choose a file of 1 kB or less.",
    );
    // Its bytes say what it is, whatever its name and its type do.
    wrong(
        Part::File("receipt", "bill.pdf", "\u{89}PNG\r\n\u{1a}\n"),
        "Choose a file of one of these kinds: PDF, CSV.",
    );
    // None chosen, as a browser says so.
    wrong(Part::File("receipt", "", ""), "Choose a file.<");
}

/// One waits until the last step, for whoever sent it and nobody else.
fn kept_between_steps(club: &Club<'_>) {
    let before = (club.held)();
    let got = club.step("", Part::File("receipt", "C:\\bills\\my <bill>.pdf", PAPER));
    assert_eq!(got.status, 200, "{}", got.html);
    assert!(got.html.contains("What was it for?"), "{}", got.html);
    assert_eq!((club.held)(), before + 1);
    let cookie = got.cookie().to_string();
    // Without its start in `jadpo dev` alone, where Safari won't have it.
    let whole = if club.dev {
        "jadpo_files="
    } else {
        "__Host-jadpo_files="
    };
    assert!(cookie.starts_with(whole), "{}", got.head);
    let kept = got.header("set-cookie");
    assert!(
        kept.ends_with("; Path=/; HttpOnly; Secure; SameSite=Lax"),
        "{kept}"
    );
    let held = got.field("receipt").expect("it is held");
    // The upload's own token, which anybody could use, is not in the page.
    assert!(!got.html.contains("upl_"), "{}", got.html);
    let key = got.field("_key").expect("its key");
    let to = |cookie: &str, held: &str, step: &str, title: &str, go: &str| {
        let sent = [
            Part::Field("_step", step),
            Part::Field("_key", &key),
            Part::Field("_checked", "1"),
            Part::Field("receipt", held),
            Part::Field("title", title),
            Part::Field("_go", go),
        ];
        club.post("/claims", cookie, club.origin, &sent)
    };
    // Checked, its name is what is shown.
    let check = to(&cookie, &held, "about", "Paint", "next");
    assert!(check.html.contains("my &lt;bill&gt;.pdf"), "{}", check.html);
    // Gone back to, it can be taken away.
    let back = to(&cookie, &held, "_check", "Paint", "change.receipt");
    assert!(
        back.html.contains("value=\"remove:receipt\""),
        "{}",
        back.html
    );
    assert!(back.html.contains("my &lt;bill&gt;.pdf"), "{}", back.html);
    let gone = to(&cookie, &held, "paper", "Paint", "remove:receipt");
    assert_eq!(gone.status, 200);
    assert!(gone.field("receipt").is_none(), "{}", gone.html);
    // Copied from the page, it is nothing to another browser, with a cookie
    // of its own or none; nor is one that was changed.
    let other = club.step("", Part::File("receipt", "b.pdf", PAPER));
    assert_ne!(other.cookie(), cookie);
    for (cookie, held) in [
        ("", held.as_str()),
        (other.cookie(), &held),
        (&cookie, &format!("{held}A")),
        (&cookie, "upl_e30.e30"),
    ] {
        let got = to(cookie, held, "_check", "Paint", "send");
        assert_ne!(got.status, 303, "{}", got.html);
        assert!(got.html.contains("Choose a file.<"), "{}", got.html);
    }
    // Sent, it is on the record.
    let sent = to(&cookie, &held, "_check", "Paint", "send");
    assert_eq!(sent.status, 303, "{}", sent.html);
    let page = sent.header("location").to_string();
    let (_, _, json) = (club.send)("GET", &format!("/api{page}"), &[], "");
    let made: serde_json::Value = serde_json::from_str(&json).expect("JSON");
    assert_eq!(made["receipt"]["name"], "my <bill>.pdf", "{json}");
    let url = made["receipt"]["url"].as_str().expect("its link");
    assert_eq!((club.read)(url), PAPER);
}

/// A button that asks for one: what else was wrong is put right without
/// choosing the file again.
fn sent_by_a_button(club: &Club<'_>) {
    let made = club.step("", Part::File("receipt", "b.pdf", PAPER));
    let cookie = made.cookie().to_string();
    let held = made.field("receipt").expect("held");
    let sent = club.post(
        "/claims",
        &cookie,
        club.origin,
        &[
            Part::Field("_step", "_check"),
            Part::Field("_key", "k-button"),
            Part::Field("receipt", &held),
            Part::Field("title", "Glue"),
            Part::Field("_go", "send"),
        ],
    );
    let page = sent.header("location").to_string();
    let html = club.get(&page).html;
    let at = html.find("name=\"_press\"").expect("which button");
    assert!(at < html.find("type=\"file\"").expect("a file"), "{html}");
    // Another button's answer by the same name is text, and stays so.
    let sent = [
        Part::Field("_press", "waiting.memo"),
        Part::Field("_key", "k-memo"),
        Part::Field("extra", "Paste"),
    ];
    let memo = club.post(&page, &cookie, club.origin, &sent);
    assert_eq!(memo.status, 303, "{}", memo.html);
    let press = "waiting.add";
    let key = club.get(&page).field("_key").expect("its key");
    let pressed = |note: &str, paper: Part<'_>| {
        let sent = [
            Part::Field("_press", press),
            Part::Field("_key", &key),
            Part::Field("note", note),
            paper,
        ];
        club.post(&page, &cookie, club.origin, &sent)
    };
    let before = (club.held)();
    let wrong = pressed(
        "far too long",
        Part::File("extra", "e\u{202e}.pdf", "%PDF-2"),
    );
    assert_eq!(wrong.status, 422, "{}", wrong.html);
    assert_eq!((club.held)(), before + 1);
    assert!(wrong.html.contains("e.pdf"), "{}", wrong.html);
    // The last by that name is the file's, after the other button's text.
    let mut named = filled(&wrong.html)
        .into_iter()
        .filter(|(name, _)| name == "extra");
    let (_, held) = named.next_back().expect("held");
    let right = pressed("ok", Part::Field("extra", &held));
    assert_eq!(right.status, 303, "{}", right.html);
    let (_, _, json) = (club.send)("GET", &format!("/api{page}"), &[], "");
    let made: serde_json::Value = serde_json::from_str(&json).expect("JSON");
    assert_eq!(made["extra"]["name"], "e.pdf", "{json}");
    assert_eq!(made["title"], "Paste", "{json}");
}

/// The slot's own route says how many someone may send.
fn too_many_are_refused(club: &Club<'_>) {
    let last = (0..=15).fold(0, |last, _| match last {
        429 => 429,
        _ => club.step("", Part::File("receipt", "b.pdf", PAPER)).status,
    });
    assert_eq!(last, 429);
    let before = (club.held)();
    let got = club.step("", Part::File("receipt", "b.pdf", PAPER));
    assert_eq!((got.status, (club.held)()), (429, before));
}

/// How many files `folder` holds, whatever the store calls them.
fn files_under(folder: &Path) -> usize {
    let Ok(all) = std::fs::read_dir(folder) else {
        return 0;
    };
    all.flatten()
        .map(|entry| match entry.path() {
            path if path.is_dir() => files_under(&path),
            // Beside the key it signs its links with, and what it says of each.
            path => usize::from(path.extension().is_none() && !path.ends_with("link-key")),
        })
        .sum()
}

/// The club's files; for `target`, with its papers in a store on S3 and a
/// deployable that runs there.
pub(crate) fn files(target: Option<&str>) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    let Some(target) = target else {
        return files;
    };
    let (limits, counted) = match target {
        "wasm" => (
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
            "    rate_limits: {\n        store: limits\n    }\n",
        ),
        _ => ("", ""),
    };
    let app = &mut files[0].1;
    for (from, to) in [
        (
            "            driver: Driver.disk\n            path: \"/var/lib/club/papers\"\n",
            "            driver: Driver.s3\n            host: config.s3_host\n            region: \"auto\"\n            bucket: \"pictures\"\n            credential: {\n                key_id: config.s3_key_id\n                secret: config.s3_secret\n            }\n".to_string(),
        ),
        (
            "    connections: {\n",
            format!("    connections: {{\n{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n"),
        ),
        (
            "    apis: {\n",
            format!("{counted}    deployables: {{\n        club: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n    apis: {{\n"),
        ),
    ] {
        assert!(app.contains(from), "{app}");
        *app = app.replacen(from, &to, 1);
    }
    files.push((
        "config.jadpo",
        "config {\n    database_url: PostgresUrl\n    s3_host: Text\n    s3_key_id: Text\n    s3_secret: Text {\n        secret: true\n    }\n}\n".to_string(),
    ));
    files
}

/// The same with the papers on S3, whose store takes a file only whole:
/// nothing is sent there of one that isn't let through.
pub(crate) fn a_file_is_sent_to_s3(send: Send<'_>, origin: &str, s3: &FakeS3) {
    a_file_is_sent_from_a_page(&Club {
        dev: false,
        send,
        origin,
        held: &|| s3.keys().len(),
        read: &|url| {
            let (status, _, bytes) = fake_s3::exchange(url, "GET", &[], b"");
            assert_eq!(status, 200, "{url}");
            String::from_utf8(bytes).expect("text")
        },
    });
    assert_eq!(s3.unverified(), 0);
}

#[test]
fn jadpo_dev_takes_a_file_from_a_page() {
    if !jadpo_test::live() {
        return;
    }
    let name = "page_files";
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    crate::sockets::write_at(&root, &files(None));
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        Jadpo::default().dated().succeeds(&root, args);
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database(name).expect("a database");
    crate::deployable::apply(&url, &crate::deployable::migrations(&root));
    let dev = crate::http::Dev::start_on(&root, &url);
    let send: Send<'_> = &|method, path, headers, body| {
        let reply = dev.send(method, path, headers, body);
        (reply.status, reply.head(), reply.body().to_string())
    };
    a_file_is_sent_from_a_page(&Club {
        dev: true,
        send,
        origin: "http://localhost",
        held: &|| files_under(&root.join(".jadpo")),
        read: &|url| send("GET", url, &[], "").2,
    });
    crate::page_quality::hold();
}
