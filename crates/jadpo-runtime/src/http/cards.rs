//! Cards an app draws itself (area 22, "Changing how a card is drawn"): the
//! template of a component with `replaces: Part.card`, run for each record
//! before the page is drawn, with a mark wherever a piece of Jadpo's own
//! goes. A list then puts its pieces at the marks.
//!
//! What a record holds never makes a mark: the two characters of one are
//! taken out of its text first, and a card is read once for its marks, so
//! none is found in a piece put into it.

use std::collections::HashMap;

use jadpo_std::LocalePlan;
use jadpo_std::http::CodecId;
use jadpo_std::pages::{PageBoard, PageCard, PageList, PagePlan};
use jadpo_value::Value;
use serde_json::Value as Json;

use super::forms::Reader;
use super::listing;
use super::pages::translated;
use super::table;
use crate::Outcome;
use crate::ctx::Ctx;
use crate::executor::Executor;

/// Around the place of a piece in a card. Neither is a character of any
/// language's.
const MARK: (char, char) = ('\u{e000}', '\u{e001}');

/// The cards of one page: each drawn, by its template and its record as it
/// was sent, on which alone it depends.
#[derive(Default)]
pub(super) struct Cards {
    drawn: HashMap<(u32, String), String>,
    /// Jadpo's own cards are drawn when one of the app's fails, so only
    /// whoever runs the app is told.
    pub fault: Option<Box<crate::Fault>>,
}

/// What a card's template puts somewhere, as Jadpo draws it.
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
        let board = page.board.as_ref();
        let own = board.and_then(|board| board.card_drawn.as_ref());
        let rows = board.and_then(|board| board.rows.as_ref());
        let list = page.list.as_ref().filter(|list| !table::is_one(list));
        let parts = own.is_some() || [rows, list].into_iter().flatten().any(is_drawn);
        if !parts {
            return out;
        }
        let Ok(answered) = serde_json::from_slice::<Json>(answered) else {
            return out;
        };
        if let Some(list) = list {
            out.list(executor, ctx, reader, list, &answered).await;
        }
        if let Some(PageBoard { item, .. }) = board {
            for sent in listing::items(&answered).into_iter().flatten() {
                if let Some(card) = own {
                    out.card(executor, ctx, reader, (card, *item), sent).await;
                }
                if let Some(rows) = rows {
                    out.list(executor, ctx, reader, rows, sent).await;
                }
            }
        }
        out
    }

    /// Those of `list`, among what `answered` holds.
    pub async fn list(
        &mut self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        list: &PageList,
        answered: &Json,
    ) {
        let Some(card) = list.card.as_ref().filter(|_| !table::is_one(list)) else {
            return;
        };
        for sent in listing::held(list, answered).into_iter().flatten() {
            self.card(executor, ctx, reader, (card, list.item), sent)
                .await;
        }
    }

    async fn card(
        &mut self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        reader: Reader<'_>,
        (card, item): (&PageCard, CodecId),
        sent: &Json,
    ) {
        let key = (card.template, sent.to_string());
        if self.fault.is_some() || self.drawn.contains_key(&key) {
            return;
        }
        let record = listing::item(reader, item, &unmarked(sent.clone()));
        let args = record.and_then(|record| given(card, record, reader.locale, reader.plan));
        let Some(args) = args else {
            return;
        };
        match executor.run(ctx, card.template, args).await {
            Outcome::Value(Value::Text(html)) => {
                self.drawn.insert(key, html.to_string());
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

    /// Whether `card` draws the record `sent`.
    pub fn has(&self, card: &PageCard, sent: &Json) -> bool {
        !self.drawn.is_empty() && self.drawn.contains_key(&(card.template, sent.to_string()))
    }

    /// The record `sent` as `card` draws it, with each of `pieces` where its
    /// template puts it; `None` when Jadpo draws it.
    pub fn drawn(
        &self,
        card: Option<&PageCard>,
        sent: &Json,
        pieces: &Pieces<'_>,
    ) -> Option<String> {
        if self.drawn.is_empty() {
            return None;
        }
        let card = card?;
        let html = self.drawn.get(&(card.template, sent.to_string()))?;
        Some(filled(html, &card.pieces, pieces))
    }
}

fn is_drawn(list: &PageList) -> bool {
    list.card.is_some()
}

/// What a card's template is given: its record, the language, its words, and
/// a mark for each piece it puts somewhere.
fn given(card: &PageCard, record: Value, locale: u32, plan: &LocalePlan) -> Option<Vec<Value>> {
    let (name, _) = jadpo_std::LOCALES.get(locale as usize)?;
    let mut args = vec![
        record,
        Value::variant(jadpo_std::LOCALE, locale, name, Vec::new()),
    ];
    for entry in &card.written {
        args.push(Value::text(&translated(entry, &[], locale, plan).ok()?));
    }
    for at in 0..card.pieces.len() {
        args.push(Value::text(&format!("{}{at}{}", MARK.0, MARK.1)));
    }
    Some(args)
}

/// `html` with each of `pieces` at its mark, `names` being what the marks
/// stand for. What is put in is never read for marks.
fn filled(html: &str, names: &[String], pieces: &Pieces<'_>) -> String {
    let mut parts = html.split(MARK.0);
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let (at, rest) = part.split_once(MARK.1).unwrap_or(("", part));
        let name = at.parse::<usize>().ok().and_then(|at| names.get(at));
        if let Some((_, piece)) = pieces
            .iter()
            .find(|(piece, _)| name.is_some_and(|name| name == piece))
        {
            // The whole card opens its record, by this link and no other
            // that the template writes.
            out.push_str(&match name.map(String::as_str) {
                Some("name") => piece.replacen("<a ", "<a data-opens ", 1),
                _ => piece.clone(),
            });
        }
        out.push_str(rest);
    }
    out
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
        let pieces = [
            ("photo", "<img>".to_string()),
            ("name", "<b>\u{e000}1\u{e001}</b>".to_string()),
            ("price", "£1".to_string()),
        ];
        assert_eq!(
            filled(
                "<i>\u{e000}1\u{e001}</i>\u{e000}0\u{e001}!",
                &names,
                &pieces
            ),
            "<i><img></i><b>\u{e000}1\u{e001}</b>!"
        );
        let link = [("name", "<a href=\"/x\">X</a>".to_string())];
        assert_eq!(
            filled("\u{e000}0\u{e001}", &names, &link),
            "<a data-opens href=\"/x\">X</a>"
        );
        // A mark for nothing the template puts somewhere holds nothing.
        assert_eq!(filled("a\u{e000}9\u{e001}b", &names, &pieces), "ab");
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
