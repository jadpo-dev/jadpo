//! The built-in encodings a provider package's field names with `wire:`
//! (area 11, "Decoding"; chunks 7.2c2 and WR1), as JSON turned into JSON:
//! what the provider sends made into what the contract writes for the
//! field's type, which the field's own codec then reads and checks against
//! its type's rules, and the contract's JSON for a value made into what
//! the provider takes. Each refusal is the rule the value broke, never the
//! value.

use jadpo_std::Num;
use jadpo_std::provider::{WireEncoding, WireHeld};

/// The exact number a provider sent, as the document wrote it where that
/// is known (`written`), so no place is lost to a float: a JSON number,
/// or `text` for an encoding that takes the number as text. An exponent
/// (`2.15e1`) moves the point. The rule broken when it isn't a number.
fn exact(digits: &str) -> Result<Num, &'static str> {
    let (number, exponent) = match digits.split_once(['e', 'E']) {
        Some((number, exponent)) => {
            let exponent = exponent.strip_prefix('+').unwrap_or(exponent);
            (number, exponent.parse::<i32>().map_err(|_| "format")?)
        }
        None => (digits, 0),
    };
    let unsigned = number.strip_prefix('-').unwrap_or(number);
    let (whole, places) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let plain = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty()
        || !plain(whole)
        || !plain(places)
        || (unsigned.contains('.') && places.is_empty())
    {
        return Err("format");
    }
    let num = Num::parse(number).ok_or("max")?;
    let scale = i64::from(num.scale) - i64::from(exponent);
    if scale >= 0 {
        return Ok(Num {
            mantissa: num.mantissa,
            scale: u32::try_from(scale).map_err(|_| "max")?,
        });
    }
    let up = u32::try_from(-scale).map_err(|_| "max")?;
    let mantissa = 10i128
        .checked_pow(up)
        .and_then(|factor| num.mantissa.checked_mul(factor))
        .ok_or("max")?;
    Ok(Num { mantissa, scale: 0 })
}

/// A number with no trailing zeros after its point: `2.5` for 2.500.
fn trimmed(mut num: Num) -> Num {
    while num.scale > 0 && num.mantissa % 10 == 0 {
        num.mantissa /= 10;
        num.scale -= 1;
    }
    num
}

/// What the provider sent for a field in `encoding`, as the contract's
/// JSON for its type; `held` says what the field holds where the encoding
/// alone doesn't. The rule broken when it isn't one.
pub(super) fn read(
    encoding: WireEncoding,
    held: &WireHeld,
    json: &serde_json::Value,
    written: Option<&str>,
) -> Result<serde_json::Value, &'static str> {
    use serde_json::Value as Json;
    let text = |json: &Json| match json {
        Json::String(text) => Ok(text.clone()),
        _ => Err("type"),
    };
    let whole = |json: &Json| match json {
        Json::Number(number) => number.as_i64().ok_or("type"),
        _ => Err("type"),
    };
    // A JSON number's exact digits.
    let number = |json: &Json| match json {
        Json::Number(number) => exact(&written.map_or_else(|| number.to_string(), str::to_string)),
        _ => Err("type"),
    };
    // The number `Wire.number` or `Wire.text` sends: a JSON number, or
    // its digits as text.
    let sent = |json: &Json| match encoding {
        WireEncoding::Text => exact(&text(json)?),
        _ => number(json),
    };
    // An instant past the years an `Instant` holds breaks its range.
    let instant = |millis: Option<i64>| {
        millis
            .and_then(|millis| crate::temporal::instant(millis).ok())
            .map(|millis| Json::String(jadpo_std::format_instant(millis)))
            .ok_or("max")
    };
    match (encoding, held) {
        // Only `0` and `1`, or `true` and `false` in any case: anything
        // else is `format`.
        (WireEncoding::Text | WireEncoding::Number, WireHeld::Bool) => match (encoding, json) {
            (WireEncoding::Number, Json::Number(number)) => match number.as_i64() {
                Some(0) => Ok(Json::Bool(false)),
                Some(1) => Ok(Json::Bool(true)),
                _ => Err("format"),
            },
            (WireEncoding::Text, Json::String(text)) => match text.to_ascii_lowercase().as_str() {
                "true" => Ok(Json::Bool(true)),
                "false" => Ok(Json::Bool(false)),
                _ => Err("format"),
            },
            _ => Err("format"),
        },
        // A number in the unit `unit:` names, converted to the kind's base
        // unit exactly and rounded half to even to its scale, as
        // `units.of` does; past what the kind holds is `max`.
        (WireEncoding::Text | WireEncoding::Number, WireHeld::Quantity { kind, unit }) => {
            let num = sent(json)?;
            let unit = kind.unit_named(unit).ok_or("type")?;
            let amount =
                jadpo_std::quantity::to_base(num.mantissa, num.scale, unit).ok_or("max")?;
            Ok(quantity(*kind, amount))
        }
        // An amount in major units: fewer places than the currency has are
        // exact, more are refused, never rounded.
        (WireEncoding::Text | WireEncoding::Number, WireHeld::Money { currency }) => {
            let num = sent(json)?;
            let exponent = jadpo_std::money::exponent_of(currency);
            if num.scale > exponent {
                return Err("too_many_places");
            }
            let minor = 10i128
                .checked_pow(exponent - num.scale)
                .and_then(|factor| num.mantissa.checked_mul(factor))
                .and_then(|minor| crate::money::minor(minor).ok())
                .ok_or("max")?;
            Ok(money(minor, currency))
        }
        // A fraction of a second kept to the millisecond, any finer places
        // dropped toward the earlier time.
        (WireEncoding::UnixSeconds, _) => {
            let num = number(json)?;
            let millis = if num.scale <= 3 {
                10i128
                    .checked_pow(3 - num.scale)
                    .and_then(|factor| num.mantissa.checked_mul(factor))
            } else {
                10i128
                    .checked_pow(num.scale - 3)
                    .map(|factor| num.mantissa.div_euclid(factor))
            }
            .and_then(|millis| i64::try_from(millis).ok());
            instant(millis)
        }
        (WireEncoding::UnixMilliseconds, _) => instant(Some(whole(json)?)),
        (WireEncoding::Iso8601, _) => {
            let millis = jadpo_std::instant_millis(&text(json)?).ok_or("format")?;
            instant(Some(millis))
        }
        (WireEncoding::DayMonthYear, _) => {
            let written = text(json)?;
            let parts: Vec<&str> = written.split('/').collect();
            match parts.as_slice() {
                [day, month, year]
                    if day.len() == 2
                        && month.len() == 2
                        && year.len() == 4
                        && parts
                            .iter()
                            .all(|part| part.bytes().all(|b| b.is_ascii_digit())) =>
                {
                    Ok(Json::String(format!("{year}-{month}-{day}")))
                }
                _ => Err("format"),
            }
        }
        // Two digits, `:` and two digits, `00:00` to `23:59`.
        (WireEncoding::HoursMinutes, _) => {
            let written = text(json)?;
            let two = |part: &str| part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
            match written.split_once(':') {
                Some((hours, minutes))
                    if two(hours) && two(minutes) && hours <= "23" && minutes <= "59" =>
                {
                    Ok(Json::String(format!("{hours}:{minutes}:00")))
                }
                _ => Err("format"),
            }
        }
        // Seconds to the millisecond a `Duration` holds; more places are
        // `format`.
        (WireEncoding::Seconds, _) => {
            let num = trimmed(number(json)?);
            if num.scale > 3 {
                return Err("format");
            }
            let millis = num
                .at_scale(3)
                .and_then(|millis| i64::try_from(millis.mantissa).ok())
                .ok_or("max")?;
            Ok(Json::String(jadpo_std::iso_duration(millis)))
        }
        (WireEncoding::Milliseconds, _) => Ok(Json::String(jadpo_std::iso_duration(whole(json)?))),
        // A number of percent, or the fraction, every place kept.
        (WireEncoding::Percent, _) => Ok(Json::String(format!("{}%", number(json)?))),
        (WireEncoding::DecimalFraction, _) => {
            let num = number(json)?;
            let (mantissa, scale) = jadpo_std::percentage::as_percent(num.mantissa, num.scale);
            Ok(Json::String(format!("{}%", Num { mantissa, scale })))
        }
        (WireEncoding::Text, _) => Ok(Json::String(text(json)?)),
        // A number as the document wrote it, where that is known, so no
        // place is lost to a float (chunk 5.8c).
        (WireEncoding::Number, _) => match json {
            Json::Number(number) => Ok(Json::String(
                written.map_or_else(|| number.to_string(), str::to_string),
            )),
            _ => Err("type"),
        },
        (WireEncoding::CommaSeparated, _) => {
            let joined = text(json)?;
            if joined.is_empty() {
                return Ok(Json::Array(Vec::new()));
            }
            Ok(Json::Array(
                joined
                    .split(',')
                    .map(|item| Json::String(item.to_string()))
                    .collect(),
            ))
        }
        (WireEncoding::Base64, _) => {
            let bytes = crate::encoding::from_base64(&text(json)?).ok_or("format")?;
            String::from_utf8(bytes)
                .map(Json::String)
                .map_err(|_| "format")
        }
        (WireEncoding::JsonText, _) => serde_json::from_str(&text(json)?).map_err(|_| "format"),
        // An XML element's text is a placement, not an encoding: on JSON
        // the field is the contract's (chunk L2d).
        (WireEncoding::XmlText, _) => Ok(json.clone()),
        (WireEncoding::MinorUnits, held) => {
            let currency = match held {
                WireHeld::Money { currency } => currency.as_str(),
                _ => "",
            };
            Ok(money(whole(json)?, currency))
        }
    }
}

/// The contract's JSON for a quantity of `kind`, `amount` in its base
/// unit at its scale: `{"value": "294.65", "unit": "kelvin"}`.
fn quantity(kind: jadpo_std::QuantityKind, amount: i128) -> serde_json::Value {
    serde_json::json!({
        "value": jadpo_std::quantity::number_text(amount, kind.scale()),
        "unit": kind.base_unit().code,
    })
}

/// The contract's JSON for `minor` units of `currency`.
fn money(minor: i64, currency: &str) -> serde_json::Value {
    let mut money = serde_json::Map::new();
    money.insert("amount".into(), serde_json::Value::from(minor));
    money.insert(
        "currency".into(),
        serde_json::Value::String(currency.to_string()),
    );
    serde_json::Value::Object(money)
}

/// `written`, the contract's JSON for a field's value, as the provider
/// takes it in `encoding`; the rule broken when it can't be.
pub(super) fn write(
    encoding: WireEncoding,
    held: &WireHeld,
    written: &str,
) -> Result<String, &'static str> {
    use serde_json::Value as Json;
    let json: Json = serde_json::from_str(written).map_err(|_| "type")?;
    let string = |text: &str| {
        let mut out = String::new();
        super::write_string(text, &mut out);
        out
    };
    let text = || match &json {
        Json::String(text) => Ok(text.clone()),
        _ => Err("type"),
    };
    // A number as `Wire.number` sends it, or as text for `Wire.text`.
    let sent = |num: Num| match encoding {
        WireEncoding::Text => string(&num.to_string()),
        _ => num.to_string(),
    };
    match (encoding, held) {
        (WireEncoding::Text | WireEncoding::Number, WireHeld::Bool) => {
            let flag = json.as_bool().ok_or("type")?;
            Ok(match encoding {
                WireEncoding::Text => string(if flag { "true" } else { "false" }),
                _ => (if flag { "1" } else { "0" }).to_string(),
            })
        }
        // In the unit `unit:` names, worked out as `text.format` works it
        // out: exact where it ends within the kind's places in that unit,
        // otherwise rounded to one place fewer, so a reading goes back as
        // it came.
        (WireEncoding::Text | WireEncoding::Number, WireHeld::Quantity { kind, unit }) => {
            let (Some(value), Some(code)) = (
                json.get("value").and_then(Json::as_str),
                json.get("unit").and_then(Json::as_str),
            ) else {
                return Err("type");
            };
            let num = Num::parse(value).ok_or("type")?;
            let written_in = kind.unit_coded(code).ok_or("type")?;
            let amount =
                jadpo_std::quantity::to_base(num.mantissa, num.scale, written_in).ok_or("max")?;
            let unit = kind.unit_named(unit).ok_or("type")?;
            let (mantissa, scale) = jadpo_std::quantity::shown_in(amount, unit).ok_or("max")?;
            Ok(sent(Num { mantissa, scale }))
        }
        // Exactly the currency's places: `12.50`, `500` for yen.
        (WireEncoding::Text | WireEncoding::Number, WireHeld::Money { .. }) => {
            let (Some(amount), Some(code)) = (
                json.get("amount").and_then(Json::as_i64),
                json.get("currency").and_then(Json::as_str),
            ) else {
                return Err("type");
            };
            Ok(sent(Num {
                mantissa: i128::from(amount),
                scale: jadpo_std::money::exponent_of(code),
            }))
        }
        (WireEncoding::UnixSeconds | WireEncoding::UnixMilliseconds, _) => {
            let millis = jadpo_std::instant_millis(&text()?).ok_or("format")?;
            Ok(if encoding == WireEncoding::UnixSeconds {
                millis.div_euclid(1000).to_string()
            } else {
                millis.to_string()
            })
        }
        (WireEncoding::DayMonthYear, _) => {
            let date = text()?;
            let parts: Vec<&str> = date.split('-').collect();
            match parts.as_slice() {
                [year, month, day] => Ok(string(&format!("{day}/{month}/{year}"))),
                _ => Err("format"),
            }
        }
        // A time whose seconds aren't zero would lose them.
        (WireEncoding::HoursMinutes, _) => {
            let time = text()?;
            match time
                .split_once(':')
                .and_then(|(hours, rest)| Some((hours, rest.split_once(':')?)))
            {
                Some((hours, (minutes, "00"))) => Ok(string(&format!("{hours}:{minutes}"))),
                Some(_) => Err("hours_minutes"),
                None => Err("format"),
            }
        }
        (WireEncoding::Seconds | WireEncoding::Milliseconds, _) => {
            let millis = crate::standard::iso_duration(&text()?).ok_or("format")?;
            Ok(if encoding == WireEncoding::Seconds {
                trimmed(Num {
                    mantissa: i128::from(millis),
                    scale: 3,
                })
                .to_string()
            } else {
                millis.to_string()
            })
        }
        (WireEncoding::Percent | WireEncoding::DecimalFraction, _) => {
            let fraction = jadpo_std::percentage::parse_text(&text()?).ok_or("format")?;
            Ok(if encoding == WireEncoding::Percent {
                let (mantissa, scale) =
                    jadpo_std::percentage::as_percent(fraction.mantissa, fraction.scale);
                Num { mantissa, scale }.to_string()
            } else {
                trimmed(fraction).to_string()
            })
        }
        (WireEncoding::Text, _) => match &json {
            Json::String(_) => Ok(written.to_string()),
            Json::Number(number) => Ok(string(&number.to_string())),
            _ => Err("type"),
        },
        // A number written as the contract's text, `"2.50"`, sent as the
        // JSON number of those digits, every place kept.
        (WireEncoding::Number, _) => match &json {
            Json::Number(_) => Ok(written.to_string()),
            Json::String(digits) if is_number(digits) => Ok(digits.clone()),
            _ => Err("type"),
        },
        (WireEncoding::CommaSeparated, _) => {
            let Json::Array(items) = &json else {
                return Err("type");
            };
            let mut joined = Vec::with_capacity(items.len());
            for item in items {
                let item = match item {
                    Json::String(text) => text.clone(),
                    Json::Number(number) => number.to_string(),
                    _ => return Err("type"),
                };
                // An item holding a comma would be read back as two.
                if item.contains(',') {
                    return Err("comma_separated");
                }
                joined.push(item);
            }
            Ok(string(&joined.join(",")))
        }
        (WireEncoding::Base64, _) => Ok(string(&crate::encoding::to_base64(text()?.as_bytes()))),
        (WireEncoding::JsonText, _) => Ok(string(written)),
        (WireEncoding::Iso8601 | WireEncoding::XmlText, _) => Ok(written.to_string()),
        (WireEncoding::MinorUnits, _) => match json.get("amount") {
            Some(Json::Number(amount)) => Ok(amount.to_string()),
            _ => Err("type"),
        },
    }
}

/// The contract's JSON for standard type `standard` made of `parts`, each
/// part's name and what the provider sent for it (chunk 7.2e): an object
/// of the parts, and a `Point` as GeoJSON, `[longitude, latitude]`.
pub(super) fn parts_read(
    standard: &str,
    parts: &[(String, serde_json::Value)],
) -> serde_json::Value {
    use serde_json::Value as Json;
    let part = |name: &str| {
        parts
            .iter()
            .find(|(given, _)| given == name)
            .map_or(Json::Null, |(_, json)| json.clone())
    };
    if standard == jadpo_std::standard::geo::POINT {
        return serde_json::json!({
            "type": "Point",
            "coordinates": [part("longitude"), part("latitude")]
        });
    }
    Json::Object(
        parts
            .iter()
            .map(|(name, json)| (name.clone(), json.clone()))
            .collect(),
    )
}

/// `contract`, the contract's JSON for a value of standard type
/// `standard`, as each of `parts`' members and what it holds (chunk
/// 7.2e); `null` for each when the value is `none`.
pub(super) fn parts_write(
    standard: &str,
    contract: &serde_json::Value,
    parts: &[(String, String)],
) -> Vec<(String, serde_json::Value)> {
    use serde_json::Value as Json;
    let coordinates = contract.get("coordinates").and_then(Json::as_array);
    parts
        .iter()
        .map(|(part, member)| {
            let json = if standard == jadpo_std::standard::geo::POINT {
                let at = usize::from(part == "latitude");
                coordinates
                    .and_then(|pair| pair.get(at))
                    .cloned()
                    .unwrap_or(Json::Null)
            } else {
                contract.get(part).cloned().unwrap_or(Json::Null)
            };
            (member.clone(), json)
        })
        .collect()
}

/// Whether `text` is a number as JSON writes one: an optional `-`, digits,
/// and places after a `.`.
fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, places) = digits.split_once('.').unwrap_or((digits, "0"));
    !whole.is_empty()
        && !places.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && places.bytes().all(|b| b.is_ascii_digit())
        && (whole == "0" || !whole.starts_with('0'))
}

/// The instant, in milliseconds since 1970, that a provider sent in
/// `encoding`: a signed time a webhook carries in its body, such as AWS
/// SNS's `Timestamp` (area 11, "Receiving from outside"; chunk 7.7b).
/// `None` when it isn't one.
pub fn instant_from_wire(encoding: WireEncoding, sent: &serde_json::Value) -> Option<i64> {
    match read(encoding, &WireHeld::Own, sent, None).ok()? {
        serde_json::Value::String(text) => jadpo_std::instant_millis(&text),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_one(encoding: WireEncoding, json: &str) -> Result<String, &'static str> {
        let json: serde_json::Value = serde_json::from_str(json).expect("json");
        let held = match encoding {
            WireEncoding::MinorUnits => WireHeld::Money {
                currency: "GBP".into(),
            },
            _ => WireHeld::Own,
        };
        read(encoding, &held, &json, None).map(|json| json.to_string())
    }

    fn write_own(encoding: WireEncoding, written: &str) -> Result<String, &'static str> {
        write(encoding, &WireHeld::Own, written)
    }

    /// What a provider sends in each encoding becomes the contract's JSON,
    /// and the contract's JSON is sent back as the provider takes it.
    #[test]
    fn each_encoding_reads_and_writes() {
        use WireEncoding as W;
        assert_eq!(
            read_one(W::UnixSeconds, "1792400400"),
            Ok("\"2026-10-19T09:00:00Z\"".into())
        );
        assert_eq!(
            read_one(W::UnixMilliseconds, "1792400400250"),
            Ok("\"2026-10-19T09:00:00.250Z\"".into())
        );
        assert_eq!(
            read_one(W::Iso8601, "\"2026-10-19T10:00:00+01:00\""),
            Ok("\"2026-10-19T09:00:00Z\"".into())
        );
        assert_eq!(
            read_one(W::DayMonthYear, "\"21/10/2026\""),
            Ok("\"2026-10-21\"".into())
        );
        assert_eq!(read_one(W::Text, "\"42\""), Ok("\"42\"".into()));
        assert_eq!(read_one(W::Number, "2.5"), Ok("\"2.5\"".into()));
        assert_eq!(
            read_one(W::CommaSeparated, "\"a,b\""),
            Ok("[\"a\",\"b\"]".into())
        );
        assert_eq!(read_one(W::CommaSeparated, "\"\""), Ok("[]".into()));
        assert_eq!(read_one(W::Base64, "\"aGk=\""), Ok("\"hi\"".into()));
        assert_eq!(
            read_one(W::JsonText, "\"{\\\"a\\\":1}\""),
            Ok("{\"a\":1}".into())
        );
        assert_eq!(
            read_one(W::MinorUnits, "1250"),
            Ok("{\"amount\":1250,\"currency\":\"GBP\"}".into())
        );
        // What doesn't fit breaks a rule, never showing the value.
        assert_eq!(read_one(W::UnixSeconds, "\"soon\""), Err("type"));
        assert_eq!(read_one(W::Iso8601, "\"soon\""), Err("format"));
        assert_eq!(read_one(W::DayMonthYear, "\"2026-10-21\""), Err("format"));
        assert_eq!(read_one(W::Base64, "\"%%\""), Err("format"));
        assert_eq!(read_one(W::MinorUnits, "12.5"), Err("type"));

        assert_eq!(
            write_own(W::UnixSeconds, "\"2026-10-19T09:00:00.999Z\""),
            Ok("1792400400".into())
        );
        assert_eq!(
            write_own(W::UnixMilliseconds, "\"2026-10-19T09:00:00.250Z\""),
            Ok("1792400400250".into())
        );
        assert_eq!(
            write_own(W::DayMonthYear, "\"2026-10-21\""),
            Ok("\"21/10/2026\"".into())
        );
        assert_eq!(write_own(W::Text, "42"), Ok("\"42\"".into()));
        assert_eq!(write_own(W::Number, "\"2.50\""), Ok("2.50".into()));
        assert_eq!(
            write_own(W::CommaSeparated, "[\"a\",\"b\"]"),
            Ok("\"a,b\"".into())
        );
        assert_eq!(
            write_own(W::CommaSeparated, "[\"a,b\"]"),
            Err("comma_separated")
        );
        assert_eq!(write_own(W::Base64, "\"hi\""), Ok("\"aGk=\"".into()));
        assert_eq!(
            write_own(W::JsonText, "{\"a\":1}"),
            Ok("\"{\\\"a\\\":1}\"".into())
        );
        assert_eq!(
            write_own(W::MinorUnits, "{\"amount\":1250,\"currency\":\"GBP\"}"),
            Ok("1250".into())
        );
    }
    /// Quantities, money in major units, a `Bool`, durations,
    /// percentages and a time to the minute (chunk WR1): read into the
    /// contract's JSON, the digits as the document wrote them, and written
    /// back as the provider sent them.
    /// 21.5 °C and 70.1 °F as the contract writes them.
    const KELVIN_21_5: &str = r#"{"unit":"kelvin","value":"294.65"}"#;
    const FAHRENHEIT_70_1: &str = r#"{"unit":"kelvin","value":"294.317"}"#;

    #[test]
    fn bare_numbers_read_and_write() {
        use WireEncoding as W;
        let celsius = WireHeld::Quantity {
            kind: jadpo_std::QuantityKind::Temperature,
            unit: "celsius".into(),
        };
        let fahrenheit = WireHeld::Quantity {
            kind: jadpo_std::QuantityKind::Temperature,
            unit: "fahrenheit".into(),
        };
        let pounds = WireHeld::Money {
            currency: "GBP".into(),
        };
        let yen = WireHeld::Money {
            currency: "JPY".into(),
        };
        let read_as = |encoding, held: &WireHeld, json: &str| {
            let value: serde_json::Value = serde_json::from_str(json).expect("json");
            read(encoding, held, &value, Some(json)).map(|json| json.to_string())
        };
        // A quantity, converted exactly and rounded half to even to the
        // kind's scale; past what it holds is `max`.
        assert_eq!(read_as(W::Number, &celsius, "21.5"), Ok(KELVIN_21_5.into()));
        assert_eq!(
            read_as(W::Text, &celsius, "\"21.5\""),
            Ok(KELVIN_21_5.into())
        );
        assert_eq!(
            read_as(W::Number, &fahrenheit, "70.1"),
            Ok(FAHRENHEIT_70_1.into())
        );
        assert_eq!(
            read_as(W::Number, &celsius, "2.15e1"),
            Ok(KELVIN_21_5.into())
        );
        assert_eq!(read_as(W::Number, &celsius, "\"21.5\""), Err("type"));
        assert_eq!(read_as(W::Text, &celsius, "\"21.5 C\""), Err("format"));
        assert_eq!(read_as(W::Number, &celsius, "1e40"), Err("max"));
        assert_eq!(
            write(W::Number, &fahrenheit, FAHRENHEIT_70_1),
            Ok("70.1".into())
        );
        assert_eq!(write(W::Text, &celsius, KELVIN_21_5), Ok("\"21.5\"".into()));
        // Money in major units: fewer places are exact, more refused.
        assert_eq!(
            read_as(W::Number, &pounds, "12.50"),
            Ok("{\"amount\":1250,\"currency\":\"GBP\"}".into())
        );
        assert_eq!(
            read_as(W::Number, &pounds, "12.5"),
            Ok("{\"amount\":1250,\"currency\":\"GBP\"}".into())
        );
        assert_eq!(
            read_as(W::Text, &pounds, "\"12\""),
            Ok("{\"amount\":1200,\"currency\":\"GBP\"}".into())
        );
        assert_eq!(
            read_as(W::Number, &pounds, "12.505"),
            Err("too_many_places")
        );
        assert_eq!(
            read_as(W::Number, &pounds, "12.500"),
            Err("too_many_places")
        );
        assert_eq!(read_as(W::Number, &yen, "500.5"), Err("too_many_places"));
        assert_eq!(read_as(W::Number, &pounds, "1e20"), Err("max"));
        assert_eq!(
            write(W::Number, &pounds, "{\"amount\":1250,\"currency\":\"GBP\"}"),
            Ok("12.50".into())
        );
        assert_eq!(
            write(W::Text, &yen, "{\"amount\":500,\"currency\":\"JPY\"}"),
            Ok("\"500\"".into())
        );
        // A `Bool`: `1` and `0`, or `true` and `false` in any case.
        assert_eq!(read_as(W::Number, &WireHeld::Bool, "1"), Ok("true".into()));
        assert_eq!(read_as(W::Number, &WireHeld::Bool, "0"), Ok("false".into()));
        assert_eq!(read_as(W::Number, &WireHeld::Bool, "2"), Err("format"));
        assert_eq!(
            read_as(W::Text, &WireHeld::Bool, "\"TRUE\""),
            Ok("true".into())
        );
        assert_eq!(read_as(W::Text, &WireHeld::Bool, "\"yes\""), Err("format"));
        assert_eq!(read_as(W::Number, &WireHeld::Bool, "\"1\""), Err("format"));
        assert_eq!(write(W::Number, &WireHeld::Bool, "true"), Ok("1".into()));
        assert_eq!(
            write(W::Text, &WireHeld::Bool, "false"),
            Ok("\"false\"".into())
        );
        let own = WireHeld::Own;
        // A fraction of a second, kept to the millisecond, finer places
        // dropped toward the earlier time; written whole.
        assert_eq!(
            read_as(W::UnixSeconds, &own, "1792400400.25"),
            Ok("\"2026-10-19T09:00:00.250Z\"".into())
        );
        assert_eq!(
            read_as(W::UnixSeconds, &own, "1792400400.2509"),
            Ok("\"2026-10-19T09:00:00.250Z\"".into())
        );
        assert_eq!(
            read_as(W::UnixSeconds, &own, "-0.0005"),
            Ok("\"1969-12-31T23:59:59.999Z\"".into())
        );
        // Durations as seconds and milliseconds.
        assert_eq!(read_as(W::Seconds, &own, "1.5"), Ok("\"PT1.5S\"".into()));
        assert_eq!(read_as(W::Seconds, &own, "3600"), Ok("\"PT1H\"".into()));
        assert_eq!(read_as(W::Seconds, &own, "1.0005"), Err("format"));
        assert_eq!(
            read_as(W::Milliseconds, &own, "250"),
            Ok("\"PT0.25S\"".into())
        );
        assert_eq!(read_as(W::Milliseconds, &own, "2.5"), Err("type"));
        assert_eq!(write(W::Seconds, &own, "\"PT1.5S\""), Ok("1.5".into()));
        assert_eq!(write(W::Seconds, &own, "\"PT1H\""), Ok("3600".into()));
        assert_eq!(
            write(W::Milliseconds, &own, "\"PT0.25S\""),
            Ok("250".into())
        );
        // Percentages as percent and as the fraction, every place kept.
        assert_eq!(read_as(W::Percent, &own, "85"), Ok("\"85%\"".into()));
        assert_eq!(read_as(W::Percent, &own, "12.25"), Ok("\"12.25%\"".into()));
        assert_eq!(
            read_as(W::DecimalFraction, &own, "0.85"),
            Ok("\"85%\"".into())
        );
        assert_eq!(
            read_as(W::DecimalFraction, &own, "0.1225"),
            Ok("\"12.25%\"".into())
        );
        assert_eq!(write(W::Percent, &own, "\"85%\""), Ok("85".into()));
        assert_eq!(
            write(W::DecimalFraction, &own, "\"85%\""),
            Ok("0.85".into())
        );
        // A time to the minute.
        assert_eq!(
            read_as(W::HoursMinutes, &own, "\"07:30\""),
            Ok("\"07:30:00\"".into())
        );
        assert_eq!(read_as(W::HoursMinutes, &own, "\"24:00\""), Err("format"));
        assert_eq!(read_as(W::HoursMinutes, &own, "\"7:30\""), Err("format"));
        assert_eq!(
            write(W::HoursMinutes, &own, "\"07:30:00\""),
            Ok("\"07:30\"".into())
        );
        assert_eq!(
            write(W::HoursMinutes, &own, "\"07:30:15\""),
            Err("hours_minutes")
        );
    }

    /// A standard type's parts are put together as the contract's JSON,
    /// a `Point` as GeoJSON's `[longitude, latitude]`, and taken apart
    /// again, each part under its member.
    #[test]
    fn parts_are_put_together_and_taken_apart() {
        let money = parts_read(
            "Money",
            &[
                ("amount".into(), serde_json::json!(1050)),
                ("currency".into(), serde_json::json!("gbp")),
            ],
        );
        assert_eq!(
            money,
            serde_json::json!({"amount": 1050, "currency": "gbp"})
        );
        let point = parts_read(
            "Point",
            &[
                ("latitude".into(), serde_json::json!(51.5)),
                ("longitude".into(), serde_json::json!(-0.125)),
            ],
        );
        assert_eq!(
            point,
            serde_json::json!({"type": "Point", "coordinates": [-0.125, 51.5]})
        );
        let spelled = [
            ("latitude".to_string(), "lat".to_string()),
            ("longitude".to_string(), "lng".to_string()),
        ];
        assert_eq!(
            parts_write("Point", &point, &spelled),
            vec![
                ("lat".to_string(), serde_json::json!(51.5)),
                ("lng".to_string(), serde_json::json!(-0.125))
            ]
        );
        assert_eq!(
            parts_write("Point", &serde_json::Value::Null, &spelled),
            vec![
                ("lat".to_string(), serde_json::Value::Null),
                ("lng".to_string(), serde_json::Value::Null)
            ]
        );
    }
}
