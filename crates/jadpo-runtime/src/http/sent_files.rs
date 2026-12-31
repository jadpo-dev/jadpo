//! A file sent from a page (area 22, "Sending a file"; chunk PG14): a form
//! that asks for one is sent as `multipart/form-data`, with no script, to
//! the page's own address. The page asks the route `from:` names for a slot,
//! as the person sending it, and puts the file there as it arrives.
//!
//! What a stranger sends is trusted for nothing. In this order, before a
//! byte of a file is read: the address's requests are counted, the form came
//! from this site, the step or the button it names is on this page and asks
//! for that file, and the slot's own route lets this person have one. Then
//! the file is counted as it comes, with nothing kept at the first byte over
//! its limit, and its type is told from its first bytes. A form that isn't
//! let through stores nothing.
//!
//! A file waits under its slot while the rest is filled in, as any upload
//! not attached yet does, and is deleted after a day if it never is. What
//! the page holds of it is sealed, and opens only beside the cookie of the
//! browser that sent it, so the slot's token is never in a page.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use jadpo_std::files::{HEAD_BYTES, type_of};
use jadpo_std::pages::{Asks, PageField, PageFile, PageSegment};
use jadpo_value::crypto::{self, KeyRing};

use super::downloads::derived_key;
use super::identity::verifier;
use super::pages::{CSRF, called_with_kept, form};
use super::signed::{base64url, unbase64url};
use super::uploads::{Pieces, Sent, Slot, Source, claimed_type, plain_name, received, token_slot};
use super::{
    App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, Request, Response, UNAVAILABLE,
    runtime_failure,
};
use crate::capability::PartFile;
use crate::ctx::Ctx;
use crate::executor::Executor;
use crate::program::race::{First, race};
use crate::{Host, LocalFuture};

/// What tells a browser's own files from another's, for as long as it is
/// open. No script can read it, and it says nothing of anybody.
const COOKIE: &str = "__Host-jadpo_files";

/// What the key that seals what a page holds of a file is derived for.
const CONTEXT: &str = "jadpo 2026-12-29 page file v1";

/// How long a file is taken to be there still: a little less than the day
/// an upload nothing holds is kept.
const KEPT_MS: i64 = 23 * 60 * 60 * 1000;

/// The most parts one form may have, and the most a part's own headers may
/// come to: more than any page Jadpo draws sends.
const PARTS: usize = 1_000;
const HEADERS: usize = 8 * 1024;

/// How much of a file that isn't taken is read and thrown away, so whoever
/// sent it is told beside the question and keeps their other answers.
const SKIPPED: u64 = 50_000_000;

/// The most bytes of files held in memory at once, on their way to stores
/// that take a file only whole.
///
/// An isolate has 128 MB for everything, and a file takes up to three times
/// its size there while it grows and is handed on.
#[cfg(target_arch = "wasm32")]
const HELD_AT_ONCE: u64 = 20_000_000;
#[cfg(not(target_arch = "wasm32"))]
const HELD_AT_ONCE: u64 = 200_000_000;

/// How many files may be arriving at once from one person, or one address
/// when nobody is signed in.
const AT_ONCE: usize = 8;

/// The slowest a file may come: this much of it in each stretch this long,
/// which a poor phone connection still sends. Only waiting for it counts.
const FLOOR: u64 = 300_000;
const STRETCH_MS: u64 = 30_000;
/// The longest a whole file is waited for.
const FILE_MS: u64 = 60 * 60 * 1000;
/// The longest all the rest of a form is waited for, as any form is.
const FORM_MS: u64 = 30_000;
/// The longest a file held in memory is, and how much longer once it is
/// large: the room it has is everybody's.
const HELD_MS: u64 = 20 * 60 * 1000;
const LARGE: usize = 10_000_000;
const LARGE_MS: u64 = 5 * 60 * 1000;
/// The longest the rest of a file is that there was no place for.
const SKIP_MS: u64 = 60_000;

/// What `asked` says of the file it asks for, when it asks for one.
pub(super) fn file(asked: &PageField) -> Option<&PageFile> {
    match &asked.asks {
        Asks::File(file) => Some(file),
        _ => None,
    }
}

/// A file that waits, as the page that asked for it holds it.
#[derive(Clone, Debug)]
pub(super) struct Held {
    /// The question it answers.
    pub asked: String,
    /// The slot's token, which goes to the route and never to the page.
    pub token: String,
    /// What the page holds in its place.
    pub sealed: String,
    /// What it was called, when it had a name.
    pub name: String,
}

/// Why a file wasn't taken, said beside the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unkept {
    TooLarge,
    WrongType,
    /// There is no room for it now.
    Later,
}

/// What a form was sent with.
#[derive(Default)]
pub(super) struct Posted {
    pub fields: Vec<(String, String)>,
    pub held: Vec<Held>,
    pub unkept: Vec<(String, Unkept)>,
    /// What the browser is to keep.
    pub headers: Vec<(String, String)>,
}

/// Where a form is sent from.
pub(super) struct From<'a> {
    pub address: &'a [PageSegment],
    /// Every question whose answer it may hold.
    pub every: Vec<&'a PageField>,
    /// Those whose answers it does hold, once all its fields are known. Two
    /// buttons may each ask for something by the same name.
    #[allow(clippy::type_complexity)]
    pub own: &'a dyn Fn(&[(String, String)]) -> Vec<&'a PageField>,
    /// Those being asked, by the hidden fields that come before them.
    #[allow(clippy::type_complexity)]
    pub now: &'a dyn Fn(&[(String, String)]) -> Vec<&'a PageField>,
}

/// The boundary between the parts of `content_type`, when it is a form in
/// parts.
fn boundary(content_type: &str) -> Option<&str> {
    let (kind, rest) = content_type.split_once(';')?;
    if !kind.trim().eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    rest.split(';')
        .filter_map(|part| part.trim().split_once('='))
        .find(|(name, _)| name.eq_ignore_ascii_case("boundary"))
        .map(|(_, value)| value.trim_matches('"'))
        .filter(|edge| !edge.is_empty() && edge.len() <= 70)
}

/// Whether `request`'s body is a form in parts, which a page takes a piece
/// at a time.
pub(super) fn in_parts(request: &Request) -> bool {
    request.header("content-type").and_then(boundary).is_some()
}

/// Whether a `POST` of `content_type` to `path` is a form in parts for a
/// page that asks for a file: what a host asks before it reads a body.
pub fn taken(app: &App<'_>, method: &str, path: &str, content_type: Option<&str>) -> bool {
    use super::Found;
    if method != "POST" || content_type.and_then(boundary).is_none() {
        return false;
    }
    match app.routes.find(method, path) {
        Found::Page(at) => app.table.pages.get(at as usize).is_some_and(|page| {
            page.buttons()
                .flat_map(|button| &button.fields)
                .any(|asked| file(asked).is_some())
        }),
        Found::Form(at) => app.table.forms.get(at as usize).is_some_and(|form| {
            form.steps
                .iter()
                .flat_map(|step| &step.fields)
                .any(|asked| file(asked).is_some())
        }),
        _ => false,
    }
}

/// The browser's own cookie, when it has one the runtime made.
fn browser(request: &Request) -> Option<&str> {
    super::magic_links::cookie_value(request, COOKIE)
        .filter(|id| id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn ring(host: &dyn Host, store: &str) -> Option<KeyRing> {
    KeyRing::from_key_text(&base64url(&derived_key(host, store, true, CONTEXT)?), None)
}

/// What a sealed file is bound to: the field it is for and the browser that
/// sent it.
fn bound(file: &PageFile, browser: &str) -> String {
    format!("{} {}", file.field, verifier(browser))
}

fn seal(ctx: &mut Ctx<'_>, of: (&str, &PageFile), browser: &str, said: Said<'_>) -> Option<Held> {
    let (asked, file) = of;
    let ring = ring(ctx.host(), &file.store)?;
    let until = ctx.env().clock.now().saturating_add(KEPT_MS);
    let inside = serde_json::json!({ "t": said.token, "n": said.name, "e": until }).to_string();
    let sealed = crypto::encrypt(
        inside.as_bytes(),
        &ring,
        &bound(file, browser),
        &mut |bytes: &mut [u8]| ctx.secret_random_bytes(bytes),
    )
    .ok()?;
    Some(Held {
        asked: asked.to_string(),
        token: said.token.to_string(),
        sealed: base64url(&sealed),
        name: said.name.to_string(),
    })
}

/// What is known of a file once it is kept.
#[derive(Clone, Copy)]
struct Said<'a> {
    token: &'a str,
    name: &'a str,
}

/// The file `sealed` is, when this browser sent it for this question and it
/// is there still.
fn open(
    ctx: &Ctx<'_>,
    (asked, file): (&str, &PageFile),
    browser: &str,
    sealed: &str,
) -> Option<Held> {
    let inside = crypto::decrypt(
        &unbase64url(sealed)?,
        &ring(ctx.host(), &file.store)?,
        &bound(file, browser),
    )
    .ok()?;
    let inside: serde_json::Value = serde_json::from_slice(&inside).ok()?;
    if inside.get("e")?.as_i64()? < ctx.env().clock.now() {
        return None;
    }
    let text = |name: &str| Some(inside.get(name)?.as_str()?.to_string());
    Some(Held {
        asked: asked.to_string(),
        token: text("t")?,
        sealed: sealed.to_string(),
        name: text("n")?,
    })
}

/// What `request` sent the page `from`, its files kept as they came: read
/// only once whoever sent it has been counted, and is known to have sent it
/// from here.
pub(super) async fn posted(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    from: From<'_>,
) -> Result<Posted, Box<Response>> {
    let mut out = Posted::default();
    let mut own = browser(request).map(str::to_string);
    let edge = request.header("content-type").and_then(boundary);
    match edge {
        Some(edge) => {
            let room = from
                .every
                .iter()
                .filter_map(|asked| file(asked))
                .fold(BODY_LIMIT as u64, |sum, file| {
                    sum.saturating_add(file.max_size)
                });
            let mut parts = Parts::new(request, edge, room.saturating_add(SKIPPED));
            parts.host = Some(ctx.host());
            if let Some(stopped) = read(
                (app, executor, ctx),
                (request, request_id),
                &from,
                &mut parts,
                (&mut out, &mut own),
            )
            .await?
            {
                return Err(Box::new(runtime_failure(stopped, request_id, None)));
            }
        }
        None => out.fields = form(request),
    }
    // What waits from before is what this browser sent and nothing else is.
    let asked = (from.own)(&out.fields);
    for asked in &asked {
        let Some(file) = file(asked) else { continue };
        if !out.held.iter().any(|held| held.asked == asked.name) {
            let sealed = out.fields.iter().find(|(name, _)| *name == asked.name);
            let held = sealed
                .zip(own.as_deref())
                .and_then(|((_, sealed), own)| open(ctx, (&asked.name, file), own, sealed));
            out.held.extend(held);
        }
        out.fields.retain(|(name, _)| *name != asked.name);
    }
    // A report of a fault says what was answered, and nothing of a file.
    if edge.is_some() {
        super::reports::posted(ctx, &out.fields);
    }
    for asked in &asked {
        if let Some(held) = out.held.iter().find(|held| held.asked == asked.name) {
            out.fields.push((asked.name.clone(), held.token.clone()));
        }
    }
    Ok(out)
}

type Stopped = (u16, &'static str, &'static str);

/// Each part of a form in turn. A refusal of the slot's route is that
/// route's own; anything else that ends the reading is given back.
async fn read(
    (app, executor, ctx): (&App<'_>, &dyn Executor, &mut Ctx<'_>),
    (request, request_id): (&Request, &str),
    from: &From<'_>,
    parts: &mut Parts<'_>,
    (out, own): (&mut Posted, &mut Option<String>),
) -> Result<Option<Stopped>, Box<Response>> {
    let mut room = BODY_LIMIT;
    let mut sent: Vec<String> = Vec::new();
    for count in 0.. {
        let head = match parts.next_part().await {
            Ok(Some(head)) => head,
            Ok(None) => return Ok(None),
            Err(stopped) => return Ok(Some(stopped)),
        };
        room = match room.checked_sub(head.name.len()) {
            Some(left) if count < PARTS => left,
            _ => return Ok(Some(REQUEST_TOO_LARGE)),
        };
        let Some(called) = &head.file else {
            let mut value = Vec::new();
            loop {
                match parts.piece().await {
                    Ok(Some(piece)) if piece.len() <= room => {
                        room -= piece.len();
                        value.extend_from_slice(&piece);
                    }
                    Ok(Some(_)) => return Ok(Some(REQUEST_TOO_LARGE)),
                    Ok(None) => break,
                    Err(stopped) => return Ok(Some(stopped)),
                }
            }
            let Ok(value) = String::from_utf8(value) else {
                return Ok(Some(INVALID_REQUEST));
            };
            out.fields.push((head.name, value));
            continue;
        };
        // A browser sends one with no name when none was chosen.
        if called.is_empty() {
            match parts.piece().await {
                Ok(None) => continue,
                Ok(Some(_)) => return Ok(Some(INVALID_REQUEST)),
                Err(stopped) => return Ok(Some(stopped)),
            }
        }
        let asked = (from.now)(&out.fields)
            .into_iter()
            .find(|asked| asked.name == head.name && !sent.contains(&head.name));
        let Some((asked, file)) = asked.and_then(|asked| Some((asked, file(asked)?))) else {
            return Ok(Some(INVALID_REQUEST));
        };
        sent.push(head.name.clone());
        let given = slot(
            (app, executor, &mut *ctx),
            (request, request_id),
            from,
            file,
            &out.fields,
        )
        .await?;
        out.headers.extend(given.headers);
        let name = plain_name(called).unwrap_or_default();
        let kept = Sent {
            part: None,
            limit: file.max_size.min(given.slot.max_size),
            declared: None,
            name: Some(name.clone()).filter(|name| !name.is_empty()),
            claimed: claimed_type(head.kind.as_deref()),
        };
        parts.pace = Pace::file();
        // Counted until the last of it has come, taken or not.
        let mut arriving = Arriving::from(&sender(ctx));
        let taken = match &mut arriving {
            Some(arriving) => keep(ctx, file, &given.slot, kept, (parts, arriving)).await,
            None => Err(LATER),
        };
        if let Some(arriving) = &mut arriving {
            arriving.release();
        }
        match taken {
            Ok(()) => {
                let browser = match own {
                    Some(own) => own.clone(),
                    None => {
                        let mut bytes = [0u8; 32];
                        if !ctx.secret_random_bytes(&mut bytes) {
                            return Ok(Some(UNAVAILABLE));
                        }
                        let made: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                        out.headers.push((
                            "set-cookie".to_string(),
                            format!("{COOKIE}={made}; Path=/; HttpOnly; Secure; SameSite=Lax"),
                        ));
                        own.insert(made).clone()
                    }
                };
                let said = Said {
                    token: &given.token,
                    name: &name,
                };
                let Some(held) = seal(ctx, (&asked.name, file), &browser, said) else {
                    return Ok(Some(UNAVAILABLE));
                };
                out.held.push(held);
            }
            Err((_, code, _)) => {
                let why = match code {
                    "file_too_large" => Unkept::TooLarge,
                    "file_type_refused" => Unkept::WrongType,
                    "invalid_request" => {
                        return Ok(Some(parts.stopped.unwrap_or(INVALID_REQUEST)));
                    }
                    _ => Unkept::Later,
                };
                out.unkept.push((asked.name.clone(), why));
                // The rest of it, so what was answered after it is kept.
                parts.pace = match &arriving {
                    Some(_) => Pace::file(),
                    None => Pace::within(SKIP_MS),
                };
                loop {
                    match parts.piece().await {
                        Ok(Some(_)) => {}
                        Ok(None) => break,
                        Err(stopped) => return Ok(Some(stopped)),
                    }
                }
            }
        }
    }
    Ok(None)
}

/// A slot the route gave.
struct Given {
    slot: Slot,
    token: String,
    headers: Vec<(String, String)>,
}

/// A slot for `file`, from its own route, called as whoever sent the form:
/// its sign-in, its policy and its limits are what they are for anybody.
async fn slot(
    (app, executor, ctx): (&App<'_>, &dyn Executor, &mut Ctx<'_>),
    (request, request_id): (&Request, &str),
    from: &From<'_>,
    file: &PageFile,
    fields: &[(String, String)],
) -> Result<Given, Box<Response>> {
    // A route may want a key of every call of it; each file is a new one.
    let Some(key) = ctx.new_id().map(|id| crate::uuid_text(&id)) else {
        return Err(Box::new(runtime_failure(UNAVAILABLE, request_id, None)));
    };
    let csrf = fields.iter().find(|(name, _)| name == CSRF);
    let calling = super::pages::Calling {
        address: from.address,
        number: file.route,
        row: &[],
        body: None,
        key: Some(&key),
        csrf: csrf.map(|(_, token)| token.as_str()),
        late: false,
    };
    let (answered, mut headers) =
        called_with_kept(app, executor, ctx, request, request_id, &calling).await?;
    if answered.status >= 400 {
        return Err(Box::new(answered));
    }
    // A route that says nothing of how many is held to a few, for each
    // person signed in, or each address when nobody is.
    let route = app.table.routes.get(file.route as usize);
    if route.is_some_and(|route| route.rate_limit.is_none()) {
        let who = format!("files {}", sender(ctx));
        let limit = jadpo_std::http::PAGE_FILE_RATE;
        if let Some(limited) = super::counted(ctx, &who, limit, request_id).await {
            return Err(Box::new(limited));
        }
    }
    headers.extend(
        answered
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            .cloned(),
    );
    let token = serde_json::from_slice::<serde_json::Value>(&answered.body)
        .ok()
        .and_then(|given| Some(given.get("token")?.as_str()?.to_string()));
    token
        .and_then(|token| {
            let slot = token_slot(ctx.host(), &file.store, &token)?;
            let meant = slot.field == file.field && slot.part_size.is_none();
            meant.then_some(Given {
                slot,
                token,
                headers,
            })
        })
        .ok_or_else(|| Box::new(runtime_failure(UNAVAILABLE, request_id, None)))
}

/// Whose file is arriving, as the default limits count them.
fn sender(ctx: &Ctx<'_>) -> String {
    match ctx.caller() {
        Some(caller) => caller.key.to_string(),
        None => format!("address {}", super::client_address(ctx)),
    }
}

/// The files arriving now, and how much of them is held in memory.
struct Now {
    all: u64,
    /// By who sends them: how many, and how much.
    by: BTreeMap<String, (usize, u64)>,
}

static NOW: Mutex<Now> = Mutex::new(Now {
    all: 0,
    by: BTreeMap::new(),
});

fn arriving() -> MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One of them, for as long as it is arriving.
struct Arriving {
    who: String,
    held: u64,
}

impl Arriving {
    /// One more file from `who`, unless there are too many.
    fn from(who: &str) -> Option<Arriving> {
        let mut now = arriving();
        let (files, _) = now.by.entry(who.to_string()).or_default();
        if *files >= AT_ONCE {
            return None;
        }
        *files += 1;
        Some(Arriving {
            who: who.to_string(),
            held: 0,
        })
    }

    /// Holds `bytes` more of it; whether there is room. Several from one
    /// sender have half of it between them, so nobody has it all for long.
    fn more(&mut self, bytes: u64) -> bool {
        let mut now = arriving();
        let all = now.all.saturating_add(bytes);
        let Some((files, own)) = now.by.get_mut(&self.who) else {
            return false;
        };
        let held = own.saturating_add(bytes);
        if all > HELD_AT_ONCE || (*files > 1 && held > HELD_AT_ONCE / 2) {
            return false;
        }
        *own = held;
        now.all = all;
        self.held += bytes;
        true
    }

    /// Gives back the room it has, though it is still arriving.
    fn release(&mut self) {
        let mut now = arriving();
        now.all = now.all.saturating_sub(self.held);
        if let Some((_, own)) = now.by.get_mut(&self.who) {
            *own = own.saturating_sub(self.held);
        }
        self.held = 0;
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        self.release();
        let mut now = arriving();
        if let Some((files, _)) = now.by.get_mut(&self.who) {
            *files = files.saturating_sub(1);
            if *files == 0 {
                now.by.remove(&self.who);
            }
        }
    }
}

/// How long what is being read is waited for, so nobody holds a connection,
/// or the room files have, by sending next to nothing.
#[derive(Clone, Copy)]
enum Pace {
    /// By the time all of the form but its files has.
    Form,
    /// Until this many milliseconds more have been spent waiting.
    Within(u64),
    /// For as long as enough comes: the time left in all, then what has been
    /// waited and what has come in this stretch.
    File { left: u64, waited: u64, came: u64 },
}

impl Pace {
    fn within(millis: u64) -> Pace {
        Pace::Within(millis)
    }

    fn file() -> Pace {
        Pace::File {
            left: FILE_MS,
            waited: 0,
            came: 0,
        }
    }

    /// Allows it no more than `millis` from here.
    fn most(&mut self, millis: u64) {
        if let Pace::Within(left) | Pace::File { left, .. } = self {
            *left = millis.min(*left);
        }
    }

    /// How long the next piece may take.
    fn left(&self) -> u64 {
        match self {
            Pace::Form => FORM_MS,
            Pace::Within(left) => *left,
            Pace::File { left, waited, .. } => STRETCH_MS.saturating_sub(*waited).min(*left),
        }
    }

    /// Counts a piece of `size` that took `millis`; whether there is time
    /// for another.
    fn keeps(&mut self, millis: u64, size: u64) -> bool {
        match self {
            Pace::Form => true,
            Pace::Within(left) => {
                *left = left.saturating_sub(millis);
                *left > 0
            }
            Pace::File { left, waited, came } => {
                *left = left.saturating_sub(millis);
                *waited += millis;
                *came += size;
                if *came >= FLOOR {
                    (*waited, *came) = (0, 0);
                }
                *left > 0 && *waited < STRETCH_MS
            }
        }
    }
}

const LATER: Stopped = (
    503,
    "unavailable",
    "There is no room to take this file now.",
);
const TOO_LARGE: Stopped = (413, "file_too_large", "This file is too large.");
const WRONG_TYPE: Stopped = (
    415,
    "file_type_refused",
    "This file isn't a type this takes.",
);
const TOO_SLOW: Stopped = (
    400,
    "invalid_request",
    "This took too long to arrive. Try again.",
);
const CUT_SHORT: Stopped = (400, "invalid_request", "The form ended part-way.");

/// Puts the file `parts` is at in `slot`: a piece at a time where the store
/// takes one, and whole, once it is known to be right, where it doesn't.
async fn keep(
    ctx: &Ctx<'_>,
    file: &PageFile,
    slot: &Slot,
    sent: Sent,
    (parts, arriving): (&mut Parts<'_>, &mut Arriving),
) -> Result<(), Stopped> {
    let driver = ctx.host().capability(&file.store);
    let Some(direct) = driver.and_then(|driver| driver.direct(&file.store)) else {
        return received(ctx, parts, &file.store, slot, sent).await;
    };
    parts.pace.most(HELD_MS);
    let mut whole: Vec<u8> = Vec::new();
    let mut known = false;
    loop {
        let piece = match parts.next().await {
            Some(Ok(piece)) => piece,
            Some(Err(())) => return Err(CUT_SHORT),
            None => break,
        };
        if (whole.len() + piece.len()) as u64 > sent.limit {
            return Err(TOO_LARGE);
        }
        if !arriving.more(piece.len() as u64) {
            return Err(LATER);
        }
        let small = whole.len() <= LARGE;
        whole.extend_from_slice(&piece);
        if small && whole.len() > LARGE {
            parts.pace.most(LARGE_MS);
        }
        if !known && whole.len() >= HEAD_BYTES {
            known = typed(&whole, &sent, slot);
            if !known {
                return Err(WRONG_TYPE);
            }
        }
    }
    if !known && !typed(&whole, &sent, slot) {
        return Err(WRONG_TYPE);
    }
    let said = PartFile {
        name: sent.name.as_deref(),
        claimed: sent.claimed,
    };
    direct.keep(&slot.key, said, whole).await.map_err(|_| LATER)
}

fn typed(bytes: &[u8], sent: &Sent, slot: &Slot) -> bool {
    let head = bytes.get(..HEAD_BYTES.min(bytes.len())).unwrap_or_default();
    type_of(head, sent.claimed, &slot.types).is_some()
}

/// What a part says of itself.
#[derive(Debug, PartialEq, Eq)]
struct Head {
    name: String,
    /// What the file is called, when it is one: empty when none was chosen.
    file: Option<String>,
    kind: Option<String>,
}

impl Head {
    /// A part's headers, as a browser writes them (HTML, "Multipart form
    /// data"): a quote and a line's end in a name are percent-encoded, and
    /// nothing else is escaped.
    fn of(text: &str) -> Option<Head> {
        let mut head = Head {
            name: String::new(),
            file: None,
            kind: None,
        };
        let mut named = false;
        for line in text.split("\r\n") {
            let (header, value) = line.split_once(':')?;
            if header.eq_ignore_ascii_case("content-type") {
                head.kind = Some(value.trim().to_string());
            }
            if !header.eq_ignore_ascii_case("content-disposition") {
                continue;
            }
            let mut rest = value.trim().strip_prefix("form-data")?;
            while !rest.is_empty() {
                let (param, after) = rest.trim_start_matches([';', ' ']).split_once("=\"")?;
                let (said, after) = after.split_once('"')?;
                rest = after;
                let said = said
                    .replace("%22", "\"")
                    .replace("%0D", "\r")
                    .replace("%0A", "\n");
                match param {
                    "name" if !named => {
                        named = true;
                        head.name = said;
                    }
                    "filename" if head.file.is_none() => head.file = Some(said),
                    _ => return None,
                }
            }
        }
        named.then_some(head)
    }
}

/// The parts of a form, read as they come and never held whole.
struct Parts<'r> {
    pieces: Pieces<'r>,
    /// Whose clock it is waited for by.
    host: Option<&'r dyn Host>,
    /// How long all but its files has been waited for.
    form: Pace,
    /// How long what is being read now may take, when that is a file.
    pace: Pace,
    /// What has come, and how much of it is given already.
    held: Vec<u8>,
    given: usize,
    /// What each part ends with: a line's end and the boundary.
    edge: Vec<u8>,
    left: u64,
    /// Why it can't go on.
    stopped: Option<Stopped>,
}

impl<'r> Parts<'r> {
    fn new(request: &'r Request, edge: &str, most: u64) -> Parts<'r> {
        let declared = request
            .header("content-length")
            .and_then(|length| length.parse::<u64>().ok());
        Parts {
            pieces: Pieces::of(request),
            host: None,
            form: Pace::within(FORM_MS),
            pace: Pace::Form,
            // As if a part had ended just before the first.
            held: b"\r\n".to_vec(),
            given: 0,
            edge: format!("\r\n--{edge}").into_bytes(),
            left: most,
            stopped: declared
                .is_some_and(|length| length > most)
                .then_some(REQUEST_TOO_LARGE),
        }
    }

    fn stop(&mut self, why: Stopped) -> Stopped {
        *self.stopped.get_or_insert(why)
    }

    /// Reads one more piece: there is always more until the last boundary.
    async fn more(&mut self) -> Result<(), Stopped> {
        if let Some(stopped) = self.stopped {
            return Err(stopped);
        }
        let pace = match self.pace {
            Pace::Form => &mut self.form,
            _ => &mut self.pace,
        };
        let clock = || self.host.and_then(|host| host.monotonic_ms());
        let began = clock();
        let came = match self.host {
            Some(host) => race(self.pieces.next(), host.sleep(pace.left())).await,
            None => First::Left(self.pieces.next().await),
        };
        let First::Left(came) = came else {
            return Err(self.stop(TOO_SLOW));
        };
        let waited = clock()
            .zip(began)
            .map_or(0, |(now, then)| now.saturating_sub(then));
        let size = came
            .as_ref()
            .and_then(|came| came.as_ref().ok())
            .map_or(0, Vec::len);
        if !pace.keeps(waited, size as u64) {
            return Err(self.stop(TOO_SLOW));
        }
        match came {
            Some(Ok(piece)) => {
                let Some(left) = self.left.checked_sub(piece.len() as u64) else {
                    return Err(self.stop(REQUEST_TOO_LARGE));
                };
                self.left = left;
                self.held.drain(..std::mem::take(&mut self.given));
                self.held.extend_from_slice(&piece);
                Ok(())
            }
            _ => Err(self.stop(INVALID_REQUEST)),
        }
    }

    /// What has come and isn't given yet.
    fn rest(&self) -> &[u8] {
        self.held.get(self.given..).unwrap_or_default()
    }

    /// The first `count` bytes of that, which there are.
    fn take(&mut self, count: usize) -> Vec<u8> {
        let rest = self.rest();
        let taken = rest
            .get(..count.min(rest.len()))
            .unwrap_or_default()
            .to_vec();
        self.given += taken.len();
        taken
    }

    /// The next part, once the last has been read to its end; none after
    /// the last.
    async fn next_part(&mut self) -> Result<Option<Head>, Stopped> {
        let edge = self.edge.len();
        self.pace = Pace::Form;
        while self.rest().len() < edge + 2 {
            self.more().await?;
        }
        let ended = self.take(edge) == self.edge;
        match self.take(2).as_slice() {
            b"--" if ended => return Ok(None),
            b"\r\n" if ended => {}
            _ => return Err(self.stop(INVALID_REQUEST)),
        }
        loop {
            let end = self.rest().windows(4).position(|four| four == b"\r\n\r\n");
            match end {
                Some(end) if end <= HEADERS => {
                    let mut head = self.take(end + 4);
                    head.truncate(end);
                    let head = String::from_utf8(head)
                        .ok()
                        .and_then(|text| Head::of(&text));
                    return head.map(Some).ok_or_else(|| self.stop(INVALID_REQUEST));
                }
                None if self.rest().len() <= HEADERS => self.more().await?,
                _ => return Err(self.stop(REQUEST_TOO_LARGE)),
            }
        }
    }

    /// Where in what is held a boundary is, or may have begun.
    fn edge_at(&self) -> usize {
        let mut from = 0;
        let held = self.rest();
        while let Some(rest) = held.get(from..) {
            let Some(at) = rest.iter().position(|byte| *byte == b'\r') else {
                break;
            };
            let found = rest.get(at..).unwrap_or_default();
            if found.starts_with(&self.edge) || self.edge.starts_with(found) {
                return from + at;
            }
            from += at + 1;
        }
        held.len()
    }

    /// The next of the part's bytes; none at its end.
    async fn piece(&mut self) -> Result<Option<Vec<u8>>, Stopped> {
        loop {
            match self.edge_at() {
                0 if self.rest().starts_with(&self.edge) => return Ok(None),
                0 => self.more().await?,
                at => return Ok(Some(self.take(at))),
            }
        }
    }
}

impl Source for Parts<'_> {
    fn next(&mut self) -> LocalFuture<'_, Option<Result<Vec<u8>, ()>>> {
        Box::pin(async move { self.piece().await.map_err(|_| ()).transpose() })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::http::{BodySource, BodyStream};

    /// A body in pieces of `size`.
    struct Cut(RefCell<Vec<Vec<u8>>>);

    impl BodySource for Cut {
        fn next(&self) -> LocalFuture<'_, Option<Result<Vec<u8>, ()>>> {
            let piece = self.0.borrow_mut().pop();
            Box::pin(async move { piece.map(Ok) })
        }
    }

    fn cut(body: &[u8], size: usize) -> Request {
        let mut pieces: Vec<Vec<u8>> = body.chunks(size).map(<[u8]>::to_vec).collect();
        pieces.reverse();
        Request {
            stream: Some(BodyStream::new(Rc::new(Cut(RefCell::new(pieces))))),
            ..Request::default()
        }
    }

    type All = Vec<(Head, Vec<u8>)>;

    fn all(body: &[u8], size: usize, most: u64) -> Result<All, Stopped> {
        let request = cut(body, size);
        let mut parts = Parts::new(&request, "edge", most);
        crate::executor::block_on(async {
            let mut out = Vec::new();
            while let Some(head) = parts.next_part().await? {
                let mut whole = Vec::new();
                while let Some(piece) = parts.piece().await? {
                    whole.extend_from_slice(&piece);
                }
                out.push((head, whole));
            }
            Ok(out)
        })
        .expect("nothing waits")
    }

    /// However it is cut up, a file is the bytes it was, what looks like the
    /// start of a boundary in it included.
    #[test]
    fn a_form_in_parts_is_read_whatever_its_pieces() {
        let bytes = b"\r\n--edg\r\r\n-\r\n--Edge\x00\xff\r\n";
        let mut body = b"--edge\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\none\r\n--edge\r\nContent-Disposition: form-data; name=\"b\"; filename=\"x; name=%22y%22.pdf\"\r\nContent-Type: application/pdf\r\n\r\n".to_vec();
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n--edge--\r\n");
        for size in 1..=body.len() {
            let found = all(&body, size, 10_000).expect("it is read");
            assert_eq!(found.len(), 2, "{size}");
            assert_eq!(
                (found[0].0.name.as_str(), &found[0].1[..]),
                ("a", &b"one"[..])
            );
            assert_eq!(found[1].0.file.as_deref(), Some("x; name=\"y\".pdf"));
            assert_eq!(found[1].0.kind.as_deref(), Some("application/pdf"));
            assert_eq!(found[1].1, bytes, "{size}");
        }
    }

    #[test]
    fn a_form_that_is_cut_short_or_too_long_is_refused() {
        let whole = "--edge\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\none\r\n--edge--";
        assert!(all(whole.as_bytes(), 7, 1_000).is_ok());
        for end in 0..whole.len() {
            let got = all(&whole.as_bytes()[..end], 7, 1_000);
            assert_eq!(got, Err(INVALID_REQUEST), "{end}");
        }
        assert_eq!(all(whole.as_bytes(), 7, 20), Err(REQUEST_TOO_LARGE));
        let long = format!("--edge\r\nX: {}", "x".repeat(HEADERS + 10));
        assert_eq!(all(long.as_bytes(), 100, 100_000), Err(REQUEST_TOO_LARGE));
    }

    #[test]
    fn a_part_says_its_name_once() {
        let head = |text: &str| Head::of(text);
        assert!(head("Content-Disposition: form-data; name=\"a\"; name=\"b\"").is_none());
        assert!(head("Content-Disposition: attachment; name=\"a\"").is_none());
        assert!(head("Content-Disposition: form-data; filename=\"a\"").is_none());
        assert!(head("Content-Type: text/plain").is_none());
    }

    #[test]
    fn only_so_much_is_held_at_once() {
        let from = |who: &str| Arriving::from(who).expect("a file more");
        // Alone, a file may take all the room there is, and its sender's
        // next has none of it.
        let mut alone = from("a");
        assert!(alone.more(HELD_AT_ONCE - 2));
        let mut next = from("a");
        assert!(!next.more(1) && !alone.more(1));
        // Anybody else's has what is left.
        let mut other = from("b");
        assert!(other.more(1) && !other.more(2));
        drop(alone);
        assert!(other.more(2) && next.more(1));
        // One that isn't taken gives its room back, and is still counted.
        other.release();
        assert_eq!(arriving().all, 1);
        assert_eq!(arriving().by.len(), 2);
        // Several from one sender take half between them.
        let mut last = from("a");
        assert!(!last.more(HELD_AT_ONCE / 2));
        assert!(last.more(HELD_AT_ONCE / 2 - 1));
        drop((next, last, other));
        assert_eq!(arriving().all, 0);

        let many: Vec<_> = (0..AT_ONCE).map(|_| from("c")).collect();
        assert!(Arriving::from("c").is_none());
        assert!(Arriving::from("d").is_some());
        drop(many);
        assert!(arriving().by.is_empty());
    }

    /// A sender whose every piece is `size` long and takes a second.
    struct Slow {
        now: Rc<Cell<u64>>,
        first: Cell<bool>,
        size: usize,
        starts: &'static str,
    }

    impl BodySource for Slow {
        fn next(&self) -> LocalFuture<'_, Option<Result<Vec<u8>, ()>>> {
            self.now.set(self.now.get() + 1_000);
            let piece = match self.first.replace(false) {
                true => self.starts.as_bytes().to_vec(),
                false => vec![b'x'; self.size],
            };
            Box::pin(std::future::ready(Some(Ok(piece))))
        }
    }

    struct Clock(Rc<Cell<u64>>);

    impl Host for Clock {
        fn database(&self, _store: &str) -> Option<&dyn crate::Database> {
            None
        }

        fn random(&self, _bytes: &mut [u8]) -> bool {
            false
        }

        fn monotonic_ms(&self) -> Option<u64> {
            Some(self.0.get())
        }
    }

    /// How many seconds a part is read for before it is given up, when a
    /// second brings `size` bytes of it.
    fn waited(size: usize, pace: Pace) -> u64 {
        let now = Rc::new(Cell::new(0));
        let host = Clock(now.clone());
        let request = Request {
            stream: Some(BodyStream::new(Rc::new(Slow {
                now: now.clone(),
                first: Cell::new(true),
                size,
                starts: "--edge\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n",
            }))),
            ..Request::default()
        };
        let mut parts = Parts::new(&request, "edge", u64::MAX);
        parts.host = Some(&host);
        let ended = crate::executor::block_on(async {
            parts.next_part().await?;
            parts.pace = pace;
            while parts.piece().await?.is_some() {}
            Ok::<_, Stopped>(())
        });
        assert_eq!(ended.expect("nothing waits"), Err(TOO_SLOW));
        now.get() / 1_000
    }

    #[test]
    fn a_slow_sender_is_not_waited_for() {
        // An answer has a form's 30 seconds, however much of it comes.
        assert_eq!(waited(1, Pace::Form), 30);
        assert_eq!(waited(50_000, Pace::Form), 30);
        // A file has them only while too little comes, and an hour if not.
        assert_eq!(waited(1, Pace::file()), 31);
        assert_eq!(waited(15_000, Pace::file()), 3_601);
        let mut held = Pace::file();
        held.most(HELD_MS);
        assert_eq!(waited(15_000, held), 1_201);
    }

    #[test]
    fn a_file_that_hardly_comes_is_given_up() {
        // A photo on a poor connection, for a quarter of an hour.
        let mut pace = Pace::file();
        assert!((0..900).all(|_| pace.keeps(1_000, 12_000)));
        // All at once and then a little at a time.
        let mut pace = Pace::file();
        assert!(pace.keeps(1_000, 99_000_000));
        assert!(pace.keeps(25_000, 1));
        assert_eq!(pace.left(), 5_000);
        assert!(!pace.keeps(5_000, 1));
        // Quick enough, for ever.
        let mut pace = Pace::file();
        let kept = (0..).take_while(|_| pace.keeps(10_000, FLOOR)).count();
        assert_eq!(kept as u64, FILE_MS / 10_000 - 1);
        // The rest of a form has one stretch for all of it, whatever comes.
        let mut pace = Pace::within(FORM_MS);
        assert!(pace.keeps(FORM_MS - 1, 1_000_000));
        assert!(!pace.keeps(1, 1_000_000));
    }
}
