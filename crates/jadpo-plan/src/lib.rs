//! The plan (docs/compiler-runtime.md §2.1 and §2.5): what both executors
//! need besides control flow, read from a checked project once. The
//! interpreter consumes it now; the code generator writes Rust from the
//! same plan in Phase 8, so nothing semantic lives in only one executor.
//!
//! - Callables are numbered ([`Plan::callables`]), each with its typed
//!   body, the label a frame names it by, its file and line, and every
//!   site decoded ([`SitePlan`]): the frame table compiled code holds as a
//!   static array and the interpreter turns into the runtime's `Places`;
//!   an action or fixture also carries the [`Isolation`] its transaction
//!   begins at, decided from the graph (area 6, chunk 3.7).
//! - [`Types`]: type plans (declared field order, validator chains, field
//!   defaults, set and list kinds, variants' places in their enum) and
//!   failure shapes (client and internal sections, codes, kinds).
//! - [`Constant`]s: every literal and field default decoded once into the
//!   value the runtime holds.
//!
//! - [`QueryPlan`]s and [`EntityPlan`]s: the SQL each query and `get`
//!   runs, with its parameters, row codecs and the failure when a read of
//!   one record finds none (chunk 3.2, `queries`), and [`WriteSitePlan`]s:
//!   what each `create`, `update` and `delete` runs and what its refusals
//!   raise (chunk 3.3, `writes`), with a lifecycle's transitions, and the
//!   [`PurgePlan`] of each lifecycle's `purge:` (chunk 3.4, `purge`).
//!
//! Built in chunk 2.10 from the checker's graph and typed bodies; reads
//! and creates joined in chunk 3.2, the other writes in chunk 3.3 and
//! lifecycles in chunk 3.4; policy, codecs for HTTP and the route,
//! schedule and subscriber tables join it with their areas. What it decides
//! is `jadpo-std`'s plain data (type and failure plans, constants, read,
//! write and purge plans), which the runtime runs without a compiler crate,
//! and its SQL text is written by `jadpo-sql` (chunk 3.12). It is shared by
//! every thread that runs the project.

mod audit;
mod caches;
mod config;
mod connections;
mod constant;
mod deployable;
mod documents;
mod emails;
mod export;
mod flags;
mod identity;
mod outgoing;
mod policy;
mod providers;
mod purge;
mod queries;
mod redis;
mod routes;
mod search;
mod sites;
mod types;
mod writes;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use jadpo_check::types::{callables_of, typed_body};
use jadpo_db::{Db, Project};
use jadpo_graph::body::Body;
use jadpo_graph::{Key, Kind, TypeRef};
pub use jadpo_std::http::RouteTable;
pub use jadpo_std::{Isolation, RuntimePlan};

pub use caches::query_caches;
pub use constant::Constant;
pub use deployable::{Keep, Unkept};
pub use jadpo_std::read::{MissingPlan, MissingValue};
pub use jadpo_std::write::{PurgeKind, PurgePlan, Raises, Refusal};
pub use queries::{EntityPlan, QueryPlan};
pub use routes::{StandardCodecs, standard_codecs};
pub use sites::{ArmPattern, ConstId, Decoded, Given, KeySource, Raise, SitePlan};
pub use types::{
    FailureId, FailurePlan, FieldPlan, ShapeId, ShapePlan, Types, ValidatorId, ValidatorPlan,
    VariantPlan, last,
};
pub use writes::WriteSitePlan;

/// One callable with a body: a function, action, fixture, library
/// function, test or seed.
#[derive(Debug)]
pub struct CallablePlan {
    pub key: Key,
    pub kind: Kind,
    /// Its project-relative file.
    pub file: String,
    /// How a frame names it: `action place_order`, `function
    /// rounding.half_even`, `test "a large size is rejected"`.
    pub label: String,
    /// The line its declaration starts on, for a frame at no site yet.
    pub line: u32,
    pub body: Arc<Body>,
    /// Each way through the body, numbered (docs/compiler-runtime.md §2.3,
    /// "Bodies"; chunk 9.3): what each branch adds to the path number both
    /// executors keep for a test's record.
    pub paths: jadpo_graph::paths::Paths,
    /// What a request's path reads of its frames (area 16, "Path IDs";
    /// chunk E1): the radices its digits have, its calls' callees by
    /// number, and its identity, a hash of its key and content digest.
    pub shape: jadpo_std::path_ids::Shape,
    /// Each of the body's sites, decoded, by site number.
    pub sites: Vec<SitePlan>,
    /// The level a transaction of its own begins at, from the graph: for
    /// an action or fixture, read committed when it loads no record,
    /// itself or through any action it calls, otherwise repeatable read
    /// (area 6, "Counters and other one-step updates"). Every other
    /// callable says repeatable read, and never begins one.
    pub isolation: Isolation,
    /// For an action listed under root `policy { actions: }` whose line
    /// doesn't depend on a record: who may call it, checked as it starts
    /// (area 9, "Actions").
    pub gate: Option<jadpo_std::policy::Gate>,
    /// The parameter whose type is a `Principal` (`Principal.user`,
    /// `Principal.service` or either, or one of those or `none`), when it
    /// has one: the caller a test's, fixture's or seed's call of it runs as
    /// (area 9, chunk 4.10). Read from its signature, never from the value
    /// passed.
    pub caller: Option<u32>,
    /// For an action that emits, itself or through what it calls: the
    /// store its outbox is in when it begins no transaction of its own,
    /// the one it writes or the one `events: { store: }` names (area 12,
    /// chunk 6.1b).
    pub outbox: Option<String>,
    /// For an action or fixture: the store a transaction of its own is in,
    /// the one it writes, counting the actions it calls, else the one its
    /// outbox or its record is kept in. A read of any other store runs
    /// outside that transaction (area 6, "One store per action"; chunk
    /// Q5). `None` begins it in the first store it uses.
    pub store: Option<String>,
    /// For an action whose longest way makes several changing calls, run
    /// where its key survives a retry: where the runtime keeps its record
    /// and its step shape (area 12, "Several changing calls in one
    /// action"; chunk 7.5b).
    pub record: Option<jadpo_std::steps::RecordPlan>,
}

impl CallablePlan {
    /// Whether the runtime enters it through its action boundary (area 6,
    /// "All-or-nothing actions"): an action, or a fixture, which is a
    /// test-only action (area 13).
    pub fn is_action(&self) -> bool {
        matches!(self.kind, Kind::Action | Kind::Fixture)
    }
}

/// Whether a parameter of type `ty` is a caller: `Principal`,
/// `Principal.user` or `Principal.service`, or one of them or `none`.
fn holds_caller(ty: &jadpo_graph::TypeRef) -> bool {
    use jadpo_graph::TypeRef;
    match ty {
        TypeRef::Nullable(inner) => holds_caller(inner),
        TypeRef::Std(name, args) => args.is_empty() && is_principal(name),
        _ => false,
    }
}

/// The same, for a query's parameter as the checker types it.
pub(crate) fn holds_caller_ty(ty: &jadpo_check::types::Ty) -> bool {
    use jadpo_check::types::Ty;
    match ty {
        Ty::Nullable(inner) => holds_caller_ty(inner),
        Ty::Opaque(name, args) => args.is_empty() && is_principal(name),
        _ => false,
    }
}

/// `Principal`, or one of its variants' types.
fn is_principal(name: &str) -> bool {
    name == jadpo_check::identity::PRINCIPAL
        || [
            jadpo_std::http::PrincipalKind::User,
            jadpo_std::http::PrincipalKind::Service,
        ]
        .iter()
        .any(|kind| kind.type_name() == name)
}

/// Every event type the project declares, and every email type, which is
/// sent by emitting it (area 16), by key, in key order.
fn event_types(graph: &jadpo_graph::Graph) -> Vec<Key> {
    let mut keys: Vec<Key> = graph
        .nodes()
        .iter()
        .filter(|node| {
            node.kind == Kind::Type
                && matches!(
                    node.detail,
                    jadpo_graph::Detail::Type {
                        base: jadpo_graph::Base::Event
                            | jadpo_graph::Base::EmailMessage
                            | jadpo_graph::Base::BulkEmailMessage,
                        ..
                    }
                )
        })
        .map(|node| node.key.clone())
        .collect();
    keys.sort();
    keys
}

/// The subscriber table (area 12, chunk 6.1b): each subscriber that reads
/// cleanly, with the callable it runs and the store its handled record is
/// kept in. A deployable that doesn't run the subscribers (`running`
/// false) lists each without its action (chunk 8.1o3).
fn events_plan(
    db: &dyn Db,
    project: Project,
    callable: &dyn Fn(&Key) -> Option<u32>,
    numbering: &providers::Numbering,
    setting: &dyn Fn(&str) -> Option<u32>,
    running: bool,
) -> jadpo_std::subscriber::EventsPlan {
    use jadpo_check::events::Tenant;
    use jadpo_std::subscriber::{SubscriberPlan, Target, TenantFrom};
    let written = jadpo_check::types::written_stores(db, project);
    let called = jadpo_check::types::called_connections(db, project);
    let (emails, sending) = emails::plan(db, project, callable, numbering, setting, running);
    // A package's own subscriber listens to each connection receiving its
    // package's webhooks, and its action calls the API through that one
    // (chunk 7.6b): one plan for each, named by the connection.
    let receiving = jadpo_check::webhooks::webhooks(db, project);
    let mut subscribers: Vec<SubscriberPlan> = Vec::new();
    for model in jadpo_check::events::subscribers(db, project).iter() {
        let target = if running {
            let Some(callable) = callable(&model.run) else {
                continue;
            };
            Target::Action {
                callable,
                args: model.args.clone(),
            }
        } else {
            Target::Elsewhere
        };
        let throughs: Vec<Option<String>> = match &model.package {
            Some(folder) => receiving
                .routes
                .iter()
                .filter(|route| {
                    jadpo_check::connections::package_connections(db, project)
                        .connections
                        .iter()
                        .any(|connection| {
                            connection.name == route.connection && connection.folder == *folder
                        })
                })
                .map(|route| Some(route.connection.clone()))
                .collect(),
            None => vec![None],
        };
        for through in throughs {
            let subscriber = SubscriberPlan {
                key: match &through {
                    Some(connection) => format!("{} {connection}", model.key.as_str()),
                    None => model.key.as_str().to_string(),
                },
                name: model.name.clone(),
                event: model.event.as_str().to_string(),
                target: target.clone(),
                attempts: model.retry.attempts,
                within_ms: model.retry.within_ms,
                tenant: match &model.tenant {
                    Tenant::Untenanted => TenantFrom::Untenanted,
                    Tenant::Field(field) => TenantFrom::Field(field.clone()),
                    Tenant::None => TenantFrom::Nowhere,
                },
                // The store its action writes, or, writing none, the one
                // its events are kept in (chunk 6.6a).
                store: written
                    .get(model.run.name())
                    .and_then(|stores| stores.keys().next().cloned())
                    .or_else(|| jadpo_check::events::outbox_store(db, project, model.run.name())),
                // What its action calls out through, which a circuit
                // breaker holds it for (chunk 7.2b): a package's own, the
                // connection it hears.
                connections: match &through {
                    Some(connection) => vec![connection.clone()],
                    None => called
                        .get(model.run.name())
                        .map(|connections| connections.iter().cloned().collect())
                        .unwrap_or_default(),
                },
                through,
                file: model.path.clone(),
                line: model.line,
            };
            subscribers.push(if running {
                subscriber
            } else {
                subscriber.elsewhere()
            });
        }
    }
    // Each email's delivery (area 16; chunk 7.3).
    subscribers.extend(sending);
    // Each store of files whose records' holders are counted, with the
    // subscriber that deletes a file's bytes once none holds it (area 16,
    // "Deleting and erasing"; chunk B3).
    let files = jadpo_std::files::FilesPlan {
        counters: jadpo_check::data::held::counters(db, project).clone(),
    };
    let defaults = jadpo_check::events::DEFAULT_RETRY;
    for connection in files.counters.keys() {
        let subscriber = SubscriberPlan {
            key: jadpo_std::files::FilesPlan::subscriber(connection),
            name: format!("delete unheld files from {connection}"),
            event: jadpo_std::files::FILE_RELEASED.to_string(),
            target: Target::Files {
                connection: connection.clone(),
            },
            attempts: defaults.attempts,
            within_ms: defaults.within_ms,
            // It reaches no tenant's records: only the record of which
            // files are held, and the store of files.
            tenant: TenantFrom::Nowhere,
            store: None,
            connections: Vec::new(),
            through: None,
            file: "app.jadpo".to_string(),
            line: 1,
        };
        subscribers.push(if running {
            subscriber
        } else {
            subscriber.elsewhere()
        });
    }
    // Each store whose records refer to a person across stores, with the
    // subscriber that applies an erasure there, and the one that keeps its
    // entry in the log: each tried for as long as a request may take, then
    // left for an operator (area 15; chunk P4c).
    let erasure = writes::erasure_plan(db, project, numbering);
    let generated = erasure
        .people
        .iter()
        .flat_map(|person| {
            person
                .elsewhere
                .iter()
                .chain(
                    person
                        .flags
                        .iter()
                        .filter(|part| part.store != person.own.store),
                )
                .map(|part| part.store.clone())
        })
        .collect::<std::collections::BTreeSet<String>>()
        .into_iter()
        .map(|store| {
            (
                jadpo_std::erasure::store_subscriber(&store),
                format!("apply erasures in {store}"),
                Target::ErasureIn { store },
            )
        })
        .chain(erasure.log.iter().map(|log| {
            (
                jadpo_std::erasure::LOG_SUBSCRIBER.to_string(),
                format!("log erasures in {}", log.connection()),
                Target::ErasureLog(log.clone()),
            )
        }))
        .chain(erasure.providers.iter().map(|provider| {
            (
                jadpo_std::erasure::provider_subscriber(&provider.connection),
                format!("ask {} to erase", provider.connection),
                Target::ErasureAt {
                    connection: provider.connection.clone(),
                },
            )
        }));
    for (key, name, target) in generated {
        let subscriber = SubscriberPlan {
            key,
            name,
            event: jadpo_std::erasure::PERSON_ERASED_KEY.to_string(),
            target,
            attempts: jadpo_std::erasure::ATTEMPTS,
            within_ms: jadpo_std::erasure::WITHIN_MS,
            // It reaches every tenant's records, as erasure does.
            tenant: TenantFrom::Untenanted,
            store: None,
            connections: Vec::new(),
            through: None,
            file: "app.jadpo".to_string(),
            line: 1,
        };
        subscribers.push(if running {
            subscriber
        } else {
            subscriber.elsewhere()
        });
    }
    // Each event `publishing:` chooses, with the subscriber that posts it
    // through its connection: tried as a subscriber is by default, then
    // left for an operator (area 12, "Where events travel").
    let trusted = &jadpo_check::telemetry::section(db, project).trusted_apps;
    for published in &jadpo_check::published::publishing(db, project).list {
        // Through a package's mapped operation (chunk J5b), each setting
        // it reads by the number of the app's setting its connection gives.
        let package = published.package.as_ref().and_then(|package| {
            Some(jadpo_std::publishing::PackagePublish {
                operation: package.operation.clone(),
                called: numbering
                    .number(&published.connection, &package.operation)
                    .unwrap_or(u32::MAX),
                input: publish_inputs(&package.input, setting)?,
            })
        });
        for event in &published.events {
            let subscriber = SubscriberPlan {
                key: jadpo_std::publishing::subscriber(&published.connection, event.key.as_str()),
                name: format!("publish {} to {}", event.type_name, published.connection),
                event: event.key.as_str().to_string(),
                target: Target::Publish {
                    connection: published.connection.clone(),
                    type_name: event.type_name.clone(),
                    package: package.clone(),
                    // Another app of the installation, by the name its
                    // connection has in `telemetry: { trusted_apps: }`
                    // (area 16; chunk O9).
                    trace_context: trusted.contains(&published.connection),
                },
                attempts: defaults.attempts,
                within_ms: defaults.within_ms,
                // It reaches no records: the event is posted as it is.
                tenant: TenantFrom::Nowhere,
                store: None,
                connections: Vec::new(),
                through: None,
                file: "app.jadpo".to_string(),
                line: 1,
            };
            subscribers.push(if running {
                subscriber
            } else {
                subscriber.elsewhere()
            });
        }
    }
    // Each event the addresses customers register receive, with the
    // subscriber that posts it to each address the record it names has:
    // tried as a subscriber is by default, then left for an operator (area
    // 16, "Outgoing webhooks"; chunk C1b). Each entity whose records
    // register addresses has its own (chunk C1c), so an event two entities
    // list is delivered to each one's addresses apart.
    for entity in &jadpo_check::outgoing::webhooks(db, project).entities {
        for event in &entity.events {
            let subscriber = SubscriberPlan {
                key: jadpo_std::outgoing::subscriber(&entity.entity, event.key.as_str()),
                name: format!(
                    "send {} to the addresses {} registers",
                    event.type_name, entity.entity
                ),
                event: event.key.as_str().to_string(),
                target: Target::Webhooks {
                    entity: entity.entity.clone(),
                    type_name: event.type_name.clone(),
                    holder: event.holder.clone(),
                },
                attempts: defaults.attempts,
                within_ms: defaults.within_ms,
                // It reads the addresses as the system, and the event is
                // posted as it is.
                tenant: TenantFrom::Nowhere,
                store: None,
                connections: Vec::new(),
                through: None,
                file: entity.path.clone(),
                line: 1,
            };
            subscribers.push(if running {
                subscriber
            } else {
                subscriber.elsewhere()
            });
        }
    }
    // A data request's steps, each a delivery due when the step is: tried
    // for as long as a request may take, then left for an operator (area
    // 15, "Data requests").
    let privacy = privacy_steps(db, project, setting);
    if let Some(steps) = &privacy {
        let subscriber = SubscriberPlan {
            key: jadpo_std::privacy::STEPS_SUBSCRIBER.to_string(),
            name: "carry out data requests".to_string(),
            event: jadpo_std::privacy::STEP_EVENT.to_string(),
            target: Target::PrivacySteps {
                exports: steps.exports.as_ref().map(|exports| exports.store.clone()),
            },
            attempts: jadpo_std::erasure::ATTEMPTS,
            within_ms: jadpo_std::erasure::WITHIN_MS,
            // It reaches every tenant's records, as erasure does.
            tenant: TenantFrom::Untenanted,
            store: None,
            connections: Vec::new(),
            through: None,
            file: "app.jadpo".to_string(),
            line: 1,
        };
        subscribers.push(if running {
            subscriber
        } else {
            subscriber.elsewhere()
        });
    }
    // Each entity whose words an engine keeps, with the subscriber that
    // keeps its records there after each commit (area 16; chunk C4).
    let search = search::engines(db, project, numbering, setting);
    subscribers.extend(search::subscribers(&search, running));
    subscribers.sort_by(|a, b| a.key.cmp(&b.key));
    jadpo_std::subscriber::EventsPlan {
        search,
        subscribers,
        store: jadpo_check::events::events_settings(db, project)
            .store
            .clone(),
        emails,
        files,
        erasure,
        privacy,
        // The planner's, set where the routes' plans are made.
        webhooks: Vec::new(),
    }
}

/// What a data request's steps need (area 15, "Data requests"), when the
/// application takes them.
/// A package's publishing input as the plan holds it, each setting by its
/// number: `None` when one isn't a setting the plan has.
fn publish_inputs(
    input: &[(String, jadpo_check::published::PublishInput)],
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<Vec<(String, jadpo_std::publishing::PublishInput)>> {
    use jadpo_check::publish_mapping::{Form, Part};
    use jadpo_check::published::PublishInput as Given;
    use jadpo_std::publishing::{EventPart, PartForm, PublishInput};
    input
        .iter()
        .map(|(name, given)| {
            let planned = match given {
                Given::Event(part, form) => PublishInput::Event(
                    match part {
                        Part::Id => EventPart::Id,
                        Part::Type => EventPart::Type,
                        Part::Message => EventPart::Message,
                    },
                    match form {
                        Form::Text => PartForm::Text,
                        Form::Bytes => PartForm::Bytes,
                    },
                ),
                Given::Config(name) => PublishInput::Setting(setting(name)?),
                Given::Text(text) => PublishInput::Text(text.clone()),
                Given::Int(n) => PublishInput::Int(*n),
                Given::Bool(flag) => PublishInput::Bool(*flag),
                Given::Object(fields) => PublishInput::Object(publish_inputs(fields, setting)?),
                Given::One(fields) => PublishInput::One(publish_inputs(fields, setting)?),
            };
            Some((name.clone(), planned))
        })
        .collect()
}

fn privacy_steps(
    db: &dyn Db,
    project: Project,
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<jadpo_std::privacy::PrivacySteps> {
    use jadpo_std::http::PrincipalKind;
    let privacy = jadpo_check::privacy::privacy(db, project);
    if !privacy.takes_requests() {
        return None;
    }
    let identity = jadpo_check::identity::identity(db, project);
    let user = identity.variant(PrincipalKind::User)?;
    let model = jadpo_check::data::data_model(db, project);
    let entity = model.entity(&user.entity)?;
    let address = jadpo_check::privacy::address_field(identity, user)
        .and_then(|name| entity.fields.iter().find(|field| field.name == name))
        .map(|field| jadpo_sql::identity::address_by_id(&entity.table, &field.column));
    let translations = jadpo_check::translations::plan(db, project);
    let kept = jadpo_check::privacy::kept_entities(db, project)
        .iter()
        .filter_map(|name| {
            let key = jadpo_check::translations::kept_wording_key(db, project, name)?;
            let (_, wording) = translations.entry(&key)?;
            Some(jadpo_std::privacy::Kept {
                entity: name.clone(),
                wording: wording.clone(),
            })
        })
        .collect();
    Some(jadpo_std::privacy::PrivacySteps {
        store: user.store.clone(),
        person: user.entity.clone(),
        address,
        exports: privacy
            .exports
            .as_ref()
            .map(|exports| jadpo_std::privacy::Exports {
                store: exports.store.clone(),
                keep_ms: exports.keep_ms,
                link: exports.link.clone(),
            }),
        origin: identity
            .method(jadpo_std::AuthenticationMethod::BrowserSession)
            .and_then(|method| method.origin.as_deref())
            .and_then(setting),
        locales: jadpo_check::locales::locales(db, project)
            .plan
            .clone()
            .unwrap_or_else(|| {
                let en_gb = jadpo_std::locale_ordinal("en_gb").unwrap_or_default();
                jadpo_std::LocalePlan {
                    default: en_gb,
                    supported: vec![en_gb],
                    in_progress: Vec::new(),
                }
            }),
        kept,
    })
}

/// The store the calls `ai: { keep_content: }` keeps are in, once it
/// asks for their table (chunk K6).
fn kept_in(db: &dyn Db, project: Project) -> Option<String> {
    let schema = jadpo_check::data::schema(db, project);
    schema
        .stores
        .iter()
        .find(|(_, store)| {
            store
                .tables
                .contains_key(jadpo_std::system::AI_CONTENT.table)
        })
        .map(|(name, _)| name.clone())
}

/// The schedule table (area 12, chunk 6.2): each schedule that reads
/// cleanly, with the callable it runs, where their state is kept, and the
/// stores holding the runtime's own tables, which the tick sweeps.
fn schedules_plan(
    db: &dyn Db,
    project: Project,
    callable: &dyn Fn(&Key) -> Option<u32>,
    purges: &[PurgePlan],
    running: bool,
) -> jadpo_std::schedule::SchedulesPlan {
    use jadpo_check::schedules::ScheduleRun;
    use jadpo_std::schedule::{SchedulePlan, SchedulesPlan};
    // A deployable that doesn't run the schedules lists none (chunk
    // 8.1o3).
    let schedules: Vec<SchedulePlan> = jadpo_check::schedules::schedules(db, project)
        .iter()
        .filter(|_| running)
        .filter_map(|model| {
            let run = match &model.run {
                ScheduleRun::Action(key) => {
                    jadpo_std::schedule::ScheduleRun::Action(callable(key)?)
                }
                // An entity's built-in purge runs its purge plan (area 5;
                // chunk 6.2c).
                ScheduleRun::Purge(entity) => {
                    purges.iter().find(|plan| plan.entity == *entity)?;
                    jadpo_std::schedule::ScheduleRun::Purge(entity.clone())
                }
                // The field key's built-in re-seal (area 15; chunk P9).
                ScheduleRun::Reseal => jadpo_std::schedule::ScheduleRun::Reseal,
            };
            Some(SchedulePlan {
                key: model.key.as_str().to_string(),
                name: model.name.clone(),
                every_ms: model.every_ms,
                run,
                file: model.path.clone(),
                line: model.line,
            })
        })
        .collect();
    let store = (!schedules.is_empty())
        .then(|| {
            jadpo_check::schedules::schedules_settings(db, project)
                .store
                .clone()
        })
        .flatten();
    let schema = jadpo_check::data::schema(db, project);
    let holding = |table: &'static str| {
        schema
            .stores
            .iter()
            .filter(move |(_, store)| store.tables.contains_key(table))
            .map(|(name, _)| name.clone())
    };
    use jadpo_std::system::{
        BATCH_RUNS, IDEMPOTENCY_KEYS, RECEIVED_EVENTS, SCHEDULE_RUNS, SERVICE_KEYS, SESSIONS,
        STEP_RECORDS,
    };
    SchedulesPlan {
        schedules,
        store,
        stores: holding(IDEMPOTENCY_KEYS.table).collect(),
        cleanup_schedules: holding(SCHEDULE_RUNS.table).collect(),
        cleanup_batches: holding(BATCH_RUNS.table).collect(),
        sessions: holding(SESSIONS.table).next(),
        keys: holding(SERVICE_KEYS.table).next(),
        received: holding(RECEIVED_EVENTS.table).next(),
        steps: holding(STEP_RECORDS.table).collect(),
        parked: holding(jadpo_std::system::PARKED_MESSAGES.table).next(),
        ai_usage: holding(jadpo_std::system::AI_USAGE.table).next(),
        // The calls `ai: { keep_content: }` keeps, deleted at `keep:`
        // (chunk K6).
        ai_content: holding(jadpo_std::system::AI_CONTENT.table)
            .next()
            .and_then(|store| {
                let keep = jadpo_check::ai::settings(db, project).keep.as_ref()?;
                Some((store, keep.keep_ms?))
            }),
        trigger: jadpo_check::schedules::schedules_settings(db, project).trigger,
        // Worked out once the rest of the plan is, in `Plan::build_with`.
        unhurried: false,
    }
}

/// A checked project's plan.
#[derive(Debug)]
pub struct Plan {
    callables: Vec<CallablePlan>,
    by_key: HashMap<Key, u32>,
    types: Types,
    constants: Vec<Constant>,
    /// Each file's text, by project-relative path, for reports.
    files: BTreeMap<String, String>,
    /// Every query's plan, in key order.
    queries: Vec<QueryPlan>,
    /// Every entity's operations, in key order.
    entities: Vec<EntityPlan>,
    /// Every write site's plan, in the order the callables are numbered.
    writes: Vec<WriteSitePlan>,
    /// Every audited entity's `history` (area 16; chunk B11), by its
    /// entity's key, in key order.
    histories: Vec<(Key, jadpo_std::audit::HistoryPlan)>,
    /// Each person entity's `export` (area 15, "Export"), by entity key.
    exports: Vec<(Key, jadpo_std::erasure::ExportPlan)>,
    /// Each `Entity.field_upload()` (area 16, "Uploading"), by entity key
    /// and field.
    uploads: Vec<((Key, String), jadpo_std::files::UploadPlan)>,
    /// What the runtime reads of the program (chunk 8.1a): the validator,
    /// shape and failure plans, the JSON table, every route with its
    /// codecs, the settings, subscribers, batches, schedules, purges,
    /// stores of files, providers, `ai:`, prompts and their recordings,
    /// shared with every thread's runtime.
    runtime: Arc<RuntimePlan>,
    /// The latest migration's backfills `jadpo migrate apply` works out in
    /// Jadpo (chunk 5.6b2), in a plan built for it.
    backfills: Vec<BackfillPlan>,
    /// The structured fields the latest migration reads or writes as JSON
    /// in Jadpo (chunk 5.9c), in a plan built for it.
    migration_json: Vec<MigrationJson>,
    /// Each `batches.each` site's number's place in the runtime plan's
    /// batches.
    batch_numbers: Vec<Option<u32>>,
    /// The `SigningKey` setting a record's answers are encrypted with,
    /// by its number: `application { steps: { encryption_key: } }` (area
    /// 12; chunk 7.5b).
    steps_key: Option<u32>,
    /// What a record of several changing calls keeps of the build it
    /// started under (area 11, "Deploys"; chunk 7.5b): a digest of every
    /// node's identity key and digest, so the same source gives the same
    /// one; area 18's build id, which adds the compiler, the target and the
    /// lock, replaces it when the build stamp is built.
    build: String,
    /// Each outside call's number in the runtime plan's calls, by its
    /// callable's number and its site's (chunk 8.1f).
    call_numbers: HashMap<(u32, u32), u32>,
    /// Each query and action `jadpo call` can run, in a plan built for it
    /// ([`Plan::for_calls`]).
    call_targets: Vec<CallTarget>,
    /// Where each connection receiving webhooks writes its `secret:`, by
    /// the connection's name: the place a webhook's request's path names
    /// as its route's ([`Plan::control_flow`]; chunk E1c).
    webhook_places: BTreeMap<String, (String, u32)>,
}

/// A query or action `jadpo call` can run (area 17; chunk E0d): what it
/// is, and each parameter's and its result's number in the plan's JSON
/// table, whose codecs read its `--input` and write what it gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallTarget {
    /// `action complete_todo`.
    pub key: Key,
    /// What `jadpo call` names it by: `complete_todo`.
    pub name: String,
    /// The domain that declares it, which names it where two share a
    /// name: `planning.complete_todo`.
    pub domain: Option<String>,
    pub kind: CallKind,
    /// Each parameter by name, with its type's number; `None` for the one
    /// whose type is a `Principal`, which is the caller, never input.
    pub params: Vec<(String, Option<u32>)>,
    /// The result's type's number.
    pub result: u32,
}

/// What `jadpo call` runs: an action by its callable's number, or a query
/// by its place in [`Plan::queries`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Action(u32),
    Query(u32),
}

/// Each action and query in `graph` with a plan, its parameters' and
/// result's types numbered in `json_types` (chunk E0d).
fn call_targets(
    graph: &jadpo_graph::Graph,
    callables: &[CallablePlan],
    queries: &[QueryPlan],
    by_key: &HashMap<Key, u32>,
    json_types: &mut Vec<TypeRef>,
) -> Vec<CallTarget> {
    let mut number = |ty: &TypeRef| -> u32 {
        let at = match json_types.iter().position(|known| known == ty) {
            Some(at) => at,
            None => {
                json_types.push(ty.clone());
                json_types.len() - 1
            }
        };
        u32::try_from(at).unwrap_or(u32::MAX)
    };
    let mut out = Vec::new();
    for node in graph.nodes() {
        let Some(signature) = node.signature() else {
            continue;
        };
        let (kind, caller) = match node.kind {
            Kind::Action => {
                let Some(&callable) = by_key.get(&node.key) else {
                    continue;
                };
                let caller = callables.get(callable as usize).and_then(|c| c.caller);
                (CallKind::Action(callable), caller)
            }
            Kind::Query => {
                let Some(at) = queries.iter().position(|query| query.key == node.key) else {
                    continue;
                };
                (CallKind::Query(at as u32), queries[at].caller)
            }
            _ => continue,
        };
        let params = signature
            .params
            .iter()
            .enumerate()
            .map(|(at, (name, ty))| {
                let held = (caller != Some(at as u32)).then(|| number(ty));
                (name.clone(), held)
            })
            .collect();
        out.push(CallTarget {
            key: node.key.clone(),
            name: node.name.clone(),
            domain: node.domain.clone(),
            kind,
            params,
            result: number(&signature.result),
        });
    }
    out.sort_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
    out
}

/// A structured field the latest migration checks, rewrites or fills as
/// JSON in Jadpo (area 5, "Storage types"; chunk 5.9c): its type's number
/// in the plan's JSON table, whose codec reads and writes its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationJson {
    /// The migration's folder name.
    pub migration: String,
    /// `Parcel.label`, as the migration's SQL names it.
    pub field: String,
    pub number: u32,
}

/// A backfill `jadpo migrate apply` works out in Jadpo (area 5, "Computed
/// backfills"; chunk 5.6b2): the callable that works out one row's value
/// from the stored fields it reads, and how they are read and it is
/// written.
#[derive(Clone, Debug)]
pub struct BackfillPlan {
    /// The migration's folder name.
    pub migration: String,
    /// `Todo.priority`.
    pub field: String,
    /// The callable, whose parameters are the stored fields it reads.
    pub callable: u32,
    /// How each of their columns is read, in parameter order: a field
    /// held in several columns as a compound type's first column and then
    /// its parts (chunk Q3b).
    pub reads: Vec<jadpo_std::read::Column>,
    /// The rules each value read is held to, one for each parameter
    /// (chunk 5.9d): `None` for a field the migration retires, and for one
    /// kept as JSON, which its codec reads with its rules.
    pub held: Vec<Option<jadpo_std::read::FieldRules>>,
    /// The column types its value is written as: one, or each of a
    /// compound type's (chunk Q3b).
    pub write: Vec<jadpo_std::SqlType>,
    /// Its field's rules, its type's included, which each value is kept
    /// and checked by, as a value of the field's type is (chunk 6.1a): a
    /// decimal at the type's places, rounded half to even.
    pub validator: ValidatorId,
    /// For a refit (chunk Q3), how the field's own column is read, so only
    /// the stored values its rules refuse are replaced.
    pub refits: Option<jadpo_std::read::Column>,
    /// For an enum without data stored by the names its variants were
    /// born with, each in declared order (area 5, "What a rename keeps"):
    /// the value is written by its own; empty otherwise.
    pub stored: Vec<String>,
    /// For a field `jadpo fix` swapped for a standard type (chunk Q7), the
    /// conversion that takes the place of a callable, which is then none.
    pub swap: Option<jadpo_std::migration::Swap>,
    /// How many of the fields read, first, are the callable's parameters
    /// (or the swap's one column); the rest are read only for `rules`.
    pub params: u32,
    /// The rules across the entity's fields each record it would write is
    /// held to before it writes (area 5, "Rules across an entity's
    /// fields"; chunk Q18).
    pub rules: Vec<jadpo_std::migration::HeldRule>,
}

impl Plan {
    /// The plan of `project`, which checked without errors: a project with
    /// errors has bodies with nothing to run where the errors are.
    pub fn build(db: &dyn Db, project: Project) -> Plan {
        Plan::build_with(db, project, false, false, None)
    }

    /// The plan of `project` with the latest migration's backfills that
    /// `jadpo migrate apply` works out in Jadpo (chunk 5.6b2), each a
    /// callable of its own.
    pub fn with_backfills(db: &dyn Db, project: Project) -> Plan {
        Plan::build_with(db, project, true, false, None)
    }

    /// The plan of `project` as [`Plan::with_backfills`] builds it, with
    /// what `jadpo call` reads and writes each query's and action's
    /// values with (area 17, "Running a query or action: `jadpo call`";
    /// chunk E0d): a codec in the JSON table for each parameter and
    /// result ([`Plan::call_targets`]). Only that command asks for it, so
    /// no other plan carries them.
    pub fn for_calls(db: &dyn Db, project: Project) -> Plan {
        Plan::build_with(db, project, true, true, None)
    }

    /// The plan of `project`, or with `pruning` only what a deployable
    /// keeps of it (chunk 8.1o3; [`Plan::for_deployable`]): each table is
    /// built from what is kept, so its numbers depend on nothing else.
    fn build_with(
        db: &dyn Db,
        project: Project,
        with_backfills: bool,
        with_calls: bool,
        pruning: Option<&deployable::Pruning<'_>>,
    ) -> Plan {
        let graph = Arc::clone(jadpo_check::graph::graph(db, project));
        let mut files = BTreeMap::new();
        let mut found: Vec<(Key, Kind, String, Arc<Body>)> = Vec::new();
        // What each test's `config:` changes, by the test's key.
        let mut overrides: HashMap<Key, Vec<(String, String)>> = HashMap::new();
        // Where each test's `clock:` starts its clock.
        let mut clocks: HashMap<Key, i64> = HashMap::new();
        // What each test's `flags:` gives, by the test's key.
        let mut test_flags: HashMap<Key, Vec<(u32, u32)>> = HashMap::new();
        for &file in project.files(db) {
            let path = file.path(db).clone();
            files.insert(path.clone(), file.text(db).clone());
            for callable in callables_of(db, file) {
                let checked = typed_body(db, project, callable);
                let Some(key) = checked.key.clone() else {
                    continue;
                };
                let Some(kind) = key.kind() else { continue };
                if kind == Kind::Test {
                    let given = jadpo_check::config::test_settings(db, project, callable);
                    if !given.overrides.is_empty() {
                        overrides.insert(key.clone(), given.overrides.clone());
                    }
                    if let Some(start) = given.clock {
                        clocks.insert(key.clone(), start);
                    }
                    let given_flags: Vec<(u32, u32)> = given
                        .flags
                        .iter()
                        .filter_map(|(name, at)| Some((flags::number(db, project, name)?, *at)))
                        .collect();
                    if !given_flags.is_empty() {
                        test_flags.insert(key.clone(), given_flags);
                    }
                }
                found.push((key, kind, path.clone(), Arc::clone(&checked.body)));
            }
        }
        // Each email template's callable (area 16; chunk 7.3), whose text
        // its reports quote.
        for (path, key) in emails::template_keys(db, project) {
            let checked = jadpo_check::types::template_body(
                db,
                project,
                jadpo_check::lookups::Name::new(db, path.clone()),
            );
            if let Some(text) = project
                .records(db)
                .iter()
                .find(|record| record.path == path)
                .and_then(|record| record.text.as_ref().ok())
            {
                files.insert(path.clone(), text.clone());
            }
            found.push((key, Kind::Function, path, Arc::clone(&checked.body)));
        }
        // Numbered in key order, so the same project always numbers its
        // callables the same way; a key declared twice is an error the
        // checker reports, and the first is kept.
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.dedup_by(|a, b| a.0 == b.0);
        // A deployable keeps only the callables it reaches (chunk 8.1o3);
        // a kept part naming one of the rest is noted.
        let every: std::collections::HashSet<Key> = match pruning {
            Some(pruning) => {
                let every = found.iter().map(|(key, ..)| key.clone()).collect();
                found.retain(|(key, ..)| pruning.keep.callables.contains(key));
                every
            }
            None => std::collections::HashSet::new(),
        };
        // Each backfill worked out in Jadpo, numbered after every callable
        // the project declares, keyed by its migration and field.
        let mut backfills = Vec::new();
        // The field each fills, by its entity's and its own name.
        let mut backfill_fields: Vec<(String, String)> = Vec::new();
        // The fields each reads, by their names now.
        let mut backfill_reads: Vec<Vec<Option<String>>> = Vec::new();
        let mut backfill_lines: HashMap<Key, (String, u32)> = HashMap::new();
        // The rules across its entity's fields each holds records to.
        let mut backfill_rules: Vec<Vec<jadpo_check::data::backfill::HeldTo>> = Vec::new();
        if with_backfills {
            for backfill in jadpo_check::data::migrations::jadpo_backfills(db, project) {
                let key = Key::new(
                    Kind::Function,
                    &format!("backfill {} {}", backfill.migration, backfill.field),
                );
                // A swapped field's conversion runs no code of its own
                // (chunk Q7).
                let swap = backfill.plan.swap.clone();
                backfills.push(BackfillPlan {
                    migration: backfill.migration.clone(),
                    field: backfill.field.clone(),
                    callable: if swap.is_some() {
                        u32::MAX
                    } else {
                        found.len() as u32
                    },
                    reads: backfill
                        .plan
                        .reads
                        .iter()
                        .flat_map(|read| read.decode.iter().cloned())
                        .collect(),
                    held: Vec::new(),
                    write: backfill.plan.write.clone(),
                    validator: ValidatorId(0),
                    refits: backfill.plan.refits.clone(),
                    stored: backfill.plan.stored.clone(),
                    swap: swap.clone(),
                    params: u32::try_from(backfill.plan.params).unwrap_or(u32::MAX),
                    rules: Vec::new(),
                });
                backfill_rules.push(backfill.plan.rules.clone());
                backfill_reads.push(
                    backfill
                        .plan
                        .reads
                        .iter()
                        .map(|read| read.name.clone())
                        .collect::<Vec<_>>(),
                );
                backfill_fields.push(backfill.plan.fills.clone());
                if swap.is_some() {
                    continue;
                }
                backfill_lines.insert(key.clone(), (backfill.field.clone(), backfill.line));
                found.push((
                    key,
                    Kind::Function,
                    backfill.file.clone(),
                    Arc::clone(&backfill.plan.body),
                ));
            }
        }
        let by_key: HashMap<Key, u32> = found
            .iter()
            .enumerate()
            .map(|(i, (key, ..))| (key.clone(), i as u32))
            .collect();
        // A callable's number by its key.
        let callable_number = |key: &Key| -> Option<u32> {
            let number = by_key.get(key).copied();
            if number.is_none()
                && let Some(pruning) = pruning
                && every.contains(key)
            {
                pruning.unkept(format!("the callable `{}`", key.as_str()));
            }
            number
        };
        // Each rule across an object's fields, whose body the type's
        // validator runs (area 2, "Rules across fields").
        let mut rule_bodies = HashMap::new();
        for &file in project.files(db) {
            for callable in jadpo_check::types::rule_callables(db, file) {
                let checked = typed_body(db, project, callable);
                if let Some(key) = checked.key.clone() {
                    rule_bodies.insert(key, Arc::clone(&checked.body));
                }
            }
        }
        // Every provider package's types read its provider's answers, a
        // package with no connection's too, whose recordings `jadpo
        // package check` decodes (chunk 5.5v7).
        let mut types = Types::new(Arc::clone(&graph), rule_bodies)
            .with_providers(
                jadpo_check::surface::homes(db, project)
                    .into_values()
                    .filter(|home| jadpo_check::connections::reach(db, project, home).is_some())
                    .map(|home| home.folder)
                    .collect(),
            )
            .with_sign_in_providers(jadpo_check::sign_in_providers::declared(db, project).clone())
            .with_hashed_failure_fields(
                jadpo_check::policy::flow::exits::failure_fields_holding(db, project).clone(),
            );
        if !backfills.is_empty() {
            let lookup = jadpo_check::lookups::Lookup::new(db, project);
            for (((backfill, (entity, field)), reads), held) in backfills
                .iter_mut()
                .zip(&backfill_fields)
                .zip(&backfill_reads)
                .zip(&backfill_rules)
            {
                let key =
                    jadpo_check::graph::field_key(&lookup, entity, std::slice::from_ref(field));
                backfill.validator = types.validator_id(&TypeRef::Field(key));
                // Each rule across the entity's fields it holds records to,
                // lowered as a write's is (chunk Q18).
                if !held.is_empty() {
                    let across = types
                        .named(entity)
                        .map(|key| types.across(&TypeRef::Node(key)))
                        .unwrap_or_default();
                    backfill.rules = held
                        .iter()
                        .filter_map(|held| {
                            Some(jadpo_std::migration::HeldRule {
                                name: format!("{entity}.{}", held.name),
                                rule: across.iter().find(|r| r.name == held.name)?.clone(),
                                fields: held.fields.clone(),
                            })
                        })
                        .collect();
                }
                // Each stored value it reads is held to its field's rules,
                // as a query's read is (chunk 5.9d).
                // A field kept as JSON, by its codec (chunk Q3b).
                let json_read: Vec<bool> = {
                    let mut out = Vec::new();
                    for column in &backfill.reads {
                        match column {
                            jadpo_std::read::Column::Part => {}
                            other => out.push(matches!(other, jadpo_std::read::Column::Json(_))),
                        }
                    }
                    out
                };
                backfill.held = reads
                    .iter()
                    .zip(json_read.iter().chain(std::iter::repeat(&false)))
                    .map(|(read, json)| {
                        if *json {
                            return None;
                        }
                        let read = read.as_ref()?;
                        let key = jadpo_check::graph::field_key(
                            &lookup,
                            entity,
                            std::slice::from_ref(read),
                        );
                        Some(jadpo_std::read::FieldRules {
                            field: format!("{entity}.{read}"),
                            validator: types.validator_id(&TypeRef::Field(key)),
                        })
                    })
                    .collect();
            }
        }
        // The types the JSON table numbers: each JSON-held field's, which
        // its column reads and its writes write (chunk 5.5w2b), then each
        // `json.read` and `json.write` call's.
        let json_types = std::cell::RefCell::new(Vec::new());
        let every_query: std::collections::HashSet<Key> = match pruning {
            Some(_) => jadpo_check::data::queries::query_models(db, project)
                .queries
                .iter()
                .map(|query| query.key.clone())
                .collect(),
            None => std::collections::HashSet::new(),
        };
        // A deployable keeps the queries it reaches, the `get` of each
        // entity the callables it keeps read one record of by `id`, the
        // prompts they ask for and the event types they emit and hear.
        let used = pruning.map(|pruning| {
            pruning.used(
                db,
                project,
                found.iter().map(|(_, _, _, body)| body.as_ref()),
            )
        });
        let (mut queries, entities, identity, webhooks) =
            queries::plans(db, project, &mut types, &json_types, &|key| {
                pruning.is_none_or(|pruning| pruning.keep.callables.contains(key))
                    || used.as_ref().is_some_and(|used| used.gets.contains(key))
            });
        // Each lookup the callables kept make (area 15, "Looking up one
        // person by email"; chunk 10.13b), run as a query is.
        let looked_up: std::collections::BTreeSet<(String, String)> = found
            .iter()
            .flat_map(|(_, _, _, body)| {
                body.calls()
                    .map(|(_, callee)| callee.clone())
                    .collect::<Vec<_>>()
            })
            .filter_map(|callee| match callee {
                jadpo_graph::body::Callee::Entity { entity, operation } => {
                    jadpo_std::read::lookup_field(&operation)
                        .map(|field| (types.name(&entity).to_string(), field.to_string()))
                }
                _ => None,
            })
            .collect();
        queries.extend(queries::lookup_plans(
            db,
            project,
            &mut types,
            &json_types,
            &looked_up,
        ));
        // Each invitation the callables kept redeem (area 9, "Joining by an
        // invitation"; chunk F3), run as a query is.
        let redeemed: std::collections::BTreeSet<String> = found
            .iter()
            .flat_map(|(_, _, _, body)| {
                body.calls()
                    .map(|(_, callee)| callee.clone())
                    .collect::<Vec<_>>()
            })
            .filter_map(|callee| match callee {
                jadpo_graph::body::Callee::Entity { entity, operation }
                    if operation == jadpo_check::policy::invitations::REDEEM =>
                {
                    Some(types.name(&entity).to_string())
                }
                _ => None,
            })
            .collect();
        queries.extend(queries::redeem_plans(
            db,
            project,
            &mut types,
            &json_types,
            &redeemed,
        ));
        // Every query a cache keeps, whether or not this deployable serves
        // the routes that read it, since each write it runs clears them
        // (area 5, "Caches"; chunk Q9): planned apart for a deployable,
        // whose own plan keeps only what it reaches.
        let is_cached =
            |key: &Key| jadpo_check::caches::query_cache(db, project, key.name()).is_some();
        let cached: Vec<queries::QueryPlan> = match pruning {
            None => queries
                .iter()
                .filter(|query| is_cached(&query.key))
                .cloned()
                .collect(),
            Some(_) => {
                let mut scratch = types.clone();
                let json = std::cell::RefCell::new(json_types.borrow().clone());
                queries::plans(db, project, &mut scratch, &json, &is_cached).0
            }
        };
        let query_ids: HashMap<Key, u32> = queries
            .iter()
            .enumerate()
            .map(|(i, plan)| (plan.key.clone(), i as u32))
            .collect();
        let entity_ids: HashMap<Key, u32> = entities
            .iter()
            .enumerate()
            .map(|(i, plan)| (plan.key.clone(), i as u32))
            .collect();
        let bodies: Vec<(Key, &Body)> = found
            .iter()
            .map(|(key, _, _, body)| (key.clone(), body.as_ref()))
            .collect();
        let config = config::plan(db, project, &mut types, &|name| {
            pruning.is_none_or(|pruning| pruning.keeps_setting(name))
        });
        let registry = jadpo_check::graph::registry(db, project);
        let setting_ids: HashMap<Key, u32> = config
            .fields
            .iter()
            .enumerate()
            .map(|(i, field)| (config::key(registry, &field.name), i as u32))
            .collect();
        // A setting's number by its key, noting for a deployable each one
        // a kept part asks for, and one it doesn't keep (chunk 8.1o3).
        let every_setting: std::collections::HashSet<Key> = match pruning {
            Some(_) => jadpo_check::config::config(db, project)
                .settings
                .iter()
                .map(|setting| config::key(registry, &setting.name))
                .collect(),
            None => std::collections::HashSet::new(),
        };
        let setting_names: Vec<String> = config
            .fields
            .iter()
            .map(|field| field.name.clone())
            .collect();
        let setting_of = |key: &Key| -> Option<u32> {
            let number = setting_ids.get(key).copied();
            if let Some(pruning) = pruning {
                match number.and_then(|at| setting_names.get(at as usize)) {
                    Some(name) => pruning.asked(name),
                    None if every_setting.contains(key) => {
                        pruning.unkept(format!("the setting `{}`", key.name()));
                    }
                    None => {}
                }
            }
            number
        };
        let setting_number = |name: &str| setting_of(&config::key(registry, name));
        let (mut writes, write_ids) = writes::plans(db, project, &mut types, &bodies, &json_types);
        // What the test generated for each person entity makes and erases
        // (area 13; chunk W2b), which only `jadpo test` runs, so a
        // deployable plans none.
        let mut erasure_tests = if pruning.is_none() {
            writes::erasure_tests(db, project, &mut types, &json_types)
        } else {
            Vec::new()
        };
        // Each audited entity's entries are emitted as `AuditEntryRecorded`
        // to its subscribers (area 16, "Sending audit entries elsewhere").
        let audit_subscribers = audit::subscribers(db, project);
        let erasure_creates = erasure_tests
            .iter_mut()
            .flat_map(|test| test.makes.iter_mut().map(|making| &mut making.create));
        for plan in writes
            .iter_mut()
            .map(|write| &mut write.plan)
            .chain(erasure_creates)
        {
            if let Some(audit) = &mut plan.audit {
                audit.subscribers = audit_subscribers.clone();
            }
            for reached in plan
                .cascades
                .iter_mut()
                .flat_map(|cascades| &mut cascades.reached)
            {
                reached.plan.subscribers = audit_subscribers.clone();
            }
        }
        let histories = audit::histories(db, project, &mut types, &json_types);
        let history_ids: HashMap<Key, u32> = histories
            .iter()
            .enumerate()
            .map(|(i, (key, _))| (key.clone(), i as u32))
            .collect();
        // Each person entity's `export` (area 15, "Export").
        // A deployable keeps only those its callables call, so it reads no
        // retention setting it has no use for.
        let exported: std::collections::HashSet<Key> = bodies
            .iter()
            .flat_map(|(_, body)| body.calls())
            .filter_map(|(_, callee)| match callee {
                jadpo_graph::body::Callee::Entity { entity, operation }
                    if operation == "export" =>
                {
                    Some(entity.clone())
                }
                _ => None,
            })
            .collect();
        // A data request's export and erasure read the person's records
        // whether or not the application's own code ever does (area 15).
        let requested: Option<Key> = jadpo_check::privacy::privacy(db, project)
            .takes_requests()
            .then(|| {
                let identity = jadpo_check::identity::identity(db, project);
                let user = identity.variant(jadpo_std::http::PrincipalKind::User)?;
                types.named(&user.entity)
            })
            .flatten();
        let keep_export = |key: &Key| {
            pruning.is_none() || exported.contains(key) || requested.as_ref() == Some(key)
        };
        let exports = export::plans(
            db,
            project,
            &mut types,
            &json_types,
            &keep_export,
            &setting_number,
        );
        let export_ids: HashMap<Key, u32> = exports
            .iter()
            .enumerate()
            .map(|(i, (key, _))| (key.clone(), i as u32))
            .collect();
        // Each `Entity.field_upload()` its bodies call (area 16,
        // "Uploading").
        let wanted_uploads: std::collections::BTreeSet<(Key, String)> = bodies
            .iter()
            .flat_map(|(_, body)| body.calls())
            .filter_map(|(_, callee)| match callee {
                jadpo_graph::body::Callee::Entity { entity, operation } => {
                    jadpo_std::files::upload_field(operation)
                        .map(|field| (entity.clone(), field.to_string()))
                }
                _ => None,
            })
            .collect();
        let uploads = policy::uploads(db, project, &mut types, &json_types, &wanted_uploads);
        let upload_ids: HashMap<(Key, String), u32> = uploads
            .iter()
            .enumerate()
            .map(|(i, (key, _))| (key.clone(), i as u32))
            .collect();
        let gates = policy::gates(db, project, &mut types, &json_types, &|action| {
            action == jadpo_std::http::PRIVACY_CREATE_REQUEST
                || pruning.is_none_or(|_| {
                    found
                        .iter()
                        .any(|(key, kind, ..)| *kind == Kind::Action && key.name() == action)
                })
        });
        // What each action that looks a person up is checked against as it
        // starts, when its line names roles held in a record (chunk
        // 10.13b).
        let mut lookup_gates: HashMap<String, jadpo_std::policy::Gate> = HashMap::new();
        for (key, kind, _, body) in &found {
            let looks_up = *kind == Kind::Action
                && body.calls().any(|(_, callee)| {
                    matches!(callee, jadpo_graph::body::Callee::Entity { operation, .. }
                        if jadpo_std::read::lookup_field(operation).is_some())
                });
            if !looks_up || gates.contains_key(key.name()) {
                continue;
            }
            let params: Vec<TypeRef> = body
                .params
                .iter()
                .map(|param| body.local(*param).ty.clone())
                .collect();
            if let Some(gate) =
                policy::lookup_gate(db, project, &mut types, &json_types, key.name(), &params)
            {
                lookup_gates.insert(key.name().to_string(), gate);
            }
        }
        let model = jadpo_check::data::data_model(db, project);
        // An entity's purge and retentions run where schedules run.
        let mut purges: Vec<PurgePlan> = if pruning.is_none_or(|pruning| pruning.runs().schedules) {
            // Someone who signs in goes with their sign-in state, in the
            // tables their store holds (area 15; chunks P2 and P4).
            let sign_in = purge::sign_in_state(db, project);
            // A record owning OAuth grants goes with them (chunk K12c).
            let granting = writes::granting_entities(db, project);
            let mut purges: Vec<PurgePlan> = model
                .entities
                .iter()
                .flat_map(|entity| {
                    purge::plans(model, entity, &setting_number, (&sign_in, &granting))
                })
                .collect();
            // An event's or an email's field's retention clears the value
            // in each store keeping an outbox (area 15; chunk P13).
            let schema = jadpo_check::data::schema(db, project);
            let outboxes: Vec<(String, bool)> = schema
                .stores
                .iter()
                .filter(|(_, store)| store.tables.contains_key(jadpo_std::system::OUTBOX.table))
                .map(|(name, store)| {
                    (
                        name.clone(),
                        store
                            .tables
                            .contains_key(jadpo_std::system::PARKED_MESSAGES.table),
                    )
                })
                .collect();
            for found in jadpo_check::data::event_retention::event_retentions(db, project).iter() {
                purges.extend(purge::event_field(found, &outboxes, &setting_number));
            }
            purges
        } else {
            Vec::new()
        };
        // The field key's re-seal runs where schedules run, and the key
        // goes wherever a sealed field is read or written, which only a
        // project keeping none has no need of (area 15; chunk P9).
        let reseals = if pruning.is_none_or(|pruning| pruning.runs().schedules) {
            purge::reseals(model, kept_in(db, project).as_deref())
        } else {
            Vec::new()
        };
        // Where `telemetry:` sends, its settings asked for as any other
        // setting a kept part reads (chunk O1).
        let telemetry =
            jadpo_check::telemetry::section(db, project).plan(&|name| setting_number(name));
        let field_key = jadpo_check::data::sealed::field_key(db, project)
            .setting
            .as_ref()
            .filter(|_| jadpo_check::data::sealed::any_sealed(db, project))
            .and_then(|name| setting_number(name));
        let mut constants = Vec::new();
        let mut json_types = json_types.into_inner();
        // Each prompt's entry, and the type of each field its text writes,
        // read from its type's field nodes (area 21).
        let mut prompts = jadpo_check::prompts::plan(db, project);
        // A kept call asking for a prompt a deployable doesn't keep is
        // noted.
        let every_prompt: std::collections::HashSet<String> = match pruning {
            Some(_) => prompts
                .entries
                .iter()
                .map(|entry| entry.key.clone())
                .collect(),
            None => std::collections::HashSet::new(),
        };
        if let Some(used) = &used {
            prompts
                .entries
                .retain(|entry| used.prompts.contains(&entry.key));
        }
        let prompt_fields: HashMap<String, (u32, Vec<TypeRef>)> = prompts
            .entries
            .iter()
            .enumerate()
            .filter_map(|(at, entry)| {
                let node = graph.get(&jadpo_check::graph::registry(db, project).key(
                    Kind::Prompt,
                    &entry.key,
                    None,
                ))?;
                let parent = node.parent.clone()?;
                let fields = entry
                    .fields
                    .iter()
                    .map(|field| {
                        graph
                            .nodes()
                            .iter()
                            .find(|child| {
                                child.kind == Kind::Field
                                    && child.parent.as_ref() == Some(&parent)
                                    && child.name.rsplit('.').next() == Some(field.name.as_str())
                            })
                            .map_or(TypeRef::None, |child| TypeRef::Field(child.key.clone()))
                    })
                    .collect();
                Some((entry.key.clone(), (at as u32, fields)))
            })
            .collect();
        // Every connection, with its driver and the targets it runs on
        // (area 11; chunk 8.1d), and each provider operation's number, which
        // a call's site names it by (chunk 8.1d2).
        let connections = connections::table(db, project, &setting_number, &|name, kind| {
            pruning.is_none_or(|pruning| pruning.keeps_connection(name, kind))
        });
        let numbering = providers::Numbering::new(db, project, &connections);
        // The operation a call's site calls, noting for a deployable one
        // through a connection it doesn't keep (chunk 8.1o3).
        let declared_connections = &jadpo_check::data::connections(db, project).declared;
        let called = |file: &str, connection: &str, operation: &str| {
            let called = numbering.called(file, connection, operation);
            if let Some(pruning) = pruning
                && called == jadpo_std::provider::Called::default()
                && declared_connections
                    .iter()
                    .any(|(name, _)| name == connection)
            {
                pruning.unkept(format!("the connection `{connection}`"));
            }
            called
        };
        // A query's number by its key.
        let query_number = |key: &Key| -> Option<u32> {
            let number = query_ids.get(key).copied();
            if number.is_none()
                && let Some(pruning) = pruning
                && every_query.contains(key)
            {
                pruning.unkept(format!("the query `{}`", key.as_str()));
            }
            number
        };
        let mut callables = Vec::with_capacity(found.len());
        // The dev and test section (chunk 8.1e): each test's key, and
        // what each test gives itself.
        let mut testing = jadpo_std::testing::TestingPlan::default();
        // Each callable's number by its key, but a test's.
        let mut keyed: BTreeMap<String, u32> = BTreeMap::new();
        // What the runtime keeps for an action with several changing calls
        // (area 12; chunk 7.5b).
        let record_plans = jadpo_check::types::record_plans(db, project);
        // The stores each action and fixture writes (area 6).
        let written = jadpo_check::types::written_stores(db, project);
        // Each `batches.each` call, as its site decodes it (area 12).
        let mut batch_sites: Vec<sites::BatchSite> = Vec::new();
        for (key, kind, file, body) in found {
            let node = graph.get(&key);
            let name = node.map_or(key.name(), |node| node.name.as_str());
            let backfill = backfill_lines.get(&key);
            let label = match (kind, backfill) {
                (_, Some((field, _))) => format!("backfill {field}"),
                // An email's template: `email accounts.WelcomeEmail html`.
                _ if node.is_none() && key.name().starts_with("email ") => key.name().to_string(),
                (Kind::Test, _) => format!("test \"{name}\""),
                (kind, _) => format!("{} {name}", kind.word()),
            };
            let line = node
                .and_then(|node| node.place.as_ref())
                .map_or(backfill.map_or(1, |(_, line)| *line), |place| place.lines.0);
            let isolation = node.and_then(|node| node.isolation()).unwrap_or_default();
            let text = files.get(&file).map(String::as_str).unwrap_or_default();
            let entity = |key: &Key| entity_ids.get(key).copied();
            let history = |key: &Key| history_ids.get(key).copied();
            let export = |key: &Key| export_ids.get(key).copied();
            let upload =
                |key: &Key, field: &str| upload_ids.get(&(key.clone(), field.to_string())).copied();
            let write = |site: u32| write_ids.get(&(key.clone(), site)).copied();
            let sites = sites::Decoder {
                types: &mut types,
                constants: &mut constants,
                callable: &callable_number,
                query: &query_number,
                entity: &entity,
                history: &history,
                export: &export,
                upload: &upload,
                write: &write,
                setting: &setting_of,
                flag: &|key: &Key| flags::number(db, project, key.name()),
                json: &mut json_types,
                prompt: &|key: &str| {
                    let fields = prompt_fields.get(key).cloned();
                    if fields.is_none()
                        && let Some(pruning) = pruning
                        && every_prompt.contains(key)
                    {
                        pruning.unkept(format!("the prompt `{key}`"));
                    }
                    fields
                },
                schema: &|ty: &TypeRef| {
                    jadpo_check::ai::schema(
                        &graph,
                        jadpo_check::locales::locales(db, project).plan.as_ref(),
                        ty,
                    )
                },
                starter: &key,
                batches: &mut batch_sites,
                called: &|connection: &str, operation: &str| called(&file, connection, operation),
            }
            .body(&body, text);
            let gate = (kind == Kind::Action)
                .then(|| gates.get(key.name()).cloned())
                .flatten()
                .or_else(|| {
                    // An action looking a person up is checked as it starts,
                    // in the record its line's role is held in (chunk
                    // 10.13b).
                    (kind == Kind::Action)
                        .then(|| lookup_gates.get(key.name()).cloned())
                        .flatten()
                });
            let caller = body
                .params
                .iter()
                .position(|param| {
                    body.locals
                        .get(param.0 as usize)
                        .is_some_and(|local| holds_caller(&local.ty))
                })
                .and_then(|at| u32::try_from(at).ok());
            let settings: Vec<(u32, String)> = overrides
                .get(&key)
                .into_iter()
                .flatten()
                .filter_map(|(name, text)| {
                    let at = setting_ids.get(&config::key(
                        jadpo_check::graph::registry(db, project),
                        name,
                    ))?;
                    Some((*at, text.clone()))
                })
                .collect();
            let clock = clocks.get(&key).copied();
            let given_flags = test_flags.get(&key).cloned().unwrap_or_default();
            let number = u32::try_from(callables.len()).unwrap_or(u32::MAX);
            if kind == Kind::Test {
                testing.tests.insert(key.as_str().to_string(), number);
                if !settings.is_empty() || clock.is_some() || !given_flags.is_empty() {
                    testing.setups.insert(
                        number,
                        jadpo_std::testing::TestSetup {
                            settings,
                            clock,
                            flags: given_flags,
                        },
                    );
                }
            } else {
                keyed.insert(key.as_str().to_string(), number);
            }
            let outbox = (kind == Kind::Action)
                .then(|| jadpo_check::events::outbox_store(db, project, key.name()))
                .flatten();
            let record = record_plans.get(&key).cloned();
            // Where its transaction is (area 6, "One store per action";
            // chunk Q5): the store it writes, else its outbox's or its
            // record's, so a read of any other store runs outside it.
            let store = matches!(kind, Kind::Action | Kind::Fixture)
                .then(|| {
                    written
                        .get(key.name())
                        .and_then(|stores| stores.keys().next().cloned())
                        .or_else(|| outbox.clone())
                        .or_else(|| record.as_ref().map(|record| record.store.clone()))
                })
                .flatten();
            let paths = jadpo_graph::paths::number(&body);
            let digest = graph
                .get(&key)
                .and_then(|node| node.digest.as_ref())
                .map(jadpo_graph::Digest::short)
                .unwrap_or_default();
            let shape = jadpo_graph::flow::shape(
                &body,
                &paths,
                &|callee: &Key| by_key.get(callee).copied(),
                jadpo_graph::flow::identity(&key, &digest),
            );
            callables.push(CallablePlan {
                outbox,
                store,
                record,
                key,
                kind,
                file,
                label,
                line,
                paths,
                shape,
                body,
                sites,
                isolation,
                gate,
                caller,
            });
        }
        // Each batch's run: the query it walks, the store it is kept in and
        // the level its batches begin their transactions at, repeatable
        // read when an action it calls loads a record (area 12).
        let mut batches: Vec<jadpo_std::batch::BatchPlan> = Vec::new();
        let mut batch_numbers: Vec<Option<u32>> = Vec::new();
        let run_stores = jadpo_check::types::file_run_stores(db, project);
        // An action that makes outside calls runs each item, and
        // `finished:`, as a batch of its own (area 12, chunk 7.4b).
        let outside = jadpo_check::types::outside_calls(db, project);
        let calling =
            |(key, call): (Key, jadpo_std::batch::BatchCall)| jadpo_std::batch::BatchCall {
                calls: outside
                    .get(&key)
                    .is_some_and(|outside| outside.calls.is_some()),
                ..call
            };
        for plan in batch_sites.into_iter().map(|site| {
            // A query's pages, kept in its store; or a file's rows, kept
            // where the run's actions write (chunk 6.4b).
            let (from, store) = match (&site.file, &site.listed) {
                (_, Some(listed)) => (
                    jadpo_std::batch::BatchFrom::Listed(listed.clone()),
                    run_stores.get(&site.starter).cloned().flatten()?,
                ),
                (Some((format, row, ty)), None) => (
                    jadpo_std::batch::BatchFrom::File(jadpo_std::batch::FileRows {
                        format: *format,
                        row: *row,
                        columns: row_columns(db, project, ty),
                        items_at: site.items_at.clone(),
                        max_unpacked: site.max_unpacked,
                        encoding: site.encoding,
                    }),
                    run_stores.get(&site.starter).cloned().flatten()?,
                ),
                (None, None) => {
                    let read = queries.get(site.query? as usize)?.read.clone();
                    let store = read.store.clone();
                    (jadpo_std::batch::BatchFrom::Query(Box::new(read)), store)
                }
            };
            // `each:` calls an action, or gives a writer's row (chunk
            // 6.4b2).
            let (each, to) = match &site.write {
                Some(write) => (
                    jadpo_std::batch::BatchEach::Row(write.each.clone()),
                    Some(jadpo_std::batch::FileWrite {
                        format: write.format,
                        store: write.store.clone(),
                        row: write.row,
                        columns: row_columns(db, project, &write.row_ty),
                        name: write.name,
                        csv_format: write.csv_format,
                    }),
                ),
                None => (
                    jadpo_std::batch::BatchEach::Action(calling(site.each.clone()?)),
                    None,
                ),
            };
            let isolation = [&site.each, &site.finished]
                .into_iter()
                .flatten()
                .map(|(key, _)| {
                    graph
                        .get(key)
                        .and_then(|node| node.isolation())
                        .unwrap_or_default()
                })
                .max()
                .unwrap_or(Isolation::ReadCommitted);
            // A provider's list whose `each:` action makes outside calls
            // keeps its place by its items' `id`s rather than by its next
            // page's cursor (chunk J6), so a deploy that makes `each:`
            // start or stop calling out changes what a run's position
            // means, and ends a run started the other way.
            let shape = match (&from, &each) {
                (
                    jadpo_std::batch::BatchFrom::Listed(_),
                    jadpo_std::batch::BatchEach::Action(call),
                ) if call.calls => format!("{} item by id", site.shape),
                _ => site.shape,
            };
            Some(jadpo_std::batch::BatchPlan {
                name: site.name,
                shape,
                store,
                isolation,
                from,
                captured: site.captured,
                from_args: site.from_args,
                each,
                to,
                finished: site.finished.map(calling),
                key: site.key,
                tenant: jadpo_check::batches::run_tenant(
                    db,
                    project,
                    &site.saved_types,
                    site.key_type.as_ref(),
                ),
            })
        }) {
            // A call whose query or action has no plan is refused by the
            // checker; its site finds no batch.
            batch_numbers.push(plan.map(|plan| {
                batches.push(plan);
                (batches.len() - 1) as u32
            }));
        }
        // Each event type, numbered after every other so their numbers
        // don't move: the outbox keeps its payload as the type's contract
        // JSON, written and read by its codec (area 12; chunk 5.9b). No
        // job takes arguments yet (a schedule's `run:` takes none); a
        // batch's saved values were numbered with its site (chunk 6.4).
        let events = event_types(&graph)
            .into_iter()
            .filter(|key| used.as_ref().is_none_or(|used| used.events.contains(key)))
            .map(|key| {
                let ty = TypeRef::Node(key.clone());
                let number = match json_types.iter().position(|known| *known == ty) {
                    Some(at) => at,
                    None => {
                        json_types.push(ty);
                        json_types.len() - 1
                    }
                };
                jadpo_std::http::EventJson {
                    key: key.as_str().to_string(),
                    number: u32::try_from(number).unwrap_or(u32::MAX),
                }
            })
            .collect();
        // Each structured field the latest migration reads or writes as
        // JSON, by its field's type, as a query reads it (chunk 5.9c).
        let mut migration_json = Vec::new();
        if with_backfills {
            for stored in jadpo_check::data::migrations::stored_json_fields(db, project) {
                let Some(id) =
                    graph.named(Kind::Field, &format!("{}.{}", stored.entity, stored.name))
                else {
                    continue;
                };
                let mut ty = TypeRef::Field(graph.node(id).key.clone());
                // By the names born with, as its column stores it (area 5).
                if let Some(field) = jadpo_check::data::data_model(db, project)
                    .entity(&stored.entity)
                    .and_then(|entity| entity.fields.iter().find(|f| f.name == stored.name))
                {
                    ty = crate::queries::stored_json(field, ty);
                }
                let number = match json_types.iter().position(|known| *known == ty) {
                    Some(at) => at,
                    None => {
                        json_types.push(ty);
                        json_types.len() - 1
                    }
                };
                migration_json.push(MigrationJson {
                    migration: stored.migration,
                    field: stored.field,
                    number: u32::try_from(number).unwrap_or(u32::MAX),
                });
            }
            // A swapped type inside a value kept as JSON is written, once
            // converted, by the standard type's own codec (chunk Q19).
            for backfill in backfills.iter_mut() {
                if let Some(jadpo_std::migration::Swap {
                    standard,
                    held: jadpo_std::migration::Held::Inside { number, .. },
                    ..
                }) = &mut backfill.swap
                {
                    let ty = TypeRef::Std(standard.clone(), Vec::new());
                    let at = match json_types.iter().position(|known| *known == ty) {
                        Some(at) => at,
                        None => {
                            json_types.push(ty);
                            json_types.len() - 1
                        }
                    };
                    *number = u32::try_from(at).unwrap_or(u32::MAX);
                }
            }
            // A field kept as JSON that a backfill in Jadpo reads, by its
            // field's type, as a query reads it (chunk Q3b).
            let model = jadpo_check::data::data_model(db, project);
            for ((backfill, (entity, _)), names) in backfills
                .iter_mut()
                .zip(&backfill_fields)
                .zip(&backfill_reads)
            {
                let mut names = names.iter();
                for column in backfill.reads.iter_mut() {
                    if matches!(column, jadpo_std::read::Column::Part) {
                        continue;
                    }
                    let name = names.next().cloned().flatten();
                    let jadpo_std::read::Column::Json(number) = column else {
                        continue;
                    };
                    let Some(name) = name else {
                        continue;
                    };
                    let Some(id) = graph.named(Kind::Field, &format!("{entity}.{name}")) else {
                        continue;
                    };
                    let mut ty = TypeRef::Field(graph.node(id).key.clone());
                    if let Some(field) = model
                        .entity(entity)
                        .and_then(|e| e.fields.iter().find(|f| f.name == name))
                    {
                        ty = crate::queries::stored_json(field, ty);
                    }
                    let at = match json_types.iter().position(|known| *known == ty) {
                        Some(at) => at,
                        None => {
                            json_types.push(ty);
                            json_types.len() - 1
                        }
                    };
                    *number = u32::try_from(at).unwrap_or(u32::MAX);
                }
            }
        }
        // Each provider operation's input and output (area 11, chunk 7.2c).
        // A deployable keeps a recording of nothing, and the webhooks, polls
        // and queues only where it serves or runs them (chunk 8.1o3).
        let parts = match pruning {
            Some(pruning) => providers::Parts {
                recordings: false,
                webhooks: pruning.keep.serves(jadpo_check::webhooks::DEFAULT_PREFIX),
                polls: pruning.runs().schedules,
                queues: pruning.runs().subscribers,
            },
            None => providers::Parts::EVERY,
        };
        let (providers, recordings) = providers::plan(
            db,
            project,
            &mut types,
            &setting_number,
            &mut json_types,
            &connections,
            &numbering,
            parts,
        );
        // What `jadpo call` reads each query's and action's arguments and
        // writes its result with (chunk E0d), in a plan built for it.
        let call_targets = if with_calls {
            call_targets(&graph, &callables, &queries, &by_key, &mut json_types)
        } else {
            Vec::new()
        };
        let mut json = routes::json_table(db, project, &mut types, &json_types);
        json.events = events;
        let mut routes =
            routes::table(db, project, &mut types, &callable_number, &queries, pruning);
        // A bulk email's unsubscribe checks its token against the key
        // `bulk: { signing_key: }` reads (chunk L2e).
        let bulk_key = jadpo_check::emails::settings(db, project)
            .bulk
            .as_ref()
            .and_then(|bulk| bulk.signing_key.as_deref())
            .and_then(setting_number);
        for route in &mut routes.routes {
            if let jadpo_std::http::Run::Unsubscribe { key, .. } = &mut route.run {
                *key = bulk_key;
            }
        }
        // How a route's bot check is made through its connection's package
        // (area 16, "Bot protection"; chunk C5), where a route is checked.
        if routes.routes.iter().any(|route| route.bot_check) {
            routes.bot_check = jadpo_check::bot_check::model(db, project)
                .as_ref()
                .and_then(|model| bot_check_plan(model, &numbering, &setting_number));
        }
        // `GET <prefix>/flags` answers a tenant's flags only to its
        // members (chunk B17).
        if jadpo_check::flags::flags(db, project)
            .flags
            .iter()
            .any(|flag| flag.client && flag.by_tenant)
        {
            // Its statement reads no JSON, so it numbers no JSON type.
            let no_json = std::cell::RefCell::new(Vec::new());
            let member = policy::tenant_member(db, project, &mut types, &no_json);
            for route in &mut routes.routes {
                if let jadpo_std::http::Run::Flags { member: held, .. } = &mut route.run {
                    held.clone_from(&member);
                }
            }
        }
        // What each committed change clears, from every cache the
        // application keeps (area 5, "Caches"; chunk Q9).
        let tables = caches::Tables::of(db, project);
        let caching = caches::Caching::of(
            &tables,
            cached
                .iter()
                .filter_map(|query| caches::route_cache(db, project, &tables, query))
                .chain(caches::record_caches(db, project, &tables, &queries)),
        );
        routes.revisions = caching.longest_keep();
        for write in &mut writes {
            write.plan.clears = caching.of_write(&write.plan);
        }
        for purge in &mut purges {
            purge.clears = caching.of_purge(purge);
        }
        routes.identity = identity;
        // A grant's tokens are sealed with the key `grants: {
        // encryption_key: }` reads (chunk K12).
        if let Some(grants) = routes
            .identity
            .as_mut()
            .and_then(|identity| identity.grants.as_mut())
        {
            grants.encryption_key = jadpo_check::grants::grants(db, project)
                .key
                .as_deref()
                .and_then(setting_number);
        }
        // A deployable keeps a method's signing key only where an API it
        // serves takes that method, and the browser session's origin only
        // where one takes browser sessions, whose cookie writes it checks
        // and whose passkey and magic-link routes it serves (chunk 8.4c):
        // one serving none starts without them. Who signs in stays, for
        // the credentials an action issues.
        if pruning.is_some()
            && let Some(identity) = routes.identity.as_mut()
        {
            let taken = |method: jadpo_std::AuthenticationMethod| {
                routes.apis.iter().any(|api| api.methods.contains(&method))
            };
            identity.signing_keys.retain(|(method, _)| taken(*method));
            if !taken(jadpo_std::AuthenticationMethod::ExternalToken) {
                identity.external_token = None;
            }
            if !taken(jadpo_std::AuthenticationMethod::BrowserSession) {
                // A passkey's answer is checked against the origin, so a
                // route a person confirms with one keeps it (chunk R1).
                if !routes.routes.iter().any(|route| route.confirm) {
                    identity.origin = None;
                }
                identity.providers = None;
            }
        }
        // Who may make a data request for someone else (area 15, "Made by
        // staff"), as its line under `actions:` says.
        if let Some(privacy) = routes
            .identity
            .as_mut()
            .and_then(|identity| identity.privacy.as_mut())
        {
            privacy.create_request = gates.get(jadpo_std::http::PRIVACY_CREATE_REQUEST).cloned();
        }
        // The action `on_first_sign_in:` names, by its callable's number
        // (area 8, "A person the app has not seen"), where a deployable
        // keeps it: one that serves no API redeems no link and signs no
        // external token in.
        if let Some(identity) = routes.identity.as_mut()
            && let Some(name) = &jadpo_check::identity::first_sign_in_action(db, project).0
        {
            let lookup = jadpo_check::lookups::Lookup::new(db, project);
            let number = jadpo_check::graph::declaration_key(&lookup, name)
                .filter(|key| {
                    pruning.is_none_or(|pruning| {
                        pruning.keep.callables.contains(key)
                            || pruning
                                .keep
                                .serves
                                .iter()
                                .any(|api| api != jadpo_check::webhooks::DEFAULT_PREFIX)
                    })
                })
                .and_then(|key| callable_number(&key));
            if let Some(magic) = identity.magic_links.as_mut() {
                magic.first_sign_in = number;
            }
            if let Some(first) = identity
                .external_token
                .as_mut()
                .and_then(|external| external.first_sign_in.as_mut())
            {
                first.action = number;
            }
            if let Some(providers) = identity.providers.as_mut() {
                providers.first_sign_in.action = number;
            }
        }
        let running = pruning.is_none_or(|pruning| pruning.runs().subscribers);
        let mut events = events_plan(
            db,
            project,
            &callable_number,
            &numbering,
            &setting_number,
            running,
        );
        // What each webhooks entity's operations run, which a deployable
        // serving its routes needs whether or not it delivers (chunks C1b
        // and C1c).
        events.webhooks = webhooks;
        // Each store's share of an erasure clears everything every cache
        // holds (area 15, "What erasure reaches"; chunk Q9).
        events.erasure.clears = caching.everything();
        // Where the log is served to a backup service's own key, and the
        // setting that key is (area 15, "What a backup service reads";
        // chunk O5).
        let privacy = jadpo_check::privacy::privacy(db, project);
        events.erasure.reader = events
            .erasure
            .log
            .as_ref()
            .and(privacy.reader.as_deref())
            .zip(privacy.reader_path())
            .and_then(|(name, path)| {
                Some(jadpo_std::erasure::LogReader {
                    path,
                    key: setting_number(name)?,
                })
            });
        let schedules = schedules_plan(
            db,
            project,
            &callable_number,
            &purges,
            pruning.is_none_or(|pruning| pruning.runs().schedules),
        );
        let build = graph.digest();
        // The key a record of several changing calls is sealed with, which
        // a plan keeps only when it keeps such an action, the whole app's
        // as a deployable's.
        let steps_key = jadpo_check::types::steps_settings(db, project)
            .encryption_key
            .as_ref()
            .filter(|_| callables.iter().any(|callable| callable.record.is_some()))
            .and_then(|name| setting_number(name));
        routes.client_address = jadpo_check::client_address::client_address(db, project)
            .plan
            .clone();
        // Numbered from every limit the app writes, so a limit has one
        // namespace in every deployable; each keeps the bindings its own
        // routes count, and those of the default limits.
        routes.rate_limits = jadpo_check::rate_limits::store_plan(db, project).map(|mut store| {
            let counted: Vec<jadpo_std::http::RateLimit> = routes
                .routes
                .iter()
                .filter_map(|route| route.rate_limit.as_ref()?.own().map(|own| own.limit))
                .chain(jadpo_std::http::COUNTED_LIMITS)
                .collect();
            store
                .bindings
                .retain(|binding| counted.contains(&binding.limit));
            store
        });
        // The connection `ai:` names, its address and its models (area 21;
        // chunk 5.5v3).
        // A deployable keeps it only when it reaches the model (chunk
        // 8.1o3).
        let asks_a_model = jadpo_check::ai::settings(db, project)
            .connection
            .as_ref()
            .is_some_and(|name| {
                pruning.is_none_or(|pruning| pruning.keep.connections.contains(name))
            });
        let ai = if !asks_a_model {
            None
        } else {
            let settings = jadpo_check::ai::settings(db, project);
            let connections = jadpo_check::ai::model_connections(db, project);
            let number = &setting_number;
            // What its calls may spend, and where that is counted
            // (chunk 5.5v5).
            let limits = settings.limits.store.as_ref().and_then(|store| {
                Some(jadpo_std::ai::AiLimits {
                    store: store.clone(),
                    per_request: settings.limits.per_request,
                    per_day: settings.limits.per_day?,
                    cost: match &settings.limits.cost {
                        Some(setting) => Some(number(setting)?),
                        None => None,
                    },
                    per_caller_per_day: settings.limits.per_caller_per_day,
                })
            });
            // The prices it sets for its models (chunk 5.5v7).
            let prices: Vec<jadpo_std::ai::AiPriceSetting> = settings
                .prices
                .iter()
                .filter_map(|price| {
                    Some(jadpo_std::ai::AiPriceSetting {
                        model: price.model.clone(),
                        input: number(&price.input)?,
                        cached: match &price.cached {
                            Some(setting) => Some(number(setting)?),
                            None => None,
                        },
                        output: number(&price.output)?,
                    })
                })
                .collect();
            // The prompts whose calls are kept, and where (chunk K6).
            let keep = kept_in(db, project).and_then(|store| {
                let read = settings.keep.as_ref()?;
                Some(jadpo_std::ai::AiKeep {
                    prompts: read.prompts.clone(),
                    store,
                    keep_ms: read.keep_ms?,
                })
            });
            settings.connection.as_ref().and_then(|name| {
                let models = settings
                    .models
                    .iter()
                    .filter_map(|(model, setting)| Some((model.clone(), number(setting)?)))
                    .collect();
                if let Some(connection) = connections.list.iter().find(|found| found.name == *name)
                {
                    let url = match connection.url.as_ref()? {
                        jadpo_check::ai::ModelUrl::Setting(setting) => {
                            jadpo_std::ai::AiUrl::Setting(number(setting)?)
                        }
                        jadpo_check::ai::ModelUrl::Written(text) => {
                            jadpo_std::ai::AiUrl::Written(text.clone())
                        }
                    };
                    return Some(jadpo_std::ai::AiPlan {
                        connection: name.clone(),
                        driver: jadpo_std::ai::AiDriver::OpenAiCompatible(url),
                        models,
                        schema: jadpo_std::ai::SchemaMode::StrictSubset,
                        limits,
                        prices,
                        keep: keep.clone(),
                    });
                }
                // A package filling `ai` (chunk 5.5v3b).
                let connection = jadpo_check::connections::package_connections(db, project)
                    .connections
                    .iter()
                    .find(|found| found.name == *name)?;
                let mapping = jadpo_check::ai_mapping::mappings(db, project)
                    .of
                    .get(&connection.folder)?;
                let called =
                    |operation: &str| numbering.number(name, operation).unwrap_or(u32::MAX);
                let package = ai_package(mapping, connection, &number, &called)?;
                Some(jadpo_std::ai::AiPlan {
                    connection: name.clone(),
                    driver: jadpo_std::ai::AiDriver::Package(Box::new(package)),
                    models,
                    schema: mapping.schema,
                    limits,
                    prices,
                    keep: keep.clone(),
                })
            })
        };
        // Every recording of a prompt's answer (chunk 5.5v4), decoded by
        // `jadpo test` through each type the prompt's calls ask for.
        let prompt_recordings = {
            let analysis = jadpo_check::prompts::analysis(db, project);
            jadpo_check::prompt_recordings::recordings(db, project)
                .iter()
                .filter_map(|found| {
                    let text = found.text.clone().ok()?;
                    let beside =
                        jadpo_check::prompt_recordings::beside_its_prompt(db, project, found);
                    let mut answers: Vec<u32> = Vec::new();
                    for callable in &callables {
                        for site in &callable.sites {
                            if let Decoded::Generate(generate) = &site.decoded
                                && generate.prompt == found.prompt
                                && !answers.contains(&generate.answer)
                            {
                                answers.push(generate.answer);
                            }
                        }
                    }
                    Some(jadpo_std::embed::PromptRecording {
                        file: found.file.clone(),
                        prompt: found.prompt.clone(),
                        name: found.name.clone(),
                        version: beside
                            .then(|| analysis.prompt(&found.prompt))
                            .flatten()
                            .and_then(|facts| {
                                facts
                                    .digest
                                    .as_ref()
                                    .map(|digest| format!("{}@{digest}", facts.key))
                            }),
                        answers,
                        text,
                    })
                })
                .collect()
        };
        testing.operation_recordings = recordings.operations;
        testing.recorded = recordings.recorded;
        testing.prompt_recordings = prompt_recordings;
        testing.erasures = erasure_tests;
        let (validators, shapes, failures) = types.take_tables();
        // What a recording of a failing request keeps only as a keyed
        // hash (area 17, "Replaying a production request"; chunk E1b).
        routes.personal.types = personal_types(db, project, &shapes);
        // What compiled code's sites name by number (chunk 8.1f): each
        // outside call's site, numbered in callable and site order.
        let mut calls = Vec::new();
        let mut call_numbers = HashMap::new();
        for (number, callable) in callables.iter().enumerate() {
            for (at, site) in callable.sites.iter().enumerate() {
                use jadpo_std::compiled::CallPlan;
                let call = match &site.decoded {
                    Decoded::Provider(call) => CallPlan::Provider(call.clone()),
                    Decoded::Generate(generate) => CallPlan::Generate((**generate).clone()),
                    Decoded::Stream(stream) => CallPlan::Stream((**stream).clone()),
                    Decoded::Embed(embed) => CallPlan::Embed((**embed).clone()),
                    _ => continue,
                };
                let key = (
                    u32::try_from(number).unwrap_or(u32::MAX),
                    u32::try_from(at).unwrap_or(u32::MAX),
                );
                call_numbers.insert(key, u32::try_from(calls.len()).unwrap_or(u32::MAX));
                calls.push(call);
            }
        }
        let sites = jadpo_std::compiled::SitesPlan {
            constants: constants.clone(),
            queries: queries.iter().map(|query| query.read.clone()).collect(),
            gets: entities.iter().map(|entity| entity.get.clone()).collect(),
            writes: writes.iter().map(|write| write.plan.clone()).collect(),
            calls,
            histories: histories.iter().map(|(_, plan)| plan.clone()).collect(),
            exports: exports.iter().map(|(_, plan)| plan.clone()).collect(),
            uploads: uploads.iter().map(|(_, plan)| plan.clone()).collect(),
        };
        // What the boundary needs of each action and fixture.
        let actions = callables
            .iter()
            .enumerate()
            .filter(|(_, callable)| callable.is_action())
            .map(|(number, callable)| {
                (
                    u32::try_from(number).unwrap_or(u32::MAX),
                    jadpo_std::compiled::ActionPlan {
                        key: callable.key.as_str().to_string(),
                        isolation: callable.isolation,
                        gate: callable.gate.clone(),
                        outbox: callable.outbox.clone(),
                        store: callable.store.clone(),
                        record: callable.record.clone(),
                    },
                )
            })
            .collect();
        // The connection `documents:` names and its package's mapping
        // (chunk C6b), which a deployable keeps only when it reaches it.
        let documents = documents::plan(db, project, &numbering, &setting_number).filter(|plan| {
            pruning.is_none_or(|pruning| pruning.keep.connections.contains(&plan.connection))
        });
        let flags = flags::plan(db, project, &mut types);
        // Whether the tick has work that can't wait a minute, where this
        // deployable runs it: deliveries to sweep and retry, and grants to
        // revoke, where it runs the subscribers; batch runs to pick up
        // again and polls, where it runs the schedules. Without any, it
        // ticks only as often as its schedules fall due (area 12, "The
        // tick"; jadpo-dev/jadpo#768).
        let mut schedules = schedules;
        let runs = pruning.map_or(jadpo_std::Runs::EVERYTHING, |pruning| pruning.runs());
        let delivers = !events.subscribers.is_empty()
            || routes
                .identity
                .as_ref()
                .is_some_and(|identity| identity.grants.is_some());
        let carries_on = !batches.is_empty() || !providers.polls.is_empty();
        schedules.unhurried = !(runs.subscribers && delivers || runs.schedules && carries_on);
        let runtime = RuntimePlan {
            validators,
            shapes,
            failures,
            json,
            config,
            flags,
            thresholds: thresholds(db, project),
            telemetry,
            metrics: jadpo_check::telemetry::metrics(db, project).plans(),
            buckets: buckets(db, project),
            routes,
            events,
            batches,
            schedules,
            purges,
            connections,
            providers,
            ai,
            documents,
            prompts,
            locales: jadpo_check::locales::locales(db, project).plan.clone(),
            translations: jadpo_check::translations::plan(db, project),
            callables: keyed,
            paths: callables
                .iter()
                .map(|callable| callable.shape.clone())
                .collect(),
            sites,
            actions,
            build: build.clone(),
            steps_key,
            field_key,
            reseals,
            runs: jadpo_std::Runs::EVERYTHING,
            testing,
        };
        Plan {
            callables,
            by_key,
            types,
            constants,
            files,
            queries,
            entities,
            writes,
            histories,
            exports,
            uploads,
            runtime: Arc::new(runtime),
            backfills,
            migration_json,
            batch_numbers,
            steps_key,
            build,
            call_numbers,
            call_targets,
            webhook_places: jadpo_check::webhooks::webhooks(db, project)
                .routes
                .iter()
                .map(|route| (route.connection.clone(), route.place.clone()))
                .collect(),
        }
    }

    /// The number compiled code names the outside call at site `site` of
    /// callable `callable` by: its place in the runtime plan's calls
    /// (chunk 8.1f).
    pub fn call_number(&self, callable: u32, site: u32) -> Option<u32> {
        self.call_numbers.get(&(callable, site)).copied()
    }

    /// The digest of the graph a record of several changing calls keeps
    /// as the build it started under (chunk 7.5b).
    pub fn build_id(&self) -> &str {
        &self.build
    }

    /// The same plan built as `build`, area 18's build id, which a
    /// deployable records in place of the graph's digest (chunk 8.1o).
    pub fn with_build(mut self, build: String) -> Plan {
        Arc::make_mut(&mut self.runtime).build = build.clone();
        self.build = build;
        self
    }

    /// The `SigningKey` setting a record's answers are encrypted with, by
    /// its number (area 12; chunk 7.5b).
    pub fn steps_key(&self) -> Option<u32> {
        self.steps_key
    }

    /// What the runtime reads of the program (chunk 8.1a), which every
    /// part below that the runtime runs with is read from.
    pub fn runtime(&self) -> &RuntimePlan {
        &self.runtime
    }

    /// The same, shared: what each thread's runtime loads (chunk 8.1a).
    pub fn shared_runtime(&self) -> &Arc<RuntimePlan> {
        &self.runtime
    }

    /// Every validator plan, by number.
    pub fn validators(&self) -> &[ValidatorPlan] {
        &self.runtime.validators
    }

    /// Every shape plan, by number.
    pub fn shapes(&self) -> &[ShapePlan] {
        &self.runtime.shapes
    }

    /// Every failure plan, by number: what the runtime raises a missing
    /// record's failure from.
    pub fn failures(&self) -> &[FailurePlan] {
        &self.runtime.failures
    }

    pub fn failure(&self, id: FailureId) -> Option<&FailurePlan> {
        self.runtime.failures.get(id.0 as usize)
    }

    pub fn shape(&self, id: ShapeId) -> Option<&ShapePlan> {
        self.runtime.shapes.get(id.0 as usize)
    }

    /// The operations called through the connections to provider
    /// packages, their webhooks, queues and polls (area 11, chunk 7.2c).
    pub fn providers(&self) -> &jadpo_std::provider::ProviderPlan {
        &self.runtime.providers
    }

    /// The connection every `ai` call goes through, and its models (area
    /// 21; chunk 5.5v3).
    pub fn ai(&self) -> Option<&jadpo_std::ai::AiPlan> {
        self.runtime.ai.as_ref()
    }

    /// Every recording of a prompt's answer (chunk 5.5v4), in the dev
    /// and test section (chunk 8.1e).
    pub fn prompt_recordings(&self) -> &[jadpo_std::embed::PromptRecording] {
        &self.runtime.testing.prompt_recordings
    }

    /// The dev and test section (chunk 8.1e): each test's key and what it
    /// gives itself, and the recordings.
    pub fn testing(&self) -> &jadpo_std::testing::TestingPlan {
        &self.runtime.testing
    }

    /// Every `batches.each` call's run (area 12, chunk 6.4).
    pub fn batches(&self) -> &[jadpo_std::batch::BatchPlan] {
        &self.runtime.batches
    }

    /// Every connection, in name order, with its driver, the settings it
    /// is built from and the targets it runs on (area 11; chunk 8.1d).
    pub fn connections(&self) -> &[jadpo_std::connections::Connection] {
        &self.runtime.connections
    }

    /// The name of the connection numbered `at` in [`Plan::connections`].
    pub fn connection_name(&self, at: u32) -> Option<&str> {
        self.runtime
            .connections
            .get(at as usize)
            .map(|connection| connection.name.as_str())
    }

    /// The connections to provider packages, each with its number and
    /// name, and how calls through it are made (area 11, chunk 7.2c).
    pub fn package_connections(
        &self,
    ) -> impl Iterator<Item = (u32, &str, &jadpo_std::provider::ConnectionPlan)> {
        jadpo_std::connections::packages(&self.runtime.connections)
    }

    /// The connection to a provider package called `name`.
    pub fn package_connection(&self, name: &str) -> Option<&jadpo_std::provider::ConnectionPlan> {
        let (at, _) = jadpo_std::connections::named(&self.runtime.connections, name)?;
        jadpo_std::connections::package(&self.runtime.connections, at)
    }

    /// The run of the `batches.each` call whose site decodes `number`.
    pub fn batch(&self, number: u32) -> Option<&jadpo_std::batch::BatchPlan> {
        self.runtime.batches.get(self.batch_place(number)? as usize)
    }

    /// The place in [`Plan::batches`] of the run of the `batches.each` call
    /// whose site decodes `number`, which compiled code names it by.
    pub fn batch_place(&self, number: u32) -> Option<u32> {
        *self.batch_numbers.get(number as usize)?
    }

    /// Every subscriber, and where an action that writes no store keeps
    /// its events (area 12, chunk 6.1b).
    pub fn events(&self) -> &jadpo_std::subscriber::EventsPlan {
        &self.runtime.events
    }

    /// Every schedule, where their state is kept, and the stores the tick
    /// sweeps (area 12, chunk 6.2).
    pub fn schedules(&self) -> &jadpo_std::schedule::SchedulesPlan {
        &self.runtime.schedules
    }

    /// The structured fields the latest migration reads or writes as JSON
    /// in Jadpo, in a plan built [`Plan::with_backfills`] (chunk 5.9c).
    pub fn migration_json_fields(&self) -> &[MigrationJson] {
        &self.migration_json
    }

    /// The latest migration's backfills worked out in Jadpo, in a plan
    /// built [`Plan::with_backfills`].
    pub fn backfills(&self) -> &[BackfillPlan] {
        &self.backfills
    }

    /// Every callable with a body, by number.
    pub fn callables(&self) -> &[CallablePlan] {
        &self.callables
    }

    pub fn callable(&self, id: u32) -> Option<&CallablePlan> {
        self.callables.get(id as usize)
    }

    /// The control flow the paths of requests a program made from this
    /// plan takes decode against (area 16, "Path IDs"; chunk E1): its
    /// route table in order, each route's place and the action it runs,
    /// then each webhook's places, a reply's with the action answering it
    /// (chunk E1c), and each callable's flow, by key.
    pub fn control_flow(&self) -> jadpo_graph::manifest::ControlFlow {
        let routes = self.flow_routes();
        let key_of = |number: u32| {
            self.callable(number)
                .map(|callable| callable.key.as_str().to_string())
        };
        let flows = self
            .callables
            .iter()
            .map(|callable| {
                (
                    callable.key.as_str().to_string(),
                    jadpo_graph::flow::flow_of(
                        &callable.body,
                        &callable.paths,
                        &callable.shape,
                        &key_of,
                    ),
                )
            })
            .collect();
        jadpo_graph::manifest::ControlFlow { routes, flows }
    }

    /// The route table a request's path names its route in: the routes in
    /// order, then each webhook's places (chunk E1c), each with its place
    /// in the source and the action it runs.
    pub fn flow_routes(&self) -> Vec<jadpo_graph::manifest::FlowRoute> {
        let mut routes: Vec<jadpo_graph::manifest::FlowRoute> = self
            .runtime()
            .routes
            .routes
            .iter()
            .map(|route| jadpo_graph::manifest::FlowRoute {
                id: route.key.clone(),
                file: route.file.clone(),
                line: route.line,
                runs: match route.run {
                    jadpo_std::http::Run::Action(callable) => self
                        .callable(callable)
                        .map(|callable| callable.key.as_str().to_string()),
                    _ => None,
                },
            })
            .collect();
        let webhooks = &self.runtime().providers.webhooks;
        for place in jadpo_std::path_ids::webhook_places(webhooks) {
            let (file, line) = webhooks
                .get(place.webhook)
                .and_then(|webhook| self.webhook_places.get(&webhook.connection))
                .cloned()
                .unwrap_or_default();
            routes.push(jadpo_graph::manifest::FlowRoute {
                id: place.key,
                file,
                line,
                runs: place.action.map(str::to_string),
            });
        }
        routes
    }

    /// The number of the callable with key `key`.
    pub fn id(&self, key: &Key) -> Option<u32> {
        self.by_key.get(key).copied()
    }

    /// The callable a key's text or a name means: `function line_total`,
    /// `line_total`, `rounding.half_even`, or a test's key,
    /// `test main "a large size is rejected"`.
    pub fn find(&self, name: &str) -> Option<u32> {
        // A function declared in a domain is keyed by its domain too,
        // `function billing.format_address` (area 18): its name alone
        // finds it while only one domain declares one.
        let in_domain = |callable: &CallablePlan| {
            callable.kind == Kind::Function
                && callable
                    .key
                    .name()
                    .split_once('.')
                    .is_some_and(|(domain, own)| {
                        own == name && callable.file.starts_with(&format!("domains/{domain}/"))
                    })
        };
        let at = self
            .callables
            .iter()
            .position(|callable| callable.key.as_str() == name)
            .or_else(|| {
                self.callables
                    .iter()
                    .position(|callable| callable.key.name() == name)
            })
            .or_else(|| {
                let mut found = self
                    .callables
                    .iter()
                    .enumerate()
                    .filter(|(_, callable)| in_domain(callable));
                let (at, _) = found.next()?;
                found.next().is_none().then_some(at)
            })?;
        u32::try_from(at).ok()
    }

    pub fn types(&self) -> &Types {
        &self.types
    }

    /// Every decoded literal, by number.
    pub fn constants(&self) -> &[Constant] {
        &self.constants
    }

    /// Each file's text, by project-relative path.
    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }

    pub fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    /// Every query's plan, by number.
    pub fn queries(&self) -> &[QueryPlan] {
        &self.queries
    }

    pub fn query(&self, id: u32) -> Option<&QueryPlan> {
        self.queries.get(id as usize)
    }

    /// The plan of the query called `name` now.
    pub fn query_named(&self, name: &str) -> Option<&QueryPlan> {
        self.queries.iter().find(|plan| plan.name == name)
    }

    /// Every entity's operations, by number.
    pub fn entities(&self) -> &[EntityPlan] {
        &self.entities
    }

    pub fn entity(&self, id: u32) -> Option<&EntityPlan> {
        self.entities.get(id as usize)
    }

    /// Every write site's plan, by number.
    pub fn writes(&self) -> &[WriteSitePlan] {
        &self.writes
    }

    pub fn write(&self, id: u32) -> Option<&WriteSitePlan> {
        self.writes.get(id as usize)
    }

    /// The `history` numbered `id` (area 16; chunk B11).
    pub fn history(&self, id: u32) -> Option<&jadpo_std::audit::HistoryPlan> {
        self.histories.get(id as usize).map(|(_, plan)| plan)
    }

    /// The `export` numbered `id` (area 15, "Export").
    pub fn export(&self, id: u32) -> Option<&jadpo_std::erasure::ExportPlan> {
        self.exports.get(id as usize).map(|(_, plan)| plan)
    }

    /// The `Entity.field_upload()` numbered `id` (area 16, "Uploading").
    pub fn upload(&self, id: u32) -> Option<&jadpo_std::files::UploadPlan> {
        self.uploads.get(id as usize).map(|(_, plan)| plan)
    }

    /// The `history` of the entity called `entity`, when it is audited.
    pub fn history_of(&self, entity: &str) -> Option<&jadpo_std::audit::HistoryPlan> {
        self.histories
            .iter()
            .find(|(key, _)| key.name() == entity)
            .map(|(_, plan)| plan)
    }

    /// Every lifecycle's purge and every retention, by entity name (areas
    /// 5 and 15): what the built-in purge schedule runs (area 12).
    pub fn purges(&self) -> &[PurgePlan] {
        &self.runtime.purges
    }

    /// Every route and the codecs its types use (area 7).
    pub fn routes(&self) -> &RouteTable {
        &self.runtime.routes
    }

    /// The settings and their codecs (area 10).
    pub fn config(&self) -> &jadpo_std::config::ConfigPlan {
        &self.runtime.config
    }

    /// The translation keys and their messages (area 10).
    pub fn translations(&self) -> &jadpo_std::translation::TranslationPlan {
        &self.runtime.translations
    }

    /// Every prompt that checks, by its place (area 21).
    pub fn prompts(&self) -> &jadpo_std::prompt::PromptPlan {
        &self.runtime.prompts
    }

    /// The locales the application supports, when it declares them.
    pub fn locales(&self) -> Option<&jadpo_std::LocalePlan> {
        self.runtime.locales.as_ref()
    }

    /// Each query and action `jadpo call` can run, by key, in a plan
    /// built for it ([`Plan::for_calls`]); none in any other.
    pub fn call_targets(&self) -> &[CallTarget] {
        &self.call_targets
    }

    /// The codecs `json.read` and `json.write` run with (area 19).
    pub fn json(&self) -> &jadpo_std::http::JsonTable {
        &self.runtime.json
    }

    /// The purge of the entity called `entity`, when its lifecycle has one.
    pub fn purge(&self, entity: &str) -> Option<&PurgePlan> {
        self.runtime
            .purges
            .iter()
            .find(|plan| plan.entity == entity && plan.kind == PurgeKind::Hidden)
    }

    /// The retention of the history of the entity called `entity`, when it
    /// has one (area 16, "Audit trail").
    pub fn audit_retention(&self, entity: &str) -> Option<&PurgePlan> {
        self.runtime
            .purges
            .iter()
            .find(|plan| plan.entity == entity && plan.kind == PurgeKind::Audit)
    }

    /// The retention of the entity called `entity`, or of its field
    /// `field`, when it has one (area 15, "Retention").
    pub fn retention(&self, entity: &str, field: Option<&str>) -> Option<&PurgePlan> {
        self.runtime.purges.iter().find(|plan| {
            plan.entity == entity
                && match (&plan.kind, field) {
                    (PurgeKind::Retention, None) => true,
                    (PurgeKind::FieldRetention(found), Some(field)) => found == field,
                    _ => false,
                }
        })
    }
}

/// The column each of a file row type's fields is read from, in its
/// fields' order: its `column:`, else its name (chunk 6.4b).
fn row_columns(db: &dyn Db, project: Project, ty: &TypeRef) -> Vec<String> {
    use jadpo_check::types::TypeView;
    let TypeRef::Node(key) = ty else {
        return Vec::new();
    };
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let def = lookup
        .def(key.written())
        .or_else(|| lookup.def(key.name()))
        .cloned();
    match def {
        Some(jadpo_check::types::Def::Fields { fields, .. }) => fields
            .iter()
            .map(|field| field.column.clone().unwrap_or_else(|| field.name.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

/// A package's `provide ai` as the runtime runs it through `connection`
/// (chunk 5.5v3b): each setting of the package it reads given by the
/// connection, from a setting of the app's or written out.
fn ai_package(
    mapping: &jadpo_check::ai_mapping::AiMapping,
    connection: &jadpo_check::connections::PackageConnection,
    number: &dyn Fn(&str) -> Option<u32>,
    called: &dyn Fn(&str) -> u32,
) -> Option<jadpo_std::ai::PackageAi> {
    use jadpo_check::ai_mapping::MappedInput;
    use jadpo_check::connections::Given;
    use jadpo_std::ai::AiInput;
    fn input(
        mapped: &MappedInput,
        connection: &jadpo_check::connections::PackageConnection,
        number: &dyn Fn(&str) -> Option<u32>,
    ) -> Option<AiInput> {
        Some(match mapped {
            MappedInput::Model => AiInput::Model,
            MappedInput::MaxOutput => AiInput::MaxOutput,
            MappedInput::Instructions => AiInput::Instructions,
            MappedInput::Role(renamed) => AiInput::Role(renamed.clone()),
            MappedInput::Content => AiInput::Content,
            MappedInput::Item => AiInput::Item,
            MappedInput::Object(parts) => AiInput::Object(members(parts, connection, number)?),
            MappedInput::One(parts) => AiInput::One(members(parts, connection, number)?),
            MappedInput::EachText(parts) => AiInput::EachText(members(parts, connection, number)?),
            MappedInput::Prefixed(prefix, inner) => {
                AiInput::Prefixed(prefix.clone(), Box::new(input(inner, connection, number)?))
            }
            MappedInput::Texts => AiInput::Texts,
            MappedInput::Dimensions => AiInput::Dimensions,
            MappedInput::Text(text) => AiInput::Text(text.clone()),
            MappedInput::Int(n) => AiInput::Int(*n),
            MappedInput::Bool(flag) => AiInput::Bool(*flag),
            MappedInput::Messages(parts) => AiInput::Messages(members(parts, connection, number)?),
            MappedInput::Setting(setting) => match connection
                .settings
                .iter()
                .find(|(name, _)| name == setting)
                .map(|(_, given)| given)?
            {
                Given::Setting(name) => AiInput::Setting(number(name)?),
                Given::Text(text) => AiInput::Text(text.clone()),
                Given::Int(n) => AiInput::Int(*n),
                Given::Bool(flag) => AiInput::Bool(*flag),
                Given::Decimal(_) | Given::Other => return None,
            },
        })
    }
    fn members(
        parts: &[(String, MappedInput)],
        connection: &jadpo_check::connections::PackageConnection,
        number: &dyn Fn(&str) -> Option<u32>,
    ) -> Option<Vec<(String, AiInput)>> {
        parts
            .iter()
            .map(|(member, part)| Some((member.clone(), input(part, connection, number)?)))
            .collect()
    }
    let inputs = |given: &[(String, MappedInput)]| members(given, connection, number);
    let stream = match &mapping.stream {
        Some(stream) => Some(jadpo_std::ai::PackageStream {
            operation: stream.operation.clone(),
            called: called(&stream.operation),
            input: inputs(&stream.input)?,
            instructions_apart: stream.instructions_apart,
            pieces: stream.pieces.clone(),
            refused_when: stream.refused_when.clone(),
            cut_off_when: stream.cut_off_when.clone(),
            done_when: stream.done_when.clone(),
        }),
        None => None,
    };
    let embed = match &mapping.embed {
        Some(embed) => Some(jadpo_std::ai::PackageEmbed {
            operation: embed.operation.clone(),
            called: called(&embed.operation),
            input: inputs(&embed.input)?,
            vectors: embed.vectors.clone(),
            vector: embed.vector.clone(),
            index: embed.index.clone(),
            batch: embed.batch,
            usage: Some(jadpo_std::ai::AiUsage {
                input: embed.usage.input.clone(),
                output: embed.usage.output.clone(),
                cached: embed.usage.cached.clone(),
                output_also: embed.usage.output_also.clone(),
            }),
        }),
        None => None,
    };
    Some(jadpo_std::ai::PackageAi {
        operation: mapping.operation.clone(),
        called: called(&mapping.operation),
        input: inputs(&mapping.input)?,
        instructions_apart: mapping.instructions_apart,
        answer: mapping.answer.clone(),
        refused_when: mapping.refused_when.clone(),
        cut_off_when: mapping.cut_off_when.clone(),
        usage: Some(jadpo_std::ai::AiUsage {
            input: mapping.usage.input.clone(),
            output: mapping.usage.output.clone(),
            cached: mapping.usage.cached.clone(),
            output_also: mapping.usage.output_also.clone(),
        }),
        schema_at: mapping.schema_at.clone(),
        envelope: mapping.envelope,
        contexts: mapping.contexts.clone(),
        stream,
        embed,
        prices: mapping.prices.clone(),
    })
}

/// Each duration a threshold names, per request or across them, by the
/// key of what it watches (chunk O1): its duration histogram's buckets.
fn buckets(db: &dyn Db, project: Project) -> BTreeMap<String, Vec<u64>> {
    use jadpo_check::thresholds::{Limit, Unit};
    let mut out: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for threshold in &jadpo_check::thresholds::thresholds(db, project).thresholds {
        let durations = threshold
            .limits
            .iter()
            .filter(|(limit, _)| limit.unit() == Unit::Duration && **limit != Limit::OldestWaiting)
            .map(|(_, value)| *value);
        let list = out
            .entry(threshold.target.key.as_str().to_string())
            .or_default();
        list.extend(durations);
        list.sort_unstable();
        list.dedup();
    }
    out.retain(|_, list| !list.is_empty());
    out
}

/// Each threshold with a limit judged per request (area 16; chunk B13),
/// by subject, keyed by what it watches.
fn thresholds(db: &dyn Db, project: Project) -> Vec<jadpo_std::thresholds::ThresholdPlan> {
    use jadpo_check::thresholds::Limit;
    jadpo_check::thresholds::thresholds(db, project)
        .thresholds
        .iter()
        .filter(|threshold| threshold.limits.keys().any(|limit| limit.per_request()))
        .map(|threshold| jadpo_std::thresholds::ThresholdPlan {
            name: threshold.subject.clone(),
            watches: threshold.target.key.as_str().to_string(),
            duration_ms: threshold.limits.get(&Limit::Duration).copied(),
            queries: threshold.limits.get(&Limit::Queries).copied(),
        })
        .collect()
}

/// Each shape with a field holding personal data, by the name its values
/// carry, with those fields' names (area 15, "Marking personal fields"):
/// what a recording of a failing request replaces with a keyed hash
/// (area 17, "Replaying a production request"; chunk E1b). A shape the
/// type tables don't know by its own name is looked up by its bare one.
fn personal_types(
    db: &dyn Db,
    project: Project,
    shapes: &[jadpo_std::types::ShapePlan],
) -> std::collections::BTreeMap<String, Vec<String>> {
    let table = jadpo_check::types::type_table(db, project);
    let marks = jadpo_check::ai_personal::marks(db, project);
    let mut out = std::collections::BTreeMap::new();
    for shape in shapes {
        if shape.variant.is_some() || out.contains_key(&shape.ty) {
            continue;
        }
        let bare = shape.ty.rsplit('.').next().unwrap_or(&shape.ty);
        let fields: Vec<String> = shape
            .fields
            .iter()
            .filter(|field| {
                [shape.ty.as_str(), bare].iter().any(|host| {
                    use jadpo_check::types::TypeView;
                    table
                        .field(host, std::slice::from_ref(&field.name))
                        .is_some_and(|def| {
                            jadpo_check::ai_personal::holds_personal(
                                table,
                                marks,
                                host,
                                &field.name,
                                &def.declared,
                            )
                        })
                })
            })
            .map(|field| field.name.clone())
            .collect();
        if !fields.is_empty() {
            out.insert(shape.ty.clone(), fields);
        }
    }
    // An entity's record, as its reads give it, by the entity's name.
    for entity in &jadpo_check::data::data_model(db, project).entities {
        let fields: Vec<String> = entity
            .fields
            .iter()
            .filter(|field| {
                jadpo_check::ai_personal::holds_personal(
                    table,
                    marks,
                    &entity.name,
                    &field.name,
                    &field.ty,
                )
            })
            .map(|field| field.name.clone())
            .collect();
        if !fields.is_empty() {
            let kept = out.entry(entity.name.clone()).or_default();
            for field in fields {
                if !kept.contains(&field) {
                    kept.push(field);
                }
            }
        }
    }
    out
}

/// The bot check `model` reads as the plan holds it: each setting by its
/// number, the operation by its own; `None` when a setting has none.
fn bot_check_plan(
    model: &jadpo_check::bot_check::Model,
    numbering: &providers::Numbering,
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<jadpo_std::bot_check::BotCheckPlan> {
    use jadpo_check::bot_check::Input;
    use jadpo_std::bot_check::Mapped;
    let mapped = |input: &Input| -> Option<Mapped> {
        Some(match input {
            Input::Config(name) => Mapped::Setting(setting(name)?),
            Input::Text(text) => Mapped::Text(text.clone()),
            Input::Int(n) => Mapped::Int(*n),
            Input::Bool(flag) => Mapped::Bool(*flag),
            Input::Decimal(n) => Mapped::Decimal(*n),
            Input::Token => Mapped::Token,
            Input::ClientAddress => Mapped::ClientAddress,
        })
    };
    Some(jadpo_std::bot_check::BotCheckPlan {
        connection: model.connection.clone(),
        operation: model.operation.clone(),
        called: numbering.number(&model.connection, &model.operation)?,
        input: model
            .input
            .iter()
            .map(|(member, input)| Some((member.clone(), mapped(input)?)))
            .collect::<Option<Vec<_>>>()?,
        passed: model.passed.clone(),
        score: match &model.score {
            Some((at, threshold)) => Some(jadpo_std::bot_check::ScorePlan {
                at: at.clone(),
                threshold: mapped(threshold)?,
            }),
            None => None,
        },
        pass_when_unreachable: model.pass_when_unreachable,
    })
}
