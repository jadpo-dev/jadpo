//! A component of the app's own as a document by itself, for an app on a
//! phone to show among its own parts (area 22, "An app's own components";
//! chunk PG27). It looks as it does on the web. Its script's calls are sent
//! by the app, which has what signs someone in: the document is told none of
//! that, and can ask nothing of the site itself.

use jadpo_std::components::PageComponent;
use jadpo_std::email::escape_html;
use jadpo_std::http::RouteTable;
use jadpo_value::Value;

use super::look::{Sites, hash, look, policy};
use super::pages::tag;

/// What starts the component and carries its calls, as
/// `tools/checks/page_script.py` writes it from `inside.js`.
const SCRIPT: &str = include_str!("inside.min.js");

/// The phone's page is around it, so it has no edges of its own.
const STYLE: &str =
    "main{max-width:none;padding:0}main>*{margin-top:0}body{background:transparent}";

/// The document that holds `html`, the element of `component`.
pub(super) fn document(
    table: &RouteTable,
    sites: &Sites,
    component: &PageComponent,
    html: &str,
    locale: u32,
) -> String {
    let (mut scripts, mut let_in) = (String::new(), String::new());
    let start = component.script;
    if let Some(start) = start.and_then(|start| table.components.get(start as usize)) {
        let sum = format!("sha256-{}", jadpo_value::encoding::to_base64(&start.hash));
        let lost = table.script.as_ref().and_then(|script| {
            let (_, words) = script.words.iter().find(|(at, _)| *at == locale)?;
            words.iter().find(|word| word.name == "lost")
        });
        scripts = format!(
            "<script data-lost=\"{}\">{SCRIPT}</script><script src=\"{}\" integrity=\"{sum}\" defer></script>",
            lost.map_or_else(String::new, |word| escape_html(&word.text)),
            start.path,
        );
        let_in = format!("; script-src {} '{sum}'", hash(SCRIPT));
    }
    // A policy in a document says nothing of what may hold it.
    let policy = policy(table, sites)
        .replacen("; font-src", &format!(" {}; font-src", hash(STYLE)), 1)
        .replacen("form-action 'self'", "form-action 'none'", 1)
        .replacen("; frame-ancestors 'none'", "", 1);
    let theme = table.theme.as_deref();
    let theme = theme.map_or_else(String::new, |theme| format!("<style>{theme}</style>"));
    let dir = match jadpo_value::locale::direction(locale) {
        Value::Variant(direction) if direction.ordinal == 1 => " dir=\"rtl\"",
        _ => "",
    };
    format!(
        "<!doctype html>\n<html lang=\"{}\"{dir}><head><meta charset=\"utf-8\"><meta http-equiv=\"content-security-policy\" content=\"{policy}{let_in}\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><style>{}</style>{theme}<style>{STYLE}</style></head><body><main>{html}</main>{scripts}</body></html>\n",
        tag(locale),
        look(table),
    )
}
