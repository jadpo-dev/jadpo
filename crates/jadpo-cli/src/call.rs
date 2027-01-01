//! `jadpo call <name>` (area 17, "Running a query or action: `jadpo
//! call`"; chunk E0d): runs one query or action against the local
//! database as a caller you name, with JSON in and out, so an agent can
//! script it.
//!
//! - The project is checked and its settings read as `jadpo dev` reads
//!   them; its plan holds a codec for each query's and action's
//!   parameters and result ([`jadpo_plan::Plan::for_calls`]).
//! - Each store's database is found as `jadpo seed` finds it, and every
//!   one must be on this machine: a database anywhere else may be
//!   production, and is refused before anything is reached. There is no
//!   flag that skips this. A database with migrations not yet applied is
//!   refused too, rather than migrated, so a call changes nothing it
//!   wasn't asked to.
//! - `--input` is one JSON object, each member a parameter by name, read
//!   as a request's body is: a problem names the field and the rule,
//!   never the value, and answers 422 `invalid_input` as a route would.
//! - `--as <user id>` signs in as that user through the principal a route
//!   builds ([`jadpo_runtime::call::signed_in`]); without it the caller
//!   isn't signed in. A parameter whose type is a `Principal` is the
//!   caller. Policy always applies: nothing here leaves it out.
//! - `--rollback` runs an action up to its commit and rolls it back
//!   there, so the database is left as it was and nothing it emitted is
//!   delivered.
//! - What it answers goes to stdout as one JSON document: the value, or
//!   the failure's envelope as a route would send it. `rolled back`, or a
//!   failure's headline and the `jadpo why` that explains it, go to
//!   stderr, so stdout stays the document. A secret is written as its
//!   kind alone.
//! - Mail lands in the dev inbox and provider calls are faked, as under
//!   `jadpo dev`; every `ai` call answers through the `ai` fake, as in
//!   `jadpo test` (area 21, "The fake").
//! - Every call is kept in `jadpo dev`'s timelines, under a request id of
//!   its own, so `jadpo trace` and `jadpo why` read it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jadpo_diag::{Diagnostic, rule};
use jadpo_plan::{CallKind, CallTarget};
use jadpo_runtime::call::{Answer, Target};
use jadpo_runtime::{Clock, Ctx, Env, Host};
use jadpo_term::{Bit, Block, Json, Screen, Token};
use jadpo_value::Value;
use serde_json::json;

use crate::database::Address;
use crate::run::{Call, Reply, quoted};

/// The rule a call's own arguments are refused under.
fn arguments(message: String, reason: impl Into<String>, next: impl Into<String>) -> Diagnostic {
    Diagnostic::new(&rule::CLI_CALL_ARGUMENTS, message)
        .reason(reason.into())
        .next(next.into())
}

fn unavailable(message: String, reason: String) -> Diagnostic {
    Diagnostic::new(&rule::CALL_UNAVAILABLE, message)
        .reason(reason)
        .next_for(
            "Check the database is running, then run `jadpo call` again",
            jadpo_diag::Decider::Human,
        )
}

/// What the command line asked for.
struct Asked {
    name: String,
    user: Option<String>,
    input: serde_json::Map<String, serde_json::Value>,
    rollback: bool,
}

fn asked(call: &Call) -> Result<Asked, Reply> {
    let Some(name) = call.arguments.first() else {
        return Err(Reply::failed(arguments(
            "`jadpo call` needs the query or action to run".to_string(),
            "It runs one query or action, by name, against the database on this machine.",
            "Run `jadpo call <name> --input '{…}'`",
        )));
    };
    if let Some(extra) = call.arguments.get(1) {
        return Err(Reply::failed(arguments(
            format!("`jadpo call` runs one query or action, not `{extra}` too"),
            "Its input goes in `--input`, as one JSON object.",
            format!("Run `jadpo call {name} --input '{{…}}'`"),
        )));
    }
    let user = match call.value("--as") {
        Some(written) => {
            if jadpo_std::standard::storage::uuid_bytes(written).is_none() {
                return Err(Reply::failed(arguments(
                    format!("`{written}` isn't a user's id"),
                    "`--as` signs in as a user by their id, a UUID, as the user entity's `id: Uuid` holds it.",
                    "Give `--as` the `id` of a user in the database",
                )));
            }
            Some(written.to_ascii_lowercase())
        }
        None => None,
    };
    let input = match call.value("--input") {
        None => serde_json::Map::new(),
        Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Object(members)) => members,
            Ok(_) => {
                return Err(Reply::failed(arguments(
                    "`--input` isn't a JSON object".to_string(),
                    "It holds one member for each parameter, by name: `{\"entry_id\":\"…\"}`.",
                    "Give `--input` an object of the parameters",
                )));
            }
            Err(_) => {
                return Err(Reply::failed(arguments(
                    "`--input` isn't JSON".to_string(),
                    "It holds one JSON object, each member a parameter by name. Quote it for the shell: `--input '{\"entry_id\":\"…\"}'`.",
                    "Give `--input` one JSON object",
                )));
            }
        },
    };
    Ok(Asked {
        name: name.clone(),
        user,
        input,
        rollback: call.flag("--rollback"),
    })
}

/// A query's or action's name as `jadpo call` takes it: `complete_todo`,
/// or with its domain, `planning.complete_todo`.
fn named<'p>(targets: &'p [CallTarget], name: &str) -> Result<&'p CallTarget, Reply> {
    let qualified = |target: &CallTarget| match &target.domain {
        Some(domain) => format!("{domain}.{}", target.name),
        None => target.name.clone(),
    };
    if let Some(found) = targets.iter().find(|target| qualified(target) == name) {
        return Ok(found);
    }
    let matching: Vec<&CallTarget> = targets.iter().filter(|t| t.name == name).collect();
    match matching.as_slice() {
        [one] => return Ok(one),
        [] => {}
        several => {
            let names: Vec<String> = several.iter().map(|t| qualified(t)).collect();
            return Err(Reply::failed(arguments(
                format!("`{name}` names more than one query or action"),
                format!("It could be {}.", crate::run::either(&quoted(names.iter()))),
                format!("Name it with its domain, `jadpo call {}`", names[0]),
            )));
        }
    }
    let names: Vec<&str> = targets.iter().map(|t| t.name.as_str()).collect();
    let next = match jadpo_diag::nearest(name, names.iter().copied()) {
        Some(near) => format!("Use `{near}` instead of `{name}`"),
        None if names.is_empty() => {
            "Declare a query in a domain's `queries/` folder or an action in `actions/`".to_string()
        }
        None => "Run `jadpo call` with one of the project's queries or actions".to_string(),
    };
    Err(Reply::failed(arguments(
        format!("`{name}` isn't a query or action"),
        if names.is_empty() {
            "The project declares no queries or actions.".to_string()
        } else {
            "`jadpo call` runs a query or action the project declares, by its name.".to_string()
        },
        next,
    )))
}

/// `jadpo call <name> [--as <user id>] [--input <json>] [--rollback]`.
pub fn call(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("call");
    };
    let asked = match asked(call) {
        Ok(asked) => asked,
        Err(reply) => return reply,
    };
    let ready = match crate::dev::prepare_for_calls(&root, &call.environment) {
        Ok(ready) => ready,
        Err((problems, sources)) => {
            return crate::seed::blocked(&root, &cwd, problems, sources, "call stopped");
        }
    };
    let target = match named(ready.prepared.plan().call_targets(), &asked.name) {
        Ok(target) => target.clone(),
        Err(reply) => return reply,
    };
    let addresses =
        match crate::seed::databases(call, &root, &ready, "call", &rule::CLI_CALL_ARGUMENTS) {
            Ok(addresses) => addresses,
            Err(reply) => return reply,
        };
    // Every store passes before any is reached, and nothing skips it.
    for (store, address) in &addresses {
        match crate::seed::elsewhere(store, address, unavailable) {
            Ok(None) => {}
            Ok(Some(host)) => {
                return Reply::failed(production_refused(
                    &rule::CALL_PRODUCTION_REFUSED,
                    ("call", "runs a query or action on your machine only"),
                    store,
                    &host,
                ));
            }
            Err(reply) => return reply,
        }
    }
    if let Err(reply) = migrated(&addresses, &ready, "call", unavailable) {
        return reply;
    }
    let started = std::time::Instant::now();
    let ran = match run(&root, &ready, &addresses, &target, &asked) {
        Ok(Ok(ran)) => ran,
        Ok(Err(reply)) => return reply,
        Err(error) => {
            return Reply::failed(unavailable(
                format!("`{}` couldn't be run", asked.name),
                format!("Reaching its databases failed: {error}."),
            ));
        }
    };
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    if let Some(document) = &ran.document {
        crate::trace::DevTimelines::new(&root).request(document);
    }
    answered(&asked, &target, ran, ms)
}

/// `jadpo call`, or the command named with what it does, refusing a
/// database that isn't on this machine.
pub(crate) fn production_refused(
    rule: &'static jadpo_diag::Rule,
    (command, does): (&str, &str),
    store: &str,
    host: &str,
) -> Diagnostic {
    Diagnostic::new(
        rule,
        format!("The database `{store}` at {host} isn't on this machine"),
    )
    .reason(format!(
        "`jadpo {command}` {does}, so it reaches only a database on this machine: a Unix socket, `localhost`, `127.0.0.1` or `::1`. One anywhere else may be production. Nothing was run.",
    ))
    .next_for(
        "Give the connection's setting a database on this machine with `jadpo config set`, or start `jadpo dev`, which starts one",
        jadpo_diag::Decider::Human,
    )
}

/// Refuses, by what `unavailable` makes, a database with migrations not yet
/// applied: `jadpo <command>` changes nothing it wasn't asked to, so it
/// never migrates one.
pub(crate) fn migrated(
    addresses: &BTreeMap<String, Address>,
    ready: &crate::dev::Ready,
    command: &str,
    unavailable: fn(String, String) -> Diagnostic,
) -> Result<(), Reply> {
    let runtime = jadpo_host_native::Runtime::new().map_err(|error| {
        Reply::failed(unavailable(
            "The runtime couldn't start".to_string(),
            format!("Starting it failed: {error}."),
        ))
    })?;
    for (store, address) in addresses {
        let Some(migrations) = ready.steps.get(store) else {
            continue;
        };
        let database = address.open().map_err(|error| {
            Reply::failed(unavailable(
                format!("The database `{store}` can't be reached"),
                format!(
                    "Connecting failed: {}.",
                    crate::schedules::store_error(&error)
                ),
            ))
        })?;
        let standing = runtime
            .block_on(jadpo_runtime::standing(&database, migrations))
            .map_err(|_| {
                Reply::failed(unavailable(
                    format!("The database `{store}` can't be reached"),
                    "Connecting to it failed, so nothing was run.".to_string(),
                ))
            })?;
        if let Some(first) = standing.pending.first() {
            let message = format!(
                "The database `{store}` hasn't had {} applied",
                crate::schedules::plural(standing.pending.len() as u64, "migration", "migrations")
            );
            let reason = format!(
                "`{first}` is waiting, and `jadpo {command}` changes nothing it wasn't asked to, so it never migrates a database. Nothing was run."
            );
            return Err(Reply::failed(unavailable(message, reason).next(
                "Run `jadpo migrate apply`, or start `jadpo dev`, which applies them",
            )));
        }
    }
    Ok(())
}

/// Why an id signs nobody in.
pub(crate) const NOBODY: &str = "No record of the user entity has that id, or its lifecycle no longer shows it, so no route could sign them in.";

/// Whom `--as <user id>` names.
pub(crate) enum Who {
    Found(Box<jadpo_runtime::Caller>),
    /// No user has the id.
    Nobody,
    /// The app signs no user in.
    NoUsers,
}

/// The user of `program` whose id is `id`, signed in through the principal a
/// route builds, in a context of their own so looking them up isn't part of
/// what is run as them.
pub(crate) fn who(
    program: &jadpo_interp::Program,
    host: &dyn Host,
    runtime: &jadpo_host_native::Runtime,
    env: Env,
    id: &str,
) -> Result<Who, String> {
    let plan = program.plan();
    let user = plan.routes().identity.as_ref();
    let get = user
        .and_then(|identity| identity.user.as_ref())
        .and_then(|user| plan.entities().iter().find(|e| e.name == user.entity))
        .map(|entity| &entity.get);
    let Some(get) = get else {
        return Ok(Who::NoUsers);
    };
    let mut look = Ctx::of(program, host, env);
    let found = runtime.block_on(jadpo_runtime::call::signed_in(program, &mut look, get, id))?;
    Ok(found.map_or(Who::Nobody, |caller| Who::Found(Box::new(caller))))
}

/// What running the call gave.
struct Ran {
    answer: Answer,
    request_id: String,
    /// Its timeline, for `build/dev/timelines.jsonl`.
    document: Option<serde_json::Value>,
    /// Whether an action it ran was rolled back.
    rolled_back: bool,
    caller: Option<String>,
}

/// Runs the call in the interpreter, on a stack large enough for it, then
/// what a committed action set off.
fn run(
    root: &Path,
    ready: &crate::dev::Ready,
    addresses: &BTreeMap<String, Address>,
    target: &CallTarget,
    asked: &Asked,
) -> Result<Result<Ran, Reply>, String> {
    let prepared = Arc::clone(&ready.prepared);
    let config = Arc::clone(&ready.config);
    let unset = ready.unset.clone();
    let known = Arc::clone(&ready.known);
    let addresses = addresses.clone();
    let root = root.to_path_buf();
    let target = target.clone();
    let user = asked.user.clone();
    let input = asked.input.clone();
    let rollback = asked.rollback;
    let name = asked.name.clone();
    let ran = jadpo_interp::on_large_stack(move || -> Result<Result<Ran, Reply>, String> {
        let program = jadpo_interp::Program::new(Arc::clone(&prepared)).with_config(&config);
        let runtime = jadpo_host_native::Runtime::new().map_err(|error| error.to_string())?;
        let host = crate::seed::dev_host(
            &root,
            &program,
            &prepared,
            &config,
            &unset,
            &addresses,
            crate::seed::Runs::Call,
        )?;
        let now = host
            .now_ms()
            .ok_or_else(|| "the system clock can't be read".to_string())?;
        let env = || Env {
            seed: None,
            clock: Clock::fixed(now),
        };
        let plan = prepared.plan();
        // Who calls: signed in as `--as` names, in a context of its own so
        // looking them up isn't part of what the call ran.
        let caller = match &user {
            None => None,
            Some(id) => match who(&program, &host, &runtime, env(), id)? {
                Who::Found(caller) => Some(*caller),
                Who::NoUsers => {
                    return Ok(Err(Reply::failed(arguments(
                        "This app signs no user in".to_string(),
                        "`--as` signs in as a user, and `principal { }` declares no `user:`.",
                        "Leave out `--as`, so the call runs as someone who isn't signed in",
                    ))));
                }
                Who::Nobody => {
                    return Ok(Err(Reply::failed(arguments(
                        format!("No user has the id `{id}`"),
                        NOBODY,
                        "Give `--as` the `id` of a user in the database",
                    ))));
                }
            },
        };
        let mut ctx = Ctx::of(&program, &host, env());
        ctx.keep_timeline();
        // Its own trace, as a request's, which what it emits carries to
        // each subscriber's run, so its timeline lists them (chunk E2).
        let trace = ctx.new_trace();
        ctx.set_trace(Some(trace));
        let request_id = jadpo_runtime::http::request_id(&ctx, 0);
        let caller_key = caller.as_ref().map(|caller| caller.key.clone());
        let caller_value = caller.as_ref().map(|caller| caller.value.clone());
        ctx.set_caller(caller);
        if rollback {
            ctx.roll_back_actions();
        }
        let json = program.runtime_plan().json;
        let codec = |number: u32| json.codec_of(number);
        // Each parameter from its member of `--input`, read as a request's
        // body is; the one whose type is a `Principal` is the caller.
        let mut problems = Vec::new();
        let mut args = Vec::new();
        for (param, number) in &target.params {
            let Some(number) = number else {
                args.push(caller_value.clone().unwrap_or(Value::None));
                continue;
            };
            let Some(id) = codec(*number) else {
                return Err(format!("the parameter `{param}` has no codec"));
            };
            let path = jadpo_value::json::Path::field(param).sent();
            let value = match input.get(param) {
                Some(member) => json.codecs.read(id, member, &path, &mut problems),
                None if matches!(
                    json.codecs.codecs.get(id.0 as usize),
                    Some(jadpo_std::http::Codec::Nullable(_))
                ) =>
                {
                    Some(Value::None)
                }
                None => {
                    problems.push(jadpo_value::json::Problem {
                        field: param.clone(),
                        rule: "required".to_string(),
                    });
                    None
                }
            };
            args.push(value.unwrap_or(Value::None));
        }
        for member in input.keys() {
            if !target
                .params
                .iter()
                .any(|(param, held)| param == member && held.is_some())
            {
                problems.push(jadpo_value::json::Problem {
                    field: member.clone(),
                    rule: "unknown_field".to_string(),
                });
            }
        }
        let started_ms = host.monotonic_ms();
        let (answer, outcome) = if problems.is_empty() {
            let run = match target.kind {
                CallKind::Action(callable) => Target::Action(callable),
                CallKind::Query(at) => match plan.query(at) {
                    Some(query) => Target::Query(&query.read),
                    None => return Err(format!("`{name}` has no plan")),
                },
            };
            let outcome =
                runtime.block_on(jadpo_runtime::call::call(&program, &mut ctx, run, args));
            let Some(result) = codec(target.result) else {
                return Err(format!("`{name}`'s result has no codec"));
            };
            (
                jadpo_runtime::call::answer(&program, &outcome, result, &request_id),
                Some(outcome),
            )
        } else {
            (
                jadpo_runtime::call::invalid_input(&request_id, &problems),
                None,
            )
        };
        let ms = host
            .monotonic_ms()
            .zip(started_ms)
            .map(|(now, started)| now.saturating_sub(started));
        let document = ctx.timeline().map(|timeline| {
            let mut document =
                jadpo_runtime::timeline::document(ctx.spans(), &timeline, program.places());
            crate::trace::name_reads(&mut document, &|file| known.texts.get(file).cloned(), None);
            let flags = crate::trace::Flags::of(&document, &known.unindexed);
            let fault = match &outcome {
                Some(jadpo_runtime::Outcome::Fault(fault)) => Some(json!({
                    "classification": fault.kind.classification(),
                    "frames": fault.stack(program.places()),
                })),
                _ => None,
            };
            if let Some(object) = document.as_object_mut() {
                for (key, value) in [
                    ("requestId", json!(request_id)),
                    (
                        "traceId",
                        json!(jadpo_runtime::telemetry::otlp::hex(&trace.trace_id)),
                    ),
                    ("at", json!(jadpo_std::format_instant(now))),
                    (
                        "call",
                        json!({
                            "name": target.name,
                            "kind": match target.kind {
                                CallKind::Action(_) => "action",
                                CallKind::Query(_) => "query",
                            },
                            "rollback": rollback,
                        }),
                    ),
                    ("status", json!(answer.status)),
                    ("code", json!(answer.code)),
                    ("ms", json!(ms)),
                    ("calls", json!([])),
                    ("steps", json!([])),
                    ("fault", json!(fault)),
                    (
                        "flags",
                        json!({ "queries": flags.queries, "unindexed": flags.unindexed }),
                    ),
                ] {
                    object.insert(key.to_string(), value);
                }
            }
            document
        });
        // What a committed action set off is delivered before the command
        // ends, as a deployable delivers after answering; one rolled back
        // set off nothing.
        let deferred = ctx.take_deferred();
        drop(ctx);
        if !deferred.is_empty() {
            runtime.block_on(jadpo_runtime::runner::run_deferred(
                &program, &host, deferred,
            ));
        }
        let rolled_back =
            rollback && matches!(target.kind, CallKind::Action(_)) && answer.code.is_none();
        Ok(Ok(Ran {
            answer,
            request_id,
            document,
            rolled_back,
            caller: caller_key,
        }))
    });
    ran.map_err(|error| error.to_string())?
}

/// What the call answered: the document on stdout, and on stderr
/// `rolled back`, or a failure's headline and the command that explains
/// it.
fn answered(asked: &Asked, target: &CallTarget, ran: Ran, ms: i64) -> Reply {
    let Ran {
        answer,
        request_id,
        rolled_back,
        caller,
        ..
    } = ran;
    let body: serde_json::Value =
        serde_json::from_str(&answer.body).unwrap_or(serde_json::Value::Null);
    let failed = answer.code.is_some();
    let data = Json::object([
        ("call", Json::from(target.name.as_str())),
        (
            "kind",
            Json::from(match target.kind {
                CallKind::Action(_) => "action",
                CallKind::Query(_) => "query",
            }),
        ),
        ("requestId", Json::from(request_id.as_str())),
        ("caller", caller.as_deref().map_or(Json::Null, Json::from)),
        ("status", Json::from(i64::from(answer.status))),
        (
            "code",
            answer.code.as_deref().map_or(Json::Null, Json::from),
        ),
        (
            if failed { "error" } else { "output" },
            crate::telemetry::to_json(&body),
        ),
        ("rolledBack", Json::Bool(rolled_back)),
        ("ms", Json::from(ms)),
    ]);
    let mut stderr = Screen::new();
    if rolled_back {
        stderr.push(Block::Lines(vec![vec![Bit::Painted(
            Token::Muted,
            "rolled back".to_string(),
        )]]));
    }
    if let Some(code) = &answer.code {
        stderr.push(Block::Failed {
            subject: format!("`{}` answered {} {code}", asked.name, answer.status),
            fields: vec![("request".to_string(), request_id.clone())],
        });
        stderr.push(Block::hint(format!("jadpo why {request_id}"), "says why"));
    }
    Reply::Answered {
        stdout: format!("{}\n", answer.body),
        stderr,
        data,
        failed,
    }
}
