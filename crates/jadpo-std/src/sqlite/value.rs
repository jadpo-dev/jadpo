//! A value as a D1 column holds it, and back (area 5, "Actions on D1").
//!
//! SQLite keeps a number, text or bytes, so each of PostgreSQL's types is
//! written in one form, which compares and sorts in SQL as the value does:
//!
//! | Type | Held as |
//! |---|---|
//! | `boolean` | an integer, 0 or 1 |
//! | `smallint`, `integer`, `bigint` | an integer |
//! | `uuid` | lower-case text with hyphens |
//! | `timestamptz` | UTC text to the millisecond, `2026-01-15T12:00:00.000Z` |
//! | `timestamp` | text to the millisecond, `2026-01-15T12:00:00.000` |
//! | `date` | text, `2026-01-15` |
//! | `time` | text to the microsecond, `12:00:00.000000` |
//! | `numeric` | its canonical text, `-12.50` |
//! | `jsonb`, `text` | text |
//! | `bytea` | bytes |
//! | an array | its items as JSON text, which `json_each` reads |
//!
//! An instant is rounded to the millisecond as `timestamptz(3)` rounds it.
//! A range, a vector and a geography have no form on D1 yet.

use crate::{SqlType, SqlValue};

/// A value as SQLite holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Stored {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// `stored` written out as SQLite reads it back, for a statement that
/// takes no parameters: a migration's batch (chunk Q20d).
pub fn literal(stored: &Stored) -> String {
    match stored {
        Stored::Null => "NULL".into(),
        // `-9223372036854775808` is read as a minus and a real.
        Stored::Integer(i64::MIN) => "(-9223372036854775807 - 1)".into(),
        Stored::Integer(n) => n.to_string(),
        Stored::Real(x) if x.is_nan() => "NULL".into(),
        Stored::Real(x) if x.is_infinite() => if *x > 0.0 { "9e999" } else { "-9e999" }.into(),
        Stored::Real(x) => format!("{x:?}"),
        Stored::Text(text) => format!("'{}'", text.replace('\'', "''")),
        Stored::Blob(bytes) => {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("X'{hex}'")
        }
    }
}

/// `value` as a D1 column holds it; why not, for a type D1 holds no form
/// of yet.
pub fn bind(value: &SqlValue) -> Result<Stored, String> {
    Ok(match value {
        SqlValue::Null(_) => Stored::Null,
        SqlValue::Bool(b) => Stored::Integer(i64::from(*b)),
        SqlValue::Int2(n) => Stored::Integer(i64::from(*n)),
        SqlValue::Int4(n) => Stored::Integer(i64::from(*n)),
        SqlValue::Int8(n) => Stored::Integer(*n),
        SqlValue::Numeric(text) | SqlValue::Text(text) | SqlValue::Json(text) => {
            Stored::Text(text.clone())
        }
        SqlValue::Bytes(bytes) => Stored::Blob(bytes.clone()),
        SqlValue::Uuid(bytes) => Stored::Text(uuid_text(bytes)),
        SqlValue::Timestamp(micros) => Stored::Text(instant_text(*micros)),
        SqlValue::LocalTimestamp(micros) => {
            let mut text = instant_text(*micros);
            text.pop();
            Stored::Text(text)
        }
        SqlValue::Date(day) => Stored::Text(date_text(*day)),
        SqlValue::Time(micros) => Stored::Text(time_text(*micros)),
        SqlValue::Float8(bits) => Stored::Real(f64::from_bits(*bits)),
        SqlValue::Array(_, items) => {
            let mut json = Vec::with_capacity(items.len());
            for item in items {
                json.push(match bind(item)? {
                    Stored::Null => serde_json::Value::Null,
                    Stored::Integer(n) => serde_json::Value::from(n),
                    Stored::Real(f) => serde_json::Value::from(f),
                    Stored::Text(text) => serde_json::Value::String(text),
                    Stored::Blob(_) => return Err("an array of bytes".into()),
                });
            }
            Stored::Text(serde_json::Value::Array(json).to_string())
        }
        SqlValue::Range { .. } => return Err("a range".into()),
        SqlValue::Vector(_) => return Err("a vector".into()),
        SqlValue::Geography(_) => return Err("a geography".into()),
    })
}

/// `stored`, read back as `ty`, or as what it holds when its type isn't
/// known; why not, when it can't be.
pub fn read(stored: Stored, ty: Option<SqlType>) -> Result<SqlValue, String> {
    let wrong = |what: &str| format!("{what} where a {ty:?} was expected");
    Ok(match (stored, ty) {
        (Stored::Null, ty) => SqlValue::Null(ty.unwrap_or(SqlType::Text)),
        (Stored::Integer(n), Some(SqlType::Bool)) => SqlValue::Bool(n != 0),
        (Stored::Integer(n), Some(SqlType::Int2)) => {
            SqlValue::Int2(i16::try_from(n).map_err(|_| wrong("an integer out of its range"))?)
        }
        (Stored::Integer(n), Some(SqlType::Int4)) => {
            SqlValue::Int4(i32::try_from(n).map_err(|_| wrong("an integer out of its range"))?)
        }
        (Stored::Integer(n), Some(SqlType::Int8) | None) => SqlValue::Int8(n),
        (Stored::Integer(n), Some(SqlType::Numeric)) => SqlValue::Numeric(n.to_string()),
        (Stored::Integer(n), Some(SqlType::Text)) => SqlValue::Text(n.to_string()),
        (Stored::Integer(n), Some(SqlType::Float8)) => SqlValue::Float8((n as f64).to_bits()),
        (Stored::Real(f), Some(SqlType::Float8) | None) => SqlValue::Float8(f.to_bits()),
        (Stored::Real(f), Some(SqlType::Numeric)) => SqlValue::Numeric(f.to_string()),
        (Stored::Text(text), Some(SqlType::Array(inner))) => {
            let items: Vec<serde_json::Value> =
                serde_json::from_str(&text).map_err(|_| wrong("text that isn't a JSON array"))?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let stored = match item {
                    serde_json::Value::Null => Stored::Null,
                    serde_json::Value::Bool(b) => Stored::Integer(i64::from(b)),
                    serde_json::Value::Number(n) => match n.as_i64() {
                        Some(n) => Stored::Integer(n),
                        None => Stored::Real(n.as_f64().unwrap_or(0.0)),
                    },
                    serde_json::Value::String(text) => Stored::Text(text),
                    other => Stored::Text(other.to_string()),
                };
                out.push(read(stored, Some(*inner))?);
            }
            SqlValue::Array(*inner, out)
        }
        (Stored::Text(text), Some(ty)) => match ty {
            SqlType::Text => SqlValue::Text(text),
            SqlType::Json => SqlValue::Json(text),
            SqlType::Numeric => SqlValue::Numeric(text),
            SqlType::Uuid => SqlValue::Uuid(parse_uuid(&text).ok_or_else(|| wrong("text"))?),
            SqlType::Timestamp => {
                SqlValue::Timestamp(parse_instant(&text).ok_or_else(|| wrong("text"))?)
            }
            SqlType::LocalTimestamp => {
                SqlValue::LocalTimestamp(parse_instant(&text).ok_or_else(|| wrong("text"))?)
            }
            SqlType::Date => SqlValue::Date(parse_date(&text).ok_or_else(|| wrong("text"))?),
            SqlType::Time => SqlValue::Time(parse_time(&text).ok_or_else(|| wrong("text"))?),
            SqlType::Int2 | SqlType::Int4 | SqlType::Int8 => {
                let n: i64 = text.parse().map_err(|_| wrong("text"))?;
                return read(Stored::Integer(n), Some(ty));
            }
            SqlType::Bool => SqlValue::Bool(text == "1" || text.eq_ignore_ascii_case("true")),
            _ => return Err(wrong("text")),
        },
        (Stored::Text(text), None) => SqlValue::Text(text),
        (Stored::Blob(bytes), Some(SqlType::Bytes) | None) => SqlValue::Bytes(bytes),
        (Stored::Blob(bytes), Some(SqlType::Uuid)) => {
            SqlValue::Uuid(<[u8; 16]>::try_from(bytes.as_slice()).map_err(|_| wrong("bytes"))?)
        }
        (Stored::Blob(bytes), Some(SqlType::Text)) => {
            SqlValue::Text(String::from_utf8(bytes).map_err(|_| wrong("bytes"))?)
        }
        (Stored::Integer(_), Some(_)) => return Err(wrong("an integer")),
        (Stored::Real(_), Some(_)) => return Err(wrong("a real")),
        (Stored::Blob(_), Some(_)) => return Err(wrong("bytes")),
    })
}

/// A UUID as lower-case text with hyphens.
pub fn uuid_text(bytes: &[u8; 16]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let part = |from: usize, to: usize| hex.get(from..to).unwrap_or_default();
    format!(
        "{}-{}-{}-{}-{}",
        part(0, 8),
        part(8, 12),
        part(12, 16),
        part(16, 20),
        part(20, 32)
    )
}

fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Microseconds since 1970 rounded to the millisecond as PostgreSQL's
/// `timestamptz(3)` rounds them, half to even, as UTC text:
/// `2026-01-15T12:00:00.000Z`.
pub fn instant_text(micros: i64) -> String {
    let millis = {
        let whole = micros.div_euclid(1000);
        let rest = micros.rem_euclid(1000);
        if rest > 500 || (rest == 500 && whole % 2 != 0) {
            whole + 1
        } else {
            whole
        }
    };
    let day = millis.div_euclid(86_400_000);
    let of_day = millis.rem_euclid(86_400_000);
    let (year, month, date) = crate::time::civil_date(i32::try_from(day).unwrap_or(0));
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3_600_000,
        of_day / 60_000 % 60,
        of_day / 1000 % 60,
        of_day % 1000
    )
}

/// An instant written as [`instant_text`] writes one, or as SQLite's own
/// `datetime()` does (`2026-01-15 12:00:00`), in microseconds since 1970.
pub fn parse_instant(text: &str) -> Option<i64> {
    let text = text.strip_suffix('Z').unwrap_or(text);
    let (date, time) = text.split_once(['T', ' '])?;
    let day = i64::from(parse_date(date)?);
    let micros = parse_time(time)?;
    day.checked_mul(86_400_000_000)?.checked_add(micros)
}

fn date_text(day: i32) -> String {
    let (year, month, date) = crate::time::civil_date(day);
    format!("{year:04}-{month:02}-{date:02}")
}

fn parse_date(text: &str) -> Option<i32> {
    let mut parts = text.splitn(3, '-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    crate::time::epoch_day(year, month, day)
}

fn time_text(micros: i64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:06}",
        micros / 3_600_000_000,
        micros / 60_000_000 % 60,
        micros / 1_000_000 % 60,
        micros % 1_000_000
    )
}

fn parse_time(text: &str) -> Option<i64> {
    let (clock, fraction) = text.split_once('.').unwrap_or((text, ""));
    let mut parts = clock.splitn(3, ':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next()?.parse().ok()?;
    let seconds: i64 = parts.next().unwrap_or("0").parse().ok()?;
    let mut micros: i64 = 0;
    let mut scale = 100_000;
    for digit in fraction.chars().take(6) {
        micros += i64::from(digit.to_digit(10)?) * scale;
        scale /= 10;
    }
    Some(((hours * 60 + minutes) * 60 + seconds) * 1_000_000 + micros)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_array_is_read_back_from_its_json() {
        let scopes = SqlValue::Array(
            SqlType::Text,
            vec![
                SqlValue::Text("read".into()),
                SqlValue::Text("write".into()),
            ],
        );
        let stored = bind(&scopes).unwrap();
        assert_eq!(read(stored, Some(SqlType::Text.array())).unwrap(), scopes);
    }

    #[test]
    fn an_instant_is_utc_text_to_the_millisecond() {
        // 2026-01-15T12:00:00Z
        let noon = 1_768_478_400_000_000;
        assert_eq!(instant_text(noon), "2026-01-15T12:00:00.000Z");
        assert_eq!(instant_text(noon + 1_499), "2026-01-15T12:00:00.001Z");
        assert_eq!(instant_text(noon + 1_500), "2026-01-15T12:00:00.002Z");
        assert_eq!(instant_text(noon + 2_500), "2026-01-15T12:00:00.002Z");
        assert_eq!(
            parse_instant("2026-01-15T12:00:00.001Z"),
            Some(noon + 1_000)
        );
        assert_eq!(parse_instant("2026-01-15 12:00:00"), Some(noon));
        assert_eq!(instant_text(-1_000), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn each_type_reads_back_as_it_was_bound() {
        let values = [
            SqlValue::Bool(true),
            SqlValue::Int2(-3),
            SqlValue::Int4(70_000),
            SqlValue::Int8(1 << 40),
            SqlValue::Numeric("-12.50".into()),
            SqlValue::Text("it's".into()),
            SqlValue::Bytes(vec![0, 255]),
            SqlValue::Uuid([0x6f; 16]),
            SqlValue::Timestamp(1_768_478_400_123_000),
            SqlValue::LocalTimestamp(1_768_478_400_123_000),
            SqlValue::Date(20_468),
            SqlValue::Time(43_200_000_001),
            SqlValue::Json("{\"a\":1}".into()),
        ];
        for value in values {
            let stored = bind(&value).unwrap();
            assert_eq!(read(stored, Some(value.ty())).unwrap(), value);
        }
    }

    #[test]
    fn an_array_is_json_text_and_a_vector_has_no_form() {
        assert_eq!(
            bind(&SqlValue::Array(
                SqlType::Uuid,
                vec![SqlValue::Uuid([0; 16]), SqlValue::Uuid([1; 16])]
            ))
            .unwrap(),
            Stored::Text(
                "[\"00000000-0000-0000-0000-000000000000\",\"01010101-0101-0101-0101-010101010101\"]"
                    .into()
            )
        );
        assert!(bind(&SqlValue::Vector(vec![1])).is_err());
    }
}
