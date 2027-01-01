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

mod ai;
mod audit;
mod backfills;
mod batches;
mod caches;
mod callables;
mod compiled;
mod components;
mod config;
mod connections;
mod constant;
mod declared;
mod deployable;
mod documents;
mod emails;
mod export;
mod flags;
mod identity;
mod later;
mod mqtt;
mod outgoing;
mod page_script;
mod pages;
mod policy;
mod providers;
mod purge;
mod queries;
mod redis;
mod routes;
mod search;
mod serving;
mod sites;
mod theme;
mod types;
mod uses;
mod writes;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use jadpo_check::journeys::components::parts::Part;
use jadpo_check::types::typed_body;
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
                    expires_ms: published.expires_ms,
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
        // Set with the routes' subscriptions.
        channels: Default::default(),
        // Set where the callables' plans are made (chunk SC1).
        later: Vec::new(),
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
    records: &BTreeMap<String, jadpo_std::read::ReadPlan>,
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
            // A schedule over records reads them all at every tick (chunk
            // SC1).
            let each = match &model.each {
                Some(each) => Some(Box::new(jadpo_std::schedule::Each {
                    entity: each.entity.clone(),
                    read: records.get(&each.entity)?.clone(),
                    args: each.args.clone(),
                    tenant: match &each.tenant {
                        jadpo_check::events::Tenant::Untenanted => {
                            jadpo_std::subscriber::TenantFrom::Untenanted
                        }
                        jadpo_check::events::Tenant::Field(field) => {
                            jadpo_std::subscriber::TenantFrom::Field(field.clone())
                        }
                        jadpo_check::events::Tenant::None => {
                            jadpo_std::subscriber::TenantFrom::Nowhere
                        }
                    },
                })),
                None => None,
            };
            let tick_ms = match (&model.calendar, &each) {
                (_, Some(_)) => Some(jadpo_std::schedule::MINUTE_MS),
                (Some(calendar), None) => Some(calendar.tick_ms()),
                (None, None) => None,
            };
            Some(SchedulePlan {
                key: model.key.as_str().to_string(),
                name: model.name.clone(),
                every_ms: model.every_ms,
                run,
                file: model.path.clone(),
                line: model.line,
                calendar: model.calendar.clone(),
                each,
                tick_ms,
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
        page_answers: holding(jadpo_std::system::PAGE_ANSWERS.table).next(),
        analytics: holding(jadpo_std::system::ANALYTICS_TOTALS.table).next(),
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
        let declared::Declared {
            files,
            mut found,
            overrides,
            clocks,
            test_flags,
        } = declared::declared(db, project);
        // A deployable keeps only the callables it reaches (chunk 8.1o3);
        // a kept part naming one of the rest is noted.
        let every = declared::prune(&mut found, pruning);
        let mut backfills = backfills::backfills(db, project, with_backfills, &mut found);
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
        let mut types = project_types(db, project, &graph);
        backfills::hold(db, project, &mut types, &mut backfills);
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
        // Each lookup the callables kept make, and each invitation they
        // redeem, run as a query is.
        let looked_up = uses::looked_up(&found, &types);
        queries.extend(queries::lookup_plans(
            db,
            project,
            &mut types,
            &json_types,
            &looked_up,
        ));
        let redeemed = uses::redeemed(&found, &types);
        queries.extend(queries::redeem_plans(
            db,
            project,
            &mut types,
            &json_types,
            &redeemed,
        ));
        // Every record of each entity a schedule reads its times from
        // (chunk SC1).
        let record_reads = queries::every_record_plans(
            db,
            project,
            &mut types,
            &json_types,
            &jadpo_check::schedules::schedules(db, project)
                .iter()
                .filter_map(|model| model.each.as_ref().map(|each| each.entity.clone()))
                .collect(),
        );
        let channel_plans = queries::channel_plans(db, project, &mut types, &json_types);
        let page_people = pages::people(db, project, &mut types, &json_types);
        let cached = caches::cached_queries(db, project, pruning, &queries, &types, &json_types);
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
        audit::attach_subscribers(db, project, &mut writes, &mut erasure_tests);
        let histories = audit::histories(db, project, &mut types, &json_types);
        let history_ids: HashMap<Key, u32> = histories
            .iter()
            .enumerate()
            .map(|(i, (key, _))| (key.clone(), i as u32))
            .collect();
        // Each person entity's `export` (area 15, "Export").
        // A deployable keeps only those its callables call, so it reads no
        // retention setting it has no use for.
        let exported = uses::exported(&bodies);
        let requested = export::requested(db, project, &types);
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
        let wanted_uploads = uses::uploads(&bodies);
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
        let lookup_gates =
            policy::lookup_gates(db, project, &mut types, &json_types, &found, &gates);
        // Who may send each Matter command to a record's endpoint (area 9;
        // chunk MT5).
        let matter_gates = policy::matter_gates(db, project, &mut types, &json_types, &found);
        let model = jadpo_check::data::data_model(db, project);
        // An entity's purge and retentions run where schedules run.
        let mut purges: Vec<PurgePlan> = if pruning.is_none_or(|pruning| pruning.runs().schedules) {
            purge::project_purges(db, project, model, &setting_number)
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
        let prompt_fields = ai::prompt_fields(db, project, &graph, &prompts);
        // Every connection, with its driver and the targets it runs on
        // (area 11; chunk 8.1d), and each provider operation's number, which
        // a call's site names it by (chunk 8.1d2).
        let mut connections = connections::table(db, project, &setting_number, &|name, kind| {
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
        let prompt = |key: &str| {
            let fields = prompt_fields.get(key).cloned();
            if fields.is_none()
                && let Some(pruning) = pruning
                && every_prompt.contains(key)
            {
                pruning.unkept(format!("the prompt `{key}`"));
            }
            fields
        };
        let callables::Planned {
            callables,
            mut testing,
            keyed,
            batch_sites,
        } = callables::plans(
            db,
            project,
            &graph,
            found,
            &callables::Numbers {
                callable: &callable_number,
                by_key: &by_key,
                query: &query_number,
                entity_ids: &entity_ids,
                history_ids: &history_ids,
                export_ids: &export_ids,
                upload_ids: &upload_ids,
                write_ids: &write_ids,
                setting: &setting_of,
                setting_ids: &setting_ids,
                prompt: &prompt,
                called: &called,
            },
            &callables::Given {
                files: &files,
                backfill_lines: &backfills.lines,
                gates: &gates,
                lookup_gates: &lookup_gates,
                matter_gates: &matter_gates,
                overrides: &overrides,
                clocks: &clocks,
                test_flags: &test_flags,
            },
            &mut types,
            &mut constants,
            &mut json_types,
        );
        // Each batch's run: the query it walks, the store it is kept in and
        // the level its batches begin their transactions at, repeatable
        // read when an action it calls loads a record (area 12).
        let (batches, batch_numbers) = batches::plans(db, project, &graph, &queries, batch_sites);
        // Each action a `later.run` runs, delivered as a subscriber's
        // action is (chunk SC1).
        let (later_subscribers, later_plans) = later::plan(
            db,
            project,
            &graph,
            &callable_number,
            &mut json_types,
            pruning.is_none_or(|pruning| pruning.runs().subscribers),
        );
        let events = event_jsons(&graph, used.as_ref(), &mut json_types);
        let migration_json = backfills::migration_json(
            db,
            project,
            &graph,
            with_backfills,
            &mut backfills,
            &mut json_types,
        );
        // Each provider operation's input and output (area 11, chunk 7.2c).
        let (providers, recordings) = providers::plan(
            db,
            project,
            &mut types,
            &setting_number,
            &mut json_types,
            &connections,
            &numbering,
            providers::parts(pruning),
        );
        // What `jadpo call` reads each query's and action's arguments and
        // writes its result with (chunk E0d), in a plan built for it.
        let call_targets = if with_calls {
            call_targets(&graph, &callables, &queries, &by_key, &mut json_types)
        } else {
            Vec::new()
        };
        matter_codecs(db, project, &graph, &mut connections, &mut json_types);
        let mut json = routes::json_table(db, project, &mut types, &json_types);
        json.events = events;
        let mut routes =
            routes::table(db, project, &mut types, &callable_number, &queries, pruning);
        serving::finish_routes(
            db,
            project,
            &mut types,
            &mut routes,
            &numbering,
            &setting_number,
        );
        let components = components::Components::new(db, project, &callable_number);
        routes.pictures = pages::pictures(db, project);
        let (pages, forms) = pages::pages(
            db,
            project,
            &routes,
            page_people,
            &components,
            &setting_number,
            pruning.is_some(),
        );
        let around = [Part::Header, Part::Footer].map(|part| components.part(part, ""));
        routes.components = components.scripts();
        routes.sign_in = pages::sign_in(&routes, identity.as_ref(), &pages, &forms);
        routes.refusals = pages::refusals(
            db,
            project,
            &pages,
            &forms,
            routes.sign_in.as_ref(),
            &routes,
        );
        (routes.pages, routes.forms) = (pages, forms);
        if routes.pages.is_empty() {
            routes.pictures.clear();
        }
        routes.form_words = pages::form_words(db, project, &routes);
        // Its routes are counted whether or not it has a page.
        routes.analytics = jadpo_check::analytics::store(db, project);
        if !(routes.pages.is_empty() && routes.forms.is_empty()) {
            routes.keeps = pages::keeps(db, project, &routes);
            routes.files = pages::files(db, project);
            routes.enums = pages::enums(db, project, &routes);
            routes.site = pages::site(db, project, &routes, around);
            routes.script = page_script::script(db, project, &routes.pages);
            routes.look = jadpo_check::theme::theme(db, project).look;
            routes.theme = theme::look(
                jadpo_check::theme::theme(db, project),
                jadpo_check::app_css::app_css(db, project).text.as_deref(),
                &pages::icons(db, project),
                &jadpo_check::journeys::components::moves(db, project),
            );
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
        serving::finish_identity(
            db,
            project,
            &mut routes,
            &gates,
            pruning,
            &callable_number,
            &setting_number,
        );
        let running = pruning.is_none_or(|pruning| pruning.runs().subscribers);
        let mut events = events_plan(
            db,
            project,
            &callable_number,
            &numbering,
            &setting_number,
            running,
        );
        events.subscribers.extend(later_subscribers);
        events.subscribers.sort_by(|a, b| a.key.cmp(&b.key));
        events.later = later_plans;
        // What each webhooks entity's operations run, which a deployable
        // serving its routes needs whether or not it delivers (chunks C1b
        // and C1c).
        events.webhooks = webhooks;
        // Every channel and the sockets that hear one (area 12; chunk WS2).
        events.channels = jadpo_std::channel::ChannelsPlan {
            channels: channel_plans,
            subscribed: routes::subscribed(db, project),
            stores: jadpo_check::channels::sending_stores(db, project)
                .iter()
                .cloned()
                .collect(),
        };
        // Each store's share of an erasure clears everything every cache
        // holds (area 15, "What erasure reaches"; chunk Q9).
        events.erasure.clears = caching.everything();
        events.erasure.reader = erasure_reader(db, project, &events.erasure, &setting_number);
        let schedules = schedules_plan(
            db,
            project,
            &callable_number,
            &purges,
            &record_reads,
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
        routes.rate_limits = serving::rate_limits(db, project, &routes);
        let ai = ai::plan(db, project, pruning, &setting_number, &numbering);
        let prompt_recordings = ai::prompt_recordings(db, project, &callables);
        testing.operation_recordings = recordings.operations;
        testing.recorded = recordings.recorded;
        testing.prompt_recordings = prompt_recordings;
        testing.erasures = erasure_tests;
        let (validators, shapes, failures) = types.take_tables();
        // What a recording of a failing request keeps only as a keyed
        // hash (area 17, "Replaying a production request"; chunk E1b).
        routes.personal.types = personal_types(db, project, &shapes);
        let (calls, call_numbers) = compiled::calls(&callables);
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
        let actions = compiled::actions(&callables);
        // The connection `documents:` names and its package's mapping
        // (chunk C6b), which a deployable keeps only when it reaches it.
        let documents = documents::plan(db, project, &numbering, &setting_number).filter(|plan| {
            pruning.is_none_or(|pruning| pruning.keep.connections.contains(&plan.connection))
        });
        let flags = flags::plan(db, project, &mut types, &callable_number);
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
            backfills: backfills.plans,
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

    /// The same plan with the script on the pages of `journeys` (area 22,
    /// "Pages with a script"), for the tests of what such a page is sent.
    pub fn with_page_script<J: ToString>(mut self, journeys: &[J]) -> Plan {
        Arc::make_mut(&mut self.runtime).routes.script = Some(page_script::in_english(journeys));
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
                    (PurgeKind::Retention | PurgeKind::Partitions, None) => true,
                    (PurgeKind::FieldRetention(found), Some(field)) => found == field,
                    _ => false,
                }
        })
    }
}

/// The type plans of `project`: each rule across an object's fields,
/// whose body the type's validator runs (area 2, "Rules across fields"),
/// and every provider package's types reading its provider's answers, a
/// package with no connection's too, whose recordings `jadpo package
/// check` decodes (chunk 5.5v7).
fn project_types(db: &dyn Db, project: Project, graph: &Arc<jadpo_graph::Graph>) -> Types {
    let mut rule_bodies = HashMap::new();
    for &file in project.files(db) {
        for callable in jadpo_check::types::rule_callables(db, file) {
            let checked = typed_body(db, project, callable);
            if let Some(key) = checked.key.clone() {
                rule_bodies.insert(key, Arc::clone(&checked.body));
            }
        }
    }
    Types::new(Arc::clone(graph), rule_bodies)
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
        )
}

/// The Matter connection's codec for a device's record, once the app names
/// a Matter type, whose types the graph then holds (area 11, "Devices and
/// endpoints"; chunk MT3), and the keys of the events it emits: the
/// reports and device events `receiving:` lists, no others, with how often
/// a device reports (area 11, "What devices report"; chunk MT6), and the
/// command log's.
fn matter_codecs(
    db: &dyn Db,
    project: Project,
    graph: &jadpo_graph::Graph,
    connections: &mut [jadpo_std::connections::Connection],
    json_types: &mut Vec<TypeRef>,
) {
    let Some((connection, plan)) =
        connections
            .iter_mut()
            .find_map(|connection| match &mut connection.driver {
                jadpo_std::connections::ConnectionDriver::Matter(plan) => {
                    Some((&connection.name, plan))
                }
                _ => None,
            })
    else {
        return;
    };
    let key = |written: &str| {
        graph
            .nodes()
            .iter()
            .find(|node| node.kind == Kind::Type && node.key.written() == written)
            .map(|node| node.key.clone())
    };
    if let Some(device) = key(jadpo_std::matter::DEVICE) {
        let number = json_number(json_types, TypeRef::Node(device));
        plan.device_json = u32::try_from(number).ok();
    }
    plan.events.recorded =
        key(jadpo_std::matter::COMMAND_RECORDED).map(|key| key.as_str().to_string());
    let Some(receiving) = jadpo_check::receiving::receiving(db, project)
        .matter
        .as_ref()
        .filter(|receiving| receiving.connection == *connection)
    else {
        return;
    };
    let listed = |name: &str| {
        receiving
            .device_events
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, key)| key.as_str().to_string())
    };
    plan.events.added = listed(jadpo_std::matter::DEVICE_ADDED);
    plan.events.failed = listed(jadpo_std::matter::PAIRING_FAILED);
    plan.events.changed = listed(jadpo_std::matter::DEVICE_CHANGED);
    plan.events.removed = listed(jadpo_std::matter::DEVICE_REMOVED);
    plan.events.reachability = listed(jadpo_std::matter::REACHABILITY_CHANGED);
    plan.events.positions = listed(jadpo_std::matter::POSITIONS_CHANGED);
    plan.events.reports = receiving
        .reports
        .iter()
        .map(|(cluster, key)| (*cluster, key.as_str().to_string()))
        .collect();
    plan.min_interval_ms = receiving.min_interval_ms;
    plan.max_interval_ms = receiving.max_interval_ms;
}

/// The place of `ty` in the JSON table's types, added at the end when
/// it isn't there yet.
fn json_number(json_types: &mut Vec<TypeRef>, ty: TypeRef) -> usize {
    match json_types.iter().position(|known| *known == ty) {
        Some(at) => at,
        None => {
            json_types.push(ty);
            json_types.len() - 1
        }
    }
}

/// Each event type, numbered after every other so their numbers don't
/// move: the outbox keeps its payload as the type's contract JSON,
/// written and read by its codec (area 12; chunk 5.9b), and a deployable
/// numbers only those it emits and hears. No job takes arguments yet (a
/// schedule's `run:` takes none); a batch's saved values were numbered
/// with its site (chunk 6.4).
fn event_jsons(
    graph: &jadpo_graph::Graph,
    used: Option<&deployable::Used>,
    json_types: &mut Vec<TypeRef>,
) -> Vec<jadpo_std::http::EventJson> {
    event_types(graph)
        .into_iter()
        .filter(|key| used.is_none_or(|used| used.events.contains(key)))
        .map(|key| {
            let number = json_number(json_types, TypeRef::Node(key.clone()));
            jadpo_std::http::EventJson {
                key: key.as_str().to_string(),
                number: u32::try_from(number).unwrap_or(u32::MAX),
            }
        })
        .collect()
}

/// Where the erasure log is served to a backup service's own key, and
/// the setting that key is (area 15, "What a backup service reads";
/// chunk O5), when `erasure` keeps a log.
fn erasure_reader(
    db: &dyn Db,
    project: Project,
    erasure: &jadpo_std::erasure::ErasurePlan,
    setting_number: &dyn Fn(&str) -> Option<u32>,
) -> Option<jadpo_std::erasure::LogReader> {
    let privacy = jadpo_check::privacy::privacy(db, project);
    erasure
        .log
        .as_ref()
        .and(privacy.reader.as_deref())
        .zip(privacy.reader_path())
        .and_then(|(name, path)| {
            Some(jadpo_std::erasure::LogReader {
                path,
                key: setting_number(name)?,
            })
        })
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
