//! What a phone number is (area 19, "Phone numbers"; chunk T10): each
//! `phones` operation over `jadpo_std::standard::phones`, by
//! libphonenumber's data. A `PhoneNumber` is always valid, so none fails.

use jadpo_std::standard::phones;

use crate::{Fault, Value};

/// The number's E.164 text.
fn text(number: &Value) -> Result<&str, Fault> {
    match number {
        Value::Text(text) => Ok(text),
        _ => Err(Fault::Shape),
    }
}

/// A variant of standard enum `ty` by its name.
fn variant(ty: &str, name: &str) -> Result<Value, Fault> {
    let ordinal = jadpo_std::variant_ordinal(ty, name).ok_or(Fault::Shape)?;
    Ok(Value::variant(ty, ordinal, name, Vec::new()))
}

/// `phones.calling_code(number)`: `+44`.
pub fn calling_code(number: &Value) -> Result<Value, Fault> {
    let code = phones::calling_code(text(number)?).ok_or(Fault::Shape)?;
    Ok(Value::text(&code))
}

/// `phones.region(number)`: the `Country` libphonenumber assigns it,
/// `none` for a non-geographic number.
pub fn region(number: &Value) -> Result<Value, Fault> {
    match phones::region_code(text(number)?) {
        Some(code) => variant(
            jadpo_std::standard::places::COUNTRY,
            &code.to_ascii_lowercase(),
        ),
        None => Ok(Value::None),
    }
}

/// `phones.kind(number)`: its `PhoneKind`.
pub fn kind(number: &Value) -> Result<Value, Fault> {
    let kind = phones::kind(text(number)?).ok_or(Fault::Shape)?;
    variant(phones::PHONE_KIND, kind)
}
