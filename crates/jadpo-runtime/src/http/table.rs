//! A list whose rows show several facts, as a table (area 22, "Showing
//! records"). It is one real table: where there is no room for its columns
//! the look stacks each row, with the column's name beside every cell, and
//! the roles written on it keep it a table for a screen reader.

use jadpo_std::email::escape_html;
use jadpo_std::pages::PageList;
use jadpo_value::Value;

use super::forms::Reader;
use super::pages::{Row, Shown, field};
use super::{listing, photo, price};

/// Whether `list` is drawn as one: a fact alone reads well under its row's
/// name.
pub(super) fn is_one(list: &PageList) -> bool {
    list.facts.len() > 1 && list.laid_out.is_none()
}

/// `list` as a table, each row ending with what `pressed` gives it.
pub(super) fn drawn(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    list: &PageList,
    answered: &serde_json::Value,
    pressed: &dyn Fn(Row<'_>) -> Option<String>,
) -> Option<String> {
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
    for (at, (sent, item)) in rows.iter().zip(&items).enumerate() {
        let at = at.to_string();
        let row = Row {
            at: &at,
            item,
            sent,
        };
        out.push_str("<tr role=\"row\"><th role=\"rowheader\" scope=\"row\">");
        if let Some(photo) = &list.photo {
            out.push_str(&photo::drawn(reader, photo, item, true)?);
        }
        out.push_str(&listing::name(
            reader,
            &list.each,
            list.opens.as_ref(),
            row,
            ("span", !list.buttons.is_empty()),
        )?);
        out.push_str(&listing::say(reader, &list.each, item)?);
        if let Some(price) = &list.price {
            out.push_str(&price::drawn(reader, price, item)?);
        }
        out.push_str("</th>");
        for (fact, name, mark) in &columns {
            let value = listing::value(reader, fact, item)?.unwrap_or_default();
            out.push_str(&format!(
                "<td role=\"cell\" data-name=\"{name}\"{mark}>{value}</td>"
            ));
        }
        if !list.buttons.is_empty() {
            out.push_str(&format!("<td role=\"cell\">{}</td>", pressed(row)?));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
    Some(out)
}
