//! What a browser reported of a page, done again in a browser on this
//! machine (area 17, "Replaying what the browser saw"; chunk PG17): what
//! `jadpo replay` runs, and `jadpo test` for each report kept in
//! [`FOLDER`].
//!
//! The project's pages are served here as they are drawn now. Each of the
//! app's routes a page calls answers what the report says it answered, so
//! nothing the app does runs, no database is opened and nothing outside
//! this machine is asked. Chrome opens the page in the report's time zone,
//! language and size, does each thing in order, and is given each answer
//! when the report says it arrived. The fault has happened again when the
//! page itself says so, by a report with the same fingerprint.

pub mod check;
mod chrome;
mod served;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use jadpo_interp::Prepared;
use serde_json::{Value, json};

pub use chrome::{VARIABLE, browser, installed};

/// Where the reports kept as tests are, in a project.
pub const FOLDER: &str = "tests/pages";
/// The largest that is read.
const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// The most steps and answers one may have.
const MOST: usize = 1200;
/// How long the page is given to do what follows a step.
const SETTLES: Duration = Duration::from_millis(40);
const PATIENCE: Duration = Duration::from_secs(5);
/// How long the page is watched after its last step.
const WATCHED: Duration = Duration::from_millis(700);

/// A browser's report of a page, as `jadpo replay` and a kept test read it.
/// It is text from outside: whatever doesn't have the form a report has is
/// left out, and nothing in it is run.
#[derive(Clone, Debug)]
pub struct Report {
    /// The page's name and what went wrong on it.
    pub page: String,
    pub did: String,
    pub fingerprint: String,
    pub sent_missing: bool,
    /// The whole of it, as it was read.
    pub document: Value,
    path: String,
    steps: Vec<Step>,
    /// How many of what was done first weren't kept.
    pub steps_dropped: u64,
    pub answers: Vec<Option<Answer>>,
}

/// One answer the page was sent.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    at: i64,
    query: String,
    language: String,
    routes: Vec<Value>,
}

/// One thing done on the page, or that happened to it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Click(String),
    Key(String, String),
    /// The element, and what it held then.
    Typed(String, String),
    Drag(String),
    Drop(String),
    /// Asked for by its number, by what.
    Asked(u64, &'static str),
    Arrived(u64, Option<usize>),
    Lost(u64),
}

/// How it went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replayed {
    /// Each fault the page reported, by its fingerprint, and what it was.
    pub faults: Vec<(String, String)>,
    /// Why not all of it could be done.
    pub stopped: Option<String>,
    /// The routes the page called that the report has no answer of.
    pub unanswered: Vec<String>,
}

impl Replayed {
    pub fn again(&self, fingerprint: &str) -> bool {
        self.faults.iter().any(|(held, _)| held == fingerprint)
    }
}

/// An element as a report names it: `2/0/1 button`.
fn element(value: &Value) -> Option<String> {
    let text = value.as_str().filter(|text| text.len() <= 240)?;
    let (path, kind) = text.split_once(' ')?;
    let plain = path.bytes().all(|b| b.is_ascii_digit() || b == b'/')
        && kind
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    plain.then(|| text.to_string())
}

impl Report {
    /// The browser's report in `document`; `None` when it isn't one.
    pub fn read(document: &Value) -> Option<Report> {
        let browser = document.get("browser")?.as_object()?;
        let text = |value: &Value, most: usize| {
            value
                .as_str()
                .filter(|text| text.len() <= most)
                .map(str::to_string)
        };
        let list = |value: Option<&Value>| {
            let list = value.and_then(Value::as_array).cloned();
            list.unwrap_or_default().into_iter().take(MOST)
        };
        let page = &document["page"];
        let word = |value: &Value| {
            text(value, 100)
                .filter(|text| text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        };
        let answers: Vec<Option<Answer>> = list(document.get("sent"))
            .map(|sent| {
                let query = list(sent.get("query"))
                    .filter_map(|pair| Some((text(&pair[0], 200)?, text(&pair[1], 4000)?)))
                    .map(|(name, value)| format!("{}={}", encoded(&name), encoded(&value)))
                    .collect::<Vec<_>>()
                    .join("&");
                Some(Answer {
                    at: sent["at"].as_i64()?,
                    query,
                    language: text(&sent["language"], 20).unwrap_or_default(),
                    routes: list(sent.get("routes")).collect(),
                })
            })
            .collect();
        // The same as an earlier one is said once.
        let answers = list(document.get("sent"))
            .zip(&answers)
            .map(|(sent, held)| {
                let held = held.clone()?;
                let same = sent["same_as"].as_u64();
                let Some(same) = same.and_then(|at| usize::try_from(at).ok()) else {
                    return Some(held);
                };
                let first = answers.get(same)?.clone()?;
                Some(Answer {
                    at: held.at,
                    ..first
                })
            })
            .collect();
        let steps = list(browser.get("steps"))
            .filter_map(|step| {
                let on = element(&step["element"]);
                let ask = step["ask"].as_u64();
                Some(match step["did"].as_str()? {
                    "click" => Step::Click(on?),
                    "key" => Step::Key(on?, text(&step["key"], 12)?),
                    "typed" => Step::Typed(on?, text(&step["value"], 4000)?),
                    "dragstart" => Step::Drag(on?),
                    "drop" => Step::Drop(on?),
                    "asked" => Step::Asked(
                        ask?,
                        match step["for"].as_str()? {
                            "refresh" => "refresh",
                            "press" => "press",
                            "call" => "call",
                            "check" => "check",
                            _ => return None,
                        },
                    ),
                    "arrived" => Step::Arrived(
                        ask?,
                        step["answer"]
                            .as_u64()
                            .and_then(|at| usize::try_from(at).ok()),
                    ),
                    "lost" => Step::Lost(ask?),
                    _ => return None,
                })
            })
            .collect();
        Some(Report {
            page: word(&page["name"])?,
            did: word(&page["did"])?,
            fingerprint: text(&document["fingerprint"], 40)?,
            sent_missing: document["sent_missing"] != false,
            path: text(&page["path"], 2048).filter(|path| {
                path.starts_with('/')
                    && !path.starts_with("//")
                    && !path.contains(['\\', '\n', '\r', ' '])
            })?,
            steps,
            steps_dropped: browser
                .get("steps_dropped")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            answers,
            document: document.clone(),
        })
    }

    /// Whether `step` is the answer to a check.
    fn checks(&self, step: &Step) -> bool {
        let (Step::Arrived(ask, _) | Step::Lost(ask)) = step else {
            return false;
        };
        self.steps.contains(&Step::Asked(*ask, "check"))
    }

    /// Whether what went wrong is the page's own doing, so that a test of
    /// it can pass once the page is put right. An answer that was old is the
    /// server's.
    pub fn testable(&self) -> bool {
        !matches!(
            self.did.as_str(),
            "answer_out_of_order" | "answer_out_of_date"
        )
    }

    /// The one kept in the file at `path`.
    pub fn kept(path: &std::path::Path) -> Option<Report> {
        let size = std::fs::metadata(path).ok()?.len();
        let text = std::fs::read_to_string(path).ok();
        let text = text.filter(|_| size <= MOST_BYTES)?;
        Report::read(&serde_json::from_str(&text).ok()?)
    }

    /// Its file, as a test keeps it: what a replay reads, and no more.
    pub fn file(&self) -> (String, String) {
        let snake = self
            .page
            .char_indices()
            .fold(String::new(), |mut out, (at, c)| {
                if c.is_ascii_uppercase() && at > 0 {
                    out.push('_');
                }
                out.push(c.to_ascii_lowercase());
                out
            });
        let short: String = self
            .fingerprint
            .chars()
            .skip(3)
            .filter(char::is_ascii_hexdigit)
            .take(8)
            .collect();
        let kept: serde_json::Map<String, Value> =
            ["fingerprint", "page", "browser", "sent", "sent_missing"]
                .into_iter()
                .filter_map(|name| Some((name.to_string(), self.document.get(name)?.clone())))
                .collect();
        let text = serde_json::to_string_pretty(&Value::Object(kept)).unwrap_or_default();
        (format!("{FOLDER}/{snake}_{short}.json"), text + "\n")
    }

    /// `page TimeWork went wrong in the browser: TypeError in repairs.stopwatch, line 2`.
    pub fn sentence(&self) -> String {
        format!("{} no longer goes wrong: {}", self.page, self.what())
    }

    /// What was done on the page, in words, a line each.
    pub fn did(&self) -> Vec<String> {
        let kind = |on: &str| on.split(' ').nth(1).unwrap_or("element").to_string();
        self.steps
            .iter()
            .map(|step| match step {
                Step::Click(on) => format!("pressed a {}", kind(on)),
                Step::Key(on, key) => {
                    let key = if key == " " { "Space" } else { key };
                    format!("pressed {} on a {}", printable(key), kind(on))
                }
                Step::Typed(on, _) => format!("filled in a {}", kind(on)),
                Step::Drag(on) => format!("dragged a {}", kind(on)),
                Step::Drop(on) => format!("dropped it on a {}", kind(on)),
                Step::Asked(ask, how) => format!("asked the server ({ask}, {how})"),
                Step::Arrived(ask, _) => format!("answer {ask} arrived"),
                Step::Lost(ask) => format!("answer {ask} never came"),
            })
            .collect()
    }

    /// What went wrong, in words.
    pub fn what(&self) -> String {
        what(&self.document["page"])
    }
}

/// What a report's `page` says went wrong, in words.
fn what(page: &Value) -> String {
    let error = &page["error"];
    let word = |value: &Value| {
        let text = value.as_str().unwrap_or("?");
        let plain = |c: &char| c.is_ascii_alphanumeric() || "_.".contains(*c);
        text.chars().take(100).filter(plain).collect::<String>()
    };
    match page["did"].as_str() {
        Some("answer_out_of_order") => "it was given an older answer".to_string(),
        Some("answer_out_of_date") => "it was given an answer that was out of date".to_string(),
        Some("component_not_updated") => {
            format!(
                "{} still shows what it did before",
                word(&page["component"])
            )
        }
        Some("saved_value_lost") => {
            format!("the box `{}` lost what was saved", word(&page["field"]))
        }
        Some("script_failed") => {
            let places = error["at"].as_array();
            let own = places.and_then(|places| {
                let own = places.iter().find(|place| place["script"] != "jadpo");
                own.or(places.first())
            });
            let place = own.map_or_else(String::new, |place| {
                format!(
                    " in {}, line {}",
                    word(&place["script"]),
                    place["line"].as_u64().unwrap_or(0)
                )
            });
            format!("{}{place}", word(&error["name"]))
        }
        _ => word(&page["did"]),
    }
}

fn printable(text: &str) -> String {
    text.chars().filter(char::is_ascii_graphic).collect()
}

fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
        out
    })
}

/// What the browser and the server that answers it tell each other.
#[derive(Default)]
struct Between {
    /// How many answers the page may have by now, how many it has had, and
    /// how many it has asked for.
    allowed: AtomicUsize,
    answered: AtomicUsize,
    asked: AtomicUsize,
    /// How many copies it has asked for to check itself against.
    checked: AtomicUsize,
    /// The page has reported something.
    reported: AtomicBool,
    over: AtomicBool,
}

/// Does what `report` says again, on `prepared`'s pages, in the browser at
/// `program`.
pub fn replay(
    prepared: &Arc<Prepared>,
    program: &std::path::Path,
    report: &Report,
) -> Result<Replayed, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let site = listener.local_addr().map_err(|e| e.to_string())?;
    let between = Between::default();
    std::thread::scope(|scope| {
        let drives = scope.spawn(|| {
            let done = followed(program, report, &format!("http://{site}"), &between);
            between.over.store(true, Ordering::SeqCst);
            done
        });
        let served = served::serve(prepared, &listener, report, &between);
        between.over.store(true, Ordering::SeqCst);
        let followed = drives
            .join()
            .unwrap_or_else(|_| Err("the browser's driver stopped".to_string()))?;
        let mut replayed = served?;
        replayed.stopped = followed;
        Ok(replayed)
    })
}

/// Waits for `check`, and says whether it came true.
fn until(limit: Duration, check: impl Fn() -> bool) -> bool {
    let end = Instant::now() + limit;
    while !check() {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// The element a report names, on the page.
fn found(on: &str) -> String {
    let (path, kind) = on.split_once(' ').unwrap_or((on, ""));
    format!(
        "((el) => el?.localName === {kind:?} ? el : null)({path:?}.split('/').filter(Boolean).reduce((el, at) => el?.children[at], document.body))"
    )
}

/// Does each step in the browser: why it stopped before the last, if it did.
fn followed(
    program: &std::path::Path,
    report: &Report,
    site: &str,
    between: &Between,
) -> Result<Option<String>, String> {
    let mut tab = chrome::Tab::open(program, None)?;
    let browser = &report.document["browser"];
    let opening = report
        .answers
        .first()
        .cloned()
        .flatten()
        .unwrap_or_default();
    let size = |name: &str, at: usize, otherwise: u64| {
        browser[name][at]
            .as_u64()
            .unwrap_or(otherwise)
            .clamp(1, 10_000)
    };
    let (width, height) = (size("window", 0, 1000), size("window", 1, 700));
    let screen = json!({
        "width": width,
        "height": height,
        "screenWidth": size("screen", 0, width),
        "screenHeight": size("screen", 1, height),
        "deviceScaleFactor": 1,
        "mobile": false,
    });
    tab.call("Emulation.setDeviceMetricsOverride", screen)?;
    if let Some(zone) = browser["time_zone"].as_str() {
        // One this Chrome doesn't know is the machine's own.
        let zone = json!({ "timezoneId": zone });
        if tab.call("Emulation.setTimezoneOverride", zone).is_err() {
            return Ok(Some("this browser doesn't know its time zone".to_string()));
        }
    }
    if let Some(language) = browser["language"].as_str() {
        let agent = tab.see("navigator.userAgent")?;
        let as_theirs = json!({ "userAgent": agent, "acceptLanguage": language });
        tab.call("Emulation.setUserAgentOverride", as_theirs)?;
        let _ = tab.call("Emulation.setLocaleOverride", json!({ "locale": language }));
    }
    // The page is drawn in the language it was, whatever the browser's is.
    if !opening.language.is_empty() {
        tab.call("Network.enable", json!({}))?;
        let headers = json!({ "headers": { "Accept-Language": opening.language } });
        tab.call("Network.setExtraHTTPHeaders", headers)?;
    }
    let mut address = format!("{site}{}", report.path);
    if !opening.query.is_empty() {
        address = format!("{address}?{}", opening.query);
    }
    let gone = tab.call("Page.navigate", json!({ "url": address }))?;
    if let Some(error) = gone["errorText"].as_str() {
        return Err(format!("the page didn't open: {error}"));
    }
    let end = Instant::now() + PATIENCE;
    while tab.see("document.readyState === 'complete' && location.href !== 'about:blank'")? != true
    {
        if Instant::now() > end {
            return Err("the page didn't finish loading".to_string());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(SETTLES);
    let mut asked = 0;
    let mut checks = 0;
    let mut dragged: Option<String> = None;
    let mut typed: Option<String> = None;
    for (at, step) in report.steps.iter().enumerate() {
        // What was reported once is reported again: what came after it is
        // no part of it.
        if between.reported.load(Ordering::SeqCst) {
            break;
        }
        let missing = |on: &str| {
            let kind = on.split(' ').nth(1).unwrap_or("element");
            Some(format!(
                "step {} is on a `{kind}` that isn't there now",
                at + 1
            ))
        };
        // A field says it has changed when it is left.
        if let Some(on) = &typed
            && !matches!(step, Step::Typed(field, _) if field == on)
            && !matches!(step, Step::Asked(..) | Step::Arrived(..) | Step::Lost(..))
        {
            let left = format!(
                "{}?.dispatchEvent(new Event('change', {{ bubbles: true }}))",
                found(on)
            );
            tab.see(&left)?;
            typed = None;
        }
        match step {
            Step::Click(on) => {
                let place = tab.see(&format!(
                    "((el) => {{ if (!el) return null; el.scrollIntoView({{ block: 'nearest', behavior: 'instant' }}); const box = el.getBoundingClientRect(); const at = {{ x: box.x + box.width / 2, y: box.y + box.height / 2 }}; const top = document.elementFromPoint(at.x, at.y); if (!el.contains(top) && !top?.contains(el)) {{ el.click(); return true; }} return at; }})({})",
                    found(on)
                ))?;
                if place.is_null() {
                    return Ok(missing(on));
                }
                if place != true {
                    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
                        let press = json!({
                            "type": kind,
                            "x": place["x"],
                            "y": place["y"],
                            "button": if kind == "mouseMoved" { "none" } else { "left" },
                            "clickCount": u8::from(kind != "mouseMoved"),
                        });
                        tab.call("Input.dispatchMouseEvent", press)?;
                    }
                }
            }
            Step::Key(on, key) => {
                let there = tab.see(&format!(
                    "((el) => {{ el?.focus(); return !!el; }})({})",
                    found(on)
                ))?;
                if there != true {
                    return Ok(missing(on));
                }
                let (code, text) = match key.as_str() {
                    "Enter" => (13, Some("\r")),
                    " " => (32, Some(" ")),
                    "Tab" => (9, None),
                    "Escape" => (27, None),
                    "PageUp" => (33, None),
                    "PageDown" => (34, None),
                    "End" => (35, None),
                    "Home" => (36, None),
                    "ArrowLeft" => (37, None),
                    "ArrowUp" => (38, None),
                    "ArrowRight" => (39, None),
                    "ArrowDown" => (40, None),
                    _ => continue,
                };
                for kind in ["keyDown", "keyUp"] {
                    let mut press = json!({
                        "type": kind,
                        "key": key,
                        "code": if key == " " { "Space" } else { key.as_str() },
                        "windowsVirtualKeyCode": code,
                    });
                    if let Some(text) = text.filter(|_| kind == "keyDown") {
                        press["text"] = text.into();
                    }
                    tab.call("Input.dispatchKeyEvent", press)?;
                }
            }
            Step::Typed(on, value) => {
                let there = tab.see(&format!(
                    "((el) => {{ if (!el) return false; el.focus(); el.value = {}; el.dispatchEvent(new Event('input', {{ bubbles: true }})); return true; }})({})",
                    Value::from(value.as_str()),
                    found(on)
                ))?;
                if there != true {
                    return Ok(missing(on));
                }
                typed = Some(on.clone());
            }
            Step::Drag(on) => {
                let there = tab.see(&format!(
                    "((el) => {{ if (!el) return false; const held = window.jadpoHeld = {{ el, data: new DataTransfer() }}; el.dispatchEvent(new DragEvent('dragstart', {{ bubbles: true, cancelable: true, dataTransfer: held.data }})); return true; }})({})",
                    found(on)
                ))?;
                if there != true {
                    return Ok(missing(on));
                }
                dragged = Some(on.clone());
            }
            Step::Drop(on) => {
                if dragged.take().is_none() {
                    continue;
                }
                let there = tab.see(&format!(
                    "((el) => {{ if (!el) return false; const {{ el: from, data }} = window.jadpoHeld; for (const name of ['dragenter', 'dragover', 'drop']) el.dispatchEvent(new DragEvent(name, {{ bubbles: true, cancelable: true, dataTransfer: data }})); from.dispatchEvent(new DragEvent('dragend', {{ bubbles: true, dataTransfer: data }})); return true; }})({})",
                    found(on)
                ))?;
                if there != true {
                    return Ok(missing(on));
                }
            }
            // The page looks at another copy of itself in its own time.
            Step::Asked(_, "check") => {
                checks += 1;
                let came = until(Duration::from_secs(8), || {
                    between.checked.load(Ordering::SeqCst) >= checks
                        || between.reported.load(Ordering::SeqCst)
                });
                if !came {
                    return Ok(None);
                }
                continue;
            }
            Step::Asked(_, how) => {
                asked += 1;
                let came = |limit| until(limit, || between.asked.load(Ordering::SeqCst) >= asked);
                // A refresh nobody here asks for, as an update from the
                // server is, is asked for now.
                let soon = Duration::from_millis(if *how == "refresh" { 400 } else { 3000 });
                if !came(soon) && *how == "refresh" {
                    tab.see("void window.jadpo?.refresh()")?;
                    came(PATIENCE);
                }
                if between.asked.load(Ordering::SeqCst) < asked {
                    return Ok(Some(format!(
                        "step {} asks the server for something the page doesn't ask for now",
                        at + 1
                    )));
                }
                continue;
            }
            Step::Arrived(..) | Step::Lost(_) => {
                // That of a check is given as soon as it is asked for.
                if report.checks(step) {
                    continue;
                }
                let allowed = between.allowed.fetch_add(1, Ordering::SeqCst) + 1;
                until(PATIENCE, || {
                    between.answered.load(Ordering::SeqCst) >= allowed
                });
            }
        }
        std::thread::sleep(SETTLES);
    }
    until(WATCHED, || between.reported.load(Ordering::SeqCst));
    // Anything still on its way is in the log before it closes.
    std::thread::sleep(SETTLES);
    Ok(None)
}

/// How a report's replay on a project went.
#[derive(Debug)]
pub enum Opened {
    Done(Replayed),
    /// This machine has no browser to open the page in.
    NoBrowser,
    /// The project has errors, or something kept the page from opening.
    Refused(crate::Ran),
    Failed(String),
}

/// Does what `report` says again on the project at `cwd`, as its source is
/// now: `jadpo replay`.
pub fn open(cwd: &std::path::Path, report: &Report) -> Opened {
    let Some(program) = installed() else {
        return Opened::NoBrowser;
    };
    let (cwd, report) = (cwd.to_path_buf(), report.clone());
    let ran = jadpo_interp::on_large_stack(move || {
        let loaded = jadpo_db::load(&cwd);
        match crate::prepare(&loaded, &cwd) {
            Ok(checked) => match replay(&checked.prepared, &program, &report) {
                Ok(replayed) => Opened::Done(replayed),
                Err(error) => Opened::Failed(error),
            },
            Err(ran) => Opened::Refused(ran),
        }
    });
    ran.unwrap_or_else(|error| Opened::Failed(error.to_string()))
}

/// The key of the test of the report kept at a file.
pub const PAGE_KEY: &str = "page report ";

/// A test for each report kept in the project at `root`.
pub(crate) fn tests(root: &std::path::Path) -> Vec<crate::Test> {
    let Ok(folder) = std::fs::read_dir(root.join(FOLDER)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = folder
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".json") && !name.starts_with('.'))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let file = format!("{FOLDER}/{name}");
            let named = Report::kept(&root.join(&file)).map_or_else(
                || format!("{name} is a page's report"),
                |report| report.sentence(),
            );
            crate::Test {
                key: format!("{PAGE_KEY}{file}"),
                name: named,
                line: 1,
                end_line: u32::MAX,
                kind: crate::TestKind::Page,
                file,
            }
        })
        .collect()
}

/// Why the test of a kept report failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageInfo {
    /// `went_wrong`, `not_followed` or `unreadable`.
    pub outcome: &'static str,
    pub page: String,
    pub subject: String,
    pub reason: String,
    pub next: String,
}

/// Runs the test of the report kept at `file`: what is wrong, if anything.
pub(crate) fn check(
    prepared: &Arc<Prepared>,
    root: &std::path::Path,
    file: &str,
) -> Option<PageInfo> {
    // A page is watched for what it does in fractions of a second, so two
    // are never open at once.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Some(report) = Report::kept(&root.join(file)) else {
        return Some(PageInfo {
            outcome: "unreadable",
            page: String::new(),
            subject: format!("`{file}` isn't a page's report"),
            reason: format!(
                "Each file in `{FOLDER}/` is a report of a page that went wrong in a browser, as `jadpo test new` writes it."
            ),
            next: "Write it again from the log with `jadpo test new --from-event <file>`, or remove it (agent)"
                .to_string(),
        });
    };
    let _one = ONE.lock().unwrap_or_else(|held| held.into_inner());
    let info = |outcome, subject, reason: &str, next: &str| {
        Some(PageInfo {
            outcome,
            page: report.page.clone(),
            subject,
            reason: reason.to_string(),
            next: next.to_string(),
        })
    };
    let replayed = match installed().ok_or("there is no browser".to_string()) {
        Ok(program) => replay(prepared, &program, &report),
        Err(error) => Err(error),
    };
    const FOLLOWED: &str = "The test does what the report says was done on the page, and gives it the answers it had then. A page that has changed since may need other steps, so this no longer shows that it is right.";
    const AGAIN: &str = "Check the page by hand, then remove this file, or replace it with one from a newer report (agent)";
    match replayed {
        Err(error) => info(
            "not_followed",
            format!("`{}` couldn't be opened: {error}", report.page),
            FOLLOWED,
            AGAIN,
        ),
        Ok(replayed) => {
            if let Some((_, fault)) = replayed.faults.first() {
                return info(
                    "went_wrong",
                    format!("`{}` goes wrong again: {fault}", report.page),
                    "The page did this in someone's browser, and does it again on this source from what it was sent and what was done on it.",
                    "Correct the page's component or its page, then run this test again (agent)",
                );
            }
            if let Some(stopped) = &replayed.stopped {
                let subject = format!("`{}` can't be followed to the end: {stopped}", report.page);
                return info("not_followed", subject, FOLLOWED, AGAIN);
            }
            let route = replayed.unanswered.first()?;
            let subject = format!(
                "`{}` calls `{route}`, which the report has no answer of",
                report.page
            );
            info("not_followed", subject, FOLLOWED, AGAIN)
        }
    }
}
