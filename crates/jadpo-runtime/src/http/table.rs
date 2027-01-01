//! A list whose rows show several facts, as a table (area 22, "Showing
//! records"). It is one real table: where there is no room for its columns
//! the look stacks each row, with the column's name beside every cell, and
//! the roles written on it keep it a table for a screen reader.

use jadpo_std::pages::PageList;
use jadpo_value::Value;

use super::forms::Reader;
use super::pages::{EACH, Row, Shown, after, field, row_buttons};
use super::parts::{self, Column, Part, Table};
use super::{listing, photo, price};

/// Whether `list` is drawn as one: a fact alone reads well under its row's
/// name.
pub(super) fn is_one(list: &PageList) -> bool {
    list.facts.len() > 1 && list.laid_out.is_none()
}

/// `list` as a table, each row ending with its buttons, or what is said when
/// it has none; `None` within when that is nothing.
#[allow(clippy::option_option)]
pub(super) fn of<'p>(
    reader: Reader<'_>,
    shown: &Shown<'p>,
    list: &'p PageList,
    answered: &serde_json::Value,
) -> Option<Option<Part<'p>>> {
    let rows = listing::held(list, answered)?;
    if rows.is_empty() {
        return match &list.none {
            Some(words) => Some(Some(Part::Nothing(reader.says(words)?))),
            None => Some(None),
        };
    }
    let items = rows
        .iter()
        .map(|sent| listing::item(reader, list.item, sent))
        .collect::<Option<Vec<Value>>>()?;
    let columns = list
        .facts
        .iter()
        .map(|fact| {
            let number = items.iter().any(|item| {
                let held = field(item, &fact.field);
                matches!(
                    held,
                    Some(Value::Int(_) | Value::Decimal(_) | Value::Money(_))
                )
            });
            Some(Column {
                field: &fact.field,
                name: reader.says(&fact.label)?,
                number,
                sort: listing::heading(shown, &fact.field),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let rows = rows.iter().zip(&items).enumerate();
    let rows = rows.map(|(at, (sent, item))| {
        let at = at.to_string();
        let at = at.as_str();
        let row = Row { at, item, sent };
        let mut out = one(reader, shown, list, row)?;
        out.after = after(shown, &list.buttons, EACH, row, row, &|shown, sent| {
            let item = &listing::item(reader, list.item, sent)?;
            one(reader, shown, list, Row { at, item, sent })
        })?;
        Some(out)
    });
    Some(Some(Part::Table(Table {
        columns,
        rows: rows.collect::<Option<_>>()?,
        buttons: !list.buttons.is_empty(),
    })))
}

/// One row, without what its buttons will make of it.
fn one<'p>(
    reader: Reader<'_>,
    shown: &Shown<'p>,
    list: &'p PageList,
    row: Row<'_>,
) -> Option<parts::Row<'p>> {
    let Row { at, item, sent } = row;
    let cards = Some(shown.cards);
    let cells = list.facts.iter();
    let cells = cells.map(|fact| listing::value(reader, fact, item, cards));
    let named = !list.buttons.is_empty();
    Some(parts::Row {
        at: at.to_string(),
        own: false,
        photo: photo::of_many(reader, list.photo.as_ref(), item)?,
        name: listing::name(reader, &list.each, list.opens.as_ref(), row, named)?,
        say: listing::say(reader, &list.each, item)?,
        price: match &list.price {
            Some(price) => price::of(reader, price, item, cards)?,
            None => None,
        },
        facts: Vec::new(),
        cells: cells.collect::<Option<_>>()?,
        rows: None,
        buttons: row_buttons(reader, shown, &list.buttons, row, None)?,
        drawn: shown.cards.of_record(list.row.as_ref(), sent),
        after: Vec::new(),
    })
}
