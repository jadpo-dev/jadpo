//! What went wrong on a page, reported (area 22, "When a page goes wrong";
//! area 17, "A page's report"; chunk PG12).
//!
//! One request for a page calls several of the app's routes: its button's
//! or its form's, the one that loads it, and each its choices are listed
//! by. [`Trail`] keeps each call in order as it is answered, with its own
//! values, the failure or fault that ended it and the path it took. A
//! request for anything else has none, and pays one look for it.
//!
//! A request that ends in a fault or a 5xx is logged as
//! [`crate::recording::EVENT`], without the deployment asking, once for each
//! fingerprint: a hash of the page, what was done on it, the route that
//! went wrong, its code and the line it stopped at, and of no value. What
//! replays it is the call that went wrong, so that call's values, records,
//! provider answers and random bytes are the recording's. One no route
//! caused, the page itself not drawn, has none to replay.
//!
//! Every name in it is the plan's; what a browser sent only chooses among
//! them. Every text is a stand-in, and so is each number and date typed or
//! in a field of a name the app asks for one by
//! ([`crate::observability::standins`]).
//!
//! A record a call changed by its `id` with nothing having read it is only
//! remembered as the write runs. When that call is about to be reported,
//! its action has ended and been undone, and the record is read then
//! ([`recover`]): a request that goes well asks the store for nothing
//! more.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_std::http::{Codec, CodecId, RouteTable};
use jadpo_std::pages::{Asks, PageButton, PageField, PagePlan, PageStage};
use jadpo_value::Value;
use serde_json::{Map, Value as Json, json};

use super::forms::{GO, changes};
use super::{App, Request, Response};
use crate::logging::Hasher;
use crate::observability::standins::{Held, Kind, StandIns};
use crate::path_ids::PathId;
use crate::race::{First, race};
use crate::recording::{Hiding, Replayed, params};
use crate::telemetry::incoming::PageFault;
use crate::timeline::Raised;
use crate::write::Unread;
use crate::{Ctx, Fault, FaultKind, Host};

/// The most of the answer a page is drawn from that is kept until it is.
const MOST_ANSWER: usize = 64 * 1024;

/// The most records changed without being read that one request remembers.
const MOST_CHANGED: usize = 16;

/// How long reading them back may take, in milliseconds, for them all.
const RECOVER_WITHIN_MS: u64 = 250;

/// What a request for a page is drawn as, by its place in the table.
#[derive(Clone, Copy, Debug)]
pub(super) enum Drawn {
    Page(u32),
    Form(u32),
}

/// What a request for a page has done so far.
pub(crate) struct Trail {
    drawn: Drawn,
    calls: Vec<Call>,
    /// How many provider calls, random bytes and things in order were kept
    /// as the call running now began.
    begun: (usize, usize, usize),
    /// Each record a call changed by its id without anything having read
    /// it, with the call's place.
    changed: Vec<(usize, Unread)>,
    /// The first call that changed more than are remembered.
    more_changed: Option<usize>,
    /// The id of each record it made, which none of its fixtures make.
    created: Vec<Value>,
    /// What the page's route answered, for the stage it is at.
    answer: Vec<u8>,
    /// What a form with a file in it was sent with, but for its files.
    posted: Vec<(String, String)>,
    language: &'static str,
    /// What a page with a script is being sent, for a report its browser may
    /// send (chunk PG16).
    drawing: Option<Box<super::browser::Drawing>>,
    /// What was done, and the call to replay, once it is answered and there
    /// is something to say of it.
    settled: Option<Settled>,
}

/// One of the app's routes, called for a page.
struct Call {
    route: String,
    status: u16,
    code: Option<String>,
    fault: Option<Box<Fault>>,
    raised: Option<Raised>,
    path: Option<Box<PathId>>,
    params: Vec<Option<Value>>,
    input: Option<Value>,
    /// How many records were kept by its end, and which provider calls and
    /// random bytes are its own.
    records: usize,
    provider: (usize, usize),
    random: (usize, usize),
    /// Whether a transaction of its own that wrote was committed.
    committed: bool,
}

struct Settled {
    doing: Doing,
    /// The call to replay; `None` when the page itself went wrong.
    replays: Option<usize>,
    fingerprint: String,
    /// Whether it is reported without being asked for.
    failed: bool,
}

/// What was done on a page, in the plan's names.
#[derive(Default)]
struct Doing {
    did: &'static str,
    name: String,
    stage: Option<String>,
    button: Option<String>,
    step: Option<String>,
    going: Option<&'static str>,
    /// Each answer sent, by its field's place in [`fields`].
    answers: Vec<(usize, String)>,
}

impl std::fmt::Debug for Trail {
    /// Never its values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trail")
            .field("drawn", &self.drawn)
            .field("calls", &self.calls.len())
            .finish_non_exhaustive()
    }
}

impl Trail {
    /// Keeps that the record with `id` is one it made.
    pub(crate) fn created(&mut self, record: &Value) {
        if let Value::Record(record) = record
            && let Some(id) = record.get("id")
        {
            self.created.push(id.clone());
        }
    }

    /// Keeps that the call running now is about to change `record`, which
    /// nothing has read.
    pub(crate) fn changes(&mut self, record: Unread) {
        let call = self.calls.len();
        let known = |(at, held): &(usize, Unread)| *at == call && held.id == record.id;
        if self.created.contains(&record.id) || self.changed.iter().any(known) {
            return;
        }
        if self.changed.len() >= MOST_CHANGED {
            self.more_changed.get_or_insert(call);
            return;
        }
        self.changed.push((call, record));
    }
}

impl Call {
    fn failed(&self) -> bool {
        self.status >= 500 || self.fault.is_some()
    }

    /// Whether the app's own code refused it.
    fn refused(&self) -> bool {
        self.status >= 400 && self.raised.is_some()
    }
}

/// Keeps what a form with a file in it was sent with, which its request's
/// body doesn't hold.
pub(super) fn posted(ctx: &mut Ctx<'_>, fields: &[(String, String)]) {
    if let Some(trail) = ctx.trail_mut() {
        trail.posted = fields.to_vec();
    }
}

/// Starts following a request for a page. Out of line, as is all of this,
/// so answering any other request keeps no room for it.
#[cold]
#[inline(never)]
pub(super) fn start(ctx: &mut Ctx<'_>, app: &App<'_>, request: &Request, drawn: Drawn) {
    let name = match drawn {
        Drawn::Page(at) => app.table.pages.get(at as usize).map(|page| &page.name),
        Drawn::Form(at) => app.table.forms.get(at as usize).map(|form| &form.name),
    };
    let drawing = name.and_then(|name| super::browser::start(ctx, app, name, request));
    let host = ctx.host();
    // `jadpo dev` keeps every request's timeline already, and shows what
    // went wrong itself.
    if !host.keeps_timelines() && ctx.recorded_run().is_none() && !crate::recording::refused(host) {
        ctx.keep_lean_timeline();
        ctx.record_run();
    }
    ctx.set_trail(Box::new(Trail {
        drawn,
        calls: Vec::new(),
        begun: (0, 0, 0),
        changed: Vec::new(),
        more_changed: None,
        posted: Vec::new(),
        created: Vec::new(),
        answer: Vec::new(),
        language: "en",
        drawing,
        settled: None,
    }));
}

/// The id of what a page with a script is being sent, as it is told it.
pub(super) fn sent(ctx: &Ctx<'_>) -> Option<String> {
    Some(ctx.trail()?.drawing.as_ref()?.sent())
}

/// Leaves what the page was sent to be kept once it has gone.
#[cold]
#[inline(never)]
pub(super) fn keep(ctx: &mut Ctx<'_>, app: &App<'_>, request: &Request, response: &mut Response) {
    let Some(trail) = ctx.trail_mut() else { return };
    let drawn = trail.drawn;
    let Some(drawing) = trail.drawing.take() else {
        return;
    };
    drawing.settle(response);
    let segments = match drawn {
        Drawn::Page(at) => app
            .table
            .pages
            .get(at as usize)
            .map(|page| &page.segments[..]),
        Drawn::Form(_) => None,
    };
    let locales = ctx.executor().and_then(|executor| executor.plan().locales);
    let language = super::pages::tag(super::pages::locale(locales, request));
    let segments = segments.unwrap_or_default();
    super::browser::keep(ctx, app, &drawing, segments, language, (request, response));
}

fn drawn_bytes(ctx: &Ctx<'_>) -> usize {
    ctx.recorded_run()
        .map_or(0, |recording| recording.random.len())
}

/// One of the app's routes is about to be called.
#[cold]
#[inline(never)]
pub(super) fn calling(ctx: &mut Ctx<'_>) {
    let (calls, seen) = ctx
        .watch()
        .map_or((0, 0), |watch| (watch.part().calls, watch.seen_len()));
    let random = drawn_bytes(ctx);
    if let Some(trail) = ctx.trail_mut() {
        trail.begun = (calls, random, seen);
    }
}

/// Route `number` was called, and answered with `response`.
#[cold]
#[inline(never)]
pub(super) fn called(ctx: &mut Ctx<'_>, app: &App<'_>, number: u32, response: &Response) {
    let watch = ctx.watch().cloned();
    let part = watch.as_ref().map(|watch| watch.part()).unwrap_or_default();
    // One refused before its route was found took no path.
    let path = match response.route {
        Some(_) => ctx.finish_path(&[]),
        None => None,
    };
    let random = drawn_bytes(ctx);
    let people = ctx.page_people().to_vec();
    let Some(trail) = ctx.trail_mut() else {
        return;
    };
    if let Some(drawing) = &mut trail.drawing {
        drawing.called(number, response, &people);
    }
    let loads = match trail.drawn {
        Drawn::Page(page) => app
            .table
            .pages
            .get(page as usize)
            .is_some_and(|page| page.load == Some(number)),
        Drawn::Form(_) => false,
    };
    if loads && response.status == 200 && response.body.len() <= MOST_ANSWER {
        trail.answer.clone_from(&response.body);
    }
    let begun = trail.begun;
    let committed = watch.is_some_and(|watch| watch.committed_since(begun.2));
    trail.calls.push(Call {
        route: app
            .table
            .routes
            .get(number as usize)
            .map(|route| route.label())
            .unwrap_or_default(),
        status: response.status,
        code: response.code.clone(),
        fault: response.fault.clone(),
        raised: part.raised,
        path,
        params: part.params,
        input: part.input,
        records: part.records,
        provider: (begun.0, part.calls),
        random: (begun.1, random),
        committed,
    });
}

/// `response` answers the request for a page: what went wrong is found
/// among its calls, and said on it, for the fault's event.
#[cold]
#[inline(never)]
pub(super) fn settle(ctx: &mut Ctx<'_>, app: &App<'_>, request: &Request, response: &mut Response) {
    let wrong = response.status >= 500 || response.fault.is_some();
    let (failing, refused, called) = {
        let Some(trail) = ctx.trail() else { return };
        (
            trail.calls.iter().position(Call::failed),
            trail.calls.iter().position(Call::refused),
            !trail.calls.is_empty(),
        )
    };
    let failed = wrong || failing.is_some();
    let kept = ctx.host().keeps_timelines();
    if !failed && refused.is_none() && !kept {
        return;
    }
    let replays = match failed {
        true => failing,
        // `jadpo dev` keeps every request: what was pressed or sent, or
        // what the page was loaded with.
        false => refused.or(called.then_some(0)),
    };
    let locales = ctx.executor().and_then(|executor| executor.plan().locales);
    let language = super::pages::tag(super::pages::locale(locales, request));
    let Some(trail) = ctx.trail() else { return };
    let doing = Doing::of(app, trail, request);
    let call = replays.and_then(|at| trail.calls.get(at));
    if let Some(call) = call.filter(|_| failed) {
        if response.fault.is_none() {
            response.fault.clone_from(&call.fault);
        }
        response.code = call.code.clone().or(response.code.take());
    } else if failed && called && response.status == 500 && response.fault.is_none() {
        // Every route answered, and what they said makes no page, though
        // the compiler said it would.
        response.fault = Some(Box::new(Fault {
            kind: FaultKind::Defect(
                "a page couldn't be drawn from what its routes answered".into(),
            ),
            frames: Vec::new(),
        }));
    }
    if response.fault.is_some() && response.code.is_none() {
        response.code = Some(super::INTERNAL_FAULT.1.to_string());
    }
    let fingerprint = fingerprint(ctx, &doing, call, response);
    let outside = response.outside.get_or_insert_with(Box::default);
    if let Some(call) = call {
        outside.path = call.path.as_deref().cloned();
    }
    if failed {
        outside.page = Some(Box::new(PageFault {
            called: call.map(|call| call.route.clone()),
            fingerprint: fingerprint.clone(),
        }));
    }
    if let (Some(watch), Some(call)) = (ctx.watch(), call) {
        watch.put_back(&call.params, call.input.as_ref(), call.raised.as_ref());
    }
    if let Some(trail) = ctx.trail_mut() {
        trail.language = language;
        trail.settled = Some(Settled {
            doing,
            replays,
            fingerprint,
            failed,
        });
    }
}

/// Whether the call `ctx`'s request is replayed by changed a record nothing
/// read, and is about to be reported: only then is anything read for it.
#[cold]
#[inline(never)]
pub(super) fn recovers(ctx: &Ctx<'_>) -> bool {
    let Some(trail) = ctx.trail() else {
        return false;
    };
    let Some(settled) = &trail.settled else {
        return false;
    };
    let Some(at) = settled.replays else {
        return false;
    };
    let changed =
        trail.more_changed == Some(at) || trail.changed.iter().any(|(call, _)| *call == at);
    if !changed {
        return false;
    }
    let host = ctx.host();
    let refused = trail.calls.get(at).is_some_and(Call::refused);
    host.keeps_timelines()
        || ((settled.failed || (refused && crate::recording::wanted(host)))
            && !host.reported().known(&settled.fingerprint))
}

/// Reads the records the call to replay changed without reading them, now
/// that its action has ended and what it wrote is undone, so each is as the
/// write found it, unless someone else has changed it since. Best effort:
/// one that can't be read is said to be missing, and the answer is the same.
#[cold]
#[inline(never)]
pub(super) async fn recover(ctx: &mut Ctx<'_>, app: &App<'_>) {
    let Some(trail) = ctx.trail() else { return };
    let Some(at) = trail.settled.as_ref().and_then(|settled| settled.replays) else {
        return;
    };
    let Some(call) = trail.calls.get(at) else {
        return;
    };
    let changed: Vec<&Unread> = trail
        .changed
        .iter()
        .filter(|(held, _)| *held == at)
        .map(|(_, record)| record)
        .collect();
    let mut missed = trail.more_changed == Some(at);
    let mut found = Vec::new();
    // What it committed stands, so no row is what it was. And a store that
    // couldn't be reached, or a request out of time, isn't asked for more.
    if call.committed || matches!(call.status, 503 | 504) {
        missed = true;
    } else {
        let here: &Ctx<'_> = ctx;
        let reads = async {
            for record in changed {
                match record.read(here, app.json).await {
                    Ok(record) => found.extend(record),
                    Err(()) => missed = true,
                }
            }
        };
        let within = here.host().sleep(RECOVER_WITHIN_MS);
        if let First::Right(()) = race(reads, within).await {
            missed = true;
        }
    }
    let more = found.len();
    if let Some(watch) = ctx.watch() {
        watch.records_before(found, missed);
    }
    if let Some(trail) = ctx.trail_mut() {
        for call in &mut trail.calls {
            call.records += more;
        }
    }
}

/// The same for the same fault whoever met it: names, a code and a line,
/// never a value or an id.
fn fingerprint(ctx: &Ctx<'_>, doing: &Doing, call: Option<&Call>, response: &Response) -> String {
    let fault = response.fault.as_deref();
    let frame = fault
        .and_then(Fault::site)
        .or_else(|| call?.raised.as_ref()?.at);
    let place = frame
        .and_then(|frame| ctx.places().site(frame))
        .map(|(file, place)| format!("{file}:{}", place.line));
    let mut hasher = blake3::Hasher::new();
    for part in [
        Some(doing.name.as_str()),
        Some(doing.did),
        doing.stage.as_deref(),
        doing.button.as_deref(),
        doing.step.as_deref(),
        doing.going,
        call.map(|call| call.route.as_str()),
        response.code.as_deref(),
        fault.map(|fault| fault.kind.classification()),
        place.as_deref(),
    ] {
        hasher.update(part.unwrap_or("-").as_bytes());
        hasher.update(b"\n");
    }
    let hash = hasher.finalize().to_hex();
    format!("fp_{}", hash.as_str().get(..16).unwrap_or_default())
}

/// Logs the report of the request for a page `ctx` answered with
/// `response`, as request `id`: of a fault or a 5xx once, and of a refusal
/// by the app's own code when the deployment records those.
#[cold]
#[inline(never)]
pub(crate) fn log(ctx: &Ctx<'_>, app: &App<'_>, host: &dyn Host, id: &str, response: &Response) {
    let Some(trail) = ctx.trail() else { return };
    let Some(settled) = &trail.settled else {
        return;
    };
    let call = settled.replays.and_then(|at| trail.calls.get(at));
    let refused = call.is_some_and(Call::refused) && crate::recording::wanted(host);
    if !(settled.failed || refused) || !host.reported().first(&settled.fingerprint) {
        return;
    }
    let Some(timeline) = ctx.timeline() else {
        return;
    };
    let started = timeline.captured.started.unwrap_or_else(|| ctx.now());
    let standins = StandIns::new(host, started);
    let hasher = Hasher::of(host);
    let hiding = Hiding::new(&app.table.personal, &hasher).standing_in(&standins);
    // Every value to hide is known before any is written, so each is hidden
    // wherever else it is.
    let asked = asked(app);
    let answers = answers(app, trail, &settled.doing, Some((&standins, &asked)));
    let captured = &timeline.captured;
    for call in &trail.calls {
        for (name, value) in crate::recording::placeholders(&call.route)
            .iter()
            .zip(&call.params)
        {
            if let Some(value) = value {
                meet_field(name, value, &asked, &standins);
            }
        }
        if let Some(input) = &call.input {
            meet(input, &asked, &standins);
        }
    }
    for (_, record) in &captured.records {
        meet(record, &asked, &standins);
    }
    for (_, answer) in &captured.calls {
        if let Ok(answer) = answer {
            meet(answer, &asked, &standins);
        }
    }
    let page = page(app, trail, settled, answers, Some(&hiding));
    let (records, provider, random, input) = match call {
        Some(call) => (
            captured.records.get(..call.records).unwrap_or_default(),
            captured
                .calls
                .get(call.provider.0..call.provider.1)
                .unwrap_or_default(),
            ctx.recorded_run()
                .and_then(|recording| recording.random.get(call.random.0..call.random.1))
                .unwrap_or_default(),
            call.input.as_ref(),
        ),
        None => (&captured.records[..], &captured.calls[..], &[][..], None),
    };
    let records = records
        .iter()
        .filter(|(_, record)| match record {
            Value::Record(record) => !record
                .get("id")
                .is_some_and(|id| trail.created.contains(id)),
            _ => true,
        })
        .collect();
    let path = response.path();
    let text = |text: Option<&str>| text.map_or(Json::Null, Json::from);
    let mut fields = Map::new();
    fields.insert("request_id".into(), Json::from(id));
    fields.insert("route".into(), text(response.route.as_deref()));
    fields.insert("status".into(), Json::from(response.status));
    fields.insert("code".into(), text(response.code.as_deref()));
    fields.insert("path".into(), text(path.map(|id| id.path.as_str())));
    fields.insert("path_key".into(), text(path.map(|id| id.key.as_str())));
    fields.insert("fingerprint".into(), settled.fingerprint.as_str().into());
    fields.insert("page".into(), page);
    fields.insert(
        "recording".into(),
        Replayed {
            started,
            caller: timeline.caller.as_deref(),
            params: call.map_or_else(
                || json!({}),
                |call| params(app, &call.route, &call.params, &hiding),
            ),
            input,
            records,
            records_dropped: captured.records_dropped,
            calls: provider,
            random,
        }
        .document(&hiding),
    );
    host.log(crate::recording::EVENT, fields);
}

/// What the request for a page `ctx` answered did, whole, as `jadpo dev`
/// keeps it on the developer's machine; `None` for any other request.
pub(super) fn shown(ctx: &Ctx<'_>, app: &App<'_>) -> Option<Json> {
    let trail = ctx.trail()?;
    let settled = trail.settled.as_ref()?;
    let answers = answers(app, trail, &settled.doing, None);
    let mut page = page(app, trail, settled, answers, None);
    if let (Some(page), Some(settled)) = (page.as_object_mut(), &trail.settled)
        && settled.failed
    {
        page.insert("fingerprint".into(), settled.fingerprint.as_str().into());
    }
    Some(page)
}

/// What was done on the page and what each route it called answered: whole,
/// or `hiding` what someone typed and what records say.
fn page(
    app: &App<'_>,
    trail: &Trail,
    settled: &Settled,
    answers: Vec<Json>,
    hiding: Option<&Hiding<'_>>,
) -> Json {
    let doing = &settled.doing;
    let calls: Vec<Json> = trail
        .calls
        .iter()
        .map(|call| {
            let path = call.path.as_deref();
            let mut said = json!({
                "route": call.route,
                "status": call.status,
                "code": call.code,
                "path": path.map(|id| id.path.as_str()),
                "path_key": path.map(|id| id.key.as_str()),
            });
            if let (Some(said), Some(hiding)) = (said.as_object_mut(), hiding) {
                said.insert(
                    "params".into(),
                    params(app, &call.route, &call.params, hiding),
                );
                said.insert(
                    "input".into(),
                    call.input.as_ref().map_or(Json::Null, |input| {
                        crate::recording::tagged(input, Some(hiding))
                    }),
                );
            }
            said
        })
        .collect();
    json!({
        "name": doing.name,
        "did": doing.did,
        // A general page's one stage has no name.
        "stage": doing.stage.as_deref().filter(|stage| !stage.is_empty()),
        "button": doing.button,
        "step": doing.step,
        "going": doing.going,
        "language": trail.language,
        "answers": answers,
        "calls": calls,
        "replays": settled.replays,
    })
}

/// The names of the fields any page or form of the app asks for a number or
/// a date by, or is searched by, with the limits each is asked with.
pub(super) type Asked<'a> = BTreeMap<&'a str, Vec<Held>>;

/// Every answer the pages and the forms of the app ask for.
pub(super) fn every<'a>(app: &App<'a>) -> impl Iterator<Item = &'a PageField> {
    let pages = app.table.pages.iter().flat_map(|page| {
        let buttons = page.stages.iter().flat_map(|stage| &stage.buttons);
        let searched = page.find.iter().flat_map(|find| &find.fields);
        buttons.flat_map(|button| &button.fields).chain(searched)
    });
    let forms = app.table.forms.iter();
    pages.chain(forms.flat_map(|form| form.steps.iter().flat_map(|step| &step.fields)))
}

pub(super) fn asked<'a>(app: &App<'a>) -> Asked<'a> {
    let mut asked = Asked::new();
    for field in every(app) {
        if matches!(field.asks, Asks::Whole { .. } | Asks::Decimal | Asks::Date) {
            asked
                .entry(field.name.as_str())
                .or_default()
                .push(Held::of(rules(app, field.codec)));
        }
    }
    // Those of a time or a date range are its parts.
    let parts = |asks: &Asks| -> &'static [&'static str] {
        match asks {
            Asks::Time => &["hour", "minute", "second"],
            Asks::Moment => &["date", "hour", "minute", "second"],
            Asks::Dates => &["start", "end"],
            _ => &[],
        }
    };
    for field in every(app) {
        for part in parts(&field.asks) {
            asked
                .entry(part)
                .or_default()
                .push(Held::of(std::iter::empty()));
        }
    }
    // What a component's script sends was typed or chosen there too.
    let calls = app.table.pages.iter().flat_map(|page| &page.component);
    for call in calls.flat_map(|component| &component.calls) {
        let route = app.table.routes.get(call.route as usize);
        if let Some(input) = route.and_then(|route| route.input.as_ref()) {
            sends(app, None, input.codec, &mut asked, &mut BTreeSet::new());
        }
    }
    asked
}

/// Adds each number and date in what `codec` reads, at any depth, to
/// `asked`, by the name of the field that holds it.
fn sends<'a>(
    app: &App<'a>,
    field: Option<&'a str>,
    codec: CodecId,
    asked: &mut Asked<'a>,
    seen: &mut BTreeSet<u32>,
) {
    let table: &'a RouteTable = app.table;
    match table.codecs.get(codec.0 as usize) {
        Some(Codec::Scalar { builtin, .. }) => {
            use jadpo_std::Builtin;
            let hidden = matches!(
                builtin,
                Builtin::Int | Builtin::Decimal | Builtin::CalendarDate
            );
            if let Some(name) = field.filter(|_| hidden) {
                asked
                    .entry(name)
                    .or_default()
                    .push(Held::of(rules(app, codec)));
            }
        }
        // One type may hold itself.
        Some(Codec::Object { shape, fields, .. }) if seen.insert(codec.0) => {
            within(app, shape.0, fields, asked, seen);
        }
        Some(Codec::Enum { variants, .. }) if seen.insert(codec.0) => {
            for (shape, fields) in variants.iter().filter_map(|held| held.fields.as_ref()) {
                within(app, shape.0, fields, asked, seen);
            }
        }
        Some(
            Codec::List { item, .. }
            | Codec::Set { item, .. }
            | Codec::Map { value: item, .. }
            | Codec::Nullable(item),
        ) => sends(app, field, *item, asked, seen),
        _ => {}
    }
}

/// The same of each field of shape `shape`.
fn within<'a>(
    app: &App<'a>,
    shape: u32,
    fields: &'a [CodecId],
    asked: &mut Asked<'a>,
    seen: &mut BTreeSet<u32>,
) {
    let shapes: &'a [jadpo_value::shape::Shape] = app.codecs.shapes;
    let Some(shape) = shapes.get(shape as usize) else {
        return;
    };
    for (slot, held) in fields.iter().enumerate() {
        if let Some(name) = shape.json_name(slot) {
            sends(app, Some(name), *held, asked, seen);
        }
    }
}

/// Hides each number and date in `value` whose field is `asked` for: what
/// someone typed on an earlier visit is in a record by now.
fn meet(value: &Value, asked: &Asked<'_>, standins: &StandIns<'_>) {
    match value {
        Value::Record(record) => {
            for (name, value) in &record.fields {
                meet_field(name, value, asked, standins);
            }
        }
        Value::Variant(variant) => {
            for (name, value) in &variant.fields {
                meet_field(name, value, asked, standins);
            }
        }
        Value::List(items) => items.iter().for_each(|item| meet(item, asked, standins)),
        Value::Set(items) => items.iter().for_each(|item| meet(item, asked, standins)),
        _ => {}
    }
}

fn meet_field(name: &str, value: &Value, asked: &Asked<'_>, standins: &StandIns<'_>) {
    if let Some(held) = asked.get(name) {
        standins.met(value, held);
    }
    meet(value, asked, standins);
}

/// Each answer sent, by its field's name.
fn answers(
    app: &App<'_>,
    trail: &Trail,
    doing: &Doing,
    hiding: Option<(&StandIns<'_>, &Asked<'_>)>,
) -> Vec<Json> {
    let (route, fields) = fields(app, trail.drawn, doing);
    let ty = route.and_then(|route| input_type(app, route));
    // Every one is known before any is said, so equal ones are said the same.
    doing
        .answers
        .iter()
        .filter_map(|(at, text)| {
            let field = fields.get(*at)?;
            let Some((standins, asked)) = hiding else {
                return Some(json!({ "name": field.name, "value": text }));
            };
            let personal = ty.is_some_and(|ty| app.table.personal.field(ty, &field.name));
            // Each one ticked is sent as an answer of its own.
            let asks = match &field.asks {
                Asks::Several(of) => of,
                asks => asks,
            };
            let kind = match asks {
                Asks::Text | Asks::Email | Asks::Url | Asks::File(_) => Some(Kind::Text),
                Asks::Date => Some(Kind::Date),
                Asks::Time | Asks::Moment | Asks::Dates => Some(Kind::Text),
                Asks::Whole { .. } | Asks::Decimal => Some(Kind::Number),
                Asks::Flag if matches!(text.as_str(), "yes" | "no") => None,
                Asks::Value { values, .. } if values.contains(text) => None,
                Asks::Record(_) | Asks::Basket(_) if is_id(text) => None,
                // One no choice of the page's sends.
                Asks::Flag
                | Asks::Value { .. }
                | Asks::Record(_)
                | Asks::Several(_)
                | Asks::Basket(_) => Some(Kind::Text),
            };
            if let Some(held) = asked.get(field.name.as_str()) {
                standins.number_met(text, held);
            }
            let typed = kind.map(|kind| standins.typed(kind, text, rules(app, field.codec)));
            Some(match typed {
                _ if personal => json!({ "name": field.name, "personal": true }),
                None => json!({ "name": field.name, "value": text }),
                Some(typed) => match typed.value {
                    Some(value) => {
                        json!({ "name": field.name, "value": value, "notes": typed.said })
                    }
                    None => json!({ "name": field.name, "unkept": true, "notes": typed.said }),
                },
            })
        })
        .collect()
}

/// Whether `text` is an id as Jadpo or a counting column writes one.
pub(super) fn is_id(text: &str) -> bool {
    is_uuid(text) || text.parse::<i64>().is_ok()
}

pub(super) fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// The fields what was done sends, and the route they are sent to.
fn fields<'a>(app: &App<'a>, drawn: Drawn, doing: &Doing) -> (Option<u32>, Vec<&'a PageField>) {
    match drawn {
        Drawn::Page(number) => {
            let button = app.table.pages.get(number as usize).and_then(|page| {
                let stage = page
                    .stages
                    .iter()
                    .find(|held| Some(&held.name) == doing.stage.as_ref())?;
                stage
                    .buttons
                    .iter()
                    .find(|held| Some(&held.name) == doing.button.as_ref())
            });
            (
                button.and_then(|button| button.route),
                button.map_or_else(Vec::new, |button| button.fields.iter().collect()),
            )
        }
        Drawn::Form(number) => {
            let form = app.table.forms.get(number as usize);
            (
                form.map(|form| form.submit),
                form.map_or_else(Vec::new, |form| {
                    form.steps.iter().flat_map(|step| &step.fields).collect()
                }),
            )
        }
    }
}

/// The name of the type route `number` reads its input as.
fn input_type<'a>(app: &App<'a>, number: u32) -> Option<&'a str> {
    let input = app.table.routes.get(number as usize)?.input.as_ref()?;
    match app.codecs.codecs.get(input.codec.0 as usize)? {
        Codec::Object { shape, .. } => Some(app.codecs.shapes.get(shape.0 as usize)?.ty()),
        _ => None,
    }
}

/// The rules of the scalar read with `codec`.
fn rules<'a>(app: &App<'a>, codec: CodecId) -> impl Iterator<Item = &'a jadpo_std::Rules> {
    let mut at = Some(codec);
    let mut validator = None;
    // `T?` is a `T`, or nothing.
    while let Some(id) = at.take() {
        match app.codecs.codecs.get(id.0 as usize) {
            Some(Codec::Nullable(inner)) => at = Some(*inner),
            Some(Codec::Scalar { validator: id, .. }) => {
                validator = app.codecs.validators.get(id.0 as usize);
            }
            _ => {}
        }
    }
    validator.into_iter().flat_map(|held| held.rules())
}

impl Doing {
    fn of(app: &App<'_>, trail: &Trail, request: &Request) -> Doing {
        let sent = request.method == "POST";
        let form = match sent && request.body.len() <= super::BODY_LIMIT {
            _ if !trail.posted.is_empty() => trail.posted.clone(),
            true => super::pages::form(request),
            false => Vec::new(),
        };
        let field = |name: &str| {
            form.iter()
                .find(|(held, _)| held == name)
                .map(|(_, value)| value.as_str())
        };
        let mut doing = Doing {
            did: "opened",
            ..Doing::default()
        };
        match trail.drawn {
            Drawn::Page(number) => {
                let Some(page) = app.table.pages.get(number as usize) else {
                    return doing;
                };
                doing.name.clone_from(&page.name);
                if sent {
                    doing.did = "pressed";
                    let calls = page.component.iter().flat_map(|held| &held.calls);
                    if let Some(name) = field(super::component::CALL) {
                        doing.did = "called";
                        doing.button = calls
                            .map(|call| &call.name)
                            .find(|call| *call == name)
                            .cloned();
                    } else if let Some((stage, button)) =
                        field("_press").and_then(|at| pressed(page, at))
                    {
                        doing.stage = Some(stage.name.clone());
                        doing.button = Some(button.name.clone());
                    }
                } else {
                    doing.stage = stage(page, &trail.answer);
                }
            }
            Drawn::Form(number) => {
                let Some(plan) = app.table.forms.get(number as usize) else {
                    return doing;
                };
                doing.name.clone_from(&plan.name);
                if sent {
                    doing.did = "sent";
                    doing.step = field("_step").and_then(|at| {
                        if at == "_check" {
                            return Some(at.to_string());
                        }
                        let step = plan.steps.iter().find(|step| step.name == at)?;
                        Some(step.name.clone())
                    });
                    doing.going = field("_go").and_then(|go| match go {
                        "next" => Some("next"),
                        "back" => Some("back"),
                        "send" => Some("send"),
                        go if go.starts_with("change.") => Some("change"),
                        _ => None,
                    });
                }
            }
        }
        if sent {
            let (_, fields) = fields(app, trail.drawn, &doing);
            doing.answers = fields
                .iter()
                .enumerate()
                .filter_map(|(at, asked)| {
                    // As the page reads it.
                    let answer = field(&asked.name)?.replace("\r\n", "\n");
                    let answer = answer.trim();
                    (!answer.is_empty()).then(|| (at, answer.to_string()))
                })
                .collect();
        }
        doing
    }
}

/// What someone did on the page `request` is for, for the app's analytics:
/// `None` for a request that is for no page.
#[inline(never)]
pub(crate) fn reached(
    ctx: &Ctx<'_>,
    table: &jadpo_std::http::RouteTable,
    request: &Request,
    step: Option<&str>,
) -> Option<crate::analytics::Reached> {
    use crate::analytics::{PAGE, PRESS, Reached, STEP};
    let trail = ctx.trail()?;
    let of = |kind, name: &str, step: Option<&str>| Reached {
        kind,
        name: name.to_string(),
        step: step.unwrap_or_default().to_string(),
    };
    match trail.drawn {
        Drawn::Form(number) => {
            let form = table.forms.get(number as usize)?;
            Some(of(STEP, &form.name, step))
        }
        Drawn::Page(number) => {
            let page = table.pages.get(number as usize)?;
            if request.method != "POST" {
                // A script asking for the page again is no visit to it.
                let again = request.header(super::browser::SEEN).is_some();
                let stage = stage(page, &trail.answer);
                return (!again).then(|| of(PAGE, &page.name, stage.as_deref()));
            }
            let form = match trail.posted.is_empty() {
                true if request.body.len() <= super::BODY_LIMIT => super::pages::form(request),
                _ => trail.posted.clone(),
            };
            let field = |name: &str| form.iter().find(|(held, _)| held == name);
            let mut calls = page.component.iter().flat_map(|held| &held.calls);
            let button = match field(super::component::CALL) {
                Some((_, name)) => calls.find(|call| call.name == *name).map(|call| &call.name),
                // Filling a basket, or taking a file away, presses nothing.
                None => field("_press")
                    .and_then(|(_, at)| pressed(page, at))
                    .filter(|(_, button)| {
                        !field(GO).is_some_and(|(_, go)| changes(&button.fields, go))
                    })
                    .map(|(_, button)| &button.name),
            };
            button.map(|button| of(PRESS, &page.name, Some(button)))
        }
    }
}

/// The button `at` names, `booked.quote`, with its stage.
pub(super) fn pressed<'p>(page: &'p PagePlan, at: &str) -> Option<(&'p PageStage, &'p PageButton)> {
    let (stage, button) = at.split_once('.')?;
    let stage = page.stages.iter().find(|held| held.name == stage)?;
    let button = stage.buttons.iter().find(|held| held.name == button)?;
    Some((stage, button))
}

/// The stage the record `answer` gives is at.
fn stage(page: &PagePlan, answer: &[u8]) -> Option<String> {
    let json: Json = serde_json::from_slice(answer).ok()?;
    let at = json.get(page.stage.as_ref()?)?.as_str()?;
    page.stages
        .iter()
        .find(|stage| stage.name == at)
        .map(|stage| stage.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryHost;

    /// What a provider answered is hidden as a record is: its words, a
    /// number or date typed in the request, and one in a field a page asks
    /// for, whoever typed it when.
    #[test]
    fn a_provider_s_answer_says_nothing_typed() {
        let host = MemoryHost::default();
        let hasher = Hasher::of(&host);
        let personal = jadpo_std::http::Personal::default();
        let standins = StandIns::new(&host, 1_796_029_964_000);
        let hiding = Hiding::new(&personal, &hasher).standing_in(&standins);
        let answer = Value::record(
            "Booking",
            vec![
                ("reference".into(), Value::Int(48_213)),
                ("collected_on".into(), Value::Date(6_364)),
                ("hours".into(), Value::Int(71_935)),
                ("said".into(), Value::Text("Zebedee".into())),
                ("depots".into(), Value::Int(52_604)),
            ],
        );
        standins.typed(Kind::Number, "48213", std::iter::empty());
        standins.typed(Kind::Date, "1987-06-05", std::iter::empty());
        let asked = Asked::from([("hours", Vec::new())]);
        meet(&answer, &asked, &standins);
        let calls = [("couriers.bookings.create".to_string(), Ok(answer))];
        let document = Replayed {
            started: 0,
            caller: None,
            params: json!({}),
            input: None,
            records: Vec::new(),
            records_dropped: false,
            calls: &calls,
            random: &[],
        }
        .document(&hiding);
        let said = document.to_string();
        for typed in ["48213", "6364", "71935", "Zebedee"] {
            assert!(!said.contains(typed), "{typed}: {said}");
        }
        // The provider's own number stays.
        assert!(said.contains("52604"), "{said}");
    }
}
