//! The mail `jadpo dev` caught (area 16, "The inbox page"; chunks 7.3c2
//! and V1), as the console shows it.
//!
//! Two panes: the mail newest first, and the one chosen, its HTML as a
//! reader's client shows it (in a sandboxed frame, its links opening in a
//! new tab), its text, its links and what the health checks found, with
//! SpamAssassin's rules when it was run on the mail (chunk 7.3c3), and the
//! request that sent it. `jadpo email clear` empties the inbox.

use std::path::Path;

use jadpo_runtime::http::Response;
use jadpo_std::email::escape_html as esc;
use jadpo_std::email_health::{Check, DISCLAIMER};

use super::{Kept, Page, Shown, code_spans, plain, respond, time};
use crate::dev_inbox::{self, Mail};
use crate::spam::Spam;

/// The newest mail, beside the list.
pub(super) fn list(kept: &Kept, view: &str) -> Shown {
    Shown::new(Page::Mail, panes(kept, kept.mails.last(), view, true))
}

/// The mail `id` names, beside the list.
pub(super) fn one(kept: &Kept, id: &str, view: &str) -> Shown {
    match kept.mails.iter().find(|mail| mail.id == id) {
        Some(mail) => Shown::one(
            Page::Mail,
            mail.subject.clone(),
            panes(kept, Some(mail), view, false),
        ),
        None => Shown {
            status: 404,
            ..Shown::one(
                Page::Mail,
                "That mail isn't kept".into(),
                panes(kept, None, view, false),
            )
        },
    }
}

/// A mail's HTML on its own, in a frame that runs nothing.
pub(super) fn body(root: &Path, id: &str) -> Response {
    match dev_inbox::read(root, id).and_then(|mail| mail.html) {
        Some(html) => respond(
            200,
            "text/html; charset=utf-8",
            framed(&html).into_bytes(),
            vec![(
                "content-security-policy".into(),
                "sandbox allow-popups allow-popups-to-escape-sandbox; default-src 'none'; img-src * data:; style-src 'unsafe-inline' *; font-src * data:".into(),
            )],
        ),
        None => plain(404, "This mail has no HTML part."),
    }
}

/// A mail's attachment, to keep.
pub(super) fn attachment(root: &Path, id: &str, index: &str) -> Response {
    let found = dev_inbox::read(root, id).and_then(|mail| {
        let index = index.parse::<usize>().ok()?;
        let name = mail.attachments.get(index)?.name.clone();
        Some((name, dev_inbox::attachment(root, &mail, index)?))
    });
    match found {
        Some((name, bytes)) => respond(
            200,
            "application/octet-stream",
            bytes,
            vec![(
                "content-disposition".into(),
                format!(
                    "attachment; filename=\"{}\"",
                    name.replace(['"', '\\', '\r', '\n'], "_")
                ),
            )],
        ),
        None => plain(404, "There is no such attachment."),
    }
}

/// A mail's HTML as its frame shows it: its links opening in a new tab,
/// since the frame is sandboxed, on the white a mail client gives it.
fn framed(html: &str) -> String {
    let base = "<base target=\"_blank\">";
    let lower = html.to_ascii_lowercase();
    match lower.find("<head>") {
        Some(at) => format!("{}{base}{}", &html[..at + 6], &html[at + 6..]),
        None => format!("{base}{html}"),
    }
}

/// Which part of a mail the page shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Html,
    Text,
    Links,
    Health,
}

impl View {
    fn word(self) -> &'static str {
        match self {
            View::Html => "html",
            View::Text => "text",
            View::Links => "links",
            View::Health => "health",
        }
    }
}

/// The list, and `chosen` shown in `view` (its HTML when it has one, else
/// its text, when none is asked for).
fn panes(kept: &Kept, chosen: Option<&Mail>, view: &str, index: bool) -> String {
    let all = &kept.mails;
    let mut list = String::new();
    for mail in all.iter().rev() {
        let current = chosen.is_some_and(|chosen| chosen.id == mail.id);
        let problems = mail.problems();
        let health = if problems == 0 {
            "<span class=\"health ok\"><span aria-hidden=\"true\">✓</span><span class=\"hidden\">every health check passes</span></span>".to_string()
        } else {
            format!(
                "<span class=\"health warn\"><span aria-hidden=\"true\">▲ {problems}</span><span class=\"hidden\">{n} health {word}</span></span>",
                n = problems,
                word = if problems == 1 { "problem" } else { "problems" }
            )
        };
        list.push_str(&format!(
            "<li><a href=\"/mail/{id}\"{current}><span class=\"line\"><span class=\"subject\">{subject}</span>{time}</span><span class=\"line\"><span class=\"to\">{to}</span>{health}</span><span class=\"kind\">{kind} · {id}</span></a></li>",
            id = esc(&mail.id),
            current = if current { " aria-current=\"true\"" } else { "" },
            subject = esc(&mail.subject),
            time = time(&mail.at, true),
            to = esc(&mail.to),
            kind = esc(mail.email_short()),
        ));
    }
    let side = if all.is_empty() {
        "<div class=\"empty\"><h1>No mail yet</h1><p>Each mail the app sends while <code>jadpo dev</code> runs lands here, rendered whole. Nothing leaves this machine.</p><p class=\"muted\">An agent reads the same inbox with <code>jadpo email list</code>.</p></div>".to_string()
    } else {
        format!(
            "<ol class=\"mails\">{list}</ol><p class=\"foot\">The last {kept} mails are kept. <code>jadpo email clear</code> empties the inbox. Health checks are an early indication only: they can't predict whether any provider puts a mail in the inbox.</p>",
            kept = dev_inbox::KEPT
        )
    };
    let main = match chosen {
        Some(mail) => detail(kept, mail, view),
        None if all.is_empty() => String::new(),
        None => "<div class=\"missing\"><h1>That mail isn't kept</h1><p>It may have been cleared, or pushed out by newer mail. Choose one from the list.</p></div>".to_string(),
    };
    let body_class = match (chosen.is_some() && !index, all.is_empty()) {
        (_, true) => "is-empty",
        (true, false) => "has-mail",
        (false, false) => "is-index",
    };
    format!(
        "<div class=\"mailbox {body_class}\"><nav class=\"side\" aria-label=\"Mail\">{side}</nav><div class=\"main\">{main}</div></div>"
    )
}

fn detail(kept: &Kept, mail: &Mail, asked: &str) -> String {
    let links = mail.links();
    let findings = mail.health();
    let problems = mail.problems();
    let view = match asked {
        "html" if mail.html.is_some() => View::Html,
        "text" => View::Text,
        "links" => View::Links,
        "health" => View::Health,
        _ if mail.html.is_some() => View::Html,
        _ => View::Text,
    };
    let id = esc(&mail.id);
    let mut meta = vec![
        ("from", esc(&mail.from)),
        ("to", esc(&mail.to)),
        ("sent", time(&mail.at, false)),
    ];
    if let Some(code) = sign_in_code(mail) {
        meta.push((
            "code",
            format!(
                "<span class=\"code\">{code}</span> <button type=\"button\" data-copy=\"{code}\">Copy code</button>"
            ),
        ));
    }
    meta.push((
        "type",
        format!("<span class=\"muted\">{}</span>", esc(&mail.email)),
    ));
    // The request that sent it, when its timeline is still kept, and the
    // command that shows the same (area 16, "The inbox page").
    if let Some(trace) = &mail.trace {
        if let Some(sent_by) = kept
            .requests
            .iter()
            .find(|one| one["traceId"].as_str() == Some(trace))
            && let Some(address) = super::requests::address(sent_by)
        {
            meta.push((
                "sent by",
                format!(
                    "<a href=\"{}\">{}</a>",
                    esc(&address),
                    esc(&super::requests::name(sent_by))
                ),
            ));
        }
        let command = format!("jadpo trace {}", esc(trace));
        meta.push((
            "trace",
            format!(
                "<code>{command}</code> <button type=\"button\" data-copy=\"{command}\">Copy command</button>"
            ),
        ));
    }
    for (index, attachment) in mail.attachments.iter().enumerate() {
        meta.push((
            "attached",
            format!(
                "<a href=\"/mail/{id}/attachments/{index}\" download>{name}</a> <span class=\"muted\">{kind} · {size}</span>",
                name = esc(&attachment.name),
                kind = esc(&attachment.content_type),
                size = crate::email::size(attachment.size as usize),
            ),
        ));
    }
    let meta: String = meta
        .into_iter()
        .map(|(label, value)| format!("<dt>{label}</dt><dd>{value}</dd>"))
        .collect();
    let total = Check::ALL.len();
    let spam_note = format!(
        "<span class=\"spam-note\">· {}</span>",
        esc(&mail.spam.short())
    );
    let strip = if problems == 0 {
        format!(
            "<p class=\"strip\"><span class=\"sym ok\" aria-hidden=\"true\">✓</span> Health: all {total} checks pass {spam_note}<a href=\"/mail/{id}?view=health\">What was checked</a></p>"
        )
    } else {
        format!(
            "<p class=\"strip\"><span class=\"sym warn\" aria-hidden=\"true\">▲</span> Health: <strong>{n}</strong> · {pass} of {total} checks pass {spam_note}<a href=\"/mail/{id}?view=health\">See what to fix</a></p>",
            n = if problems == 1 {
                "1 problem".to_string()
            } else {
                format!("{problems} problems")
            },
            pass = total - findings.len(),
        )
    };
    let tab = |this: View, label: String| {
        let current = if this == view {
            " aria-current=\"page\""
        } else {
            ""
        };
        format!(
            "<a href=\"/mail/{id}?view={word}\"{current}>{label}</a>",
            word = this.word()
        )
    };
    let mut tabs = String::new();
    if mail.html.is_some() {
        tabs.push_str(&tab(View::Html, "HTML".to_string()));
    }
    tabs.push_str(&tab(View::Text, "Text".to_string()));
    tabs.push_str(&tab(
        View::Links,
        format!("Links <span class=\"count\">{}</span>", links.len()),
    ));
    tabs.push_str(&tab(
        View::Health,
        if problems == 0 {
            "Health checks".to_string()
        } else {
            format!("Health checks <span class=\"count warn\">{problems}</span>")
        },
    ));
    let shown = match view {
        View::Html => format!(
            "<p class=\"note\">As a reader's mail client shows it, on white. Links open in a new tab. <a href=\"/mail/{id}/body\" target=\"_blank\" rel=\"noreferrer\">Open it alone</a></p><iframe class=\"frame\" src=\"/mail/{id}/body\" sandbox=\"allow-popups allow-popups-to-escape-sandbox\" title=\"The mail's HTML\"></iframe>"
        ),
        View::Text => match &mail.text {
            Some(text) => format!("<pre class=\"text\">{}</pre>", linked(text)),
            None => "<div class=\"absent\"><p><strong>This mail has no plain-text part.</strong> Filters score HTML-only mail as spam, and some readers show only text.</p><p class=\"muted\">Add a <code>.txt</code> template beside the email's type.</p></div>".to_string(),
        },
        View::Links => {
            if links.is_empty() {
                "<div class=\"absent\"><p>This mail has no links.</p></div>".to_string()
            } else {
                let items: String = links
                    .iter()
                    .enumerate()
                    .map(|(at, link)| {
                        let web = link.starts_with("https://") || link.starts_with("http://");
                        let shown = if web {
                            format!(
                                "<a href=\"{href}\" target=\"_blank\" rel=\"noreferrer\">{text}</a>",
                                href = esc(link),
                                text = esc(link)
                            )
                        } else {
                            format!("<span>{}</span>", esc(link))
                        };
                        format!(
                            "<li><span class=\"n\">{n}</span><div class=\"link\">{shown}<div class=\"actions\"><button type=\"button\" data-copy=\"{copy}\">Copy link</button><code>jadpo email open {id} {n}</code><button type=\"button\" data-copy=\"jadpo email open {id} {n}\">Copy command</button></div></div></li>",
                            n = at + 1,
                            copy = esc(link),
                        )
                    })
                    .collect();
                format!("<ol class=\"links\">{items}</ol>")
            }
        }
        View::Health => {
            let mut out = String::new();
            for finding in &findings {
                out.push_str(&format!(
                    "<li class=\"warn\"><span class=\"sym\" aria-hidden=\"true\">▲</span><div><h2>{title}</h2><p class=\"found\">{found}</p><p>{fix}</p></div></li>",
                    title = esc(finding.check.title()),
                    found = code_spans(&finding.detail),
                    fix = code_spans(finding.check.fix()),
                ));
            }
            let passed: String = Check::ALL
                .iter()
                .filter(|check| !findings.iter().any(|finding| finding.check == **check))
                .map(|check| {
                    format!(
                        "<li class=\"ok\"><span class=\"sym\" aria-hidden=\"true\">✓</span><div><h2>{}</h2></div></li>",
                        esc(&passed_title(*check))
                    )
                })
                .collect();
            format!(
                "<ul class=\"checks\">{out}{passed}</ul>{}<p class=\"disclaimer\">{}</p>",
                spam_section(&mail.spam),
                esc(DISCLAIMER)
            )
        }
    };
    format!(
        "<a class=\"back\" href=\"/mail\">← Mail</a><h1>{subject}</h1><dl class=\"meta\">{meta}</dl>{strip}<p class=\"caveat\">{caveat}</p><nav class=\"tabs\" aria-label=\"Parts of the mail\">{tabs}</nav><div class=\"view view-{word}\">{shown}</div>",
        subject = esc(&mail.subject),
        caveat = esc(
            "The health score is an early indication only: it can't predict whether any provider puts a mail in the inbox."
        ),
        word = view.word(),
    )
}

/// The sign-in code a mail holds, to copy: the one six-digit number
/// standing alone in its text, or its HTML's when it has no text (area
/// 8's codes are six digits).
fn sign_in_code(mail: &Mail) -> Option<String> {
    let text = match (&mail.text, &mail.html) {
        (Some(text), _) => text.clone(),
        (None, Some(html)) => jadpo_std::email_health::visible_text(html),
        (None, None) => return None,
    };
    let mut found: Vec<&str> = Vec::new();
    for word in text.split(|c: char| {
        c.is_whitespace() || matches!(c, ':' | ';' | '(' | ')' | '<' | '>' | '"' | '\'')
    }) {
        let word = word.trim_end_matches(['.', ',', '!', '?']);
        if word.len() == 6 && word.bytes().all(|b| b.is_ascii_digit()) && !found.contains(&word) {
            found.push(word);
        }
    }
    match found.as_slice() {
        [code] => Some((*code).to_string()),
        _ => None,
    }
}

/// SpamAssassin's part of the health view: its verdict and the rules it
/// matched, the most points first, or why it has none, never that the
/// mail is clean.
fn spam_section(spam: &Spam) -> String {
    let body = match spam {
        Spam::Ran(report) => {
            let (class, symbol) = if report.is_spam() {
                ("warn", "▲")
            } else {
                ("ok", "✓")
            };
            let rows: String = report
                .rules
                .iter()
                .map(|rule| {
                    format!(
                        "<tr class=\"{class}\"><td class=\"pts\">{points}</td><td><code>{name}</code></td><td>{description}</td></tr>",
                        class = if rule.counts() { "counts" } else { "info" },
                        points = esc(&rule.points),
                        name = esc(&rule.name),
                        description = esc(&rule.description),
                    )
                })
                .collect();
            let table = if rows.is_empty() {
                "<p class=\"muted\">No rule matched.</p>".to_string()
            } else {
                format!(
                    "<table class=\"rules\"><thead><tr><th class=\"pts\" scope=\"col\">Points</th><th scope=\"col\">Rule</th><th scope=\"col\">What it matched</th></tr></thead><tbody>{rows}</tbody></table>"
                )
            };
            format!(
                "<p class=\"verdict\"><span class=\"sym {class}\" aria-hidden=\"true\">{symbol}</span> {summary}</p>{table}{next}<p class=\"note\">Run on this machine with its network tests off, on the mail as the SMTP driver writes it.</p>",
                summary = esc(&spam.summary()),
                next = if report.is_spam() {
                    "<p>Fix the rules with the most points first: each says what it matched.</p>"
                } else {
                    ""
                },
            )
        }
        _ => {
            let (why, next) = spam.absent().unwrap_or_default();
            format!(
                "<div class=\"absent\"><p>{why}</p><p class=\"muted\">{next}.</p></div>",
                why = code_spans(&why),
                next = code_spans(&next),
            )
        }
    };
    format!(
        "<section class=\"spam\" aria-labelledby=\"spam-heading\"><h2 id=\"spam-heading\">SpamAssassin's rules</h2>{body}</section>"
    )
}

/// What a passing check says.
fn passed_title(check: Check) -> String {
    match check {
        Check::NoText => "Has a plain-text part",
        Check::ImageOnly => "Text, not only images",
        Check::BrokenHtml => "HTML parses cleanly",
        Check::LinkNotHttps => "Every link is absolute HTTPS",
        Check::LinkShortener => "No link shorteners",
        Check::CapitalSubject => "Subject not in capitals",
        Check::TooLarge => "Under Gmail's 102 KB clip",
        Check::Unsubscribe => "One-click unsubscribe, if bulk mail",
    }
    .to_string()
}

/// A text part escaped, each web address in it a link.
fn linked(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    for link in jadpo_std::email_health::text_links(text) {
        let Some(at) = rest.find(&link) else { continue };
        out.push_str(&esc(&rest[..at]));
        out.push_str(&format!(
            "<a href=\"{href}\" target=\"_blank\" rel=\"noreferrer\">{text}</a>",
            href = esc(&link),
            text = esc(&link)
        ));
        rest = &rest[at + link.len()..];
    }
    out.push_str(&esc(rest));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_six_digit_code_standing_alone_is_offered_to_copy() {
        let mail = |text: &str| Mail {
            id: "mail_1".into(),
            number: 1,
            at: String::new(),
            email: String::new(),
            trace: None,
            from: String::new(),
            to: String::new(),
            subject: String::new(),
            html: None,
            text: Some(text.to_string()),
            attachments: Vec::new(),
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            spam: Spam::NotRun,
        };
        assert_eq!(
            sign_in_code(&mail("Or enter this code: 482913.\n")),
            Some("482913".to_string())
        );
        assert_eq!(
            sign_in_code(&mail("Paid £48.00 on 2026-10-20, order 1234567")),
            None
        );
        assert_eq!(sign_in_code(&mail("Codes 111111 and 222222")), None);
    }
}
