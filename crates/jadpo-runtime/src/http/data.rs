//! A page as data, for an app that asks (area 22, "A page as data"; chunk
//! PG22): what `parts.rs` holds of it, which is what `html.rs` draws, as
//! JSON. It is asked for at the page's own address, so everything that may
//! refuse a page refuses this too.
//!
//! The names here are what apps on people's phones read, and those stay as
//! they were installed: one that changes needs a [`VERSION`] of its own.
//! What is off, empty or unsaid is left out.

use jadpo_std::pages::{BESIDE, PageLayout, PageRows, PageTone};
use jadpo_value::Value;
use serde_json::{Map, Value as Json, json};

use super::counts;
use super::done;
use super::forms::{
    ADD, AGREED, ASKED, BACK, CHANGE, GO, NEXT, REMOVE, Reader, SEND, STEP, SWITCH_NO, SWITCH_YES,
};
use super::frame::{Frame, FrameLink};
use super::magic_links::site_path;
use super::pages::{CSRF, KEY, PRESS, locale, tag};
use super::parts::{
    After, Asked, At, Basket, Button, Buttons, Choice, Element, Fact, Find, Form, Held, Image,
    Kind, Line, Link, Page, Part, Picture, Price, Question, Row, Rows, Said, Section, Shot, Table,
    Template,
};
use super::{App, Request, Response, identity, language};
use crate::Executor;

/// What an app asks for in its `Accept`, with the version it reads and the
/// platform it is on.
pub(super) const TYPE: &str = "application/vnd.jadpo.page+json";

/// The one version there is.
const VERSION: &str = "1";

/// What an app that asks for something else is told.
pub(super) const NOT_ACCEPTABLE: (u16, &str, &str) = (
    406,
    "invalid_request",
    "A page is data for an app that accepts `application/vnd.jadpo.page+json; version=1; platform=ios`, or `platform=android`.",
);

/// Where the app that asks is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Platform {
    Ios,
    Android,
}

impl Platform {
    /// As it is written.
    pub(super) fn name(self) -> &'static str {
        match self {
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }
}

/// Whether `request` asks for a page as data, and for whom: `Err` when it
/// asks for a version there isn't, or doesn't say where it is.
pub(super) fn asked(request: &Request) -> Result<Option<Platform>, ()> {
    let accepts = request.headers.iter();
    let mut all = accepts
        .filter(|(name, _)| name.eq_ignore_ascii_case("accept"))
        .flat_map(|(_, value)| value.split(','));
    let own = all.find_map(|one| {
        let (ty, given) = one.split_once(';').unwrap_or((one, ""));
        ty.trim().eq_ignore_ascii_case(TYPE).then_some(given)
    });
    let Some(given) = own else {
        return Ok(None);
    };
    let (mut version, mut platform) = (None, None);
    for (name, value) in given.split(';').filter_map(|one| one.split_once('=')) {
        let value = value.trim().trim_matches('"');
        match name.trim().to_ascii_lowercase().as_str() {
            "version" => version = Some(value),
            "platform" => platform = Some(value),
            _ => {}
        }
    }
    match (version, platform) {
        (Some(VERSION), Some("ios")) => Ok(Some(Platform::Ios)),
        (Some(VERSION), Some("android")) => Ok(Some(Platform::Android)),
        _ => Err(()),
    }
}

/// An object of what of `all` says something.
fn held<const N: usize>(all: [(&str, Json); N]) -> Json {
    let says = |value: &Json| match value {
        Json::Null | Json::Bool(false) => false,
        Json::Array(all) => !all.is_empty(),
        Json::Object(all) => !all.is_empty(),
        Json::String(text) => !text.is_empty(),
        _ => true,
    };
    let all = all.into_iter().filter(|(_, value)| says(value));
    Json::Object(
        all.map(|(name, value)| (name.to_string(), value))
            .collect::<Map<_, _>>(),
    )
}

/// `one` with what `more` says beside it.
fn with(mut one: Json, more: Json) -> Json {
    if let (Json::Object(one), Json::Object(more)) = (&mut one, more) {
        one.extend(more);
    }
    one
}

fn each<T>(all: &[T], one: impl Fn(&T) -> Json) -> Json {
    all.iter().map(one).collect()
}

fn if_any<T>(one: Option<&T>, of: impl Fn(&T) -> Json) -> Json {
    one.map_or(Json::Null, of)
}

/// Something to send, by name.
fn sent(name: &str, value: &str) -> Json {
    json!({ "name": name, "value": value })
}

/// `page`, but for its name and what is around it.
pub(super) fn page(page: &Page<'_>) -> Json {
    let script = &page.script;
    with(
        titled(page),
        held([
            ("about", json!(page.about)),
            ("live", json!(script.live)),
            (
                "after",
                each(&page.after, |(press, after)| {
                    with(json!({ "press": press }), titled(after))
                }),
            ),
        ]),
    )
}

fn titled(page: &Page<'_>) -> Json {
    let all = page.above.iter().chain(&page.inside);
    held([
        ("title", json!(page.title)),
        ("parts", all.filter_map(part).collect()),
    ])
}

/// One part of a page; `None` when there is nothing in it.
fn part(part: &Part<'_>) -> Option<Json> {
    let (kind, held) = match part {
        Part::Alert(says) => ("alert", held([("says", json!(says))])),
        Part::Step { says, at, of } => ("step", json!({ "says": says, "at": at, "of": of })),
        Part::Say(says) => ("say", held([("says", json!(says))])),
        Part::Text(says) => ("text", held([("says", json!(says))])),
        Part::Nothing(says) => ("nothing", held([("says", json!(says))])),
        Part::Found(says) => ("found", held([("says", json!(says))])),
        Part::Price(one) => ("price", price(one)),
        Part::Photos {
            title: _,
            own,
            follows,
            more,
        } => (
            "photos",
            held([
                ("photo", if_any(own.as_ref(), shot)),
                (
                    "follows",
                    if_any(follows.as_ref(), |(answer, chosen)| {
                        held([
                            ("question", json!(answer)),
                            ("photo", if_any(chosen.as_ref(), shot)),
                        ])
                    }),
                ),
                ("more", each(more, shot)),
            ]),
        ),
        Part::Picture(one) => ("picture", picture(one)),
        Part::Beside(one) => (
            "picture",
            with(picture(one), json!({ "beside_title": true })),
        ),
        Part::Map(one) => ("map", map(one)),
        Part::Find(one) => ("find", find(one)),
        Part::Chart(chart) => (
            "chart",
            held([
                ("title", json!(chart.called)),
                ("across", json!(chart.across)),
                ("up", json!(chart.up)),
                (
                    "points",
                    each(&chart.points, |point| {
                        held([
                            ("label", said(&point.label)),
                            ("says", json!(point.said)),
                            ("up", json!(point.up)),
                            ("across", json!(point.at)),
                        ])
                    }),
                ),
            ]),
        ),
        Part::Sorts { label, orders } => (
            "sorts",
            held([
                ("label", json!(label)),
                (
                    "links",
                    each(orders, |order| {
                        held([
                            ("to", json!(order.to)),
                            ("words", json!(order.words)),
                            ("here", json!(order.here)),
                        ])
                    }),
                ),
            ]),
        ),
        Part::Counts(all) => (
            "counts",
            held([(
                "links",
                each(all, |count| {
                    held([
                        ("to", json!(count.to)),
                        ("words", json!(count.words)),
                        ("count", json!(count.many)),
                        ("here", json!(count.here)),
                    ])
                }),
            )]),
        ),
        Part::Rows(one) => ("rows", rows(one)),
        Part::Table(one) => ("table", table(one)),
        Part::Board(cards) => ("board", held([("cards", each(cards, row))])),
        Part::More { to, words } => ("more", json!({ "to": to, "words": words })),
        Part::Own(one) => ("component", element(one)),
        Part::Facts(all) => ("facts", held([("facts", each(all, fact))])),
        Part::Folded {
            layout,
            headed: _,
            parts,
        } => (
            match layout {
                PageLayout::Accordion => "accordion",
                PageLayout::Tabs => "tabs",
                PageLayout::Columns => "columns",
            },
            held([(
                "parts",
                each(parts, |(title, inside)| {
                    held([
                        ("title", json!(title)),
                        ("parts", inside.iter().filter_map(self::part).collect()),
                    ])
                }),
            )]),
        ),
        Part::Section(one) => ("section", section(one)),
        Part::Buttons(one) => ("buttons", buttons(one)),
        Part::Timeline { title, stages } => (
            "timeline",
            held([
                ("title", json!(title)),
                (
                    "stages",
                    each(stages, |been| {
                        held([
                            ("says", json!(been.stage)),
                            ("when", said(&been.when)),
                            ("tone", tone(been.tone)),
                        ])
                    }),
                ),
            ]),
        ),
        Part::LinkButtons(all) => ("link_buttons", held([("links", each(all, link))])),
        Part::Links(all) => ("links", held([("links", each(all, link))])),
        Part::Form(one) => ("form", form(one)),
    };
    let says = held.as_object().is_some_and(|held| !held.is_empty());
    says.then(|| with(json!({ "kind": kind }), held))
}

/// That the app draws a part in its own HTML, by the component's name in
/// lower case.
fn drawn_by(drawn: Option<&Template<'_>>) -> Json {
    if_any(drawn, |own| json!(component(&own.card.class)))
}

/// `errand-piles`, of `component-errand-piles`.
fn component(class: &str) -> &str {
    class.strip_prefix("component-").unwrap_or(class)
}

/// What the app draws in HTML with a script, which only a web view shows.
fn element(own: &Element) -> Json {
    held([
        ("component", json!(component(&own.class))),
        ("web_view", json!(true)),
        ("given", own.given.clone().unwrap_or_default()),
        ("document", json!(own.document)),
    ])
}

fn price(price: &Price<'_>) -> Json {
    held([
        ("now", json!(price.now)),
        ("was", json!(price.was)),
        ("drawn_by", drawn_by(price.drawn.as_ref())),
    ])
}

fn shot(shot: &Shot) -> Json {
    match shot {
        Shot::Photo {
            url,
            shows,
            file,
            person,
        } => held([
            ("url", json!(url)),
            ("shows", json!(shows)),
            ("file", json!(file)),
            ("person", json!(person)),
        ]),
        Shot::Letters(letters) => json!({ "letters": letters, "person": true }),
        Shot::Space => Json::Null,
    }
}

fn picture(picture: &Picture<'_>) -> Json {
    let image = |image: &Image<'_>| json!({ "url": image.path, "width": image.width, "height": image.height });
    held([
        ("shows", json!(picture.shows)),
        ("wide", image(&picture.file)),
        ("narrow", if_any(picture.phone.as_ref(), image)),
    ])
}

fn find(find: &Find) -> Json {
    held([
        ("words", json!(find.words)),
        (
            "sends",
            each(&find.picked, |(name, value)| sent(name, value)),
        ),
        ("asks", each(&find.asks, question)),
        (
            "filters",
            if_any(
                find.filters.as_ref(),
                |(words, used)| json!({ "words": words, "used": used }),
            ),
        ),
        ("wrong", json!(find.wrong)),
    ])
}

/// What is said, and the moment it is when it is one, which the app writes
/// in its reader's own time zone.
fn said(said: &Said) -> Json {
    held([("says", json!(said.text)), ("at", json!(said.at))])
}

fn tone(tone: Option<PageTone>) -> Json {
    json!(tone.map(|tone| match tone {
        PageTone::Waits => "waits",
        PageTone::Goal => "goal",
        PageTone::Stopped => "stopped",
    }))
}

fn rows(rows: &Rows<'_>) -> Json {
    held([
        (
            "laid_out",
            json!(rows.laid_out.map(|laid| match laid {
                PageRows::Grid => "grid",
                PageRows::Row => "row",
                PageRows::Messages(_) => "messages",
            })),
        ),
        ("rows", each(&rows.rows, row)),
        (
            "none",
            json!(rows.none.as_ref().filter(|_| rows.rows.is_empty())),
        ),
    ])
}

fn row(row: &Row<'_>) -> Json {
    with(
        named(row),
        held([
            ("facts", each(&row.facts, fact)),
            ("rows", if_any(row.rows.as_ref(), |(held, _)| rows(held))),
            (
                "more",
                if_any(row.rows.as_ref(), |(_, more)| {
                    json!(more.as_ref().and_then(|more| part(more)))
                }),
            ),
            ("after", after(&row.after, self::row)),
        ]),
    )
}

/// What a row has in a list, on a board and in a table.
fn named(row: &Row<'_>) -> Json {
    held([
        ("title", json!(row.name.title)),
        ("to", json!(row.name.to)),
        ("own", json!(row.own)),
        ("photo", if_any(row.photo.as_ref(), shot)),
        ("say", json!(row.say)),
        ("price", if_any(row.price.as_ref(), price)),
        ("buttons", buttons_of(&row.buttons)),
        ("drawn_by", drawn_by(row.drawn.as_ref())),
    ])
}

/// What each button that shows its result straight away makes of a row,
/// which is gone when nothing is said of it.
fn after(all: &[After<'_>], row: impl Fn(&Row<'_>) -> Json) -> Json {
    each(all, |after| {
        held([
            ("press", json!(after.press)),
            ("row", after.row.as_deref().map_or(Json::Null, &row)),
        ])
    })
}

fn table(table: &Table<'_>) -> Json {
    fn cells(row: &Row<'_>) -> Json {
        let one = |cell: &Option<Held<'_>>| if_any(cell.as_ref(), value);
        with(
            named(row),
            held([
                ("cells", each(&row.cells, one)),
                ("after", after(&row.after, cells)),
            ]),
        )
    }
    held([
        (
            "columns",
            each(&table.columns, |column| {
                let sort = column.sort.as_ref();
                held([
                    ("title", json!(column.name)),
                    ("number", json!(column.number)),
                    ("sorts", json!(sort.map(|(to, _)| to))),
                    (
                        "sorted",
                        json!(sort.and_then(|(_, by)| *by).map(|down| match down {
                            true => "descending",
                            false => "ascending",
                        })),
                    ),
                ])
            }),
        ),
        ("rows", each(&table.rows, cells)),
    ])
}

fn fact(fact: &Fact<'_>) -> Json {
    held([
        ("label", json!(fact.label)),
        ("hint", json!(fact.hint)),
        ("value", value(&fact.held)),
    ])
}

/// What a field holds.
fn value(value: &Held<'_>) -> Json {
    match value {
        Held::Said(one) => said(one),
        Held::Tag {
            said,
            tone: held_as,
            drawn,
        } => held([
            ("tag", json!(said)),
            ("tone", tone(*held_as)),
            ("drawn_by", drawn_by(drawn.as_ref())),
        ]),
        Held::Files(files) => held([(
            "files",
            each(files, |file| {
                held([
                    ("url", json!(file.url)),
                    ("name", json!(file.name)),
                    ("size", json!(format!("{}\u{a0}{}", file.many, file.unit))),
                ])
            }),
        )]),
        Held::Place { elsewhere, words } => {
            held([("words", json!(words)), ("elsewhere", json!(elsewhere))])
        }
    }
}

/// Its places. An app draws them on a map of its own, so neither the service
/// the web's come from nor who made those is in it.
fn map(map: &super::parts::Map) -> Json {
    held([
        ("title", json!(map.called)),
        (
            "places",
            each(&map.places, |place| {
                held([
                    ("title", json!(place.called)),
                    ("latitude", json!(place.latitude)),
                    ("longitude", json!(place.longitude)),
                    ("to", json!(place.to)),
                    ("elsewhere", json!(place.elsewhere)),
                ])
            }),
        ),
    ])
}

fn section(section: &Section<'_>) -> Json {
    held([
        ("title", json!(section.title)),
        ("say", json!(section.say)),
        ("map", if_any(section.map.as_ref(), map)),
        ("rows", if_any(section.rows.as_ref(), rows)),
        ("picture", if_any(section.picture.as_ref(), picture)),
        ("buttons", each(&section.buttons, link)),
        ("links", each(&section.links, link)),
    ])
}

fn link(link: &Link) -> Json {
    held([
        ("to", json!(link.to)),
        ("words", json!(link.words)),
        ("primary", json!(link.primary)),
    ])
}

fn buttons(buttons: &Buttons<'_>) -> Json {
    held([("buttons", buttons_of(buttons))])
}

/// Its buttons, those past the first that a page puts in a menu marked so.
fn buttons_of(buttons: &Buttons<'_>) -> Json {
    let folds = buttons.row.is_some() && buttons.all.len() > BESIDE;
    let each = buttons.all.iter().enumerate();
    each.map(|(at, one)| {
        let asks_there = one.dialog.is_none() && one.fields;
        let menu = buttons.others.as_ref();
        let menu = menu.filter(|_| folds && at > 0 && !asks_there);
        with(button(one), held([("menu", json!(menu))]))
    })
    .collect()
}

fn button(button: &Button<'_>) -> Json {
    let press = format!("{}.{}", button.stage, button.name);
    let asked = button.asked.iter().map(|name| sent(ASKED, name));
    let sends = button.sends.iter().map(|(name, value)| sent(name, value));
    let sends = std::iter::once(sent(PRESS, &press)).chain(sends);
    held([
        ("press", json!(press)),
        ("words", json!(button.label)),
        ("look", json!(button.look.class())),
        ("waits", json!(button.waits)),
        ("asks", each(&button.asks, question)),
        ("goes_on", json!(button.goes_on)),
        ("sends", sends.chain(asked).collect()),
        ("files", json!(button.files)),
        ("keeps_offline", json!(button.keeps)),
        ("leaves", json!(button.leaves)),
        ("at_once", json!(button.at_once)),
        ("opens", json!(button.opens)),
        (
            "dialog",
            if_any(button.dialog.as_ref(), |dialog| {
                held([
                    ("title", json!(dialog.title)),
                    ("say", json!(dialog.say)),
                    ("back", json!(dialog.back)),
                    ("side", json!(dialog.side)),
                    ("open", json!(dialog.open)),
                    ("refused", json!(dialog.refused)),
                ])
            }),
        ),
    ])
}

/// A form's own button.
fn goes(words: &str, go: &str, to: &str) -> Json {
    held([
        ("words", json!(words)),
        ("sends", json!([sent(GO, &format!("{go}{to}"))])),
    ])
}

fn form(form: &Form<'_>) -> Json {
    let mut sends = vec![sent(STEP, form.step)];
    sends.extend(form.sends.iter().map(|(name, value)| sent(name, value)));
    let (go, inside) = match &form.at {
        At::Step { asks, first: _ } => (NEXT, held([("asks", each(asks, question))])),
        At::Check {
            above,
            change,
            answers,
            agreed,
        } => {
            let named = |one: &str| format!("{AGREED}{one}");
            sends.extend(agreed.iter().map(|one| sent(&named(&one.name), &one.sent)));
            let checked = held([
                ("above", if_any(above.as_ref(), rows)),
                (
                    "answers",
                    each(answers, |(name, label, says)| {
                        held([
                            ("label", json!(label)),
                            ("says", json!(says)),
                            ("change", goes(change, CHANGE, name)),
                        ])
                    }),
                ),
                (
                    "agreed",
                    each(
                        agreed,
                        |one| json!({ "label": one.label, "says": one.says }),
                    ),
                ),
            ]);
            (SEND, checked)
        }
    };
    let back = form.back.as_ref().map(|back| goes(back, BACK, ""));
    with(
        inside,
        held([
            ("sends", Json::Array(sends)),
            ("files", json!(form.files)),
            ("on", goes(&form.on, go, "")),
            ("back", json!(back)),
        ]),
    )
}

fn question(question: &Question) -> Json {
    let name = &question.name;
    with(
        held([
            ("name", json!(name)),
            ("label", json!(question.label)),
            ("hint", json!(question.hint)),
            ("wrong", json!(question.wrong)),
            (
                "range",
                json!(match (question.low, question.high) {
                    (true, _) => Some("low"),
                    (_, true) => Some("high"),
                    _ => None,
                }),
            ),
            ("component", if_any(question.element.as_ref(), element)),
        ]),
        answered(name, &question.asks),
    )
}

fn ends((low, high): &(i64, i64)) -> Json {
    json!([low, high])
}

/// How a question is answered.
fn answered(name: &str, asks: &Asked) -> Json {
    let (kind, held) = match asks {
        Asked::Line { kind, value } => (
            match kind {
                Kind::Text => "text",
                Kind::Email => "email",
                Kind::Url => "url",
                Kind::Date => "date",
                Kind::Time => "time",
                Kind::Moment => "moment",
                Kind::Whole => "whole_number",
                Kind::Decimal => "decimal",
            },
            held([("value", json!(value))]),
        ),
        Asked::Lines { value, room } => (
            "lines",
            held([
                ("value", json!(value)),
                ("most", json!(room.as_ref().map(|room| room.most))),
                ("limit", json!(room.as_ref().map(|room| &room.limit))),
                ("left", json!(room.as_ref().map(|room| &room.left))),
            ]),
        ),
        Asked::Slider {
            ends: held_in,
            said,
            value,
        } => (
            "slider",
            held([
                ("ends", ends(held_in)),
                ("says", json!([said.0, said.1])),
                ("value", json!(value)),
            ]),
        ),
        Asked::Stars(stars) => (
            "stars",
            held([(
                "choices",
                each(stars, |(star, words, picked)| {
                    held([
                        ("sends", json!([sent(name, &star.to_string())])),
                        ("words", json!(words)),
                        ("picked", json!(picked)),
                    ])
                }),
            )]),
        ),
        Asked::Code {
            most,
            digits,
            value,
        } => (
            "code",
            held([
                ("value", json!(value)),
                ("most", json!(most)),
                ("digits", json!(digits)),
            ]),
        ),
        Asked::Switch(on) => (
            "switch",
            held([
                ("on", json!(on)),
                (
                    "choices",
                    json!([
                        { "sends": [sent(name, SWITCH_YES)], "picked": on },
                        { "sends": [sent(name, SWITCH_NO)], "picked": !on },
                    ]),
                ),
            ]),
        ),
        Asked::Stepper {
            ends: held_in,
            value,
        } => (
            "stepper",
            held([("ends", ends(held_in)), ("value", json!(value))]),
        ),
        Asked::Dates(days) => (
            "dates",
            held([(
                "days",
                each(days, |(end, label, day)| {
                    held([
                        ("name", json!(format!("{name}.{end}"))),
                        ("label", json!(label)),
                        ("value", json!(day)),
                    ])
                }),
            )]),
        ),
        Asked::Nothing(none) => ("none", held([("none", json!(none))])),
        Asked::List {
            choose,
            no_match,
            choices,
        } => (
            "list",
            held([
                ("choose", json!(choose)),
                ("no_match", json!(no_match)),
                (
                    "choices",
                    each(choices, |one| choice(one, name, &one.value)),
                ),
            ]),
        ),
        Asked::One { brief, choices } => (
            "one",
            held([
                ("brief", json!(brief)),
                (
                    "choices",
                    each(choices, |one| choice(one, name, &one.value)),
                ),
            ]),
        ),
        Asked::Several { search, choices } => (
            "several",
            held([(
                "choices",
                each(choices, |one| match search {
                    true => choice(one, name, &one.value),
                    false => choice(one, &format!("{name}.{}", one.value), "1"),
                }),
            )]),
        ),
        Asked::Basket(one) => ("basket", basket(one)),
        Asked::File {
            takes,
            accept,
            most,
            over,
            held: waits,
        } => (
            "file",
            held([
                ("takes", json!(takes)),
                ("accept", json!(accept)),
                ("most", json!(most)),
                ("over", json!(over)),
                (
                    "waiting",
                    if_any(waits.as_ref(), |waits| {
                        held([
                            ("name", json!(waits.name)),
                            ("sends", json!([sent(name, &waits.sealed)])),
                            ("remove", goes(&waits.remove, REMOVE, name)),
                        ])
                    }),
                ),
            ]),
        ),
    };
    with(json!({ "kind": kind }), held)
}

fn choice(choice: &Choice, name: &str, value: &str) -> Json {
    held([
        ("sends", json!([sent(name, value)])),
        ("words", json!(choice.name)),
        ("price", json!(choice.price)),
        ("left", json!(choice.left)),
        ("gone", json!(choice.gone)),
        ("photo", if_any(choice.photo.as_ref(), shot)),
        ("picked", json!(choice.picked)),
    ])
}

fn basket(basket: &Basket) -> Json {
    let line = |line: &Line| {
        let words = held([
            ("title", json!(line.name)),
            ("photo", if_any(line.photo.as_ref(), shot)),
            ("price", json!(line.price)),
            ("left", json!(line.left.as_ref().map(|(left, _)| left))),
            ("short", json!(line.left.as_ref().map(|(_, short)| short))),
        ]);
        let press = |go: &str| if_any(line.press.as_ref(), |words| goes(words, go, &line.held));
        let more = match &line.count {
            Some((count, label)) => held([
                (
                    "count",
                    json!({ "name": line.held, "label": label, "value": count }),
                ),
                ("remove", press(REMOVE)),
            ]),
            None => held([("add", press(ADD))]),
        };
        with(words, more)
    };
    let holds = |inside: bool| {
        let lines = basket.lines.iter();
        let lines = lines.filter(|line| line.count.is_some() == inside);
        lines.map(line).collect::<Vec<Json>>()
    };
    let inside = holds(true);
    held([
        ("none", json!(inside.is_empty().then_some(&basket.none))),
        ("lines", json!(inside)),
        ("to_add", json!(holds(false))),
        (
            "total",
            if_any(
                basket.total.as_ref(),
                |(says, label)| json!({ "label": label, "says": says }),
            ),
        ),
    ])
}

/// What is around a page, but for what only a browser needs.
fn site(frame: &Frame<'_>, now: &counts::Around) -> Json {
    let link = |link: &FrameLink<'_>| {
        let press = link.press.map(|press| {
            let own = [(KEY, &now.key), (CSRF, &now.csrf)];
            let own = own.iter().filter_map(|(name, value)| {
                let value = value.as_ref()?;
                Some(sent(name, value))
            });
            let sends = std::iter::once(sent(PRESS, press)).chain(own);
            held([("to", json!(counts::PRESSED)), ("sends", sends.collect())])
        });
        held([
            // A button leads on by itself once it is pressed.
            ("to", json!(press.is_none().then_some(link.to))),
            ("words", json!(link.words)),
            ("here", json!(link.here)),
            ("counts", json!(link.counts)),
            ("press", json!(press)),
        ])
    };
    held([
        ("name", json!(frame.name)),
        ("home", json!(frame.home.then_some("/"))),
        ("notice", json!(frame.notice)),
        ("notices", each(&frame.notices, link)),
        (
            "search",
            if_any(
                frame.search.as_ref(),
                |search| json!({ "to": search.to, "name": search.answer, "words": search.words }),
            ),
        ),
        ("header", each(&frame.header, link)),
        ("sidebar", each(&frame.sidebar, link)),
        (
            "footer",
            each(&frame.groups, |(title, links)| {
                held([("title", json!(title)), ("links", each(links, link))])
            }),
        ),
        ("footer_links", each(&frame.footer, link)),
        (
            "languages",
            if_any(frame.languages.as_ref(), |languages| {
                let back = sent(language::BACK, &now.here);
                held([
                    ("title", json!(languages.called)),
                    ("to", json!(language::PICKED)),
                    (
                        "choices",
                        each(&languages.all, |(tag, words, picked)| {
                            held([
                                ("sends", json!([back, sent(language::TO, tag)])),
                                ("words", json!(words)),
                                ("picked", json!(picked)),
                            ])
                        }),
                    ),
                ])
            }),
        ),
        (
            "above",
            if_any(frame.above.as_ref(), |(_, all)| {
                each(all, |one| json!({ "to": one.to, "words": one.words }))
            }),
        ),
    ])
}

/// `response` with `page` as its body, which is the page `name` of the app
/// that `frame` is around. The headers its route set are kept but for those
/// about its body.
pub(super) fn finish(
    mut response: Response,
    (name, page): (&str, Json),
    frame: Option<&Frame<'_>>,
    now: &counts::Around,
    (locale, sign_in): (u32, Option<String>),
) -> Response {
    let rtl = matches!(
        jadpo_value::locale::direction(locale),
        Value::Variant(direction) if direction.ordinal == 1
    );
    let whole = with(
        held([
            ("version", json!(1)),
            ("page", json!(name)),
            ("language", json!(tag(locale))),
            ("right_to_left", json!(rtl)),
            ("done", json!(now.done)),
            ("sign_in", json!(sign_in)),
        ]),
        with(
            page,
            held([("site", if_any(frame, |frame| site(frame, now)))]),
        ),
    );
    answer(&mut response, &whole);
    response
}

/// What a page answers in place of its route's 401: where to sign in.
pub(super) fn sign_in(refused: &Response, to: &str) -> Response {
    let mut response = refused.clone();
    answer(&mut response, &json!({ "version": 1, "sign_in": to }));
    response
}

/// A question on the way in, what is sent beside its answer, and what the
/// button that sends it says.
type EmailForm<'a> = (&'a Question, &'a [(&'a str, &'a str)], &'a str);

/// One step of signing in: what it `says`, and the question it asks. `again`
/// is what starts afresh.
pub(super) fn signing_in(
    title: &str,
    with: &[([(&str, &str); 2], &str)],
    says: Option<&str>,
    asks: Option<EmailForm<'_>>,
    again: Option<(&[(&str, &str)], &str)>,
) -> Json {
    let form = |asks: &[&Question], sends: &[(&str, &str)], on: &str| {
        held([
            ("kind", json!("form")),
            ("asks", asks.iter().map(|one| question(one)).collect()),
            ("sends", each(sends, |(name, value)| sent(name, value))),
            ("on", json!({ "words": on })),
        ])
    };
    let with = (!with.is_empty()).then(|| {
        let button = |(sends, words): &([(&str, &str); 2], &str)| {
            let needs = sends[0].1 == super::sign_in_page::PASSKEY;
            held([
                ("press", json!("with")),
                ("words", json!(words)),
                ("look", json!("secondary")),
                ("sends", each(sends, |(name, value)| sent(name, value))),
                // What an app that can't ask for one leaves out.
                ("needs", json!(needs.then_some("passkey"))),
            ])
        };
        json!({ "kind": "buttons", "buttons": each(with, button) })
    });
    let says = says.map(|says| json!({ "kind": "say", "says": says }));
    let asks = asks.map(|(asks, sends, on)| form(&[asks], sends, on));
    let again = again.map(|(sends, on)| form(&[], sends, on));
    let parts = with.into_iter().chain(says).chain(asks);
    json!({ "title": title, "parts": parts.chain(again).collect::<Json>() })
}

/// Someone signed in: the token the app sends from now on, and where they
/// were going.
pub(super) fn signed_in(mut answered: Response, token: &str, to: &str) -> Response {
    answered.status = 200;
    let body = json!({ "version": 1, "token": token, "goes_to": to });
    answer(&mut answered, &body);
    answered
}

/// Tells an app to open the provider's page at `address`, and what to send to
/// `to` once the browser has brought it back.
pub(super) fn signing_in_with(
    mut answered: Response,
    address: &str,
    to: &str,
    sends: &[(&str, &str)],
) -> Response {
    let body = json!({
        "version": 1,
        "leaves_for": address,
        "comes_back": { "to": to, "sends": each(sends, |(name, value)| sent(name, value)) },
    });
    answered.status = 200;
    answer(&mut answered, &body);
    answered
}

/// Tells an app to ask the phone for a passkey, as `asks` says, and what to
/// send to `to` with the one that someone chooses.
pub(super) fn signing_in_by_passkey(
    mut answered: Response,
    asks: &Json,
    to: &str,
    sends: &[(&str, &str)],
) -> Response {
    let body = json!({
        "version": 1,
        "asks_passkey": asks,
        "comes_back": { "to": to, "sends": each(sends, |(name, value)| sent(name, value)) },
    });
    answered.status = 200;
    answer(&mut answered, &body);
    answered
}

/// `response` for whoever sent `request`. A browser follows a redirect; an
/// app is told where to go, since what follows one for it may leave its token
/// behind, or open another site where its reader can't see which.
pub(super) fn onward(
    app: &App<'_>,
    executor: &dyn Executor,
    request: &Request,
    mut response: Response,
) -> Response {
    if !asked(request).is_ok_and(|asks| asks.is_some()) {
        return response;
    }
    let ended = identity::without_session(app.table.identity.as_ref(), &mut response.headers);
    if response.status != 303 {
        return response;
    }
    let at = |(name, _): &(String, String)| name.eq_ignore_ascii_case("location");
    let Some(at) = response.headers.iter().position(at) else {
        return response;
    };
    let (_, to) = response.headers.remove(at);
    let locales = executor.plan().locales;
    let locale = locale(locales, request);
    let reader = locales.map(|plan| Reader { app, locale, plan });
    let done = done::now(reader, &mut response);
    let here = site_path(&to);
    let body = held([
        ("version", json!(1)),
        ("done", json!(done)),
        ("signed_out", json!(ended)),
        (if here { "goes_to" } else { "leaves_for" }, json!(to)),
    ]);
    response.status = 200;
    answer(&mut response, &body);
    response
}

/// Puts `body` in `response`. It may show one person's record, and the same
/// address answers a browser with HTML, so nothing keeps it.
fn answer(response: &mut Response, body: &Json) {
    const OWN: [&str; 5] = [
        "content-type",
        "content-length",
        "cache-control",
        "vary",
        "x-content-type-options",
    ];
    let own = |name: &str| OWN.iter().any(|own| name.eq_ignore_ascii_case(own));
    response.headers.retain(|(name, _)| !own(name));
    response.headers.extend(
        [
            ("content-type", TYPE),
            ("cache-control", "no-store"),
            ("vary", "accept, accept-language"),
            ("x-content-type-options", "nosniff"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    response.body = body.to_string().into_bytes();
}
