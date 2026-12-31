//! A list whose rows show several facts, as a table (area 22, "Showing
//! records"). It is one real table: where there is no room for its columns
//! the look stacks each row, with the column's name beside every cell, and
//! the roles written on it keep it a table for a screen reader.

use jadpo_std::email::escape_html;
use jadpo_std::pages::PageList;
use jadpo_value::Value;

use super::forms::Reader;
use super::pages::{EACH, Row, Shown, after, field, row_buttons};
use super::{listing, photo, price};

/// Whether `list` is drawn as one: a fact alone reads well under its row's
/// name.
pub(super) fn is_one(list: &PageList) -> bool {
    list.facts.len() > 1 && list.laid_out.is_none()
}

/// `list` as a table, each row ending with its buttons.
pub(super) fn drawn(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    list: &PageList,
    answered: &serde_json::Value,
) -> Option<String> {
    let cards = Some(shown.cards);
    let rows = listing::held(list, answered)?;
    if rows.is_empty() {
        return match &list.none {
            Some(words) => listing::none(reader, words),
            None => Some(String::new()),
        };
    }
    let items = rows
        .iter()
        .map(|sent| listing::item(reader, list.item, sent))
        .collect::<Option<Vec<Value>>>()?;
    // Each column's name, and what marks a column of numbers.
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
            let mark = if number { " data-number" } else { "" };
            Some((fact, escape_html(&reader.says(&fact.label)?), mark))
        })
        .collect::<Option<Vec<_>>>()?;
    // The words have no name for the column of what each row is called.
    let mut out = String::from(
        "<div class=\"records\"><table role=\"table\"><thead role=\"rowgroup\"><tr role=\"row\"><td role=\"cell\"></td>",
    );
    for (fact, name, mark) in &columns {
        let (sorted, name) = match listing::heading(shown, &fact.field) {
            Some((sorted, to)) => (
                sorted,
                format!("<a href=\"{}\">{name}</a>", escape_html(&to)),
            ),
            None => ("", name.clone()),
        };
        out.push_str(&format!(
            "<th role=\"columnheader\" scope=\"col\"{mark}{sorted}>{name}</th>"
        ));
    }
    if !list.buttons.is_empty() {
        out.push_str("<td role=\"cell\"></td>");
    }
    out.push_str("</tr></thead><tbody role=\"rowgroup\">");
    let one =
        |shown: &Shown<'_>, (at, item, sent): (&str, &Value, &serde_json::Value), after: String| {
            let row = Row { at, item, sent };
            let mut photo = String::new();
            if let Some(held) = &list.photo {
                photo = photo::drawn(reader, held, item, true)?;
            }
            let mut cost = String::new();
            if let Some(price) = &list.price {
                cost = price::drawn(reader, price, item, cards)?;
            }
            let mut pieces = vec![
                ("photo", photo),
                (
                    "name",
                    listing::name(
                        reader,
                        &list.each,
                        list.opens.as_ref(),
                        row,
                        ("span", !list.buttons.is_empty()),
                    )?,
                ),
                ("say", listing::say(reader, &list.each, item)?),
                ("price", cost),
            ];
            // What the first cell holds, and then a field in each of the rest.
            let first = pieces.len();
            for (fact, ..) in &columns {
                let value = listing::value(reader, fact, item, cards)?.unwrap_or_default();
                pieces.push((fact.field.as_str(), value));
            }
            let buttons = match list.buttons.is_empty() {
                true => String::new(),
                false => row_buttons(reader, shown, &list.buttons, row, None)?,
            };
            let column = |at: usize| match at.checked_sub(1).and_then(|at| columns.get(at)) {
                Some((_, name, mark)) => format!(" data-name=\"{name}\"{mark}"),
                None => String::new(),
            };
            let own = list.row.as_ref().and_then(|own| {
                // The buttons are found before a field that has their name.
                let mut pieces = pieces.clone();
                pieces.insert(first, ("buttons", buttons.clone()));
                let html = shown.cards.row(own, sent, &pieces, &column)?;
                Some((own.class.as_str(), html))
            });
            if let Some((class, html)) = own {
                return Some(format!(
                    "<tr role=\"row\" class=\"{class}\">{html}{after}</tr>"
                ));
            }
            let mut out = String::from("<tr role=\"row\"><th role=\"rowheader\" scope=\"row\">");
            for (at, (_, piece)) in pieces.iter().enumerate() {
                if at < first {
                    out.push_str(piece);
                    continue;
                }
                if at == first {
                    out.push_str("</th>");
                }
                let column = column(at + 1 - first);
                out.push_str(&format!("<td role=\"cell\"{column}>{piece}</td>"));
            }
            if !list.buttons.is_empty() {
                out.push_str(&format!("<td role=\"cell\">{buttons}</td>"));
            }
            out.push_str(&after);
            out.push_str("</tr>");
            Some(out)
        };
    for (at, (sent, item)) in rows.iter().zip(&items).enumerate() {
        let at = at.to_string();
        let row = Row {
            at: &at,
            item,
            sent,
        };
        let ahead = after(shown, &list.buttons, EACH, row, row, &|shown, sent| {
            let item = listing::item(reader, list.item, sent)?;
            one(shown, (&at, &item, sent), String::new())
        })?;
        out.push_str(&one(shown, (&at, item, sent), ahead)?);
    }
    out.push_str("</tbody></table></div>");
    Some(out)
}
