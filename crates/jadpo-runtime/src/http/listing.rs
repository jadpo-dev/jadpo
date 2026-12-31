//! What a general page draws besides its words (area 22, "General pages";
//! chunk PG7): what it is searched by, the rows of its list, and the pages
//! it leads to. Everything someone searched by is in the page's address, so
//! it can be shared, kept and gone back to, and all of it is links and a
//! form, which need no script.

use std::cmp::Ordering;

use jadpo_std::email::escape_html;
use jadpo_std::http::{Codec, CodecId};
use jadpo_std::pages::{
    Asks, FOLDED, PageCard, PageFact, PageField, PageFind, PageFound, PageLink, PageList,
    PageOpens, PagePlan, PageRows, PageSegment, PageSort, PageTone, PageWords,
};
use jadpo_std::translation::TranslationEntry;
use jadpo_value::json::Path;
use jadpo_value::{Decimal, Record, Value, order as value_order};

use super::cards::{Cards, Pieces};
use super::forms::{self, Answers, In, Listed, Reader, Wrong};
use super::pages::{EACH, Row, Shown, after, called, field, row_buttons};
use super::{App, Request, Response, percent_encode};
use super::{map, photo, price, table};
use crate::{Ctx, Executor};

/// What `request`'s address says `page` is searched by, and where in the
/// list it starts. Anything else there, such as what a mail program adds to
/// a link, is nobody's mistake to be told of.
pub(super) struct Searched {
    pub answers: Answers,
    /// The value of what a board counts by whose cards alone are shown.
    pub only: Option<String>,
    /// The order its list or its cards are in, by name.
    pub sort: Option<String>,
    after: Option<(String, String)>,
}

impl Searched {
    pub fn of(page: &PagePlan, request: &Request) -> Searched {
        let sent = super::pages::pairs(request.query.as_deref().unwrap_or_default());
        let fields = page.find.iter().flat_map(|find| &find.fields);
        let more = page.list.as_ref().and_then(|list| list.more.as_ref());
        let more = more.or_else(|| page.board.as_ref()?.more.as_ref());
        let more = more.or_else(|| page.component.as_ref()?.more.as_ref());
        let of = |name: &str| {
            let held = sent.iter().find(|(held, _)| held == name)?;
            Some(held.1.clone())
        };
        let board = page.board.as_ref();
        // Several answers are each sent under the field's own name.
        let several = page.find.iter().flat_map(|find| &find.fields);
        let many = |name: &str| {
            several
                .clone()
                .any(|asked| asked.name == name && forms::several(asked))
        };
        let answered: Vec<(String, String)> = sent
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(name, value)| match many(name) {
                true => (format!("{name}.{value}"), "1".to_string()),
                false => (name.clone(), value.clone()),
            })
            .collect();
        Searched {
            only: of(ONLY).filter(|only| {
                let count = board.and_then(|board| board.count.as_ref());
                count.is_some_and(|count| count.values.contains(only))
            }),
            sort: of(SORT).filter(|sort| {
                let orders = page.sort.as_ref();
                orders.is_some_and(|(_, orders)| orders.iter().any(|held| held.name == *sort))
            }),
            after: more.and_then(|(name, _)| {
                sent.iter()
                    .find(|(held, value)| held == name && !value.is_empty())
                    .cloned()
            }),
            answers: Answers::of(&answered, fields),
        }
    }

    /// The query its route is asked with: only what was answered.
    pub fn query(&self, page: &PagePlan) -> Option<String> {
        let mut out = self.kept(page);
        if let Some((name, value)) = &self.after {
            out.push(pair(name, value));
        }
        (!out.is_empty()).then(|| out.join("&"))
    }

    /// The query what counts them is asked with, which is the same wherever
    /// in the list someone is.
    pub fn counted(&self, page: &PagePlan) -> Option<String> {
        let out = self.kept(page);
        (!out.is_empty()).then(|| out.join("&"))
    }

    fn kept(&self, page: &PagePlan) -> Vec<String> {
        self.given(page)
            .map(|(asked, answer)| match (&asked.asks, answer) {
                // As the route reads a yes or no.
                (Asks::Flag, "yes") => pair(&asked.name, "true"),
                (Asks::Flag, "no") => pair(&asked.name, "false"),
                (_, answer) => pair(&asked.name, answer),
            })
            .collect()
    }

    /// Each answer there is, one for each of several.
    fn given<'a>(&'a self, page: &'a PagePlan) -> impl Iterator<Item = (&'a PageField, &'a str)> {
        let fields = page.find.iter().flat_map(|find| &find.fields);
        fields.flat_map(|asked| {
            let several = self.answers.picked(&asked.name).map(|(value, _)| value);
            let one = std::iter::once(self.answers.get(&asked.name));
            let one = one.filter(|answer| !answer.is_empty());
            one.chain(several).map(move |answer| (asked, answer))
        })
    }

    /// What follows the page's path to open it as it is.
    pub fn address(&self, page: &PagePlan) -> String {
        let mut out = self.said(page);
        out.extend(self.after.iter().map(|(name, value)| pair(name, value)));
        match out.is_empty() {
            true => String::new(),
            false => format!("?{}", out.join("&")),
        }
    }

    /// The address of the rows after those shown, `next` their cursor.
    fn on(&self, page: &PagePlan, name: &str, next: &str) -> String {
        let mut out = self.said(page);
        out.push(pair(name, next));
        format!("?{}", out.join("&"))
    }

    /// The address of the same page with a board's cards at `only`, in the
    /// order `sort`.
    pub fn board(&self, page: &PagePlan, only: Option<&str>, sort: Option<&str>) -> String {
        let other = Searched {
            answers: self.answers.clone(),
            only: only.map(ToString::to_string),
            sort: sort.map(ToString::to_string),
            after: None,
        };
        // An empty one would be read as the page's own address, query and
        // all.
        format!("?{}", other.said(page).join("&"))
    }

    /// What was picked besides, by the name its address has it under.
    fn picked(&self) -> impl Iterator<Item = (&'static str, &String)> {
        let only = self.only.iter().map(|only| (ONLY, only));
        only.chain(self.sort.iter().map(|sort| (SORT, sort)))
    }

    /// What was answered, as the page's own form sends it.
    fn said(&self, page: &PagePlan) -> Vec<String> {
        self.given(page)
            .map(|(asked, answer)| pair(&asked.name, answer))
            .chain(self.picked().map(|(name, value)| pair(name, value)))
            .collect()
    }
}

/// What `counts` answers when it is searched with `query`.
pub(super) async fn counted(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    (page, counts): (&PagePlan, &PageFound),
    query: Option<String>,
) -> Response {
    let found = forms::call(app, &page.segments, counts.route, request, &[]);
    let Some((mut call, found)) = found else {
        return super::runtime_failure(super::INTERNAL_FAULT, request_id, None);
    };
    call.query = query;
    crate::boxed(|| super::limited_request(app, executor, ctx, &call, request_id, found)).await
}

/// What it answered, read; `None` when it didn't count them.
pub(super) fn count(app: &App<'_>, counts: &PageFound, answered: &Response) -> Option<Value> {
    if answered.status != 200 {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&answered.body).ok()?;
    let mut wrong = Vec::new();
    app.codecs
        .read(counts.output, &json, &Path::default(), &mut wrong)
}

/// What a page's address holds of its own. No field an app declares starts
/// with `_`.
const ONLY: &str = "_only";
const SORT: &str = "_sort";

fn pair(name: &str, value: &str) -> String {
    format!("{name}={}", percent_encode(value))
}

/// The form a page is searched with.
pub(super) fn find(
    reader: Reader<'_>,
    find: &PageFind,
    searched: &Searched,
    wrong: &[Wrong],
    listed: &Listed,
) -> Option<String> {
    let answers = &searched.answers;
    let words = escape_html(&reader.says(&find.find)?);
    let mut out = "<form method=\"get\" class=\"find\">".to_string();
    for (name, value) in searched.picked() {
        out.push_str(&forms::hidden(name, value));
    }
    for asked in &find.fields {
        let any = find.any.iter().find(|(name, _)| *name == asked.name);
        let any = match any {
            Some((_, words)) => Some(reader.says(words)?),
            None => None,
        };
        out.push_str(&reader.picked("find-", asked, answers, wrong, listed, In::Search { any })?);
    }
    out.push_str(&format!(
        "<button type=\"submit\" class=\"secondary\">{words}</button></form>"
    ));
    if find.fields.len() < FOLDED {
        return Some(out);
    }
    let filters = escape_html(&reader.own("page_filters", &[])?);
    // On a narrow screen they would push what is listed out of sight, so
    // they fold away there, unless one of them needs putting right.
    let used = match answers.given(&find.fields) {
        0 => String::new(),
        used => format!(" <span>({used})</span>"),
    };
    let open = if wrong.is_empty() { "" } else { " open" };
    Some(format!(
        "<details class=\"filters\"{open}><summary>{filters}{used}</summary>{out}</details>"
    ))
}

/// `answered`, the list `page` loads, in the order that was picked;
/// `None` for a page with none to pick.
pub(super) fn ordered(
    app: &App<'_>,
    page: &PagePlan,
    searched: &Searched,
    answered: &[u8],
) -> Option<Vec<u8>> {
    let by = order(page, searched)?;
    let output = app.table.routes.get(page.load? as usize)?.output?;
    let Codec::List { item, .. } = app.codecs.codecs.get(output.0 as usize)? else {
        return None;
    };
    let sent: Vec<serde_json::Value> = serde_json::from_slice(answered).ok()?;
    let mut every = sent
        .into_iter()
        .map(|sent| Some((read(app, *item, &sent)?, sent)))
        .collect::<Option<Vec<_>>>()?;
    // Those alike stay as the route returned them.
    every.sort_by(|(a, _), (b, _)| in_order(field(a, &by.field), field(b, &by.field), by.desc));
    let sent: Vec<serde_json::Value> = every.into_iter().map(|(_, sent)| sent).collect();
    serde_json::to_vec(&sent).ok()
}

/// The order `page` is in: the one that was picked, or its first.
fn order<'p>(page: &'p PagePlan, searched: &Searched) -> Option<&'p PageSort> {
    let (_, orders) = page.sort.as_ref()?;
    let picked = searched.sort.as_deref();
    let found = orders
        .iter()
        .find(|held| Some(held.name.as_str()) == picked);
    found.or(orders.first())
}

/// `a` before `b`, with one that has no value last either way.
fn in_order(a: Option<&Value>, b: Option<&Value>, desc: bool) -> Ordering {
    let none = |value: Option<&Value>| matches!(value, None | Some(Value::None));
    match (a, b) {
        _ if none(a) || none(b) => none(a).cmp(&none(b)),
        (Some(a), Some(b)) if desc => value_order::compare(b, a),
        (Some(a), Some(b)) => value_order::compare(a, b),
        _ => Ordering::Equal,
    }
}

/// The orders a page's list or cards can be put in, each a link.
pub(super) fn sorts(reader: Reader<'_>, shown: &Shown<'_>) -> Option<String> {
    let page = shown.page;
    let Some((label, orders)) = &page.sort else {
        return Some(String::new());
    };
    let searched = shown.searched;
    let by = order(page, searched)?;
    let headed = |field: &str| {
        let list = page.list.as_ref().filter(|list| table::is_one(list));
        list.is_some_and(|list| list.facts.iter().any(|fact| fact.field == field))
    };
    let mut out = format!(
        "<p class=\"sorts\"><span>{}</span>",
        escape_html(&reader.says(label)?)
    );
    for held in orders {
        let to = searched.board(page, searched.only.as_deref(), Some(&held.name));
        out.push_str(&format!(
            " <a{} href=\"{}\"{}>{}</a>",
            // A table's own heading sorts by it, where there is room for one.
            if headed(&held.field) {
                " data-headed"
            } else {
                ""
            },
            escape_html(&to),
            current(held.name == by.name),
            escape_html(&reader.says(&held.words)?)
        ));
    }
    out.push_str("</p>");
    Some(out)
}

/// Whether the page is in the order of `named`, as its heading says it, and
/// what its heading leads to: the first order by it, or the other way round
/// when the page has both. `None` when no order is by it.
pub(super) fn heading(shown: &Shown<'_>, named: &str) -> Option<(&'static str, String)> {
    let (page, searched) = (shown.page, shown.searched);
    let (_, orders) = page.sort.as_ref()?;
    let by = order(page, searched).filter(|by| by.field == named);
    let mut ways = orders.iter().filter(|held| held.field == named);
    let to = match by {
        Some(by) => ways.find(|held| held.desc != by.desc).unwrap_or(by),
        None => ways.next()?,
    };
    let sorted = match by {
        None => "",
        Some(by) if by.desc => " aria-sort=\"descending\"",
        Some(_) => " aria-sort=\"ascending\"",
    };
    let to = searched.board(page, searched.only.as_deref(), Some(&to.name));
    Some((sorted, to))
}

/// Says that a link leads to what is shown already.
pub(super) fn current(is: bool) -> &'static str {
    match is {
        true => " aria-current=\"true\"",
        false => "",
    }
}

/// `words`, said where a list would be.
pub(super) fn none(reader: Reader<'_>, words: &TranslationEntry) -> Option<String> {
    let words = escape_html(&reader.says(words)?);
    Some(format!("<p class=\"none\">{words}</p>"))
}

/// The items of what a route that returns a list, or a page of one,
/// `answered`.
pub(super) fn items(answered: &serde_json::Value) -> Option<&Vec<serde_json::Value>> {
    answered.get("items").unwrap_or(answered).as_array()
}

/// A list's rows, each opening its own page, and the way to the rest;
/// `card` is the board's card that holds them.
pub(super) fn rows(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    list: &PageList,
    answered: &serde_json::Value,
    card: Option<Row<'_>>,
) -> Option<String> {
    let around = Pressed {
        reader,
        shown,
        list,
        card,
    };
    let mut out = match card {
        None if table::is_one(list) => table::drawn(reader, shown, list, answered)?,
        _ => laid(
            reader,
            list,
            answered,
            (card, shown.user, Some(shown.cards)),
            &around,
        )?,
    };
    out.push_str(&more(reader, shown, list.more.as_ref(), answered)?);
    Some(out)
}

/// What a list's row has besides what it shows.
pub(super) trait Around {
    /// Its buttons.
    fn buttons(&self, row: Row<'_>) -> Option<String>;
    /// What those that show their result straight away will make of it.
    fn after(&self, row: Row<'_>) -> Option<String>;
}

/// A row with no buttons.
pub(super) struct Alone;

impl Around for Alone {
    fn buttons(&self, _: Row<'_>) -> Option<String> {
        Some(String::new())
    }

    fn after(&self, _: Row<'_>) -> Option<String> {
        Some(String::new())
    }
}

/// The rows of a page whose list has buttons.
struct Pressed<'a> {
    reader: Reader<'a>,
    shown: &'a Shown<'a>,
    list: &'a PageList,
    card: Option<Row<'a>>,
}

impl Around for Pressed<'_> {
    fn buttons(&self, row: Row<'_>) -> Option<String> {
        row_buttons(self.reader, self.shown, &self.list.buttons, row, self.card)
    }

    fn after(&self, row: Row<'_>) -> Option<String> {
        let holds = self.card.unwrap_or(row);
        let buttons = &self.list.buttons;
        after(self.shown, buttons, EACH, row, holds, &|shown, sent| {
            let around = Pressed { shown, ..*self };
            let drawn = (shown.user, Some(shown.cards));
            laid_row(self.reader, self.list, (row.at, sent), drawn, &around)
        })
    }
}

/// What `answered` holds for `list`.
pub(super) fn held<'a>(
    list: &PageList,
    answered: &'a serde_json::Value,
) -> Option<&'a Vec<serde_json::Value>> {
    match &list.field {
        Some(field) => answered.get(field)?.as_array(),
        None => items(answered),
    }
}

/// The rows of `list`, each with what `around` gives it, or what is said
/// when there are none. `user` is its reader's own `id`, by which their own
/// messages are told from the rest, and `cards` those the app draws itself.
pub(super) fn laid(
    reader: Reader<'_>,
    list: &PageList,
    answered: &serde_json::Value,
    (card, user, cards): (Option<Row<'_>>, Option<&Value>, Option<&Cards>),
    around: &dyn Around,
) -> Option<String> {
    let rows = held(list, answered)?;
    let mut out = String::new();
    if let (true, Some(words)) = (rows.is_empty(), &list.none) {
        out.push_str(&none(reader, words)?);
    } else if !rows.is_empty() {
        out.push_str(match &list.laid_out {
            None => "<ul class=\"rows\">",
            Some(PageRows::Grid) => "<ul class=\"rows grid\">",
            Some(PageRows::Row) => "<div class=\"across\"><ul class=\"rows\">",
            Some(PageRows::Messages(_)) => "<ul class=\"rows messages\">",
        });
        for (at, sent) in rows.iter().enumerate() {
            let at = match card {
                Some(card) => format!("{}-{at}", card.at),
                None => at.to_string(),
            };
            out.push_str(&laid_row(reader, list, (&at, sent), (user, cards), around)?);
        }
        out.push_str("</ul>");
        if matches!(list.laid_out, Some(PageRows::Row)) {
            // The page's script shows them, and only when there is more to see.
            let arrow = |to: &str, key: &str| {
                let called = escape_html(&reader.own(key, &[])?);
                Some(format!(
                    "<button type=\"button\" value=\"{to}\" aria-label=\"{called}\"></button>"
                ))
            };
            let (back, on) = (arrow("-1", "page_row_back")?, arrow("1", "page_row_on")?);
            out.push_str(&format!(
                "<div class=\"arrows\" hidden>{back}{on}</div></div>"
            ));
        }
    }
    Some(out)
}

/// One row of `list`, at `at`.
fn laid_row(
    reader: Reader<'_>,
    list: &PageList,
    (at, sent): (&str, &serde_json::Value),
    (user, cards): (Option<&Value>, Option<&Cards>),
    around: &dyn Around,
) -> Option<String> {
    let item = item(reader, list.item, sent)?;
    let row = Row {
        at,
        item: &item,
        sent,
    };
    let own = match &list.laid_out {
        Some(PageRows::Messages(by)) => user.is_some() && user == field(&item, by),
        _ => false,
    };
    let pieces = [
        (
            "photo",
            match &list.photo {
                Some(photo) => photo::drawn(reader, photo, &item, true)?,
                None => String::new(),
            },
        ),
        (
            "name",
            name(
                reader,
                &list.each,
                list.opens.as_ref(),
                row,
                ("span", !list.buttons.is_empty()),
            )?,
        ),
        ("say", say(reader, &list.each, &item)?),
        (
            "price",
            match &list.price {
                Some(price) => price::drawn(reader, price, &item, cards)?,
                None => String::new(),
            },
        ),
        ("facts", facts(reader, &list.facts, &item, cards)?),
        ("buttons", around.buttons(row)?),
    ];
    let drawn = list.card.as_ref().zip(cards);
    Some(one(drawn, sent, own, &pieces, &around.after(row)?))
}

/// One card: as the app draws it when it does, with `pieces` where its
/// template puts them, or `pieces` in their own order; `after` is what its
/// buttons will make of it.
pub(super) fn one(
    drawn: Option<(&PageCard, &Cards)>,
    sent: &serde_json::Value,
    own: bool,
    pieces: &Pieces<'_>,
    after: &str,
) -> String {
    let html = drawn.and_then(|(card, cards)| {
        let html = cards.drawn(card, sent, pieces)?;
        Some((card.class.as_str(), html))
    });
    let (class, html) = match html {
        Some((class, html)) if own => (format!("own {class}"), html),
        Some((class, html)) => (class.to_string(), html),
        None => (
            if own { "own" } else { "" }.to_string(),
            pieces.iter().map(|(_, piece)| piece.as_str()).collect(),
        ),
    };
    match class.is_empty() {
        true => format!("<li>{html}{after}</li>"),
        false => format!("<li class=\"{class}\">{html}{after}</li>"),
    }
}

/// One row, read as its route wrote it.
pub(super) fn item(reader: Reader<'_>, codec: CodecId, sent: &serde_json::Value) -> Option<Value> {
    read(reader.app, codec, sent)
}

fn read(app: &App<'_>, codec: CodecId, sent: &serde_json::Value) -> Option<Value> {
    app.codecs
        .read(codec, sent, &Path::default(), &mut Vec::new())
}

/// What `row` is called, a link when it opens a page and in `element` when
/// it doesn't. It has an `id` when its buttons need one, so a screen reader
/// can say which row each is for.
pub(super) fn name(
    reader: Reader<'_>,
    each: &PageWords,
    opens: Option<&PageOpens>,
    row: Row<'_>,
    (element, id): (&str, bool),
) -> Option<String> {
    let title = escape_html(&reader.said(&each.title, row.item)?);
    let id = match id {
        true => format!(" id=\"row-{}\"", row.at),
        false => String::new(),
    };
    Some(match opens {
        Some(opens) if names_all(opens, row.sent) => {
            let to = escape_html(&leads_to(opens, row.sent)?);
            let link = |id: &str| format!("<a href=\"{to}\"{id}>{title}</a>");
            match element {
                "span" => link(&id),
                _ => format!("<{element}{id}>{}</{element}>", link("")),
            }
        }
        _ => format!("<{element}{id}>{title}</{element}>"),
    })
}

/// The text under what `item` is called; empty when there is none.
pub(super) fn say(reader: Reader<'_>, each: &PageWords, item: &Value) -> Option<String> {
    Some(match &each.say {
        Some(say) => format!("<p>{}</p>", escape_html(&reader.said(say, item)?)),
        None => String::new(),
    })
}

/// The link to the rows after those `answered` holds.
pub(super) fn more(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    more: Option<&(String, TranslationEntry)>,
    answered: &serde_json::Value,
) -> Option<String> {
    let next = answered.get("next").and_then(|next| next.as_str());
    let Some(((name, words), next)) = more.zip(next) else {
        return Some(String::new());
    };
    Some(format!(
        "<p class=\"more\"><a href=\"{}\" rel=\"next\">{}</a></p>",
        escape_html(&shown.searched.on(shown.page, name, next)),
        escape_html(&reader.says(words)?)
    ))
}

/// A value a row sent, as an address writes it.
pub(super) fn text(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), ToString::to_string)
}

/// A page's address, each placeholder filled from the field of `row` that
/// `from` names, as it was sent.
pub(super) fn address(
    segments: &[PageSegment],
    from: &[(String, String)],
    row: &serde_json::Value,
) -> Option<String> {
    let mut out = String::new();
    for segment in segments {
        out.push('/');
        match segment {
            PageSegment::Fixed(fixed) => out.push_str(fixed),
            PageSegment::Param(name) => {
                let (_, held) = from.iter().find(|(param, _)| param == name)?;
                out.push_str(&percent_encode(&text(row.get(held)?)));
            }
        }
    }
    if out.is_empty() {
        out.push('/');
    }
    Some(out)
}

/// Whether `record` holds everything in the address of the page it `opens`:
/// one with no customer leads to none.
fn names_all(opens: &PageOpens, record: &serde_json::Value) -> bool {
    let mut from = opens.from.iter();
    from.all(|(_, held)| record.get(held).is_some_and(|held| !held.is_null()))
}

/// The address `record` opens; `None` when it opens nothing.
pub(super) fn opened(opens: &PageOpens, record: &serde_json::Value) -> Option<String> {
    names_all(opens, record)
        .then(|| leads_to(opens, record))
        .flatten()
}

/// The address of the page `record` opens, with what it has chosen there.
fn leads_to(opens: &PageOpens, record: &serde_json::Value) -> Option<String> {
    let mut to = address(&opens.segments, &opens.from, record)?;
    for (name, by) in &opens.chosen {
        // One that has none opens the page with nothing chosen.
        if let Some(held) = record.get(by).filter(|held| !held.is_null()) {
            to.push(if to.contains('?') { '&' } else { '?' });
            to.push_str(&pair(name, &text(held)));
        }
    }
    Some(to)
}

/// The name `label` of what `field` holds, and a small button that opens
/// what explains it, never on a line of its own. The browser opens and closes it, and puts it beside its
/// button.
fn explained(field: &str, label: &str, hint: &str) -> String {
    format!(
        "<span id=\"show-{field}\">{label}</span><button type=\"button\" class=\"explain\" popovertarget=\"hint-{field}\" aria-labelledby=\"show-{field}\" aria-describedby=\"hint-{field}\"></button><span popover id=\"hint-{field}\">{hint}</span>"
    )
}

/// The fields a page shows beside their names; one with nothing in it is
/// left out.
pub(super) fn facts(
    reader: Reader<'_>,
    facts: &[PageFact],
    record: &Value,
    cards: Option<&Cards>,
) -> Option<String> {
    let mut out = String::new();
    for fact in facts {
        let Some(value) = value(reader, fact, record, cards)? else {
            continue;
        };
        let mut label = escape_html(&reader.says(&fact.label)?);
        if let Some(hint) = &fact.hint {
            label = explained(&fact.field, &label, &escape_html(&reader.says(hint)?));
        }
        out.push_str(&format!("<div><dt>{label}</dt><dd>{value}</dd></div>"));
    }
    Some(match out.is_empty() {
        true => out,
        false => format!("<dl class=\"facts\">{out}</dl>"),
    })
}

/// What `record` holds for `fact`, as its reader is shown it, escaped; the
/// inner `None` when that is nothing.
#[allow(clippy::option_option)]
pub(super) fn value(
    reader: Reader<'_>,
    fact: &PageFact,
    record: &Value,
    cards: Option<&Cards>,
) -> Option<Option<String>> {
    let held = field(record, &fact.field)?;
    let said = match held {
        // Its words are always there, so its colour is never the only sign.
        Value::Variant(at) => {
            let said = called(fact.values.as_ref()?, &at.name, reader.locale, reader.plan)?;
            return Some(Some(tag(fact, &at.name, &escape_html(&said), cards)));
        }
        Value::None => return Some(None),
        Value::Record(link) if link.get("url").is_some() => return Some(Some(file(reader, held)?)),
        Value::Record(place) if place.get("latitude").is_some() => {
            return Some(Some(on_a_map(reader, place)?));
        }
        Value::List(files) if files.is_empty() => return Some(None),
        Value::List(files) => {
            let links = files.iter().map(|held| file(reader, held));
            return Some(Some(links.collect::<Option<Vec<_>>>()?.join("<br>")));
        }
        Value::Bool(true) => reader.own("page_yes", &[])?,
        Value::Bool(false) => reader.own("page_no", &[])?,
        value => reader.shows(value)?,
    };
    let said = escape_html(&said);
    Some(Some(match held {
        Value::Instant(at) => local(*at, &said),
        _ => said,
    }))
}

/// `said`, what `value` is called, as a tag: coloured by what it means for
/// its record when it is a stage, and grey when it isn't.
/// As the app draws it when it does, from `cards`.
fn tag(fact: &PageFact, value: &str, said: &str, cards: Option<&Cards>) -> String {
    let tone = tone(&fact.tones, value);
    let own = cards.zip(fact.drawn.as_ref()).and_then(|(cards, own)| {
        let html = cards.part(Some(own), value, &[("name", said.to_string())])?;
        Some((own.class.as_str(), html))
    });
    match own {
        Some((class, html)) => format!("<span class=\"tag {class}\"{tone}>{html}</span>"),
        None => format!("<span class=\"tag\"{tone}>{said}</span>"),
    }
}

/// The attribute the look colours `value` by.
pub(super) fn tone(tones: &[(String, PageTone)], value: &str) -> &'static str {
    match tones.iter().find(|(held, _)| held == value) {
        Some((_, PageTone::Waits)) => " data-tone=\"waits\"",
        Some((_, PageTone::Goal)) => " data-tone=\"goal\"",
        Some((_, PageTone::Stopped)) => " data-tone=\"stopped\"",
        None => "",
    }
}

/// The link to `held`, a file as its route wrote it: its name, and how big it
/// is, so nobody on a slow connection opens a large one unwarned.
fn file(reader: Reader<'_>, held: &Value) -> Option<String> {
    let Value::Record(link) = held else {
        return None;
    };
    let (Some(Value::Text(url)), Some(Value::Int(size))) = (link.get("url"), link.get("size"))
    else {
        return None;
    };
    let name = match link.get("name") {
        Some(Value::Text(name)) => name.to_string(),
        _ => reader.own("page_file", &[])?,
    };
    // Tenths of a megabyte, or whole kilobytes, never none of them.
    let (many, unit) = match i128::from(*size) {
        size if size >= 1_000_000 => {
            let tenths = (size + 50_000) / 100_000;
            let whole = tenths % 10 == 0;
            let many = if whole { (tenths / 10, 0) } else { (tenths, 1) };
            (Decimal::new(many.0, many.1), "MB")
        }
        size => (Decimal::new((size + 999) / 1000, 0), "KB"),
    };
    let many = reader.shows(&Value::Decimal(many))?;
    Some(format!(
        "<a class=\"attached\" href=\"{}\">{}</a> <small>{many}&nbsp;{unit}</small>",
        escape_html(url),
        escape_html(&name)
    ))
}

/// The link to a map with `place` in the middle of it. The map's site is told
/// nothing of the page it was opened from.
fn on_a_map(reader: Reader<'_>, place: &Record) -> Option<String> {
    Some(format!(
        "<a href=\"{}\" rel=\"noreferrer\">{}</a>",
        map::elsewhere(place)?,
        escape_html(&reader.own("page_map", &[])?)
    ))
}

/// The moment `at`, `said` already. The page's script writes it in its
/// reader's own time zone, which no server is told.
pub(super) fn local(at: i64, said: &str) -> String {
    let at = jadpo_std::format_instant(at);
    format!("<time data-local datetime=\"{at}\">{said}</time>")
}

/// The other pages `page` leads to: those that look like buttons first,
/// unless it is `empty`, when there is nothing yet to go on with.
pub(super) fn links(
    reader: Reader<'_>,
    page: &PagePlan,
    record: Option<(&Value, &serde_json::Value)>,
) -> Option<String> {
    let (buttons, links) = link_parts(reader, &page.links, record, record.is_none())?;
    Some(buttons + &links)
}

/// Those that look like buttons, and the rest.
pub(super) fn link_parts(
    reader: Reader<'_>,
    held: &[PageLink],
    record: Option<(&Value, &serde_json::Value)>,
    empty: bool,
) -> Option<(String, String)> {
    let (mut buttons, mut links) = (String::new(), String::new());
    for link in held {
        let (to, words) = match (&link.opens, record) {
            (None, _) => (link.to.clone(), reader.says(&link.words)?),
            (Some(opens), Some((record, sent))) if names_all(opens, sent) => {
                (leads_to(opens, sent)?, reader.said(&link.words, record)?)
            }
            (Some(_), _) => continue,
        };
        let (to, words) = (escape_html(&to), escape_html(&words));
        match link.primary.filter(|_| !empty) {
            Some(primary) => {
                let look = if primary { "primary" } else { "secondary" };
                buttons.push_str(&format!("<a class=\"{look}\" href=\"{to}\">{words}</a>"));
            }
            None => links.push_str(&format!("<li><a href=\"{to}\">{words}</a></li>")),
        }
    }
    if !buttons.is_empty() {
        buttons = format!("<div class=\"buttons\">{buttons}</div>");
    }
    if !links.is_empty() {
        links = format!("<ul class=\"links\">{links}</ul>");
    }
    Some((buttons, links))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_address_holds_only_what_the_row_says() {
        let segments = [
            PageSegment::Fixed("styles".into()),
            PageSegment::Param("style_id".into()),
        ];
        let from = [("style_id".to_string(), "id".to_string())];
        let row = serde_json::json!({ "id": "a/../b?c" });
        assert_eq!(
            address(&segments, &from, &row).as_deref(),
            Some("/styles/a%2F..%2Fb%3Fc")
        );
        assert_eq!(address(&segments, &from, &serde_json::json!({})), None);
        assert_eq!(address(&[], &[], &row).as_deref(), Some("/"));
    }

    #[test]
    fn one_with_no_value_is_last_either_way() {
        let (one, two, none) = (Value::Int(1), Value::Int(2), Value::None);
        for desc in [false, true] {
            assert_eq!(
                in_order(Some(&none), Some(&one), desc),
                Ordering::Greater,
                "{desc}"
            );
        }
        assert_eq!(in_order(Some(&one), Some(&two), false), Ordering::Less);
        assert_eq!(in_order(Some(&one), Some(&two), true), Ordering::Greater);
    }
}
