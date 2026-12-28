//! What a page asks for (area 22, "Forms"; chunk PG6b): the answers someone
//! gives, read and drawn, and a journey's form, one step at a time. It needs
//! no script. The server keeps nothing between steps: what was answered goes
//! to the page and comes back with the next step, so a form left half done
//! leaves nothing behind.

use jadpo_std::http::{CSRF_HEADER, Codec, CodecId};
use jadpo_std::pages::{Asks, PageChoices, PageField, PageForm, PageStep};
use jadpo_std::translation::TranslationEntry;
use jadpo_std::{HttpMethod, LocalePlan, Num, email::escape_html};
use jadpo_value::Value;
use jadpo_value::json::Path;

use super::pages::{
    Body, CSRF, Cache, ELSEWHERE, KEY, alert, called, field, finish, form as sent_form, message,
    said, tag, translated, why,
};
use super::trie::Found;
use super::{
    App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, ROUTE_NOT_FOUND, Request, Response,
    by_address, identity, limited_request, runtime_failure,
};
use crate::{Ctx, Executor};

/// The step whose answers are being sent; [`CHECK`] where they are checked.
const STEP: &str = "_step";
/// Which way to go: [`NEXT`], [`BACK`], [`SEND`], or [`CHANGE`] and the
/// answer to go back to.
const GO: &str = "_go";
/// Whether the answers have all been checked once, so a changed one goes
/// straight back to checking.
const CHECKED: &str = "_checked";

const CHECK: &str = "_check";
const NEXT: &str = "next";
const BACK: &str = "back";
const SEND: &str = "send";
const CHANGE: &str = "change.";

/// What a form's own buttons are held in, side by side.
pub(super) const BUTTONS: &str = "<div class=\"buttons\">";

/// More choices than this are a list that opens, rather than all shown.
const SHOWN: usize = 7;
/// Text that may be longer than this is written in a box of several lines.
const ONE_LINE: u64 = 200;

/// Whose words a page is drawn in.
#[derive(Clone, Copy)]
pub(super) struct Reader<'a> {
    pub app: &'a App<'a>,
    pub locale: u32,
    pub plan: &'a LocalePlan,
}

/// What was answered, by field, as it was sent.
#[derive(Clone, Debug, Default)]
pub(super) struct Answers(Vec<(String, String)>);

impl Answers {
    /// The answers to `fields` in what a form sent; a browser sends a line's
    /// end as two characters, which count as one.
    pub fn of<'f>(sent: &[(String, String)], fields: impl Iterator<Item = &'f PageField>) -> Self {
        Answers(
            fields
                .filter_map(|asked| {
                    let (_, value) = sent.iter().find(|(name, _)| *name == asked.name)?;
                    Some((asked.name.clone(), value.replace("\r\n", "\n")))
                })
                .collect(),
        )
    }

    /// The answer to `name`, without the space around it; empty when there
    /// is none.
    pub fn get(&self, name: &str) -> &str {
        self.0
            .iter()
            .find(|(held, _)| held == name)
            .map_or("", |(_, value)| value.trim())
    }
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
                    (_, text) => text.into(),
                }
            };
            Some((asked.name.clone(), value))
        })
        .collect()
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
        said(entry, &Value::None, self.locale, self.plan).ok()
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
            (Asks::Flag | Asks::Value { .. } | Asks::Record(_), _) => "page_choice_required",
            (_, "required") => "page_answer_required",
            (Asks::Whole { .. } | Asks::Decimal, "type" | "format" | "malformed") => {
                "page_answer_number"
            }
            (Asks::Date, _) => "page_answer_date",
            (Asks::Email, "type" | "format") => "page_answer_email",
            _ => "page_answer_invalid",
        };
        self.own(key, &[])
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
            let Some(problem) = found
                .iter()
                .find(|problem| of(&problem.field) == asked.name)
            else {
                continue;
            };
            out.push((asked.name.clone(), self.wrong(asked, &problem.rule)?));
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
        self.picked(at, asked, answers, wrong, listed, None)
    }

    /// The same for an answer that may be left open, which `any` calls so
    /// when it is one of a few.
    pub fn picked(
        &self,
        at: &str,
        asked: &PageField,
        answers: &Answers,
        wrong: &[Wrong],
        listed: &Listed,
        any: Option<String>,
    ) -> Option<String> {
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
        let mut more = String::new();
        if !described.is_empty() {
            more = format!(" aria-describedby=\"{}\"", described.join(" "));
        }
        if told.is_some() {
            more.push_str(" aria-invalid=\"true\"");
        }
        let answer = answers.get(name);
        let value = escape_html(answer);
        let typed = |kind: &str| {
            format!(
                "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<input id=\"{id}\" name=\"{name}\" {kind} value=\"{value}\"{more}></div>"
            )
        };
        let options = match &asked.asks {
            Asks::Text => {
                let long = self
                    .rule(asked.codec, |rules| rules.max_length)
                    .is_some_and(|most| most > ONE_LINE);
                if long || answer.contains('\n') {
                    // A browser drops one line's end after the tag.
                    return Some(format!(
                        "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<textarea id=\"{id}\" name=\"{name}\" rows=\"5\"{more}>\n{value}</textarea></div>"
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
            Asks::Whole { .. } => return Some(typed("type=\"text\" inputmode=\"numeric\"")),
            Asks::Decimal => return Some(typed("type=\"text\" inputmode=\"decimal\"")),
            Asks::Flag => vec![
                ("yes", escape_html(&self.own("page_yes", &[])?), false),
                ("no", escape_html(&self.own("page_no", &[])?), false),
            ],
            Asks::Value { values, words } => values
                .iter()
                .map(|value| {
                    let called = called(words, value, self.locale, self.plan)?;
                    Some((value.as_str(), escape_html(&called), false))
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
                        (choice.id.as_str(), words, choice.gone)
                    })
                    .collect()
            }
        };
        if any.is_some() || options.len() > SHOWN {
            let choose = match any {
                Some(any) => any,
                None => self.own("page_choose", &[])?,
            };
            let choose = escape_html(&choose);
            let mut out = format!(
                "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<select id=\"{id}\" name=\"{name}\"{more}><option value=\"\">{choose}</option>"
            );
            for (value, words, gone) in options {
                let words = plain(&words);
                let picked = if value == answer { " selected" } else { "" };
                let held = if gone { " disabled" } else { "" };
                let value = escape_html(value);
                out.push_str(&format!(
                    "<option value=\"{value}\"{picked}{held}>{words}</option>"
                ));
            }
            out.push_str("</select></div>");
            return Some(out);
        }
        let mut out = format!(
            "<fieldset class=\"field\"{more}><legend>{label}</legend>{about}<div class=\"choices\">"
        );
        for (at, (value, words, gone)) in options.into_iter().enumerate() {
            let picked = if value == answer { " checked" } else { "" };
            let held = if gone { " disabled" } else { "" };
            let value = escape_html(value);
            out.push_str(&format!(
                "<div class=\"choice\"><input type=\"radio\" id=\"{id}-{at}\" name=\"{name}\" value=\"{value}\"{picked}{held}><label for=\"{id}-{at}\">{words}</label></div>"
            ));
        }
        out.push_str("</div></fieldset>");
        Some(out)
    }

    /// What was answered, as someone checking it reads it.
    fn answered(&self, asked: &PageField, answers: &Answers, listed: &Listed) -> Option<String> {
        let answer = answers.get(&asked.name);
        if answer.is_empty() {
            return Some(String::new());
        }
        match &asked.asks {
            Asks::Flag if answer == "yes" => self.own("page_yes", &[]),
            Asks::Flag => self.own("page_no", &[]),
            Asks::Value { words, .. } => called(words, answer, self.locale, self.plan),
            Asks::Record(_) => choices_of(listed, &asked.name)
                .iter()
                .find(|choice| choice.id == answer)
                .map(|choice| choice.name.clone()),
            Asks::Date | Asks::Whole { .. } | Asks::Decimal => {
                let json = body(self.app, std::iter::once(asked), answers).remove(&asked.name)?;
                let value =
                    self.app
                        .codecs
                        .read(asked.codec, &json, &Path::default(), &mut Vec::new())?;
                self.shows(&value)
            }
            Asks::Text | Asks::Email | Asks::Url => Some(answer.to_string()),
        }
    }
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

/// What each of `fields` that is chosen from a route may be, each route
/// called as this caller calls it; the first refusal, when one refuses.
pub(super) async fn listed<'f>(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    fields: impl Iterator<Item = &'f PageField>,
    reader: Reader<'_>,
) -> Result<Listed, Box<Response>> {
    let mut out = Vec::new();
    for asked in fields {
        let Asks::Record(choices) = &asked.asks else {
            continue;
        };
        let Some((call, found)) = call(app, choices.route, request) else {
            return Err(Box::new(runtime_failure(ROUTE_NOT_FOUND, request_id, None)));
        };
        let answered =
            crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await;
        if answered.status != 200 {
            return Err(Box::new(answered));
        }
        let rows =
            rows(reader, choices, &answered.body).ok_or_else(|| Box::new(cant(request_id)))?;
        out.push((asked.name.clone(), rows));
    }
    Ok(out)
}

/// The compiler proves a page's words and what its routes answer agree, so
/// a page that can't be drawn is a defect in Jadpo, and says nothing of why.
fn cant(request_id: &str) -> Response {
    runtime_failure(super::INTERNAL_FAULT, request_id, None)
}

fn rows(reader: Reader<'_>, choices: &PageChoices, answered: &[u8]) -> Option<Vec<Choice>> {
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
            let price = match &choices.price {
                Some(price) => reader.shows(field(&item, price)?),
                None => None,
            };
            let (left, gone) = match &choices.left {
                Some(left) => {
                    let gone = matches!(field(&item, &left.field)?, Value::Int(n) if *n <= 0);
                    let words = if gone { &left.none } else { &left.some };
                    let words = said(words, &item, reader.locale, reader.plan).ok()?;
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
            })
        })
        .collect()
}

/// `request` as a caller of route `number`, whose address holds no
/// placeholder, would send it.
pub(super) fn call(app: &App<'_>, number: u32, request: &Request) -> Option<(Request, Found)> {
    super::pages::asked(app.table, &[], number, request).map(|(mut call, found)| {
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
    // A refusal that no step can put right is a page of its own.
    let refused = |refused: Response| {
        let json = serde_json::from_slice(&refused.body).ok();
        let body = message(&why(app, &form.api, json.as_ref(), locale, locales));
        finish(app.table, &form.name, refused, &body, locale, Cache::Never)
    };
    let Some(plan) = locales else {
        return refused(cant(request_id));
    };
    if let Some(limited) = by_address(ctx, request_id).await {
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
                    _ => super::sign_in_page::instead(app, request, &why),
                };
                return instead.unwrap_or_else(|| refused(why));
            }
        }
    }
    let reader = Reader { app, locale, plan };
    let posted = if sent { sent_form(request) } else { Vec::new() };
    let field = |name: &str| {
        posted
            .iter()
            .find(|(held, _)| held == name)
            .map(|(_, value)| value.as_str())
    };
    let answers = Answers::of(&posted, form.steps.iter().flat_map(|step| &step.fields));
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
        checked: field(CHECKED).is_some(),
        key,
        csrf: identity::csrf_token(app.table, request),
        status: 200,
        code: None,
    };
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
        if go == SEND && from == At::Check && first_wrong(reader, input, form, &answers).is_none() {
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
            drawing.checked = true;
            drawing.refuse(reader, &answered);
        } else {
            drawing.go(reader, input, from, go);
        }
    }
    // Where answers are checked every choice is named; a step shows its own.
    let choices = listed(
        app,
        executor,
        ctx,
        request,
        request_id,
        form.steps
            .iter()
            .enumerate()
            .filter(|(at, _)| drawing.at == At::Check || drawing.at == At::Step(*at))
            .flat_map(|(_, step)| &step.fields),
        reader,
    )
    .await;
    let choices = match choices {
        Ok(choices) => choices,
        Err(why) => return refused(*why),
    };
    // One that isn't there to choose any more is chosen again.
    if drawing.at == At::Check
        && let Some((at, name)) = form.steps.iter().enumerate().find_map(|(at, step)| {
            let gone = step.fields.iter().find(|asked| {
                let answer = answers.get(&asked.name);
                matches!(asked.asks, Asks::Record(_))
                    && !answer.is_empty()
                    && !choices_of(&choices, &asked.name)
                        .iter()
                        .any(|choice| choice.id == answer && !choice.gone)
            })?;
            Some((at, gone))
        })
    {
        drawing.at = At::Step(at);
        if drawing.wrong.is_empty() && drawing.alert.is_none() {
            drawing.status = 422;
        }
        drawing.wrong = reader
            .wrong(name, "variant")
            .map(|words| (name.name.clone(), words))
            .into_iter()
            .collect();
    }
    let Some(body) = drawing.draw(reader, &choices) else {
        return refused(cant(request_id));
    };
    let response = Response {
        status: drawing.status,
        code: drawing.code,
        headers: rekeyed,
        ..Response::default()
    };
    finish(app.table, &form.name, response, &body, locale, Cache::Back)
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
                    above.push_str(&format!("<p class=\"step\">{}</p>", escape_html(&step)));
                }
                if let Some(say) = &step.words.say {
                    out.push_str(&format!("<p>{}</p>", escape_html(&reader.says(say)?)));
                }
                (reader.says(&step.words.title)?, step.name.as_str())
            }
            At::Check => (reader.says(&form.check)?, CHECK),
        };
        out.push_str("<form method=\"post\">");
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
                let answer = self.answers.get(&asked.name);
                if !answer.is_empty() {
                    out.push_str(&hidden(&asked.name, answer));
                }
            }
        }
        match self.at {
            At::Step(at) => self.step(reader, at, form.steps.get(at)?, listed, &mut out)?,
            At::Check => self.check(reader, listed, &mut out)?,
        }
        out.push_str("</form>");
        Some(Body {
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
        for asked in &step.fields {
            out.push_str(&reader.control("", asked, self.answers, &self.wrong, listed)?);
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
        out.push_str("</dl>");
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
    let Some((mut call, found)) = call(app, drawing.form.submit, request) else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    let fields = drawing.form.steps.iter().flat_map(|step| &step.fields);
    call.body = serde_json::Value::Object(body(app, fields, drawing.answers))
        .to_string()
        .into_bytes();
    call.headers
        .push(("content-type".into(), "application/json".into()));
    call.headers
        .push((super::idempotency::HEADER.into(), drawing.key.clone()));
    if let Some(csrf) = field(CSRF) {
        call.headers.push((CSRF_HEADER.into(), csrf.into()));
    }
    crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await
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
            submit: 0,
            api: String::new(),
            steps: Vec::new(),
            check: entry(),
            send: entry(),
            refused: Vec::new(),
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
