//! `jadpo search reindex <Entity>` (area 16, "An engine instead of
//! PostgreSQL"; area 14, "`jadpo search reindex`"; chunk C4b): rebuilds
//! the index an engine keeps an entity's words in from the entity's
//! records, so an index emptied, new or out of step answers every search
//! as the records say.
//!
//! - **What it sends.** Each record of the entity, in `id` order, a page
//!   at a time, kept in the engine as the app's own delivery keeps it
//!   ([`jadpo_runtime::search::keep`]): the mapping's upsert with the
//!   record's document, its searched fields and tenancy reference and
//!   nothing else, read as the record is when it is sent. Once the engine
//!   has answered the record is read again, and one that changed or went
//!   meanwhile, an erasure among them, is sent again, so the engine never
//!   keeps a document a record no longer has. A record erased before is
//!   gone from the database, so it is never sent.
//! - **Through the app's connection**, with its settings read as `jadpo
//!   dev` reads them, the environment over `.env.local`: the engine's
//!   address and credential. A setting nothing gives refuses it before
//!   anything is sent.
//! - **The database** is the entity's store's: the one `--url` names, else
//!   the address its connection's setting gives, else a running `jadpo
//!   dev`'s.
//! - **It stops at the first refusal**, saying how many were sent: sending
//!   a record again changes nothing, so it can be run again from the
//!   start. It never empties the index: the capability has no operation
//!   that lists or clears one, and a document of a record that is gone was
//!   taken out by the delivery its deletion made.

use std::path::PathBuf;
use std::sync::Arc;

use jadpo_diag::{Diagnostic, rule};
use jadpo_interp::Program;
use jadpo_runtime::search::{Kept, Sent};
use jadpo_runtime::{Ctx, Env, SqlType, SqlValue, StoreError};
use jadpo_term::{Block, Fact, Json, Outcome, Screen};

use crate::run::{Call, Reply};
use crate::schedules::{unreadable, url_of};

/// What `jadpo search` does.
pub const ACTIONS: &[crate::table::Value] = &[crate::table::Value {
    name: "reindex",
    description: "Rebuild an entity's index in its engine from its records",
}];

/// How many records are read, then sent, at a time.
const PAGE: i64 = 100;

pub fn search(call: &Call) -> Reply {
    match call.arguments.first().map(String::as_str) {
        Some("reindex") => {
            let Some(entity) = call.arguments.get(1) else {
                return Reply::failed(arguments(
                    "`jadpo search reindex` needs an entity".to_string(),
                    "It rebuilds one entity's index in the engine its `search:` names.".to_string(),
                    "Run `jadpo search reindex <Entity>`".to_string(),
                ));
            };
            if let Some(extra) = call.arguments.get(2) {
                return Reply::failed(arguments(
                    format!("`jadpo search reindex` takes one entity, not `{extra}` too"),
                    "Each entity searched in an engine has an index of its own.".to_string(),
                    format!("Run `jadpo search reindex {entity}`, then each other one"),
                ));
            }
            reindex(call, entity)
        }
        None => Reply::failed(arguments(
            "`jadpo search` needs `reindex`".to_string(),
            "`jadpo search reindex <Entity>` rebuilds an entity's index in its engine from its records.".to_string(),
            "Run `jadpo search reindex <Entity>`".to_string(),
        )),
        Some(other) => {
            let near = jadpo_diag::nearest(other, ACTIONS.iter().map(|action| action.name));
            Reply::failed(arguments(
                format!("`{other}` isn't something `jadpo search` does"),
                format!(
                    "`jadpo search reindex` rebuilds an entity's index in its engine.{}",
                    near.map(|near| format!(" Did you mean `{near}`?"))
                        .unwrap_or_default()
                ),
                match near {
                    Some(near) => format!("Use `{near}` instead of `{other}`"),
                    None => "Run `jadpo search reindex <Entity>`".to_string(),
                },
            ))
        }
    }
}

fn arguments(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_SEARCH_ARGUMENTS, message)
        .reason(reason)
        .next(next)
}

fn failed(message: String, reason: String, next: String) -> Reply {
    Reply::failed(
        Diagnostic::new(&rule::SEARCH_REINDEX_FAILED, message)
            .reason(reason)
            .next(next),
    )
}

fn reindex(call: &Call, written: &str) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("search reindex");
    };
    let loaded = jadpo_db::load(&root);
    let model = jadpo_check::data::data_model(&loaded.db, loaded.project);
    let Some(entity) = model.entity(written) else {
        let names: Vec<&str> = model.entities.iter().map(|e| e.name.as_str()).collect();
        let near = jadpo_diag::nearest(written, names.iter().copied());
        return Reply::failed(arguments(
            format!("The project declares no entity `{written}`"),
            format!(
                "`jadpo search reindex` rebuilds the index of an entity the project declares.{}",
                near.map(|near| format!(" Did you mean `{near}`?"))
                    .unwrap_or_default()
            ),
            match near {
                Some(near) => format!("Use `{near}` instead of `{written}`"),
                None => "Name an entity whose `search:` has `store:`".to_string(),
            },
        ));
    };
    let engines = jadpo_check::search_engines::engines(&loaded.db, loaded.project);
    if !engines.of.iter().any(|engine| engine.entity == entity.name) {
        let searched: Vec<String> = engines
            .of
            .iter()
            .map(|engine| format!("`{}`", engine.entity))
            .collect();
        let reason = if entity.search.is_some() {
            format!(
                "`{}` is searched on PostgreSQL, whose words are kept in each record's own row, so there is no index to rebuild.",
                entity.name
            )
        } else {
            format!(
                "`{}` has no `search:`, so nothing searches it.",
                entity.name
            )
        };
        let next = match (entity.search.is_some(), searched.is_empty()) {
            (true, true) => format!(
                "Leave out the reindex: PostgreSQL keeps `{}`'s words up to date as each record changes",
                entity.name
            ),
            (false, true) => format!(
                "Give `{}` a `search:` whose `store:` names an engine first",
                entity.name
            ),
            (_, false) => format!(
                "Name an entity searched in an engine: {}",
                crate::run::either(&searched)
            ),
        };
        return Reply::failed(arguments(
            format!("`{}` isn't searched in an engine", entity.name),
            reason,
            next,
        ));
    }
    let entity = entity.name.clone();
    let ready = match crate::dev::prepare(&root, &call.environment, true) {
        Ok(ready) => ready,
        Err((problems, sources)) => {
            return crate::seed::blocked(&root, &cwd, problems, sources, "reindex stopped");
        }
    };
    let program = Program::new(Arc::clone(&ready.prepared)).with_config(&ready.config);
    let Some(engine) = program.plan().events().search.of(&entity).cloned() else {
        return Reply::failed(arguments(
            format!("`{entity}`'s engine can't be read"),
            "Its connection's mapping or settings don't read, which `jadpo check` reports."
                .to_string(),
            "Run `jadpo check`, fix what it reports, then run this again".to_string(),
        ));
    };
    let connection = engine.connection.clone();
    if let Some(unset) = ready.unset.get(&connection)
        && !unset.is_empty()
    {
        let mut variables: Vec<String> = unset.iter().map(|name| format!("`{name}`")).collect();
        variables.sort();
        variables.dedup();
        return failed(
            format!("`{connection}` has nothing set for the engine"),
            format!(
                "A reindex sends `{entity}`'s records through `{connection}`, with its address and credential, and nothing sets {}.",
                crate::run::both(&variables)
            ),
            format!(
                "Set {} to the engine's, then run it again",
                crate::run::both(&variables)
            ),
        );
    }
    let store = engine.store.clone();
    let address = match url_of(call, &root, &loaded, &store) {
        Ok(Some(address)) => address,
        Ok(None) => {
            return Reply::failed(arguments(
                format!("`jadpo search reindex` needs the address of the database `{store}`"),
                "No variable gives the address of its connection, and no `jadpo dev` is running with one: a connection reads its address from the setting its `url:` names (Configuration), and `--url` names a database directly.".to_string(),
                "Run `jadpo config set <the connection's setting>`, or add `--url postgresql://…`".to_string(),
            ));
        }
        Err(reply) => return reply,
    };
    let noun = format!("records of `{entity}`");
    let unreachable = |error: StoreError| {
        Reply::failed(unreadable(
            &rule::SEARCH_REINDEX_FAILED,
            &store,
            &noun,
            &error,
        ))
    };
    let database = match address.open() {
        Ok(database) => database,
        Err(error) => return unreachable(error),
    };
    let runtime = match jadpo_host_native::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return unreachable(StoreError::Fault(error.to_string())),
    };
    let drivers = jadpo_host_native::Drivers::build(
        program.runtime_plan().connections,
        program.started(),
        &jadpo_host_native::supplies(),
    )
    .keeping(|asked| asked == connection);
    let host = jadpo_host_native::NativeHost::new()
        .with_drivers(drivers)
        .with_store(store.clone(), database);
    let Some(reading) = jadpo_runtime::Host::database(&host, &store) else {
        return unreachable(StoreError::Unavailable);
    };
    let total = match runtime
        .block_on(reading.query_once(&jadpo_sql::search::count_records(&engine.table), &[]))
    {
        Ok(rows) => match rows.first().and_then(|row| row.first()) {
            Some(SqlValue::Int8(n)) => u64::try_from(*n).unwrap_or(0),
            _ => 0,
        },
        Err(error) => return unreachable(error),
    };
    let ids = jadpo_sql::search::ids_after(&engine.table, &engine.id);
    crate::run::say(&format!(
        "Sending {noun} to `{connection}`  0 of {}",
        thousands(total)
    ));
    let mut sent = 0u64;
    let mut taken_out = 0u64;
    let mut after: Option<String> = None;
    loop {
        let from = match &after {
            Some(id) => SqlValue::Text(id.clone()),
            None => SqlValue::Null(SqlType::Text),
        };
        let page = match runtime.block_on(reading.query_once(&ids, &[from, SqlValue::Int8(PAGE)])) {
            Ok(rows) => rows,
            Err(error) => return unreachable(error),
        };
        let page: Vec<String> = page
            .iter()
            .filter_map(|row| match row.first() {
                Some(SqlValue::Text(id)) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let Some(last) = page.last().cloned() else {
            break;
        };
        let mut ctx = Ctx::of(&program, &host, Env::default());
        ctx.allow_standalone_calls();
        for text in &page {
            let Some(id) = parse_uuid(text) else {
                continue;
            };
            match runtime.block_on(jadpo_runtime::search::keep(&program, &mut ctx, &engine, id)) {
                Ok(Sent::Kept) => sent += 1,
                Ok(Sent::TakenOut) => taken_out += 1,
                Err(kept) => {
                    return refused(&entity, &connection, &kept, sent + taken_out, total);
                }
            }
            let done = sent + taken_out;
            crate::run::say(&format!(
                "Sending {noun} to `{connection}`  {} of {}",
                thousands(done),
                thousands(total.max(done))
            ));
            crate::run::progress(Some((done, total.max(done))));
        }
        after = Some(last);
    }
    crate::run::progress(None);
    let mut facts = Vec::new();
    if sent > 0 || taken_out == 0 {
        facts.push(Fact::plain(format!(
            "{} sent to `{connection}`",
            plural_thousands(sent, "record", "records")
        )));
    }
    if taken_out > 0 {
        // Each went while its document was out, or before it was sent.
        facts.push(Fact::plain(format!(
            "{} gone since, taken out{}",
            thousands(taken_out),
            if sent > 0 {
                String::new()
            } else {
                format!(" of `{connection}`")
            }
        )));
    }
    let mut screen = Screen::new();
    screen.push(Block::summary(
        Outcome::Success,
        format!("Rebuilt the index of `{entity}`"),
        facts,
    ));
    let data = Json::object([
        ("entity", Json::from(entity.as_str())),
        ("connection", Json::from(connection.as_str())),
        ("store", Json::from(store.as_str())),
        ("sent", Json::from(i64::try_from(sent).unwrap_or(i64::MAX))),
        (
            "takenOut",
            Json::from(i64::try_from(taken_out).unwrap_or(i64::MAX)),
        ),
    ]);
    Reply::screen(screen, data)
}

/// The engine refused, or couldn't be reached, after `done` of `total`
/// records were sent.
fn refused(entity: &str, connection: &str, kept: &Kept, done: u64, total: u64) -> Reply {
    let (message, why) = match kept {
        Kept::Failed(failure) if failure.code == jadpo_runtime::misconfigured().code => (
            format!("`{connection}` isn't set up to reach the engine"),
            "A setting its package reads has no value".to_string(),
        ),
        Kept::Failed(failure) if failure.code == jadpo_runtime::unavailable().code => (
            format!("The engine behind `{connection}` can't be reached"),
            "It didn't answer, or the database couldn't be read".to_string(),
        ),
        Kept::Failed(failure) => (
            format!("The engine behind `{connection}` refused `{entity}`'s records"),
            format!("It answered `{}`", failure.code),
        ),
        Kept::Fault(_) | Kept::Done => (
            format!("Sending `{entity}`'s records through `{connection}` faulted"),
            "Its package's mapping didn't run".to_string(),
        ),
    };
    failed(
        message,
        format!(
            "{why}, after {} of {} were sent. Sending a record again changes nothing, so the reindex can be run again from the start.",
            thousands(done),
            plural_thousands(total.max(done), "record", "records")
        ),
        format!(
            "Check the engine is running and `{connection}`'s settings are right, then run the command again"
        ),
    )
}

fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// `1,204`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1 record`, `1,204 records`.
fn plural_thousands(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}
