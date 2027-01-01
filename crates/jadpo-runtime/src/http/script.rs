//! The script of a page that has something for one to do (area 22, "Pages
//! with a script"; chunk PG8), and what comes with it: its words, its style
//! and a wider policy. Every other page is sent as if there were none.

use jadpo_std::email::escape_html;
use jadpo_std::http::RouteTable;
use jadpo_std::pages::Asks;

use super::fields::{self, FIELDS, FIELDS_HASH, FIELDS_PATH};
use super::{KEY_IN_FLIGHT, Request, Response, look, map};

/// The script, `page.js` without its comments and indentation, which
/// `tools/checks/page_script.py` writes. Only a program with a page that needs it names it, so no
/// other's binary holds it.
pub const SCRIPT: &str = include_str!("page.min.js");

/// Where it is served: the start of its SHA-256 is in its name, so a browser
/// can keep it for good.
pub(super) const SCRIPT_PATH: &str = "/_jadpo/page-1801abab.js";
/// All of its SHA-256, by which a page's policy lets it in, and no other.
const SCRIPT_HASH: &str = "sha256-GAGrq5OV5jG02B/JMv/i/PnbM/r3EjIrnuY/7apOq5Y=";

/// How what it says looks.
const STYLE: &str = include_str!("script.css");

/// The header that says Jadpo drew a page that has the script, and which
/// release of the app drew it: the script takes no other page for its own.
const DRAWN_BY: &str = "jadpo-page";
/// The header of a refused press that may still be done, whose key the
/// script keeps for the next try.
const UNSETTLED: &str = "jadpo-unsettled";

/// The answer to `request` when it is for `script`, the program's own.
pub(super) fn file(
    request: &Request,
    table: &RouteTable,
    script: Option<&'static str>,
) -> Option<Response> {
    if !matches!(request.method.as_str(), "GET" | "HEAD") {
        return None;
    }
    let own = script.filter(|_| table.script.is_some() && request.path == SCRIPT_PATH);
    let fields = (request.path == fields::FIELDS_PATH && fields::any(table)).then_some(FIELDS);
    let script = own.or(fields).or_else(|| {
        let mut components = table.components.iter();
        let held = components.find(|held| held.path == request.path)?;
        Some(held.text.as_str())
    })?;
    Some(Response {
        status: 200,
        headers: [
            ("content-type", "text/javascript; charset=utf-8"),
            ("cache-control", "public, max-age=31536000, immutable"),
            ("x-content-type-options", "nosniff"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .to_vec(),
        body: script.as_bytes().to_vec(),
        ..Response::default()
    })
}

/// What the script adds to a page: nothing but the `policy` it has anyway,
/// for a page that doesn't need it.
pub(super) struct Added {
    pub policy: String,
    pub headers: Vec<(String, String)>,
    /// At the end of its head, and after its `main`.
    pub style: String,
    pub after: String,
}

/// What a page of the journey `name` that answers with `response` is sent
/// for the script, on top of `policy`.
pub(super) fn added(
    table: &RouteTable,
    name: &str,
    locale: u32,
    policy: String,
    response: &Response,
    sent: Option<&str>,
) -> Added {
    let words = table
        .script
        .as_ref()
        .filter(|script| script.journeys.iter().any(|journey| journey == name))
        .and_then(|script| script.words.iter().find(|(at, _)| *at == locale));
    // What makes its answers easier to give has nothing to say or to ask
    // for, so a page may have that alone.
    let (mut answers, mut answers_tag) = (String::new(), String::new());
    if fields::on(table, name) {
        answers = format!(" '{FIELDS_HASH}'");
        answers_tag =
            format!("<script src=\"{FIELDS_PATH}\" integrity=\"{FIELDS_HASH}\" defer></script>");
    }
    let Some((_, words)) = words else {
        return Added {
            policy: match answers.is_empty() {
                true => policy,
                false => format!("{policy}; script-src{answers}"),
            },
            headers: Vec::new(),
            style: String::new(),
            after: answers_tag,
        };
    };
    // The scripts of the app's own components on it (area 22, "An app's own
    // components"), which Jadpo's begins. A journey's form and its page have
    // the same ones, so going from one to the other changes no policy.
    let pages = table.pages.iter().filter(|page| page.name == name);
    let forms = table.forms.iter().filter(|form| form.name == name);
    let questions = forms
        .flat_map(|form| form.steps.iter().flat_map(|step| &step.fields))
        .filter_map(|asked| match &asked.asks {
            Asks::Record(choices) => choices.component.as_deref(),
            _ => None,
        });
    let mut held: Vec<u32> = pages
        .filter_map(|page| page.component.as_ref())
        .chain(questions)
        .filter_map(|component| component.script)
        .collect();
    held.sort_unstable();
    held.dedup();
    let (mut theirs, mut theirs_tag) = (String::new(), String::new());
    for script in held {
        let Some(held) = table.components.get(script as usize) else {
            continue;
        };
        let hash = format!("sha256-{}", jadpo_value::encoding::to_base64(&held.hash));
        theirs.push_str(&format!(" '{hash}'"));
        theirs_tag.push_str(&format!(
            "<script src=\"{}\" integrity=\"{hash}\" defer></script>",
            held.path
        ));
    }
    // Each script's own hash lets in that file and nothing else the site
    // serves, such as something a person uploaded.
    let policy = format!(
        "{}; script-src '{SCRIPT_HASH}'{answers}{theirs}; connect-src 'self'",
        policy.replacen(
            "; font-src",
            &format!(" {}; font-src", look::hash(STYLE)),
            1
        )
    );
    let (policy, map_tag) = match map::on(table, name) {
        true => map::let_in(table, &policy),
        false => (policy, String::new()),
    };
    // The policy names every style and script of the page by its hash, so
    // it changes whenever a release changes one of them.
    let by: String = jadpo_value::hash::sha256(policy.as_bytes())
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut headers = vec![(DRAWN_BY.to_string(), by.clone())];
    if unsettled(table, response) {
        headers.push((UNSETTLED.to_string(), "1".to_string()));
    }
    // An id, a time and a digest, which say nothing its reader can't see.
    let mut answer = String::new();
    if let Some(sent) = sent {
        headers.push((super::browser::SENT.to_string(), sent.to_string()));
        answer = format!(" data-sent=\"{sent}\"");
    }
    let mut said = String::new();
    let mut load = "";
    for word in words {
        match word.name.as_str() {
            "load" => load = &word.text,
            name => said.push_str(&format!(" data-{name}=\"{}\"", escape_html(&word.text))),
        }
    }
    Added {
        policy,
        headers,
        style: format!("<style>{STYLE}</style>"),
        // Where a report's id goes is left empty (chunk PG12).
        after: format!(
            "<div data-notice{said}><div role=\"status\"><p></p><p data-report></p></div><button type=\"button\" class=\"secondary\" hidden>{}</button></div><script src=\"{SCRIPT_PATH}\" integrity=\"{SCRIPT_HASH}\" data-page=\"{by}\"{answer} defer></script>{answers_tag}{theirs_tag}{map_tag}",
            escape_html(load)
        ),
    }
}

/// Whether what was sent may have been done, is still being done or never
/// got that far, so sending it again has to be the same press.
fn unsettled(table: &RouteTable, response: &Response) -> bool {
    let running = KEY_IN_FLIGHT.1;
    response.status >= 500
        || response.status == 429
        || (response.code.as_deref() == Some(running)
            // An app may declare a failure with the same code, which is an
            // answer like any other.
            && !table
                .refusals
                .iter()
                .any(|refusal| refusal.code == running && refusal.failure.is_some()))
}

#[cfg(test)]
mod tests {
    use jadpo_std::page_script::{PageScript, ScriptWord};

    use super::*;

    fn table() -> RouteTable {
        let word = |name: &str, text: &str| ScriptWord {
            name: name.into(),
            text: text.into(),
        };
        RouteTable {
            script: Some(PageScript {
                journeys: vec!["PlaceOrder".into()],
                words: vec![(
                    3,
                    vec![word("lost", "Say \"no\" <b>"), word("load", "Load")],
                )],
                store: None,
            }),
            ..RouteTable::default()
        }
    }

    fn on(table: &RouteTable, name: &str, response: &Response) -> Added {
        added(
            table,
            name,
            3,
            look::policy(table, &look::Sites::default()),
            response,
            None,
        )
    }

    #[test]
    fn the_script_is_named_by_its_own_hash() {
        let hash = jadpo_value::hash::sha256(SCRIPT.as_bytes());
        let short: String = hash.iter().take(4).map(|b| format!("{b:02x}")).collect();
        assert_eq!(SCRIPT_PATH, format!("/_jadpo/page-{short}.js"));
        let whole = jadpo_value::encoding::to_base64(&hash);
        assert_eq!(SCRIPT_HASH, format!("sha256-{whole}"));
    }

    #[test]
    fn only_a_program_with_such_a_page_serves_it() {
        let get = |method: &str, path: &str| Request {
            method: method.into(),
            path: path.into(),
            ..Request::default()
        };
        let asked = get("GET", SCRIPT_PATH);
        let served = file(&asked, &table(), Some(SCRIPT)).expect("served");
        assert_eq!(served.status, 200);
        assert_eq!(served.body, SCRIPT.as_bytes());
        assert!(file(&asked, &RouteTable::default(), Some(SCRIPT)).is_none());
        assert!(file(&asked, &table(), None).is_none());
        assert!(file(&get("POST", SCRIPT_PATH), &table(), Some(SCRIPT)).is_none());
        assert!(file(&get("GET", "/_jadpo/page.js"), &table(), Some(SCRIPT)).is_none());
    }

    #[test]
    fn a_page_that_needs_no_script_has_nothing_added() {
        for (table, name, locale) in [
            (table(), "SendClaim", 3),
            (table(), "PlaceOrder", 4),
            (RouteTable::default(), "PlaceOrder", 3),
        ] {
            let policy = look::policy(&table, &look::Sites::default());
            let left = added(
                &table,
                name,
                locale,
                policy.clone(),
                &Response::default(),
                None,
            );
            assert_eq!(left.policy, policy);
            assert!(left.headers.is_empty() && left.style.is_empty() && left.after.is_empty());
        }
    }

    #[test]
    fn a_page_that_needs_it_lets_in_that_file_and_its_words() {
        let page = on(&table(), "PlaceOrder", &Response::default());
        let extra = format!("; script-src '{SCRIPT_HASH}'; connect-src 'self'");
        assert!(page.policy.ends_with(&extra), "{}", page.policy);
        let style = format!(" {}; font-src", look::hash(STYLE));
        assert!(page.policy.contains(&style), "{}", page.policy);
        assert!(!page.policy.contains("unsafe"), "{}", page.policy);
        assert!(
            page.after
                .contains("data-lost=\"Say &quot;no&quot; &lt;b&gt;\""),
            "{}",
            page.after
        );
        assert!(
            page.after.contains("hidden>Load</button>"),
            "{}",
            page.after
        );
        // Another release's page is told apart by its styles too.
        let own = RouteTable {
            theme: Some("h1{margin:0}".into()),
            ..table()
        };
        let themed = added(
            &table(),
            "PlaceOrder",
            3,
            look::policy(&own, &look::Sites::default()),
            &Response::default(),
            None,
        );
        assert_ne!(themed.headers, page.headers);
    }

    #[test]
    fn a_press_that_may_still_be_done_says_so() {
        let answered = |table: &RouteTable, status: u16, code: &str| {
            let response = Response {
                status,
                code: Some(code.into()),
                ..Response::default()
            };
            on(table, "PlaceOrder", &response)
                .headers
                .iter()
                .any(|(name, _)| name == UNSETTLED)
        };
        assert!(answered(&table(), 503, "unavailable"));
        assert!(answered(&table(), 429, "rate_limited"));
        assert!(answered(&table(), 409, "conflict"));
        assert!(!answered(&table(), 409, "order_held"));
        assert!(!answered(&table(), 422, "invalid_input"));
        // An app's own `conflict` is an answer like any other.
        let mut own = table();
        own.refusals.push(jadpo_std::pages::PageRefusal {
            api: "main".into(),
            code: "conflict".into(),
            failure: Some("type orders.Conflict".into()),
            words: jadpo_std::translation::TranslationEntry {
                key: String::new(),
                params: Vec::new(),
                wordings: Vec::new(),
            },
        });
        assert!(!answered(&own, 409, "conflict"));
    }
}
