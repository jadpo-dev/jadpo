//! Events published outward (area 12, "Where events travel"; area 16,
//! "Outgoing webhooks"): what a delivery of a chosen event hands the
//! `publishing` capability, and how it is signed.
//!
//! The runner makes each delivery's [`Published`] from its event: the
//! event's id, the type it is named by outside, its payload as the
//! contract's JSON inside [`jadpo_std::publishing::body`], and the trace
//! context of the work delivering it. The capability's call carries it as
//! a [`jadpo_std::publishing::PUBLISHED_EVENT`] record, which a test's
//! fake and `jadpo dev`'s log read and a `Driver.webhook` connection's
//! driver posts, signed as Standard Webhooks signs ([`signature`]), so a
//! Jadpo app receiving it with `SignatureScheme.standard_webhooks` accepts
//! it. It is sent under its id, the same on every attempt, so a receiver
//! that keeps ids keeps it once: a retry is safe.

use std::rc::Rc;

use jadpo_value::Value;

use crate::capability::{Call, Repeat};
use crate::outbox::{Delivery, Events};

/// One published event, as its delivery hands it over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    /// The event's id, its outbox row's, as a UUID's text.
    pub id: String,
    /// The type it is named by outside.
    pub type_name: String,
    /// Its whole body, [`jadpo_std::publishing::body`].
    pub body: String,
    /// The `traceparent` of the work delivering it.
    pub traceparent: Option<String>,
    /// When it stops being worth sending, in milliseconds since 1970: for
    /// a connection whose entry gives `expires_after:` (chunks WS4 and
    /// WS5), which an MQTT 5 broker is told as the message's expiry.
    pub expires_at: Option<i64>,
}

impl Published {
    /// What a capability's call is given.
    pub fn value(&self) -> Value {
        Value::record(
            jadpo_std::publishing::PUBLISHED_EVENT,
            vec![
                (Rc::from("id"), Value::text(&self.id)),
                (Rc::from("type"), Value::text(&self.type_name)),
                (Rc::from("body"), Value::text(&self.body)),
                (
                    Rc::from("traceparent"),
                    self.traceparent.as_deref().map_or(Value::None, Value::text),
                ),
                (
                    Rc::from("expires_at"),
                    self.expires_at.map_or(Value::None, Value::Int),
                ),
            ],
        )
    }

    /// What `value`, a call's input, holds: `None` for anything that isn't
    /// a published event.
    pub fn from_value(value: &Value) -> Option<Published> {
        let Value::Record(record) = value else {
            return None;
        };
        if &*record.ty != jadpo_std::publishing::PUBLISHED_EVENT {
            return None;
        }
        let text = |name: &str| match record.get(name) {
            Some(Value::Text(text)) => Some(text.to_string()),
            _ => None,
        };
        Some(Published {
            id: text("id")?,
            type_name: text("type")?,
            body: text("body")?,
            traceparent: text("traceparent"),
            expires_at: match record.get("expires_at") {
                Some(Value::Int(at)) => Some(*at),
                _ => None,
            },
        })
    }

    /// The call that publishes it through `connection`: sent again under
    /// its id while it may be, so it is keyed.
    pub fn call(&self, connection: &str) -> Call {
        Call::new(
            connection,
            jadpo_std::publishing::PUBLISH,
            self.value(),
            Repeat::Keyed,
        )
    }
}

/// The event `delivery` carries, published as `type_name`, delivered in
/// the trace `traceparent`; why not, never its values, when its payload
/// can't be written as its type is now.
pub fn published(
    events: &Events<'_>,
    delivery: &Delivery,
    type_name: &str,
    traceparent: Option<String>,
) -> Result<Published, String> {
    let data = if delivery.event == jadpo_std::audit::AUDIT_EVENT_KEY {
        crate::audit::published_data(&delivery.value)
            .ok_or_else(|| "an audit entry that isn't `AuditEntryRecorded`".to_string())?
    } else {
        let number = events
            .numbers
            .iter()
            .find(|known| known.key == delivery.event)
            .map(|known| known.number)
            .ok_or_else(|| "an event type this build doesn't declare".to_string())?;
        let codec = events
            .json
            .codec_of(number)
            .ok_or_else(|| "an event type the plan gave no codec".to_string())?;
        events.json.codecs.write_value(codec, &delivery.value)
    };
    let id = crate::read::uuid_text(&delivery.outbox);
    let body = jadpo_std::publishing::body(&id, type_name, &data);
    Ok(Published {
        id,
        type_name: type_name.to_string(),
        body,
        traceparent,
        expires_at: None,
    })
}

/// Publishes `published` through the package connection `connection`
/// names (chunk J5b): its mapping builds the input of the package's
/// operation from the event as data, and the call goes as any provider call
/// does, safe to send again whatever the operation says, since the message
/// carries the event's id. An answer ends the delivery; the provider's
/// failures are the delivery's, its kind deciding whether it is tried
/// again, as a subscriber's call's are.
pub async fn send_package(
    executor: &dyn crate::Executor,
    ctx: &mut crate::Ctx<'_>,
    connection: &str,
    plan: &jadpo_std::publishing::PackagePublish,
    published: &Published,
) -> crate::Outcome {
    use crate::{FaultKind, Frame, Outcome};
    let program = executor.plan();
    let defect = |ctx: &mut crate::Ctx<'_>, what: String| {
        Outcome::Fault(ctx.fault(FaultKind::Defect(what), Frame::ENTRY))
    };
    let Some(providers) = program.providers else {
        return defect(
            ctx,
            "an event published through a package this build doesn't have".into(),
        );
    };
    let Some((_, op)) = providers.numbered(program.connections, plan.called) else {
        return defect(
            ctx,
            "a publishing package's operation this build doesn't have".into(),
        );
    };
    let input = match op.input {
        None => None,
        Some(number) => {
            let message = jadpo_std::publishing::queue_message(
                &published.body,
                published.traceparent.as_deref(),
            );
            let Some(built) = input_json(ctx, &plan.input, published, &message) else {
                // A setting nothing gives: the connection is misconfigured.
                return Outcome::Failed(Box::new(crate::misconfigured()));
            };
            let text = built.to_string();
            let Some((json, numbers)) = jadpo_value::json::parse(text.as_bytes()) else {
                return defect(ctx, "a publishing package's input that isn't JSON".into());
            };
            match crate::webhooks::read(program.json, number, &json, &numbers) {
                Ok(input) => Some(crate::email::left_out_when_none(input)),
                Err(problems) => {
                    // By field and rule, never a value.
                    let described: Vec<String> = problems
                        .iter()
                        .map(|problem| format!("{} {}", problem.field, problem.rule))
                        .collect();
                    return defect(
                        ctx,
                        format!(
                            "`{connection}.{}`'s mapped input doesn't read: {}",
                            plan.operation,
                            described.join(", ")
                        ),
                    );
                }
            }
        }
    };
    let mut site = crate::provider::whole_site(plan.called);
    site.again = true;
    let calling = crate::provider::Calling {
        plan: program,
        site: crate::provider::Site {
            call: &site,
            functions: &crate::receiving::NoFunctions,
            at: 0,
        },
    };
    match crate::provider::call(ctx, calling, input).await {
        crate::provider::Done::Value(_) => Outcome::Value(Value::Unit),
        crate::provider::Done::Failed(failure) => Outcome::Failed(failure),
        crate::provider::Done::Fault(kind) => Outcome::Fault(ctx.fault(kind, Frame::ENTRY)),
    }
}

/// The JSON a publishing mapping's input gives for `published`, whose
/// message is `message`, each setting it reads as `ctx` reads it: `None`
/// when one has no value.
fn input_json(
    ctx: &crate::Ctx<'_>,
    input: &[(String, jadpo_std::publishing::PublishInput)],
    published: &Published,
    message: &str,
) -> Option<serde_json::Value> {
    use jadpo_std::publishing::{EventPart, PartForm, PublishInput};
    let mut members = serde_json::Map::new();
    for (name, mapped) in input {
        let json = match mapped {
            PublishInput::Event(part, form) => {
                let text = match part {
                    EventPart::Id => published.id.as_str(),
                    EventPart::Type => published.type_name.as_str(),
                    EventPart::Message => message,
                };
                match form {
                    PartForm::Text => serde_json::Value::from(text),
                    // Its UTF-8 bytes, which a `Bytes` field reads in
                    // Base64.
                    PartForm::Bytes => {
                        serde_json::Value::from(jadpo_value::encoding::to_base64(text.as_bytes()))
                    }
                }
            }
            PublishInput::Text(text) => serde_json::Value::from(text.as_str()),
            PublishInput::Int(n) => serde_json::Value::from(*n),
            PublishInput::Bool(flag) => serde_json::Value::from(*flag),
            PublishInput::Setting(at) => match ctx.setting(*at)? {
                Value::Text(text) => serde_json::Value::from(&**text),
                Value::Int(n) => serde_json::Value::from(*n),
                Value::Bool(flag) => serde_json::Value::from(*flag),
                _ => return None,
            },
            PublishInput::Object(fields) => input_json(ctx, fields, published, message)?,
            PublishInput::One(fields) => {
                serde_json::Value::Array(vec![input_json(ctx, fields, published, message)?])
            }
        };
        members.insert(name.clone(), json);
    }
    Some(serde_json::Value::Object(members))
}

/// The key a connection's `secret:` signs with: the Base64 after
/// Standard Webhooks' `whsec_`, or the secret's own bytes, as the webhooks
/// a Jadpo app receives are checked (area 11, "Receiving from outside").
pub fn signing_key(secret: &str) -> Vec<u8> {
    secret
        .strip_prefix("whsec_")
        .and_then(jadpo_value::encoding::from_base64)
        .filter(|bytes| !bytes.is_empty())
        .unwrap_or_else(|| secret.as_bytes().to_vec())
}

/// `webhook-signature`'s value for `body` sent with `id` at `seconds`
/// since 1970 under `key`: `v1,` and the Base64 of the HMAC-SHA-256 of
/// `<id>.<seconds>.<body>`.
pub fn signature(key: &[u8], id: &str, seconds: i64, body: &str) -> String {
    let seconds = seconds.to_string();
    let mac = jadpo_value::crypto::mac(
        key,
        &[
            id.as_bytes(),
            b".",
            seconds.as_bytes(),
            b".",
            body.as_bytes(),
        ],
    );
    format!("v1,{}", jadpo_value::encoding::to_base64(&mac))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes made for the test, never a key written in source.
    fn made(len: u8, from: u8) -> Vec<u8> {
        (0..len)
            .map(|at| at.wrapping_mul(37).wrapping_add(from))
            .collect()
    }

    #[test]
    fn a_whsec_secret_signs_with_its_decoded_bytes_and_any_other_with_its_own() {
        let raw = made(24, 3);
        let written = format!("whsec_{}", jadpo_value::encoding::to_base64(&raw));
        assert_eq!(signing_key(&written), raw);
        assert_eq!(signing_key("plain words"), b"plain words".to_vec());
        // `whsec_` with nothing after it is the secret's own bytes.
        assert_eq!(signing_key("whsec_"), b"whsec_".to_vec());
    }

    #[test]
    fn the_signature_is_the_hmac_of_id_time_and_body() {
        let key = made(32, 11);
        let signed = signature(&key, "msg", 1_700_000_000, "{}");
        let expected = jadpo_value::crypto::mac(&key, &[b"msg.1700000000.{}"]);
        assert_eq!(
            signed,
            format!("v1,{}", jadpo_value::encoding::to_base64(&expected))
        );
    }

    #[test]
    fn a_published_event_reads_back_from_its_value() {
        let published = Published {
            id: "0b9c".into(),
            type_name: "planning.TodoCompleted".into(),
            body: "{}".into(),
            traceparent: None,
            expires_at: Some(1_700_000_030_000),
        };
        assert_eq!(Published::from_value(&published.value()), Some(published));
        assert_eq!(Published::from_value(&Value::Unit), None);
    }
}
