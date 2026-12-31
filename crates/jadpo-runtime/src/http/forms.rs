//! What a page asks for (area 22, "Forms"; chunk PG6b): the answers someone
//! gives, read and drawn, and a journey's form, one step at a time. It needs
//! no script. The server keeps nothing between steps: what was answered goes
//! to the page and comes back with the next step, so a form left half done
//! leaves nothing behind.

use jadpo_std::files::shown_size;
use jadpo_std::http::{Codec, CodecId};
use jadpo_std::pages::{
    Asks, Control, PageAgreed, PageBasket, PageChecked, PageChoices, PageField, PageFile, PageForm,
    PageSegment, PageStep,
};
use jadpo_std::translation::TranslationEntry;
use jadpo_std::{HttpMethod, LocalePlan, Num, email::escape_html};
use jadpo_value::json::Path;
use jadpo_value::{Money, Rounding, Value, money};

use super::fields;
use super::look::Sites;
use super::pages::{
    Body, CSRF, Cache, ELSEWHERE, KEY, alert, called, field, finish, message, tag, translated, why,
};
use super::photo;
use super::sent_files::{self, Held, Posted, Unkept, file};
use super::trie::Found;
use super::{
    App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, ROUTE_NOT_FOUND, Request, Response,
    identity, limited_request, once_by_address, runtime_failure,
};
use crate::{Ctx, Executor};

/// The step whose answers are being sent; [`CHECK`] where they are checked.
const STEP: &str = "_step";
/// Which way to go: [`NEXT`], [`BACK`], [`SEND`], or [`CHANGE`] and the
/// answer to go back to.
pub(super) const GO: &str = "_go";
/// Whether the answers have all been checked once, so a changed one goes
/// straight back to checking.
const CHECKED: &str = "_checked";

/// The start of the name something agreed to is sent under.
const AGREED: &str = "_agreed.";

const CHECK: &str = "_check";
const NEXT: &str = "next";
const BACK: &str = "back";
const SEND: &str = "send";
const CHANGE: &str = "change.";

/// What ends a question asked as several choices.
const FIELDSET_END: &str = "</fieldset>";

/// What a form's own buttons are held in, side by side.
pub(super) const BUTTONS: &str = "<div class=\"buttons\">";

/// More choices than this are a list that opens, rather than all shown.
const SHOWN: usize = 7;
/// Names no longer than this are small buttons side by side, such as sizes,
/// and there may be this many of those.
const BRIEF: usize = 12;
const BRIEF_SHOWN: usize = 16;

/// Whose words a page is drawn in.
#[derive(Clone, Copy)]
pub(super) struct Reader<'a> {
    pub app: &'a App<'a>,
    pub locale: u32,
    pub plan: &'a LocalePlan,
}

/// What was answered, by field, as it was sent, and what is known of the
/// files among it: an answer that is one is its slot's token.
#[derive(Clone, Debug, Default)]
pub(super) struct Answers(Vec<(String, String)>, Files);

/// The files that wait, and why any other wasn't taken.
#[derive(Clone, Debug, Default)]
struct Files {
    held: Vec<Held>,
    unkept: Vec<(String, Unkept)>,
}

impl Answers {
    /// The answers to `fields` in what a form sent; a browser sends a line's
    /// end as two characters, which count as one.
    pub fn of<'f>(sent: &[(String, String)], fields: impl Iterator<Item = &'f PageField>) -> Self {
        Answers(
            fields
                .flat_map(|asked| {
                    if several(asked) {
                        return picks(sent, &asked.name);
                    }
                    if matches!(asked.asks, Asks::Dates) {
                        let ends = fields::ENDS.map(|end| format!("{}.{end}", asked.name));
                        let given = |end: String| {
                            let (_, value) = sent.iter().find(|(name, _)| *name == end)?;
                            Some((end, value.clone()))
                        };
                        return ends.into_iter().filter_map(given).collect();
                    }
                    sent.iter()
                        .find(|(name, _)| *name == asked.name)
                        .map(|(name, value)| (name.clone(), value.replace("\r\n", "\n")))
                        .map(|(name, value)| match asked.shown_as {
                            // As it may be read out, or pasted from.
                            Some(Control::Code) => (name, value.split_whitespace().collect()),
                            _ => (name, value),
                        })
                        .filter(|(_, value)| !(asked.open && asked.default.as_ref() == Some(value)))
                        .into_iter()
                        .collect()
                })
                .collect(),
            Files::default(),
        )
    }

    /// The answers to `fields` that the address of `request` gives, of those
    /// it `may`: what the row someone came from had chosen.
    pub fn chosen<'f>(
        request: &Request,
        may: &[String],
        fields: impl Iterator<Item = &'f PageField>,
    ) -> Self {
        let mut sent = super::pages::pairs(request.query.as_deref().unwrap_or_default());
        sent.retain(|(name, value)| !value.is_empty() && may.contains(name));
        Answers::of(&sent, fields)
    }

    /// These, and what `starting` has for anything they don't answer.
    pub fn over(mut self, starting: Answers) -> Self {
        for (name, value) in starting.0 {
            if !self.0.iter().any(|(held, _)| *held == name) {
                self.0.push((name, value));
            }
        }
        self
    }

    /// The answers to `fields` in what a form was `posted` with.
    pub fn posted<'f>(posted: &Posted, fields: impl Iterator<Item = &'f PageField>) -> Self {
        let files = Files {
            held: posted.held.clone(),
            unkept: posted.unkept.clone(),
        };
        Answers(Answers::of(&posted.fields, fields).0, files)
    }

    /// The file that waits for `name`.
    fn held(&self, name: &str) -> Option<&Held> {
        self.1
            .held
            .iter()
            .find(|held| held.asked == name && held.token == self.get(name))
    }

    fn unkept(&self, name: &str) -> Option<Unkept> {
        let mut found = self.1.unkept.iter();
        found.find(|(held, _)| held == name).map(|(_, why)| *why)
    }

    /// `answer` to `name` as a page holds it: never a file's token.
    fn drawn<'a>(&'a self, name: &str, answer: &'a str) -> &'a str {
        self.held(name).map_or(answer, |held| &held.sealed)
    }

    /// What `fields` start as, for a button on the record or the row that was
    /// `sent`.
    pub fn starting(fields: &[PageField], sent: &serde_json::Value, listed: &Listed) -> Self {
        let text = super::listing::text;
        let mut out = Vec::new();
        for asked in fields {
            let held = asked.starts_as.as_ref().and_then(|held| sent.get(held));
            let name = &asked.name;
            if starts_first(asked) {
                let mut found = choices_of(listed, name).iter();
                out.extend(
                    found
                        .find(|one| !one.gone)
                        .map(|one| (name.clone(), one.id.clone())),
                );
                continue;
            }
            match held {
                None | Some(serde_json::Value::Null) => {}
                Some(serde_json::Value::Array(all)) => {
                    let ticked = all.iter().map(|one| format!("{name}.{}", text(one)));
                    out.extend(ticked.map(|name| (name, "1".to_string())));
                }
                Some(serde_json::Value::Object(ends)) => {
                    let ends = ends.iter();
                    out.extend(ends.map(|(end, held)| (format!("{name}.{end}"), text(held))));
                }
                Some(serde_json::Value::Bool(held)) => {
                    let held = if *held { "yes" } else { "no" };
                    out.push((name.clone(), held.to_string()));
                }
                Some(held) => out.push((name.clone(), text(held))),
            }
        }
        Answers(out, Files::default())
    }

    /// The answer to `name`, without the space around it; empty when there
    /// is none.
    pub fn get(&self, name: &str) -> &str {
        self.0
            .iter()
            .find(|(held, _)| held == name)
            .map_or("", |(_, value)| value.trim())
    }

    /// How many of `fields` have an answer.
    pub fn given(&self, fields: &[PageField]) -> usize {
        fields
            .iter()
            .filter(|asked| {
                let name = &asked.name;
                !self.get(name).is_empty() || self.picked(name).next().is_some()
            })
            .count()
    }

    /// What was picked for `name`, which takes several, and how many of
    /// each, in the order it was picked.
    pub fn picked<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.0.iter().filter_map(move |(held, count)| {
            Some((held.strip_prefix(name)?.strip_prefix('.')?, count.as_str()))
        })
    }

    /// Adds one more of what `go` names, or takes it away; whether `go` is
    /// one that does.
    pub fn change(&mut self, go: &str) -> bool {
        if let Some(held) = go.strip_prefix(REMOVE) {
            self.0.retain(|(name, _)| name != held);
            self.1.unkept.retain(|(name, _)| name != held);
            return true;
        }
        let Some(held) = go.strip_prefix(ADD) else {
            return false;
        };
        match self.0.iter_mut().find(|(name, _)| name == held) {
            Some((_, count)) => {
                if let Ok(many) = count.parse::<u32>() {
                    *count = many.saturating_add(1).to_string();
                }
            }
            None => self.0.push((held.to_string(), "1".to_string())),
        }
        true
    }

    /// Every answer, by the name it is sent under.
    fn all<'a>(&'a self, asked: &'a PageField) -> impl Iterator<Item = &'a (String, String)> {
        self.0.iter().filter(|(held, _)| {
            held.strip_prefix(asked.name.as_str())
                .is_some_and(|rest| rest.is_empty() || (parted(asked) && rest.starts_with('.')))
        })
    }
}

/// What a press in a basket adds to or takes from, by the name its count is
/// sent under.
const ADD: &str = "add:";
pub(super) const REMOVE: &str = "remove:";

/// The most different things one answer holds: far more than anybody picks,
/// and few enough to draw.
const PICKED: usize = 200;

/// What lists the choices for `asked`, when a route does.
fn chosen_from(asked: &PageField) -> Option<&PageChoices> {
    match &asked.asks {
        Asks::Record(choices) => Some(choices),
        Asks::Several(of) => match of.as_ref() {
            Asks::Record(choices) => Some(choices),
            _ => None,
        },
        Asks::Basket(basket) => Some(&basket.choices),
        _ => None,
    }
}

/// Whether `asked` starts as the first of what it is chosen from.
pub(super) fn starts_first(asked: &PageField) -> bool {
    matches!(&asked.asks, Asks::Record(choices) if choices.first)
}

/// The answers that what `asked` is chosen from depends on.
fn given(asked: &PageField) -> &[String] {
    chosen_from(asked).map_or(&[], |choices| &choices.given)
}

/// Whether what one of `fields` is chosen from depends on another's answer.
pub(super) fn depends(fields: &[PageField]) -> bool {
    fields.iter().any(|asked| !given(asked).is_empty())
}

/// Whether something answered for `asked` isn't there to choose any more.
fn gone(asked: &PageField, answers: &Answers, listed: &Listed) -> bool {
    let there = choices_of(listed, &asked.name);
    let gone = |id: &str, count: &str| {
        !there
            .iter()
            .any(|choice| choice.id == id && !choice.gone && !choice.lacks(count))
    };
    let answer = answers.get(&asked.name);
    match &asked.asks {
        Asks::Record(_) => !answer.is_empty() && gone(answer, "1"),
        Asks::Several(of) if matches!(**of, Asks::Record(_)) => {
            answers.picked(&asked.name).any(|(id, _)| gone(id, "1"))
        }
        Asks::Basket(_) => {
            let mut picked = answers.picked(&asked.name);
            picked.any(|(id, count)| gone(id, count))
        }
        _ => false,
    }
}

pub(super) fn several(asked: &PageField) -> bool {
    matches!(asked.asks, Asks::Several(_) | Asks::Basket(_))
}

/// What a form sent for `name`, each once. A count of none, or one that was
/// cleared, takes it out.
fn picks(sent: &[(String, String)], name: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (held, value) in sent {
        let value = value.trim();
        let id = held
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('.'));
        if id.is_some_and(|id| !id.is_empty())
            && !value.is_empty()
            && value.parse::<i64>() != Ok(0)
            && out.len() < PICKED
            && !out.iter().any(|(known, _)| known == held)
        {
            out.push((held.clone(), value.to_string()));
        }
    }
    out
}

/// An answer's field, and what to say is wrong with it.
pub(super) type Wrong = (String, String);

/// What one route listed to choose from, by the answer it is for.
pub(super) type Listed = Vec<(String, Vec<Choice>)>;

pub(super) struct Choice {
    id: String,
    name: String,
    price: Option<String>,
    left: Option<String>,
    /// None are left.
    gone: bool,
    /// Its picture, drawn; empty when its list shows none.
    photo: String,
    /// How many are, and what each costs, to work out a basket by.
    many: Option<i64>,
    cost: Option<Money>,
    /// What is said when that is too few.
    short: Option<String>,
    /// What its route said of it, for the words that write that, and as it
    /// was sent for the script of a component that draws it.
    item: Value,
    sent: serde_json::Value,
}

/// `answers` to `fields` as the route's input sends them. One left blank is
/// left out, or `null` where the route always wants the field.
pub(super) fn body<'f>(
    app: &App<'_>,
    fields: impl Iterator<Item = &'f PageField>,
    answers: &Answers,
) -> serde_json::Map<String, serde_json::Value> {
    fields
        .filter_map(|asked| {
            if several(asked) {
                return chosen(app, asked, answers).map(|value| (asked.name.clone(), value));
            }
            if matches!(asked.asks, Asks::Dates) {
                let given = |(name, value): (&str, &str)| {
                    let value = value.trim();
                    (!value.is_empty()).then(|| (name.to_string(), value.into()))
                };
                let ends: serde_json::Map<_, _> =
                    answers.picked(&asked.name).filter_map(given).collect();
                if !ends.is_empty() {
                    return Some((asked.name.clone(), ends.into()));
                }
            }
            let answer = answers.get(&asked.name);
            let value = if answer.is_empty() {
                let nullable = matches!(
                    app.codecs.codecs.get(asked.codec.0 as usize),
                    Some(Codec::Nullable(_))
                );
                nullable.then_some(serde_json::Value::Null)?
            } else {
                match (&asked.asks, answer) {
                    (Asks::Flag, "yes") => true.into(),
                    (Asks::Flag, "no") => false.into(),
                    (Asks::Whole { number: true }, text) => match text.parse::<i64>() {
                        Ok(number) => number.into(),
                        Err(_) => text.into(),
                    },
                    // A browser leaves out the seconds of a time when they
                    // are none.
                    (Asks::Time | Asks::Moment, text) if text.matches(':').count() == 1 => {
                        format!("{text}:00").into()
                    }
                    (_, text) => text.into(),
                }
            };
            Some((asked.name.clone(), value))
        })
        .collect()
}

/// What was picked for `asked`, as the route's input sends it. Ticking
/// nothing is an answer; a basket with nothing in it is none.
fn chosen(app: &App<'_>, asked: &PageField, answers: &Answers) -> Option<serde_json::Value> {
    let picked = answers.picked(&asked.name);
    let out: Vec<serde_json::Value> = match &asked.asks {
        Asks::Basket(basket) => picked
            .map(|(id, count)| {
                let count = match count.parse::<i64>() {
                    Ok(number) if basket.number => number.into(),
                    _ => serde_json::Value::from(count),
                };
                let mut row = serde_json::Map::new();
                row.insert(basket.id.clone(), id.into());
                row.insert(basket.count.clone(), count);
                row.into()
            })
            .collect(),
        _ => picked.map(|(value, _)| value.into()).collect(),
    };
    let nullable = matches!(
        app.codecs.codecs.get(asked.codec.0 as usize),
        Some(Codec::Nullable(_))
    );
    match (out.is_empty(), &asked.asks) {
        (true, _) if nullable => Some(serde_json::Value::Null),
        (true, Asks::Basket(_)) => None,
        _ => Some(out.into()),
    }
}

/// Where an answer is asked for.
pub(super) enum In {
    /// What is sent to a route that changes something.
    Form,
    /// What a page is searched by, any of which may be left open; `any` is
    /// what leaving it so is called, when it is one of a few.
    Search { any: Option<String> },
}

impl Reader<'_> {
    /// Jadpo's own words called `key`, each of `args` in its place.
    pub fn own(&self, key: &str, args: &[(&str, &str)]) -> Option<String> {
        let words = self.app.table.form_words.as_ref()?;
        let entry = words
            .entries
            .iter()
            .find(|entry| entry.key.strip_prefix("jadpo.") == Some(key))?;
        let args: Vec<Value> = entry
            .params
            .iter()
            .map(|param| {
                let given = args.iter().find(|(name, _)| *name == param.name);
                Value::text(given.map_or(words.app_name.as_str(), |(_, text)| text))
            })
            .collect();
        translated(entry, &args, self.locale, self.plan).ok()
    }

    pub fn says(&self, entry: &TranslationEntry) -> Option<String> {
        self.said(entry, &Value::None)
    }

    /// `entry`'s wording, its placeholders written from `record`.
    pub fn said(&self, entry: &TranslationEntry, record: &Value) -> Option<String> {
        let args = entry
            .params
            .iter()
            .map(|param| match field(record, &param.name)? {
                value @ Value::Variant(_) => Some(Value::text(&self.shows(value)?)),
                value => Some(value.clone()),
            })
            .collect::<Option<Vec<Value>>>()?;
        translated(entry, &args, self.locale, self.plan).ok()
    }

    /// `value` as this reader is shown it.
    pub fn shows(&self, value: &Value) -> Option<String> {
        let tag = tag(self.locale);
        match value {
            Value::Text(text) => Some(text.to_string()),
            Value::Money(money) => jadpo_value::present::money::format(
                *money,
                tag,
                &jadpo_value::standard::MoneyOptions::default(),
            )
            .ok(),
            Value::Record(held) if matches!(&*held.ty, "LocalTime" | "LocalDateTime") => {
                jadpo_value::present::local_field(value, tag).ok()
            }
            Value::Variant(at) => {
                let words = self.app.table.enums.iter();
                let (_, words) = words.into_iter().find(|(ty, _)| **ty == *at.ty)?;
                called(words, &at.name, self.locale, self.plan)
            }
            value => jadpo_value::present::client_field(value, tag).ok()?,
        }
    }

    /// The rules the scalar read with `codec` is held to.
    fn rule<T>(&self, codec: CodecId, of: impl Fn(&jadpo_std::Rules) -> Option<T>) -> Option<T> {
        match self.app.codecs.codecs.get(codec.0 as usize)? {
            Codec::Nullable(inner) => self.rule(*inner, of),
            Codec::Scalar { validator, .. } => self
                .app
                .codecs
                .validators
                .get(validator.0 as usize)?
                .rules()
                .find_map(of),
            _ => None,
        }
    }

    /// What someone is told of an answer that broke `rule`, a rule as a
    /// route's `invalid_input` names it.
    pub fn wrong(&self, asked: &PageField, rule: &str) -> Option<String> {
        let codec = asked.codec;
        let whole = |of: fn(&jadpo_std::Rules) -> Option<u64>| {
            self.rule(codec, of).and_then(|limit| {
                let limit = i64::try_from(limit).ok()?;
                self.shows(&Value::Int(limit))
            })
        };
        let number = |of: fn(&jadpo_std::Rules) -> Option<Num>| {
            self.rule(codec, of).map(|limit| limit.to_string())
        };
        let limited = match rule {
            "max_length" => whole(|rules| rules.max_length).map(|l| ("page_answer_too_long", l)),
            "min_length" => whole(|rules| rules.min_length).map(|l| ("page_answer_too_short", l)),
            "max" => number(|rules| rules.max).map(|l| ("page_answer_too_big", l)),
            "min" => number(|rules| rules.min).map(|l| ("page_answer_too_small", l)),
            _ => None,
        };
        if let Some((key, limit)) = limited {
            return self.own(key, &[("limit", &limit)]);
        }
        let key = match (&asked.asks, rule) {
            (Asks::Basket(_), "type" | "format" | "malformed") => "page_answer_number",
            (Asks::Basket(_), "required" | "min_items") => "page_choice_required",
            (Asks::Basket(_), _) => "page_answer_invalid",
            (Asks::Flag | Asks::Value { .. } | Asks::Record(_) | Asks::Several(_), _) => {
                "page_choice_required"
            }
            (Asks::File(_), "required") => "page_file_required",
            (_, "required") => "page_answer_required",
            (Asks::Whole { .. } | Asks::Decimal, "type" | "format" | "malformed") => {
                "page_answer_number"
            }
            (Asks::Date | Asks::Dates | Asks::Moment, _) => "page_answer_date",
            (Asks::Time, _) => "page_answer_time",
            (Asks::Email, "type" | "format") => "page_answer_email",
            _ => "page_answer_invalid",
        };
        self.own(key, &[])
    }

    /// What someone is told of a file that wasn't taken.
    fn unkept(&self, file: &PageFile, why: Unkept) -> Option<String> {
        match why {
            Unkept::TooLarge => {
                let limit = shown_size(file.max_size);
                self.own("page_file_too_large", &[("limit", &limit)])
            }
            Unkept::WrongType => self.own("page_file_type", &[("types", &kinds(file))]),
            Unkept::Later => self.own("page_file_later", &[]),
        }
    }

    /// Where a file is chosen, what it may be, and the one that waits.
    fn file(
        &self,
        file: &PageFile,
        (name, id): (&str, &str),
        around: (&str, &str),
        answers: &Answers,
        (mut described, wrong): (Vec<String>, bool),
    ) -> Option<String> {
        let (label, about) = around;
        let limit = shown_size(file.max_size);
        let takes = match file.types.is_empty() {
            true => self.own("page_file_size", &[("limit", &limit)])?,
            false => self.own(
                "page_file_takes",
                &[("types", &kinds(file)), ("limit", &limit)],
            )?,
        };
        described.push(format!("{id}-takes"));
        let mut waits = String::new();
        if let Some(held) = answers.held(name) {
            let remove = self.own("page_file_remove", &[])?;
            let called = match held.name.is_empty() {
                true => self.own("page_file_unnamed", &[])?,
                false => held.name.clone(),
            };
            waits = format!(
                "<p class=\"file\" id=\"{id}-held\">{}<span>{}</span> {}</p>",
                hidden(name, &held.sealed),
                escape_html(&called),
                button(
                    &format!("{REMOVE}{name}"),
                    "link",
                    &remove,
                    Some(&format!("{remove}: {called}")),
                ),
            );
            described.push(format!("{id}-held"));
        }
        let more = pointing(&described, wrong);
        let accept: Vec<String> = file
            .types
            .iter()
            .filter_map(|variant| {
                let (_, media) = jadpo_std::FILE_TYPES
                    .iter()
                    .find(|(held, _)| held == variant)?;
                Some(format!("{media},{}", endings(variant)))
            })
            .collect();
        let accept = match accept.is_empty() {
            true => String::new(),
            false => format!(" accept=\"{}\"", accept.join(",")),
        };
        let most = file.max_size;
        let over = escape_html(&self.unkept(file, Unkept::TooLarge)?);
        Some(format!(
            "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<p class=\"hint\" id=\"{id}-takes\">{}</p>{waits}<input type=\"file\" id=\"{id}\" name=\"{name}\"{accept} data-most=\"{most}\" data-over=\"{over}\"{more}></div>",
            escape_html(&takes)
        ))
    }

    /// What someone is told of the end of a range that is before its start.
    fn too_early(&self, asked: &PageField, start: &str) -> Option<String> {
        let key = match &asked.asks {
            Asks::Whole { .. } | Asks::Decimal => "page_answer_too_small",
            _ => "page_answer_too_early",
        };
        self.own(key, &[("limit", start)])
    }

    /// The date `sent`, as this reader is shown it.
    fn day(&self, sent: &str) -> Option<String> {
        self.shows(&jadpo_value::standard::builtin_text(
            jadpo_std::Builtin::CalendarDate,
            sent,
        )?)
    }

    /// `answer` to `asked`, one value, as this reader is shown it.
    fn reads(&self, asked: &PageField, answer: &str) -> Option<String> {
        let only = Answers(
            vec![(asked.name.clone(), answer.to_string())],
            Files::default(),
        );
        let json = body(self.app, std::iter::once(asked), &only).remove(&asked.name)?;
        let value = self
            .app
            .codecs
            .read(asked.codec, &json, &Path::default(), &mut Vec::new())?;
        self.shows(&value)
    }

    /// What is wrong with `answers` to `fields`, by the rules of the input
    /// read with `input`.
    pub fn problems(
        &self,
        input: CodecId,
        fields: &[PageField],
        answers: &Answers,
    ) -> Option<Vec<Wrong>> {
        let mut found = Vec::new();
        let only: Vec<String> = fields.iter().map(|asked| asked.name.clone()).collect();
        let json = serde_json::Value::Object(body(self.app, fields.iter(), answers));
        self.app
            .codecs
            .read_fields(input, &json, &Path::default(), &mut found, &only);
        let mut out: Vec<Wrong> = Vec::new();
        for asked in fields {
            if let Some(why) = answers.unkept(&asked.name)
                && let Some(file) = file(asked)
            {
                out.push((asked.name.clone(), self.unkept(file, why)?));
                continue;
            }
            let Some(problem) = found
                .iter()
                .find(|problem| of(&problem.field) == asked.name)
            else {
                // Nothing is before a start that is wrong itself.
                if let Some(low) = fields::backwards(asked, answers)
                    && let Some(start) = self.reads(asked, low)
                {
                    out.push((asked.name.clone(), self.too_early(asked, &start)?));
                }
                continue;
            };
            let told = match problem.rule.as_str() {
                "start_not_after_end" => {
                    let start = answers.get(&format!("{}.{}", asked.name, fields::ENDS[0]));
                    self.too_early(asked, &self.day(start)?)?
                }
                // One day of the two.
                "required" if answers.picked(&asked.name).any(|(_, day)| !day.is_empty()) => {
                    self.wrong(asked, "type")?
                }
                rule => self.wrong(asked, rule)?,
            };
            out.push((asked.name.clone(), told));
        }
        Some(out)
    }

    /// One answer to fill in, its problem beside it. `at` keeps its ids
    /// apart from those of the page's other forms.
    pub fn control(
        &self,
        at: &str,
        asked: &PageField,
        answers: &Answers,
        wrong: &[Wrong],
        listed: &Listed,
    ) -> Option<String> {
        self.picked(at, asked, answers, wrong, listed, In::Form)
    }

    /// The same, drawn as what it is `within` asks for it. The two ends of a
    /// range are drawn one after the other, in one place.
    pub fn picked(
        &self,
        at: &str,
        asked: &PageField,
        answers: &Answers,
        wrong: &[Wrong],
        listed: &Listed,
        within: In,
    ) -> Option<String> {
        let drawn = self.drawn(at, asked, answers, wrong, listed, within)?;
        let open = if asked.low {
            "<div class=\"range\">"
        } else {
            ""
        };
        let close = asked.from.as_ref().map_or("", |_| "</div>");
        Some(format!("{open}{drawn}{close}"))
    }

    fn drawn(
        &self,
        at: &str,
        asked: &PageField,
        answers: &Answers,
        wrong: &[Wrong],
        listed: &Listed,
        within: In,
    ) -> Option<String> {
        let (search, any) = match within {
            In::Form => (false, None),
            In::Search { any } => (true, any),
        };
        let name = &asked.name;
        let id = format!("{at}{name}");
        let label = escape_html(&self.says(&asked.label)?);
        let mut about = String::new();
        let mut described = Vec::new();
        if let Some(hint) = &asked.hint {
            let hint = escape_html(&self.says(hint)?);
            about = format!("<p class=\"hint\" id=\"{id}-hint\">{hint}</p>");
            described.push(format!("{id}-hint"));
        }
        let told = wrong.iter().find(|(field, _)| field == name);
        if let Some((_, told)) = told {
            about.push_str(&format!(
                "<p class=\"wrong\" id=\"{id}-wrong\">{}</p>",
                escape_html(told)
            ));
            described.push(format!("{id}-wrong"));
        }
        let more = pointing(&described, told.is_some());
        let around = fields::Around {
            id: &id,
            label: &label,
            about: &about,
            more: &more,
            search,
        };
        if let Some(control) = fields::control(*self, asked, answers, &around) {
            return control;
        }
        let answer = answers.get(name);
        let value = escape_html(answer);
        let typed = |kind: &str| {
            format!(
                "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<input id=\"{id}\" name=\"{name}\" {kind} value=\"{value}\"{more}></div>"
            )
        };
        let (asks, many) = match &asked.asks {
            Asks::Several(of) => (of.as_ref(), true),
            asks => (asks, false),
        };
        let options = match asks {
            Asks::Several(_) => return None,
            Asks::Basket(basket) => {
                let inside = self.basket(&id, name, basket, answers, choices_of(listed, name))?;
                return Some(format!(
                    "<fieldset class=\"field\"{more}><legend>{label}</legend>{about}{inside}</fieldset>"
                ));
            }
            Asks::File(file) => {
                let at = (name.as_str(), id.as_str());
                let about = (label.as_str(), about.as_str());
                return self.file(file, at, about, answers, (described, told.is_some()));
            }
            Asks::Text => {
                let long = fields::long(asked).is_some();
                if long || answer.contains('\n') {
                    let room = fields::room(*self, asked, &id)?;
                    let (counted, more) = match room.is_empty() {
                        true => ("", more),
                        false => {
                            described.push(format!("{id}-most"));
                            (" data-counted", pointing(&described, told.is_some()))
                        }
                    };
                    // A browser drops one line's end after the tag.
                    return Some(format!(
                        "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<textarea id=\"{id}\" name=\"{name}\" rows=\"5\"{counted}{more}>\n{value}</textarea>{room}</div>"
                    ));
                }
                return Some(typed("type=\"text\""));
            }
            // Checked here, in the app's words, not the browser's.
            Asks::Email => {
                return Some(typed(
                    "type=\"text\" inputmode=\"email\" autocomplete=\"email\" autocapitalize=\"none\" spellcheck=\"false\"",
                ));
            }
            Asks::Url => {
                return Some(typed(
                    "type=\"text\" inputmode=\"url\" autocapitalize=\"none\" spellcheck=\"false\"",
                ));
            }
            Asks::Date => return Some(typed("type=\"date\"")),
            Asks::Time => return Some(typed("type=\"time\"")),
            Asks::Moment => return Some(typed("type=\"datetime-local\"")),
            Asks::Dates => return fields::dates(*self, asked, answers, &around),
            Asks::Whole { .. } => return Some(typed("type=\"text\" inputmode=\"numeric\"")),
            Asks::Decimal => return Some(typed("type=\"text\" inputmode=\"decimal\"")),
            Asks::Flag => vec![
                ("yes", escape_html(&self.own("page_yes", &[])?), false, ""),
                ("no", escape_html(&self.own("page_no", &[])?), false, ""),
            ],
            Asks::Value { values, words } => values
                .iter()
                .map(|value| {
                    let called = called(words, value, self.locale, self.plan)?;
                    Some((value.as_str(), escape_html(&called), false, ""))
                })
                .collect::<Option<_>>()?,
            Asks::Record(choices) => {
                let found = choices_of(listed, name);
                if found.is_empty() {
                    let none = escape_html(&self.says(&choices.none)?);
                    return Some(format!(
                        "<div class=\"field\"><p class=\"label\">{label}</p>{about}<p class=\"none\">{none}</p></div>"
                    ));
                }
                found
                    .iter()
                    .map(|choice| {
                        let mut words = escape_html(&choice.name);
                        for (class, text) in [("price", &choice.price), ("left", &choice.left)] {
                            if let Some(text) = text {
                                let text = escape_html(text);
                                words.push_str(&format!(" <span class=\"{class}\">{text}</span>"));
                            }
                        }
                        (
                            choice.id.as_str(),
                            words,
                            choice.gone,
                            choice.photo.as_str(),
                        )
                    })
                    .collect()
            }
        };
        // A picture has no place in a closed list, nor has a component.
        let pictured = options.iter().any(|(.., photo)| !photo.is_empty())
            || matches!(asks, Asks::Record(choices) if choices.component.is_some());
        let brief = !many
            && any.is_none()
            && matches!(asks, Asks::Record(choices) if choices.component.is_none())
            && choices_of(listed, name)
                .iter()
                .all(|one| one.price.is_none() && one.name.chars().count() <= BRIEF);
        let shown = if brief { BRIEF_SHOWN } else { SHOWN };
        if !many && (any.is_some() || (options.len() > shown && !pictured)) {
            let choose = match any {
                Some(any) => any,
                None => self.own("page_choose", &[])?,
            };
            let choose = escape_html(&choose);
            let nothing = match options.len() > fields::SEARCHED {
                true => format!(
                    " data-search=\"{}\"",
                    escape_html(&self.own("page_no_match", &[])?)
                ),
                false => String::new(),
            };
            let mut out = format!(
                "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<div class=\"combo\"><select id=\"{id}\" name=\"{name}\"{nothing}{more}><option value=\"\">{choose}</option>"
            );
            for (value, words, gone, _) in options {
                let words = plain(&words);
                let picked = if value == answer { " selected" } else { "" };
                let held = if gone { " disabled" } else { "" };
                let value = escape_html(value);
                out.push_str(&format!(
                    "<option value=\"{value}\"{picked}{held}>{words}</option>"
                ));
            }
            out.push_str("</select></div></div>");
            return Some(out);
        }
        let look = if brief { " brief" } else { "" };
        let mut out = format!(
            "<fieldset class=\"field\"{more}><legend>{label}</legend>{about}<div class=\"choices{look}\">"
        );
        for (at, (value, words, gone, photo)) in options.into_iter().enumerate() {
            let held = if gone { " disabled" } else { "" };
            if many {
                let ticked = answers.picked(name).any(|(held, _)| held == value);
                let picked = if ticked && !gone { " checked" } else { "" };
                let value = escape_html(value);
                // A search's address reads as its route's does.
                let sent = match search {
                    true => format!("name=\"{name}\" value=\"{value}\""),
                    false => format!("name=\"{name}.{value}\" value=\"1\""),
                };
                out.push_str(&format!(
                    "<div class=\"choice\"><input type=\"checkbox\" id=\"{id}-{at}\" {sent}{picked}{held}>{photo}<label for=\"{id}-{at}\">{words}</label></div>"
                ));
                continue;
            }
            let picked = if value == answer { " checked" } else { "" };
            let value = escape_html(value);
            out.push_str(&format!(
                "<div class=\"choice\"><input type=\"radio\" id=\"{id}-{at}\" name=\"{name}\" value=\"{value}\"{picked}{held}>{photo}<label for=\"{id}-{at}\">{words}</label></div>"
            ));
        }
        out.push_str("</div></fieldset>");
        Some(out)
    }

    /// What is picked and how many of each, what it comes to, and the rest
    /// of what there is to add.
    fn basket(
        &self,
        id: &str,
        name: &str,
        basket: &PageBasket,
        answers: &Answers,
        choices: &[Choice],
    ) -> Option<String> {
        let mut lines = String::new();
        let mut rest = String::new();
        for (at, choice) in choices.iter().enumerate() {
            let mut words = format!(
                "{}<span class=\"name\">{}</span>",
                choice.photo,
                escape_html(&choice.name)
            );
            if let Some(price) = &choice.price {
                words.push_str(&format!(
                    " <span class=\"price\">{}</span>",
                    escape_html(price)
                ));
            }
            let held = format!("{name}.{}", choice.id);
            let count = answers.get(&held);
            let left = match &choice.short {
                Some(short) if choice.lacks(count) => Some((short, "wrong")),
                _ => choice.left.as_ref().map(|left| (left, "left")),
            };
            if let Some((left, class)) = left {
                words.push_str(&format!(
                    " <span class=\"{class}\">{}</span>",
                    escape_html(left)
                ));
            }
            // Each button names what it is about, for whoever hears it alone.
            let press = |go: &str, look: &str, says: &TranslationEntry| {
                let says = self.said(says, &choice.item)?;
                let called = match says.contains(&choice.name) {
                    true => None,
                    false => Some(format!("{says}: {}", choice.name)),
                };
                Some(button(
                    &escape_html(&format!("{go}{held}")),
                    look,
                    &says,
                    called.as_deref(),
                ))
            };
            if !count.is_empty() {
                let how = self.said(&basket.counted, &choice.item)?;
                lines.push_str(&format!(
                    "<li class=\"line\">{words}<div class=\"count\"><label for=\"{id}-{at}\" aria-label=\"{}\">{}</label><input id=\"{id}-{at}\" name=\"{}\" type=\"text\" inputmode=\"numeric\" autocomplete=\"off\" value=\"{}\">{}</div></li>",
                    escape_html(&format!("{how}: {}", choice.name)),
                    escape_html(&how),
                    escape_html(&held),
                    escape_html(count),
                    press(REMOVE, "link", &basket.remove)?,
                ));
            } else if choice.gone {
                rest.push_str(&format!("<li class=\"line\">{words}</li>"));
            } else {
                rest.push_str(&format!(
                    "<li class=\"line\">{words}{}</li>",
                    press(ADD, "secondary", &basket.add)?
                ));
            }
        }
        let mut out = match lines.is_empty() {
            true => format!(
                "<p class=\"none\">{}</p>",
                escape_html(&self.says(&basket.choices.none)?)
            ),
            false => format!("<ul class=\"basket\">{lines}</ul>"),
        };
        if let Some((total, words)) = self.total(name, basket, answers, choices) {
            out.push_str(&format!(
                "<p class=\"total\"><span>{}</span> <output>{}</output></p>",
                escape_html(&words),
                escape_html(&total)
            ));
        }
        if !rest.is_empty() {
            out.push_str(&format!("<ul class=\"basket\">{rest}</ul>"));
        }
        Some(out)
    }

    /// What everything picked costs together, and what that is called;
    /// `None` when nothing says, or it isn't all in one currency.
    fn total(
        &self,
        name: &str,
        basket: &PageBasket,
        answers: &Answers,
        choices: &[Choice],
    ) -> Option<(String, String)> {
        let words = self.says(basket.total.as_ref()?)?;
        let mut sum: Option<Money> = None;
        for (id, count) in answers.picked(name) {
            let cost = choices.iter().find(|choice| choice.id == id)?.cost?;
            let count = Value::Int(count.parse().ok()?);
            let line = money::multiply(cost, &count, Rounding::HalfEven).ok()?;
            sum = Some(match sum {
                Some(sum) => money::add(sum, line).ok()?,
                None => line,
            });
        }
        Some((self.shows(&Value::Money(sum?))?, words))
    }

    /// What was answered, as someone checking it reads it.
    fn answered(&self, asked: &PageField, answers: &Answers, listed: &Listed) -> Option<String> {
        let choices = choices_of(listed, &asked.name);
        let called_so = |id: &str| {
            choices
                .iter()
                .find(|held| held.id == id)
                .map(|c| c.name.clone())
        };
        match &asked.asks {
            Asks::Several(of) => {
                let picked = answers
                    .picked(&asked.name)
                    .map(|(value, _)| match of.as_ref() {
                        Asks::Value { words, .. } => called(words, value, self.locale, self.plan),
                        _ => called_so(value),
                    });
                return Some(picked.collect::<Option<Vec<_>>>()?.join("\n"));
            }
            Asks::Basket(basket) => {
                let picked = answers
                    .picked(&asked.name)
                    .map(|(id, count)| Some(format!("{count} × {}", called_so(id)?)));
                let mut lines = picked.collect::<Option<Vec<_>>>()?;
                if let Some((total, words)) = self.total(&asked.name, basket, answers, choices) {
                    lines.push(format!("{words}: {total}"));
                }
                return Some(lines.join("\n"));
            }
            Asks::Dates => {
                let ends = answers
                    .picked(&asked.name)
                    .filter(|(_, day)| !day.is_empty());
                let days = ends
                    .map(|(_, day)| self.day(day))
                    .collect::<Option<Vec<_>>>()?;
                return Some(days.join(" – "));
            }
            _ => {}
        }
        let answer = answers.get(&asked.name);
        if answer.is_empty() {
            return Some(String::new());
        }
        match &asked.asks {
            Asks::Whole { .. } if asked.shown_as == Some(Control::Stars) => {
                let (_, most) = asked.limits?;
                fields::stars(*self, answer.parse().ok()?, most)
            }
            Asks::Flag if answer == "yes" => self.own("page_yes", &[]),
            Asks::Flag => self.own("page_no", &[]),
            Asks::Value { words, .. } => called(words, answer, self.locale, self.plan),
            Asks::Record(_) => choices_of(listed, &asked.name)
                .iter()
                .find(|choice| choice.id == answer)
                .map(|choice| choice.name.clone()),
            Asks::Date | Asks::Time | Asks::Moment | Asks::Whole { .. } | Asks::Decimal => {
                self.reads(asked, answer)
            }
            Asks::Text
            | Asks::Email
            | Asks::Url
            | Asks::Dates
            | Asks::Several(_)
            | Asks::Basket(_) => Some(answer.to_string()),
            Asks::File(_) => match answers.held(&asked.name) {
                Some(held) if !held.name.is_empty() => Some(held.name.clone()),
                _ => self.own("page_file_unnamed", &[]),
            },
        }
    }
}

/// How a form is sent that asks for a file among `fields`.
pub(super) fn in_parts(fields: &[PageField]) -> &'static str {
    match fields.iter().any(|asked| file(asked).is_some()) {
        true => " enctype=\"multipart/form-data\"",
        false => "",
    }
}

/// What the kinds of file `file` takes are called, everywhere alike.
fn kinds(file: &PageFile) -> String {
    let called = |variant: &String| match variant.as_str() {
        "webp" => "WebP".to_string(),
        "json_lines" => "JSON Lines".to_string(),
        other => other.to_uppercase(),
    };
    file.types.iter().map(called).collect::<Vec<_>>().join(", ")
}

/// What the names of `variant`'s files end with.
fn endings(variant: &str) -> String {
    match variant {
        "jpeg" => ".jpg,.jpeg".to_string(),
        "json_lines" => ".jsonl,.ndjson".to_string(),
        other => format!(".{other}"),
    }
}

/// The attributes that point what is answered with to what is said about
/// it, and say that it is wrong.
fn pointing(described: &[String], wrong: bool) -> String {
    let mut out = String::new();
    if !described.is_empty() {
        out = format!(" aria-describedby=\"{}\"", described.join(" "));
    }
    if wrong {
        out.push_str(" aria-invalid=\"true\"");
    }
    out
}

/// `words` without the tags this module put in it: an option holds only
/// text.
fn plain(words: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in words.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

/// Whether `asked` is answered in parts, each sent as its name, a dot and
/// the part's.
fn parted(asked: &PageField) -> bool {
    several(asked) || matches!(asked.asks, Asks::Dates)
}

/// The field of the input a problem is about: `address` for
/// `address.postcode`.
fn of(problem: &str) -> &str {
    problem.split(['.', '[']).next().unwrap_or(problem)
}

fn choices_of<'l>(listed: &'l Listed, name: &str) -> &'l [Choice] {
    listed
        .iter()
        .find(|(field, _)| field == name)
        .map_or(&[], |(_, choices)| choices)
}

/// The picture of the choice `id` for the answer `name`, when it has one.
pub(super) fn pictured<'l>(listed: &'l Listed, name: &str, id: &str) -> Option<&'l str> {
    choices_of(listed, name)
        .iter()
        .find(|choice| choice.id == id)
        .map(|choice| choice.photo.as_str())
        .filter(|photo| photo.starts_with("<img "))
}

/// A page whose buttons ask for something, as one caller asked for it.
#[derive(Clone, Copy)]
pub(super) struct On<'a> {
    pub request: &'a Request,
    pub request_id: &'a str,
    pub reader: Reader<'a>,
    pub address: &'a [PageSegment],
    /// The API whose failures its words are for.
    pub api: &'a str,
}

/// What each of `fields` that is chosen from a route may be, each route
/// called as this caller calls it; the first refusal, when one refuses. One
/// that depends on an answer is left out, as nothing is answered yet.
pub(super) async fn listed<'f>(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    on: On<'_>,
    fields: impl Iterator<Item = &'f PageField>,
) -> Result<Listed, Box<Response>> {
    let fields: Vec<&PageField> = fields.filter(|asked| given(asked).is_empty()).collect();
    let answers = Answers::default();
    offered(app, executor, ctx, on.asking(&fields, &answers))
        .await
        .map_err(|refused| refused.response)
}

/// What a button's fields may be once some are answered.
pub(super) struct Offer {
    pub listed: Listed,
    /// Each answer that isn't there to choose, or that a route refused.
    pub wrong: Vec<Wrong>,
}

impl<'a> On<'a> {
    fn asking(self, fields: &'a [&'a PageField], answers: &'a Answers) -> Asking<'a> {
        Asking {
            request: self.request,
            request_id: self.request_id,
            reader: self.reader,
            fields,
            answers,
            address: self.address,
        }
    }

    /// What each of a button's `fields` may be with `answers`: one that
    /// depends on an answer only once that can be taken.
    pub async fn offer(
        self,
        app: &App<'_>,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        fields: &[PageField],
        answers: &Answers,
    ) -> Result<Offer, Box<Response>> {
        let mut wrong: Vec<Wrong> = Vec::new();
        loop {
            let ready = ready(fields, answers, &wrong, None);
            let why = match offered(app, executor, ctx, self.asking(&ready, answers)).await {
                Ok(listed) => {
                    let depended = |asked: &PageField| {
                        !given(asked).is_empty()
                            || fields.iter().any(|held| given(held).contains(&asked.name))
                    };
                    for asked in ready {
                        if depended(asked)
                            && gone(asked, answers, &listed)
                            && let Some(words) = self.reader.wrong(asked, "variant")
                        {
                            wrong.push((asked.name.clone(), words));
                        }
                    }
                    return Ok(Offer { listed, wrong });
                }
                Err(refused) => refused,
            };
            // Said beside the answer it is about, and the rest asked again
            // without what depends on that.
            let about = why
                .answer
                .filter(|name| fields.iter().any(|asked| asked.name == *name))
                .filter(|name| !wrong.iter().any(|(held, _)| held == name));
            let Some(name) = about else {
                return Err(why.response);
            };
            let Reader { app, locale, plan } = self.reader;
            let json = serde_json::from_slice(&why.response.body).ok();
            let words = super::pages::why(app, self.api, json.as_ref(), locale, Some(plan));
            wrong.push((name, words));
        }
    }
}

/// Those of a button's `fields` that can be asked now, in order: one that
/// depends on others only once each is answered, nothing is `wrong` with
/// it, and it is still among what is `listed`, when that is known.
pub(super) fn ready<'f>(
    fields: &'f [PageField],
    answers: &Answers,
    wrong: &[Wrong],
    listed: Option<&Listed>,
) -> Vec<&'f PageField> {
    let mut out: Vec<&PageField> = Vec::new();
    for asked in fields {
        let there = given(asked).iter().all(|name| {
            !answers.get(name).is_empty()
                && !wrong.iter().any(|(held, _)| held == name)
                && out.iter().any(|held| {
                    held.name == *name && !listed.is_some_and(|listed| gone(held, answers, listed))
                })
        });
        if there {
            out.push(asked);
        }
    }
    out
}

/// What a button's form says it asked for, of what depends on an answer: a
/// press without one of those has left it out, and any other has yet to be
/// asked for it.
const ASKED: &str = "_asked";

/// What says that a button asked for each of `ready`, of those that depend
/// on an answer.
pub(super) fn now_asked(ready: &[&PageField]) -> String {
    ready
        .iter()
        .filter(|asked| !given(asked).is_empty())
        .map(|asked| hidden(ASKED, &asked.name))
        .collect()
}

/// Those of a button's `fields` that whoever sent `form` hasn't been asked
/// for yet.
pub(super) fn not_asked<'f>(
    fields: &'f [PageField],
    form: &[(String, String)],
    answers: &Answers,
) -> Vec<&'f str> {
    fields
        .iter()
        .filter(|asked| {
            !given(asked).is_empty()
                && answers.all(asked).next().is_none()
                && !form
                    .iter()
                    .any(|(name, value)| name == ASKED && *value == asked.name)
        })
        .map(|asked| asked.name.as_str())
        .collect()
}

/// What a page's routes are called with to draw what it asks.
#[derive(Clone, Copy)]
struct Asking<'a> {
    request: &'a Request,
    request_id: &'a str,
    reader: Reader<'a>,
    /// The fields drawn, and those they depend on, in the order asked.
    fields: &'a [&'a PageField],
    answers: &'a Answers,
    /// The address of the page the fields are on, which fills what it can.
    address: &'a [PageSegment],
}

/// A route's refusal, and the answer it was given, when it was given one.
struct Refused {
    answer: Option<String>,
    response: Box<Response>,
}

impl Refused {
    /// `response` to a call that `given` filled: about the last of them when
    /// it is about what was sent, not who sent it or how often.
    fn of(given: &[String], response: Response) -> Refused {
        let about =
            matches!(response.status, 400..=499) && !matches!(response.status, 401 | 403 | 429);
        Refused {
            answer: given.last().filter(|_| about).cloned(),
            response: Box::new(response),
        }
    }
}

impl Asking<'_> {
    /// Each of `given` as its route's path takes it.
    fn values(&self, given: &[String]) -> Vec<(String, String)> {
        given
            .iter()
            .map(|name| {
                let answer = self.answers.get(name);
                let flag = self
                    .fields
                    .iter()
                    .any(|asked| asked.name == *name && matches!(asked.asks, Asks::Flag));
                let value = match (flag, answer) {
                    (true, "yes") => "true",
                    (true, "no") => "false",
                    (_, answer) => answer,
                };
                (name.clone(), value.to_string())
            })
            .collect()
    }

    /// The call of a route that can't be made with what was answered.
    fn cant_ask(&self, given: &[String]) -> Refused {
        Refused {
            answer: given.last().cloned(),
            response: Box::new(runtime_failure(ROUTE_NOT_FOUND, self.request_id, None)),
        }
    }
}

/// What each field asked may be. One that depends on an answer that isn't
/// there to choose any more may be nothing, as may one that depends on what
/// the browser keeps when it keeps nothing.
async fn offered(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    asking: Asking<'_>,
) -> Result<Listed, Refused> {
    let Asking {
        request,
        request_id,
        reader,
        fields,
        answers,
        address,
    } = asking;
    let mut out: Listed = Vec::new();
    for asked in fields {
        let Some(choices) = chosen_from(asked) else {
            continue;
        };
        let lost = fields
            .iter()
            .any(|held| choices.given.contains(&held.name) && gone(held, answers, &out));
        let mut values = asking.values(&choices.given);
        let kept = super::kept::not_filled(app.table, address, choices.route, &values, request);
        let super::kept::Reads::With(kept) = kept else {
            out.push((asked.name.clone(), Vec::new()));
            continue;
        };
        if lost {
            out.push((asked.name.clone(), Vec::new()));
            continue;
        }
        let row = values.clone();
        values.extend(kept);
        let Some((mut call, found)) = call(app, address, choices.route, request, &values) else {
            return Err(asking.cant_ask(&choices.given));
        };
        call.query = super::pages::sought(app.table, choices.route, &row);
        let answered =
            crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await;
        if super::kept::over(app.table, address, choices.route, &row, &answered).is_some() {
            out.push((asked.name.clone(), Vec::new()));
            continue;
        }
        if answered.status != 200 {
            return Err(Refused::of(&choices.given, answered));
        }
        let short = match &asked.asks {
            Asks::Basket(basket) => basket.short.as_ref(),
            _ => None,
        };
        let rows = rows(reader, choices, short, &answered.body).ok_or_else(|| Refused {
            answer: None,
            response: Box::new(cant(request_id)),
        })?;
        out.push((asked.name.clone(), rows));
    }
    Ok(out)
}

/// Something agreed to: the field it is sent as, what it is called and says,
/// and what is sent.
struct Agreed {
    name: String,
    label: String,
    says: String,
    sent: String,
}

/// What `route` answers now, with the cookies its call set. What the browser
/// keeps is made if it has none, as sending the form would.
async fn answered_now(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    asking: Asking<'_>,
    (route, given): (u32, &[String]),
    (key, csrf): (&str, Option<&str>),
) -> Result<(Vec<u8>, Vec<(String, String)>), Refused> {
    let row = asking.values(given);
    let takes = app.table.routes.get(route as usize);
    let empty = |(name, value): &(String, String)| {
        value.is_empty() && takes.is_none_or(|route| super::pages::in_path(route, name))
    };
    if row.iter().any(empty) {
        return Err(asking.cant_ask(given));
    }
    let calling = super::pages::Calling {
        address: &[],
        number: route,
        row: &row,
        body: None,
        key: Some(key),
        csrf,
        late: false,
    };
    let request_id = asking.request_id;
    let (answered, cookies) =
        super::pages::called_with_kept(app, executor, ctx, asking.request, request_id, &calling)
            .await
            .map_err(|response| Refused::of(given, *response))?;
    if answered.status != 200 {
        return Err(Refused::of(given, answered));
    }
    Ok((answered.body, cookies))
}

/// What a form lists as its answers are checked, from what its route
/// `answered`.
async fn listed_above(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    reader: Reader<'_>,
    shows: &PageChecked,
    answered: &[u8],
) -> Option<(String, Option<Box<crate::Fault>>)> {
    let json: serde_json::Value = serde_json::from_slice(answered).ok()?;
    let mut cards = super::cards::Cards::default();
    cards
        .values(executor, ctx, reader, &shows.list, &json)
        .await;
    let list = &shows.list;
    let drawn = super::listing::laid(
        reader,
        list,
        &json,
        (None, None, Some(&cards)),
        &super::listing::Alone,
    )?;
    Some((drawn, cards.fault))
}

/// What `answered` says of `agreed`, or nothing when that is empty.
fn shown(
    app: &App<'_>,
    reader: Reader<'_>,
    agreed: &PageAgreed,
    answered: &[u8],
) -> Option<Option<Agreed>> {
    let json: serde_json::Value = serde_json::from_slice(answered).ok()?;
    let record = app
        .codecs
        .read(agreed.output, &json, &Path::default(), &mut Vec::new())?;
    let value = field(&record, &agreed.shows)?;
    if matches!(value, Value::None) {
        return Some(None);
    }
    Some(Some(Agreed {
        name: agreed.name.clone(),
        label: reader.says(&agreed.label)?,
        says: reader.shows(value)?,
        sent: json.get(&agreed.shows)?.to_string(),
    }))
}

/// The compiler proves a page's words and what its routes answer agree, so
/// a page that can't be drawn is a defect in Jadpo, and says nothing of why.
fn cant(request_id: &str) -> Response {
    runtime_failure(super::INTERNAL_FAULT, request_id, None)
}

impl Choice {
    /// Whether fewer than `count` are left.
    fn lacks(&self, count: &str) -> bool {
        match (self.many, count.parse::<i64>()) {
            (Some(left), Ok(count)) => count > left,
            _ => false,
        }
    }
}

fn rows(
    reader: Reader<'_>,
    choices: &PageChoices,
    short: Option<&TranslationEntry>,
    answered: &[u8],
) -> Option<Vec<Choice>> {
    let json: serde_json::Value = serde_json::from_slice(answered).ok()?;
    let rows = json.get("items").unwrap_or(&json).as_array()?;
    rows.iter()
        .map(|row| {
            let item =
                reader
                    .app
                    .codecs
                    .read(choices.item, row, &Path::default(), &mut Vec::new())?;
            let id = row.get(&choices.id)?;
            let cost = match &choices.price {
                Some(price) => Some(field(&item, price)?),
                None => None,
            };
            let price = cost.and_then(|cost| reader.shows(cost));
            let cost = match cost {
                Some(Value::Money(cost)) => Some(*cost),
                _ => None,
            };
            let many = match &choices.left {
                Some(left) => match field(&item, &left.field)? {
                    Value::Int(many) => Some(*many),
                    _ => None,
                },
                None => None,
            };
            let short = match short {
                Some(words) => Some(reader.said(words, &item)?),
                None => None,
            };
            let (left, gone) = match &choices.left {
                Some(left) => {
                    let gone = matches!(field(&item, &left.field)?, Value::Int(n) if *n <= 0);
                    let words = if gone { &left.none } else { &left.some };
                    let words = reader.said(words, &item)?;
                    (Some(words), gone)
                }
                None => (None, false),
            };
            Some(Choice {
                id: id
                    .as_str()
                    .map_or_else(|| id.to_string(), ToString::to_string),
                name: reader.shows(field(&item, &choices.name)?)?,
                price,
                left,
                gone,
                photo: match &choices.photo {
                    Some(photo) => photo::drawn(reader, photo, &item, true)?,
                    None => String::new(),
                },
                many,
                cost,
                short,
                item,
                sent: match &choices.component {
                    Some(_) => row.clone(),
                    None => serde_json::Value::Null,
                },
            })
        })
        .collect()
}

/// `request` as a caller of route `number`, whose placeholders the page's
/// own `address` and then `values` fill, would send it.
pub(super) fn call(
    app: &App<'_>,
    address: &[PageSegment],
    number: u32,
    request: &Request,
    values: &[(String, String)],
) -> Option<(Request, Found)> {
    super::pages::asked(app.table, address, number, request, values).map(|(mut call, found)| {
        if call.method == "HEAD" {
            call.method = HttpMethod::Get.name().to_string();
        }
        (call, found)
    })
}

/// Where someone is in a form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Step(usize),
    Check,
}

/// One drawing of a form.
struct Drawing<'a> {
    form: &'a PageForm,
    answers: &'a Answers,
    at: At,
    wrong: Vec<Wrong>,
    /// Why what was sent was refused, when that is about no one answer.
    alert: Option<String>,
    /// What is shown where the answers are checked, as it is now.
    agreed: Vec<Agreed>,
    /// What is listed above them there, as HTML.
    above: String,
    /// Each question a component of the app's own draws, as it drew it.
    elements: Vec<(String, String)>,
    checked: bool,
    key: String,
    csrf: Option<&'a str>,
    status: u16,
    code: Option<String>,
}

/// Answers a request for form `number`: its first step for a `GET`; for a
/// `POST`, the step it asks to go to, or the page of the record its route
/// made.
pub(super) async fn answer(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    number: u32,
) -> Response {
    let sent = request.method == "POST";
    let mut response = match app.table.forms.get(number as usize) {
        Some(form) => stepped(app, executor, ctx, request, request_id, form).await,
        None => runtime_failure(ROUTE_NOT_FOUND, request_id, None),
    };
    response.route = app.routes.form_label(number, sent);
    response
}

async fn stepped(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    form: &PageForm,
) -> Response {
    let locales = executor.plan().locales;
    let locale = super::pages::locale(locales, request);
    let sites = Sites {
        around: super::counts::around(app, executor, ctx, request, request_id, locale).await,
        ..Sites::new(ctx, app.table)
    };
    // A refusal that no step can put right is a page of its own.
    let refused = |refused: Response| {
        let json = serde_json::from_slice(&refused.body).ok();
        let body = message(&why(app, &form.api, json.as_ref(), locale, locales));
        finish(
            app.table,
            &form.name,
            refused,
            &body,
            locale,
            Cache::Never,
            &sites,
        )
    };
    let Some(plan) = locales else {
        return refused(cant(request_id));
    };
    if let Some(limited) = once_by_address(ctx, request_id).await {
        return refused(limited);
    }
    let sent = request.method == "POST";
    if request.too_large || request.body.len() > BODY_LIMIT {
        return refused(runtime_failure(REQUEST_TOO_LARGE, request_id, None));
    }
    if sent && !identity::sent_from_here(request, ctx.started().auth()) {
        return refused(runtime_failure(ELSEWHERE, request_id, None));
    }
    let Some(route) = app.table.routes.get(form.submit as usize) else {
        return refused(runtime_failure(ROUTE_NOT_FOUND, request_id, None));
    };
    let Some(input) = route.input.as_ref().map(|input| input.codec) else {
        return refused(cant(request_id));
    };
    // Nobody fills in a form to be told at its end to sign in. Reading a
    // step changes nothing, so it is checked as a `GET` is.
    let mut rekeyed = Vec::new();
    if route.authentication.needs_caller() {
        let mut opened = route.clone();
        opened.method = HttpMethod::Get;
        let who =
            crate::boxed(|| identity::authenticate(app, executor, ctx, request, &opened)).await;
        match who {
            Ok(admitted) => {
                if let (Some(plan), Some(reissued)) = (&app.table.identity, &admitted.reissued) {
                    rekeyed = identity::renewal(plan, reissued);
                }
            }
            Err(refusal) => {
                let mut why = identity::refusal(app.table, &refusal, request_id);
                why.fault = refusal.fault;
                // What is posted holds answers, which a redirect would lose:
                // the refusal leaves them behind the browser's back button.
                let instead = match request.method.as_str() {
                    "POST" => None,
                    _ => super::sign_in_page::instead(app, locales, request, &why),
                };
                return instead.unwrap_or_else(|| refused(why));
            }
        }
    }
    let reader = Reader { app, locale, plan };
    let posted = if sent {
        let now = |fields: &[(String, String)]| {
            let step = fields.iter().find(|(name, _)| name == STEP);
            step.and_then(|(_, at)| form.steps.iter().find(|step| step.name == *at))
                .map_or_else(Vec::new, |step| step.fields.iter().collect())
        };
        let every = || form.steps.iter().flat_map(|step| &step.fields).collect();
        let from = sent_files::From {
            address: &[],
            every: every(),
            own: &|_| every(),
            now: &now,
        };
        match crate::boxed(|| sent_files::posted(app, executor, ctx, request, request_id, from))
            .await
        {
            Ok(posted) => posted,
            Err(why) => return refused(*why),
        }
    } else {
        Posted::default()
    };
    rekeyed.extend(posted.headers.iter().cloned());
    let field = |name: &str| {
        posted
            .fields
            .iter()
            .find(|(held, _)| held == name)
            .map(|(_, value)| value.as_str())
    };
    let every = form.steps.iter().flat_map(|step| &step.fields);
    let mut answers = match sent {
        true => Answers::posted(&posted, every),
        false => Answers::chosen(request, &form.chosen, every),
    };
    // A press in a basket changes only what is in it.
    let changed = field(GO).is_some_and(|go| answers.change(go));
    let new_key = |ctx: &mut Ctx<'_>| ctx.new_id().map(|id| crate::uuid_text(&id));
    let key = match field(KEY) {
        Some(key) => Some(key.to_string()),
        None => new_key(ctx),
    };
    let Some(key) = key else {
        return refused(cant(request_id));
    };
    let mut drawing = Drawing {
        form,
        answers: &answers,
        at: At::Step(0),
        wrong: Vec::new(),
        alert: None,
        agreed: Vec::new(),
        above: String::new(),
        elements: Vec::new(),
        checked: field(CHECKED).is_some(),
        key,
        csrf: identity::csrf_token(app.table, request),
        status: 200,
        code: None,
    };
    let mut left = None;
    let mut broken = None;
    if sent {
        let from = field(STEP).and_then(|step| {
            if step == CHECK {
                return Some(At::Check);
            }
            form.steps
                .iter()
                .position(|held| held.name == step)
                .map(At::Step)
        });
        let (Some(from), Some(go)) = (from, field(GO)) else {
            return refused(runtime_failure(INVALID_REQUEST, request_id, None));
        };
        if changed {
            drawing.at = from;
        } else if go == SEND
            && from == At::Check
            && first_wrong(reader, input, form, &answers).is_none()
        {
            let mut answered =
                submit(app, executor, ctx, request, request_id, &drawing, &field).await;
            if answered.status < 400 {
                let Some(location) = opens(form, &answered.body) else {
                    return refused(cant(request_id));
                };
                answered
                    .headers
                    .retain(|(name, _)| name.eq_ignore_ascii_case("set-cookie"));
                answered.headers.extend([
                    ("location".to_string(), location),
                    ("cache-control".to_string(), "no-store".to_string()),
                ]);
                answered.status = 303;
                answered.body = Vec::new();
                crate::analytics::reached(ctx, crate::analytics::FINISHED);
                return answered;
            }
            // What was refused is over, and sending it again is a new try.
            // What may still have been done, is still being done, or never
            // got that far, is the same one.
            let running = answered.code.as_deref() == Some("conflict")
                && !form.refused.iter().any(|(code, _)| code == "conflict");
            if answered.status < 500 && answered.status != 429 && !running {
                drawing.key = new_key(ctx).unwrap_or(drawing.key);
            }
            // What was made to send it with is kept, whatever came of it.
            let set = answered.headers.iter();
            rekeyed.extend(
                set.filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
                    .cloned(),
            );
            drawing.checked = true;
            drawing.refuse(reader, &answered);
        } else {
            drawing.go(reader, input, from, go);
            left = Some(from);
        }
    }
    // Each time round goes back to an earlier step, so it ends.
    let choices = loop {
        // Where answers are checked every choice is named; a step shows its
        // own, and those it depends on or was just gone on from are held to
        // what there still is.
        let listed = drawing.depends_on(left);
        if let At::Step(now) = drawing.at {
            let unanswered = listed.iter().filter(|at| **at < now).find_map(|at| {
                let wrong = reader.problems(input, &form.steps.get(*at)?.fields, &answers)?;
                (!wrong.is_empty()).then_some((*at, wrong))
            });
            if let Some((at, wrong)) = unanswered {
                drawing.put_right(at, wrong);
                left = None;
                continue;
            }
        }
        let fields: Vec<&PageField> = listed
            .iter()
            .filter_map(|at| form.steps.get(*at))
            .flat_map(|step| &step.fields)
            .collect();
        let asking = Asking {
            request,
            request_id,
            reader,
            fields: &fields,
            answers: &answers,
            address: &[],
        };
        let refusal = match offered(app, executor, ctx, asking).await {
            Ok(choices) => {
                drawing.choose_again(reader, &listed, &choices);
                if drawing.at != At::Check {
                    break choices;
                }
                let sending = (drawing.key.clone(), drawing.csrf);
                let mut refusal = None;
                let sending = (sending.0.as_str(), sending.1);
                let above = form.shows.iter().map(|shows| (shows.route, &shows.given));
                let agreed = form.agreed.iter().map(|held| (held.route, &held.given));
                for (at, (route, given)) in above.chain(agreed).enumerate() {
                    let of = (route, given.as_slice());
                    match answered_now(app, executor, ctx, asking, of, sending).await {
                        Ok((body, cookies)) => {
                            rekeyed.extend(cookies);
                            // The list is asked for first, when there is one.
                            let drawn = match at.checked_sub(usize::from(form.shows.is_some())) {
                                None => match &form.shows {
                                    Some(shows) => {
                                        let above =
                                            listed_above(executor, ctx, reader, shows, &body).await;
                                        above.map(|(above, fault)| {
                                            drawing.above = above;
                                            broken = broken.take().or(fault);
                                        })
                                    }
                                    None => None,
                                },
                                Some(at) => form.agreed.get(at).and_then(|agreed| {
                                    drawing.agreed.extend(shown(app, reader, agreed, &body)?);
                                    Some(())
                                }),
                            };
                            if drawn.is_none() {
                                refusal = Some(Refused {
                                    answer: None,
                                    response: Box::new(cant(request_id)),
                                });
                                break;
                            }
                        }
                        Err(refused) => {
                            refusal = Some(refused);
                            break;
                        }
                    }
                }
                match refusal {
                    Some(refusal) => refusal,
                    None => break choices,
                }
            }
            Err(refusal) => refusal,
        };
        if !drawing.refused_answer(reader, &refusal) {
            return refused(*refusal.response);
        }
        left = None;
    };
    if let At::Step(now) = drawing.at {
        for asked in form.steps.get(now).iter().flat_map(|step| &step.fields) {
            let Asks::Record(held) = &asked.asks else {
                continue;
            };
            let listed = choices_of(&choices, &asked.name);
            let Some(component) = held.component.as_deref().filter(|_| !listed.is_empty()) else {
                continue;
            };
            let given = listed
                .iter()
                .map(|choice| (choice.item.clone(), choice.sent.clone()))
                .unzip();
            match super::component::question(app, executor, ctx, component, given, reader).await {
                Ok(element) => drawing.elements.push((asked.name.clone(), element)),
                // Jadpo's own choices are there, so the question still is.
                Err(fault) => broken = broken.or(fault),
            }
        }
    }
    let Some(body) = drawing.draw(reader, &choices) else {
        return refused(cant(request_id));
    };
    let step = match drawing.at {
        At::Check => Some(crate::analytics::CHECK),
        At::Step(at) => form.steps.get(at).map(|step| step.name.as_str()),
    };
    crate::analytics::reached(ctx, step.unwrap_or_default());
    let response = Response {
        status: drawing.status,
        code: drawing.code,
        headers: rekeyed,
        fault: broken,
        ..Response::default()
    };
    finish(
        app.table,
        &form.name,
        response,
        &body,
        locale,
        Cache::Back,
        &sites,
    )
}

/// The first step with an answer that can't be taken, and why.
fn first_wrong(
    reader: Reader<'_>,
    input: CodecId,
    form: &PageForm,
    answers: &Answers,
) -> Option<(usize, Vec<Wrong>)> {
    form.steps.iter().enumerate().find_map(|(at, step)| {
        let wrong = reader.problems(input, &step.fields, answers)?;
        (!wrong.is_empty()).then_some((at, wrong))
    })
}

impl Drawing<'_> {
    /// The steps whose choices are needed to draw where someone is, in
    /// order: its own, those it depends on, and the one `left` for it.
    fn depends_on(&self, left: Option<At>) -> Vec<usize> {
        let now = match self.at {
            At::Check => return (0..self.form.steps.len()).collect(),
            At::Step(now) => now,
        };
        let mut out = vec![now];
        out.extend(match left {
            Some(At::Step(left)) if left < now => Some(left),
            _ => None,
        });
        // A choice depends only on steps before its own.
        for (at, step) in self.form.steps.iter().enumerate().rev() {
            if !out.contains(&at) {
                continue;
            }
            let given = step
                .fields
                .iter()
                .filter_map(chosen_from)
                .flat_map(|choices| &choices.given);
            for name in given {
                out.extend(self.step_of(name).filter(|step| !out.contains(step)));
            }
        }
        out.sort_unstable();
        out
    }

    /// The step that asks for `name`.
    fn step_of(&self, name: &str) -> Option<usize> {
        self.form
            .steps
            .iter()
            .position(|step| step.fields.iter().any(|asked| asked.name == name))
    }

    /// Goes back to the first answer to the steps `listed` before this one
    /// that isn't there to choose any more.
    fn choose_again(&mut self, reader: Reader<'_>, listed: &[usize], choices: &Listed) {
        let now = match self.at {
            At::Check => self.form.steps.len(),
            At::Step(now) => now,
        };
        let answers = self.answers;
        let found = listed.iter().filter(|at| **at < now).find_map(|at| {
            let mut fields = self.form.steps.get(*at)?.fields.iter();
            Some((*at, fields.find(|asked| gone(asked, answers, choices))?))
        });
        let Some((at, asked)) = found else {
            return;
        };
        self.at = At::Step(at);
        if self.wrong.is_empty() && self.alert.is_none() {
            self.status = 422;
        }
        // A basket is short of something it can name.
        let short = answers.picked(&asked.name).find_map(|(id, count)| {
            let mut there = choices_of(choices, &asked.name).iter();
            let choice = there.find(|choice| choice.id == id && choice.lacks(count))?;
            let left = choice.short.as_ref().or(choice.left.as_ref())?;
            Some(format!("{}: {left}", choice.name))
        });
        let words = short.or_else(|| reader.wrong(asked, "variant"));
        self.wrong = words
            .map(|words| (asked.name.clone(), words))
            .into_iter()
            .collect();
    }

    /// Goes back to the answer a route was given and refused, saying why;
    /// whether there is one to go back to.
    fn refused_answer(&mut self, reader: Reader<'_>, refusal: &Refused) -> bool {
        let step = refusal
            .answer
            .as_ref()
            .and_then(|name| Some((name, self.step_of(name)?)))
            .filter(|(_, step)| match self.at {
                At::Check => true,
                At::Step(now) => *step < now,
            });
        let Some((name, step)) = step else {
            return false;
        };
        let json = serde_json::from_slice(&refusal.response.body).ok();
        let words = why(
            reader.app,
            &self.form.api,
            json.as_ref(),
            reader.locale,
            Some(reader.plan),
        );
        self.at = At::Step(step);
        self.status = refusal.response.status;
        self.code.clone_from(&refusal.response.code);
        self.alert = None;
        self.agreed.clear();
        self.above.clear();
        self.wrong = vec![(name.clone(), words)];
        true
    }

    /// Goes where `go` says from `from`, unless an answer has to be put
    /// right first.
    fn go(&mut self, reader: Reader<'_>, input: CodecId, from: At, go: &str) {
        let last = self.form.steps.len().saturating_sub(1);
        if let Some(name) = go.strip_prefix(CHANGE) {
            let step = self
                .form
                .steps
                .iter()
                .position(|step| step.fields.iter().any(|asked| asked.name == name));
            self.at = At::Step(step.unwrap_or(0));
            return;
        }
        let At::Step(at) = from else {
            // Going back from the end, or sending what isn't right yet.
            self.at = At::Step(last);
            if go != BACK
                && let Some((at, wrong)) = first_wrong(reader, input, self.form, self.answers)
            {
                self.put_right(at, wrong);
            }
            return;
        };
        if go == BACK {
            self.at = At::Step(at.saturating_sub(1));
            return;
        }
        let wrong = self
            .form
            .steps
            .get(at)
            .and_then(|step| reader.problems(input, &step.fields, self.answers))
            .unwrap_or_default();
        if !wrong.is_empty() {
            self.put_right(at, wrong);
            return;
        }
        if !self.checked && at < last {
            self.at = At::Step(at + 1);
            return;
        }
        match first_wrong(reader, input, self.form, self.answers) {
            Some((at, wrong)) => self.put_right(at, wrong),
            None => {
                self.at = At::Check;
                self.checked = true;
            }
        }
    }

    fn put_right(&mut self, at: usize, wrong: Vec<Wrong>) {
        self.at = At::Step(at);
        self.wrong = wrong;
        self.status = 422;
    }

    /// What the route said no to: beside the answer it is about, or over
    /// the answers when it is about none.
    fn refuse(&mut self, reader: Reader<'_>, answered: &Response) {
        self.at = At::Check;
        self.status = answered.status;
        self.code.clone_from(&answered.code);
        let json: Option<serde_json::Value> = serde_json::from_slice(&answered.body).ok();
        let fields: Vec<&PageField> = self.form.steps.iter().flat_map(|s| &s.fields).collect();
        let wrong = about(
            reader,
            &fields,
            &self.form.refused,
            &self.form.api,
            json.as_ref(),
        );
        let step = self.form.steps.iter().position(|step| {
            step.fields
                .iter()
                .any(|asked| wrong.iter().any(|(name, _)| *name == asked.name))
        });
        if let Some(step) = step {
            self.at = At::Step(step);
            self.wrong = wrong;
            return;
        }
        self.alert = Some(why(
            reader.app,
            &self.form.api,
            json.as_ref(),
            reader.locale,
            Some(reader.plan),
        ));
    }

    fn draw(&self, reader: Reader<'_>, listed: &Listed) -> Option<Body> {
        let form = self.form;
        let mut above = match &self.alert {
            Some(why) => alert(why),
            None if !self.wrong.is_empty() => alert(&reader.own("page_check_answers", &[])?),
            None => String::new(),
        };
        let mut out = String::new();
        let (title, name) = match self.at {
            At::Step(at) => {
                let step = form.steps.get(at)?;
                if form.steps.len() > 1 {
                    let (at, of) = ((at + 1).to_string(), form.steps.len().to_string());
                    let step = reader.own("page_step", &[("step", &at), ("steps", &of)])?;
                    above.push_str(&format!(
                        "<p class=\"step\">{}</p><progress value=\"{at}\" max=\"{of}\" aria-hidden=\"true\"></progress>",
                        escape_html(&step)
                    ));
                }
                if let Some(say) = &step.words.say {
                    out.push_str(&format!("<p>{}</p>", escape_html(&reader.says(say)?)));
                }
                (reader.says(&step.words.title)?, step.name.as_str())
            }
            At::Check => (reader.says(&form.check)?, CHECK),
        };
        let fields = match self.at {
            At::Step(at) => form.steps.get(at)?.fields.as_slice(),
            At::Check => &[],
        };
        out.push_str(&format!("<form method=\"post\"{}>", in_parts(fields)));
        out.push_str(&hidden(STEP, name));
        out.push_str(&hidden(KEY, &self.key));
        if let Some(csrf) = self.csrf {
            out.push_str(&hidden(CSRF, csrf));
        }
        if self.checked {
            out.push_str(&hidden(CHECKED, "1"));
        }
        // What the other steps were answered goes with this one.
        for (at, step) in form.steps.iter().enumerate() {
            if self.at == At::Step(at) {
                continue;
            }
            for asked in &step.fields {
                for (name, answer) in self.answers.all(asked) {
                    if !answer.trim().is_empty() {
                        let answer = self.answers.drawn(name, answer.trim());
                        out.push_str(&hidden(&escape_html(name), answer));
                    }
                }
            }
        }
        match self.at {
            At::Step(at) => self.step(reader, at, form.steps.get(at)?, listed, &mut out)?,
            At::Check => self.check(reader, listed, &mut out)?,
        }
        out.push_str("</form>");
        Some(Body {
            about: String::new(),
            card: None,
            main: String::new(),
            above,
            title: escape_html(&title),
            inside: out,
        })
    }

    fn step(
        &self,
        reader: Reader<'_>,
        at: usize,
        step: &PageStep,
        listed: &Listed,
        out: &mut String,
    ) -> Option<()> {
        // Pressing return in a basket goes on, as anywhere else, and never
        // adds what happens to come first.
        if step.fields.iter().any(|asked| {
            matches!(asked.asks, Asks::Basket(_)) || self.answers.held(&asked.name).is_some()
        }) {
            out.push_str(&format!(
                "<button type=\"submit\" class=\"first\" name=\"{GO}\" value=\"{NEXT}\" tabindex=\"-1\" aria-hidden=\"true\"></button>"
            ));
        }
        for asked in &step.fields {
            let control = reader.control("", asked, self.answers, &self.wrong, listed)?;
            let element = self.elements.iter().find(|(name, _)| *name == asked.name);
            // Beside what it stands in for, under the same question.
            match element.zip(control.strip_suffix(FIELDSET_END)) {
                Some(((_, element), control)) => {
                    out.push_str(control);
                    out.push_str(element);
                    out.push_str(FIELDSET_END);
                }
                None => out.push_str(&control),
            }
        }
        // Pressing return presses the first button, so going on is first.
        out.push_str(BUTTONS);
        out.push_str(&button(
            NEXT,
            "primary",
            &reader.own("page_continue", &[])?,
            None,
        ));
        if at > 0 {
            out.push_str(&button(BACK, "quiet", &reader.own("page_back", &[])?, None));
        }
        out.push_str("</div>");
        Some(())
    }

    fn check(&self, reader: Reader<'_>, listed: &Listed, out: &mut String) -> Option<()> {
        let change = reader.own("page_change", &[])?;
        out.push_str(&self.above);
        out.push_str("<dl class=\"answers\">");
        for asked in self.form.steps.iter().flat_map(|step| &step.fields) {
            let label = reader.says(&asked.label)?;
            let answer = reader.answered(asked, self.answers, listed)?;
            out.push_str(&format!(
                "<div><dt>{}</dt><dd>{}</dd><dd>{}</dd></div>",
                escape_html(&label),
                escape_html(&answer).replace('\n', "<br>"),
                button(
                    &format!("{CHANGE}{}", asked.name),
                    "link",
                    &change,
                    Some(&format!("{change}: {label}")),
                )
            ));
        }
        for agreed in &self.agreed {
            out.push_str(&format!(
                "<div><dt>{}</dt><dd><strong>{}</strong></dd></div>",
                escape_html(&agreed.label),
                escape_html(&agreed.says)
            ));
        }
        out.push_str("</dl>");
        // What is sent is what was shown, so the route can tell it changed.
        for agreed in &self.agreed {
            let name = format!("{AGREED}{}", agreed.name);
            out.push_str(&hidden(&name, &agreed.sent));
        }
        out.push_str(BUTTONS);
        out.push_str(&button(
            SEND,
            "primary",
            &reader.says(&self.form.send)?,
            None,
        ));
        out.push_str(&button(BACK, "quiet", &reader.own("page_back", &[])?, None));
        out.push_str("</div>");
        Some(())
    }
}

/// What is wrong with which of `fields`, from a route's refusal: the answer
/// `refused` sends its code back to, or those its `invalid_input` names.
pub(super) fn about(
    reader: Reader<'_>,
    fields: &[&PageField],
    refused: &[(String, String)],
    api: &str,
    answered: Option<&serde_json::Value>,
) -> Vec<Wrong> {
    let Some(error) = answered.and_then(|json| json.get("error")) else {
        return Vec::new();
    };
    let code = error.get("code").and_then(|code| code.as_str());
    if let Some((_, name)) = refused.iter().find(|(held, _)| Some(held.as_str()) == code) {
        let words = why(reader.app, api, answered, reader.locale, Some(reader.plan));
        return vec![(name.clone(), words)];
    }
    let problems = error
        .get("details")
        .and_then(|details| details.get("problems"))
        .and_then(|problems| problems.as_array());
    let mut out: Vec<Wrong> = Vec::new();
    for problem in problems.into_iter().flatten() {
        let text = |name: &str| problem.get(name).and_then(|text| text.as_str());
        let (Some(name), Some(rule)) = (text("field"), text("rule")) else {
            continue;
        };
        let asked = fields.iter().find(|asked| asked.name == of(name));
        if let Some(asked) = asked
            && !out.iter().any(|(held, _)| *held == asked.name)
            && let Some(words) = reader.wrong(asked, rule)
        {
            out.push((asked.name.clone(), words));
        }
    }
    out
}

pub(super) fn hidden(name: &str, value: &str) -> String {
    format!(
        "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
        escape_html(value)
    )
}

fn button(go: &str, look: &str, words: &str, called: Option<&str>) -> String {
    let called = called.map_or_else(String::new, |called| {
        format!(" aria-label=\"{}\"", escape_html(called))
    });
    format!(
        "<button type=\"submit\" class=\"{look}\" name=\"{GO}\" value=\"{go}\"{called}>{}</button>",
        escape_html(words)
    )
}

/// The form's route called with every answer.
async fn submit<'s>(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    drawing: &Drawing<'_>,
    field: &impl Fn(&str) -> Option<&'s str>,
) -> Response {
    let fields = drawing.form.steps.iter().flat_map(|step| &step.fields);
    let mut body = body(app, fields, drawing.answers);
    body.extend(drawing.form.agreed.iter().filter_map(|agreed| {
        let sent = field(&format!("{AGREED}{}", agreed.name))?;
        Some((agreed.name.clone(), serde_json::from_str(sent).ok()?))
    }));
    let calling = super::pages::Calling {
        address: &[],
        number: drawing.form.submit,
        row: &[],
        body: Some(serde_json::Value::Object(body).to_string().into_bytes()),
        key: Some(&drawing.key),
        csrf: field(CSRF),
        late: false,
    };
    super::pages::called_with_kept(app, executor, ctx, request, request_id, &calling)
        .await
        .map_or_else(
            |refused| *refused,
            |(mut answered, cookies)| {
                answered.headers.extend(cookies);
                answered
            },
        )
}

/// The address of the page of what the route made, from its answer.
fn opens(form: &PageForm, answered: &[u8]) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(answered).ok()?;
    super::listing::address(&form.opens, &form.from, &json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_std::pages::PageSegment;

    #[test]
    fn a_problem_inside_an_answer_is_that_answers() {
        assert_eq!(of("address.postcode"), "address");
        assert_eq!(of("lines[0].quantity"), "lines");
        assert_eq!(of("name"), "name");
    }

    #[test]
    fn a_basket_holds_each_once_and_none_of_nothing() {
        let sent: Vec<(String, String)> = [
            ("lines.a", "2"),
            ("lines.b", "0"),
            ("lines.c", " "),
            ("lines.a", "9"),
            ("lines.", "1"),
            ("linesman.d", "1"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .to_vec();
        let mut answers = Answers(picks(&sent, "lines"), Files::default());
        let held = |answers: &Answers| -> Vec<(String, String)> {
            answers
                .picked("lines")
                .map(|(id, count)| (id.to_string(), count.to_string()))
                .collect()
        };
        let pair = |id: &str, count: &str| (id.to_string(), count.to_string());
        assert_eq!(held(&answers), [pair("a", "2")]);
        assert!(answers.change("add:lines.a"));
        assert!(answers.change("add:lines.b"));
        assert_eq!(held(&answers), [pair("a", "3"), pair("b", "1")]);
        assert!(answers.change("remove:lines.a"));
        assert_eq!(held(&answers), [pair("b", "1")]);
        assert!(!answers.change("next"));
    }

    #[test]
    fn a_line_that_opens_holds_only_text() {
        assert_eq!(
            plain("Sam &lt;b&gt; <span class=\"price\">£3</span>"),
            "Sam &lt;b&gt; £3"
        );
    }

    #[test]
    fn a_form_opens_the_record_it_made() {
        let form = PageForm {
            name: String::new(),
            path: Vec::new(),
            opens: vec![
                PageSegment::Fixed("orders".into()),
                PageSegment::Param("order_id".into()),
            ],
            from: vec![("order_id".into(), "id".into())],
            chosen: Vec::new(),
            submit: 0,
            api: String::new(),
            steps: Vec::new(),
            check: entry(),
            send: entry(),
            refused: Vec::new(),
            agreed: Vec::new(),
            shows: None,
        };
        let opened = opens(&form, br#"{"id":"a/../b"}"#);
        assert_eq!(opened.as_deref(), Some("/orders/a%2F..%2Fb"));
        assert_eq!(opens(&form, b"{}"), None);
    }

    fn entry() -> TranslationEntry {
        TranslationEntry {
            key: String::new(),
            params: Vec::new(),
            wordings: Vec::new(),
        }
    }
}
