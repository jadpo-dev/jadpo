//! A socket as a host keeps it between its events (area 7, "Where it
//! runs"; chunk WS3; docs/compiler-runtime.md §2.6, "WebSockets on
//! Workers"): what a Durable Object holds with each socket through
//! hibernation, so its messages, its checks and its `closed:` run as
//! natively once the object wakes, its caller among them. The caller's
//! value is kept as the runtime holds it, each `Value` tagged with its
//! variant, and read back only by the runtime: it is never sent, stored
//! or shown as its type, so no standard type's contract applies.

use jadpo_value::Value;

use super::{Kept, Opened, Socket};
use crate::http::Request;

/// `opened` as a host keeps it between its events, as JSON: what a Durable
/// Object holds with each socket through hibernation (chunk WS3), so its
/// messages, its checks and its `closed:` run as natively once the object
/// wakes. Its route is kept by its path, which each message is routed by
/// again, so a version deployed since answers them. `None` when its caller
/// holds a value no host keeps, which no principal's subject is.
pub fn keep(opened: &Opened) -> Option<serde_json::Value> {
    let caller = match opened.caller.0.as_deref() {
        Some(caller) => kept_caller(caller)?,
        None => serde_json::Value::Null,
    };
    let headers: Vec<serde_json::Value> = opened
        .request
        .headers
        .iter()
        .map(|(name, value)| serde_json::json!([name, value]))
        .collect();
    Some(serde_json::json!({
        "route": opened.route,
        "path": opened.request.path,
        "headers": headers,
        "address": opened.request.address,
        "on_open": opened.on_open,
        "on_close": opened.on_close,
        "id": opened.id,
        "caller": caller,
        "hears": opened.hears.as_deref().map(|(channel, key)| serde_json::json!([channel, key])),
    }))
}

/// The socket [`keep`] kept as `kept`; `None` when it isn't one.
pub fn kept(kept: &serde_json::Value) -> Option<Opened> {
    let text = |name: &str| kept.get(name)?.as_str().map(str::to_string);
    let flag = |name: &str| kept.get(name)?.as_bool();
    let headers = kept
        .get("headers")?
        .as_array()?
        .iter()
        .map(|pair| {
            let pair = pair.as_array()?;
            Some((
                pair.first()?.as_str()?.to_string(),
                pair.get(1)?.as_str()?.to_string(),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let caller = match kept.get("caller")? {
        serde_json::Value::Null => None,
        caller => Some(Box::new(caller_kept(caller)?)),
    };
    let hears = match kept.get("hears")? {
        serde_json::Value::Null => None,
        hears => {
            let pair = hears.as_array()?;
            Some(Box::new((
                pair.first()?.as_str()?.to_string(),
                pair.get(1)?.as_str()?.to_string(),
            )))
        }
    };
    Some(Opened {
        route: u32::try_from(kept.get("route")?.as_u64()?).ok()?,
        request: Request {
            method: "GET".to_string(),
            path: text("path")?,
            query: None,
            headers,
            body: Vec::new(),
            address: match kept.get("address")? {
                serde_json::Value::Null => None,
                address => Some(address.as_str()?.to_string()),
            },
            too_large: false,
            stream: None,
            socket: Socket::Message,
        },
        on_open: flag("on_open")?,
        on_close: flag("on_close")?,
        id: text("id")?,
        caller: Kept(caller),
        hears,
    })
}

/// `caller` as JSON, for [`keep`].
fn kept_caller(caller: &crate::Caller) -> Option<serde_json::Value> {
    Some(serde_json::json!({
        "value": kept_value(&caller.value)?,
        "key": caller.key,
        "session": caller.session.map(|id| crate::uuid_text(&id)),
        "sign_in": caller.sign_in,
        "multi_factor": caller.multi_factor,
        "scopes": caller.scopes,
    }))
}

/// The caller [`kept_caller`] kept.
fn caller_kept(kept: &serde_json::Value) -> Option<crate::Caller> {
    let texts = |value: &serde_json::Value| -> Option<Option<String>> {
        match value {
            serde_json::Value::Null => Some(None),
            value => Some(Some(value.as_str()?.to_string())),
        }
    };
    let session = match texts(kept.get("session")?)? {
        None => None,
        Some(id) => {
            let hex: String = id.chars().filter(|c| *c != '-').collect();
            let mut bytes = [0u8; 16];
            if hex.len() != 32 {
                return None;
            }
            for (at, byte) in bytes.iter_mut().enumerate() {
                *byte = u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok()?;
            }
            Some(bytes)
        }
    };
    let scopes = match kept.get("scopes")? {
        serde_json::Value::Null => None,
        scopes => Some(
            scopes
                .as_array()?
                .iter()
                .map(|scope| scope.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()?,
        ),
    };
    Some(crate::Caller {
        value: value_kept(kept.get("value")?)?,
        key: kept.get("key")?.as_str()?.to_string(),
        session,
        sign_in: texts(kept.get("sign_in")?)?,
        multi_factor: kept.get("multi_factor")?.as_bool()?,
        scopes,
    })
}

/// `value` as JSON that says what it is, for a caller's value: a
/// principal, its id and its subject. `None` for what a subject never is:
/// a decimal, a zoned instant, money, a quantity, a percentage, a set, a
/// map, a secret or a key.
fn kept_value(value: &Value) -> Option<serde_json::Value> {
    use serde_json::json;
    let fields = |fields: &[(std::rc::Rc<str>, Value)]| -> Option<serde_json::Value> {
        fields
            .iter()
            .map(|(name, value)| Some(json!([&**name, kept_value(value)?])))
            .collect::<Option<Vec<_>>>()
            .map(serde_json::Value::Array)
    };
    Some(match value {
        Value::Unit => json!(["unit"]),
        Value::None => json!(["none"]),
        Value::Bool(flag) => json!(["bool", flag]),
        Value::Int(number) => json!(["int", number]),
        Value::Text(text) => json!(["text", &**text]),
        Value::Bytes(bytes) => json!(["bytes", jadpo_value::encoding::to_base64(bytes)]),
        Value::Uuid(id) => json!(["uuid", &**id]),
        Value::Instant(at) => json!(["instant", at]),
        Value::Date(day) => json!(["date", day]),
        Value::Duration(millis) => json!(["duration", millis]),
        Value::List(items) => json!([
            "list",
            items.iter().map(kept_value).collect::<Option<Vec<_>>>()?
        ]),
        Value::Record(record) => json!(["record", &*record.ty, fields(&record.fields)?]),
        Value::Variant(variant) => json!([
            "variant",
            &*variant.ty,
            variant.ordinal,
            &*variant.name,
            fields(&variant.fields)?
        ]),
        _ => return None,
    })
}

/// The value [`kept_value`] kept.
fn value_kept(kept: &serde_json::Value) -> Option<Value> {
    let parts = kept.as_array()?;
    let part = |at: usize| parts.get(at);
    let fields = |at: usize| -> Option<Vec<(std::rc::Rc<str>, Value)>> {
        part(at)?
            .as_array()?
            .iter()
            .map(|pair| {
                let pair = pair.as_array()?;
                Some((
                    std::rc::Rc::from(pair.first()?.as_str()?),
                    value_kept(pair.get(1)?)?,
                ))
            })
            .collect()
    };
    Some(match part(0)?.as_str()? {
        "unit" => Value::Unit,
        "none" => Value::None,
        "bool" => Value::Bool(part(1)?.as_bool()?),
        "int" => Value::Int(part(1)?.as_i64()?),
        "text" => Value::text(part(1)?.as_str()?),
        "bytes" => Value::Bytes(jadpo_value::encoding::from_base64(part(1)?.as_str()?)?.into()),
        "uuid" => Value::uuid(part(1)?.as_str()?),
        "instant" => Value::Instant(part(1)?.as_i64()?),
        "date" => Value::Date(i32::try_from(part(1)?.as_i64()?).ok()?),
        "duration" => Value::Duration(part(1)?.as_i64()?),
        "list" => Value::List(
            part(1)?
                .as_array()?
                .iter()
                .map(value_kept)
                .collect::<Option<Vec<_>>>()?
                .into(),
        ),
        "record" => Value::record(part(1)?.as_str()?, fields(2)?),
        "variant" => Value::variant(
            part(1)?.as_str()?,
            u32::try_from(part(2)?.as_u64()?).ok()?,
            part(3)?.as_str()?,
            fields(4)?,
        ),
        _ => return None,
    })
}
