//! What a page's report says was done on it (area 17, "A page's report";
//! chunk PG12), read back from a log or from what `jadpo dev` kept.
//!
//! A log is anybody's text, so only what has the form Jadpo writes is
//! kept: a name is a name, a route a route, a list no longer than a page's
//! could be. A page is called by its journey, and its routes by their
//! labels; the one that went wrong is what a replay sends.

use jadpo_term::Json;
use serde_json::Value;

use crate::incident::events::{is_path, is_path_key, is_route, is_word};

/// More of anything than this isn't a page's.
const MOST: usize = 200;
/// The longest stand-in shown.
const MOST_SHOWN: usize = 16 * 1024;

/// A route a page called, and what it answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Called {
    pub route: String,
    pub status: u16,
    pub code: Option<String>,
    pub path: Option<String>,
    pub path_key: Option<String>,
}

/// An answer sent to a page.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Answer {
    name: String,
    /// What stands for it; `None` for personal data, or text too long.
    value: Option<String>,
    personal: bool,
    notes: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OnPage {
    /// `POST /repairs/{repair_id}`.
    pub address: String,
    name: String,
    did: &'static str,
    stage: Option<String>,
    button: Option<String>,
    step: Option<String>,
    going: Option<String>,
    language: Option<String>,
    answers: Vec<Answer>,
    pub calls: Vec<Called>,
    /// The call that went wrong, by its place.
    replays: Option<usize>,
    pub fingerprint: Option<String>,
}

/// Each note a report writes of an answer, and how a person reads it.
const NOTES: [(&str, &str); 8] = [
    ("too_short", "shorter than its type allows"),
    ("too_long", "longer than its type allows"),
    ("below_minimum", "below its minimum"),
    ("above_maximum", "above its maximum"),
    ("zero", "zero"),
    ("negative", "negative"),
    ("before_today", "before that day"),
    ("today_or_later", "that day or later"),
];

fn word(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| is_word(text))
        .map(str::to_string)
}

/// `fp_` and sixteen hex digits.
pub(crate) fn is_fingerprint(text: &str) -> bool {
    text.strip_prefix("fp_").is_some_and(|hex| {
        hex.len() == 16
            && hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// `value`'s text when it is short and could be an id, a time or a zone:
/// nothing in it can move a terminal or be read as words of Jadpo's.
pub(crate) fn plain(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| {
            (1..=64).contains(&text.len())
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-:.+/".contains(&b))
        })
        .map(str::to_string)
}

/// What `report`, as `event` logged it, says of the browser and what was
/// done there (chunk PG17).
pub(crate) fn in_the_browser(
    event: &Value,
    report: &jadpo_test::pages::Report,
) -> Vec<(String, String)> {
    let mut rows = vec![("reported".to_string(), report.what())];
    let browser = &event["browser"];
    let size = browser["window"].as_array().and_then(|size| {
        let [width, height] = size.as_slice() else {
            return None;
        };
        Some(format!("{} by {}", width.as_u64()?, height.as_u64()?))
    });
    let facts: Vec<String> = [
        plain(&browser["time_zone"]),
        plain(&browser["language"]),
        size,
    ]
    .into_iter()
    .flatten()
    .collect();
    if !facts.is_empty() {
        rows.push(("browser".to_string(), facts.join(" · ")));
    }
    let shown = report.did();
    let from = shown.len().saturating_sub(MOST_STEPS);
    let mut dropped = report.steps_dropped + u64::try_from(from).unwrap_or(0);
    for (at, step) in shown.iter().skip(from).enumerate() {
        let mut step = step.clone();
        if at == 0 && dropped > 0 {
            step = format!("{step}  ({dropped} before it aren't shown)");
            dropped = 0;
        }
        let label = if at == 0 { "done" } else { "" };
        rows.push((label.to_string(), step));
    }
    if report.sent_missing {
        rows.push((
            "sent".to_string(),
            "some of what the page was sent wasn't kept".to_string(),
        ));
    }
    rows
}

/// The most steps a screen lists.
const MOST_STEPS: usize = 12;

impl OnPage {
    /// What `document`, a `request.recorded` event or a kept request, says
    /// was done on a page; `None` when it was no page's.
    pub fn read(document: &Value) -> Option<OnPage> {
        let page = document.get("page")?.as_object()?;
        let get = |key: &str| page.get(key).unwrap_or(&Value::Null);
        let list = |key: &str| {
            get(key)
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .take(MOST)
        };
        let calls: Vec<Called> = list("calls")
            .map(|call| Called {
                route: call["route"]
                    .as_str()
                    .filter(|route| is_route(route))
                    .unwrap_or("?")
                    .to_string(),
                status: call["status"]
                    .as_u64()
                    .and_then(|status| u16::try_from(status).ok())
                    .unwrap_or(0),
                code: word(&call["code"]),
                path: call["path"]
                    .as_str()
                    .filter(|path| is_path(path))
                    .map(str::to_string),
                path_key: call["path_key"]
                    .as_str()
                    .filter(|key| is_path_key(key))
                    .map(str::to_string),
            })
            .collect();
        let answers = list("answers")
            .filter_map(|answer| {
                Some(Answer {
                    name: word(&answer["name"])?,
                    value: answer["value"]
                        .as_str()
                        .filter(|text| text.len() <= MOST_SHOWN)
                        .map(str::to_string),
                    personal: answer["personal"] == true,
                    notes: NOTES
                        .iter()
                        .map(|(note, _)| *note)
                        .filter(|note| {
                            answer["notes"]
                                .as_array()
                                .is_some_and(|notes| notes.iter().any(|held| held == note))
                        })
                        .collect(),
                })
            })
            .collect();
        let replays = get("replays")
            .as_u64()
            .and_then(|at| usize::try_from(at).ok())
            .filter(|at| *at < calls.len());
        Some(OnPage {
            address: document["route"]
                .as_str()
                .filter(|route| is_route(route))
                .unwrap_or("?")
                .to_string(),
            name: word(get("name")).unwrap_or_else(|| "a page".to_string()),
            did: match get("did").as_str() {
                Some("pressed") => "pressed",
                Some("called") => "called",
                Some("sent") => "sent",
                _ => "opened",
            },
            stage: word(get("stage")),
            button: word(get("button")),
            step: word(get("step")),
            going: word(get("going")),
            language: word(get("language")),
            answers,
            calls,
            replays,
            fingerprint: document["fingerprint"]
                .as_str()
                .or(get("fingerprint").as_str())
                .filter(|text| is_fingerprint(text))
                .map(str::to_string),
        })
    }

    /// The call a replay sends again; `None` when none went wrong.
    pub fn replays(&self) -> Option<&Called> {
        self.calls.get(self.replays?)
    }

    /// `pressed quote at booked on FollowRepair`.
    pub fn done(&self) -> String {
        let name = &self.name;
        match (self.did, &self.button, &self.stage, self.step.as_deref()) {
            ("pressed", Some(button), Some(stage), _) => {
                format!("{name}, {button} pressed at {stage}")
            }
            ("pressed", Some(button), None, _) => format!("{name}, {button} pressed"),
            ("pressed", ..) => format!("{name}, a button pressed"),
            ("called", Some(call), ..) => format!("{name}, its component called {call}"),
            ("called", ..) => format!("{name}, its component's call"),
            ("sent", _, _, Some("_check")) => match self.going.as_deref() {
                Some("send") => format!("{name}, its form sent"),
                _ => format!("{name}, its form left where its answers are checked"),
            },
            ("sent", _, _, Some(step)) => format!("{name}, its form left at {step}"),
            ("sent", ..) => format!("{name}, its form sent"),
            (_, _, Some(stage), _) => format!("{name}, opened at {stage}"),
            _ => format!("{name}, opened"),
        }
    }

    /// The rows a screen says it in.
    pub fn rows(&self) -> Vec<(String, String)> {
        let mut rows = vec![("page".to_string(), self.done())];
        if !self.answers.is_empty() {
            let answers: Vec<String> = self
                .answers
                .iter()
                .map(|answer| {
                    let notes: Vec<&str> = NOTES
                        .iter()
                        .filter(|(note, _)| answer.notes.contains(note))
                        .map(|(_, said)| *said)
                        .collect();
                    if notes.is_empty() {
                        answer.name.clone()
                    } else {
                        format!("{} ({})", answer.name, notes.join(", "))
                    }
                })
                .collect();
            rows.push(("answers".to_string(), answers.join(", ")));
        }
        for (at, call) in self.calls.iter().enumerate() {
            let answered = match &call.code {
                Some(code) => format!("{} {code}", call.status),
                None => call.status.to_string(),
            };
            let label = if at == 0 { "called" } else { "" };
            rows.push((label.to_string(), format!("{}  {answered}", call.route)));
        }
        rows
    }

    pub fn json(&self) -> Json {
        let text = |text: &Option<String>| text.as_deref().map_or(Json::Null, Json::from);
        Json::object([
            ("address", Json::from(self.address.as_str())),
            ("name", Json::from(self.name.as_str())),
            ("did", Json::from(self.did)),
            ("stage", text(&self.stage)),
            ("button", text(&self.button)),
            ("step", text(&self.step)),
            ("going", text(&self.going)),
            ("language", text(&self.language)),
            (
                "answers",
                Json::array(self.answers.iter().map(|answer| {
                    Json::object([
                        ("name", Json::from(answer.name.as_str())),
                        ("value", text(&answer.value)),
                        ("personal", answer.personal.into()),
                        (
                            "notes",
                            Json::array(answer.notes.iter().map(|note| Json::from(*note))),
                        ),
                    ])
                })),
            ),
            (
                "calls",
                Json::array(self.calls.iter().map(|call| {
                    Json::object([
                        ("route", Json::from(call.route.as_str())),
                        ("status", Json::Int(i64::from(call.status))),
                        ("code", text(&call.code)),
                        ("path", text(&call.path)),
                        ("key", text(&call.path_key)),
                    ])
                })),
            ),
            (
                "replays",
                self.replays
                    .and_then(|at| i64::try_from(at).ok())
                    .map_or(Json::Null, Json::Int),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_what_has_the_form_jadpo_writes_is_read() {
        let page = OnPage::read(&json!({
            "route": "POST /repairs\n/../x",
            "fingerprint": "fp_nothing",
            "page": {
                "name": "Follow Repair\u{1b}[2J",
                "did": "deleted",
                "stage": "booked",
                "answers": [
                    { "name": "hours", "value": "71", "notes": ["above_maximum", "by 41"] },
                    { "name": "not a name", "value": "1" }
                ],
                "calls": [{ "route": "POST /api/x\n}", "status": 99999, "code": "a b" }],
                "replays": 7
            }
        }))
        .expect("a page");
        assert_eq!(page.address, "?");
        assert_eq!(page.name, "a page");
        assert_eq!(page.did, "opened");
        assert_eq!(page.fingerprint, None);
        assert_eq!(page.answers.len(), 1);
        assert_eq!(page.answers[0].notes, ["above_maximum"]);
        assert_eq!(page.calls[0].route, "?");
        assert_eq!((page.calls[0].status, &page.calls[0].code), (0, &None));
        assert_eq!(page.replays(), None);
        assert_eq!(OnPage::read(&json!({ "route": "GET /todos" })), None);
    }
}
