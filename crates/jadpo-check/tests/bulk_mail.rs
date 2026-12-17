//! Bulk mail (area 16, "Bulk mail"; chunk L2e): a `BulkEmailMessage` goes
//! through `email: { bulk: }`'s own connection, each of its templates
//! writes its unsubscribe link, and a transactional email sent the way
//! bulk mail is, the same words to each item of a loop or a batch, is
//! `email.sent_in_bulk`.

use jadpo_db::Layout;

use crate::support;

const NONE: &[&str] = &[];

/// The notes app with `bulk` as its `email: { bulk: }` block, or none.
fn app(bulk: Option<&str>) -> String {
    let bulk = bulk.map_or_else(String::new, |bulk| format!("        bulk: {bulk}\n"));
    format!(
        "use notes/entities {{ Member }}\n\napplication {{\n    display_name: \"Notes\"\n    connections: {{\n        mail: {{\n            driver: Driver.smtp\n            host: \"smtp.notes.example\"\n        }}\n        news: {{\n            driver: Driver.smtp\n            host: \"news.notes.example\"\n        }}\n    }}\n    email: {{\n        connection: mail\n        from: \"hello@notes.example\"\n{bulk}    }}\n    events: {{\n        store: main\n    }}\n}}\n\nprincipal {{\n    user: {{\n        subject: Member.email\n    }}\n}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
    )
}

const BULK: &str =
    "{\n            connection: news\n            signing_key: config.unsubscribe_key\n        }";

const CONFIG: &str = "config {\n    site: Url {\n        default: \"https://notes.example\"\n    }\n    unsubscribe_key: SigningKey\n    plain_key: Text\n}\n";

const AUTHENTICATION: &str = "authentication {\n    browser_session: {\n        cookie: \"notes_session\"\n        origin: config.site\n    }\n}\n";

const MEMBER: &str = "entity Member {\n    id: Uuid\n    email: Email {\n        unique: true\n    }\n    name: Text\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public, Access.system]\n    }\n}\n";

const QUERY: &str = "use notes/entities { Member }\n\n/// Every member.\nquery every_member() -> List<Member> {\n    from: Member\n    order: [Member.email asc]\n    limit: every\n}\n";

const HTML: &str =
    "<h1>{{ headline }}</h1>\n<p><a href=\"{{ unsubscribe_link }}\">Unsubscribe</a></p>\n";
const TEXT: &str = "{{ headline }}\n\nUnsubscribe: {{ unsubscribe_link }}\n";

/// The news email on `base`, with its two templates.
fn news(base: &str, html: &str, text: &str) -> Vec<(String, String)> {
    vec![
        (
            "domains/notes/emails/news_issue.jadpo".to_string(),
            format!("/// The month's news.\ntype NewsIssue = {base} {{\n    headline: Text\n}}\n"),
        ),
        (
            "domains/notes/emails/news_issue.html".to_string(),
            html.to_string(),
        ),
        (
            "domains/notes/emails/news_issue.txt".to_string(),
            text.to_string(),
        ),
        (
            "domains/notes/translations/en_gb.jadpo".to_string(),
            "translations {\n    news_issue: \"News from Notes\"\n}\n".to_string(),
        ),
    ]
}

/// An action that emits a `NewsIssue` for each member, with `headline:`
/// as written.
fn loop_action(headline: &str) -> (String, String) {
    (
        "domains/notes/actions/send_news.jadpo".to_string(),
        format!(
            "use notes/emails {{ NewsIssue }}\nuse notes/queries {{ every_member }}\n\n/// Sends the news to every member.\naction send_news(headline: Member.name) -> Unit {{\n    for member in every_member() {{\n        emit NewsIssue {{\n            to: member.email\n            locale: Locale.en_gb\n            headline: {headline}\n        }}\n    }}\n}}\n"
        )
        .replace(
            "use notes/queries",
            "use notes/entities { Member }\nuse notes/queries",
        ),
    )
}

fn problems(files: Vec<(String, String)>) -> Vec<String> {
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            ![
                "import.unused",
                "layout.unused_declaration",
                "record.out_of_date",
            ]
            .iter()
            .any(|rule| problem.contains(&format!(" {rule}:")))
        })
        .collect()
}

fn project(app: String, mut more: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut files = vec![
        ("app.jadpo".to_string(), app),
        ("config.jadpo".to_string(), CONFIG.to_string()),
        (
            "authentication.jadpo".to_string(),
            AUTHENTICATION.to_string(),
        ),
        (
            "domains/notes/entities/member.jadpo".to_string(),
            MEMBER.to_string(),
        ),
        (
            "domains/notes/queries/every_member.jadpo".to_string(),
            QUERY.to_string(),
        ),
    ];
    files.append(&mut more);
    files
}

#[test]
fn a_bulk_email_goes_through_its_own_connection() {
    let mut more = news("BulkEmailMessage", HTML, TEXT);
    more.push(loop_action("headline"));
    assert_eq!(problems(project(app(Some(BULK)), more.clone())), NONE);
    // With no `bulk:`, nothing sends it.
    assert_eq!(
        problems(project(app(None), more.clone())),
        vec![
            "domains/notes/actions/send_news.jadpo email.connection_required: `NewsIssue` is bulk mail, and nothing sends bulk mail"
        ]
    );
    // Bulk mail through the connection every other email takes.
    assert_eq!(
        problems(project(
            app(Some(&BULK.replace("news", "mail"))),
            more.clone()
        )),
        vec![
            "app.jadpo email.settings_invalid: Bulk mail goes through `mail`, as every other email does"
        ]
    );
    // Its links are signed with a `SigningKey`.
    assert_eq!(
        problems(project(
            app(Some(&BULK.replace("unsubscribe_key", "plain_key"))),
            more.clone()
        )),
        vec!["app.jadpo email.settings_invalid: `signing_key:` must read a `SigningKey` setting"]
    );
    // And they point at the browser session's origin.
    let mut files = project(app(Some(BULK)), more);
    files.retain(|(path, _)| path != "authentication.jadpo");
    let found = problems(files);
    assert!(
        found.iter().any(|problem| problem
            == "app.jadpo semantic.auth_setting_required: `bulk:` needs a browser session's origin"),
        "{found:#?}"
    );
}

#[test]
fn every_part_of_a_bulk_email_shows_its_unsubscribe_link() {
    let found = problems(project(
        app(Some(BULK)),
        news(
            "BulkEmailMessage",
            "<h1>{{ headline }}</h1>\n",
            "{{ headline }}\n",
        ),
    ));
    assert_eq!(
        found,
        vec![
            "domains/notes/emails/news_issue.jadpo email.unsubscribe_missing: `NewsIssue`'s `news_issue.html` has no unsubscribe link",
            "domains/notes/emails/news_issue.jadpo email.unsubscribe_missing: `NewsIssue`'s `news_issue.txt` has no unsubscribe link",
        ]
    );
    // A transactional email has no unsubscribe link to write.
    let found = problems(project(
        app(None),
        news(
            "EmailMessage",
            "<h1>{{ unsubscribe_link }}</h1>\n",
            "{{ headline }}\n",
        ),
    ));
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("`unsubscribe_link`")),
        "{found:#?}"
    );
}

/// Area 16, "Transactional mail sent as bulk mail".
#[test]
fn a_transactional_email_sent_as_bulk_mail_is_reported() {
    let plain = |action: (String, String)| {
        let mut more = news(
            "EmailMessage",
            "<h1>{{ headline }}</h1>\n",
            "{{ headline }}\n",
        );
        more.push(action);
        problems(project(app(None), more))
    };
    // The same words to every member.
    assert_eq!(
        plain(loop_action("headline")),
        vec![
            "domains/notes/actions/send_news.jadpo email.sent_in_bulk: `NewsIssue` is sent as bulk mail is"
        ]
    );
    // Words of each member's own are a notice to each.
    assert_eq!(plain(loop_action("member.name")), NONE);
    // Declined with a reason, it stays.
    let (path, text) = loop_action("headline");
    let declined = text.replace(
        "/// Sends the news to every member.\n",
        "/// Sends the news to every member.\ndecline email.sent_in_bulk: \"Each member's contract includes the monthly report.\"\n",
    );
    assert_eq!(plain((path, declined)), NONE);
    // Bulk mail sent so is what bulk mail is for.
    let mut more = news("BulkEmailMessage", HTML, TEXT);
    more.push(loop_action("headline"));
    assert_eq!(problems(project(app(Some(BULK)), more)), NONE);
}

/// The action a batch's `each:` calls is sent once for each item.
#[test]
fn a_transactional_email_a_batch_sends_to_each_item_is_reported() {
    let batch = |headline: &str| {
        let mut more = news(
            "EmailMessage",
            "<h1>{{ headline }}</h1>\n",
            "{{ headline }}\n",
        );
        more.push((
            "domains/notes/actions/tell_member.jadpo".to_string(),
            format!(
                "use notes/emails {{ NewsIssue }}\nuse notes/entities {{ Member }}\n\n/// Tells one member the news.\naction tell_member(member: Member) -> Unit {{\n    emit NewsIssue {{\n        to: member.email\n        locale: Locale.en_gb\n        headline: {headline}\n    }}\n}}\n"
            ),
        ));
        more.push((
            "domains/notes/types/member_page.jadpo".to_string(),
            "/// Where a walk over the members has got to.\ntype MemberPage = Input {\n    page_size: PageSize {\n        default: 50\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n".to_string(),
        ));
        more.push((
            "domains/notes/queries/members.jadpo".to_string(),
            "use notes/entities { Member }\nuse notes/types { MemberPage }\n\n/// Every member, a page at a time.\nquery members(page: MemberPage) -> Page<Member> {\n    from: Member\n    order: [Member.id asc]\n    page: {\n        size: page.page_size\n        after: page.after\n    }\n}\n".to_string(),
        ));
        more.push((
            "domains/notes/actions/tell_everyone.jadpo".to_string(),
            "use notes/actions { tell_member }\nuse notes/queries { members }\nuse notes/types { MemberPage }\n\n/// Tells every member the news.\naction tell_everyone() -> BatchRun {\n    return batches.each(\n        from: members(MemberPage {}),\n        each: member -> tell_member(member)\n    )\n}\n".to_string(),
        ));
        problems(project(app(None), more))
    };
    let found = batch("\"The office is closed on Friday\"");
    assert_eq!(
        found,
        vec![
            "domains/notes/actions/tell_member.jadpo email.sent_in_bulk: `NewsIssue` is sent as bulk mail is"
        ]
    );
    assert_eq!(batch("member.name"), NONE);
}
