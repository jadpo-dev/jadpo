//! What a record costs, and what it cost before (area 22, "Prices").

use std::cmp::Ordering;

use jadpo_std::pages::PagePrice;
use jadpo_value::{Value, money};

use super::cards::Cards;
use super::forms::Reader;
use super::pages::field;
use super::parts::Price;

/// The price of `record`, and the old one when that was more; `None` within
/// when it has no price. `cards` holds how the app draws one, when it does.
#[allow(clippy::option_option)]
pub(super) fn of<'p>(
    reader: Reader<'_>,
    price: &'p PagePrice,
    record: &Value,
    cards: Option<&Cards>,
) -> Option<Option<Price<'p>>> {
    let Value::Money(now) = field(record, &price.field)? else {
        return Some(None);
    };
    let mut was = None;
    if let Some((held, words)) = &price.was
        && let Value::Money(held) = field(record, held)?
        && matches!(money::compare(*held, *now), Ok(Ordering::Greater))
    {
        was = Some(reader.said(words, record)?);
    }
    Some(Some(Price {
        now: reader.shows(&Value::Money(*now))?,
        was,
        drawn: cards.and_then(|cards| cards.template(price.drawn.as_ref(), "")),
    }))
}
