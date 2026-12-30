//! How many there are of what a link on every page leads to (area 22, "On
//! every page"), such as the things in someone's basket. It is what one of
//! the app's own `GET` routes answers this caller, given what their browser
//! keeps, and it never makes anything.

use jadpo_value::Value;
use jadpo_value::json::Path;

use super::forms::{Reader, call};
use super::kept::{Reads, reads};
use super::pages::field;
use super::{App, Request, limited_request};
use crate::ctx::Ctx;
use crate::executor::Executor;

/// What each link of the header and then of the footer says in place of its
/// own words; `None` for one that counts nothing, when there are none, and
/// when its route refuses: no page is lost for want of a number.
pub(super) async fn counted(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    locale: u32,
) -> Vec<Option<String>> {
    let Some(site) = &app.table.site else {
        return Vec::new();
    };
    let plan = &site.locales;
    let reader = Reader { app, locale, plan };
    let mut out = Vec::new();
    // Two links may count what one route answers.
    let mut answers: Vec<(u32, Option<Value>)> = Vec::new();
    for link in site.header.iter().chain(&site.footer) {
        let Some(count) = &link.count else {
            out.push(None);
            continue;
        };
        if !answers.iter().any(|(route, _)| *route == count.route) {
            let mut answer = None;
            if let Reads::With(given) = reads(app.table, &[], count.route, request)
                && let Some((call, found)) = call(app, &[], count.route, request, &given)
            {
                let answered =
                    crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found))
                        .await;
                answer = (answered.status == 200)
                    .then(|| serde_json::from_slice(&answered.body).ok())
                    .flatten()
                    .and_then(|json: serde_json::Value| {
                        app.codecs
                            .read(count.output, &json, &Path::default(), &mut Vec::new())
                    });
            }
            answers.push((count.route, answer));
        }
        let answer = answers.iter().find(|(route, _)| *route == count.route);
        out.push(
            answer
                .and_then(|(_, answer)| answer.as_ref())
                .filter(|answer| matches!(field(answer, &count.shows), Some(Value::Int(many)) if *many > 0))
                .and_then(|answer| reader.said(&count.words, answer)),
        );
    }
    out
}
