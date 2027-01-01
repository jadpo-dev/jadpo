//! What a general page draws besides its words (area 22, "General pages";
//! chunk PG7): what it is searched by, the rows of its list, and the pages
//! it leads to. Everything someone searched by is in the page's address, so
//! it can be shared, kept and gone back to, and all of it is links and a
//! form, which need no script.

use std::cmp::Ordering;

use jadpo_std::http::{Codec, CodecId};
use jadpo_std::pages::{
    Asks, FOLDED, PageFact, PageField, PageFind, PageFound, PageLink, PageList, PageOpens,
    PagePlan, PageRows, PageSegment, PageSort, PageTone, PageWords,
};
use jadpo_std::translation::TranslationEntry;
use jadpo_value::json::Path;
use jadpo_value::{Decimal, Value, order as value_order};

use super::cards::Cards;
use super::forms::{self, Answers, In, Listed, Reader, Wrong};
use super::pages::{EACH, Row, Shown, after, called, field, row_buttons};
use super::parts::{
    self, After, Buttons, Fact, File, Find, Held, Link, Name, Order, Part, Rows, Said,
};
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
) -> Option<Find> {
    let answers = &searched.answers;
    let mut asks = Vec::new();
    for asked in &find.fields {
        let any = find.any.iter().find(|(name, _)| *name == asked.name);
        let any = match any {
            Some((_, words)) => Some(reader.says(words)?),
            None => None,
        };
        asks.push(reader.question("find-", asked, answers, wrong, listed, In::Search { any })?);
    }
    Some(Find {
        words: reader.says(&find.find)?,
        picked: searched
            .picked()
            .map(|(name, value)| (name, value.to_string()))
            .collect(),
        asks,
        filters: match find.fields.len() < FOLDED {
            true => None,
            false => Some((
                reader.own("page_filters", &[])?,
                answers.given(&find.fields),
            )),
        },
        wrong: !wrong.is_empty(),
    })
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

/// The orders a page's list or cards can be put in, each a link; none when
/// it has none.
#[allow(clippy::option_option)]
pub(super) fn sorts<'p>(reader: Reader<'_>, shown: &Shown<'_>) -> Option<Option<Part<'p>>> {
    let page = shown.page;
    let Some((label, orders)) = &page.sort else {
        return Some(None);
    };
    let searched = shown.searched;
    let by = order(page, searched)?;
    let headed = |field: &str| {
        let list = page.list.as_ref().filter(|list| table::is_one(list));
        list.is_some_and(|list| list.facts.iter().any(|fact| fact.field == field))
    };
    let orders = orders.iter().map(|held| {
        Some(Order {
            to: searched.board(page, searched.only.as_deref(), Some(&held.name)),
            here: held.name == by.name,
            headed: headed(&held.field),
            words: reader.says(&held.words)?,
        })
    });
    Some(Some(Part::Sorts {
        label: reader.says(label)?,
        orders: orders.collect::<Option<_>>()?,
    }))
}

/// What a column's heading leads to, the first order by `named` or the
/// other way round when the page has both, and whether the page is in that
/// order now, from the last to the first or not. `None` when no order is by
/// it.
pub(super) fn heading(shown: &Shown<'_>, named: &str) -> Option<(String, Option<bool>)> {
    let (page, searched) = (shown.page, shown.searched);
    let (_, orders) = page.sort.as_ref()?;
    let by = order(page, searched).filter(|by| by.field == named);
    let mut ways = orders.iter().filter(|held| held.field == named);
    let to = match by {
        Some(by) => ways.find(|held| held.desc != by.desc).unwrap_or(by),
        None => ways.next()?,
    };
    let to = searched.board(page, searched.only.as_deref(), Some(&to.name));
    Some((to, by.map(|by| by.desc)))
}

/// The items of what a route that returns a list, or a page of one,
/// `answered`.
pub(super) fn items(answered: &serde_json::Value) -> Option<&Vec<serde_json::Value>> {
    answered.get("items").unwrap_or(answered).as_array()
}

/// A list's rows, each opening its own page, and the way to the rest.
pub(super) fn rows<'p>(
    reader: Reader<'_>,
    shown: &Shown<'p>,
    list: &'p PageList,
    answered: &serde_json::Value,
) -> Option<Vec<Part<'p>>> {
    let mut out = Vec::new();
    if table::is_one(list) {
        out.extend(table::of(reader, shown, list, answered)?);
    } else {
        out.push(Part::Rows(pressed(reader, shown, list, answered, None)?));
    }
    out.extend(more(reader, shown, list.more.as_ref(), answered)?);
    Some(out)
}

/// The rows of `list` that a board's `card` holds.
pub(super) fn of_card<'p>(
    reader: Reader<'_>,
    shown: &Shown<'p>,
    list: &'p PageList,
    answered: &serde_json::Value,
    card: Row<'_>,
) -> Option<Rows<'p>> {
    pressed(reader, shown, list, answered, Some(card))
}

fn pressed<'p>(
    reader: Reader<'_>,
    shown: &Shown<'p>,
    list: &'p PageList,
    answered: &serde_json::Value,
    card: Option<Row<'_>>,
) -> Option<Rows<'p>> {
    let around = Pressed {
        reader,
        shown,
        list,
        card,
    };
    let with = (card, shown.user, Some(shown.cards));
    laid(reader, list, answered, with, &around)
}

/// What a list's row has besides what it shows.
pub(super) trait Around<'p> {
    /// Its buttons.
    fn buttons(&self, row: Row<'_>) -> Option<Buttons<'p>>;
    /// What those that show their result straight away will make of it.
    fn after(&self, row: Row<'_>) -> Option<Vec<After<'p>>>;
}

/// A row with no buttons.
pub(super) struct Alone;

impl<'p> Around<'p> for Alone {
    fn buttons(&self, _: Row<'_>) -> Option<Buttons<'p>> {
        Some(Buttons::default())
    }

    fn after(&self, _: Row<'_>) -> Option<Vec<After<'p>>> {
        Some(Vec::new())
    }
}

/// The rows of a page whose list has buttons.
struct Pressed<'a, 'p> {
    reader: Reader<'a>,
    shown: &'a Shown<'p>,
    list: &'p PageList,
    card: Option<Row<'a>>,
}

impl<'p> Around<'p> for Pressed<'_, 'p> {
    fn buttons(&self, row: Row<'_>) -> Option<Buttons<'p>> {
        row_buttons(self.reader, self.shown, &self.list.buttons, row, self.card)
    }

    fn after(&self, row: Row<'_>) -> Option<Vec<After<'p>>> {
        let holds = self.card.unwrap_or(row);
        let buttons = &self.list.buttons;
        after(self.shown, buttons, EACH, row, holds, &|shown, sent| {
            let around = Pressed {
                reader: self.reader,
                shown,
                list: self.list,
                card: self.card,
            };
            let with = (shown.user, Some(shown.cards));
            laid_row(self.reader, self.list, (row.at, sent), with, &around)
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
pub(super) fn laid<'p>(
    reader: Reader<'_>,
    list: &'p PageList,
    answered: &serde_json::Value,
    (card, user, cards): (Option<Row<'_>>, Option<&Value>, Option<&Cards>),
    around: &dyn Around<'p>,
) -> Option<Rows<'p>> {
    let held = held(list, answered)?;
    let mut rows = Vec::with_capacity(held.len());
    for (at, sent) in held.iter().enumerate() {
        let at = match card {
            Some(card) => format!("{}-{at}", card.at),
            None => at.to_string(),
        };
        rows.push(laid_row(reader, list, (&at, sent), (user, cards), around)?);
    }
    let slides = !rows.is_empty() && matches!(list.laid_out, Some(PageRows::Row));
    Some(Rows {
        laid_out: list.laid_out.as_ref(),
        none: match &list.none {
            Some(words) if rows.is_empty() => Some(reader.says(words)?),
            _ => None,
        },
        arrows: match slides {
            true => Some((
                reader.own("page_row_back", &[])?,
                reader.own("page_row_on", &[])?,
            )),
            false => None,
        },
        rows,
    })
}

/// One row of `list`, at `at`.
fn laid_row<'p>(
    reader: Reader<'_>,
    list: &'p PageList,
    (at, sent): (&str, &serde_json::Value),
    (user, cards): (Option<&Value>, Option<&Cards>),
    around: &dyn Around<'p>,
) -> Option<parts::Row<'p>> {
    let item = &item(reader, list.item, sent)?;
    let row = Row { at, item, sent };
    let own = match &list.laid_out {
        Some(PageRows::Messages(by)) => user.is_some() && user == field(item, by),
        _ => false,
    };
    let named = !list.buttons.is_empty();
    Some(parts::Row {
        at: at.to_string(),
        own,
        photo: photo::of_many(reader, list.photo.as_ref(), item)?,
        name: name(reader, &list.each, list.opens.as_ref(), row, named)?,
        say: say(reader, &list.each, item)?,
        price: match &list.price {
            Some(price) => price::of(reader, price, item, cards)?,
            None => None,
        },
        facts: facts(reader, &list.facts, item, cards)?,
        cells: Vec::new(),
        rows: None,
        buttons: around.buttons(row)?,
        drawn: cards.and_then(|cards| cards.of_record(list.card.as_ref(), sent)),
        after: around.after(row)?,
    })
}

/// One row, read as its route wrote it.
pub(super) fn item(reader: Reader<'_>, codec: CodecId, sent: &serde_json::Value) -> Option<Value> {
    read(reader.app, codec, sent)
}

fn read(app: &App<'_>, codec: CodecId, sent: &serde_json::Value) -> Option<Value> {
    app.codecs
        .read(codec, sent, &Path::default(), &mut Vec::new())
}

/// What `row` is called, and the page it opens when it opens one. `named` is
/// whether its buttons say which row they are for.
pub(super) fn name(
    reader: Reader<'_>,
    each: &PageWords,
    opens: Option<&PageOpens>,
    row: Row<'_>,
    named: bool,
) -> Option<Name> {
    Some(Name {
        title: reader.said(&each.title, row.item)?,
        to: match opens {
            Some(opens) if names_all(opens, row.sent) => Some(leads_to(opens, row.sent)?),
            _ => None,
        },
        named,
        heading: false,
    })
}

/// The text under what `item` is called; `None` within when there is none.
#[allow(clippy::option_option)]
pub(super) fn say(reader: Reader<'_>, each: &PageWords, item: &Value) -> Option<Option<String>> {
    Some(match &each.say {
        Some(say) => Some(reader.said(say, item)?),
        None => None,
    })
}

/// The link to the rows after those `answered` holds, when there are more.
#[allow(clippy::option_option)]
pub(super) fn more<'p>(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    more: Option<&(String, TranslationEntry)>,
    answered: &serde_json::Value,
) -> Option<Option<Part<'p>>> {
    let next = answered.get("next").and_then(|next| next.as_str());
    let Some(((name, words), next)) = more.zip(next) else {
        return Some(None);
    };
    Some(Some(Part::More {
        to: shown.searched.on(shown.page, name, next),
        words: reader.says(words)?,
    }))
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

/// The fields a page shows beside their names; one with nothing in it is
/// left out.
pub(super) fn facts<'p>(
    reader: Reader<'_>,
    facts: impl IntoIterator<Item = &'p PageFact>,
    record: &Value,
    cards: Option<&Cards>,
) -> Option<Vec<Fact<'p>>> {
    let mut out = Vec::new();
    for fact in facts {
        let Some(held) = value(reader, fact, record, cards)? else {
            continue;
        };
        out.push(Fact {
            field: &fact.field,
            label: reader.says(&fact.label)?,
            hint: match &fact.hint {
                Some(hint) => Some(reader.says(hint)?),
                None => None,
            },
            held,
        });
    }
    Some(out)
}

/// What `record` holds for `fact`, as its reader is shown it; the inner
/// `None` when that is nothing.
#[allow(clippy::option_option)]
pub(super) fn value<'p>(
    reader: Reader<'_>,
    fact: &'p PageFact,
    record: &Value,
    cards: Option<&Cards>,
) -> Option<Option<Held<'p>>> {
    let held = field(record, &fact.field)?;
    let text = |text| Held::Said(Said { text, at: None });
    Some(Some(match held {
        // Its words are always there, so its colour is never the only sign.
        Value::Variant(at) => Held::Tag {
            said: called(fact.values.as_ref()?, &at.name, reader.locale, reader.plan)?,
            tone: tone(&fact.tones, &at.name),
            drawn: cards.and_then(|cards| cards.template(fact.drawn.as_ref(), &at.name)),
        },
        Value::None => return Some(None),
        Value::Record(link) if link.get("url").is_some() => Held::Files(vec![file(reader, held)?]),
        // The link to a map with the place in the middle of it.
        Value::Record(place) if place.get("latitude").is_some() => Held::Place {
            elsewhere: map::elsewhere(place)?,
            words: reader.own("page_map", &[])?,
        },
        Value::List(files) if files.is_empty() => return Some(None),
        Value::List(files) => {
            let files = files.iter().map(|held| file(reader, held));
            Held::Files(files.collect::<Option<_>>()?)
        }
        Value::Bool(true) => text(reader.own("page_yes", &[])?),
        Value::Bool(false) => text(reader.own("page_no", &[])?),
        value => Held::Said(said(reader, value)?),
    }))
}

/// `value` as its reader is shown it, and the moment it is when it is one.
pub(super) fn said(reader: Reader<'_>, value: &Value) -> Option<Said> {
    Some(Said {
        text: reader.shows(value)?,
        at: match value {
            Value::Instant(at) => Some(jadpo_std::format_instant(*at)),
            _ => None,
        },
    })
}

/// What `value` means for the record at it, when it is a stage.
pub(super) fn tone(tones: &[(String, PageTone)], value: &str) -> Option<PageTone> {
    let tone = tones.iter().find(|(held, _)| held == value);
    tone.map(|(_, tone)| *tone)
}

/// The link to `held`, a file as its route wrote it: its name, and how big it
/// is, so nobody on a slow connection opens a large one unwarned.
fn file(reader: Reader<'_>, held: &Value) -> Option<File> {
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
    Some(File {
        url: url.to_string(),
        name,
        many: reader.shows(&Value::Decimal(many))?,
        unit,
    })
}

/// The other pages `page` leads to: those that look like buttons first,
/// unless there is no `record`, when there is nothing yet to go on with.
pub(super) fn links<'p>(
    reader: Reader<'_>,
    page: &PagePlan,
    record: Option<(&Value, &serde_json::Value)>,
) -> Option<[Part<'p>; 2]> {
    let (buttons, links) = link_parts(reader, &page.links, record, record.is_none())?;
    Some([Part::LinkButtons(buttons), Part::Links(links)])
}

/// Those that look like buttons, and the rest.
pub(super) fn link_parts(
    reader: Reader<'_>,
    held: &[PageLink],
    record: Option<(&Value, &serde_json::Value)>,
    empty: bool,
) -> Option<(Vec<Link>, Vec<Link>)> {
    let (mut buttons, mut links) = (Vec::new(), Vec::new());
    for link in held {
        let (to, words) = match (&link.opens, record) {
            (None, _) => (link.to.clone(), reader.says(&link.words)?),
            (Some(opens), Some((record, sent))) if names_all(opens, sent) => {
                (leads_to(opens, sent)?, reader.said(&link.words, record)?)
            }
            (Some(_), _) => continue,
        };
        let primary = link.primary.filter(|_| !empty);
        let into = match primary {
            Some(_) => &mut buttons,
            None => &mut links,
        };
        into.push(Link {
            to,
            words,
            primary: primary.unwrap_or_default(),
        });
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
