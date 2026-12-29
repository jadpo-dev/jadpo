//! What a board draws (area 22, "Boards"; chunk PG9): how many cards there
//! are at each stage, the orders they can be put in, and the cards. Which
//! are shown, and in what order, is in the page's address, so two people can
//! keep two views of one board open, and nothing here needs a script.

use std::cmp::Ordering;

use jadpo_std::email::escape_html;
use jadpo_std::pages::{PageBoard, PageCounts};
use jadpo_value::{Value, order};

use super::forms::Reader;
use super::listing;
use super::pages::{Row, Shown, called, field, row_buttons};
use super::photo;

/// The cards of `board`, whose route `answered`.
pub(super) fn drawn(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    board: &PageBoard,
    answered: &serde_json::Value,
) -> Option<String> {
    let sent = answered.get("items").unwrap_or(answered).as_array()?;
    let mut every = sent
        .iter()
        .map(|sent| Some((listing::item(reader, board.item, sent)?, sent)))
        .collect::<Option<Vec<_>>>()?;
    let mut out = String::new();
    let only = shown.searched.only.as_deref();
    if let Some(count) = &board.count {
        out.push_str(&counts(reader, shown, count, &every)?);
        if let Some(only) = only {
            every.retain(|(card, _)| at(card, &count.field) == Some(only));
        }
    }
    if let Some((label, orders)) = &board.sort {
        let picked = shown.searched.sort.as_deref();
        let by = orders
            .iter()
            .find(|held| Some(held.name.as_str()) == picked)
            .or(orders.first())?;
        // Those alike stay as the route returned them.
        every.sort_by(|(a, _), (b, _)| in_order(field(a, &by.field), field(b, &by.field), by.desc));
        out.push_str(&format!(
            "<p class=\"sorts\"><span>{}</span>",
            escape_html(&reader.says(label)?)
        ));
        for held in orders {
            let to = shown.searched.board(shown.page, only, Some(&held.name));
            out.push_str(&format!(
                " <a href=\"{}\"{}>{}</a>",
                escape_html(&to),
                current(held.name == by.name),
                escape_html(&reader.says(&held.words)?)
            ));
        }
        out.push_str("</p>");
    }
    if every.is_empty() {
        out.push_str(&format!(
            "<p class=\"none\">{}</p>",
            escape_html(&reader.says(&board.none)?)
        ));
    } else {
        out.push_str("<ul class=\"board\">");
        for (place, (item, sent)) in every.iter().enumerate() {
            let place = place.to_string();
            let card = Row {
                at: &place,
                item,
                sent,
            };
            out.push_str("<li>");
            if let Some(photo) = &board.photo {
                out.push_str(&photo::drawn(reader, photo, item, true)?);
            }
            out.push_str(&listing::name(
                reader,
                &board.card,
                board.opens.as_ref(),
                card,
                "h2",
            )?);
            out.push_str(&listing::facts(reader, &board.facts, item)?);
            if let Some(rows) = &board.rows {
                out.push_str(&listing::rows(reader, shown, rows, sent, Some(card))?);
            }
            out.push_str(&row_buttons(reader, shown, &board.buttons, card, None)?);
            out.push_str("</li>");
        }
        out.push_str("</ul>");
    }
    out.push_str(&listing::more(
        reader,
        shown,
        board.more.as_ref(),
        answered,
    )?);
    Some(out)
}

/// The value of the enum `card` holds in `name`.
fn at<'c>(card: &'c Value, name: &str) -> Option<&'c str> {
    match field(card, name)? {
        Value::Variant(at) => Some(&at.name),
        _ => None,
    }
}

/// How many cards there are, and how many at each value, each a link to
/// those alone.
fn counts(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    count: &PageCounts,
    every: &[(Value, &serde_json::Value)],
) -> Option<String> {
    let searched = shown.searched;
    let mut out = "<ul class=\"counts\">".to_string();
    let mut one = |only: Option<&str>, words: &str, many: usize| {
        let many = reader.shows(&Value::Int(i64::try_from(many).ok()?))?;
        out.push_str(&format!(
            "<li><a href=\"{}\"{}>{} <span>{}</span></a></li>",
            escape_html(&searched.board(shown.page, only, searched.sort.as_deref())),
            current(searched.only.as_deref() == only),
            escape_html(words),
            escape_html(&many)
        ));
        Some(())
    };
    one(None, &reader.says(&count.all)?, every.len())?;
    for value in &count.values {
        let many = every
            .iter()
            .filter(|(card, _)| at(card, &count.field) == Some(value.as_str()))
            .count();
        let words = called(&count.words, value, reader.locale, reader.plan)?;
        one(Some(value), &words, many)?;
    }
    out.push_str("</ul>");
    Some(out)
}

fn current(is: bool) -> &'static str {
    match is {
        true => " aria-current=\"true\"",
        false => "",
    }
}

/// `a` before `b`, with a card that has no value last either way.
fn in_order(a: Option<&Value>, b: Option<&Value>, desc: bool) -> Ordering {
    let none = |value: Option<&Value>| matches!(value, None | Some(Value::None));
    match (a, b) {
        _ if none(a) || none(b) => none(a).cmp(&none(b)),
        (Some(a), Some(b)) if desc => order::compare(b, a),
        (Some(a), Some(b)) => order::compare(a, b),
        _ => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_with_no_value_is_last_either_way() {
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
