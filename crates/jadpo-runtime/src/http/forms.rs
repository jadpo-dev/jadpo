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
use jadpo_std::{HttpMethod, LocalePlan, Num};
use jadpo_value::json::Path;
use jadpo_value::{Money, Rounding, Value, money};

use super::fields;
use super::html;
use super::look::Sites;
use super::pages::{
    Body, CSRF, Cache, ELSEWHERE, KEY, called, field, finish, message, tag, translated, why,
};
use super::parts::{
    self, Agreed, Asked, Basket, Kind, Line, Page, Part, Question, Rows, Shot, Waiting,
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
pub(super) const STEP: &str = "_step";
/// How a switch says what it is.
pub(super) const SWITCH_YES: &str = "yes";
pub(super) const SWITCH_NO: &str = "no";
/// Which way to go: [`NEXT`], [`BACK`], [`SEND`], or [`CHANGE`] and the
/// answer to go back to.
pub(super) const GO: &str = "_go";
/// Whether the answers have all been checked once, so a changed one goes
/// straight back to checking.
const CHECKED: &str = "_checked";

/// The start of the name something agreed to is sent under.
pub(super) const AGREED: &str = "_agreed.";

const CHECK: &str = "_check";
pub(super) const NEXT: &str = "next";
pub(super) const BACK: &str = "back";
pub(super) const SEND: &str = "send";
pub(super) const CHANGE: &str = "change.";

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
                    let held = if *held { SWITCH_YES } else { SWITCH_NO };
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
pub(super) const ADD: &str = "add:";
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

/// What is said of an answer that is [`gone`]: a basket is short of something
/// it can name.
fn says_gone(
    reader: Reader<'_>,
    asked: &PageField,
    answers: &Answers,
    listed: &Listed,
) -> Option<String> {
    let short = answers.picked(&asked.name).find_map(|(id, count)| {
        let mut there = choices_of(listed, &asked.name).iter();
        let choice = there.find(|choice| choice.id == id && choice.lacks(count))?;
        let left = choice.short.as_ref().or(choice.left.as_ref())?;
        Some(format!("{}: {left}", choice.name))
    });
    short.or_else(|| reader.wrong(asked, "variant"))
}

fn is_basket(asked: &PageField) -> bool {
    matches!(asked.asks, Asks::Basket(_))
}

/// Whether what `fields` are chosen from is listed again as a button is
/// pressed: when one depends on another's answer, and for a basket, which
/// holds no more than there are.
pub(super) fn offers(fields: &[PageField]) -> bool {
    depends(fields) || fields.iter().any(is_basket)
}

/// Whether `go` only changes what has been answered for `fields`, which
/// presses nothing: one more of something in a basket, or what is taken out
/// of one, as is a file that waits.
pub(super) fn changes(fields: &[PageField], go: &str) -> bool {
    let adds = |held: &str| {
        fields.iter().filter(|asked| is_basket(asked)).any(|asked| {
            let id = held.strip_prefix(asked.name.as_str());
            id.is_some_and(|id| id.starts_with('.'))
        })
    };
    go.starts_with(REMOVE) || go.strip_prefix(ADD).is_some_and(adds)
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
    /// Its picture; none when its list shows none.
    photo: Option<Shot>,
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
    fn file(&self, file: &PageFile, name: &str, answers: &Answers) -> Option<Asked> {
        let limit = shown_size(file.max_size);
        let takes = match file.types.is_empty() {
            true => self.own("page_file_size", &[("limit", &limit)])?,
            false => self.own(
                "page_file_takes",
                &[("types", &kinds(file)), ("limit", &limit)],
            )?,
        };
        let held = match answers.held(name) {
            Some(held) => Some(Waiting {
                sealed: held.sealed.clone(),
                name: match held.name.is_empty() {
                    true => self.own("page_file_unnamed", &[])?,
                    false => held.name.clone(),
                },
                remove: self.own("page_file_remove", &[])?,
            }),
            None => None,
        };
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
        Some(Asked::File {
            takes,
            accept: accept.join(","),
            most: file.max_size,
            over: self.unkept(file, Unkept::TooLarge)?,
            held,
        })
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

    /// One answer to fill in, its problem beside it, as what it is `within`
    /// asks for it. `at` keeps its ids apart from those of the page's other
    /// forms.
    pub fn question(
        &self,
        at: &str,
        asked: &PageField,
        answers: &Answers,
        wrong: &[Wrong],
        listed: &Listed,
        within: In,
    ) -> Option<Question> {
        let told = wrong.iter().find(|(field, _)| *field == asked.name);
        Some(Question {
            id: format!("{at}{}", asked.name),
            name: asked.name.clone(),
            label: self.says(&asked.label)?,
            hint: match &asked.hint {
                Some(hint) => Some(self.says(hint)?),
                None => None,
            },
            wrong: told.map(|(_, told)| told.clone()),
            low: asked.low,
            high: asked.from.is_some(),
            asks: self.asked(asked, answers, listed, within)?,
            element: None,
        })
    }

    /// What `asked` is answered with.
    fn asked(
        &self,
        asked: &PageField,
        answers: &Answers,
        listed: &Listed,
        within: In,
    ) -> Option<Asked> {
        let (search, any) = match within {
            In::Form => (false, None),
            In::Search { any } => (true, any),
        };
        if let Some(control) = fields::control(*self, asked, answers, search) {
            return control;
        }
        let name = &asked.name;
        let answer = answers.get(name);
        let line = |kind| {
            Some(Asked::Line {
                kind,
                value: answer.to_string(),
            })
        };
        let (asks, many) = match &asked.asks {
            Asks::Several(of) => (of.as_ref(), true),
            asks => (asks, false),
        };
        let picked = |value: &str, gone: bool| match many {
            true => !gone && answers.picked(name).any(|(held, _)| held == value),
            false => value == answer,
        };
        let plain = |value: &str, name: String| parts::Choice {
            value: value.to_string(),
            name,
            price: None,
            left: None,
            gone: false,
            photo: None,
            picked: picked(value, false),
        };
        let choices: Vec<parts::Choice> = match asks {
            Asks::Several(_) => return None,
            Asks::Basket(basket) => {
                let choices = choices_of(listed, name);
                return self
                    .basket(name, basket, answers, choices)
                    .map(Asked::Basket);
            }
            Asks::File(file) => return self.file(file, name, answers),
            Asks::Text if fields::long(asked).is_some() || answer.contains('\n') => {
                return Some(Asked::Lines {
                    value: answer.to_string(),
                    room: fields::room(*self, asked)?,
                });
            }
            Asks::Text => return line(Kind::Text),
            Asks::Email => return line(Kind::Email),
            Asks::Url => return line(Kind::Url),
            Asks::Date => return line(Kind::Date),
            Asks::Time => return line(Kind::Time),
            Asks::Moment => return line(Kind::Moment),
            Asks::Dates => return fields::dates(*self, asked, answers),
            Asks::Whole { .. } => return line(Kind::Whole),
            Asks::Decimal => return line(Kind::Decimal),
            Asks::Flag => vec![
                plain("yes", self.own("page_yes", &[])?),
                plain("no", self.own("page_no", &[])?),
            ],
            Asks::Value { values, words } => values
                .iter()
                .map(|value| Some(plain(value, called(words, value, self.locale, self.plan)?)))
                .collect::<Option<_>>()?,
            Asks::Record(choices) => {
                let found = choices_of(listed, name);
                if found.is_empty() {
                    return Some(Asked::Nothing(self.says(&choices.none)?));
                }
                found
                    .iter()
                    .map(|choice| parts::Choice {
                        value: choice.id.clone(),
                        name: choice.name.clone(),
                        price: choice.price.clone(),
                        left: choice.left.clone(),
                        gone: choice.gone,
                        photo: choice.photo.clone(),
                        picked: picked(&choice.id, choice.gone),
                    })
                    .collect()
            }
        };
        // A picture has no place in a closed list, nor has a component.
        let pictured = choices.iter().any(|choice| choice.photo.is_some())
            || matches!(asks, Asks::Record(choices) if choices.component.is_some());
        let brief = !many
            && any.is_none()
            && matches!(asks, Asks::Record(choices) if choices.component.is_none())
            && choices
                .iter()
                .all(|one| one.price.is_none() && one.name.chars().count() <= BRIEF);
        if many {
            return Some(Asked::Several { search, choices });
        }
        let shown = if brief { BRIEF_SHOWN } else { SHOWN };
        if any.is_none() && (choices.len() <= shown || pictured) {
            return Some(Asked::One { brief, choices });
        }
        Some(Asked::List {
            choose: match any {
                Some(any) => any,
                None => self.own("page_choose", &[])?,
            },
            no_match: match choices.len() > fields::SEARCHED {
                true => Some(self.own("page_no_match", &[])?),
                false => None,
            },
            choices,
        })
    }

    /// What is picked and how many of each, what it comes to, and the rest
    /// of what there is to add.
    fn basket(
        &self,
        name: &str,
        basket: &PageBasket,
        answers: &Answers,
        choices: &[Choice],
    ) -> Option<Basket> {
        let lines = choices.iter().map(|choice| {
            let held = format!("{name}.{}", choice.id);
            let count = answers.get(&held);
            let left = match &choice.short {
                Some(short) if choice.lacks(count) => Some((short.clone(), true)),
                _ => choice.left.clone().map(|left| (left, false)),
            };
            let press = match count.is_empty() {
                false => Some(&basket.remove),
                true if choice.gone => None,
                true => Some(&basket.add),
            };
            Some(Line {
                name: choice.name.clone(),
                photo: choice.photo.clone(),
                price: choice.price.clone(),
                left,
                count: match count.is_empty() {
                    true => None,
                    false => Some((count.to_string(), self.said(&basket.counted, &choice.item)?)),
                },
                press: match press {
                    Some(words) => Some(self.said(words, &choice.item)?),
                    None => None,
                },
                held,
            })
        });
        Some(Basket {
            lines: lines.collect::<Option<_>>()?,
            none: self.says(&basket.choices.none)?,
            total: self.total(name, basket, answers, choices),
        })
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

/// Whether a file is asked for among `fields`.
pub(super) fn asks_file(fields: &[PageField]) -> bool {
    fields.iter().any(|asked| file(asked).is_some())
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
pub(super) fn pictured<'l>(listed: &'l Listed, name: &str, id: &str) -> Option<&'l Shot> {
    choices_of(listed, name)
        .iter()
        .find(|choice| choice.id == id)
        .and_then(|choice| choice.photo.as_ref())
        .filter(|photo| matches!(photo, Shot::Photo { .. }))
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
                        is_basket(asked)
                            || !given(asked).is_empty()
                            || fields.iter().any(|held| given(held).contains(&asked.name))
                    };
                    for asked in ready {
                        if depended(asked)
                            && gone(asked, answers, &listed)
                            && let Some(words) = says_gone(self.reader, asked, answers, &listed)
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
pub(super) const ASKED: &str = "_asked";

/// Those of `ready` that depend on an answer, which a button says it has
/// asked for.
pub(super) fn now_asked(ready: &[&PageField]) -> Vec<String> {
    ready
        .iter()
        .filter(|asked| !given(asked).is_empty())
        .map(|asked| asked.name.clone())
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
async fn listed_above<'p>(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    reader: Reader<'_>,
    shows: &'p PageChecked,
    answered: &[u8],
) -> Option<(Rows<'p>, Option<Box<crate::Fault>>)> {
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
                photo: photo::of_many(reader, choices.photo.as_ref(), &item)?,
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
    /// What is listed above them there.
    above: Option<Rows<'a>>,
    /// Each question a component of the app's own draws, as it drew it.
    elements: Vec<(String, parts::Element)>,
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
        above: None,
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
                                            drawing.above = Some(above);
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
    let data = sites.around.data.is_some();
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
            match super::component::question(app, executor, ctx, component, given, reader, data)
                .await
            {
                Ok(element) => drawing.elements.push((asked.name.clone(), element)),
                // Jadpo's own choices are there, so the question still is.
                Err(fault) => broken = broken.or(fault),
            }
        }
    }
    let Some(body) = drawing.page(reader, &choices) else {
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
        &Body::of(body, &sites),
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

impl<'a> Drawing<'a> {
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
        self.wrong = says_gone(reader, asked, answers, choices)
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
        self.above = None;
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

    /// Where someone is in the form. What was read for it alone goes into
    /// it, so it is asked for once.
    fn page(&mut self, reader: Reader<'_>, listed: &Listed) -> Option<Page<'a>> {
        let form = self.form;
        let mut above = Vec::new();
        match &self.alert {
            Some(why) => above.push(Part::Alert(why.clone())),
            None if !self.wrong.is_empty() => {
                above.push(Part::Alert(reader.own("page_check_answers", &[])?));
            }
            None => {}
        }
        let mut inside = Vec::new();
        let mut sends = vec![(KEY.to_string(), self.key.clone())];
        sends.extend(self.csrf.map(|csrf| (CSRF.to_string(), csrf.to_string())));
        if self.checked {
            sends.push((CHECKED.to_string(), "1".to_string()));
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
                        sends.push((name.clone(), answer.to_string()));
                    }
                }
            }
        }
        let back = Some(reader.own("page_back", &[])?);
        let (title, drawn) = match self.at {
            At::Step(at) => {
                let step = form.steps.get(at)?;
                if form.steps.len() > 1 {
                    let (at, of) = (at + 1, form.steps.len());
                    let args = [("step", &*at.to_string()), ("steps", &*of.to_string())];
                    let says = reader.own("page_step", &args)?;
                    above.push(Part::Step { says, at, of });
                }
                if let Some(say) = &step.words.say {
                    inside.push(Part::Say(reader.says(say)?));
                }
                let drawn = parts::Form {
                    step: &step.name,
                    sends,
                    files: asks_file(&step.fields),
                    at: self.step(reader, step, listed)?,
                    on: reader.own("page_continue", &[])?,
                    back: back.filter(|_| at > 0),
                };
                (reader.says(&step.words.title)?, drawn)
            }
            At::Check => {
                let drawn = parts::Form {
                    step: CHECK,
                    sends,
                    files: false,
                    at: self.check(reader, listed)?,
                    on: reader.says(&form.send)?,
                    back,
                };
                (reader.says(&form.check)?, drawn)
            }
        };
        inside.push(Part::Form(drawn));
        Some(Page {
            about: String::new(),
            card: None,
            script: parts::Script::default(),
            after: Vec::new(),
            above,
            title,
            inside,
        })
    }

    fn step(
        &mut self,
        reader: Reader<'_>,
        step: &PageStep,
        listed: &Listed,
    ) -> Option<parts::At<'a>> {
        let mut asks = Vec::new();
        for asked in &step.fields {
            let mut question =
                reader.question("", asked, self.answers, &self.wrong, listed, In::Form)?;
            let mut elements = self.elements.iter_mut();
            let element = elements.find(|(name, _)| *name == asked.name);
            question.element = element.map(|(_, element)| std::mem::take(element));
            asks.push(question);
        }
        let first = step.fields.iter().any(|asked| {
            matches!(asked.asks, Asks::Basket(_)) || self.answers.held(&asked.name).is_some()
        });
        Some(parts::At::Step { asks, first })
    }

    fn check(&mut self, reader: Reader<'_>, listed: &Listed) -> Option<parts::At<'a>> {
        let form: &'a PageForm = self.form;
        let mut answers = Vec::new();
        for asked in form.steps.iter().flat_map(|step| &step.fields) {
            let label = reader.says(&asked.label)?;
            let answer = reader.answered(asked, self.answers, listed)?;
            answers.push((asked.name.as_str(), label, answer));
        }
        Some(parts::At::Check {
            above: self.above.take(),
            change: reader.own("page_change", &[])?,
            answers,
            agreed: std::mem::take(&mut self.agreed),
        })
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

/// `value`, sent as `name` with the form it is in, as HTML.
pub(super) fn hidden(name: &str, value: &str) -> String {
    html::drawn(|out| html::hidden(out, name, value))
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
