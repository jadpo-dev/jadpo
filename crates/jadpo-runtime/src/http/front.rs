//! A page of words, and what makes one a front page (area 22, "A page of
//! words" and "A front page"): the app's own pictures, a few records its
//! routes list, and links. The records are read as any caller's are; the
//! pictures are served from here, each at an address that is its own for
//! good.

use jadpo_std::email::escape_html;
use jadpo_std::pages::{AppPicture, PagePicture, PagePlan, PageSection};

use super::cards::Cards;
use super::forms::{Reader, call};
use super::kept::{Reads, reads};
use super::listing;
use super::pages::Card;
use super::parts::{Image, Page, Part, Picture, Script, Section};
use super::{App, Request, Response, limited_request, map};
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

/// What the page of words `page` says and shows; `about` is what it is
/// about, given the text under its title.
pub(super) fn of<'p>(
    reader: Reader<'p>,
    page: &'p PagePlan,
    listed: &Listed,
    about: &dyn Fn(&str) -> Option<String>,
) -> Option<Page<'p>> {
    let words = &page.stages.first()?.words;
    let say = match &words.say {
        Some(say) => reader.says(say)?,
        None => String::new(),
    };
    let about = about(&say)?;
    let (buttons, links) = listing::link_parts(reader, &page.links, None, false)?;
    let mut inside = vec![Part::Text(say), Part::LinkButtons(buttons)];
    if let Some(held) = &page.picture {
        inside.push(Part::Beside(picture(reader, held, true)?));
    }
    let mut folded = Vec::new();
    for (at, held) in page.sections.iter().enumerate() {
        let answered = listed.answers.get(at).and_then(Option::as_ref);
        let Some(held) = section(reader, held, answered, &listed.cards)? else {
            continue;
        };
        match page.layout {
            Some(_) => folded.push(under(held)),
            None => inside.push(Part::Section(held)),
        }
    }
    if let Some(layout) = page.layout {
        inside.push(Part::Folded {
            layout,
            headed: true,
            parts: folded,
        });
    }
    inside.push(Part::Links(links));
    Some(Page {
        about,
        card: match &page.picture {
            Some(held) => card(reader, held)?,
            None => None,
        },
        script: Script::default(),
        after: Vec::new(),
        above: Vec::new(),
        title: reader.says(&words.title)?,
        inside,
    })
}

/// A section's heading, and all that opens under it.
fn under(held: Section<'_>) -> (String, Vec<Part<'_>>) {
    let mut inside = Vec::new();
    inside.extend(held.say.map(Part::Text));
    inside.extend(held.map.map(Part::Map));
    inside.extend(held.rows.map(Part::Rows));
    inside.extend(held.picture.map(Part::Picture));
    inside.extend([Part::LinkButtons(held.buttons), Part::Links(held.links)]);
    (held.title, inside)
}

/// One section, with the records `answered` holds when it lists some;
/// `None` within for one whose records couldn't be listed.
#[allow(clippy::option_option)]
fn section<'p>(
    reader: Reader<'p>,
    section: &'p PageSection,
    answered: Option<&serde_json::Value>,
    cards: &Cards,
) -> Option<Option<Section<'p>>> {
    let mut places = None;
    let rows = match (&section.list, answered) {
        (Some((_, list)), Some(answered)) => {
            if let Some(held) = &list.map {
                places = map::of_list(reader, held, list, answered)?;
            }
            let with = (None, None, Some(cards));
            Some(listing::laid(
                reader,
                list,
                answered,
                with,
                &listing::Alone,
            )?)
        }
        (Some(_), None) => return Some(None),
        (None, _) => None,
    };
    let (buttons, links) = listing::link_parts(reader, &section.links, None, false)?;
    Some(Some(Section {
        title: reader.says(&section.words.title)?,
        say: match &section.words.say {
            Some(say) => Some(reader.says(say)?),
            None => None,
        },
        map: places,
        rows,
        picture: match &section.picture {
            Some(held) => Some(picture(reader, held, false)?),
            None => None,
        },
        buttons,
        links,
    }))
}

/// The app's own picture, for a card of the page; `Some(None)` for one no
/// card can show, whose page is drawn all the same.
pub(super) fn card(reader: Reader<'_>, held: &PagePicture) -> Option<Option<Card>> {
    let own = reader.app.table.pictures.get(held.file as usize)?;
    // Nothing that shows a card draws an SVG.
    if own.media == "image/svg+xml" {
        return Some(None);
    }
    Some(Some(Card {
        address: own.path.clone(),
        shows: escape_html(&reader.says(&held.words)?),
        size: Some((own.width, own.height)),
    }))
}

/// One of the app's own pictures, the `first` on its page or not.
pub(super) fn picture<'p>(
    reader: Reader<'p>,
    held: &PagePicture,
    first: bool,
) -> Option<Picture<'p>> {
    let find = |at: u32| {
        let AppPicture {
            path,
            width,
            height,
            ..
        } = reader.app.table.pictures.get(at as usize)?;
        Some(Image {
            path,
            width: *width,
            height: *height,
        })
    };
    Some(Picture {
        file: find(held.file)?,
        phone: match held.phone {
            Some(at) => Some(find(at)?),
            None => None,
        },
        shows: reader.says(&held.words)?,
        first,
    })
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
