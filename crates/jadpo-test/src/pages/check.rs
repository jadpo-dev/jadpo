//! An app's own pages held to what Jadpo's are (area 22, "Checking your own
//! pages"; chunk PG19): what `jadpo pages check` runs.
//!
//! The project's pages are served here to a headless Chrome, as the app
//! draws them from the database it is given, and each is looked at by
//! [`QUALITY`], the script Jadpo's own pages are held to. Only a `GET`
//! reaches the app, the host it is given keeps nothing that is written
//! ([`jadpo_runtime::looking::Looking`]), and the work a request leaves for
//! after its response is never run, so a check changes nothing.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use jadpo_interp::Program;
use jadpo_runtime::Host;
use jadpo_runtime::http::{Found, Request, Response, Routes, Worker, serve_request};
use jadpo_std::http::RouteTable;
use jadpo_std::pages::{PageSegment, SIGN_IN};
use serde_json::{Value, json};

use super::chrome::Tab;
use super::served::{Reading, read, write};

/// What a page is held to, which runs in it.
const QUALITY: &str = include_str!("quality.js");

/// The most addresses of one page that are checked: a list of a thousand
/// records leads to a thousand pages drawn alike.
pub const MOST_OF_A_PAGE: usize = 3;
/// The most addresses one run checks.
pub const MOST: usize = 100;
/// The most it asks for, those that turn out to have nothing to check among
/// them: a page may send whoever opens it on to another address every time.
pub const MOST_ASKED: usize = 300;

/// The header that says a request is this run's own ([`Asked::pass`]).
const PASS: &str = "jadpo-pages-check";

/// How long the server has nothing to answer before a page is taken to have
/// finished drawing, and the longest that is waited for.
const QUIET: Duration = Duration::from_millis(150);
const QUIET_AT_MOST: Duration = Duration::from_secs(3);
const PATIENCE: Duration = Duration::from_secs(20);

/// What one run is asked to do.
pub struct Asked<'a> {
    /// The addresses to check; with none, every page that can be found.
    pub addresses: &'a [String],
    /// The session cookie's name and what it holds for whom the pages are
    /// opened as.
    pub cookie: Option<(String, String)>,
    /// What each request of this run's own holds, made anew for it: nothing
    /// else is answered.
    pub pass: String,
    /// The browser, and axe-core's script.
    pub browser: &'a Path,
    pub axe: &'a str,
}

impl std::fmt::Debug for Asked<'_> {
    /// Never what the cookie or a request holds.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct(stringify!(Asked))
            .field("addresses", &self.addresses)
            .field("browser", &self.browser)
            .finish_non_exhaustive()
    }
}

/// What one run found.
#[derive(Clone, Debug, Default)]
pub struct Checked {
    /// Every address checked, in order.
    pub pages: Vec<Place>,
    pub faults: Vec<Fault>,
    pub left: Vec<Left>,
    /// The limit it stopped at with addresses still to open.
    pub stopped: Option<Limit>,
}

/// Which limit stopped a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// It checked [`MOST`] addresses.
    Checked,
    /// It asked for [`MOST_ASKED`].
    Asked,
}

/// A page, by its name, at one of its addresses.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub page: String,
    pub address: String,
}

/// A page nothing was found to check of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub page: String,
    /// Its address, with each blank as `{name}`.
    pub path: String,
    pub why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No page that was checked links to one of its addresses.
    NotLinked,
    /// It asks for someone to be signed in.
    SignedOut,
    /// It answered this status.
    Answered(u16),
    /// It sends whoever opens it to another page.
    Elsewhere,
    /// The run had checked [`MOST`] by then.
    TooMany,
}

/// One thing wrong with one page.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub at: Place,
    /// What was broken, by a name that stays the same: axe's for its rules.
    pub check: String,
    /// As the check says it.
    pub what: String,
    pub element: Option<String>,
    pub selector: Option<String>,
    /// What had to be opened to see it: `unfolded`.
    pub how: Option<String>,
    pub colours: Option<Colours>,
    /// The size found and the most there may be, in bytes, or the widths of
    /// the page and the screen.
    pub sizes: Option<(u64, u64)>,
    pub screens: Vec<Screen>,
}

/// Two colours too close to read one on the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Colours {
    pub text: String,
    pub behind: String,
    pub ratio: f64,
    pub needed: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Screen {
    Phone,
    Desktop,
    Narrowest,
}

/// Which page `address`, a path with any query, opens: `None` for one that
/// opens none, such as an API's route, a file or the link that signs in.
pub fn page_at(table: &RouteTable, routes: &Routes, address: &str) -> Option<String> {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    match routes.find("GET", path) {
        Found::Page(at) => Some(table.pages.get(at as usize)?.name.clone()),
        Found::Form(at) => Some(table.forms.get(at as usize)?.name.clone()),
        Found::SignIn { link: false } => Some("SignIn".to_string()),
        _ => None,
    }
}

/// A page the app has.
#[derive(Clone, Debug)]
pub struct Listed {
    pub page: String,
    /// Its address, with each blank as `{name}`.
    pub path: String,
    /// Whether that has no blank.
    pub whole: bool,
}

/// Every page there is.
pub fn pages(table: &RouteTable) -> Vec<Listed> {
    let of = |segments: &[PageSegment]| -> String {
        let parts: Vec<String> = segments
            .iter()
            .map(|segment| match segment {
                PageSegment::Fixed(text) => text.clone(),
                PageSegment::Param(name) => format!("{{{name}}}"),
            })
            .collect();
        format!("/{}", parts.join("/"))
    };
    let whole = |segments: &[PageSegment]| {
        segments
            .iter()
            .all(|segment| matches!(segment, PageSegment::Fixed(_)))
    };
    let forms = table.forms.iter().map(|form| Listed {
        page: form.name.clone(),
        path: format!("/{}", form.path.join("/")),
        whole: true,
    });
    let sign_in = table.sign_in.iter().map(|_| Listed {
        page: "SignIn".to_string(),
        path: format!("/{SIGN_IN}"),
        whole: true,
    });
    table
        .pages
        .iter()
        .map(|page| Listed {
            page: page.name.clone(),
            path: of(&page.segments),
            whole: whole(&page.segments),
        })
        .chain(forms)
        .chain(sign_in)
        .collect()
}

/// What the browser's thread and the one that answers it know of each other.
struct Between {
    over: AtomicBool,
    /// When the last request was answered, in milliseconds from `began`.
    answered: AtomicU64,
    began: Instant,
}

impl Between {
    fn now(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Checks `program`'s pages, answering them from `host`; `says` is told each
/// address as it is opened.
pub fn check(
    program: &Program,
    host: &dyn Host,
    runtime: &jadpo_host_native::Runtime,
    asked: &Asked<'_>,
    says: &dyn Fn(&str),
) -> Result<Checked, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    let at = listener.local_addr().map_err(|error| error.to_string())?;
    let between = Between {
        over: AtomicBool::new(false),
        answered: AtomicU64::new(0),
        began: Instant::now(),
    };
    let app = program.app();
    let (table, routes) = (app.table, app.routes);
    let (tell, told) = channel();
    std::thread::scope(|scope| {
        let between = &between;
        let looked = scope.spawn(move || {
            // Dropped however it ends, so the other thread always stops.
            let _over = Over(&between.over);
            drive(table, routes, asked, at, between, &tell)
        });
        let served = serve(
            program,
            host,
            runtime,
            asked,
            (&listener, at),
            between,
            &|| {
                for address in told.try_iter() {
                    says(&address);
                }
            },
        );
        between.over.store(true, Ordering::SeqCst);
        let looked = looked
            .join()
            .unwrap_or_else(|_| Err("the browser's thread stopped".to_string()));
        served?;
        looked
    })
}

struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Answers the browser until it is done with.
fn serve(
    program: &Program,
    host: &dyn Host,
    runtime: &jadpo_host_native::Runtime,
    asked: &Asked<'_>,
    (listener, at): (&TcpListener, SocketAddr),
    between: &Between,
    each: &dyn Fn(),
) -> Result<(), String> {
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let worker = Worker::default();
    let mut reading: Vec<(TcpStream, Vec<u8>)> = Vec::new();
    while !between.over.load(Ordering::SeqCst) {
        each();
        let mut idle = true;
        while let Ok((stream, _)) = listener.accept() {
            let _ = stream.set_nonblocking(true);
            reading.push((stream, Vec::new()));
            idle = false;
        }
        for (mut stream, mut held) in std::mem::take(&mut reading) {
            let mut request = match read(&mut stream, &mut held) {
                Reading::More => {
                    reading.push((stream, held));
                    continue;
                }
                Reading::Closed => continue,
                Reading::Whole(request) => request,
            };
            idle = false;
            let response = if !own(&request, at, &asked.pass) {
                Response {
                    status: 403,
                    ..Response::default()
                }
            } else if let Some(shape) = shape(&request.path) {
                shape
            } else if let Some(refused) = refused(&request) {
                refused
            } else {
                as_asked(&mut request, asked.cookie.as_ref());
                let app = program.app();
                let mut response =
                    runtime.block_on(serve_request(&app, program, host, &worker, &request));
                // Each page is opened as though it were the first.
                response
                    .headers
                    .retain(|(name, _)| !name.eq_ignore_ascii_case("set-cookie"));
                response
            };
            write(stream, &response);
            between.answered.store(between.now(), Ordering::SeqCst);
        }
        if idle {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    each();
    Ok(())
}

/// Whether `request`, which came to `at`, is this run's own: its browser's
/// or [`ask`]'s, each of which holds `pass`.
fn own(request: &Request, at: SocketAddr, pass: &str) -> bool {
    let holds = |wanted: &str, value: &str| {
        let mut held = request.headers.iter().filter(|(name, _)| name == wanted);
        held.next().is_some_and(|(_, held)| held == value) && held.next().is_none()
    };
    holds("host", &at.to_string()) && holds(PASS, pass)
}

/// Why `request` never reaches the app: it isn't a `GET`, or asks for a
/// socket, whose messages could change something.
fn refused(request: &Request) -> Option<Response> {
    let status = if request.method != "GET" {
        405
    } else if request.header("upgrade").is_some() {
        404
    } else {
        return None;
    };
    Some(Response {
        status,
        ..Response::default()
    })
}

/// `request` from whom the pages are opened as, in the app's own language:
/// the browser holds no cookie, so none of its scripts can read one. What let
/// it in goes no further, so no page can show it.
fn as_asked(request: &mut Request, cookie: Option<&(String, String)>) {
    request.headers.retain(|(name, _)| {
        !["cookie", "accept-language", "authorization", PASS]
            .iter()
            .any(|left| name.eq_ignore_ascii_case(left))
    });
    if let Some((name, value)) = cookie {
        request
            .headers
            .push(("cookie".to_string(), format!("{name}={value}")));
    }
}

/// The picture of one shape that a page's own is tried with.
fn shape(path: &str) -> Option<Response> {
    let (width, height) = path
        .strip_prefix("/_jadpo/check/")?
        .strip_suffix(".svg")?
        .split_once('x')?;
    let (width, height): (u16, u16) = (width.parse().ok()?, height.parse().ok()?);
    Some(Response {
        status: 200,
        headers: vec![("content-type".to_string(), "image/svg+xml".to_string())],
        body: format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\"/>"
        )
        .into_bytes(),
        ..Response::default()
    })
}

/// What asking for an address answers, before a browser opens it.
struct Answered {
    status: u16,
    /// Where it sends on to.
    location: Option<String>,
    page: bool,
    body: String,
}

fn ask(at: SocketAddr, address: &str, pass: &str) -> Result<Answered, String> {
    let failed = |error: std::io::Error| error.to_string();
    let mut stream = TcpStream::connect(at).map_err(failed)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .map_err(failed)?;
    stream
        .write_all(
            format!(
                "GET {address} HTTP/1.1\r\nhost: {at}\r\n{PASS}: {pass}\r\naccept: text/html\r\n\r\n"
            )
            .as_bytes(),
        )
        .map_err(failed)?;
    let mut held = Vec::new();
    stream.read_to_end(&mut held).map_err(failed)?;
    let text = String::from_utf8_lossy(&held);
    let (head, body) = text.split_once("\r\n\r\n").ok_or("nothing was answered")?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1)?.parse().ok())
        .ok_or("nothing was answered")?;
    let header = |wanted: &str| {
        lines
            .clone()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(_, value)| value.trim().to_string())
    };
    Ok(Answered {
        status,
        location: header("location"),
        page: header("content-type").is_some_and(|held| held.starts_with("text/html")),
        body: body.to_string(),
    })
}

/// What is still to open, and what was found.
struct Round<'a> {
    table: &'a RouteTable,
    routes: &'a Routes,
    queue: VecDeque<Place>,
    seen: BTreeSet<String>,
    of_each: BTreeMap<String, usize>,
    /// Each page's other addresses, for when one of those has nothing to
    /// check.
    waiting: BTreeMap<String, VecDeque<Place>>,
    /// Why a page's address wasn't checked, for one none of whose is.
    why: BTreeMap<String, Why>,
    out: Checked,
}

impl Round<'_> {
    /// Opens `address` in its turn, when it is a page's and one not met.
    fn add(&mut self, address: &str) {
        let Some(page) = page_at(self.table, self.routes, address) else {
            return;
        };
        if !self.seen.insert(address.to_string()) {
            return;
        }
        let place = Place {
            page,
            address: address.to_string(),
        };
        let met = self.of_each.entry(place.page.clone()).or_default();
        if *met < MOST_OF_A_PAGE {
            *met += 1;
            self.queue.push_back(place);
        } else {
            self.waiting
                .entry(place.page.clone())
                .or_default()
                .push_back(place);
        }
    }

    /// `place` turned out to have nothing to check, so another of its page's
    /// addresses is asked for in its place.
    fn leave(&mut self, place: &Place, why: Why) {
        let next = self.waiting.get_mut(&place.page);
        if let Some(next) = next.and_then(VecDeque::pop_front) {
            self.queue.push_back(next);
        } else if let Some(met) = self.of_each.get_mut(&place.page) {
            *met = met.saturating_sub(1);
        }
        self.why.entry(place.page.clone()).or_insert(why);
    }

    fn wrong(&mut self, at: &Place, check: &str, what: String, screens: Vec<Screen>) {
        self.out.faults.push(Fault {
            at: at.clone(),
            check: check.to_string(),
            what,
            element: None,
            selector: None,
            how: None,
            colours: None,
            sizes: None,
            screens,
        });
    }
}

/// Opens each page and looks at it.
fn drive(
    table: &RouteTable,
    routes: &Routes,
    asked: &Asked<'_>,
    at: SocketAddr,
    between: &Between,
    tell: &Sender<String>,
) -> Result<Checked, String> {
    let every = pages(table);
    let given = !asked.addresses.is_empty();
    let mut round = Round {
        table,
        routes,
        queue: VecDeque::new(),
        seen: BTreeSet::new(),
        of_each: BTreeMap::new(),
        waiting: BTreeMap::new(),
        why: BTreeMap::new(),
        out: Checked::default(),
    };
    if given {
        for address in asked.addresses {
            if let Some(page) = page_at(table, routes, address)
                && round.seen.insert(address.clone())
            {
                round.queue.push_back(Place {
                    page,
                    address: address.clone(),
                });
            }
        }
    } else {
        for listed in every.iter().filter(|listed| listed.whole) {
            round.add(&listed.path);
        }
    }
    let mut tab = None;
    let mut count = 0;
    while let Some(place) = round.queue.pop_front() {
        if !given && round.out.stopped.is_none() {
            round.out.stopped = if round.out.pages.len() >= MOST {
                Some(Limit::Checked)
            } else if count >= MOST_ASKED {
                Some(Limit::Asked)
            } else {
                None
            };
        }
        if round.out.stopped.is_some() {
            round.leave(&place, Why::TooMany);
            continue;
        }
        count += 1;
        let _ = tell.send(place.address.clone());
        let answered = ask(at, &place.address, &asked.pass)?;
        match answered.status {
            200 if answered.page => {}
            300..=399 => {
                let to = answered
                    .location
                    .filter(|to| to.starts_with('/') && !to.starts_with("//"))
                    .unwrap_or_default();
                let signs_in = to
                    .strip_prefix(&format!("/{SIGN_IN}"))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('?'));
                if given && page_at(table, routes, &to).is_none_or(|_| signs_in) {
                    let what = if signs_in {
                        "it asks for someone to sign in"
                    } else {
                        "it sends whoever opens it somewhere that isn't a page of the app"
                    };
                    round.wrong(&place, "answer", what.to_string(), Vec::new());
                    round.out.pages.push(place);
                } else if signs_in {
                    round.leave(&place, Why::SignedOut);
                } else {
                    round.leave(&place, Why::Elsewhere);
                    round.add(&to);
                }
                continue;
            }
            status if given || status >= 500 => {
                let what = format!("it answers {status}");
                round.wrong(&place, "answer", what, Vec::new());
                round.out.pages.push(place);
                continue;
            }
            401 => {
                round.leave(&place, Why::SignedOut);
                continue;
            }
            status => {
                round.leave(&place, Why::Answered(status));
                continue;
            }
        }
        let mut open = match tab.take() {
            Some(open) => open,
            None => opened(asked, at)?,
        };
        match look(&mut open, asked.axe, at, &place, &answered.body, between) {
            Ok((faults, links)) => {
                round.out.faults.extend(faults);
                if !given {
                    for link in links {
                        round.add(&link);
                    }
                }
                tab = Some(open);
            }
            // The next has a browser of its own, as this one may be stuck.
            Err(error) => round.wrong(&place, "stopped", error, Vec::new()),
        }
        round.out.pages.push(place);
    }
    let checked: BTreeSet<&str> = round.out.pages.iter().map(|at| at.page.as_str()).collect();
    round.out.left = every
        .iter()
        .filter(|listed| !checked.contains(listed.page.as_str()))
        .filter(|listed| !given || round.why.contains_key(&listed.page))
        .map(|listed| Left {
            page: listed.page.clone(),
            path: listed.path.clone(),
            why: round
                .why
                .get(&listed.page)
                .copied()
                .unwrap_or(Why::NotLinked),
        })
        .collect();
    // A journey's form is a page beside its own, of the same name.
    let mut met = BTreeSet::new();
    round.out.left.retain(|left| met.insert(left.page.clone()));
    Ok(round.out)
}

/// A tab that answers every question a page asks, so none waits for one.
/// It reaches nothing but `at`, so what each of its requests holds goes
/// nowhere else, and a page's script is given no way to see it: a service
/// worker would.
fn opened(asked: &Asked<'_>, at: SocketAddr) -> Result<Tab, String> {
    let mut tab = Tab::open(asked.browser, Some(at))?;
    tab.call("Network.enable", json!({}))?;
    tab.call("Network.setBypassServiceWorker", json!({ "bypass": true }))?;
    tab.call(
        "Network.setExtraHTTPHeaders",
        json!({ "headers": { PASS: asked.pass } }),
    )?;
    let quiet = "window.alert = () => {}; window.confirm = () => false; window.prompt = () => null; window.print = () => {};";
    tab.call(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": quiet }),
    )?;
    Ok(tab)
}

/// What is wrong with the page at `place`, sent as `html`, and the addresses
/// it links to.
fn look(
    tab: &mut Tab,
    axe: &str,
    at: SocketAddr,
    place: &Place,
    html: &str,
    between: &Between,
) -> Result<(Vec<Fault>, Vec<String>), String> {
    let quality = QUALITY.trim();
    let held = tab.see(&format!(
        "(({{ screens, narrowest }}) => ({{ screens, narrowest }}))({quality})"
    ))?;
    let screens = [
        (Screen::Phone, held["screens"][0].clone()),
        (Screen::Desktop, held["screens"][1].clone()),
    ];
    let mut faults: Vec<Fault> = Vec::new();
    let mut links = Vec::new();
    for (screen, size) in screens {
        sized(tab, &size)?;
        let media = json!({ "features": [
            { "name": "prefers-color-scheme", "value": size["scheme"] },
            { "name": "prefers-reduced-motion", "value": "reduce" },
        ] });
        tab.call("Emulation.setEmulatedMedia", media)?;
        load(tab, &format!("http://{at}{}", place.address), between)?;
        if screen == Screen::Phone {
            let html = serde_json::to_string(html).map_err(|error| error.to_string())?;
            let found = tab.see(&format!("({quality}).weighed({html})"))?;
            // It is sent the same to every screen.
            note(&mut faults, place, &found, &[]);
            let found = tab.see(&format!("({quality}).links()"))?;
            links = serde_json::from_value(found).unwrap_or_default();
        }
        for code in ["loads()", "sideways()"] {
            let found = tab.see(&format!("({quality}).{code}"))?;
            note(&mut faults, place, &found, &[screen]);
        }
        tab.see(&format!("{axe}\n;void 0"))?;
        let found = tab.see(&format!("({quality}).reached()"))?;
        note(&mut faults, place, &found, &[screen]);
        if screen == Screen::Phone {
            sized(tab, &held["narrowest"])?;
            let found = tab.see(&format!("({quality}).sideways()"))?;
            note(&mut faults, place, &found, &[Screen::Narrowest]);
        }
    }
    Ok((faults, links))
}

fn sized(tab: &mut Tab, size: &Value) -> Result<(), String> {
    let metrics = json!({
        "width": size["width"],
        "height": size["height"],
        "deviceScaleFactor": 1,
        "mobile": false,
    });
    tab.call("Emulation.setDeviceMetricsOverride", metrics)?;
    Ok(())
}

/// Opens `url` and waits until it is drawn and asks for nothing more.
fn load(tab: &mut Tab, url: &str, between: &Between) -> Result<(), String> {
    // Another address first, so that the page is never one only scrolled.
    tab.call("Page.navigate", json!({ "url": "about:blank" }))?;
    let gone = tab.call("Page.navigate", json!({ "url": url }))?;
    if let Some(error) = gone["errorText"].as_str().filter(|error| !error.is_empty()) {
        return Err(format!("the browser couldn't open it: {error}"));
    }
    let end = Instant::now() + PATIENCE;
    let ready = "document.readyState === 'complete' && location.href !== 'about:blank'";
    while tab.see(ready)? != true {
        if Instant::now() > end {
            return Err("it was still loading after 20 seconds".to_string());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    tab.see("document.fonts.ready.then(() => true)")?;
    let end = Instant::now() + QUIET_AT_MOST;
    while Instant::now() < end {
        let since = between
            .now()
            .saturating_sub(between.answered.load(Ordering::SeqCst));
        if u128::from(since) >= QUIET.as_millis() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Adds what `found` says is wrong at `place` on `screens`, or the screen to
/// one already found on another.
fn note(faults: &mut Vec<Fault>, place: &Place, found: &Value, screens: &[Screen]) {
    let text = |one: &Value, name: &str| {
        one[name]
            .as_str()
            .filter(|held| !held.is_empty())
            .map(str::to_string)
    };
    for one in found.as_array().into_iter().flatten() {
        let Some(check) = text(one, "check") else {
            continue;
        };
        let sizes = [("bytes", "most"), ("wide", "screen")]
            .iter()
            .find_map(|(size, most)| Some((one[size].as_u64()?, one[most].as_u64()?)));
        let held = &one["colours"];
        let colours = held.is_object().then(|| Colours {
            text: held["text"].as_str().unwrap_or_default().to_string(),
            behind: held["behind"].as_str().unwrap_or_default().to_string(),
            ratio: held["ratio"].as_f64().unwrap_or_default(),
            needed: held["needed"].as_f64().unwrap_or_default(),
        });
        let fault = Fault {
            at: place.clone(),
            check,
            what: text(one, "what").unwrap_or_default(),
            element: text(one, "element"),
            selector: text(one, "selector"),
            how: text(one, "how"),
            colours,
            sizes,
            screens: screens.to_vec(),
        };
        // A page too wide is so by a different amount on each screen.
        let same = faults.iter_mut().find(|held| {
            held.check == fault.check
                && held.element == fault.element
                && held.selector == fault.selector
                && held.colours == fault.colours
        });
        match same {
            Some(held) => held.screens.extend_from_slice(screens),
            None => faults.push(fault),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(headers: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".to_string(),
            path: "/".to_string(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            ..Request::default()
        }
    }

    /// Only what holds the run's own value, once, and names the address it
    /// came to is answered.
    #[test]
    fn only_a_runs_own_requests_are_answered() {
        let at: SocketAddr = "127.0.0.1:4000".parse().expect("an address");
        let answered = |headers: &[(&str, &str)]| own(&request(headers), at, "made-up");
        assert!(answered(&[("host", "127.0.0.1:4000"), (PASS, "made-up")]));
        for refused in [
            &[("host", "127.0.0.1:4000")][..],
            &[("host", "127.0.0.1:4000"), (PASS, "")],
            &[("host", "127.0.0.1:4000"), (PASS, "another")],
            &[
                ("host", "127.0.0.1:4000"),
                (PASS, "another"),
                (PASS, "made-up"),
            ],
            &[(PASS, "made-up")],
            &[("host", "localhost:4000"), (PASS, "made-up")],
            &[("host", "127.0.0.1"), (PASS, "made-up")],
            &[("host", "shop.example:4000"), (PASS, "made-up")],
        ] {
            assert!(!answered(refused), "{refused:?}");
        }
    }

    /// Nothing but a plain `GET` reaches the app.
    #[test]
    fn what_a_page_sends_is_refused() {
        let sent = |method: &str, headers: &[(&str, &str)]| {
            let request = Request {
                method: method.to_string(),
                ..request(headers)
            };
            refused(&request).map(|response| response.status)
        };
        for method in ["POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"] {
            assert_eq!(sent(method, &[]), Some(405), "{method}");
        }
        assert_eq!(sent("GET", &[("upgrade", "websocket")]), Some(404));
        assert_eq!(sent("GET", &[]), None);
    }

    /// What let a request in never reaches the app, nor does a cookie it
    /// came with.
    #[test]
    fn the_app_is_never_given_what_let_a_request_in() {
        let mut asked = request(&[("host", "a"), (PASS, "made-up"), ("cookie", "b=c")]);
        as_asked(&mut asked, Some(&("s".to_string(), "t".to_string())));
        let held = [("host", "a"), ("cookie", "s=t")];
        assert_eq!(asked.headers, request(&held).headers);
    }

    /// The browser of a check reaches the check's own server, and no other on
    /// this machine.
    #[test]
    fn the_browser_reaches_nothing_else() {
        let Some(browser) = super::super::installed() else {
            return;
        };
        let listen = || {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
            listener.set_nonblocking(true).expect("nonblocking");
            let at = listener.local_addr().expect("its address");
            (listener, at)
        };
        let ((checks, at), (others, other)) = (listen(), listen());
        let asked = Asked {
            addresses: &[],
            cookie: None,
            pass: "made-up".to_string(),
            browser: &browser,
            axe: "",
        };
        let mut tab = opened(&asked, at).expect("a tab");
        let went = tab
            .call(
                "Page.navigate",
                json!({ "url": format!("http://{other}/") }),
            )
            .expect("an answer");
        assert!(went["errorText"].is_string(), "{went}");
        assert!(others.accept().is_err(), "the other was reached");
        let server = std::thread::spawn(move || {
            let end = Instant::now() + PATIENCE;
            let (mut stream, mut held) = (None, Vec::new());
            while Instant::now() < end {
                if stream.is_none()
                    && let Ok((come, _)) = checks.accept()
                {
                    come.set_nonblocking(true).expect("nonblocking");
                    stream = Some(come);
                }
                if let Some(mut come) = stream.take() {
                    match read(&mut come, &mut held) {
                        Reading::Whole(request) => {
                            let answer = Response {
                                status: 200,
                                ..Response::default()
                            };
                            write(come, &answer);
                            return Some(own(&request, at, "made-up"));
                        }
                        Reading::More => stream = Some(come),
                        Reading::Closed => held.clear(),
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            None
        });
        tab.call("Page.navigate", json!({ "url": format!("http://{at}/") }))
            .expect("an answer");
        assert_eq!(server.join().expect("served"), Some(true));
    }
}
