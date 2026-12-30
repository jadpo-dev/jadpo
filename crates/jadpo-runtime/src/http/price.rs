//! What a record costs, and what it cost before (area 22, "Prices").

use std::cmp::Ordering;

use jadpo_std::email::escape_html;
use jadpo_std::pages::PagePrice;
use jadpo_value::{Value, money};

use super::forms::Reader;
use super::pages::field;

/// The price of `record`, and the old one crossed out when that was more;
/// nothing when it has no price.
pub(super) fn drawn(reader: Reader<'_>, price: &PagePrice, record: &Value) -> Option<String> {
    let Value::Money(now) = field(record, &price.field)? else {
        return Some(String::new());
    };
    let mut out = escape_html(&reader.shows(&Value::Money(*now))?);
    if let Some((was, words)) = &price.was
        && let Value::Money(was) = field(record, was)?
        && matches!(money::compare(*was, *now), Ok(Ordering::Greater))
    {
        let words = escape_html(&reader.said(words, record)?);
        out.push_str(&format!(" <s>{words}</s>"));
    }
    Some(format!("<p class=\"cost\">{out}</p>"))
}
