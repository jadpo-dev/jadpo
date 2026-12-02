//! Sending an email (area 16, "Email"; chunk 7.3): a delivery whose target
//! is [`jadpo_std::subscriber::Target::Email`] renders the email it was
//! handed whole, then sends the message through the connection `email:`
//! names, on the capability seam.
//!
//! [`message`] renders it: each of its templates' callables run by the
//! executor with its fields, each wrapped in the shared layout's with the
//! subject and the locale; its subject, its member in its domain's
//! language files, written in its locale; the address it is from; and
//! each `File` field read from its store as an attachment. The driver is
//! sent a record of [`jadpo_std::email::MESSAGE_FIELDS`].
//!
//! Jadpo's own magic-link email (chunk 7.3b) is written here instead of by
//! templates: its link and code made as it is sent
//! ([`crate::http::magic_links::mint`]), its lines in Jadpo's wording or
//! the application's (`jadpo: { }`), its body wrapped in the application's
//! layout when it has one, or in a plain document of Jadpo's. With
//! `magic_link: { email: }` (chunk 7.3b2) the application's own email is
//! filled from the link and the code instead and rendered as any of its
//! emails is.

use std::rc::Rc;

use jadpo_std::email::{
    ATTACHMENT, ATTACHMENT_FIELDS, BuiltinEmail, EmailPlan, EmailsPlan, MESSAGE, MESSAGE_FIELDS,
    MagicLinkEmailPlan, MailInput, PackageEmail, PrivacyNotice, PrivacyNoticePlan, Sender,
    escape_html,
};
use jadpo_value::Value;

use crate::files::{Done, read_whole};
use crate::{Ctx, Executor, FaultKind, Frame, Outcome};

/// The link's token and the code a sign-in email carries, which only a
/// host that catches mail in place of sending it is handed beside the
/// message, for `email.sent` (area 8, "In development and tests").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInSent {
    pub token: String,
    pub code: Option<String>,
    /// Whether the token is a data request's address check, read back as
    /// `SentEmail.privacy_token`, rather than a sign-in link's.
    pub privacy: bool,
}

/// The message `value`, an email emitted as `email`, is sent as, with the
/// sign-in email's token and code: or the outcome its delivery is settled
/// with when it can't be rendered.
pub async fn message(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    emails: &EmailsPlan,
    email: &EmailPlan,
    delivery: &crate::outbox::Delivery,
) -> Result<(Value, Option<SignInSent>), Outcome> {
    let value = &delivery.value;
    match &email.builtin {
        Some(BuiltinEmail::MagicLink(plan)) => {
            return magic_link(executor, ctx, emails, plan, value).await;
        }
        Some(BuiltinEmail::PrivacyAddressCheck(plan)) => {
            return Box::pin(privacy_address_check(executor, ctx, emails, plan, value)).await;
        }
        Some(BuiltinEmail::PrivacyNotice(plan)) => {
            return Box::pin(privacy_notice(executor, ctx, emails, plan, delivery)).await;
        }
        None => {}
    }
    if email.bulk {
        return Ok((
            Box::pin(bulk(executor, ctx, emails, email, value)).await?,
            None,
        ));
    }
    Ok((rendered(executor, ctx, emails, email, value).await?, None))
}

/// A bulk email (area 16, "Bulk mail"; chunk L2e), as it is sent: nothing
/// to an address that unsubscribed; otherwise rendered with its
/// unsubscribe link, from bulk mail's sender, and carrying the one-click
/// unsubscribe headers (RFC 8058).
async fn bulk(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    emails: &EmailsPlan,
    email: &EmailPlan,
    value: &Value,
) -> Result<Value, Outcome> {
    let Some(plan) = &emails.bulk else {
        return Err(defect(ctx, "a bulk email with no `bulk:` to send it"));
    };
    let Value::Record(record) = value else {
        return Err(defect(ctx, "an email that isn't a record"));
    };
    let Some(Value::Text(address)) = record.get("to") else {
        return Err(defect(ctx, "a bulk email with no address"));
    };
    let address = address.to_string();
    // An address that unsubscribed is sent nothing: its delivery is done.
    match crate::http::unsubscribe::unsubscribed(ctx, &plan.store, &address).await {
        Ok(true) => return Err(Outcome::Value(Value::Unit)),
        Ok(false) => {}
        Err("unavailable") => return Err(Outcome::Failed(Box::new(crate::unavailable()))),
        Err(what) => return Err(defect(ctx, what)),
    }
    let origin = match plan.origin.and_then(|at| ctx.setting(at)) {
        Some(Value::Text(origin)) => crate::http::signed::origin_of(origin),
        _ => None,
    };
    let Some(origin) = origin else {
        return Err(defect(
            ctx,
            "a bulk email whose origin setting has no value",
        ));
    };
    let ring = plan
        .key
        .and_then(|at| ctx.started().keys().get(at).cloned());
    let Some(token) = ring.and_then(|ring| crate::http::unsubscribe::token(&ring, &address)) else {
        return Err(Outcome::Failed(Box::new(crate::misconfigured())));
    };
    let link = format!("{origin}{}?token={token}", plan.link);
    let header = format!(
        "<{origin}/{}?token={token}>",
        jadpo_std::email::UNSUBSCRIBE_PATH.join("/")
    );
    // Its templates read the link after its fields.
    let mut given = (**record).clone();
    given.fields.push((
        Rc::from(jadpo_std::email::UNSUBSCRIBE_LINK),
        Value::text(&link),
    ));
    let given = Value::Record(Rc::new(given));
    let from = match &plan.from {
        Some(from) => Some(from),
        None => emails.from.as_ref(),
    };
    let message = rendered_from(executor, ctx, emails, email, &given, from).await?;
    let Value::Record(message) = message else {
        return Err(defect(ctx, "a message that isn't a record"));
    };
    let mut message = (*message).clone();
    message.fields.push((
        Rc::from(jadpo_std::email::LIST_UNSUBSCRIBE),
        Value::text(&header),
    ));
    message.fields.push((
        Rc::from(jadpo_std::email::LIST_UNSUBSCRIBE_POST),
        Value::text(jadpo_std::email::ONE_CLICK),
    ));
    Ok(Value::Record(Rc::new(message)))
}

/// Jadpo's own address-check email (area 15, "Self-service by email"), at
/// levels 1 to 3: its link made now, its lines worded in its locale, its
/// HTML and text wrapped in the application's layout or a plain document
/// of Jadpo's. A check used or replaced since sends nothing.
async fn privacy_address_check(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    emails: &EmailsPlan,
    plan: &jadpo_std::email::PrivacyAddressCheckEmailPlan,
    value: &Value,
) -> Result<(Value, Option<SignInSent>), Outcome> {
    let minted = match crate::http::privacy::mint(ctx, plan, value).await {
        Ok(Some(minted)) => minted,
        Ok(None) => return Err(Outcome::Value(Value::Unit)),
        Err("unavailable") => return Err(Outcome::Failed(Box::new(crate::unavailable()))),
        Err(what) => return Err(defect(ctx, what)),
    };
    let locale = match value {
        Value::Record(record) => record.get("locale").cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    let Value::Variant(chosen) = &locale else {
        return Err(defect(ctx, "an address-check email with no locale"));
    };
    let ordinal = chosen.ordinal;
    let tag = jadpo_std::LOCALES
        .get(ordinal as usize)
        .map_or("en-GB", |(_, tag)| *tag);
    let expires_in = match jadpo_value::present::duration_words(plan.expires_after_ms, tag) {
        Ok(words) => words,
        Err(fault) => return Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY))),
    };
    // The application's own email (level 4): its fields picked from
    // `PrivacyAddressCheckEmail`, filled now.
    if let Some(key) = &plan.own {
        let Some(own) = emails.email(key) else {
            return Err(defect(
                ctx,
                "an address-check email this build doesn't have",
            ));
        };
        let filled: Vec<(Rc<str>, Value)> = own
            .fields
            .iter()
            .map(|name| {
                let value = match name.as_str() {
                    "to" | "address" => Value::text(&minted.address),
                    "locale" => locale.clone(),
                    "confirm_link" => Value::text(&minted.link),
                    "expires_in" => Value::text(&expires_in),
                    _ => Value::None,
                };
                (Rc::from(name.as_str()), value)
            })
            .collect();
        let value = Value::record(&own.name, filled);
        let sent = SignInSent {
            token: minted.token.clone(),
            code: None,
            privacy: true,
        };
        return Ok((
            rendered(executor, ctx, emails, own, &value).await?,
            Some(sent),
        ));
    }
    let mut line = |key: &str, given: &[(&str, &str)]| -> Result<String, Outcome> {
        let Some(entry) = plan.message(key) else {
            return Err(defect(
                ctx,
                "an address-check email missing one of Jadpo's messages",
            ));
        };
        let args: Vec<Value> = entry
            .params
            .iter()
            .map(|param| {
                if param.name == jadpo_std::jadpo_text::APP_NAME {
                    return Value::text(&plan.app_name);
                }
                given
                    .iter()
                    .find(|(name, _)| *name == param.name)
                    .map_or(Value::None, |(_, text)| Value::text(text))
            })
            .collect();
        match jadpo_value::present::translate(entry, &locale, &args, &plan.locales) {
            Ok(Value::Text(text)) => Ok(text.to_string()),
            Ok(_) => Err(defect(ctx, "an address-check line that isn't text")),
            Err(fault) => Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY))),
        }
    };
    let subject = line("privacy_address_check_email", &[])?;
    let heading = line("privacy_address_check_heading", &[])?;
    let intro = line(
        "privacy_address_check_intro",
        &[("address", &minted.address)],
    )?;
    let button = line("privacy_address_check_button", &[])?;
    let expiry = line(
        "privacy_address_check_expiry_line",
        &[("expires_in", &expires_in)],
    )?;
    let ignore = line("privacy_address_check_ignore_line", &[])?;
    let rtl = matches!(
        jadpo_value::locale::direction(ordinal),
        Value::Variant(direction) if &*direction.name == jadpo_std::TextDirection::RightToLeft.name()
    );
    let direction = if rtl { "rtl" } else { "ltr" };
    let html = format!(
        "<div dir=\"{direction}\" style=\"max-width:480px;font-size:16px;line-height:1.5;\">\
<h1 style=\"margin:0 0 16px;font-size:24px;line-height:1.25;font-weight:600;\">{heading}</h1>\
<p style=\"margin:0 0 24px;\">{intro}</p>\
<p style=\"margin:0 0 24px;\"><a href=\"{link}\" style=\"display:inline-block;padding:12px 24px;border-radius:6px;background-color:#1f2937;color:#ffffff;font-weight:600;text-decoration:none;\">{button}</a></p>\
<p style=\"margin:0 0 8px;font-size:14px;\">{expiry}</p>\
<p style=\"margin:0;font-size:14px;\">{ignore}</p>\
</div>",
        heading = escape_html(&heading),
        intro = escape_html(&intro),
        link = escape_html(&minted.link),
        button = escape_html(&button),
        expiry = escape_html(&expiry),
        ignore = escape_html(&ignore),
    );
    let text = format!(
        "{heading}\n\n{intro}\n\n{button}: {link}\n\n{expiry}\n\n{ignore}\n",
        link = minted.link,
    );
    let subject_value = Value::text(&subject);
    let (html, text) = match (emails.layout_html, emails.layout_text) {
        (None, None) => (
            Value::text(&format!(
                "<!DOCTYPE html>\n<html lang=\"{tag}\" dir=\"{direction}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title></head><body style=\"margin:0;padding:24px;\">{html}</body></html>\n",
                title = escape_html(&subject),
            )),
            Value::text(&text),
        ),
        (layout_html, layout_text) => (
            wrap(executor, ctx, layout_html, html, &subject_value, &locale).await?,
            wrap(executor, ctx, layout_text, text, &subject_value, &locale).await?,
        ),
    };
    let from = sender(ctx, emails)?;
    let message = Value::record(
        MESSAGE,
        MESSAGE_FIELDS
            .iter()
            .zip([
                from,
                Value::text(&minted.address),
                subject_value,
                html,
                text,
                Value::List(Vec::new().into()),
            ])
            .map(|(name, value)| (Rc::from(*name), value))
            .collect(),
    );
    Ok((
        message,
        Some(SignInSent {
            token: minted.token,
            code: None,
            privacy: true,
        }),
    ))
}

/// What one of the privacy emails sent on an event says, read as it is
/// sent.
struct NoticeFields {
    address: String,
    locale: Value,
    tag: &'static str,
    ordinal: u32,
    /// The export's link and how long it works.
    download_link: Option<String>,
    expires_in: Option<String>,
    expires_at: Option<i64>,
    /// The erasure's cancel link and when it runs.
    cancel_link: Option<String>,
    erases_on: Option<String>,
    erases_at: Option<i64>,
    /// What was kept, as the email says it: each record's name and when
    /// its retention ends.
    kept: Vec<(String, String)>,
}

/// What `delivery`'s privacy email is written from; `None` when the
/// person can't be reached any more, and nothing is sent.
async fn notice_fields(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    plan: &PrivacyNoticePlan,
    delivery: &crate::outbox::Delivery,
) -> Result<Option<NoticeFields>, Outcome> {
    let program = executor.plan();
    let Some(events) = program.events() else {
        return Err(defect(ctx, "a privacy email in a build with no events"));
    };
    let Some(steps) = events.plan.privacy.as_ref() else {
        return Err(defect(ctx, "a privacy email with no `privacy:`"));
    };
    let outbox_row = (plan.notice == PrivacyNotice::ErasureCompleted).then_some(delivery.outbox);
    let value = &delivery.value;
    let Some(mail) = crate::http::privacy_steps::mail_for(ctx, steps, value, outbox_row).await?
    else {
        return Ok(None);
    };
    let field = |name: &str| match value {
        Value::Record(record) => record.get(name).cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    let text = |value: Value| match value {
        Value::Text(text) => Some(text.to_string()),
        _ => None,
    };
    let instant = |value: Value| match value {
        Value::Instant(at) => Some(at),
        _ => None,
    };
    let mut fields = NoticeFields {
        address: mail.address.clone(),
        locale: mail.locale.clone(),
        tag: mail.tag,
        ordinal: mail.ordinal,
        download_link: text(field("download_link")),
        expires_in: None,
        expires_at: instant(field("expires_at")),
        cancel_link: text(field("cancel_link")),
        erases_on: None,
        erases_at: instant(field("erases_at")),
        kept: Vec::new(),
    };
    match plan.notice {
        PrivacyNotice::ExportReady => {
            let keep = crate::http::privacy_steps::keep_ms(steps).unwrap_or_default();
            fields.expires_in = match jadpo_value::present::duration_words(keep, mail.tag) {
                Ok(words) => Some(words),
                Err(fault) => {
                    return Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY)));
                }
            };
        }
        PrivacyNotice::ErasureConfirmed => {
            fields.erases_on = match fields
                .erases_at
                .map(|at| crate::http::privacy_steps::date_words(at, mail.tag))
                .transpose()
            {
                Ok(words) => words,
                Err(fault) => {
                    return Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY)));
                }
            };
        }
        PrivacyNotice::ErasureCompleted => {
            for (entity, until) in &mail.kept {
                let Some(wording) = steps
                    .kept
                    .iter()
                    .find(|kept| kept.entity == *entity)
                    .map(|kept| &kept.wording)
                else {
                    continue;
                };
                let name = match jadpo_value::present::translate(
                    wording,
                    &mail.locale,
                    &[],
                    &plan.locales,
                ) {
                    Ok(Value::Text(name)) => name.to_string(),
                    Ok(_) => return Err(defect(ctx, "a kept record's wording that isn't text")),
                    Err(fault) => {
                        return Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY)));
                    }
                };
                let until = match crate::http::privacy_steps::date_words(*until, mail.tag) {
                    Ok(words) => words,
                    Err(fault) => {
                        return Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY)));
                    }
                };
                fields.kept.push((name, until));
            }
        }
    }
    Ok(Some(fields))
}

/// The records a completion email or its request holds, one per kind kept.
fn kept_values(kept: &[(String, String)]) -> Value {
    let records: Vec<Value> = kept
        .iter()
        .map(|(name, until)| {
            Value::record(
                jadpo_std::privacy::KEPT_RECORD,
                vec![
                    (Rc::from("name"), Value::text(name)),
                    (Rc::from("kept_until"), Value::text(until)),
                ],
            )
        })
        .collect();
    Value::List(records.into())
}

/// One of the privacy emails sent on an event (area 16, "Every built-in
/// email"): the application's own (level 4), or Jadpo's, its lines worded
/// in its locale and its HTML and text wrapped in the application's layout
/// or a plain document of Jadpo's (levels 1 to 3).
async fn privacy_notice(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    emails: &EmailsPlan,
    plan: &PrivacyNoticePlan,
    delivery: &crate::outbox::Delivery,
) -> Result<(Value, Option<SignInSent>), Outcome> {
    let Some(fields) = notice_fields(executor, ctx, plan, delivery).await? else {
        return Err(Outcome::Value(Value::Unit));
    };
    if let Some(key) = &plan.own {
        let Some(own) = emails.email(key) else {
            return Err(defect(ctx, "a privacy email this build doesn't have"));
        };
        let filled: Vec<(Rc<str>, Value)> = own
            .fields
            .iter()
            .map(|name| {
                let text =
                    |value: &Option<String>| value.as_deref().map_or(Value::None, Value::text);
                let value = match name.as_str() {
                    "to" | "address" => Value::text(&fields.address),
                    "locale" => fields.locale.clone(),
                    "download_link" => text(&fields.download_link),
                    "expires_in" => text(&fields.expires_in),
                    "cancel_link" => text(&fields.cancel_link),
                    "erases_on" => text(&fields.erases_on),
                    "kept" => kept_values(&fields.kept),
                    _ => Value::None,
                };
                (Rc::from(name.as_str()), value)
            })
            .collect();
        let value = Value::record(&own.name, filled);
        return Ok((rendered(executor, ctx, emails, own, &value).await?, None));
    }
    let locale = fields.locale.clone();
    let mut line = |key: &str, given: &[(&str, &str)]| -> Result<String, Outcome> {
        let Some(entry) = plan.message(key) else {
            return Err(defect(
                ctx,
                "a privacy email missing one of Jadpo's messages",
            ));
        };
        let args: Vec<Value> = entry
            .params
            .iter()
            .map(|param| {
                if param.name == jadpo_std::jadpo_text::APP_NAME {
                    return Value::text(&plan.app_name);
                }
                given
                    .iter()
                    .find(|(name, _)| *name == param.name)
                    .map_or(Value::None, |(_, text)| Value::text(text))
            })
            .collect();
        match jadpo_value::present::translate(entry, &locale, &args, &plan.locales) {
            Ok(Value::Text(text)) => Ok(text.to_string()),
            Ok(_) => Err(defect(ctx, "a privacy email's line that isn't text")),
            Err(fault) => Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY))),
        }
    };
    struct Lines {
        subject: String,
        heading: String,
        intro: String,
        button: Option<(String, String)>,
        after: Vec<String>,
        list: Vec<String>,
    }
    let lines = match plan.notice {
        PrivacyNotice::ExportReady => Lines {
            subject: line("privacy_export_email", &[])?,
            heading: line("privacy_export_heading", &[])?,
            intro: line("privacy_export_intro", &[])?,
            button: Some((
                line("privacy_export_button", &[])?,
                fields.download_link.clone().unwrap_or_default(),
            )),
            after: vec![
                line(
                    "privacy_export_expiry_line",
                    &[("expires_in", fields.expires_in.as_deref().unwrap_or(""))],
                )?,
                line("privacy_export_ignore_line", &[])?,
            ],
            list: Vec::new(),
        },
        PrivacyNotice::ErasureConfirmed => Lines {
            subject: line("privacy_erasure_confirmation_email", &[])?,
            heading: line("privacy_erasure_confirmation_heading", &[])?,
            intro: line(
                "privacy_erasure_confirmation_intro",
                &[("erases_on", fields.erases_on.as_deref().unwrap_or(""))],
            )?,
            button: Some((
                line("privacy_erasure_confirmation_button", &[])?,
                fields.cancel_link.clone().unwrap_or_default(),
            )),
            after: vec![line("privacy_erasure_confirmation_cancel_line", &[])?],
            list: Vec::new(),
        },
        PrivacyNotice::ErasureCompleted => {
            let mut list = Vec::new();
            for (name, until) in &fields.kept {
                list.push(line(
                    "privacy_erasure_completed_kept_line",
                    &[("name", name.as_str()), ("kept_until", until.as_str())],
                )?);
            }
            let after = if list.is_empty() {
                vec![line("privacy_erasure_completed_nothing_kept", &[])?]
            } else {
                vec![line("privacy_erasure_completed_kept_intro", &[])?]
            };
            Lines {
                subject: line("privacy_erasure_completed_email", &[])?,
                heading: line("privacy_erasure_completed_heading", &[])?,
                intro: line("privacy_erasure_completed_intro", &[])?,
                button: None,
                after,
                list,
            }
        }
    };
    let rtl = matches!(
        jadpo_value::locale::direction(fields.ordinal),
        Value::Variant(direction) if &*direction.name == jadpo_std::TextDirection::RightToLeft.name()
    );
    let direction = if rtl { "rtl" } else { "ltr" };
    let mut html = format!(
        "<div dir=\"{direction}\" style=\"max-width:480px;font-size:16px;line-height:1.5;\"><h1 style=\"margin:0 0 16px;font-size:24px;line-height:1.25;font-weight:600;\">{heading}</h1><p style=\"margin:0 0 24px;\">{intro}</p>",
        heading = escape_html(&lines.heading),
        intro = escape_html(&lines.intro),
    );
    let mut text = format!("{}\n\n{}\n\n", lines.heading, lines.intro);
    if let Some((button, link)) = &lines.button {
        html.push_str(&format!(
            "<p style=\"margin:0 0 24px;\"><a href=\"{link}\" style=\"display:inline-block;padding:12px 24px;border-radius:6px;background-color:#1f2937;color:#ffffff;font-weight:600;text-decoration:none;\">{button}</a></p>",
            link = escape_html(link),
            button = escape_html(button),
        ));
        text.push_str(&format!("{button}: {link}\n\n"));
    }
    for after in &lines.after {
        html.push_str(&format!(
            "<p style=\"margin:0 0 8px;font-size:14px;\">{}</p>",
            escape_html(after)
        ));
        text.push_str(after);
        text.push_str("\n\n");
    }
    if !lines.list.is_empty() {
        html.push_str("<ul style=\"margin:0;padding-inline-start:20px;font-size:14px;\">");
        for item in &lines.list {
            html.push_str(&format!("<li>{}</li>", escape_html(item)));
            text.push_str("- ");
            text.push_str(item);
            text.push('\n');
        }
        html.push_str("</ul>");
        text.push('\n');
    }
    html.push_str("</div>");
    let subject_value = Value::text(&lines.subject);
    let (html, text) = match (emails.layout_html, emails.layout_text) {
        (None, None) => (
            Value::text(&format!(
                "<!DOCTYPE html>\n<html lang=\"{tag}\" dir=\"{direction}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title></head><body style=\"margin:0;padding:24px;\">{html}</body></html>\n",
                tag = fields.tag,
                title = escape_html(&lines.subject),
            )),
            Value::text(&text),
        ),
        (layout_html, layout_text) => (
            wrap(executor, ctx, layout_html, html, &subject_value, &locale).await?,
            wrap(executor, ctx, layout_text, text, &subject_value, &locale).await?,
        ),
    };
    let from = sender(ctx, emails)?;
    let message = Value::record(
        MESSAGE,
        MESSAGE_FIELDS
            .iter()
            .zip([
                from,
                Value::text(&fields.address),
                subject_value,
                html,
                text,
                Value::List(Vec::new().into()),
            ])
            .map(|(name, value)| (Rc::from(*name), value))
            .collect(),
    );
    Ok((message, None))
}

/// The request a privacy email's own sending is given (area 16, "Built-in
/// emails", level 5): made now, or `None` when nothing is to be sent.
pub async fn privacy_request(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    event: &str,
    delivery: &crate::outbox::Delivery,
) -> Result<Option<Value>, Outcome> {
    let program = executor.plan();
    let Some(events) = program.events() else {
        return Err(defect(ctx, "a privacy email in a build with no events"));
    };
    let Some(email) = events.plan.emails.email(event) else {
        return Err(defect(ctx, "a privacy email this build doesn't have"));
    };
    let record = |fields: Vec<(&str, Value)>, name: &str| {
        Value::record(
            name,
            fields
                .into_iter()
                .map(|(field, value)| (Rc::from(field), value))
                .collect(),
        )
    };
    match email.builtin.as_ref() {
        Some(BuiltinEmail::PrivacyAddressCheck(plan)) => {
            let minted = match crate::http::privacy::mint(ctx, plan, &delivery.value).await {
                Ok(Some(minted)) => minted,
                Ok(None) => return Ok(None),
                Err("unavailable") => return Err(Outcome::Failed(Box::new(crate::unavailable()))),
                Err(what) => return Err(defect(ctx, what)),
            };
            let locale = match &delivery.value {
                Value::Record(record) => record.get("locale").cloned().unwrap_or(Value::None),
                _ => Value::None,
            };
            Ok(Some(record(
                vec![
                    ("address", Value::text(&minted.address)),
                    ("confirm_link", Value::text(&minted.link)),
                    ("expires_at", Value::Instant(minted.expires_at)),
                    ("locale", locale),
                ],
                jadpo_std::email::PRIVACY_ADDRESS_CHECK_REQUEST,
            )))
        }
        Some(BuiltinEmail::PrivacyNotice(plan)) => {
            let Some(fields) = notice_fields(executor, ctx, plan, delivery).await? else {
                return Ok(None);
            };
            let text = |value: &Option<String>| value.as_deref().map_or(Value::None, Value::text);
            let instant = |value: Option<i64>| value.map_or(Value::None, Value::Instant);
            Ok(Some(match plan.notice {
                PrivacyNotice::ExportReady => record(
                    vec![
                        ("address", Value::text(&fields.address)),
                        ("download_link", text(&fields.download_link)),
                        ("expires_at", instant(fields.expires_at)),
                        ("locale", fields.locale.clone()),
                    ],
                    plan.notice.request_type(),
                ),
                PrivacyNotice::ErasureConfirmed => record(
                    vec![
                        ("address", Value::text(&fields.address)),
                        ("erases_at", instant(fields.erases_at)),
                        ("cancel_link", text(&fields.cancel_link)),
                        ("locale", fields.locale.clone()),
                    ],
                    plan.notice.request_type(),
                ),
                PrivacyNotice::ErasureCompleted => record(
                    vec![
                        ("address", Value::text(&fields.address)),
                        ("kept", kept_values(&fields.kept)),
                        ("locale", fields.locale.clone()),
                    ],
                    plan.notice.request_type(),
                ),
            }))
        }
        _ => Err(defect(ctx, "a privacy email Jadpo doesn't write")),
    }
}

/// The message an email of the application's is sent as, rendered from
/// its templates, its subject and its attachments.
async fn rendered(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    emails: &EmailsPlan,
    email: &EmailPlan,
    value: &Value,
) -> Result<Value, Outcome> {
    rendered_from(executor, ctx, emails, email, value, emails.from.as_ref()).await
}

/// `value`, an email, rendered whole, from the address `from` gives.
async fn rendered_from(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    emails: &EmailsPlan,
    email: &EmailPlan,
    value: &Value,
    from: Option<&Sender>,
) -> Result<Value, Outcome> {
    let Value::Record(record) = value else {
        return Err(defect(ctx, "an email that isn't a record"));
    };
    let field = |name: &str| record.get(name).cloned().unwrap_or(Value::None);
    let args: Vec<Value> = email.fields.iter().map(|name| field(name)).collect();
    let locale = field("locale");
    let to = field("to");
    // Its subject, written in its locale.
    let subject = match (&email.subject, &emails.locales) {
        (Some(entry), Some(locales)) => {
            let given: Vec<Value> = entry
                .params
                .iter()
                .map(|param| field(&param.name))
                .collect();
            match jadpo_value::present::translate(entry, &locale, &given, locales) {
                Ok(text) => text,
                Err(fault) => return Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY))),
            }
        }
        _ => return Err(defect(ctx, "an email with no subject")),
    };
    let from = sender_of(ctx, from)?;
    let html = render(
        executor,
        ctx,
        email.html,
        emails.layout_html,
        &args,
        &subject,
        &locale,
    )
    .await?;
    let text = render(
        executor,
        ctx,
        email.text,
        emails.layout_text,
        &args,
        &subject,
        &locale,
    )
    .await?;
    // Each attachment, read whole from its store: a field's one file, or
    // each file its list, set or map holds, in order, numbered (chunk
    // B14); a file's bytes as they are.
    let mut attachments = Vec::new();
    for name in &email.attachments {
        let held = field(name);
        let several = matches!(held, Value::List(_) | Value::Set(_) | Value::Map(_));
        let mut files = Vec::new();
        attached_in(&held, &mut files);
        for (at, file) in files.into_iter().enumerate() {
            let named = if several {
                format!("{name}-{}", at + 1)
            } else {
                name.clone()
            };
            attachments.push(attachment(ctx, &named, &file).await?);
        }
    }
    Ok(Value::record(
        MESSAGE,
        MESSAGE_FIELDS
            .iter()
            .zip([
                from,
                to,
                subject,
                html,
                text,
                Value::List(attachments.into()),
            ])
            .map(|(name, value)| (Rc::from(*name), value))
            .collect(),
    ))
}

/// Each file `value`, an email's field, sends, in order: a `File` or a
/// file's bytes, or what a list, a set or a map's values hold, however
/// deep; `none` sends nothing.
fn attached_in(value: &Value, out: &mut Vec<Value>) {
    match value {
        Value::List(items) | Value::Set(items) => {
            items.iter().for_each(|item| attached_in(item, out));
        }
        Value::Map(map) => map.values().for_each(|item| attached_in(item, out)),
        Value::None => {}
        other => out.push(other.clone()),
    }
}

/// One attachment: `file`, a `File` read whole from its store or a file's
/// bytes as they are, named `name` and its type's extension when it has no
/// name of its own, so the recipient never sees any of its key. Bytes are
/// typed by what their first bytes say they are, or sent as
/// `application/octet-stream` under `name` alone.
async fn attachment(ctx: &mut Ctx<'_>, name: &str, file: &Value) -> Result<Value, Outcome> {
    let (file_name, content_type, content) = match file {
        Value::Bytes(bytes) => {
            let sniffed = jadpo_std::files::type_of(bytes, None, &[]);
            let media = sniffed.and_then(|variant| {
                jadpo_std::FILE_TYPES
                    .iter()
                    .find(|(name, _)| *name == variant)
                    .map(|(_, media)| *media)
            });
            let file_name = match sniffed.and_then(jadpo_std::files::extension) {
                Some(extension) => format!("{name}.{extension}"),
                None => name.to_string(),
            };
            (
                file_name,
                media.unwrap_or("application/octet-stream"),
                file.clone(),
            )
        }
        Value::Record(record) if crate::files::stored(file).is_some() => {
            let content = match Box::pin(read_whole(ctx, file)).await {
                Done::Value(bytes) => bytes,
                Done::Failed(failure) => return Err(Outcome::Failed(failure)),
                Done::Fault(kind) => return Err(Outcome::Fault(ctx.fault(kind, Frame::ENTRY))),
                Done::Broke(_) => return Err(defect(ctx, "an attachment's store refused a read")),
            };
            let content_type = record
                .get("type")
                .and_then(crate::files::media_type)
                .unwrap_or("application/octet-stream");
            let file_name = match (
                record.get("name"),
                record.get("type").and_then(crate::files::extension),
            ) {
                (Some(Value::Text(own)), _) => own.to_string(),
                (_, Some(extension)) => format!("{name}.{extension}"),
                (_, None) => name.to_string(),
            };
            (file_name, content_type, content)
        }
        _ => return Err(defect(ctx, "an attachment that isn't a stored file")),
    };
    Ok(Value::record(
        ATTACHMENT,
        ATTACHMENT_FIELDS
            .iter()
            .zip([Value::text(&file_name), Value::text(content_type), content])
            .map(|(name, value)| (Rc::from(*name), value))
            .collect(),
    ))
}

/// Who every email is from: `email: { from: }`.
fn sender(ctx: &mut Ctx<'_>, emails: &EmailsPlan) -> Result<Value, Outcome> {
    sender_of(ctx, emails.from.as_ref())
}

/// The address `from` gives.
fn sender_of(ctx: &mut Ctx<'_>, from: Option<&Sender>) -> Result<Value, Outcome> {
    match from {
        Some(Sender::Address(address)) => Ok(Value::text(address)),
        Some(Sender::Setting(at)) => match ctx.setting(*at).cloned() {
            Some(value) => Ok(value),
            None => Err(defect(ctx, "an email whose `from:` setting has no value")),
        },
        None => Err(defect(ctx, "an email with no `from:`")),
    }
}

/// Jadpo's own magic-link email (area 16, "Built-in emails", levels 1 to
/// 3), as it is sent: its link and code made now, its lines worded in its
/// locale, its HTML and text wrapped in the application's layout or a
/// plain document of Jadpo's. A request used or replaced since sends
/// nothing: the delivery succeeds with no message.
async fn magic_link(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    emails: &EmailsPlan,
    plan: &MagicLinkEmailPlan,
    value: &Value,
) -> Result<(Value, Option<SignInSent>), Outcome> {
    let minted = match crate::http::magic_links::mint(ctx, plan, value).await {
        Ok(Some(minted)) => minted,
        Ok(None) => return Err(Outcome::Value(Value::Unit)),
        Err("unavailable") => return Err(Outcome::Failed(Box::new(crate::unavailable()))),
        Err(what) => return Err(defect(ctx, what)),
    };
    let locale = match value {
        Value::Record(record) => record.get("locale").cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    let Value::Variant(chosen) = &locale else {
        return Err(defect(ctx, "a magic-link email with no locale"));
    };
    let ordinal = chosen.ordinal;
    let tag = jadpo_std::LOCALES
        .get(ordinal as usize)
        .map_or("en-GB", |(_, tag)| *tag);
    let expires_in = match jadpo_value::present::duration_words(plan.expires_after_ms, tag) {
        Ok(words) => words,
        Err(fault) => return Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY))),
    };
    // The application's own email (level 4): its fields picked from
    // `MagicLinkEmail`, filled now, and rendered as any of its emails is.
    if let Some(key) = &plan.own {
        let Some(own) = emails.email(key) else {
            return Err(defect(ctx, "a sign-in email this build doesn't have"));
        };
        let filled: Vec<(Rc<str>, Value)> = own
            .fields
            .iter()
            .map(|name| {
                let value = match name.as_str() {
                    "to" | "address" => Value::text(&minted.address),
                    "locale" => locale.clone(),
                    "sign_in_link" => Value::text(&minted.link),
                    "code" => Value::text(&minted.code),
                    "expires_in" => Value::text(&expires_in),
                    _ => Value::None,
                };
                (Rc::from(name.as_str()), value)
            })
            .collect();
        let value = Value::record(&own.name, filled);
        let sent = SignInSent {
            token: minted.token.clone(),
            code: Some(minted.code.clone()),
            privacy: false,
        };
        return Ok((
            rendered(executor, ctx, emails, own, &value).await?,
            Some(sent),
        ));
    }
    // Each line in the email's locale, given its fields and the
    // application's name.
    let mut line = |key: &str, given: &[(&str, &str)]| -> Result<String, Outcome> {
        let Some(entry) = plan.message(key) else {
            return Err(defect(
                ctx,
                "a magic-link email missing one of Jadpo's messages",
            ));
        };
        let args: Vec<Value> = entry
            .params
            .iter()
            .map(|param| {
                if param.name == jadpo_std::jadpo_text::APP_NAME {
                    return Value::text(&plan.app_name);
                }
                given
                    .iter()
                    .find(|(name, _)| *name == param.name)
                    .map_or(Value::None, |(_, text)| Value::text(text))
            })
            .collect();
        match jadpo_value::present::translate(entry, &locale, &args, &plan.locales) {
            Ok(Value::Text(text)) => Ok(text.to_string()),
            Ok(_) => Err(defect(ctx, "a magic-link line that isn't text")),
            Err(fault) => Err(Outcome::Fault(ctx.fault(fault.into(), Frame::ENTRY))),
        }
    };
    let subject = line("magic_link_email", &[])?;
    let heading = line("magic_link_heading", &[])?;
    let intro = line("magic_link_intro", &[("address", &minted.address)])?;
    let button = line("magic_link_button", &[])?;
    let code_line = line("magic_link_code_line", &[("code", &minted.code)])?;
    let expiry = line("magic_link_expiry_line", &[("expires_in", &expires_in)])?;
    let ignore = line("magic_link_ignore_line", &[])?;
    let rtl = matches!(
        jadpo_value::locale::direction(ordinal),
        Value::Variant(direction) if &*direction.name == jadpo_std::TextDirection::RightToLeft.name()
    );
    let direction = if rtl { "rtl" } else { "ltr" };
    // The code stands out in its line, set for reading aloud and copying.
    let code_html = escape_html(&code_line).replacen(
        &minted.code,
        &format!(
            "<strong style=\"font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:20px;letter-spacing:0.12em;font-variant-numeric:tabular-nums;white-space:nowrap;\">{}</strong>",
            minted.code
        ),
        1,
    );
    let html = format!(
        "<div dir=\"{direction}\" style=\"max-width:480px;font-size:16px;line-height:1.5;\">\
<h1 style=\"margin:0 0 16px;font-size:24px;line-height:1.25;font-weight:600;\">{heading}</h1>\
<p style=\"margin:0 0 24px;\">{intro}</p>\
<p style=\"margin:0 0 24px;\"><a href=\"{link}\" style=\"display:inline-block;padding:12px 24px;border-radius:6px;background-color:#1f2937;color:#ffffff;font-weight:600;text-decoration:none;\">{button}</a></p>\
<p style=\"margin:0 0 24px;\">{code_html}</p>\
<p style=\"margin:0 0 8px;font-size:14px;\">{expiry}</p>\
<p style=\"margin:0;font-size:14px;\">{ignore}</p>\
</div>",
        heading = escape_html(&heading),
        intro = escape_html(&intro),
        link = escape_html(&minted.link),
        button = escape_html(&button),
        expiry = escape_html(&expiry),
        ignore = escape_html(&ignore),
    );
    let text = format!(
        "{heading}\n\n{intro}\n\n{button}: {link}\n\n{code_line}\n\n{expiry}\n\n{ignore}\n",
        link = minted.link,
    );
    let subject_value = Value::text(&subject);
    let (html, text) = match (emails.layout_html, emails.layout_text) {
        (None, None) => (
            Value::text(&format!(
                "<!DOCTYPE html>\n<html lang=\"{tag}\" dir=\"{direction}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title></head><body style=\"margin:0;padding:24px;\">{html}</body></html>\n",
                title = escape_html(&subject),
            )),
            Value::text(&text),
        ),
        (layout_html, layout_text) => (
            wrap(executor, ctx, layout_html, html, &subject_value, &locale).await?,
            wrap(executor, ctx, layout_text, text, &subject_value, &locale).await?,
        ),
    };
    let from = sender(ctx, emails)?;
    let message = Value::record(
        MESSAGE,
        MESSAGE_FIELDS
            .iter()
            .zip([
                from,
                Value::text(&minted.address),
                subject_value,
                html,
                text,
                Value::List(Vec::new().into()),
            ])
            .map(|(name, value)| (Rc::from(*name), value))
            .collect(),
    );
    Ok((
        message,
        Some(SignInSent {
            token: minted.token,
            code: Some(minted.code),
            privacy: false,
        }),
    ))
}

/// `body` wrapped in the layout's callable, when it has one.
async fn wrap(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    layout: Option<u32>,
    body: String,
    subject: &Value,
    locale: &Value,
) -> Result<Value, Outcome> {
    let Some(layout) = layout else {
        return Ok(Value::text(&body));
    };
    match executor
        .run(
            ctx,
            layout,
            vec![Value::text(&body), subject.clone(), locale.clone()],
        )
        .await
    {
        Outcome::Value(text @ Value::Text(_)) => Ok(text),
        Outcome::Value(_) => Err(defect(ctx, "a layout that gave no text")),
        other => Err(other),
    }
}

/// One template's text, wrapped in its layout: `none` without the
/// template.
async fn render(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    template: Option<u32>,
    layout: Option<u32>,
    args: &[Value],
    subject: &Value,
    locale: &Value,
) -> Result<Value, Outcome> {
    let Some(template) = template else {
        return Ok(Value::None);
    };
    let body = match executor.run(ctx, template, args.to_vec()).await {
        Outcome::Value(text @ Value::Text(_)) => text,
        Outcome::Value(_) => return Err(defect(ctx, "a template that gave no text")),
        other => return Err(other),
    };
    let Some(layout) = layout else {
        return Ok(body);
    };
    match executor
        .run(ctx, layout, vec![body, subject.clone(), locale.clone()])
        .await
    {
        Outcome::Value(text @ Value::Text(_)) => Ok(text),
        Outcome::Value(_) => Err(defect(ctx, "a layout that gave no text")),
        other => Err(other),
    }
}

/// Sends `message` through the mail package connection `connection` names
/// (chunk 7.3c): its mapping builds the input of the package's operation
/// from the message as data, and the call goes as any provider call does,
/// with no key. A message whose attachments are over what the provider
/// accepts is refused before it goes out, as `message_rejected`; the
/// operation's failures the mapping names are an email's.
pub async fn send_package(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    connection: &str,
    plan: &PackageEmail,
    message: &Value,
) -> Outcome {
    let name = format!("{connection}.{}", jadpo_std::email::SEND);
    let rejected = |code: &str| Outcome::Failed(Box::new(crate::Failure::new(&name, code, code)));
    let program = executor.plan();
    let Some(providers) = program.providers else {
        return defect(ctx, "an email through a package this build doesn't have");
    };
    let field = |name: &str| match message {
        Value::Record(record) => record.get(name).cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    let attachments: Vec<Value> = match field("attachments") {
        Value::List(items) => items.to_vec(),
        _ => Vec::new(),
    };
    let total: u64 = attachments
        .iter()
        .map(|item| match item {
            Value::Record(record) => match record.get("content") {
                Some(Value::Bytes(bytes)) => bytes.len() as u64,
                _ => 0,
            },
            _ => 0,
        })
        .sum();
    if total > plan.attachments {
        return rejected(jadpo_std::email::MESSAGE_REJECTED);
    }
    let Some((_, op)) = providers.numbered(program.connections, plan.called) else {
        return defect(ctx, "an email package's operation this build doesn't have");
    };
    let Some(number) = op.input else {
        return defect(ctx, "an email package's operation that takes no input");
    };
    let built = mail_json(ctx, &plan.input, message, None);
    let Some(built) = built else {
        // A setting nothing gives: the connection is misconfigured.
        return Outcome::Failed(Box::new(crate::misconfigured()));
    };
    let text = built.to_string();
    let Some((json, numbers)) = jadpo_value::json::parse(text.as_bytes()) else {
        return defect(ctx, "an email package's input that isn't JSON");
    };
    let input = match crate::webhooks::read(program.json, number, &json, &numbers) {
        Ok(input) => input,
        Err(problems) => {
            let described: Vec<String> = problems
                .iter()
                .map(|problem| format!("{} {}", problem.field, problem.rule))
                .collect();
            return defect(
                ctx,
                &format!(
                    "`{connection}.{}`'s mapped input doesn't read: {}",
                    plan.operation,
                    described.join(", ")
                ),
            );
        }
    };
    // A part the message doesn't have, its HTML or text or an attachment's
    // media type, is left out of the provider's input rather than sent as
    // `null`, which a provider needn't take.
    let input = left_out_when_none(input);
    let site = crate::provider::whole_site(plan.called);
    let calling = crate::provider::Calling {
        plan: program,
        site: crate::provider::Site {
            call: &site,
            functions: &crate::receiving::NoFunctions,
            at: 0,
        },
    };
    let done = crate::provider::call(ctx, calling, Some(input)).await;
    match done {
        crate::provider::Done::Value(answer) => {
            let receipt = plan.receipt.as_ref().and_then(|path| {
                path.iter().try_fold(&answer, |at, name| match at {
                    Value::Record(record) => record.get(name),
                    _ => None,
                })
            });
            Outcome::Value(receipt.cloned().unwrap_or(Value::Unit))
        }
        crate::provider::Done::Failed(failure) => {
            match plan.failures.iter().find(|(code, _)| *code == failure.code) {
                Some((_, mapped)) => rejected(mapped),
                None => Outcome::Failed(failure),
            }
        }
        crate::provider::Done::Fault(kind) => Outcome::Fault(ctx.fault(kind, Frame::ENTRY)),
    }
}

/// `value` with every field that is `none`, in it or in the records it
/// holds, marked left out, so the provider's input never writes it.
pub(crate) fn left_out_when_none(value: Value) -> Value {
    match value {
        Value::Record(record) => {
            let mut record = (*record).clone();
            let mut omitted: Vec<u32> = record.omitted.as_deref().unwrap_or(&[]).to_vec();
            for (at, (_, field)) in record.fields.iter_mut().enumerate() {
                if *field == Value::None {
                    if let Ok(at) = u32::try_from(at)
                        && !omitted.contains(&at)
                    {
                        omitted.push(at);
                    }
                } else {
                    *field = left_out_when_none(std::mem::replace(field, Value::Unit));
                }
            }
            record.omitted = (!omitted.is_empty()).then(|| Rc::from(omitted));
            Value::Record(Rc::new(record))
        }
        Value::List(items) => Value::List(
            items
                .iter()
                .cloned()
                .map(left_out_when_none)
                .collect::<Vec<_>>()
                .into(),
        ),
        other => other,
    }
}

/// The JSON a mapping's input gives, from `message` and, inside `each:`,
/// the attachment `item`, each setting it reads as `ctx` reads it: `None`
/// when one has no value.
fn mail_json(
    ctx: &Ctx<'_>,
    input: &[(String, MailInput)],
    message: &Value,
    item: Option<&Value>,
) -> Option<serde_json::Value> {
    let part = |value: Option<&Value>, name: &str| match value {
        Some(Value::Record(record)) => record.get(name).cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    let mut members = serde_json::Map::new();
    for (name, mapped) in input {
        let json = match mapped {
            MailInput::Message(name) => plain_json(&part(Some(message), name)),
            MailInput::Item(name) => plain_json(&part(item, name)),
            MailInput::Text(text) => serde_json::Value::from(text.as_str()),
            MailInput::Int(n) => serde_json::Value::from(*n),
            MailInput::Bool(flag) => serde_json::Value::from(*flag),
            MailInput::Setting(at) => match ctx.setting(*at)? {
                Value::Text(text) => serde_json::Value::from(&**text),
                Value::Int(n) => serde_json::Value::from(*n),
                Value::Bool(flag) => serde_json::Value::from(*flag),
                _ => return None,
            },
            MailInput::Object(fields) => mail_json(ctx, fields, message, item)?,
            MailInput::Each(fields) => {
                let items = match part(Some(message), "attachments") {
                    Value::List(items) => items.to_vec(),
                    _ => Vec::new(),
                };
                serde_json::Value::Array(
                    items
                        .iter()
                        .map(|each| mail_json(ctx, fields, message, Some(each)))
                        .collect::<Option<Vec<_>>>()?,
                )
            }
        };
        members.insert(name.clone(), json);
    }
    Some(serde_json::Value::Object(members))
}

/// A part of the message as JSON: text as a string, bytes in base64, as
/// a `Bytes` field is read, and `none` as `null`.
fn plain_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Text(text) => serde_json::Value::from(&**text),
        Value::Bytes(bytes) => serde_json::Value::from(jadpo_value::encoding::to_base64(bytes)),
        _ => serde_json::Value::Null,
    }
}

/// A message a test's email connection caught, as `email.sent` lists it
/// (chunk 7.3c): a `SentEmail` of its address, sender, subject, HTML and
/// text, every link in it, its attachments' file names and, for the
/// sign-in email, its link's token and its code.
pub fn sent_email(message: &Value) -> Value {
    let field = |name: &str| match message {
        Value::Record(record) => record.get(name).cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    let text_of = |value: &Value| match value {
        Value::Text(text) => Some(text.to_string()),
        _ => None,
    };
    let html = field("html");
    let text = field("text");
    let mut links: Vec<String> = Vec::new();
    for found in text_of(&html)
        .map(|html| html_links(&html))
        .unwrap_or_default()
        .into_iter()
        .chain(
            text_of(&text)
                .map(|text| text_links(&text))
                .unwrap_or_default(),
        )
    {
        if !links.contains(&found) {
            links.push(found);
        }
    }
    let attachments: Vec<Value> = match field("attachments") {
        Value::List(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::Record(record) => record.get("name").cloned(),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Value::record(
        jadpo_std::email::SENT_EMAIL,
        jadpo_std::email::SENT_EMAIL_FIELDS
            .iter()
            .zip([
                field("to"),
                field("from"),
                field("subject"),
                html,
                text,
                Value::List(
                    links
                        .iter()
                        .map(|link| Value::text(link))
                        .collect::<Vec<_>>()
                        .into(),
                ),
                Value::List(attachments.into()),
                field(jadpo_std::email::SIGN_IN_TOKEN),
                field(jadpo_std::email::SIGN_IN_CODE),
                field(jadpo_std::email::PRIVACY_TOKEN),
                unsubscribe_token(&field(jadpo_std::email::LIST_UNSUBSCRIBE)),
            ])
            .map(|(name, value)| (Rc::from(*name), value))
            .collect(),
    )
}

/// The token a bulk email's `List-Unsubscribe` header carries, which a
/// route test posts to `POST /email/unsubscribe` (chunk L2e); `none` on
/// any other email.
fn unsubscribe_token(header: &Value) -> Value {
    let Value::Text(header) = header else {
        return Value::None;
    };
    header
        .trim_start_matches('<')
        .trim_end_matches('>')
        .split_once("?token=")
        .map_or(Value::None, |(_, token)| Value::text(token))
}

/// Every `href` in `html`, its character references read back, in order.
pub fn html_links(html: &str) -> Vec<String> {
    jadpo_std::email_health::html_links(html)
}

/// Every `http://` or `https://` address written in `text`, in order.
pub fn text_links(text: &str) -> Vec<String> {
    jadpo_std::email_health::text_links(text)
}

fn defect(ctx: &mut Ctx<'_>, what: &str) -> Outcome {
    Outcome::Fault(ctx.fault(FaultKind::Defect(what.to_string()), Frame::ENTRY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_in_html_and_text_is_found_once() {
        assert_eq!(
            html_links(
                "<a href=\"https://notes.example/sign-in?a=1&amp;b=2\">Sign in</a> <A HREF='https://notes.example/help'>Help</a> <a href=/x>x</a>"
            ),
            vec![
                "https://notes.example/sign-in?a=1&b=2",
                "https://notes.example/help",
                "/x"
            ]
        );
        assert_eq!(
            text_links(
                "Sign in: https://notes.example/sign-in?a=1&b=2.\nOr http://notes.example/help, later"
            ),
            vec![
                "https://notes.example/sign-in?a=1&b=2",
                "http://notes.example/help"
            ]
        );
        let message = Value::record(
            MESSAGE,
            MESSAGE_FIELDS
                .iter()
                .zip([
                    Value::text("hello@notes.example"),
                    Value::text("ana@example.test"),
                    Value::text("Welcome"),
                    Value::text("<a href=\"https://notes.example/a\">a</a>"),
                    Value::text("https://notes.example/a\nhttps://notes.example/b"),
                    Value::List(Vec::new().into()),
                ])
                .map(|(name, value)| (Rc::from(*name), value))
                .collect(),
        );
        let Value::Record(sent) = sent_email(&message) else {
            panic!("a record");
        };
        assert_eq!(
            sent.get("links"),
            Some(&Value::List(
                vec![
                    Value::text("https://notes.example/a"),
                    Value::text("https://notes.example/b")
                ]
                .into()
            ))
        );
        assert_eq!(sent.get("to"), Some(&Value::text("ana@example.test")));
    }
}
