//! Parts of a page an app draws itself (area 22, "Changing how a part is
//! drawn"): the template of a component with `replaces:`, run before the
//! page is drawn, for each record when it draws one, with a mark wherever a
//! piece of Jadpo's own goes. What draws that part of the page then puts its
//! pieces at the marks.
//!
//! What a record holds never makes a mark: the two characters of one are
//! taken out of its text first, and what a template draws is read once for
//! its marks, so none is found in a piece put into it.

use std::collections::HashMap;
use std::sync::Arc;

use jadpo_std::LocalePlan;
use jadpo_std::pages::{PageCard, PageFact, PageList, PagePlan};
use jadpo_value::Value;
use serde_json::Value as Json;

use super::forms::Reader;
use super::listing;
use super::pages::{field, stage, translated};
use super::parts::Template;
use super::table;
use crate::Outcome;
use crate::ctx::Ctx;
use crate::executor::Executor;

/// Around the place of a piece in what a template draws. Neither is a character of any
/// language's.
const MARK: (char, char) = ('\u{e000}', '\u{e001}');

/// What the app draws of one page: each part by its template and what that
/// was given, on which alone it depends.
#[derive(Default)]
pub(super) struct Cards {
    drawn: HashMap<(u32, String), Arc<str>>,
    /// Jadpo's own are drawn when one of the app's fails, so only whoever
    /// runs the app is told.
    pub fault: Option<Box<crate::Fault>>,
}

/// What a template puts somewhere, as Jadpo draws it.
pub(super) type Pieces<'p> = [(&'p str, String)];

impl Cards {
    /// Those of `page`, whose route `answered`.
    pub async fn of(
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        page: &PagePlan,
        answered: &[u8],
    ) -> Cards {
        let mut out = Cards::default();
        let price = page.price.as_ref().and_then(|price| price.drawn.as_ref());
        let facts = page.facts.iter().any(|fact| fact.drawn.is_some());
        let board = page.board.as_ref();
        let boards = board.is_some_and(|board| {
            board.card_drawn.is_some()
                || board.facts.iter().any(|fact| fact.drawn.is_some())
                || board.rows.as_ref().is_some_and(any)
        });
        let lists = page.list.as_ref().is_some_and(any);
        if let Some(price) = price {
            out.alone(executor, ctx, reader, price).await;
        }
        if facts && let Some((record, _)) = stage(reader.app, page, answered) {
            out.tags(executor, ctx, reader, &page.facts, &record).await;
        }
        if !(boards || lists) {
            return out;
        }
        let Ok(answered) = serde_json::from_slice::<Json>(answered) else {
            return out;
        };
        if let Some(list) = &page.list {
            out.list(
                executor,
                ctx,
                reader,
                (list, table::is_one(list)),
                &answered,
            )
            .await;
        }
        if let Some(board) = board {
            for sent in listing::items(&answered).into_iter().flatten() {
                let Some(record) = listing::item(reader, board.item, &unmarked(sent.clone()))
                else {
                    continue;
                };
                out.tags(executor, ctx, reader, &board.facts, &record).await;
                if let Some(card) = &board.card_drawn {
                    let key = sent.to_string();
                    out.run(executor, ctx, reader, card, (key, Some(record)))
                        .await;
                }
                if let Some(rows) = &board.rows {
                    out.list(executor, ctx, reader, (rows, false), sent).await;
                }
            }
        }
        out
    }

    /// Those of `list`, a table or not, among what `answered` holds.
    pub async fn list(
        &mut self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        (list, table): (&PageList, bool),
        answered: &Json,
    ) {
        if !any(list) {
            return;
        }
        self.values(executor, ctx, reader, list, answered).await;
        let card = match table {
            true => &list.row,
            false => &list.card,
        };
        let Some(card) = card else {
            return;
        };
        for sent in listing::held(list, answered).into_iter().flatten() {
            let record = listing::item(reader, list.item, &unmarked(sent.clone()));
            if record.is_some() {
                self.run(executor, ctx, reader, card, (sent.to_string(), record))
                    .await;
            }
        }
    }

    /// The prices and the tags alone of `list`.
    pub async fn values(
        &mut self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        list: &PageList,
        answered: &Json,
    ) {
        if let Some(price) = list.price.as_ref().and_then(|price| price.drawn.as_ref()) {
            self.alone(executor, ctx, reader, price).await;
        }
        if list.facts.iter().any(|fact| fact.drawn.is_some()) {
            for sent in listing::held(list, answered).into_iter().flatten() {
                if let Some(record) = listing::item(reader, list.item, sent) {
                    self.tags(executor, ctx, reader, &list.facts, &record).await;
                }
            }
        }
    }

    /// The tag of each of `facts` that `record` holds a value of.
    async fn tags(
        &mut self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        facts: &[PageFact],
        record: &Value,
    ) {
        for fact in facts {
            if let Some(tag) = &fact.drawn
                && let Some(value @ Value::Variant(at)) = field(record, &fact.field)
            {
                let given = (at.name.to_string(), Some(value.clone()));
                self.run(executor, ctx, reader, tag, given).await;
            }
        }
    }

    /// A part that is given nothing, so it is drawn once for all of them.
    pub async fn alone(
        &mut self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        part: &PageCard,
    ) {
        self.run(executor, ctx, reader, part, (String::new(), None))
            .await;
    }

    /// Runs the template of `part` with the record it draws, if it draws
    /// one, which `key` tells from the rest.
    async fn run(
        &mut self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        part: &PageCard,
        (key, record): (String, Option<Value>),
    ) {
        let key = (part.template, key);
        if self.fault.is_some() || self.drawn.contains_key(&key) {
            return;
        }
        let Some(args) = given(part, record, reader.locale, reader.plan) else {
            return;
        };
        match executor.run(ctx, part.template, args).await {
            Outcome::Value(Value::Text(html)) => {
                let html = super::moves::finished(html.to_string());
                self.drawn.insert(key, html.into());
            }
            // One card in Jadpo's look among the app's own would read as a
            // difference between the records.
            Outcome::Fault(fault) => {
                self.drawn.clear();
                self.fault = Some(fault);
            }
            _ => {}
        }
    }

    /// What the template of `part` drew for `key`; `None` when Jadpo draws
    /// it.
    pub fn template<'p>(&self, part: Option<&'p PageCard>, key: &str) -> Option<Template<'p>> {
        let card = part.filter(|_| !self.drawn.is_empty())?;
        let html = self.drawn.get(&(card.template, key.to_string()))?.clone();
        Some(Template { card, html })
    }

    /// The same for the record `sent`.
    pub fn of_record<'p>(&self, card: Option<&'p PageCard>, sent: &Json) -> Option<Template<'p>> {
        let card = card.filter(|_| !self.drawn.is_empty())?;
        self.template(Some(card), &sent.to_string())
    }

    /// `part`, which is given nothing, with each of `pieces` where its
    /// template puts it; `None` when Jadpo draws it.
    pub fn part(&self, part: Option<&PageCard>, pieces: &Pieces<'_>) -> Option<String> {
        let own = self.template(part, "")?;
        let mut out = String::new();
        filled(&mut out, &own.html, &own.card.pieces, &|out, name| {
            if let Some((_, piece)) = pieces.iter().find(|(piece, _)| *piece == name) {
                out.push_str(piece);
            }
        });
        Some(out)
    }
}

/// Whether the app draws anything of `list` itself.
fn any(list: &PageList) -> bool {
    list.card.is_some()
        || list.row.is_some()
        || list
            .price
            .as_ref()
            .is_some_and(|price| price.drawn.is_some())
        || list.facts.iter().any(|fact| fact.drawn.is_some())
}

/// The cells `html` is, the first the row's heading and each of the rest
/// told its column. The compiler holds a row's template to having no other
/// `<td`, and what a record holds is escaped.
pub(super) fn in_columns(html: &str, column: &dyn Fn(usize) -> String) -> String {
    let mut parts = html.split("<td");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (at, cell) in parts.enumerate() {
        match at {
            0 => {
                out.push_str("<th role=\"rowheader\" scope=\"row\"");
                out.push_str(&cell.replacen("</td", "</th", 1));
            }
            _ => {
                out.push_str("<td role=\"cell\"");
                out.push_str(&column(at));
                out.push_str(cell);
            }
        }
    }
    out
}

/// What a template is given: the record it draws, the language, its words,
/// and a mark for each piece it puts somewhere.
fn given(
    part: &PageCard,
    record: Option<Value>,
    locale: u32,
    plan: &LocalePlan,
) -> Option<Vec<Value>> {
    let (name, _) = jadpo_std::LOCALES.get(locale as usize)?;
    let mut args = Vec::new();
    if part.given {
        args.push(record?);
    }
    args.push(Value::variant(jadpo_std::LOCALE, locale, name, Vec::new()));
    for entry in &part.written {
        args.push(Value::text(&translated(entry, &[], locale, plan).ok()?));
    }
    for at in 0..part.pieces.len() {
        args.push(Value::text(&format!("{}{at}{}", MARK.0, MARK.1)));
    }
    Some(args)
}

/// Writes `html` to `out`, with what `piece` writes for a name at each mark,
/// `names` being what the marks stand for. What is put in is never read for
/// marks.
pub(super) fn filled(
    out: &mut String,
    html: &str,
    names: &[String],
    piece: &dyn Fn(&mut String, &str),
) {
    let mut parts = html.split(MARK.0);
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let (at, rest) = part.split_once(MARK.1).unwrap_or(("", part));
        if let Some(name) = at.parse::<usize>().ok().and_then(|at| names.get(at)) {
            piece(out, name);
        }
        out.push_str(rest);
    }
}

/// `sent` with neither character of a mark in any text it holds.
fn unmarked(sent: Json) -> Json {
    match sent {
        Json::String(text) => Json::String(match text.contains([MARK.0, MARK.1]) {
            true => text.replace([MARK.0, MARK.1], ""),
            false => text,
        }),
        Json::Array(items) => items.into_iter().map(unmarked).collect(),
        Json::Object(fields) => fields
            .into_iter()
            .map(|(name, held)| (name, unmarked(held)))
            .collect(),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_go_at_their_marks_and_are_never_read_for_more() {
        let names = ["name".to_string(), "photo".to_string()];
        let filled = |html: &str| {
            let mut out = String::new();
            super::filled(&mut out, html, &names, &|out, piece| {
                out.push_str(match piece {
                    "photo" => "<img>",
                    _ => "<b>\u{e000}1\u{e001}</b>",
                });
            });
            out
        };
        assert_eq!(
            filled("<i>\u{e000}1\u{e001}</i>\u{e000}0\u{e001}!"),
            "<i><img></i><b>\u{e000}1\u{e001}</b>!"
        );
        // A mark for nothing the template puts somewhere holds nothing.
        assert_eq!(filled("a\u{e000}9\u{e001}b"), "ab");
    }

    #[test]
    fn a_row_s_cells_are_told_their_columns() {
        let column = |at: usize| format!(" data-name=\"{at}\"");
        assert_eq!(
            in_columns("\n<td>A</td>\n<td class=\"b\">B</td><td>C</td>", &column),
            "\n<th role=\"rowheader\" scope=\"row\">A</th>\n<td role=\"cell\" data-name=\"1\" class=\"b\">B</td><td role=\"cell\" data-name=\"2\">C</td>"
        );
    }

    #[test]
    fn a_record_holds_no_mark_of_its_own() {
        let sent = serde_json::json!({ "a": ["\u{e000}0\u{e001}x", 1], "b": { "c": "\u{e001}" } });
        assert_eq!(
            unmarked(sent),
            serde_json::json!({ "a": ["0x", 1], "b": { "c": "" } })
        );
    }
}
