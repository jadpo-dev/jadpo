//! A page of words, and what makes one a front page (area 22, "A page of
//! words" and "A front page"): the app's own pictures, a few records its
//! routes list, and links. The records are read as any caller's are; the
//! pictures are served from here, each at an address that is its own for
//! good.

use jadpo_std::email::escape_html;
use jadpo_std::pages::{AppPicture, PagePicture, PagePlan, PageSection, PageWords};

use super::cards::Cards;
use super::forms::{Reader, call};
use super::kept::{Reads, reads};
use super::listing;
use super::pages::{Body, Card, laid_out, paragraphs};
use super::{App, Request, Response, limited_request};
use crate::ctx::Ctx;
use crate::executor::Executor;

/// What the route of each section that lists records answered; `None` for
/// one that lists none and for one whose route refused, which is left out.
#[derive(Default)]
pub(super) struct Listed {
    answers: Vec<Option<serde_json::Value>>,
    /// The records the app draws itself.
    cards: Cards,
    /// The page is there without what failed, so only whoever runs the app
    /// is told.
    pub fault: Option<Box<crate::Fault>>,
}

/// Reads what the sections of `page` list, as the caller of its routes.
pub(super) async fn listed(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    (page, reader): (&PagePlan, Option<Reader<'_>>),
) -> Listed {
    let mut out = Listed::default();
    for section in &page.sections {
        let mut answer = None;
        if let Some((route, _)) = &section.list
            && let Reads::With(given) = reads(app.table, &[], *route, request)
            && let Some((call, found)) = call(app, &[], *route, request, &given)
        {
            let mut answered =
                crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found))
                    .await;
            if answered.status == 200 {
                answer = serde_json::from_slice(&answered.body).ok();
                if let (Some((_, list)), Some(held), Some(reader)) =
                    (&section.list, &answer, reader)
                {
                    out.cards
                        .list(executor, ctx, reader, (list, false), held)
                        .await;
                }
            }
            out.fault = out.fault.take().or_else(|| answered.fault.take());
        }
        out.answers.push(answer);
    }
    out.fault = out.fault.take().or_else(|| out.cards.fault.take());
    out
}

/// What comes before the title of a page with a picture: the title is in the
/// same part as the picture beside it.
pub(super) const BESIDE: &str = "<div class=\"front\"><div>";

/// What ends that part, after what is said under the title.
pub(super) fn beside(reader: Reader<'_>, held: &PagePicture) -> Option<String> {
    Some(format!("</div>{}</div>", picture(reader, held, true)?))
}

/// What the page of words `page` says and shows; `about` is what it is
/// about, given the text under its title.
pub(super) fn body(
    reader: Reader<'_>,
    page: &PagePlan,
    listed: &Listed,
    about: &dyn Fn(&str) -> Option<String>,
) -> Option<Body> {
    let words = &page.stages.first()?.words;
    let say = match &words.say {
        Some(say) => reader.says(say)?,
        None => String::new(),
    };
    let (buttons, links) = listing::link_parts(reader, &page.links, None, false)?;
    let mut inside = format!("{}{buttons}", paragraphs(&say));
    let mut above = String::new();
    if let Some(held) = &page.picture {
        above.push_str(BESIDE);
        inside.push_str(&beside(reader, held)?);
    }
    let mut folded = Vec::new();
    for (at, section) in page.sections.iter().enumerate() {
        let answered = listed.answers.get(at).and_then(Option::as_ref);
        match page.layout {
            Some(_) => folded.extend(under(reader, section, answered, &listed.cards)?),
            None => inside.push_str(&part(reader, section, answered, &listed.cards)?),
        }
    }
    if let Some(layout) = page.layout {
        inside.push_str(&laid_out(layout, &folded));
    }
    inside.push_str(&links);
    Some(Body {
        about: about(&say)?,
        card: match &page.picture {
            Some(held) => Some(card(reader, held)?),
            None => None,
        },
        main: String::new(),
        above,
        title: escape_html(&reader.says(&words.title)?),
        inside,
    })
}

/// A section's heading, and all that opens under it; nothing for one whose
/// records couldn't be listed.
fn under(
    reader: Reader<'_>,
    section: &PageSection,
    answered: Option<&serde_json::Value>,
    cards: &Cards,
) -> Option<Option<(String, String)>> {
    let PageWords { title, say } = &section.words;
    let mut inside = match say {
        Some(say) => paragraphs(&reader.says(say)?),
        None => String::new(),
    };
    if let Some((_, list)) = &section.list {
        let Some(answered) = answered else {
            return Some(None);
        };
        let rows = listing::laid(
            reader,
            list,
            answered,
            (None, None, Some(cards)),
            &listing::Alone,
        )?;
        inside.push_str(&rows);
    }
    if let Some(held) = &section.picture {
        inside.push_str(&picture(reader, held, false)?);
    }
    let (buttons, links) = listing::link_parts(reader, &section.links, None, false)?;
    inside.push_str(&(buttons + &links));
    let title = escape_html(&reader.says(title)?);
    Some(Some((format!("<h2>{title}</h2>"), inside)))
}

/// One section, with the records `answered` holds when it lists some.
fn part(
    reader: Reader<'_>,
    section: &PageSection,
    answered: Option<&serde_json::Value>,
    cards: &Cards,
) -> Option<String> {
    let PageWords { title, say } = &section.words;
    let mut words = format!("<h2>{}</h2>", escape_html(&reader.says(title)?));
    if let Some(say) = say {
        words.push_str(&paragraphs(&reader.says(say)?));
    }
    let (buttons, links) = listing::link_parts(reader, &section.links, None, false)?;
    if let Some((_, list)) = &section.list {
        let Some(answered) = answered else {
            return Some(String::new());
        };
        let rows = listing::laid(
            reader,
            list,
            answered,
            (None, None, Some(cards)),
            &listing::Alone,
        )?;
        return Some(format!(
            "<section class=\"picked\">{words}{rows}{buttons}{links}</section>"
        ));
    }
    Some(match &section.picture {
        Some(held) => format!(
            "<section class=\"beside\"><div>{words}{buttons}{links}</div>{}</section>",
            picture(reader, held, false)?
        ),
        None => format!("<section>{words}{buttons}{links}</section>"),
    })
}

/// The app's own picture, for a card of the page.
pub(super) fn card(reader: Reader<'_>, held: &PagePicture) -> Option<Card> {
    let own = reader.app.table.pictures.get(held.file as usize)?;
    // Nothing that shows a card draws an SVG.
    if own.media == "image/svg+xml" {
        return None;
    }
    Some(Card {
        address: own.path.clone(),
        shows: escape_html(&reader.says(&held.words)?),
        size: Some((own.width, own.height)),
    })
}

/// One of the app's own pictures, whose size is said so that nothing moves
/// as it arrives. The first on a page is asked for before the rest, which
/// wait until someone is near them.
fn picture(reader: Reader<'_>, held: &PagePicture, first: bool) -> Option<String> {
    let find = |at: u32| reader.app.table.pictures.get(at as usize);
    let own = find(held.file)?;
    let phone = match held.phone {
        Some(at) => {
            let AppPicture {
                path,
                width,
                height,
                ..
            } = find(at)?;
            format!(
                "<source media=\"(max-width:40rem)\" srcset=\"{path}\" width=\"{width}\" height=\"{height}\">"
            )
        }
        None => String::new(),
    };
    let when = if first {
        "fetchpriority=\"high\""
    } else {
        "loading=\"lazy\""
    };
    Some(format!(
        "<picture>{phone}<img class=\"picture\" src=\"{}\" width=\"{}\" height=\"{}\" alt=\"{}\" {when} decoding=\"async\"></picture>",
        own.path,
        own.width,
        own.height,
        escape_html(&reader.says(&held.words)?)
    ))
}

/// The answer to `request` when it is for one of the app's own `pictures`.
pub(super) fn file(request: &Request, pictures: &[AppPicture]) -> Option<Response> {
    if !matches!(request.method.as_str(), "GET" | "HEAD") {
        return None;
    }
    let held = pictures.iter().find(|held| held.path == request.path)?;
    let mut headers = vec![
        ("content-type", held.media.as_str()),
        ("cache-control", "public, max-age=31536000, immutable"),
        ("x-content-type-options", "nosniff"),
    ];
    // Opened by itself an SVG is a page, which could run what is in it.
    if held.media == "image/svg+xml" {
        headers.push((
            "content-security-policy",
            "default-src 'none'; style-src 'unsafe-inline'; sandbox",
        ));
    }
    Some(Response {
        status: 200,
        headers: headers
            .into_iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        body: held.bytes.clone(),
        ..Response::default()
    })
}
