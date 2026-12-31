//! What a record costs, and what it cost before (area 22, "Prices").

use std::cmp::Ordering;

use jadpo_std::email::escape_html;
use jadpo_std::pages::PagePrice;
use jadpo_value::{Value, money};

use super::cards::Cards;
use super::forms::Reader;
use super::pages::field;

/// The price of `record`, and the old one crossed out when that was more;
/// nothing when it has no price. `cards` holds how the app draws one, when it
/// does.
pub(super) fn drawn(
    reader: Reader<'_>,
    price: &PagePrice,
    record: &Value,
    cards: Option<&Cards>,
) -> Option<String> {
    let Value::Money(now) = field(record, &price.field)? else {
        return Some(String::new());
    };
    let now_said = escape_html(&reader.shows(&Value::Money(*now))?);
    let mut was_said = String::new();
    if let Some((was, words)) = &price.was
        && let Value::Money(was) = field(record, was)?
        && matches!(money::compare(*was, *now), Ok(Ordering::Greater))
    {
        let words = escape_html(&reader.said(words, record)?);
        was_said = format!("<s>{words}</s>");
    }
    if let Some((cards, own)) = cards.zip(price.drawn.as_ref()) {
        let pieces = [("now", now_said.clone()), ("was", was_said.clone())];
        if let Some(html) = cards.part(Some(own), "", &pieces) {
            return Some(format!("<div class=\"cost {}\">{html}</div>", own.class));
        }
    }
    if !was_said.is_empty() {
        was_said.insert(0, ' ');
    }
    Some(format!("<p class=\"cost\">{now_said}{was_said}</p>"))
}
