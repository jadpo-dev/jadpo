//! Bulk mail (area 16, "Bulk mail"; chunk L2e), end to end: a newsletter
//! sent to each member who asked for it through its own connection, a
//! reader's one-click unsubscribe posted with the token the mail carries,
//! the next issue not sent to them, and a link the app didn't sign refused.
//!
//! The tests run through `jadpo test` here, and compiled with the
//! interpreter's records in the gate's compiled step (`compiled.rs`, "bulk
//! mail"). Nothing reaches a network: the test's host catches the mail.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

/// The newsletter, as area 16's "Sending a newsletter" shows it.
pub(crate) fn files() -> Vec<(String, String)> {
    [
            (
                "app.jadpo",
                "use notes/entities { Member }\n\napplication {\n    display_name: \"Notes\"\n    connections: {\n        mail: {\n            driver: Driver.smtp\n            host: config.smtp_host\n        }\n        news: {\n            driver: Driver.smtp\n            host: config.news_host\n        }\n    }\n    email: {\n        connection: mail\n        from: config.mail_sender\n        bulk: {\n            connection: news\n            from: config.news_sender\n            signing_key: config.unsubscribe_key\n        }\n    }\n    events: {\n        store: main\n    }\n}\n\nprincipal {\n    user: {\n        subject: Member.email\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
            ),
            (
                "authentication.jadpo",
                "authentication {\n    browser_session: {\n        cookie: \"notes_session\"\n        origin: config.site\n    }\n}\n",
            ),
            (
                "config.jadpo",
                "config {\n    mail_sender: Email {\n        default: \"hello@notes.example\"\n    }\n    news_host: Hostname {\n        default: \"localhost\"\n    }\n    news_sender: Email {\n        default: \"news@notes.example\"\n    }\n    site: Url {\n        default: \"https://notes.example\"\n    }\n    smtp_host: Hostname {\n        default: \"localhost\"\n    }\n    unsubscribe_key: SigningKey\n}\n",
            ),
            (
                "domains/notes/actions/become_member.jadpo",
                "use notes/entities { Member }\nuse notes/failures { AlreadyAMember }\n\n/// Makes a member, who may ask for the news.\naction become_member(email: Member.email, wants_news: Member.wants_news) fails AlreadyAMember -> Member {\n    return attempt Member.create {\n        set: {\n            email: email\n            wants_news: wants_news\n        }\n        conflict: {\n            Member.email: AlreadyAMember\n        }\n    }\n}\n",
            ),
            (
                "domains/notes/actions/send_news.jadpo",
                "use notes/emails { NewsIssue }\nuse notes/queries { news_readers }\nuse notes/types { Headline }\n\n/// Sends this month's news to every member who asked for it.\naction send_news(headline: Headline) -> Unit {\n    for reader in news_readers() {\n        emit NewsIssue {\n            to: reader.email\n            locale: Locale.en_gb\n            headline: headline\n        }\n    }\n}\n",
            ),
            (
                "domains/notes/actions/send_news.test.jadpo",
                "use notes/actions { become_member }\nuse notes/entities { Member }\n\ntest \"the news goes to each reader who asked, with a way to stop it\" {\n    var ada: Member = attempt become_member(\"ada@notes.example\", true)\n    var bob: Member = attempt become_member(\"bob@notes.example\", false)\n    assert bob.wants_news == false\n    send_news(\"Notes can be shared\")\n    var sent: List<SentEmail> = email.sent\n    assert list.count(sent) == 1\n    assert list.all(sent, item -> item.to == ada.email and item.from == \"news@notes.example\")\n    assert list.all(sent, item -> item.unsubscribe_token != none)\n}\n\ntest \"a reader who unsubscribes gets no more news\" {\n    var ada: Member = attempt become_member(\"ada@notes.example\", true)\n    send_news(\"Notes can be shared\")\n    match list.first(email.sent) {\n        none -> {\n            assert list.count(email.sent) == 1\n        }\n        some(sent) -> {\n            assert sent.to == ada.email\n            var opted_out: Response = request {\n                method: HttpMethod.post\n                path: \"/email/unsubscribe\"\n                input: EmailUnsubscribe {\n                    token: sent.unsubscribe_token\n                }\n            }\n            assert opted_out.status == 204\n        }\n    }\n    send_news(\"Notes in folders\")\n    assert list.count(email.sent) == 1\n}\n\ntest \"a link this app didn't send is refused\" {\n    var opted_out: Response = request {\n        method: HttpMethod.post\n        path: \"/email/unsubscribe\"\n        input: EmailUnsubscribe {\n            token: \"AAAA\"\n        }\n    }\n    assert opted_out.status == 404\n    assert opted_out.code == \"unsubscribe_link_invalid\"\n}\n",
            ),
            (
                "domains/notes/emails/news_issue.html",
                "<h1>{{ headline }}</h1>\n<p><a href=\"{{ unsubscribe_link }}\">Unsubscribe</a></p>\n",
            ),
            (
                "domains/notes/emails/news_issue.jadpo",
                "use notes/types { Headline }\n\n/// This month's news, sent to every member who asked for it.\ntype NewsIssue = BulkEmailMessage {\n    headline: Headline\n}\n",
            ),
            (
                "domains/notes/emails/news_issue.txt",
                "{{ headline }}\n\nUnsubscribe: {{ unsubscribe_link }}\n",
            ),
            (
                "domains/notes/entities/member.jadpo",
                "/// Someone who reads the notes, and whether they asked for the news.\nentity Member {\n    id: Uuid\n    email: Email {\n        unique: true\n    }\n    wants_news: Bool\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public, Access.system]\n    }\n}\n",
            ),
            (
                "domains/notes/failures/already_a_member.jadpo",
                "/// Someone joined with this address before.\ntype AlreadyAMember = Failure {\n    kind: FailureKind.conflict\n}\n",
            ),
            (
                "domains/notes/queries/news_readers.jadpo",
                "use notes/entities { Member }\n\n/// Every member who asked for the news.\nquery news_readers() -> List<Member> {\n    from: Member\n    where: Member.wants_news == true\n    order: [Member.email asc]\n    limit: every\n}\n",
            ),
            (
                "domains/notes/translations/en_gb.jadpo",
                "translations {\n    news_issue: \"News from Notes\"\n}\n",
            ),
            (
                "domains/notes/types/headline.jadpo",
                "type Headline = Text {\n    min_length: 1\n    max_length: 120\n}\n",
            ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_string(), text.to_string()))
    .collect()
}

fn project(files: Vec<(String, String)>) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bulk-mail-l2e");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        fs::write(path, text).expect("write");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    root
}

#[test]
fn a_newsletter_is_sent_unsubscribed_from_and_not_sent_again() {
    let root = project(files());
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    if !jadpo_test::live() {
        return;
    }
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("3 passed"), "{}", tested.stdout);
}
