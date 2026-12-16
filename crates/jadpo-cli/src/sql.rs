//! `jadpo sql <query>` and `jadpo sql <action>` (area 6; area 14's
//! command table, "Write SQL"): the PostgreSQL a query sends, statement by
//! statement, each with the parameters that fill it, or the statements an
//! action's writes send. A query sends one statement, and one more for
//! each include however many records it is included in; an action sends
//! one for each `create`, `update`, `delete` and lifecycle transition it
//! writes, in the order they are written.
//!
//! The screen: a bold heading over the statement, whole and never cut,
//! then on the label grid what it does, where it is written, how many
//! statements there are and each `$n` with where its value comes from and
//! its type. A query's heading is `query <name>`, each include's `include
//! <field>`; an action's writes are `write <Entity>.<operation>`, and the
//! grid ends with what each refusal raises: the constraint and the
//! failure its `conflict:` arm names, the not-found failure, or the fault.
//! A transition whose `when:` can refuse a record shows the statement that
//! asks, under `when no row changed`, and a write policy limits the one
//! that asks whether policy refused the caller, under `when policy may
//! have refused` (area 9). A success prints nothing more, as
//! the design language's calm default asks; `--json` gives the same as
//! data.
//!
//! A query or a write of an entity kept in a D1 store shows the SQLite D1
//! is sent (chunk Q20): the same statements, translated as the D1 driver
//! translates them, each `?n` with its type and the type SQLite keeps it
//! as, and `"engine": "sqlite"`.

use std::path::PathBuf;

use jadpo_check::data::queries::{Include, IncludeKind, QueryModel, query_models};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::Kind;
use jadpo_graph::body::{Body, Expr, Node, SiteId};
use jadpo_plan::{CallablePlan, Decoded, Plan, QueryPlan, Raises, WriteSitePlan};
use jadpo_std::read::{IncludeRead, Select, Source, SqlType};
use jadpo_std::write::{WriteOp, WriteSource};
use jadpo_term::{Block, Json, Screen};

use crate::fmt::project_not_found;
use crate::run::{Call, Reply, quoted};
use crate::suggest::nearest;

pub fn sql(call: &Call) -> Reply {
    let explain = call.flag("--explain");
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_not_found("sql");
    };
    let loaded = jadpo_db::load(&root);
    let db = &loaded.db;
    let queries = query_models(db, loaded.project);
    let mut names: Vec<String> = queries.queries.iter().map(|q| q.name.clone()).collect();
    names.sort();
    let actions: Vec<String> = action_names(&root);
    let Some(name) = call.arguments.first() else {
        let reason = match (names.is_empty(), actions.is_empty()) {
            (true, true) => "It prints the statements a query or an action's writes send, and this project declares neither.".to_string(),
            _ => format!(
                "It prints the statements a query or an action's writes send; this project's queries are {}, and its actions {}.",
                listed(&names),
                listed(&actions)
            ),
        };
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_SQL_ARGUMENTS,
                "`jadpo sql` needs a query or an action",
            )
            .reason(reason)
            .next(match names.first().or(actions.first()) {
                Some(first) => format!("Name one, for example `jadpo sql {first}`"),
                None => "Declare a query in a domain's `queries/` folder".to_string(),
            }),
        );
    };
    let errors: Vec<Diagnostic> = jadpo_check::check(db, loaded.project);
    if !errors.is_empty() {
        return crate::migrate::blocked(&loaded, &cwd, errors, "sql not shown");
    }
    let root_shown = jadpo_db::shown_root(&cwd, &loaded.root);
    let Some(query) = queries.get(name) else {
        let plan = Plan::build(db, loaded.project);
        if let Some(action) = plan
            .callables()
            .iter()
            .find(|c| c.kind == Kind::Action && c.key.name() == name.as_str())
        {
            if explain {
                return Reply::failed(
                    Diagnostic::new(
                        &rule::CLI_SQL_ARGUMENTS,
                        format!("`--explain` plans a query, and `{name}` is an action"),
                    )
                    .reason(
                        "`--explain` shows PostgreSQL's plan for each statement a query sends; an action's writes each find their record by its key or a unique field, so there is no plan to choose.",
                    )
                    .next(format!("Run `jadpo sql {name}` to see its writes")),
                );
            }
            let file = jadpo_term::shown_path(root_shown.as_deref(), &action.file);
            return render_action(&plan, action, &file);
        }
        let diagnostic = Diagnostic::new(
            &rule::CLI_SQL_ARGUMENTS,
            format!("`{name}` isn't a query or an action"),
        );
        let all: Vec<&str> = names.iter().chain(&actions).map(String::as_str).collect();
        return Reply::failed(match nearest(name, all.iter().copied()) {
            Some(near) => diagnostic
                .reason(format!(
                    "This project declares no query or action called `{name}`. Did you mean `{near}`?"
                ))
                .next(format!("Run `jadpo sql {near}`")),
            None => diagnostic
                .reason(format!(
                    "This project declares no query or action called `{name}`; its queries are {}, and its actions {}.",
                    listed(&names),
                    listed(&actions)
                ))
                .next("Name one of the project's queries or actions"),
        });
    };
    let plan = Plan::build(db, loaded.project);
    // A query that checks always has a statement; without one the mistake
    // is Jadpo's, and its crash screen says so (area 14, "When Jadpo
    // itself fails").
    let Some(planned) = plan.query_named(name) else {
        panic!("query `{name}` checks, but no statement was made for it");
    };
    // A D1 store's query, as SQLite runs it (chunk Q20).
    let d1 = d1_tables(&plan, &planned.read.store);
    let on_d1;
    let planned = match &d1 {
        Some(tables) => {
            if explain {
                return Reply::failed(
                    Diagnostic::new(
                        &rule::CLI_SQL_ARGUMENTS,
                        format!("`--explain` plans PostgreSQL's statements, and `{name}` reads a D1 store"),
                    )
                    .reason(format!(
                        "`{}` is kept in the D1 store `{}`, and `--explain` shows the plan PostgreSQL chooses for a statement.",
                        query.entity, planned.read.store
                    ))
                    .next(format!("Run `jadpo sql {name}` to see the SQLite it sends")),
                );
            }
            let mut read = planned.clone();
            let mut selects = vec![&mut read.read.select];
            if let Some(decided) = read.read.decided.as_mut() {
                selects.push(&mut decided.select);
            }
            for select in selects {
                if let Err(problem) = on_sqlite_select(select, tables) {
                    return Reply::failed(untranslatable(name, &planned.read.store, &problem));
                }
            }
            on_d1 = read;
            &on_d1
        }
        None => planned,
    };
    // An entity kept in Redis is read with no SQL (chunk Q10).
    if let Some(redis) = &planned.read.redis {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_SQL_ARGUMENTS,
                format!("`{name}` reads `{}`, which is kept in Redis", redis.entity.entity),
            )
            .reason(format!(
                "`jadpo sql` shows the PostgreSQL a query sends, and `{}` is kept in the Redis connection `{}`, read by key with no SQL (Entities, stores and migrations, \"Entities in Redis\").",
                redis.entity.entity, redis.entity.store
            ))
            .next("Name a query of an entity kept in a database"),
        );
    }
    let line = jadpo_check::graph::graph(db, loaded.project)
        .get(&query.key)
        .and_then(|node| node.place.as_ref())
        .map_or(1, |place| place.lines.0);
    let file = jadpo_term::shown_path(root_shown.as_deref(), &query.path);
    let mut explained = Explained {
        sqlite: d1.is_some(),
        ..Explained::default()
    };
    if explain {
        match explain_query(&loaded, query, planned) {
            Ok(plans) => explained.plans = Some(plans.into()),
            Err(problem) => return Reply::failed(*problem),
        }
    }
    // Each column a page's cursor holds, by the field it is of: a field
    // kept in several columns holds one for each it sorts by (chunk Q1).
    let model = jadpo_check::data::data_model(db, loaded.project);
    let cursor: Vec<String> = query
        .order
        .iter()
        .flat_map(|order| {
            let parts = model
                .entity(&query.entity)
                .and_then(|entity| entity.fields.iter().find(|f| f.name == order.field))
                .and_then(|field| field.compound)
                .map_or(1, |entry| jadpo_sql::ordered_parts(entry).len());
            std::iter::repeat_n(order.field.clone(), parts)
        })
        .collect();
    render(
        query,
        planned,
        &format!("{file}:{line}"),
        &cursor,
        &mut explained,
    )
}

// --- `--explain` --------------------------------------------------------------------

/// PostgreSQL's plan for each statement, in the order they are shown,
/// when `--explain` asks for them.
#[derive(Default)]
struct Explained {
    plans: Option<std::collections::VecDeque<Vec<String>>>,
    /// Whether a plan has been shown, so what one is is said once.
    shown: bool,
    /// Whether the statements are SQLite's, a D1 store's (chunk Q20).
    sqlite: bool,
}

/// Each statement a query sends, with its parameters' types, in the order
/// they are shown: the query's, then each include's after the statement
/// it is included in.
fn statements_of(select: &Select, out: &mut Vec<(String, Vec<String>)>) {
    out.push((
        select.sql.clone(),
        select
            .params
            .iter()
            .map(|param| pg_type(param.ty))
            .collect(),
    ));
    for include in &select.includes {
        statements_of(&include.select, out);
    }
}

/// Plans each statement of `query` on a disposable database at the latest
/// migration, made as `jadpo test` makes one, from the server
/// `JADPO_TEST_DATABASE_URL` names or one started from PostgreSQL's own
/// tools; nothing is read from or written to the app's own database.
fn explain_query(
    loaded: &jadpo_db::Loaded,
    query: &QueryModel,
    planned: &QueryPlan,
) -> Result<Vec<Vec<String>>, Box<Diagnostic>> {
    let (db, project) = (&loaded.db, loaded.project);
    let variable = jadpo_test::postgres::DATABASE_URL_VARIABLE;
    let own_server = std::env::var(variable).is_ok_and(|url| !url.trim().is_empty());
    let unavailable = |why: String| {
        Box::new(
            Diagnostic::new(
                &rule::CLI_SQL_EXPLAIN_UNAVAILABLE,
                format!("`{}` couldn't be planned", query.name),
            )
            .reason(format!(
                "`--explain` plans each statement on a disposable PostgreSQL database at the latest migration, and {why}."
            ))
            .next(if own_server {
                format!(
                    "Start the server `{variable}` names, or unset it to use PostgreSQL's own tools, then run the command again"
                )
            } else {
                format!(
                    "Install PostgreSQL, or set `{variable}` to a server's admin URL, then run the command again"
                )
            }),
        )
    };
    let store = jadpo_check::data::data_model(db, project)
        .entity(&query.entity)
        .and_then(|entity| entity.store.clone())
        .unwrap_or_default();
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(db, project),
    );
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    if let Some(error) = databases.unavailable() {
        use jadpo_test::postgres::ServerError;
        return Err(unavailable(match error {
            ServerError::NotFound => {
                "PostgreSQL's tools aren't installed where it looks for them".to_string()
            }
            ServerError::Failed { detail, .. } if detail.trim() == "Unavailable" => {
                "its server couldn't be reached".to_string()
            }
            ServerError::Failed { step, detail } => format!(
                "{step} failed: {}",
                detail
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches('.')
            ),
        }));
    }
    let copy = databases
        .acquire()
        .map_err(|error| unavailable(format!("none could be made: {error}")))?;
    let Some((_, url)) = copy.stores.get(&store).cloned() else {
        databases.release(copy, false);
        return Err(unavailable(format!(
            "the store `{store}` has no migrations to make it from"
        )));
    };
    let mut statements = Vec::new();
    // An aggregate's records come before its totals (chunk Q4).
    if let Some(decided) = &planned.read.decided {
        statements_of(&decided.select, &mut statements);
    }
    statements_of(&planned.read.select, &mut statements);
    let result = (|| {
        let runtime = jadpo_host_native::Runtime::new()
            .map_err(|error| unavailable(format!("it couldn't be reached: {error}")))?;
        let database = jadpo_host_native::postgres(&url)
            .map_err(|error| unavailable(format!("it couldn't be reached: {error:?}")))?;
        statements
            .iter()
            .map(|(sql, types)| {
                runtime
                    .block_on(database.explain(sql, types))
                    .map_err(|error| unavailable(format!("PostgreSQL refused it: {error:?}")))
            })
            .collect::<Result<Vec<_>, _>>()
    })();
    databases.release(copy, false);
    result
}

/// Names as a list for a sentence: "`a` and `b`", or "none".
fn listed(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_string()
    } else {
        crate::run::both(&quoted(names))
    }
}

// --- an action's writes -----------------------------------------------------------

/// The statements an action's writes send, as a screen and as data.
fn render_action(plan: &Plan, action: &CallablePlan, file: &str) -> Reply {
    let text = plan.text(&action.file).unwrap_or_default();
    let mut writes: Vec<(SiteId, WriteSitePlan)> = action
        .sites
        .iter()
        .enumerate()
        .filter_map(|(at, site)| match &site.decoded {
            Decoded::Write { plan: Some(id), .. } => {
                Some((SiteId(at as u32), plan.write(*id)?.clone()))
            }
            _ => None,
        })
        // A write of an entity kept in Redis sends no SQL (chunk Q10).
        .filter(|(_, write)| write.plan.redis.is_none())
        .collect();
    let name = action.key.name().to_string();
    // The writes of an entity kept in a D1 store, as SQLite runs them
    // (chunk Q20).
    let mut sqlite = false;
    for (_, write) in &mut writes {
        let Some(tables) = d1_tables(plan, &write.plan.store) else {
            continue;
        };
        sqlite = true;
        if let Err(problem) = on_sqlite_write(&mut write.plan, tables) {
            return Reply::failed(untranslatable(&name, &write.plan.store, &problem));
        }
    }
    if writes.is_empty() {
        return Reply::failed(
            Diagnostic::new(&rule::CLI_SQL_ARGUMENTS, format!("`{name}` writes nothing"))
                .reason(format!(
                    "`jadpo sql` shows the statements an action's writes send, and `{name}` has no `create`, `update`, `delete` or transition; the queries it calls are shown by name."
                ))
                .next("Name a query, or an action that writes"),
        );
    }
    let mut screen = Screen::new();
    let mut statements = Vec::new();
    let count = writes.len();
    for (i, (site, write)) in writes.iter().enumerate() {
        let body = action.body.as_ref();
        let found = body.site(*site);
        let Node::Expr(Expr::Write {
            entity,
            op,
            transition,
            by_id,
            conflicts,
            erase,
            ..
        }) = &found.node
        else {
            continue;
        };
        let entity = entity.name().to_string();
        let operation = match transition {
            Some(key) => key.name().to_string(),
            None if *erase => format!("{entity}.erase"),
            None => format!("{entity}.{}", op.word()),
        };
        let target = if *by_id {
            format!("the {entity} with that id")
        } else {
            format!("the {entity} loaded earlier")
        };
        let does = match (op, transition) {
            // A person's erasure (area 15; chunk P3).
            _ if *erase => {
                format!("erases {target}, deleting, anonymising or keeping each record of theirs")
            }
            (WriteOp::Create, _) => format!("creates a {entity}"),
            (WriteOp::Delete, Some(_)) => {
                format!("runs {operation} on {target}, which keeps the record")
            }
            (_, Some(_)) => format!("runs {operation} on {target}"),
            (WriteOp::Update, None) => format!("updates {target}"),
            (WriteOp::Delete, None) => format!("removes {target}"),
        };
        let inputs = |source: &WriteSource| input_name(source, write, body, text);
        let mut fields = vec![
            ("writes".to_string(), does),
            ("file".to_string(), format!("{file}:{}", found.line)),
        ];
        if i == 0 {
            fields.push((
                "sends".to_string(),
                if count == 1 {
                    "1 statement".to_string()
                } else {
                    format!("{count} statements, one for each write")
                },
            ));
        }
        let mut params = Vec::new();
        for (n, param) in write.plan.params.iter().enumerate() {
            let source = inputs(&param.source);
            let ty = param_type(param.ty, sqlite);
            fields.push((param_label(n, sqlite), format!("{source} · {ty}")));
            params.push(param_json(n, &source, &ty, sqlite));
        }
        let mut refusals = Vec::new();
        for refusal in &write.plan.refusals {
            let constraint = &refusal.constraint;
            let raises = match &refusal.raises {
                Raises::Arm(at) => conflicts.get(*at as usize).map_or_else(
                    || "the failure its arm names".to_string(),
                    // A rule of a value worked out from stored fields is
                    // mapped where `set:` gives it (chunk Q2b).
                    |arm| match arm.stored {
                        Some(_) => format!("{}, mapped in set:", arm.failure.written()),
                        None => format!("{}, mapped in conflict:", arm.failure.written()),
                    },
                ),
                Raises::NotFound(missing) => plan
                    .failure(missing.failure)
                    .map_or_else(|| "not found".to_string(), |f| f.name.clone()),
                Raises::Gone(what) => format!("a fault: {what}"),
            };
            let shown = match constraint.strip_prefix("when: ") {
                Some(rule) => format!("when: of {rule} → {raises}"),
                None => format!("{constraint} → {raises}"),
            };
            fields.push(("refused".to_string(), shown));
            refusals.push(jadpo_term::Json::object([
                ("constraint", constraint.as_str().into()),
                ("raises", raises.into()),
            ]));
        }
        let not_found = write
            .plan
            .missing
            .as_ref()
            .and_then(|missing| plan.failure(missing.failure))
            .map(|failure| failure.name.clone());
        if let Some(failure) = &not_found {
            fields.push(("no row".to_string(), failure.clone()));
        }
        if write.plan.policy == Some(jadpo_std::write::PolicyRefusal::Create) {
            fields.push((
                "no row".to_string(),
                "policy refused the caller → not_permitted".to_string(),
            ));
        }
        let heading = format!("write {operation}");
        screen.push(Block::section(heading.clone(), write.plan.sql.lines()));
        screen.push(Block::fields(fields));
        let mut statement = vec![
            ("for", heading.as_str().into()),
            ("line", i64::from(found.line).into()),
            ("sql", write.plan.sql.as_str().into()),
            ("params", Json::array(params)),
            ("refusals", Json::array(refusals)),
        ];
        if let Some(failure) = &not_found {
            statement.push(("noRow", failure.as_str().into()));
        }
        if let Some(guard) = &write.plan.guard {
            let refused = write
                .plan
                .refusals
                .iter()
                .find(|refusal| refusal.constraint.starts_with("when: "))
                .and_then(|refusal| match refusal.raises {
                    Raises::Arm(at) => conflicts.get(at as usize),
                    _ => None,
                })
                .map_or_else(String::new, |arm| format!(" → {}", arm.failure.written()));
            let mut asked = if guard.rules.is_empty() {
                vec![(
                    "then".to_string(),
                    format!("a row means the record is there, so when: refused it{refused}"),
                )]
            } else {
                // Which rule of a value worked out from stored fields
                // refused it, a column each (chunk Q2b).
                let mut asked = vec![(
                    "then".to_string(),
                    "the first rule a row says doesn't hold refused it; a row where every rule holds changed since, so the action runs again".to_string(),
                )];
                for (n, at) in guard.rules.iter().enumerate() {
                    let Some(refusal) = write.plan.refusals.get(*at as usize) else {
                        continue;
                    };
                    let raises = match refusal.raises {
                        Raises::Arm(arm) => {
                            conflicts.get(arm as usize).map_or_else(String::new, |arm| {
                                format!(" → {}", arm.failure.written())
                            })
                        }
                        _ => String::new(),
                    };
                    asked.push((
                        format!("column {}", n + 1),
                        format!("{}{raises}", refusal.constraint),
                    ));
                }
                asked
            };
            let mut guard_params = Vec::new();
            for (n, param) in guard.params.iter().enumerate() {
                let source = inputs(&param.source);
                let ty = param_type(param.ty, sqlite);
                asked.push((param_label(n, sqlite), format!("{source} · {ty}")));
                guard_params.push(param_json(n, &source, &ty, sqlite));
            }
            screen.push(Block::section("when no row changed", guard.sql.lines()));
            screen.push(Block::fields(asked));
            statement.push((
                "whenNoRowChanged",
                Json::object([
                    ("sql", guard.sql.as_str().into()),
                    ("params", Json::array(guard_params)),
                ]),
            ));
        }
        if let Some(jadpo_std::write::PolicyRefusal::Probe {
            sql,
            params,
            fields: field_probe,
        }) = &write.plan.policy
        {
            let then = match &not_found {
                Some(failure) => format!(
                    "a row means policy refused the caller → {failure}, logged as concealed"
                ),
                None => "a row means policy refused the caller → not_permitted".to_string(),
            };
            let mut asked = vec![("then".to_string(), then)];
            let mut probe_params = Vec::new();
            for (n, param) in params.iter().enumerate() {
                let source = inputs(&param.source);
                let ty = param_type(param.ty, sqlite);
                asked.push((param_label(n, sqlite), format!("{source} · {ty}")));
                probe_params.push(param_json(n, &source, &ty, sqlite));
            }
            screen.push(Block::section("when policy may have refused", sql.lines()));
            screen.push(Block::fields(asked));
            statement.push((
                "whenPolicyMayHaveRefused",
                Json::object([
                    ("sql", sql.as_str().into()),
                    ("params", Json::array(probe_params)),
                ]),
            ));
            if let Some(probe) = field_probe {
                // A reference into another tenant refuses it the same way
                // (area 9, "References stay inside the tenant").
                let refused_by = if write.plan.kept_in_tenant {
                    "a field's own policy or a reference into another tenant"
                } else {
                    "a field's own policy"
                };
                let mut asked = vec![(
                    "then".to_string(),
                    format!(
                        "a row means the record's grants let the caller in, so {refused_by} refused them → not_permitted"
                    ),
                )];
                let mut probe_params = Vec::new();
                for (n, param) in probe.params.iter().enumerate() {
                    let source = inputs(&param.source);
                    let ty = param_type(param.ty, sqlite);
                    asked.push((param_label(n, sqlite), format!("{source} · {ty}")));
                    probe_params.push(param_json(n, &source, &ty, sqlite));
                }
                screen.push(Block::section(
                    "when a field may have refused",
                    probe.sql.lines(),
                ));
                screen.push(Block::fields(asked));
                statement.push((
                    "whenAFieldMayHaveRefused",
                    Json::object([
                        ("sql", probe.sql.as_str().into()),
                        ("params", Json::array(probe_params)),
                    ]),
                ));
            }
        }
        statements.push(Json::object(statement));
    }
    let data = Json::object([
        ("action", name.as_str().into()),
        ("file", action.file.as_str().into()),
        ("engine", engine(sqlite).into()),
        ("statements", Json::array(statements)),
    ]);
    Reply::screen(screen, data)
}

fn param_json(n: usize, source: &str, ty: &str, sqlite: bool) -> Json {
    Json::object([
        ("name", param_label(n, sqlite).into()),
        ("from", source.into()),
        ("type", ty.into()),
    ])
}

/// Where a write's parameter comes from, as the action writes it.
fn input_name(source: &WriteSource, write: &WriteSitePlan, body: &Body, text: &str) -> String {
    let input = |at: u32| {
        write
            .inputs
            .get(at as usize)
            .map(|(site, _)| {
                let site = body.site(*site);
                text.get(site.start as usize..site.end as usize)
                    .unwrap_or("?")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_else(|| "?".to_string())
    };
    match source {
        WriteSource::Input(at) => input(*at),
        WriteSource::Field { input: at, field } => format!("{}.{field}", input(*at)),
        WriteSource::Supplied { input: at, field } => {
            format!("whether {} supplies {field}", input(*at))
        }
        WriteSource::AnySupplied { input: at, fields } => format!(
            "whether {} supplies any of {}",
            input(*at),
            fields.join(", ")
        ),
        WriteSource::NewId => "a new identity".to_string(),
        WriteSource::Now => "clock.now".to_string(),
        WriteSource::Caller(part) => caller(*part),
        WriteSource::Part { of, index } => {
            format!(
                "part {} of {}",
                index + 1,
                input_name(of, write, body, text)
            )
        }
        // A JSON-held value, sent as its JSON (chunk 5.5w2b).
        WriteSource::Json { of, .. } => {
            format!("{} as JSON", input_name(of, write, body, text))
        }
        WriteSource::Stored(value) | WriteSource::StoredVariant(value) => stored(value),
        // A variant, by the name it was born with (area 5).
        WriteSource::Variant { of, .. } => {
            format!("{} by its born name", input_name(of, write, body, text))
        }
        // A sealed field's value, never readable in the statement (chunk
        // P9).
        WriteSource::Sealed { of, .. } => {
            format!("{} sealed", input_name(of, write, body, text))
        }
    }
}

/// How a literal or an enum value bound as a parameter reads: as SQL text
/// writes the value the storage codec made (chunk 5.5w3b).
fn stored(value: &jadpo_std::SqlValue) -> String {
    jadpo_sql::literal::sql(value).unwrap_or_else(|| "a literal".to_string())
}

/// A literal or an enum value a statement lays out when it runs (chunk
/// Q1), as source writes it.
fn constant_shown(constant: &jadpo_std::Constant) -> String {
    use jadpo_std::Constant;
    match constant {
        Constant::Text(text) | Constant::Standard { text, .. } => format!("{text:?}"),
        Constant::Variant { ty, name, .. } => format!("{ty}.{name}"),
        Constant::Int(n) => n.to_string(),
        Constant::Bool(flag) => flag.to_string(),
        _ => "a literal".to_string(),
    }
}

/// How a caller parameter of a statement's policy reads (area 9).
fn caller(part: jadpo_std::policy::CallerPart) -> String {
    use jadpo_std::policy::CallerPart;
    match part {
        CallerPart::User => "the signed-in user's id, or none",
        CallerPart::Service => "the signed-in service's id, or none",
        CallerPart::Signed => "whether anyone is signed in",
        CallerPart::System => "whether a schedule or a subscriber runs it",
        CallerPart::SystemTenant => {
            "the tenant a subscriber's event or a batch's saved id names, or none"
        }
        CallerPart::SignInMethod => "the way the caller's session was started, or none",
        CallerPart::MultiFactor => "whether the caller's session proved a second factor",
        CallerPart::Scopes => "the scopes a narrowed token carries, or none for any other caller",
    }
    .to_string()
}

/// The names of the actions in the project at `root`: each action is its
/// file in a domain's `actions/` folder.
fn action_names(root: &std::path::Path) -> Vec<String> {
    names_in(root, "actions")
}

/// The statements, as a screen and as data.
fn render(
    query: &QueryModel,
    plan: &QueryPlan,
    place: &str,
    cursor: &[String],
    explained: &mut Explained,
) -> Reply {
    let mut screen = Screen::new();
    let mut statements = Vec::new();
    let count = 1 + count_includes(&plan.read.select.includes);
    let what = match query.cardinality.word() {
        "one" => format!("one {}", query.element.ty),
        "optional" => format!("at most one {}", query.element.ty),
        // A nearest-neighbour query's records, each with its distance
        // (area 21, chunk 5.5v1b).
        "list" if query.nearest.is_some() => format!("a list of Nearest<{}>", query.element.ty),
        // A map layer's features (chunk 5.5u8).
        "list" if query.geometry.is_some() => format!(
            "a map layer, each feature's geometry its {} and properties a {}",
            query.geometry.as_deref().unwrap_or_default(),
            query.element.ty
        ),
        "list" => format!("a list of {}", query.element.ty),
        _ => format!("a page of {}", query.element.ty),
    };
    let sqlite = explained.sqlite;
    let names = Names {
        query,
        include: None,
        cursor,
        sqlite,
    };
    let mut fields = vec![
        ("reads".to_string(), format!("{}, {what}", query.entity)),
        ("file".to_string(), place.to_string()),
        (
            "sends".to_string(),
            if plan.read.decided.is_some() {
                // An aggregate with `geo.` conditions (chunk Q4).
                "2 statements: this one, then the totals of the records the code keeps".to_string()
            } else if count == 1 {
                "1 statement".to_string()
            } else {
                format!("{count} statements: this one, and one for each include")
            },
        ),
    ];
    // What runs first in its transaction: pgvector's search settings.
    for setting in &plan.read.settings {
        fields.push(("first".to_string(), setting.clone()));
    }
    // An aggregate with `geo.` conditions (chunk Q4): its records first,
    // decided in code, then the totals of those kept.
    if let Some(decided) = &plan.read.decided {
        fields.push(("then".to_string(), then(&decided.recheck)));
        statement(
            &mut screen,
            &mut statements,
            format!("query {}", query.name),
            fields,
            &decided.select,
            &names,
            explained,
        );
        statement(
            &mut screen,
            &mut statements,
            "totals".to_string(),
            vec![(
                "counts".to_string(),
                "the records the code kept, by their id".to_string(),
            )],
            &plan.read.select,
            &names,
            explained,
        );
    } else {
        if let Some(recheck) = &plan.read.recheck {
            fields.push(("then".to_string(), then(recheck)));
        }
        statement(
            &mut screen,
            &mut statements,
            format!("query {}", query.name),
            fields,
            &plan.read.select,
            &names,
            explained,
        );
    }
    includes(
        &mut screen,
        &mut statements,
        query,
        &query.includes,
        &plan.read.select.includes,
        &query.entity,
        explained,
    );
    let data = Json::object([
        ("query", query.name.as_str().into()),
        ("file", query.path.as_str().into()),
        ("entity", query.entity.as_str().into()),
        ("cardinality", query.cardinality.word().into()),
        ("engine", engine(sqlite).into()),
        (
            "settings",
            Json::array(
                plan.read
                    .settings
                    .iter()
                    .map(|s| Json::from(s.as_str()))
                    .collect::<Vec<Json>>(),
            ),
        ),
        ("statements", Json::array(statements)),
    ]);
    Reply::screen(screen, data)
}

/// What the runtime works out again on the rows a statement found (chunk
/// 6.3b; area 20, chunk 5.5u5), named by its operations.
fn then(recheck: &jadpo_std::read::Recheck) -> String {
    let operation = |op: jadpo_std::Op| {
        jadpo_std::OPERATIONS
            .iter()
            .find(|operation| operation.op == op)
            .map(|operation| (operation.namespace, operation.name))
    };
    let mut then = Vec::new();
    if !recheck.checks.is_empty() {
        let mut namespaces: Vec<String> = Vec::new();
        for check in &recheck.checks {
            // A search inside text is named whole; the `geo.` tests by
            // their namespace.
            let named = match operation(check.op) {
                Some(("text", name)) => format!("`text.{name}`"),
                Some((namespace, _)) => format!("`{namespace}.`"),
                None => continue,
            };
            if !namespaces.contains(&named) {
                namespaces.push(named);
            }
        }
        then.push(format!(
            "each row is held to its {} conditions in Jadpo's own code",
            namespaces.join(" and ")
        ));
    }
    if let Some((namespace, name)) = recheck
        .order
        .as_ref()
        .and_then(|order| operation(order.key.op))
    {
        then.push(format!(
            "sorted by `{namespace}.{name}` as the code works it out, then `id`"
        ));
    }
    then.join("; ")
}

fn count_includes(includes: &[IncludeRead]) -> usize {
    includes
        .iter()
        .map(|include| 1 + count_includes(&include.select.includes))
        .sum()
}

fn includes(
    screen: &mut Screen,
    statements: &mut Vec<Json>,
    query: &QueryModel,
    model: &[Include],
    plans: &[IncludeRead],
    host: &str,
    explained: &mut Explained,
) {
    for (include, plan) in model.iter().zip(plans) {
        let follows = match include.kind {
            IncludeKind::Parent => format!(
                "{host}.{}, the {} it points at",
                include.via, include.entity
            ),
            IncludeKind::Children => format!(
                "{}.{}, each {host}'s list of {} records",
                include.entity, include.via, include.entity
            ),
            IncludeKind::Child => format!(
                "{}.{}, at most one for each {host}",
                include.entity, include.via
            ),
        };
        let keys = match include.kind {
            IncludeKind::Parent => format!("each {host}'s {}", include.via),
            IncludeKind::Children | IncludeKind::Child => format!("each {host}'s id"),
        };
        let names = Names {
            query,
            include: Some(&keys),
            cursor: &[],
            sqlite: explained.sqlite,
        };
        let mut fields = vec![("follows".to_string(), follows)];
        // Its records rechecked in code (chunk Q4).
        if let Some(recheck) = &plan.recheck {
            fields.push(("then".to_string(), then(recheck)));
        }
        statement(
            screen,
            statements,
            format!("include {}", include.name),
            fields,
            &plan.select,
            &names,
            explained,
        );
        self::includes(
            screen,
            statements,
            query,
            &include.includes,
            &plan.select.includes,
            &include.entity,
            explained,
        );
    }
}

/// How a parameter's source reads.
struct Names<'a> {
    query: &'a QueryModel,
    /// For an include: what its keys are.
    include: Option<&'a str>,
    /// The field each column of a page's cursor is of.
    cursor: &'a [String],
    /// Whether its parameters are SQLite's `?n` (chunk Q20).
    sqlite: bool,
}

impl Names<'_> {
    fn source(&self, source: &Source) -> String {
        match source {
            Source::Arg { index, path } => {
                let name = self
                    .query
                    .params
                    .get(*index as usize)
                    .map_or("?", |(name, _)| name.as_str());
                std::iter::once(name)
                    .chain(path.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join(".")
            }
            Source::Now => "clock.now".to_string(),
            Source::Caller(part) => caller(*part),
            Source::Keys => self.include.unwrap_or("the keys").to_string(),
            Source::Cursor(i) => {
                // A search's ranked page continues after a rank and an `id`
                // (area 16, chunk B12).
                let ranked = self.query.order.is_empty()
                    && !jadpo_check::data::queries::searches(&self.query.filter).is_empty();
                let field = match (ranked, *i) {
                    (true, 0) => "rank",
                    (true, _) => "id",
                    (false, i) => self.cursor.get(i as usize).map_or("?", String::as_str),
                };
                format!("after: the cursor's {field}, or none")
            }
            Source::SizePlusOne => "the page size + 1, to see if more follow".to_string(),
            Source::Stored(value) | Source::StoredVariant(value) => stored(value),
            Source::Fetch => {
                "as many rows as it keeps, more if the code's recheck leaves it short".to_string()
            }
            Source::Kept => "the ids of the records the code kept".to_string(),
            Source::SearchIds => "the ids of the records the engine found, best first".to_string(),
            Source::Envelope { index, path, part } => {
                let bounds = self.source(&Source::Arg {
                    index: *index,
                    path: path.clone(),
                });
                let side = match part {
                    jadpo_std::read::EnvelopePart::FirstWest => "the first envelope's west",
                    jadpo_std::read::EnvelopePart::FirstEast => "the first envelope's east",
                    jadpo_std::read::EnvelopePart::SecondWest => "the second envelope's west",
                    jadpo_std::read::EnvelopePart::SecondEast => "the second envelope's east",
                };
                format!("{side}, from {bounds}")
            }
            Source::DistanceBound {
                index,
                path,
                strict,
            } => {
                let bound = self.source(&Source::Arg {
                    index: *index,
                    path: path.clone(),
                });
                let below = if *strict { "below" } else { "at most" };
                format!("the largest double whose decimal is {below} {bound}")
            }
            Source::SearchPhrase { index, path } => {
                let phrase = self.source(&Source::Arg {
                    index: *index,
                    path: path.clone(),
                });
                format!("{phrase}, its `or` a word")
            }
            Source::Substring { index, path } => {
                let text = self.source(&Source::Arg {
                    index: *index,
                    path: path.clone(),
                });
                format!("{text}, as a pattern found anywhere, ignoring case")
            }
            Source::Constant(constant) => constant_shown(constant),
            // A value laid out as the field it is compared with keeps it
            // (chunk Q1).
            Source::Laid { of, laying } => {
                let of = self.source(of);
                match laying {
                    jadpo_std::read::Laying::Part(at) => format!("{of}, its column {}", at + 1),
                    jadpo_std::read::Laying::Json(_) => format!("{of}, as its JSON"),
                    jadpo_std::read::Laying::Given => format!("whether {of} is given"),
                    jadpo_std::read::Laying::Variant(_) => format!("{of}, by its born name"),
                }
            }
        }
    }
}

fn statement(
    screen: &mut Screen,
    statements: &mut Vec<Json>,
    heading: String,
    mut fields: Vec<(String, String)>,
    select: &Select,
    names: &Names<'_>,
    explained: &mut Explained,
) {
    screen.push(Block::section(heading.clone(), select.sql.lines()));
    let mut params = Vec::new();
    for (i, param) in select.params.iter().enumerate() {
        let source = names.source(&param.source);
        let ty = param_type(param.ty, names.sqlite);
        let label = param_label(i, names.sqlite);
        fields.push((label.clone(), format!("{source} · {ty}")));
        params.push(Json::object([
            ("name", label.into()),
            ("from", source.into()),
            ("type", ty.into()),
        ]));
    }
    let plan = explained.plans.as_mut().and_then(|plans| plans.pop_front());
    if plan.is_some() {
        fields.push((
            "plan".to_string(),
            if explained.shown {
                "PostgreSQL's generic plan, below".to_string()
            } else {
                "PostgreSQL's generic plan, for any values, on an empty database at the latest migration, below".to_string()
            },
        ));
        explained.shown = true;
    }
    screen.push(Block::fields(fields));
    if let Some(plan) = &plan {
        screen.push(Block::section("", plan.iter().map(String::as_str)));
    }
    let mut entry = vec![
        ("for", heading.into()),
        ("sql", select.sql.as_str().into()),
        ("params", Json::array(params)),
    ];
    if let Some(plan) = plan {
        entry.push((
            "plan",
            Json::array(plan.into_iter().map(Json::from).collect::<Vec<Json>>()),
        ));
    }
    statements.push(Json::object(entry));
}

/// The tables of `store` when it is a D1 store, whose statements are shown
/// as SQLite runs them (chunk Q20).
fn d1_tables<'a>(plan: &'a Plan, store: &str) -> Option<&'a jadpo_std::sqlite::Tables> {
    plan.connections()
        .iter()
        .find(|connection| connection.name == store)
        .and_then(|connection| match &connection.driver {
            jadpo_std::connections::ConnectionDriver::D1 { tables } => Some(tables),
            _ => None,
        })
}

/// What sends the statements, in `--json`.
fn engine(sqlite: bool) -> &'static str {
    if sqlite { "sqlite" } else { "postgres" }
}

/// The `n`th parameter, from 0, as the statement numbers it: `$1` for
/// PostgreSQL, `?1` for SQLite.
fn param_label(n: usize, sqlite: bool) -> String {
    format!("{}{}", if sqlite { '?' } else { '$' }, n + 1)
}

/// A parameter's type, and on SQLite the type it is kept as when that
/// differs: `uuid as TEXT`.
fn param_type(ty: SqlType, sqlite: bool) -> String {
    let named = pg_type(ty);
    if !sqlite {
        return named;
    }
    let kept = jadpo_std::sqlite::declared(ty);
    if named.eq_ignore_ascii_case(kept) {
        kept.to_string()
    } else {
        format!("{named} as {kept}")
    }
}

/// `select` and its includes' statements, as the D1 driver translates them.
fn on_sqlite_select(
    select: &mut Select,
    tables: &jadpo_std::sqlite::Tables,
) -> Result<(), jadpo_std::sqlite::Untranslatable> {
    select.sql = jadpo_std::sqlite::translate(&select.sql, tables)?.sql;
    for include in &mut select.includes {
        on_sqlite_select(&mut include.select, tables)?;
    }
    Ok(())
}

/// A write's statements, as the D1 driver translates them: the write's,
/// with any it takes apart from it, and what it asks when no row changed
/// or policy may have refused.
fn on_sqlite_write(
    write: &mut jadpo_std::write::WritePlan,
    tables: &jadpo_std::sqlite::Tables,
) -> Result<(), jadpo_std::sqlite::Untranslatable> {
    let translate = |sql: &mut String| -> Result<(), jadpo_std::sqlite::Untranslatable> {
        *sql = jadpo_std::sqlite::translate(sql, tables)?.sql;
        Ok(())
    };
    // A delete taken apart from what goes with it shows each step it
    // sends after it, and the read that finds the records it reaches
    // (chunk Q20e).
    let statement = jadpo_std::sqlite::translate(&write.sql, tables)?;
    write.sql = match &statement.apart {
        Some(apart) => std::iter::once(&statement.sql)
            .chain(apart.reached.iter())
            .chain(apart.then.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join(";\n"),
        None => statement.sql,
    };
    if let Some(guard) = write.guard.as_mut() {
        translate(&mut guard.sql)?;
    }
    if let Some(jadpo_std::write::PolicyRefusal::Probe { sql, fields, .. }) = write.policy.as_mut()
    {
        translate(sql)?;
        if let Some(fields) = fields.as_mut() {
            translate(&mut fields.sql)?;
        }
    }
    Ok(())
}

/// Each query and action reading or writing a store on D1 that needs a
/// statement SQLite has no form of, as `jadpo check` reports it once the
/// project has no other error (area 5, "Actions on D1"; chunk Q20b): its
/// statements are worked out with the plan, so the checker alone can't
/// tell. A write is held to its preview too, since an action's writes are
/// read before they go in its batch.
pub(crate) fn sqlite_unsupported(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    graph: &jadpo_graph::Graph,
) -> Vec<Diagnostic> {
    let connections = jadpo_check::data::connections(db, project);
    if !connections
        .declared
        .iter()
        .any(|(_, kind)| *kind == jadpo_check::data::ConnectionKind::D1)
    {
        return Vec::new();
    }
    let plan = Plan::build(db, project);
    let mut out = Vec::new();
    for query in plan.queries() {
        let Some(tables) = d1_tables(&plan, &query.read.store) else {
            continue;
        };
        let mut read = query.read.clone();
        let mut selects = vec![&mut read.select];
        if let Some(decided) = read.decided.as_mut() {
            selects.push(&mut decided.select);
        }
        let refused = selects
            .into_iter()
            .find_map(|select| on_sqlite_select(select, tables).err());
        if let Some(problem) = refused
            && let Some(place) = graph.get(&query.key).and_then(|node| node.place.clone())
        {
            out.push(d1_refused(
                &query.name,
                "reads",
                &query.read.store,
                &problem,
                Span::new(&place.file, place.start, place.end),
                "the query",
            ));
        }
    }
    for callable in plan.callables() {
        for (at, site) in callable.sites.iter().enumerate() {
            let Decoded::Write { plan: Some(id), .. } = &site.decoded else {
                continue;
            };
            let Some(write) = plan.write(*id) else {
                continue;
            };
            if write.plan.redis.is_some() {
                continue;
            }
            let Some(tables) = d1_tables(&plan, &write.plan.store) else {
                continue;
            };
            let mut written = write.plan.clone();
            let mut refused = on_sqlite_write(&mut written, tables).err();
            if refused.is_none() && callable.kind == jadpo_graph::Kind::Action {
                refused = jadpo_std::sqlite::translate(&write.plan.sql, tables)
                    .ok()
                    .and_then(|statement| statement.preview)
                    .and_then(Result::err);
            }
            if let Some(problem) = refused {
                let body_site = callable.body.site(SiteId(at as u32));
                out.push(d1_refused(
                    callable.key.name(),
                    "writes",
                    &write.plan.store,
                    &problem,
                    Span::new(&callable.file, body_site.start, body_site.end),
                    "the write",
                ));
            }
        }
    }
    out
}

/// The error for `name`, which `does` (reads or writes) D1 store `store`
/// with a statement SQLite can't run, `problem`.
fn d1_refused(
    name: &str,
    does: &str,
    store: &str,
    problem: &jadpo_std::sqlite::Untranslatable,
    span: Span,
    label: &str,
) -> Diagnostic {
    Diagnostic::new(
        &rule::DATA_SQLITE_UNSUPPORTED,
        format!("`{name}` {does} the D1 store `{store}` with a statement SQLite can't run"),
    )
    .at(span, label)
    .reason(format!(
        "A D1 store runs the statements a PostgreSQL store runs, translated to SQLite, and {problem}."
    ))
    .next(format!(
        "Keep these records in a store with `driver: Driver.postgres`, or change `{name}` to do without it"
    ))
}

/// A statement of `name`'s the translation can't write for SQLite.
fn untranslatable(
    name: &str,
    store: &str,
    problem: &jadpo_std::sqlite::Untranslatable,
) -> Diagnostic {
    Diagnostic::new(
        &rule::CLI_SQL_ARGUMENTS,
        format!("`{name}` sends a statement D1 can't run"),
    )
    .reason(format!(
        "`{name}` reads or writes the D1 store `{store}`, and SQLite has no form Jadpo writes of its statement: {problem}."
    ))
    .next(format!(
        "Keep its records in a connection with `driver: Driver.postgres`, or change `{name}`"
    ))
}

/// A parameter's type as PostgreSQL names it.
fn pg_type(ty: SqlType) -> String {
    match ty {
        SqlType::Bool => "boolean".into(),
        SqlType::Int2 => "smallint".into(),
        SqlType::Int4 => "integer".into(),
        SqlType::Int8 => "bigint".into(),
        SqlType::Numeric => "numeric".into(),
        SqlType::Text => "text".into(),
        SqlType::Bytes => "bytea".into(),
        SqlType::Uuid => "uuid".into(),
        SqlType::Timestamp => "timestamptz".into(),
        SqlType::Date => "date".into(),
        SqlType::Time => "time".into(),
        SqlType::LocalTimestamp => "timestamp".into(),
        SqlType::Json => "jsonb".into(),
        SqlType::Vector => "vector".into(),
        SqlType::Geography => "geography".into(),
        SqlType::Float8 => "double precision".into(),
        SqlType::Array(inner) => format!("{}[]", pg_type(*inner)),
        SqlType::Range(inner) => match inner {
            SqlType::Date => "daterange".into(),
            SqlType::Timestamp => "tstzrange".into(),
            SqlType::Numeric => "numrange".into(),
            _ => "int8range".into(),
        },
    }
}

/// The names of the queries and actions in the project around `cwd`, for
/// Tab completion of `jadpo sql`.
pub fn query_and_action_names(cwd: &std::path::Path) -> Vec<(String, &'static str)> {
    let Some(root) = jadpo_db::find_root(cwd) else {
        return Vec::new();
    };
    let mut out: Vec<(String, &'static str)> = names_in(&root, "queries")
        .into_iter()
        .map(|name| (name, "Query"))
        .collect();
    out.extend(
        names_in(&root, "actions")
            .into_iter()
            .map(|name| (name, "Action")),
    );
    out.sort();
    out
}

/// The declarations in each domain's `folder`, by file name.
pub(crate) fn names_in(root: &std::path::Path, folder: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(domains) = std::fs::read_dir(root.join("domains")) else {
        return out;
    };
    for domain in domains.filter_map(Result::ok) {
        let Ok(files) = std::fs::read_dir(domain.path().join(folder)) else {
            continue;
        };
        for file in files.filter_map(Result::ok) {
            let name = file.file_name().to_string_lossy().to_string();
            if let Some(stem) = name.strip_suffix(".jadpo")
                && !stem.ends_with(".test")
            {
                out.push(stem.to_string());
            }
        }
    }
    out.sort();
    out
}
