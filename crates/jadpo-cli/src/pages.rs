//! `jadpo pages check` (area 22, "Checking your own pages"; chunk PG19):
//! opens the app's own pages in a browser and says what is slow about them
//! or can't be used by everyone.
//!
//! It works as `jadpo call` does: the project is checked, its settings read
//! as `jadpo dev` reads them, and its databases found as `jadpo seed` finds
//! them, every one on this machine with every migration applied. The pages
//! are then drawn in this process and opened in a headless Chrome
//! ([`jadpo_test::pages::check`]). Nothing is written: only a `GET` reaches
//! the app, every transaction is rolled back, and `--as` signs someone in
//! with no session kept. Nothing leaves this machine ([`Runs::Pages`]).
//!
//! What a page says is anybody's text, so a screen shows it as
//! [`jadpo_term`] shows all text, with nothing in it that could move a
//! terminal.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jadpo_diag::{Diagnostic, rule};
use jadpo_runtime::looking::Looking;
use jadpo_runtime::{Clock, Env, Host};
use jadpo_term::{Block, Fact, Json, Outcome, Row, Screen};
use jadpo_test::pages::check::{self, Checked, Fault, Left, Limit, Place, Why};

use crate::call::{NOBODY, Who};
use crate::database::Address;
use crate::run::{Call, Reply};
use crate::schedules::plural;
use crate::seed::Runs;
use crate::table::Value;

/// What `jadpo pages` does.
pub const ACTIONS: &[Value] = &[
    Value {
        name: "check",
        description: "Check the pages for speed and accessibility",
    },
    Value {
        name: "android",
        description: "Write the project of an app for Android",
    },
];

/// What each of them does, for whoever asked for neither.
const DOES: &str = "`check` opens the app's pages and says what is wrong with them, and `android` makes an app for phones of them.";

/// The most pages one fault is shown on; `--json` names them all.
const MOST_SHOWN: usize = 3;
/// The most of an element a screen shows.
const MOST_ELEMENT: usize = 100;

fn arguments(
    message: impl Into<String>,
    reason: impl Into<String>,
    next: impl Into<String>,
) -> Diagnostic {
    Diagnostic::new(&rule::CLI_PAGES_ARGUMENTS, message.into())
        .reason(reason.into())
        .next(next.into())
}

fn unavailable(message: String, reason: String) -> Diagnostic {
    Diagnostic::new(&rule::PAGES_UNAVAILABLE, message)
        .reason(reason)
        .next("Check the database is running, then run `jadpo pages check` again")
}

/// What the command line asked for.
struct Asked {
    addresses: Vec<String>,
    user: Option<String>,
}

fn asked(call: &Call) -> Result<Asked, Box<Diagnostic>> {
    let Some((action, addresses)) = call.arguments.split_first() else {
        return Err(Box::new(arguments(
            "`jadpo pages` needs something to do",
            DOES,
            "Run `jadpo pages check`",
        )));
    };
    if action != "check" {
        let next = if action.starts_with('/') {
            format!("Run `jadpo pages check {action}`")
        } else {
            "Run `jadpo pages check`".to_string()
        };
        return Err(Box::new(arguments(
            format!("`{action}` isn't something `jadpo pages` does"),
            DOES,
            next,
        )));
    }
    let addresses = addresses
        .iter()
        .map(|given| address(given))
        .collect::<Result<_, _>>()?;
    let user = match call.value("--as") {
        Some(written) if jadpo_std::standard::storage::uuid_bytes(written).is_none() => {
            return Err(Box::new(arguments(
                format!("`{written}` isn't a user's id"),
                "`--as` signs in as a user by their id, a UUID, as the user entity's `id: Uuid` holds it.",
                "Give `--as` the `id` of a user in the database",
            )));
        }
        user => user.map(str::to_ascii_lowercase),
    };
    Ok(Asked { addresses, user })
}

/// `given`, a path with any query, as a browser sends it.
fn address(given: &str) -> Result<String, Box<Diagnostic>> {
    let whole = given.starts_with('/') && !given.starts_with("//");
    if !whole || given.contains(|c: char| c.is_control()) {
        let path = given
            .split_once("://")
            .and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..]))
            .filter(|path| !path.contains(|c: char| c.is_control()))
            .unwrap_or("/");
        return Err(Box::new(arguments(
            format!("`{given}` isn't the address of a page"),
            "A page's address starts with `/`, as its `path:` does. `jadpo pages check` opens the pages of the project you are in, never a site's.",
            format!("Give it the page's own address, such as `{path}`"),
        )));
    }
    let given = given.split('#').next().unwrap_or_default();
    let mut out = String::with_capacity(given.len());
    for byte in given.bytes() {
        if byte.is_ascii_graphic() {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(out)
}

/// `jadpo pages check [address…] [--as <user id>] [--url <url>]`, and
/// `jadpo pages android` ([`crate::phone_app`]).
pub fn pages(call: &Call) -> Reply {
    if call
        .arguments
        .first()
        .is_some_and(|action| action == "android")
    {
        for flag in ["--as", "--url"] {
            if call.value(flag).is_some() {
                return Reply::failed(arguments(
                    format!("`jadpo pages android` takes no `{flag}`"),
                    "It reads your source and no database, and the app signs people in by itself.",
                    format!("Leave out `{flag}`"),
                ));
            }
        }
        return crate::phone_app::android(call);
    }
    if call.value("--site").is_some() {
        return Reply::failed(arguments(
            "`--site` is for `jadpo pages android`",
            "`jadpo pages check` opens the pages of the project you are in, never a site's.",
            "Leave out `--site`",
        ));
    }
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("pages check");
    };
    let asked = match asked(call) {
        Ok(asked) => asked,
        Err(diagnostic) => return Reply::Failed(diagnostic),
    };
    let started = std::time::Instant::now();
    crate::run::say("Checking the project");
    let ready = match crate::dev::prepare(&root, &call.environment, true) {
        Ok(ready) => ready,
        Err((problems, sources)) => {
            return crate::seed::blocked(&root, &cwd, problems, sources, "pages check stopped");
        }
    };
    if let Err(diagnostic) = are_pages(&ready, &asked.addresses) {
        return Reply::Failed(diagnostic);
    }
    let addresses = match addresses(call, &root, &ready) {
        Ok(addresses) => addresses,
        Err(reply) => return reply,
    };
    let named = call.environment.var(jadpo_test::pages::VARIABLE);
    let Some(browser) = jadpo_test::pages::browser(named.map(std::ffi::OsStr::new)) else {
        return Reply::failed(no_browser(named));
    };
    let axe = match crate::axe::axe(&call.environment) {
        Ok(axe) => axe,
        Err(diagnostic) => return Reply::Failed(diagnostic),
    };
    let checked = match run(&root, &ready, &addresses, &asked, &browser, &axe.script) {
        Ok(Ok(checked)) => checked,
        Ok(Err(diagnostic)) => return Reply::Failed(diagnostic),
        Err(error) => {
            return Reply::failed(
                Diagnostic::new(
                    &rule::PAGES_UNAVAILABLE,
                    "The pages couldn't be checked".to_string(),
                )
                .reason(format!("Opening them failed: {error}."))
                .next("Run `jadpo pages check` again, or name another browser with `CHROME`"),
            );
        }
    };
    reply(&asked, &checked, axe.fetched, started.elapsed())
}

/// Refuses an address that opens none of the app's pages.
fn are_pages(ready: &crate::dev::Ready, addresses: &[String]) -> Result<(), Box<Diagnostic>> {
    let program = jadpo_interp::Program::new(Arc::clone(&ready.prepared));
    let app = program.app();
    for address in addresses {
        if check::page_at(app.table, app.routes, address).is_some() {
            continue;
        }
        let paths: Vec<String> = check::pages(app.table)
            .into_iter()
            .map(|page| page.path)
            .collect();
        let next = match jadpo_diag::nearest(address, paths.iter().map(String::as_str)) {
            Some(near) => format!("Use `{near}` instead of `{address}`"),
            None => "Run `jadpo pages check` with no address, which finds the pages itself".into(),
        };
        return Err(Box::new(arguments(
            format!("`{address}` isn't one of the app's pages"),
            "No `page` or `journey` has a `path:` it fits. A route of an API, a file and a link that signs someone in or out aren't pages to check.",
            next,
        )));
    }
    Ok(())
}

fn no_browser(named: Option<&str>) -> Diagnostic {
    let reason = match named.filter(|named| !named.is_empty()) {
        Some(named) => {
            format!("`CHROME` names `{named}`, and there is no such file.")
        }
        None => "The pages are opened in Chrome or Chromium on this machine, and none is in a place it is installed.".to_string(),
    };
    Diagnostic::new(
        &rule::PAGES_NO_BROWSER,
        "The pages weren't checked: this machine has no Chrome",
    )
    .reason(reason)
    .next("Install Chrome or Chromium, or name one with the variable `CHROME`, then run the command again")
}

/// Each store's database, every one of them on this machine and migrated.
fn addresses(
    call: &Call,
    root: &Path,
    ready: &crate::dev::Ready,
) -> Result<BTreeMap<String, Address>, Reply> {
    if let Some(store) = ready.d1.keys().next() {
        return Err(Reply::failed(
            Diagnostic::new(
                &rule::PAGES_UNAVAILABLE,
                format!("The store `{store}` is kept in D1"),
            )
            .reason("`jadpo pages check` draws the pages from PostgreSQL databases on this machine, and can't open a D1 one yet.")
            .next("Check the pages by hand under `jadpo dev`"),
        ));
    }
    let rule = &rule::CLI_PAGES_ARGUMENTS;
    let addresses = crate::seed::databases(call, root, ready, "pages check", rule)?;
    // Every store passes before any is reached, and nothing skips it.
    for (store, address) in &addresses {
        if let Some(host) = crate::seed::elsewhere(store, address, unavailable)? {
            return Err(Reply::failed(crate::call::production_refused(
                &rule::PAGES_PRODUCTION_REFUSED,
                ("pages check", "opens the app's pages on your machine only"),
                store,
                &host,
            )));
        }
    }
    crate::call::migrated(&addresses, ready, "pages check", unavailable)?;
    Ok(addresses)
}

/// Draws the pages in the interpreter, on a stack large enough for it, and
/// opens each in `browser`.
fn run(
    root: &Path,
    ready: &crate::dev::Ready,
    addresses: &BTreeMap<String, Address>,
    asked: &Asked,
    browser: &Path,
    axe: &str,
) -> Result<Result<Checked, Box<Diagnostic>>, String> {
    let prepared = Arc::clone(&ready.prepared);
    let config = Arc::clone(&ready.config);
    let unset = ready.unset.clone();
    let ran = jadpo_interp::on_large_stack(move || {
        let program = jadpo_interp::Program::new(Arc::clone(&prepared)).with_config(&config);
        let runtime = jadpo_host_native::Runtime::new().map_err(|error| error.to_string())?;
        let host = crate::seed::dev_host(
            root,
            &program,
            &prepared,
            &config,
            &unset,
            addresses,
            Runs::Pages,
        )?;
        let now = host
            .now_ms()
            .ok_or_else(|| "the system clock can't be read".to_string())?;
        let token = token()?;
        let mut opened_by = None;
        let mut cookie = None;
        if let Some(id) = &asked.user {
            let env = Env {
                seed: None,
                clock: Clock::fixed(now),
            };
            let refused = |message: String, reason: &str, next: &str| {
                Ok(Err(Box::new(arguments(message, reason, next))))
            };
            match crate::call::who(&program, &host, &runtime, env, id)? {
                Who::Found(caller) => opened_by = Some(*caller),
                Who::NoUsers => {
                    return refused(
                        "This app signs no user in".to_string(),
                        "`--as` signs in as a user, and `principal { }` declares no `user:`.",
                        "Leave out `--as`, so the pages are opened by someone who isn't signed in",
                    );
                }
                Who::Nobody => {
                    return refused(
                        format!("No user has the id `{id}`"),
                        NOBODY,
                        "Give `--as` the `id` of a user in the database",
                    );
                }
            }
            let identity = prepared.plan().routes().identity.as_ref();
            let Some(name) = identity.and_then(|identity| identity.cookie.clone()) else {
                return refused(
                    "This app signs no browser in".to_string(),
                    "A page knows who opens it by the browser's session, and `authentication { }` declares no `browser_session:`.",
                    "Leave out `--as`, so the pages are opened by someone who isn't signed in",
                );
            };
            cookie = Some((name, token.clone()));
        }
        let mut looking = Looking::new(token, opened_by);
        for (store, address) in addresses {
            let database = address
                .open()
                .map_err(|error| crate::schedules::store_error(&error))?;
            looking = looking.with_store(store, Box::new(database));
        }
        let host = host.looking_as(looking);
        let asked = check::Asked {
            addresses: &asked.addresses,
            cookie,
            pass: self::token()?,
            browser,
            axe,
        };
        check::check(&program, &host, &runtime, &asked, &|address| {
            crate::run::say(&format!("Opening {address}"));
        })
        .map(Ok)
    });
    ran.map_err(|error| error.to_string())?
}

/// A value of this run alone: what the session's cookie holds, and what each
/// request of its own does.
fn token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    if !crate::config::random(&mut bytes) {
        return Err("this machine gives no random bytes".to_string());
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// One thing to put right, wherever it was found.
struct Found<'a> {
    first: &'a Fault,
    elements: Vec<&'a str>,
    screens: BTreeSet<check::Screen>,
    places: Vec<&'a Place>,
}

/// The faults one change would put right together: the same element on
/// several pages, and for two colours every element drawn alike.
fn grouped(faults: &[Fault]) -> Vec<Found<'_>> {
    let mut out: Vec<Found<'_>> = Vec::new();
    for fault in faults {
        let same = out.iter_mut().find(|found| {
            let first = found.first;
            first.check == fault.check
                && match (&first.colours, &fault.colours) {
                    (Some(one), Some(other)) => one == other && drawn_as(first) == drawn_as(fault),
                    (None, None) => match &fault.element {
                        Some(element) => found.elements.contains(&element.as_str()),
                        // What has no element is the whole page's.
                        None => false,
                    },
                    _ => false,
                }
        });
        let found = match same {
            Some(found) => found,
            None => {
                out.push(Found {
                    first: fault,
                    elements: Vec::new(),
                    screens: BTreeSet::new(),
                    places: Vec::new(),
                });
                let Some(last) = out.last_mut() else { continue };
                last
            }
        };
        if let Some(element) = &fault.element
            && !found.elements.contains(&element.as_str())
        {
            found.elements.push(element);
        }
        found.screens.extend(&fault.screens);
        if !found.places.contains(&&fault.at) {
            found.places.push(&fault.at);
        }
    }
    out
}

/// A fault's element by its name and classes, which are what CSS styles.
fn drawn_as(fault: &Fault) -> Option<(&str, &str)> {
    let tag = fault.element.as_deref()?.split('>').next()?;
    let name = tag.split_whitespace().next()?;
    let class = tag
        .split_once(" class=\"")
        .and_then(|(_, rest)| rest.split('"').next())
        .unwrap_or_default();
    Some((name, class))
}

/// What is wrong in plain words, and what to do about it, by the name of the
/// check; `None` for the rest of axe's, which say what they ask for.
fn said(check: &str) -> Option<(&'static str, &'static str)> {
    Some(match check {
        "color-contrast" => (
            "Text is too close in colour to what is behind it",
            "Change one of the two colours, in `app.css` or in `theme:` in `app.jadpo`",
        ),
        "sideways" => (
            "The page has to be scrolled sideways",
            "Let the element be as narrow as the screen: `max-width: 100%` in place of a fixed width",
        ),
        "page-size" => (
            "The page is too much to send",
            "Show less on it: fewer rows at a time, or a page of its own for some of it",
        ),
        "style-size" => (
            "The app's own style is too much to send",
            "Shorten `app.css`: every page is sent all of it before it shows anything",
        ),
        "script-waited-for" => (
            "Nothing shows until a script has loaded",
            "Take the script out of the component's HTML and put it in the component's `.js` file",
        ),
        "style-waited-for" => (
            "Nothing shows until a stylesheet has loaded",
            "Put what it holds in `app.css`, which is sent in the page",
        ),
        "other-site" => (
            "Something is loaded from another site",
            "Keep it in the app, which serves its own pictures, fonts and scripts",
        ),
        "picture-room" => (
            "The page moves as a picture loads",
            "Give the picture an `aspect-ratio` in `app.css`, so its room is kept",
        ),
        "answer" => (
            "The page isn't shown",
            "Open it under `jadpo dev`, which shows why",
        ),
        "stopped" => (
            "The page couldn't be looked at",
            "Open it under `jadpo dev`, and see whether it finishes loading",
        ),
        "image-alt" | "input-image-alt" | "role-img-alt" | "svg-img-alt" => (
            "A picture says nothing to someone who can't see it",
            "Give it an `alt` that says what it shows, or `alt=\"\"` when it is only decoration",
        ),
        "label" | "select-name" | "aria-input-field-name" | "aria-toggle-field-name" => (
            "A field has no name for a screen reader to say",
            "Give it a `<label for>`, or an `aria-label` when its name isn't on the page",
        ),
        "button-name" | "input-button-name" | "aria-command-name" | "summary-name" => (
            "A button has no name for a screen reader to say",
            "Put words in it, or an `aria-label` when it shows only a picture",
        ),
        "link-name" => (
            "A link has no name for a screen reader to say",
            "Put words in it, or an `aria-label` when it shows only a picture",
        ),
        "heading-order" => (
            "A heading skips a level",
            "Use the level after the heading above it: an `<h3>` comes under an `<h2>`",
        ),
        "scrollable-region-focusable" => (
            "A part that scrolls can't be reached with the keyboard",
            "Give it `tabindex=\"0\"`",
        ),
        "nested-interactive" => (
            "A button or link is inside another",
            "Put them side by side: a screen reader says only the outer one",
        ),
        "target-size" => (
            "A button or link is too small to press",
            "Make it at least 24 pixels each way, or leave room around it",
        ),
        _ => return None,
    })
}

/// What a fault is headed by.
fn headline(fault: &Fault) -> String {
    said(&fault.check).map_or_else(
        || crate::dev::upper_first(&fault.what),
        |(what, _)| what.to_string(),
    )
}

/// `#cccccc on #ffffff` and the rest the screen says of it.
fn facts(found: &Found<'_>) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut row = |label: &str, value: String| rows.push((label.to_string(), value));
    for (at, place) in found.places.iter().take(MOST_SHOWN).enumerate() {
        let label = if at == 0 { "page" } else { "" };
        row(label, format!("{} at {}", place.page, place.address));
    }
    if let Some(more) = found
        .places
        .len()
        .checked_sub(MOST_SHOWN)
        .filter(|n| *n > 0)
    {
        row("", format!("and {}", plural(more as u64, "more", "more")));
    }
    if let Some(element) = found.elements.first() {
        let more = match found.elements.len() - 1 {
            0 => String::new(),
            more => format!(", and {more} more like it"),
        };
        row("element", format!("{}{more}", short(element)));
    }
    let first = found.first;
    match first.how.as_deref() {
        Some("unfolded") => row("when", "what folds away is open".to_string()),
        Some("in its dialog") => row("when", "its dialog is open".to_string()),
        Some("in its menu") => row("when", "its menu is open".to_string()),
        _ => {}
    }
    if let Some(colours) = &first.colours {
        row(
            "colours",
            format!(
                "{} on {}, {} to 1, and {} to 1 is needed",
                colours.text,
                colours.behind,
                number(colours.ratio),
                number(colours.needed)
            ),
        );
    }
    match (first.check.as_str(), first.sizes) {
        ("sideways", Some((wide, screen))) => row(
            "width",
            format!("{wide} pixels wide, on a screen of {screen}"),
        ),
        (_, Some((size, most))) => row(
            "size",
            format!(
                "{} bytes compressed, and {} is the most",
                thousands(size),
                thousands(most)
            ),
        ),
        ("answer" | "stopped", _) => row("reason", first.what.clone()),
        _ => {}
    }
    if !found.screens.is_empty() {
        let screens: Vec<&str> = found.screens.iter().map(|one| on(*one)).collect();
        row("screen", screens.join(", "));
    }
    let next = match said(&first.check) {
        Some((_, next)) => next.to_string(),
        // axe has a page for each of its rules.
        None => format!(
            "Read https://dequeuniversity.com/rules/axe/4.14/{}",
            first.check
        ),
    };
    row("next", next);
    row("check", first.check.clone());
    rows
}

fn on(screen: check::Screen) -> &'static str {
    match screen {
        check::Screen::Phone => "a phone in light",
        check::Screen::Desktop => "a desktop in dark",
        check::Screen::Narrowest => "one 320 pixels wide",
    }
}

/// An element in a line of the screen, its spaces as a browser draws them.
fn short(element: &str) -> String {
    let whole = element.split_whitespace().collect::<Vec<_>>().join(" ");
    match whole.char_indices().nth(MOST_ELEMENT) {
        Some((at, _)) => format!("{}…", &whole[..at]),
        None => whole,
    }
}

/// A ratio, which axe gives to two places: `4.5`, `1.6`, `3`.
fn number(ratio: f64) -> String {
    let text = format!("{ratio:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Where a run stopped with addresses still to open.
fn stopped(limit: Limit) -> String {
    match limit {
        Limit::Checked => format!("stopped after checking {} addresses", check::MOST),
        Limit::Asked => format!("stopped after asking for {} addresses", check::MOST_ASKED),
    }
}

/// Why a page wasn't checked.
fn because(why: Why) -> String {
    match why {
        Why::NotLinked => "no page that was checked links to one".to_string(),
        Why::SignedOut => "asks for someone signed in".to_string(),
        Why::Answered(status) => format!("answers {status}"),
        Why::Elsewhere => "sends whoever opens it to another page".to_string(),
        Why::TooMany => "the check stopped before it".to_string(),
    }
}

fn reply(asked: &Asked, checked: &Checked, fetched: bool, took: std::time::Duration) -> Reply {
    let found = grouped(&checked.faults);
    let mut screen = Screen::new();
    let mut facts_of: Vec<String> = Vec::new();
    if let Some(user) = &asked.user {
        facts_of.push(format!("as {user}"));
    }
    if fetched {
        facts_of.push(format!("fetched axe-core {} once", crate::axe::VERSION));
    }
    screen.push(Block::header("jadpo pages check", facts_of));
    let mut rows: Vec<Row> = Vec::new();
    for place in &checked.pages {
        match rows.iter_mut().find(|row| row.name == place.page) {
            Some(row) => row.description.push_str(&format!("  {}", place.address)),
            None => rows.push(Row::new(&place.page, &place.address)),
        }
    }
    if !rows.is_empty() {
        screen.push(Block::list("Checked", rows));
    }
    let mut diagnostics = Vec::new();
    for found in &found {
        let subject = headline(found.first);
        let facts = facts(found);
        let next = facts
            .iter()
            .find(|(label, _)| label == "next")
            .map(|(_, next)| next.clone())
            .unwrap_or_default();
        let place = &found.first.at;
        diagnostics.push(
            Diagnostic::new(
                &rule::PAGES_CHECK_FAILED,
                format!("{subject}, on `{}` at {}", place.page, place.address),
            )
            .reason(format!("{}.", first_line(found)))
            .next(next),
        );
        screen.push(Block::Failed {
            subject,
            fields: facts,
        });
    }
    if !checked.left.is_empty() {
        let rows = checked
            .left
            .iter()
            .map(|left| Row::new(format!("{}  {}", left.page, left.path), because(left.why)));
        screen.push(Block::list("Not checked", rows.collect()));
    }
    let mut counts = Vec::new();
    if !found.is_empty() {
        counts.push(Fact::problem(plural(found.len() as u64, "fault", "faults")));
    }
    let pages: BTreeSet<&str> = checked.pages.iter().map(|at| at.page.as_str()).collect();
    counts.push(Fact::plain(format!(
        "{} at {}",
        plural(pages.len() as u64, "page", "pages"),
        plural(checked.pages.len() as u64, "address", "addresses")
    )));
    if !checked.left.is_empty() {
        counts.push(Fact::plain(format!("{} not checked", checked.left.len())));
    }
    if let Some(limit) = checked.stopped {
        counts.push(Fact::plain(stopped(limit)));
    }
    counts.push(Fact::plain(format!("{:.1} s", took.as_secs_f64())));
    screen.push(if found.is_empty() {
        Block::summary(Outcome::Success, "pages checked", counts)
    } else {
        Block::summary(Outcome::Failure, "pages check failed", counts)
    });
    if let Some((command, reason)) = hint(asked, &checked.left) {
        screen.push(Block::hint(command, reason));
    }
    Reply::Report {
        screen,
        data: data(checked, &found),
        diagnostics,
        sources: BTreeMap::new(),
    }
}

/// The element and what is wrong with it, in one sentence.
fn first_line(found: &Found<'_>) -> String {
    let first = found.first;
    let rows = facts(found);
    let held = |label: &str| {
        rows.iter()
            .find(|(held, _)| held == label)
            .map(|(_, value)| value.as_str())
    };
    let what = held("colours")
        .or_else(|| held("width"))
        .or_else(|| held("size"))
        .unwrap_or(&first.what);
    match &first.element {
        Some(element) => format!("{}: {what}", short(element)),
        None => crate::dev::upper_first(what),
    }
}

/// How to check what wasn't.
fn hint(asked: &Asked, left: &[Left]) -> Option<(String, &'static str)> {
    if asked.user.is_none() && left.iter().any(|left| left.why == Why::SignedOut) {
        return Some((
            "jadpo pages check --as <user id>".to_string(),
            "opens them as that user",
        ));
    }
    let left = left
        .iter()
        .find(|left| matches!(left.why, Why::NotLinked | Why::TooMany))?;
    let reason = if left.path.contains('{') {
        "checks it, with a real value for each blank"
    } else {
        "checks it"
    };
    Some((format!("jadpo pages check {}", left.path), reason))
}

fn data(checked: &Checked, found: &[Found<'_>]) -> Json {
    let place = |place: &Place| {
        Json::object([
            ("page", Json::from(place.page.as_str())),
            ("address", Json::from(place.address.as_str())),
        ])
    };
    let faults = found.iter().map(|found| {
        let first = found.first;
        let mut held = vec![
            ("check", Json::from(first.check.as_str())),
            ("what", Json::from(headline(first))),
        ];
        if !found.elements.is_empty() {
            held.push((
                "elements",
                Json::array(found.elements.iter().map(|element| Json::from(*element))),
            ));
        }
        for (name, value) in [("selector", &first.selector), ("when", &first.how)] {
            if let Some(value) = value {
                held.push((name, Json::from(value.as_str())));
            }
        }
        if let Some(colours) = &first.colours {
            held.push((
                "colours",
                Json::object([
                    ("text", Json::from(colours.text.as_str())),
                    ("behind", Json::from(colours.behind.as_str())),
                    ("ratio", Json::from(format!("{}:1", number(colours.ratio)))),
                    (
                        "needed",
                        Json::from(format!("{}:1", number(colours.needed))),
                    ),
                ]),
            ));
        }
        if let Some((size, most)) = first.sizes {
            let names = match first.check.as_str() {
                "sideways" => ("width", "screenWidth"),
                _ => ("bytes", "mostBytes"),
            };
            held.push((names.0, Json::from(i64::try_from(size).unwrap_or(i64::MAX))));
            held.push((names.1, Json::from(i64::try_from(most).unwrap_or(i64::MAX))));
        }
        if matches!(first.check.as_str(), "answer" | "stopped") {
            held.push(("reason", Json::from(first.what.as_str())));
        }
        held.push((
            "screens",
            Json::array(found.screens.iter().map(|screen| {
                Json::from(match screen {
                    check::Screen::Phone => "phone",
                    check::Screen::Desktop => "desktop",
                    check::Screen::Narrowest => "narrowest",
                })
            })),
        ));
        held.push((
            "pages",
            Json::array(found.places.iter().map(|at| place(at))),
        ));
        Json::object(held)
    });
    let left = checked.left.iter().map(|left| {
        Json::object([
            ("page", Json::from(left.page.as_str())),
            ("path", Json::from(left.path.as_str())),
            ("reason", Json::from(because(left.why))),
        ])
    });
    Json::object([
        ("faults", Json::array(faults)),
        ("pages", Json::array(checked.pages.iter().map(place))),
        ("notChecked", Json::array(left)),
        (
            "stopped",
            checked
                .stopped
                .map_or(Json::Null, |limit| Json::from(stopped(limit))),
        ),
    ])
}
