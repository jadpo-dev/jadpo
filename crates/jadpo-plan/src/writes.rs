//! The SQL each `create`, `update` and `delete` runs on PostgreSQL (area 6,
//! "The operations every entity gets"), one plan per site, as
//! [`jadpo_std::write`] plans both executors run.
//!
//! - A create inserts every column, with a new identity and the clock for
//!   generated fields, and returns the row it made.
//! - An update sets the fields `set:` gives, and every `on_change` field
//!   to the clock, on the record loaded earlier or the one with the `id`
//!   it is given, and returns the row. By `id`, a value that reads stored
//!   fields (`Post.view_count + 1`) is worked out by the database in the
//!   same statement. A patch writes each of its input's fields as `CASE
//!   WHEN <supplied> THEN <value> ELSE <column> END`, so a field left out
//!   keeps its value and the text never changes.
//! - A delete removes the record.
//! - A sealed field's value goes as bytes sealed with the application's
//!   field key, bound to its column and its record's `id` (area 15,
//!   "Encrypted fields"; chunk P9).
//!
//! Each write lists the constraints a refusal can name: each `conflict:`
//! arm's rule, and each reference it writes, which names a record that
//! isn't there (that entity's not-found failure) or, when its value was
//! read from a record loaded earlier, one deleted since.

use std::collections::HashMap;

use jadpo_check::data::{DataModel, EntityModel, foreign_key, unique_constraint};
use jadpo_check::lookups::WriteView;
use jadpo_graph::body::{
    BinaryOp, Body, Callee, ConflictArm, Expr, Fallible, LocalKind, Node, SiteId, Stmt, UnaryOp,
};
use jadpo_graph::schema::object_name;
use jadpo_graph::{Key, Kind, TypeRef};
use jadpo_std::read::MissingValue;
use jadpo_std::read::{Field, Record, SqlType};
use jadpo_std::write::{
    FileCheck, Guard, HeldApart, Raises, Refusal, Returned, RowCheck, RuleValue, VersionCheck,
    WriteOp, WriteParam, WritePlan, WriteSource,
};

use jadpo_sql::Bind;
use jadpo_sql::statement as text;

use crate::policy::{CallerBind, Row};
use crate::queries::{Planner, Reach, column_type, field};
use crate::types::{Types, ValidatorId};
use jadpo_check::policy::Effect;
use jadpo_std::policy::CallerPart;
use jadpo_std::write::{FieldProbe, PolicyRefusal};

/// What one write site runs: its plan, which says what its refusals and
/// a missing record raise, and the sites the executor works out first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteSitePlan {
    pub plan: WritePlan,
    /// The sites worked out before it runs, in order: its record, then
    /// the values its block gives. A value a field stores is kept the way
    /// its field's type keeps it (a decimal at its scale), with that
    /// field's validator.
    pub inputs: Vec<(SiteId, Option<ValidatorId>)>,
}

/// One store's share of a person's erasure, as a statement is written from
/// it (area 15, "What erasure reaches"; chunk P4c).
struct EraseParts<'m> {
    tables: Vec<&'m str>,
    follows: Vec<text::Followed<'m>>,
    keeps: Vec<text::Keeps<'m>>,
    signed_in: Vec<(usize, &'static str, &'static str)>,
    audited: Vec<(usize, String)>,
    own: Vec<text::Own<'m>>,
    /// The numbers in `tables` of the entities that are people, the
    /// person's own only in their own store, and each one's name.
    people: Vec<(usize, &'m str)>,
    /// Each of `people` with keys at providers: each connection's name and
    /// the column holding the key.
    keys: Vec<(usize, Vec<(&'m str, &'m str)>)>,
    /// The parameter holding the operation's time, when the feature flags'
    /// two tables are in this store.
    flags: Option<String>,
    /// Whether this store holds the Matter command log and the person
    /// signs in, so their id in it becomes `<erased>` (chunk MT5).
    commanded: bool,
    /// Each record it deletes that owns OAuth grants here (chunk K12): its
    /// entity's number, the connections, those whose provider revokes, and
    /// the parameter holding the operation's time.
    grants: Vec<(usize, &'m [String], &'m [String], String)>,
}

impl EraseParts<'_> {
    fn statement(&self, root: text::EraseRoot<'_>) -> String {
        let people: Vec<usize> = self.people.iter().map(|(at, _)| *at).collect();
        let grants: Vec<text::Granted<'_>> = self
            .grants
            .iter()
            .map(|(entity, connections, revocable, now)| text::Granted {
                entity: *entity,
                connections,
                revocable,
                now,
            })
            .collect();
        text::erase(text::Erase {
            root,
            tables: &self.tables,
            follows: &self.follows,
            keeps: &self.keeps,
            signed_in: &self.signed_in,
            audited: &self.audited,
            own: &self.own,
            people: &people,
            keys: &self.keys,
            flags: self.flags.as_deref(),
            commanded: self.commanded,
            grants: &grants,
        })
    }

    /// By a returned row's first column, the person entity's name.
    fn erased(&self) -> Vec<(i32, String)> {
        self.people
            .iter()
            .map(|(at, name)| (*at as i32, (*name).to_string()))
            .collect()
    }
}

/// What the statement for `part`, one store's share of an erasure, does.
/// `own` when it is the person's own store, where their record is the first
/// of `tables`; elsewhere the first names nothing.
fn erase_parts<'m>(
    model: &'m DataModel,
    sign_in: &std::collections::BTreeMap<String, Vec<(&'static str, &'static str)>>,
    retired: &std::collections::BTreeMap<(String, String), Vec<String>>,
    (store, part): (&str, &jadpo_check::erasure::Erasure),
    writing: &mut Writing,
    own: bool,
    (provider_keys, flags, granting_entities, commands): (
        &'m [jadpo_check::provider_erasure::ProviderKey],
        &[String],
        &'m [GrantOwner],
        Option<&str>,
    ),
) -> Option<EraseParts<'m>> {
    let retired_in = |table: &str| {
        retired
            .get(&(store.to_string(), table.to_string()))
            .into_iter()
            .flatten()
            .cloned()
    };
    let mut deleted: Vec<&EntityModel> = Vec::new();
    for name in &part.deleted {
        deleted.push(model.entity(name)?);
    }
    let mut follows = Vec::new();
    for follow in &part.follows {
        let holder = deleted.get(follow.to)?;
        follows.push(text::Followed {
            from: follow.from,
            to: follow.to,
            table: holder.table.as_str(),
            column: field(holder, &follow.field)?.column.as_str(),
        });
    }
    let mut keeps = Vec::new();
    for kept in &part.kept {
        let holder = model.entity(&kept.entity)?;
        let mut references = Vec::new();
        for reference in &kept.references {
            references.push((
                field(holder, &reference.field)?.column.as_str(),
                reference.target,
                reference.outcome == jadpo_std::Erasure::Anonymised,
            ));
        }
        let mut clears = Vec::new();
        for name in &kept.clears {
            let cleared = field(holder, name)?;
            column_type(cleared)?;
            clears.extend(cleared.columns().into_iter().map(|(column, _)| column));
        }
        // A retired column goes the way its field's would have, since
        // nothing says any more whether it was marked. Another person's
        // own record loses only the reference.
        if !holder.person
            && kept
                .references
                .iter()
                .any(|reference| reference.outcome == jadpo_std::Erasure::Anonymised)
        {
            clears.extend(retired_in(&holder.table));
        }
        // Clearing a value changes the record, so each field generated
        // on every change takes the operation's time.
        let mut set = Vec::new();
        for changed in &holder.fields {
            if changed.generated == Some(jadpo_std::Generated::OnChange) {
                let now = writing.param(WriteSource::Now, column_type(changed)?.param());
                set.push((changed.column.clone(), now));
            }
            // And its version moves on (chunk Q16).
            if changed.version() {
                set.push((changed.column.clone(), version_bumped(changed)));
            }
        }
        // Where the record may belong to another person too, its own
        // references to one, each asked whether it holds one the erasure
        // keeps.
        let erased = |entity: &str| part.deleted.iter().position(|name| *name == entity);
        let mut others = Vec::new();
        if !clears.is_empty() {
            for (name, person) in &kept.through {
                others.push(text::Other {
                    column: field(holder, name)?.column.as_str(),
                    erased: erased(person),
                });
            }
        }
        // The history of each record it keeps loses what was the
        // person's (area 16, "Erasure and the records it keeps"; chunk
        // B16).
        let history = holder.audit.is_some().then(|| text::KeptHistory {
            born: writing.param(
                WriteSource::Stored(jadpo_std::SqlValue::Text(holder.born.clone())),
                SqlType::Text,
            ),
            references: kept
                .references
                .iter()
                .map(|reference| (reference.field.clone(), reference.target))
                .collect(),
            clears: kept.clears.clone(),
        });
        keeps.push(text::Keeps {
            table: holder.table.as_str(),
            deleted: erased(&kept.entity),
            references,
            clears,
            set,
            others,
            history,
        });
    }
    // Elsewhere the person's table isn't there, nor what goes with it.
    let here = usize::from(!own);
    let mut signed_in = Vec::new();
    for (at, entity) in deleted.iter().enumerate().skip(here) {
        for (table, column) in sign_in.get(&entity.name).into_iter().flatten() {
            signed_in.push((at, *table, *column));
        }
    }
    // Each audited record it deletes takes its history with it (area 16,
    // "Audit trail"; chunk B11); a person's own record it keeps field by
    // field keeps its history.
    let mut audited = Vec::new();
    for (at, entity) in deleted.iter().enumerate().skip(here) {
        if entity.audit.is_some() && !part.own.iter().any(|own| own.entity == at) {
            let born = writing.param(
                WriteSource::Stored(jadpo_std::SqlValue::Text(entity.born.clone())),
                SqlType::Text,
            );
            audited.push((at, born));
        }
    }
    // A person entity whose field says it stays keeps each record of
    // its, with every other marked field cleared and the time noted.
    let now = if part.own.is_empty() {
        None
    } else {
        Some(writing.param(WriteSource::Now, SqlType::Timestamp))
    };
    let mut kept_people = Vec::new();
    for kept in &part.own {
        let entity = deleted.get(kept.entity)?;
        let mut clears = Vec::new();
        for name in &kept.clears {
            let cleared = field(entity, name)?;
            column_type(cleared)?;
            clears.extend(cleared.columns().into_iter().map(|(column, _)| column));
        }
        clears.extend(retired_in(&entity.table));
        let now = now.clone()?;
        let mut set = Vec::new();
        for changed in &entity.fields {
            if changed.generated == Some(jadpo_std::Generated::OnChange) {
                set.push((changed.column.clone(), now.clone()));
            }
            if changed.version() {
                set.push((changed.column.clone(), version_bumped(changed)));
            }
        }
        // What it refers to may go, and it stays.
        let mut references = Vec::new();
        let referring = part.kept.iter().find(|held| held.entity == entity.name);
        for reference in referring.iter().flat_map(|held| &held.references) {
            let column = field(entity, &reference.field)?.column.as_str();
            if !clears.iter().any(|cleared| cleared == column) {
                references.push((column, reference.target));
            }
        }
        let history = entity.audit.is_some().then(|| text::KeptHistory {
            born: writing.param(
                WriteSource::Stored(jadpo_std::SqlValue::Text(entity.born.clone())),
                SqlType::Text,
            ),
            references: referring
                .iter()
                .flat_map(|held| &held.references)
                .map(|reference| (reference.field.clone(), reference.target))
                .collect(),
            clears: kept.clears.clone(),
        });
        kept_people.push(text::Own {
            entity: kept.entity,
            clears,
            references,
            now,
            set,
            history,
        });
    }
    let people: Vec<(usize, &str)> = deleted
        .iter()
        .enumerate()
        .skip(here)
        .filter(|(_, entity)| entity.person)
        .map(|(at, entity)| (at, entity.name.as_str()))
        .collect();
    let mut keys = Vec::new();
    for (at, name) in &people {
        let mut held = Vec::new();
        for key in provider_keys.iter().filter(|key| key.entity == *name) {
            let column = field(deleted.get(*at)?, &key.field)?.column.as_str();
            held.push((key.connection.as_str(), column));
        }
        if !held.is_empty() {
            keys.push((*at, held));
        }
    }
    // Everyone it erases leaves the feature flags, in the store that keeps
    // them (area 16, "The log").
    let flags = flags
        .iter()
        .any(|held| held == store)
        .then(|| writing.param(WriteSource::Now, SqlType::Timestamp));
    // The person's id in the Matter command log becomes `<erased>`, in the
    // store that keeps it (area 11, "Every command is kept").
    let commanded = commands == Some(store)
        && deleted
            .first()
            .is_some_and(|person| sign_in.contains_key(&person.name));
    // Each record it deletes that owns OAuth grants here takes them with it
    // (area 11, "Disconnecting"; chunk K12).
    let mut grants = Vec::new();
    for (at, entity) in deleted.iter().enumerate().skip(here) {
        for owner in granting_entities
            .iter()
            .filter(|owner| owner.entity == entity.name && owner.store == store)
        {
            let now = writing.param(WriteSource::Now, SqlType::Timestamp);
            grants.push((
                at,
                owner.connections.as_slice(),
                owner.revocable.as_slice(),
                now,
            ));
        }
    }
    Some(EraseParts {
        tables: deleted.iter().map(|entity| entity.table.as_str()).collect(),
        follows,
        keeps,
        signed_in,
        audited,
        own: kept_people,
        flags,
        commanded,
        people,
        keys,
        grants,
    })
}

/// Each person entity's erasure, one statement for each store its records
/// are in, none with policy, which is what the runtime runs after the main
/// commit and at every start (area 15, "What erasure reaches" and "What
/// erasure doesn't rewrite"; chunk P4c). An entity the check refuses to
/// erase, or that is never erased, has its statements all the same, since a
/// log may name one its application no longer erases.
pub(crate) fn erasure_plan(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    numbering: &crate::providers::Numbering,
) -> jadpo_std::erasure::ErasurePlan {
    use jadpo_std::erasure::{
        ErasureLog, ErasurePlan, LOG_SUBSCRIBER, PersonPlan, ProviderErasure, StoreErasure,
    };
    let model = jadpo_check::data::data_model(db, project);
    let erasures = jadpo_check::erasure::erasures(db, project);
    let sign_in = crate::purge::sign_in_state(db, project);
    let retired = retired_columns(db, project);
    let flags_held = stores_holding_flags(db, project);
    let commands_held = store_holding_commands(db, project);
    let granting_held = granting_entities(db, project);
    let log =
        jadpo_check::privacy::privacy(db, project)
            .log
            .as_ref()
            .map(|(store, kind)| match kind {
                jadpo_check::data::ConnectionKind::Files => ErasureLog::Files {
                    connection: store.clone(),
                },
                _ => ErasureLog::Database {
                    store: store.clone(),
                },
            });
    let apps: Vec<String> =
        crate::audit::subscribers_of(db, project, jadpo_std::erasure::PERSON_ERASED_KEY);
    let provider_keys = jadpo_check::provider_erasure::provider_keys(db, project);
    let part_of = |person: &EntityModel,
                   part: &jadpo_check::erasure::Erasure,
                   store: &str|
     -> Option<StoreErasure> {
        let own = person.store.as_deref() == Some(store);
        let mut writing = Writing::default();
        let id = writing.param(WriteSource::Input(0), SqlType::Uuid);
        let parts = erase_parts(
            model,
            &sign_in,
            &retired,
            (store, part),
            &mut writing,
            own,
            (
                &provider_keys,
                &flags_held,
                &granting_held,
                commands_held.as_deref(),
            ),
        )?;
        let sql = if own {
            let by_id = text::equal("id", &id);
            parts.statement(text::EraseRoot::Found(std::slice::from_ref(&by_id)))
        } else {
            parts.statement(text::EraseRoot::Given(&id))
        };
        let present = if own {
            text::erase_present(&person.table, person.keeps_erased())
        } else {
            let mut references = Vec::new();
            for follow in part.follows.iter().filter(|follow| follow.from == 0) {
                let holder = model.entity(part.deleted.get(follow.to)?)?;
                references.push((
                    holder.table.as_str(),
                    field(holder, &follow.field)?.column.as_str(),
                ));
            }
            for kept in &part.kept {
                let holder = model.entity(&kept.entity)?;
                for reference in kept.references.iter().filter(|held| held.target == 0) {
                    references.push((
                        holder.table.as_str(),
                        field(holder, &reference.field)?.column.as_str(),
                    ));
                }
            }
            text::erase_referring(&references)
        };
        Some(StoreErasure {
            store: store.to_string(),
            sql,
            params: writing.params.clone(),
            present,
            people: parts.erased(),
        })
    };
    let mut people = Vec::new();
    for person in model.entities.iter().filter(|entity| entity.person) {
        let Some(erasure) = erasures.people.get(&person.name) else {
            continue;
        };
        let Some(store) = person.store.as_deref() else {
            continue;
        };
        let Some(own) = erasure
            .stores
            .get(store)
            .and_then(|part| part_of(person, part, store))
        else {
            continue;
        };
        let elsewhere: Vec<StoreErasure> = erasure
            .stores
            .iter()
            .filter(|(name, _)| name.as_str() != store)
            .filter_map(|(name, part)| part_of(person, part, name))
            .collect();
        let mut flags = flags_erasures(&flags_held, &person.table);
        if let Some(store) = commands_held.as_deref()
            && sign_in.contains_key(&person.name)
        {
            flags.push(commands_erasure(store, &person.table));
        }
        let mut subscribers = apps.clone();
        subscribers.extend(
            elsewhere
                .iter()
                .chain(&flags)
                .filter(|part| part.store != store)
                .map(|part| part.store.as_str())
                .collect::<std::collections::BTreeSet<&str>>()
                .into_iter()
                .map(jadpo_std::erasure::store_subscriber),
        );
        subscribers.extend(
            provider_keys
                .iter()
                .filter(|key| key.entity == person.name)
                .map(|key| jadpo_std::erasure::provider_subscriber(&key.connection)),
        );
        if log.is_some() {
            subscribers.push(LOG_SUBSCRIBER.to_string());
        }
        subscribers.sort();
        people.push(PersonPlan {
            entity: person.name.clone(),
            born: person.born.clone(),
            subscribers,
            own,
            elsewhere,
            flags,
        });
    }
    let providers = provider_keys
        .iter()
        .map(|key| ProviderErasure {
            connection: key.connection.clone(),
            operation: key.call.clone(),
            called: numbering
                .number(&key.connection, &key.call)
                .unwrap_or(u32::MAX),
            field: key.input_field.clone(),
        })
        .collect();
    ErasurePlan {
        clears: Vec::new(),
        people,
        log,
        providers,
        // Its setting's number is the plan's to give (chunk O5).
        reader: None,
    }
}

/// A rule an update by `id` checks of a value it works out from stored
/// fields, in the statement's `WHERE` (area 6, "A one-step update that
/// refuses"; chunk Q2b): `min` of `Stock(Product.stock - ordered)`.
struct RuleCheck {
    /// The construction's site.
    construction: SiteId,
    /// The type it builds.
    target: TypeRef,
    rule: jadpo_std::RuleKey,
    /// The field the update sets.
    field: String,
    /// The position among the write's `conflicts` of the arm mapping it.
    arm: u32,
}

/// What a write of an entity kept in Redis is planned from: its site's
/// parts (chunk Q10).
struct RedisSite<'b> {
    op: WriteOp,
    target: Option<SiteId>,
    by_id: bool,
    set: &'b [(Key, SiteId)],
    patch: Option<SiteId>,
    when_supplied: &'b [(Key, Vec<(Key, SiteId)>)],
    expected_version: Option<SiteId>,
    conflicts: &'b [ConflictArm],
    not_found: bool,
}

/// How an update gives a field its value, for the rules across the
/// entity's fields (chunk Q14): what a probe asks again in its own
/// numbering.
#[derive(Clone, Debug)]
enum How {
    /// A transition's fixed value.
    Fixed(jadpo_sql::Value),
    /// A value worked out from stored fields, at this site.
    Stored(SiteId),
    /// The input at this position.
    Input(u32),
    /// `value` when the patch supplied it, the stored value otherwise.
    Patched {
        supplied: WriteSource,
        value: WriteSource,
    },
}

/// One write's statement as it is built.
#[derive(Default)]
struct Writing {
    params: Vec<WriteParam>,
    inputs: Vec<(SiteId, Option<ValidatorId>)>,
    /// Each `File` field it sets, held to its settings first (chunk B1).
    files: Vec<FileCheck>,
}

impl Writing {
    /// `$n` for `source` sent as `ty`, sent once however often it is used.
    fn param(&mut self, source: WriteSource, ty: SqlType) -> String {
        let param = WriteParam { source, ty };
        let at = match self.params.iter().position(|p| *p == param) {
            Some(at) => at,
            None => {
                self.params.push(param);
                self.params.len() - 1
            }
        };
        jadpo_sql::placeholder(at)
    }

    /// The input `site`, worked out before the write runs, once however
    /// often the statement or a probe begun from its inputs uses it.
    fn input(&mut self, site: SiteId, validator: Option<ValidatorId>) -> u32 {
        if let Some(at) = self
            .inputs
            .iter()
            .position(|input| *input == (site, validator))
        {
            return at as u32;
        }
        self.inputs.push((site, validator));
        (self.inputs.len() - 1) as u32
    }

    /// A probe's statement, sent after the write's, from the same inputs.
    fn probing(&self) -> Writing {
        Writing {
            inputs: self.inputs.clone(),
            ..Writing::default()
        }
    }
}

impl Bind for Writing {
    fn bind(&mut self, value: &jadpo_sql::Value, ty: SqlType) -> Option<String> {
        match value {
            jadpo_sql::Value::Now => Some(self.param(WriteSource::Now, ty)),
            _ => None,
        }
    }

    /// A literal or an enum value, bound as the storage codec made it
    /// (chunk 5.5w3b).
    fn stored(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        let ty = value.ty();
        Some(self.param(WriteSource::Stored(value), ty))
    }

    /// An enum's variant, bound as a literal is, marked so a development
    /// timeline shows it (chunk E2).
    fn variant(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        let ty = value.ty();
        Some(self.param(WriteSource::StoredVariant(value), ty))
    }
}

impl CallerBind for Writing {
    fn caller(&mut self, part: CallerPart) -> String {
        self.param(WriteSource::Caller(part), part.ty())
    }
}

impl Planner<'_> {
    /// The plan of the write at `site` of `body`.
    pub(crate) fn write(&mut self, body: &Body, site: SiteId) -> Option<WriteSitePlan> {
        let Node::Expr(Expr::Write {
            entity,
            op,
            transition,
            target,
            erase,
            by_id,
            set,
            patch,
            when_supplied,
            expected_version,
            conflicts,
            missing,
            not_found,
            ..
        }) = &body.site(site).node
        else {
            return None;
        };
        let name = self.types.name(entity).to_string();
        let model: &DataModel = self.model;
        let entity_model = model.entity(&name)?;
        if *erase {
            return self.erase(entity_model, (*target)?);
        }
        // An entity kept in Redis runs no statement (chunk Q10).
        if entity_model.redis {
            return self.redis_write(
                body,
                entity_model,
                RedisSite {
                    op: *op,
                    target: *target,
                    by_id: *by_id,
                    set,
                    patch: *patch,
                    when_supplied,
                    expected_version: *expected_version,
                    conflicts,
                    not_found: not_found.is_some(),
                },
            );
        }
        let store = entity_model.store.clone()?;
        let table = entity_model.table.as_str();
        let lifecycle = entity_model.lifecycle.as_ref();
        // The fields a cache keeps this entity's entries apart by, whose
        // values the statement gives back, before and after (area 5, "What
        // a change clears"; chunk Q15).
        let apart: Vec<String> = self
            .apart
            .get(&entity_model.name)
            .cloned()
            .unwrap_or_default();
        let record_columns = returning(entity_model);
        // The lifecycle transition it runs, as the lifecycle declares it.
        let transition = match transition {
            Some(key) => {
                let name = self.types.name(key).to_string();
                let (_, short) = name.split_once('.')?;
                Some(lifecycle?.transition(short)?)
            }
            None => None,
        };
        // A transition saying `reaches: hidden` finds only the records
        // `visible:` hides (area 5, "Restoring a hidden record").
        let reach = if transition.is_some_and(|t| t.hidden) {
            Reach::Hidden
        } else {
            Reach::Write
        };
        let mut writing = Writing::default();
        let mut guard: Option<(String, Option<String>, Vec<WriteParam>)> = None;
        // The rules an update by `id` checks of the values it works out from
        // stored fields, and what it asks when it writes no row (chunk Q2b).
        let mut checked: Vec<RuleCheck> = Vec::new();
        let mut stored_guard: Option<(String, Option<String>, Vec<WriteParam>)> = None;
        // What a change from an old copy asks when it writes no row (chunk
        // Q16).
        let mut version_probe: Option<(String, Option<String>, Vec<WriteParam>)> = None;
        let mut version_expected: Option<u32> = None;
        let unpoliced: Option<String>;
        let policy: Option<PolicyRefusal>;
        // What keeps the references it sets inside the tenant (area 9).
        let mut kept: Vec<String> = Vec::new();
        // Where each reference's value comes from, for a refusal's failure.
        let mut written_refs: Vec<(String, MissingValue)> = Vec::new();
        // An update's or a delete's row, by where its `id` comes from.
        let mut row: Option<RowCheck> = None;
        // The rules across its fields it checks before its statement, each
        // field's value as the record will be written (chunk Q14).
        let mut record_checks: Vec<(String, Vec<RuleValue>)> = Vec::new();
        // Those it checks in its statement instead, each with its SQL in the
        // probe's numbering, asked when the write changes no row.
        let mut statement_rules: Vec<(String, String)> = Vec::new();
        // Whether a transition's `when:` is asked among those rules.
        let mut probe_when = false;
        // The `id` a create gives, when its entity takes one (area 5, "Ids
        // the client makes"; chunk F2).
        let mut supplied_id: Option<WriteSource> = None;
        let sql = match op {
            WriteOp::Create => {
                let given: Vec<(String, u32)> = set
                    .iter()
                    .map(|(key, value)| {
                        let validator = self.types.validator_id(&TypeRef::Field(key.clone()));
                        let input = writing.input(*value, Some(validator));
                        (self.types.field_name(key).to_string(), input)
                    })
                    .collect();
                supplied_id = given
                    .iter()
                    .find(|(name, _)| name == "id")
                    .filter(|_| entity_model.supplied())
                    .map(|(_, input)| WriteSource::Input(*input));
                let identity = supplied_id.clone().unwrap_or(WriteSource::NewId);
                let mut names: Vec<String> = Vec::new();
                let mut values = Vec::new();
                // Each field's value, as the new record's grants read it.
                let mut new: Vec<(String, String)> = Vec::new();
                for field in &entity_model.fields {
                    // Every field is stored, or there is no statement.
                    column_type(field)?;
                    // A field the lifecycle owns starts at its `initial:`
                    // value, or `none`, unless a data builder gives it, to
                    // make a record in a state only transitions reach
                    // (area 13, "Data builders"); no other create can.
                    let owned = lifecycle.filter(|l| l.owns(&field.name));
                    if let Some(lifecycle) = owned
                        && !given.iter().any(|(name, _)| *name == field.name)
                    {
                        let value = lifecycle
                            .initial
                            .iter()
                            .find(|(name, _)| *name == field.name)
                            .map_or_else(
                                || Some(jadpo_sql::NULL.to_string()),
                                |(_, value)| jadpo_sql::value(&mut writing, value, &field.column()),
                            )?;
                        names.push(field.column.clone());
                        new.push((field.name.clone(), value.clone()));
                        values.push(value);
                        continue;
                    }
                    // A total starts at 0, its column's default, and only
                    // the database moves it, as the records it counts are
                    // written (area 5, "Totals the runtime keeps"; chunk
                    // Q17).
                    if field.total.is_some() {
                        new.push((field.name.clone(), "0".to_string()));
                        continue;
                    }
                    // A record's version starts at 1 (area 6, "A change
                    // made from an old copy"; chunk Q16).
                    if field.version() {
                        names.push(field.column.clone());
                        new.push((field.name.clone(), "1".to_string()));
                        values.push("1".to_string());
                        continue;
                    }
                    let source = if field.name == "id" {
                        identity.clone()
                    } else if field.generated.is_some() {
                        WriteSource::Now
                    } else {
                        let (_, input) = given.iter().find(|(name, _)| *name == field.name)?;
                        if field.reference.is_some() {
                            written_refs.push((
                                field.name.clone(),
                                MissingValue::Arg {
                                    index: *input,
                                    path: Vec::new(),
                                },
                            ));
                        }
                        WriteSource::Input(*input)
                    };
                    // A compound type goes into its several columns (area
                    // 19).
                    let json = self.json_codec(entity_model, field);
                    // A sealed value is bound to the new record's `id`.
                    let sealed = self
                        .sealed_form(entity_model, field)
                        .map(|form| (form, identity.clone()));
                    let parts =
                        field_columns(&mut writing, entity_model, field, &source, json, sealed)?;
                    let first = parts.first().map(|(_, value)| value.clone())?;
                    for (column, value) in parts {
                        names.push(column);
                        values.push(value);
                    }
                    new.push((field.name.clone(), first));
                }
                // Every rule across its fields, held to the values it
                // writes before anything is sent (chunk Q14).
                if !entity_model.rules.is_empty() {
                    let mut values = Vec::new();
                    for field in &entity_model.fields {
                        let given = given.iter().find(|(name, _)| *name == field.name);
                        values.push(match given {
                            Some((_, input)) => RuleValue::Source(WriteSource::Input(*input)),
                            // No rule reads the `id` a create makes.
                            None if field.name == "id" => RuleValue::None,
                            None if field.generated.is_some() => {
                                RuleValue::Source(WriteSource::Now)
                            }
                            None => match lifecycle.and_then(|l| {
                                l.initial.iter().find(|(name, _)| *name == field.name)
                            }) {
                                Some((_, value)) => self.fixed_value(entity_model, field, value)?,
                                None => RuleValue::None,
                            },
                        });
                    }
                    for rule in &entity_model.rules {
                        record_checks.push((rule.name.clone(), values.clone()));
                    }
                }
                // The new record's grants hold of its values, in the
                // same statement (area 9).
                let founds = self.founds(body, entity_model, set);
                let joins = self.joins(body, entity_model, set);
                let columns: Vec<(String, String)> =
                    names.iter().cloned().zip(values.iter().cloned()).collect();
                let row = Row::New {
                    values: &new,
                    founds,
                    joins,
                    columns: &columns,
                };
                let condition = self.policy(&mut writing, entity_model, Effect::Create, &row)?;
                // A link record needs `update` on the record it links,
                // whoever's grants decide its own create (chunk F6).
                let linked = self.links_updated(&mut writing, entity_model, &new)?;
                let condition = all_of(condition, linked);
                // A field whose own `policy:` narrows who may set it, set
                // by the request: setting nothing is never refused.
                let mut narrowed = Vec::new();
                for (name, _) in &given {
                    let Some(who) =
                        self.field_policy(&mut writing, entity_model, name, Effect::Create, &row)?
                    else {
                        continue;
                    };
                    let value = new.iter().find(|(n, _)| n == name)?.1.clone();
                    narrowed.push(if field(entity_model, name)?.nullable {
                        jadpo_sql::policy::unless_none(&value, &who)
                    } else {
                        who
                    });
                }
                let condition = all_of(condition, narrowed);
                // Each reference it sets inside the tenant points at a
                // record of the new record's tenant, with or without
                // policy (area 9).
                let set_names: Vec<String> = given.iter().map(|(name, _)| name.clone()).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let new_value =
                    |name: &str| new.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
                kept = self.kept_in_tenant(entity_model, &set_names, &new_value, true)?;
                let condition = all_of(condition, kept.clone());
                let plain = if kept.is_empty() {
                    text::insert(table, &names, &values, &returning(entity_model))
                } else {
                    jadpo_sql::policy::insert_when(
                        table,
                        &names,
                        &values,
                        &all_of(jadpo_sql::policy::ANYONE.to_string(), kept.clone()),
                        &returning(entity_model),
                    )
                };
                if condition == jadpo_sql::policy::ANYONE {
                    unpoliced = None;
                    policy = None;
                    plain
                } else {
                    unpoliced = Some(plain);
                    policy = Some(PolicyRefusal::Create);
                    jadpo_sql::policy::insert_when(
                        table,
                        &names,
                        &values,
                        &condition,
                        &returning(entity_model),
                    )
                }
            }
            WriteOp::Update | WriteOp::Delete => {
                let record = writing.input((*target)?, None);
                let id_source = if *by_id {
                    WriteSource::Input(record)
                } else {
                    WriteSource::Field {
                        input: record,
                        field: "id".to_string(),
                    }
                };
                let mut assignments: Vec<String> = Vec::new();
                // Each field it changes, with its value once written, as
                // SQL the `WHERE` can test.
                let mut changed: Vec<(String, String)> = Vec::new();
                // What each field's own `policy:` adds for the fields the
                // write changes (area 9, "Field restrictions").
                let mut narrowed: Vec<String> = Vec::new();
                // How each field it changes gets its value, for the rules
                // across its fields (chunk Q14).
                let mut hows: Vec<(String, How)> = Vec::new();
                if let Some(transition) = transition {
                    // A transition sets its fields to their fixed values,
                    // and every field generated on change to the clock.
                    for (name, value) in &transition.set {
                        let field = field(entity_model, name)?;
                        hows.push((name.clone(), How::Fixed(value.clone())));
                        let value = jadpo_sql::value(&mut writing, value, &field.column())?;
                        assignments.push(text::equal(&field.column, &value));
                        changed.push((name.clone(), value.clone()));
                        if *op == WriteOp::Update
                            && let Some(who) = self.field_policy(
                                &mut writing,
                                entity_model,
                                name,
                                Effect::Update,
                                &Row::Table,
                            )?
                        {
                            narrowed.push(who);
                        }
                    }
                    for field in &entity_model.fields {
                        if field.generated == Some(jadpo_std::Generated::OnChange) {
                            let ty = column_type(field)?.param();
                            let now = writing.param(WriteSource::Now, ty);
                            assignments.push(text::equal(&field.column, &now));
                        }
                    }
                    // A record's version moves on with every change (chunk
                    // Q16).
                    if let Some(version) = entity_model.version() {
                        assignments.push(text::equal(&version.column, &version_bumped(version)));
                    }
                } else if *op == WriteOp::Update {
                    // `set:`, in the order written.
                    for (key, value) in set {
                        let field_name = self.types.field_name(key).to_string();
                        if let Some(who) = self.field_policy(
                            &mut writing,
                            entity_model,
                            &field_name,
                            Effect::Update,
                            &Row::Table,
                        )? {
                            narrowed.push(who);
                        }
                        let field = field(entity_model, &field_name)?;
                        let ty = column_type(field)?.param();
                        let validator = self.types.validator_id(&TypeRef::Field(key.clone()));
                        let parts = if *by_id && stored_in(body, *value) {
                            hows.push((field_name.clone(), How::Stored(*value)));
                            // A value kept in several columns is worked
                            // out column by column, and one kept whole as
                            // its JSON copied (chunk Q2).
                            if field.compound.is_some() || field.json.is_some() {
                                let parts = self.stored_parts(
                                    body,
                                    *value,
                                    entity_model,
                                    field,
                                    &mut writing,
                                )?;
                                field
                                    .columns()
                                    .into_iter()
                                    .map(|(column, _)| column)
                                    .zip(parts)
                                    .collect()
                            } else {
                                let sql =
                                    self.stored_sql(body, *value, entity_model, ty, &mut writing)?;
                                vec![(field.column.clone(), sql)]
                            }
                        } else {
                            let input = writing.input(*value, Some(validator));
                            hows.push((field_name.clone(), How::Input(input)));
                            if field.reference.is_some() {
                                written_refs.push((
                                    field_name.clone(),
                                    MissingValue::Arg {
                                        index: input,
                                        path: Vec::new(),
                                    },
                                ));
                            }
                            let json = self.json_codec(entity_model, field);
                            let sealed = self
                                .sealed_form(entity_model, field)
                                .map(|form| (form, id_source.clone()));
                            field_columns(
                                &mut writing,
                                entity_model,
                                field,
                                &WriteSource::Input(input),
                                json,
                                sealed,
                            )?
                        };
                        let first = parts
                            .first()
                            .map(|(_, sql)| sql.clone())
                            .unwrap_or_default();
                        for (column, sql) in parts {
                            assignments.push(text::equal(&column, &sql));
                        }
                        changed.push((field_name.clone(), first));
                    }
                    // `patch:` and `when_supplied:`.
                    let mut supplied_fields: Vec<String> = Vec::new();
                    let mut patch_input = None;
                    if let Some(patch) = patch {
                        let input = writing.input(*patch, None);
                        patch_input = Some(input);
                        let input_ty = match &body.site(*patch).ty {
                            TypeRef::Node(key) => Some(key.clone()),
                            _ => None,
                        };
                        let input_fields: Vec<String> = input_ty
                            .and_then(|key| self.types.shape_plan(&key))
                            .map(|shape| shape.fields.iter().map(|f| f.name.clone()).collect())
                            .unwrap_or_default();
                        for name in input_fields {
                            let Some(field) = field(entity_model, &name) else {
                                continue;
                            };
                            let ty = column_type(field)?.param();
                            let supplied = writing.param(
                                WriteSource::Supplied {
                                    input,
                                    field: name.clone(),
                                },
                                SqlType::Bool,
                            );
                            let json = self.json_codec(entity_model, field);
                            let sealed = self
                                .sealed_form(entity_model, field)
                                .map(|form| (form, id_source.clone()));
                            let parts = field_columns(
                                &mut writing,
                                entity_model,
                                field,
                                &WriteSource::Field {
                                    input,
                                    field: name.clone(),
                                },
                                json,
                                sealed,
                            )?;
                            let _ = ty;
                            let (first_column, first) = parts.first().cloned()?;
                            for (column, value) in &parts {
                                assignments.push(text::set_when(column, &supplied, value));
                            }
                            hows.push((
                                name.clone(),
                                How::Patched {
                                    supplied: WriteSource::Supplied {
                                        input,
                                        field: name.clone(),
                                    },
                                    value: WriteSource::Field {
                                        input,
                                        field: name.clone(),
                                    },
                                },
                            ));
                            changed.push((
                                name.clone(),
                                supplied_value(table, &first_column, &supplied, &first),
                            ));
                            if let Some(who) = self.field_policy(
                                &mut writing,
                                entity_model,
                                &name,
                                Effect::Update,
                                &Row::Table,
                            )? {
                                narrowed
                                    .push(jadpo_sql::policy::unless_unsupplied(&supplied, &who));
                            }
                            if field.reference.is_some() {
                                written_refs.push((
                                    name.clone(),
                                    MissingValue::Arg {
                                        index: input,
                                        path: vec![name.clone()],
                                    },
                                ));
                            }
                            supplied_fields.push(name);
                        }
                        for (supplied_key, fields) in when_supplied {
                            let supplied_name = self.types.field_name(supplied_key).to_string();
                            let supplied_source = WriteSource::Supplied {
                                input,
                                field: supplied_name.clone(),
                            };
                            let supplied = writing.param(
                                WriteSource::Supplied {
                                    input,
                                    field: supplied_name,
                                },
                                SqlType::Bool,
                            );
                            for (key, value) in fields {
                                let field_name = self.types.field_name(key).to_string();
                                let field = field(entity_model, &field_name)?;
                                let ty = column_type(field)?.param();
                                let validator =
                                    self.types.validator_id(&TypeRef::Field(key.clone()));
                                let at = writing.input(*value, Some(validator));
                                if field.reference.is_some() {
                                    written_refs.push((
                                        field_name.clone(),
                                        MissingValue::Arg {
                                            index: at,
                                            path: Vec::new(),
                                        },
                                    ));
                                }
                                let _ = ty;
                                let json = self.json_codec(entity_model, field);
                                let sealed = self
                                    .sealed_form(entity_model, field)
                                    .map(|form| (form, id_source.clone()));
                                let parts = field_columns(
                                    &mut writing,
                                    entity_model,
                                    field,
                                    &WriteSource::Input(at),
                                    json,
                                    sealed,
                                )?;
                                let (first_column, first) = parts.first().cloned()?;
                                for (column, value) in &parts {
                                    assignments.push(text::set_when(column, &supplied, value));
                                }
                                hows.push((
                                    field_name.clone(),
                                    How::Patched {
                                        supplied: supplied_source.clone(),
                                        value: WriteSource::Input(at),
                                    },
                                ));
                                changed.push((
                                    field_name.clone(),
                                    supplied_value(table, &first_column, &supplied, &first),
                                ));
                                if let Some(who) = self.field_policy(
                                    &mut writing,
                                    entity_model,
                                    &field_name,
                                    Effect::Update,
                                    &Row::Table,
                                )? {
                                    narrowed.push(jadpo_sql::policy::unless_unsupplied(
                                        &supplied, &who,
                                    ));
                                }
                            }
                        }
                    }
                    // The fields generated on every change.
                    for field in &entity_model.fields {
                        if field.generated != Some(jadpo_std::Generated::OnChange) {
                            continue;
                        }
                        let ty = column_type(field)?.param();
                        let now = writing.param(WriteSource::Now, ty);
                        if let Some(input) = patch_input {
                            let any = writing.param(
                                WriteSource::AnySupplied {
                                    input,
                                    fields: supplied_fields.clone(),
                                },
                                SqlType::Bool,
                            );
                            assignments.push(text::set_when(&field.column, &any, &now));
                        } else {
                            assignments.push(text::equal(&field.column, &now));
                        }
                    }
                    // And the record's version, when the update changes
                    // anything (chunk Q16).
                    if let Some(version) = entity_model.version() {
                        let bumped = version_bumped(version);
                        if let Some(input) = patch_input {
                            let any = writing.param(
                                WriteSource::AnySupplied {
                                    input,
                                    fields: supplied_fields.clone(),
                                },
                                SqlType::Bool,
                            );
                            assignments.push(text::set_when(&version.column, &any, &bumped));
                        } else {
                            assignments.push(text::equal(&version.column, &bumped));
                        }
                    }
                    if assignments.is_empty() {
                        assignments.push(text::equal("id", &text::column("id")));
                    }
                }
                // A record moved to another tenant (only a listed action
                // may) needs what a create of it there would (area 9,
                // "Moving a record to another tenant").
                if *op == WriteOp::Update
                    && let Some(tenancy) = self
                        .access
                        .entity(&entity_model.name)
                        .and_then(|policy| policy.tenancy.as_ref())
                    && changed.iter().any(|(n, _)| *n == tenancy.via)
                    && let Some(member) = self.moved_to(&mut writing, entity_model, &changed)?
                {
                    narrowed.push(member);
                }
                // Each reference it changes inside the tenant points at a
                // record of the record's tenant, with or without policy
                // (area 9).
                if *op == WriteOp::Update {
                    let names: Vec<String> = changed.iter().map(|(n, _)| n.clone()).collect();
                    let new_value = |name: &str| match changed.iter().rev().find(|(n, _)| n == name)
                    {
                        Some((_, value)) => Some(value.clone()),
                        None => Some(jadpo_sql::policy::qualified(
                            table,
                            &field(entity_model, name)?.column,
                        )),
                    };
                    kept = self.kept_in_tenant(entity_model, &names, &new_value, false)?;
                }
                let id = writing.param(id_source.clone(), SqlType::Uuid);
                let mut conditions = vec![text::equal("id", &id)];
                conditions.extend(self.access(&mut writing, entity_model, reach)?);
                // A delete needs `delete` whether it removes the record or
                // runs the lifecycle's `delete` transition; every other
                // transition is an update, and one bringing back a record
                // a delete may have hidden needs `delete` too (area 9,
                // "Transitions and deletes").
                let restores = transition.is_some_and(|t| {
                    lifecycle.is_some_and(|lifecycle| lifecycle.restores_deleted(&t.name))
                });
                let effects: &[Effect] = if *op == WriteOp::Delete {
                    &[Effect::Delete]
                } else if restores {
                    &[Effect::Update, Effect::Delete]
                } else {
                    &[Effect::Update]
                };
                let granted = self.policy_all(&mut writing, entity_model, effects, &Row::Table)?;
                let open =
                    granted == jadpo_sql::policy::ANYONE && narrowed.is_empty() && kept.is_empty();
                // Writing no row asks whether the record is there under its
                // lifecycle: then policy refused it. With a field's own
                // policy, it asks again under the record's grants: then the
                // field's refused it.
                policy = if open {
                    None
                } else {
                    let mut asking = Writing::default();
                    let id = asking.param(id_source.clone(), SqlType::Uuid);
                    let mut asked = vec![text::equal("id", &id)];
                    asked.extend(self.access(&mut asking, entity_model, reach)?);
                    let mut probe = text::select_one(table);
                    text::where_clause(&mut probe, &asked, "");
                    let fields_probe = if narrowed.is_empty() && kept.is_empty() {
                        None
                    } else {
                        let mut asking = Writing::default();
                        let id = asking.param(id_source.clone(), SqlType::Uuid);
                        let mut asked = vec![text::equal("id", &id)];
                        asked.extend(self.access(&mut asking, entity_model, reach)?);
                        let record =
                            self.policy_all(&mut asking, entity_model, effects, &Row::Table)?;
                        if record != jadpo_sql::policy::ANYONE {
                            asked.push(record);
                        }
                        let mut probe = text::select_one(table);
                        text::where_clause(&mut probe, &asked, "");
                        Some(FieldProbe {
                            sql: probe,
                            params: asking.params,
                        })
                    };
                    Some(PolicyRefusal::Probe {
                        sql: probe,
                        params: asking.params,
                        fields: fields_probe,
                    })
                };
                // A transition's `when:` joins the `WHERE` when it can
                // refuse a visible record; writing no row then asks which
                // it was, the record or the condition.
                if let Some(transition) = transition
                    && transition.guarded
                    && let Some(when) = &transition.when
                {
                    let mut asking = Writing::default();
                    let id = asking.param(id_source.clone(), SqlType::Uuid);
                    let mut asked = vec![text::equal("id", &id)];
                    asked.extend(self.access(&mut asking, entity_model, reach)?);
                    let mut bare = text::select_one(table);
                    text::where_clause(&mut bare, &asked, "");
                    let asked_policy =
                        self.policy_all(&mut asking, entity_model, effects, &Row::Table)?;
                    // A field the caller may not change refuses the write
                    // before its condition can: the probe asks with the
                    // fields' grants too, so a refused field is 403, not
                    // the condition's failure (area 9, "Field
                    // restrictions").
                    let mut fields = Vec::new();
                    if *op == WriteOp::Update {
                        for (name, _) in &transition.set {
                            if let Some(who) = self.field_policy(
                                &mut asking,
                                entity_model,
                                name,
                                Effect::Update,
                                &Row::Table,
                            )? {
                                fields.push(who);
                            }
                        }
                    }
                    if asked_policy == jadpo_sql::policy::ANYONE && fields.is_empty() {
                        guard = Some((bare, None, asking.params));
                    } else {
                        if asked_policy != jadpo_sql::policy::ANYONE {
                            asked.push(asked_policy);
                        }
                        asked.extend(fields);
                        let mut probe = text::select_one(table);
                        text::where_clause(&mut probe, &asked, "");
                        guard = Some((probe, Some(bare), asking.params));
                    }
                    conditions.push(jadpo_sql::condition(
                        &mut writing,
                        entity_model,
                        when,
                        false,
                    )?);
                }
                // Each rule a construction over stored fields maps joins the
                // `WHERE`, so the value is checked as it is worked out;
                // writing no row then asks which rule, if any, the value
                // breaks now (area 6, "A one-step update that refuses";
                // chunk Q2b).
                if *by_id && *op == WriteOp::Update {
                    checked = self.rule_checks(body, conflicts, entity_model)?;
                }
                // Each rule across the entity's fields over a field it
                // changes (area 5, "Rules across an entity's fields"; chunk
                // Q14): checked before the statement when every field the
                // rule reads is known, the loaded record's or the values
                // given; otherwise, by `id` leaving a field as stored or
                // working one out, or in a transition, in the statement's
                // `WHERE`, each rule an arm maps.
                let mapped: Vec<String> = conflicts
                    .iter()
                    .filter(|arm| arm.rule.kind() == Some(Kind::Rule))
                    .map(|arm| {
                        let name = self.types.name(&arm.rule);
                        name.rsplit('.').next().unwrap_or_default().to_string()
                    })
                    .collect();
                let mut in_statement: Vec<&jadpo_check::data::entity_rules::RuleModel> = Vec::new();
                if *op == WriteOp::Update || transition.is_some() {
                    let how_of = |name: &str| {
                        hows.iter()
                            .rev()
                            .find(|(n, _)| n == name)
                            .map(|(_, how)| how)
                    };
                    for rule in &entity_model.rules {
                        if !rule.reads.iter().any(|f| how_of(f).is_some()) {
                            continue;
                        }
                        let left = rule.reads.iter().any(|f| match how_of(f) {
                            Some(How::Input(_)) => false,
                            Some(How::Patched { .. }) | None => *by_id,
                            Some(How::Fixed(_) | How::Stored(_)) => true,
                        });
                        if transition.is_some() || left {
                            if mapped.contains(&rule.name) {
                                in_statement.push(rule);
                            }
                            continue;
                        }
                        let kept = |name: &str| {
                            if *by_id {
                                RuleValue::None
                            } else {
                                RuleValue::Source(WriteSource::Field {
                                    input: record,
                                    field: name.to_string(),
                                })
                            }
                        };
                        let values = entity_model
                            .fields
                            .iter()
                            .map(|field| match how_of(&field.name) {
                                Some(How::Input(input)) => {
                                    RuleValue::Source(WriteSource::Input(*input))
                                }
                                Some(How::Patched { supplied, value }) => RuleValue::Patched {
                                    supplied: supplied.clone(),
                                    value: value.clone(),
                                    otherwise: Box::new(kept(&field.name)),
                                },
                                _ => kept(&field.name),
                            })
                            .collect();
                        record_checks.push((rule.name.clone(), values));
                    }
                }
                for rule in &in_statement {
                    let changed_value = |field: &jadpo_check::data::FieldModel| {
                        Some(match changed.iter().rev().find(|(n, _)| *n == field.name) {
                            Some((_, value)) => value.clone(),
                            None => text::column(&field.column),
                        })
                    };
                    let mut changed_value = changed_value;
                    if let Some(holds) = jadpo_check::data::entity_rules::rule_sql(
                        entity_model,
                        &rule.condition,
                        &mut changed_value,
                    ) {
                        conditions.push(holds);
                    }
                }
                if !checked.is_empty() || !in_statement.is_empty() {
                    for check in &checked {
                        let holds = self.rule_holds(body, check, entity_model, &mut writing)?;
                        conditions.push(holds);
                    }
                    let mut asking = writing.probing();
                    let id = asking.param(id_source.clone(), SqlType::Uuid);
                    let mut asked = vec![text::equal("id", &id)];
                    asked.extend(self.access(&mut asking, entity_model, reach)?);
                    let mut holds = Vec::new();
                    for check in &checked {
                        holds.push(self.rule_holds(body, check, entity_model, &mut asking)?);
                    }
                    // A guarded transition's `when:` is asked first among
                    // them, as its own guard asks it.
                    if !in_statement.is_empty()
                        && let Some(transition) = transition
                        && transition.guarded
                        && let Some(when) = &transition.when
                    {
                        holds.push(jadpo_sql::condition(
                            &mut asking,
                            entity_model,
                            when,
                            false,
                        )?);
                        guard = None;
                        probe_when = true;
                    }
                    for rule in &in_statement {
                        let mut value = |field: &jadpo_check::data::FieldModel| match hows
                            .iter()
                            .rev()
                            .find(|(n, _)| *n == field.name)
                        {
                            Some((_, how)) => {
                                self.new_value(body, entity_model, field, how, &mut asking)
                            }
                            None => Some(text::column(&field.column)),
                        };
                        holds.push(jadpo_check::data::entity_rules::rule_sql(
                            entity_model,
                            &rule.condition,
                            &mut value,
                        )?);
                        statement_rules.push((rule.name.clone(), String::new()));
                    }
                    let mut bare = text::select_values(table, &holds);
                    text::where_clause(&mut bare, &asked, "");
                    let asked_policy =
                        self.policy_all(&mut asking, entity_model, effects, &Row::Table)?;
                    // A field the caller may not change refuses the write
                    // before a rule can, as a transition's guard asks.
                    let mut fields = Vec::new();
                    let mut names: Vec<String> = Vec::new();
                    for (name, _) in &hows {
                        if !names.contains(name) {
                            names.push(name.clone());
                        }
                    }
                    for name in &names {
                        if let Some(who) = self.field_policy(
                            &mut asking,
                            entity_model,
                            name,
                            Effect::Update,
                            &Row::Table,
                        )? {
                            fields.push(who);
                        }
                    }
                    if asked_policy == jadpo_sql::policy::ANYONE && fields.is_empty() {
                        stored_guard = Some((bare, None, asking.params));
                    } else {
                        if asked_policy != jadpo_sql::policy::ANYONE {
                            asked.push(asked_policy);
                        }
                        asked.extend(fields);
                        let mut probe = text::select_values(table, &holds);
                        text::where_clause(&mut probe, &asked, "");
                        stored_guard = Some((probe, Some(bare), asking.params));
                    }
                }
                // `expected_version:` joins the `WHERE`, so two changes made
                // from one copy can't both win; writing no row then asks
                // whether the record is there with another version (area 6,
                // "A change made from an old copy"; chunk Q16).
                if let (Some(expected), Some(version)) = (expected_version, entity_model.version())
                {
                    let input = writing.input(*expected, None);
                    let given = writing.param(WriteSource::Input(input), SqlType::Int8);
                    conditions.push(text::equal(&version.column, &given));
                    let mut asking = writing.probing();
                    let id = asking.param(id_source.clone(), SqlType::Uuid);
                    let given = asking.param(WriteSource::Input(input), SqlType::Int8);
                    let mut asked = vec![text::equal("id", &id)];
                    asked.extend(self.access(&mut asking, entity_model, reach)?);
                    asked.push(text::not_equal(&version.column, &given));
                    // The version the record holds, which a development
                    // timeline shows beside the one expected (chunk E2).
                    let holds = [text::column(&version.column)];
                    version_expected = asking
                        .params
                        .iter()
                        .position(|param| param.source == WriteSource::Input(input))
                        .map(|at| at as u32);
                    let mut bare = text::select_values(table, &holds);
                    text::where_clause(&mut bare, &asked, "");
                    let asked_policy =
                        self.policy_all(&mut asking, entity_model, effects, &Row::Table)?;
                    // A field the caller may not change refuses the write
                    // before a stale version can, as a transition's guard
                    // asks.
                    let mut fields = Vec::new();
                    let changed_fields: Vec<String> = match transition {
                        Some(transition) => transition
                            .set
                            .iter()
                            .map(|(name, _)| name.clone())
                            .collect(),
                        None => set
                            .iter()
                            .map(|(key, _)| self.types.field_name(key).to_string())
                            .collect(),
                    };
                    if *op == WriteOp::Update {
                        for name in &changed_fields {
                            if let Some(who) = self.field_policy(
                                &mut asking,
                                entity_model,
                                name,
                                Effect::Update,
                                &Row::Table,
                            )? {
                                fields.push(who);
                            }
                        }
                    }
                    version_probe =
                        if asked_policy == jadpo_sql::policy::ANYONE && fields.is_empty() {
                            Some((bare, None, asking.params))
                        } else {
                            if asked_policy != jadpo_sql::policy::ANYONE {
                                asked.push(asked_policy);
                            }
                            asked.extend(fields);
                            let mut probe = text::select_values(table, &holds);
                            text::where_clause(&mut probe, &asked, "");
                            Some((probe, Some(bare), asking.params))
                        };
                }
                // A version is runtime state, not an application input. Reserve
                // its own slot (never deduplicate it with a literal NULL).
                let version = writing.params.len() as u32;
                writing.params.push(WriteParam {
                    source: WriteSource::Stored(jadpo_std::SqlValue::Null(SqlType::Text)),
                    ty: SqlType::Text,
                });
                let expected = jadpo_sql::placeholder(version as usize);
                conditions.push(text::holds_row_version(&expected));
                row = Some(RowCheck {
                    table: table.to_string(),
                    id: id_source,
                    version,
                    sql: text::row_version(table),
                });
                // An update reads the values it replaces in its own
                // statement, locking the row as it reads it, and gives them
                // back after the record (chunk Q15); a delete gives back
                // what it removed below.
                let updates = transition.is_some() || *op == WriteOp::Update;
                let befores: Vec<String> = if updates {
                    apart.iter().map(|column| text::before(column)).collect()
                } else {
                    Vec::new()
                };
                let write = |conditions: &[String]| {
                    let mut sql = if updates {
                        text::update(table, &assignments)
                    } else {
                        text::delete(table)
                    };
                    if !befores.is_empty() {
                        text::from_before(&mut sql, table, &apart, &id);
                    }
                    text::where_clause(&mut sql, conditions, "");
                    if *op == WriteOp::Update {
                        text::returning_also(&mut sql, &record_columns, &befores);
                    } else if !befores.is_empty() {
                        text::returning_also(&mut sql, &apart, &befores);
                    }
                    sql
                };
                if open {
                    unpoliced = None;
                    write(&conditions)
                } else {
                    let mut plain = conditions.clone();
                    plain.extend(kept.iter().cloned());
                    unpoliced = Some(write(&plain));
                    if granted != jadpo_sql::policy::ANYONE {
                        conditions.push(granted);
                    }
                    conditions.extend(narrowed);
                    conditions.extend(kept.iter().cloned());
                    write(&conditions)
                }
            }
        };
        // A delete that removes a record for good takes the sign-in state
        // of everyone it deletes who signs in, in the same statement, as
        // retention and erasure do (area 8, "Deleting someone who signs
        // in"; chunk 10.13b), and the OAuth grants of every record it
        // deletes or a cascade reaches, moving them to be revoked from the
        // time it runs (area 11, "A grant follows its owner's record";
        // chunk K12c). A lifecycle's `delete` transition keeps the record,
        // and with it whatever its `active:` still decides.
        let mut signs_out = false;
        let (sql, unpoliced) = if *op == WriteOp::Delete && transition.is_none() {
            let now = crate::purge::grants_reached(model, entity_model, &self.granting_entities)
                .then(|| writing.param(WriteSource::Now, SqlType::Timestamp));
            // What it removed of the fields a cache keeps entries apart by,
            // after each `id` it gives back (chunk Q15).
            let wrap = |sql: &str| {
                let mut returning_ids = sql.to_string();
                let mut given = vec!["id".to_string()];
                given.extend(apart.iter().cloned());
                text::returning(&mut returning_ids, &given);
                crate::purge::signing_out(
                    model,
                    entity_model,
                    &returning_ids,
                    &self.sign_in,
                    &apart,
                    (&self.granting_entities, now.as_deref()),
                )
            };
            match wrap(&sql) {
                Some(wrapped) => {
                    signs_out = true;
                    let plain = match unpoliced {
                        Some(plain) => Some(wrap(&plain)?),
                        None => None,
                    };
                    (wrapped, plain)
                }
                None if apart.is_empty() => (sql, unpoliced),
                None => {
                    let gave = |mut sql: String| {
                        text::returning(&mut sql, &apart);
                        sql
                    };
                    (gave(sql), unpoliced.map(gave))
                }
            }
        } else {
            (sql, unpoliced)
        };
        // Where its row holds each value a cache keeps entries apart by.
        let held_apart: Vec<HeldApart> = apart
            .iter()
            .enumerate()
            .map(|(i, column)| {
                let (i, k) = (i as u32, apart.len() as u32);
                let after = record_columns
                    .iter()
                    .position(|held| held == column)
                    .map(|at| at as u32);
                let (before, after) = match op {
                    WriteOp::Create => (None, after),
                    WriteOp::Update => (Some(record_columns.len() as u32 + i), after),
                    WriteOp::Delete if transition.is_some() => (Some(k + i), Some(i)),
                    WriteOp::Delete if signs_out => (Some(1 + i), None),
                    WriteOp::Delete => (Some(i), None),
                };
                HeldApart {
                    field: column.clone(),
                    before,
                    after,
                }
            })
            .collect();
        // What each refusal raises: an arm's failure, a missing record's
        // not-found failure, or a record deleted since it was loaded.
        let mut refusals: Vec<Refusal> = Vec::new();
        let mut guarded_at = None;
        let mut version_at = None;
        for (at, arm) in conflicts.iter().enumerate() {
            // A rule of a value worked out from stored fields: below.
            if arm.stored.is_some() {
                continue;
            }
            // A stale version (chunk Q16).
            if let Some(version) = entity_model.version()
                && arm.rule.kind() == Some(Kind::Field)
                && self.types.name(&arm.rule) == format!("{}.{}", entity_model.name, version.name)
            {
                version_at = Some(refusals.len() as u32);
                refusals.push(Refusal {
                    constraint: format!("version: {}.{}", entity_model.name, version.name),
                    raises: Raises::Arm(at as u32),
                });
                continue;
            }
            if arm.rule.kind() == Some(Kind::Transition) {
                // The transition's `when:` refusing the record.
                guarded_at = Some(refusals.len() as u32);
                refusals.push(Refusal {
                    constraint: format!("when: {}", self.types.name(&arm.rule)),
                    raises: Raises::Arm(at as u32),
                });
                continue;
            }
            let Some(constraint) = self.constraint(&arm.rule) else {
                continue;
            };
            refusals.push(Refusal {
                constraint,
                raises: Raises::Arm(at as u32),
            });
        }
        // Each rule a value worked out from stored fields can break, in the
        // order its probe's columns say whether it holds (chunk Q2b).
        let mut rules_at = Vec::new();
        for check in &checked {
            rules_at.push(refusals.len() as u32);
            refusals.push(Refusal {
                constraint: format!(
                    "{}: {}.{}",
                    check.rule.word(),
                    entity_model.name,
                    check.field
                ),
                raises: Raises::Arm(check.arm),
            });
        }
        // Then a transition's `when:` and the rules across the entity's
        // fields its statement checks, in the probe's order (chunk Q14).
        let rule_refusal = |name: &str| {
            let constraint =
                jadpo_check::data::entity_rules::rule_check_name(&entity_model.table, name);
            refusals
                .iter()
                .position(|refusal| refusal.constraint == constraint)
                .map(|at| at as u32)
        };
        if probe_when {
            rules_at.push(guarded_at?);
        }
        for (name, _) in &statement_rules {
            rules_at.push(rule_refusal(name)?);
        }
        let record_rules = if record_checks.is_empty() {
            Vec::new()
        } else {
            let across = self.types.across(&TypeRef::Node(entity.clone()));
            let mut out = Vec::new();
            for (name, fields) in record_checks {
                let rule = across.iter().find(|rule| rule.name == name)?.clone();
                out.push(jadpo_std::write::KeptRule {
                    name: format!("{}.{name}", entity_model.name),
                    rule,
                    fields,
                    refusal: rule_refusal(&name),
                });
            }
            out
        };
        for (field_name, value) in written_refs {
            let Some(field) = field(entity_model, &field_name) else {
                continue;
            };
            let Some(reference) = &field.reference else {
                continue;
            };
            let constraint = foreign_key(entity_model, field);
            if refusals
                .iter()
                .any(|refusal| refusal.constraint == constraint)
            {
                continue;
            }
            let may_be_missing = missing
                .iter()
                .any(|(key, _)| self.types.field_name(key) == field_name);
            let raises = if may_be_missing {
                let target = model.entity(&reference.target)?;
                Raises::NotFound(self.not_found(target, value)?)
            } else {
                Raises::Gone(format!(
                    "the `{}` this {} refers to was deleted after it was loaded",
                    reference.target,
                    op.word()
                ))
            };
            refusals.push(Refusal { constraint, raises });
        }
        let missing = match not_found {
            Some(_) => Some(self.not_found(
                entity_model,
                MissingValue::Arg {
                    index: 0,
                    path: Vec::new(),
                },
            )?),
            None => None,
        };
        // A supplied id refused before anything is sent raises the arm a
        // taken one does (chunk F2), which the checker requires.
        let supplied = match supplied_id {
            Some(source) => {
                let pkey = object_name(&[&entity_model.table], "pkey");
                let refusal = refusals
                    .iter()
                    .position(|refusal| refusal.constraint == pkey)?;
                Some(jadpo_std::write::SuppliedId {
                    source,
                    refusal: refusal as u32,
                })
            }
            None => None,
        };
        let returns = (*op != WriteOp::Delete).then(|| self.returned(entity_model));
        let returns = match returns {
            Some(returned) => Some(returned?),
            None => None,
        };
        // What it records in an audited entity's history, in the same
        // transaction (area 16; chunk B11).
        let audit = self.audit(
            entity_model,
            *op,
            transition.is_some(),
            row.as_ref().map(|row| row.id.clone()),
        )?;
        // And what its cascade changes of audited records (chunk B16).
        let cascades = self.cascades(
            entity_model,
            *op,
            transition.is_some(),
            row.as_ref().map(|row| row.id.clone()),
        )?;
        Some(WriteSitePlan {
            plan: WritePlan {
                clears: Vec::new(),
                entity: entity_model.name.clone(),
                apart: held_apart,
                store,
                op: *op,
                sql,
                unpoliced,
                policy,
                guard: match (guard, guarded_at, stored_guard) {
                    (Some((sql, unpoliced, params)), Some(refusal), _) => Some(Guard {
                        sql,
                        unpoliced,
                        params,
                        refusal,
                        rules: Vec::new(),
                    }),
                    (_, _, Some((sql, unpoliced, params))) => Some(Guard {
                        sql,
                        unpoliced,
                        params,
                        refusal: *rules_at.first()?,
                        rules: rules_at,
                    }),
                    _ => None,
                },
                params: writing.params,
                returns,
                by_id: *by_id,
                refusals,
                missing,
                kept_in_tenant: !kept.is_empty(),
                row,
                files: writing.files,
                audit,
                cascades,
                erased: Vec::new(),
                signs_out,
                redis: None,
                version: match (version_probe, version_at) {
                    (Some((sql, unpoliced, params)), Some(refusal)) => Some(VersionCheck {
                        sql,
                        unpoliced,
                        params,
                        refusal,
                        expected: version_expected,
                    }),
                    _ => None,
                },
                rules: record_rules,
                supplied,
            },
            inputs: writing.inputs,
        })
    }

    /// The plan of `site`, a write of `entity`, kept in Redis (area 6,
    /// "Reading and writing entities in Redis"; chunk Q10): what each field
    /// it sets keeps, from its site's inputs or, for an update by `id`,
    /// worked out from what is stored as its action commits; and what each
    /// unique field's refusal raises.
    fn redis_write(
        &mut self,
        body: &Body,
        entity: &EntityModel,
        site: RedisSite<'_>,
    ) -> Option<WriteSitePlan> {
        use jadpo_std::redis::Kept;
        let mut writing = Writing::default();
        let target = match site.op {
            WriteOp::Create => None,
            WriteOp::Update | WriteOp::Delete => Some(writing.input(site.target?, None)),
        };
        let mut set: Vec<(String, Kept)> = Vec::new();
        match site.op {
            WriteOp::Create => {
                let given: Vec<(String, u32)> = site
                    .set
                    .iter()
                    .map(|(key, value)| {
                        let validator = self.types.validator_id(&TypeRef::Field(key.clone()));
                        let input = writing.input(*value, Some(validator));
                        (self.types.field_name(key).to_string(), input)
                    })
                    .collect();
                for field in &entity.fields {
                    let kept = if field.name == "id" {
                        Kept::NewId
                    } else if field.generated.is_some() {
                        Kept::Now
                    } else if field.version() {
                        // The record's revision, which the runtime sets
                        // (chunk Q16).
                        Kept::Version
                    } else {
                        let (_, input) = given.iter().find(|(name, _)| *name == field.name)?;
                        Kept::Input(*input)
                    };
                    set.push((field.name.clone(), kept));
                }
            }
            WriteOp::Update => {
                for (key, value) in site.set {
                    let name = self.types.field_name(key).to_string();
                    let kept = if site.by_id && stored_in(body, *value) {
                        self.redis_kept(body, *value, &mut writing)?
                    } else {
                        let validator = self.types.validator_id(&TypeRef::Field(key.clone()));
                        Kept::Input(writing.input(*value, Some(validator)))
                    };
                    set.push((name, kept));
                }
                if let Some(patch) = site.patch {
                    let input = writing.input(patch, None);
                    let input_ty = match &body.site(patch).ty {
                        TypeRef::Node(key) => Some(key.clone()),
                        _ => None,
                    };
                    let names: Vec<String> = input_ty
                        .and_then(|key| self.types.shape_plan(&key))
                        .map(|shape| shape.fields.iter().map(|f| f.name.clone()).collect())
                        .unwrap_or_default();
                    for name in names {
                        if field(entity, &name).is_some() {
                            set.push((name.clone(), Kept::Patched { input, field: name }));
                        }
                    }
                    for (supplied, fields) in site.when_supplied {
                        let supplied = self.types.field_name(supplied).to_string();
                        for (key, value) in fields {
                            let validator = self.types.validator_id(&TypeRef::Field(key.clone()));
                            let at = writing.input(*value, Some(validator));
                            set.push((
                                self.types.field_name(key).to_string(),
                                Kept::WhenSupplied {
                                    input,
                                    fields: vec![supplied.clone()],
                                    value: Box::new(Kept::Input(at)),
                                },
                            ));
                        }
                    }
                }
                // Every field generated on change takes the clock.
                for field in &entity.fields {
                    if field.generated == Some(jadpo_std::Generated::OnChange)
                        && !set.iter().any(|(name, _)| *name == field.name)
                    {
                        set.push((field.name.clone(), Kept::Now));
                    }
                }
            }
            WriteOp::Delete => {}
        }
        let redis_entity = self.redis_entity(entity)?;
        // What each `conflict:` arm's unique field raises.
        let mut refusals: Vec<Refusal> = Vec::new();
        let mut conflicts: Vec<(u32, u32)> = Vec::new();
        let mut expected = None;
        for (at, arm) in site.conflicts.iter().enumerate() {
            if arm.stored.is_some() || arm.rule.kind() != Some(Kind::Field) {
                continue;
            }
            // A stale version (chunk Q16).
            if let (Some(version), Some(given)) = (entity.version(), site.expected_version)
                && self.types.name(&arm.rule) == format!("{}.{}", entity.name, version.name)
            {
                expected = Some((writing.input(given, None), refusals.len() as u32));
                refusals.push(Refusal {
                    constraint: format!("version: {}.{}", entity.name, version.name),
                    raises: Raises::Arm(at as u32),
                });
                continue;
            }
            let Some(constraint) = self.constraint(&arm.rule) else {
                continue;
            };
            let name = self.types.name(&arm.rule).to_string();
            let short = name.rsplit('.').next().unwrap_or_default();
            let Some(place) = redis_entity
                .unique
                .iter()
                .position(|keyed| keyed.field == short)
            else {
                continue;
            };
            conflicts.push((u32::try_from(place).ok()?, refusals.len() as u32));
            refusals.push(Refusal {
                constraint,
                raises: Raises::Arm(at as u32),
            });
        }
        // Each rule across its fields, checked before anything is kept,
        // from the values the write gives (chunk Q14); an update by `id`
        // that leaves a field a rule reads as stored is refused while
        // compiling, since Redis runs no statement that could check it.
        let mut rules = Vec::new();
        if site.op != WriteOp::Delete && !entity.rules.is_empty() {
            for (at, arm) in site.conflicts.iter().enumerate() {
                if arm.rule.kind() == Some(Kind::Rule)
                    && let Some(constraint) = self.constraint(&arm.rule)
                {
                    refusals.push(Refusal {
                        constraint,
                        raises: Raises::Arm(at as u32),
                    });
                }
            }
            let across = self
                .types
                .across(&TypeRef::Node(self.types.named(&entity.name)?));
            let kept = |name: &str| match (site.op, target) {
                (WriteOp::Update, Some(input)) if !site.by_id => {
                    RuleValue::Source(WriteSource::Field {
                        input,
                        field: name.to_string(),
                    })
                }
                _ => RuleValue::None,
            };
            let value = |name: &str| -> Option<RuleValue> {
                Some(match set.iter().rev().find(|(n, _)| n == name) {
                    None => kept(name),
                    Some((_, Kept::Input(input))) => RuleValue::Source(WriteSource::Input(*input)),
                    // A new record's `id` and version, which no rule reads
                    // (chunk Q16).
                    Some((_, Kept::NewId | Kept::Version)) => RuleValue::None,
                    Some((_, Kept::Now)) => RuleValue::Source(WriteSource::Now),
                    Some((_, Kept::Patched { input, field })) => RuleValue::Patched {
                        supplied: WriteSource::Supplied {
                            input: *input,
                            field: field.clone(),
                        },
                        value: WriteSource::Field {
                            input: *input,
                            field: field.clone(),
                        },
                        otherwise: Box::new(kept(name)),
                    },
                    Some((
                        _,
                        Kept::WhenSupplied {
                            input,
                            fields,
                            value,
                        },
                    )) => match (fields.as_slice(), value.as_ref()) {
                        ([supplied], Kept::Input(at)) => RuleValue::Patched {
                            supplied: WriteSource::Supplied {
                                input: *input,
                                field: supplied.clone(),
                            },
                            value: WriteSource::Input(*at),
                            otherwise: Box::new(kept(name)),
                        },
                        _ => return None,
                    },
                    Some(_) => return None,
                })
            };
            for rule in &entity.rules {
                let writes = site.op == WriteOp::Create
                    || rule.reads.iter().any(|f| set.iter().any(|(n, _)| n == f));
                if !writes {
                    continue;
                }
                let Some(fields) = entity
                    .fields
                    .iter()
                    .map(|field| value(&field.name))
                    .collect::<Option<Vec<RuleValue>>>()
                else {
                    continue;
                };
                let constraint =
                    jadpo_check::data::entity_rules::rule_check_name(&entity.table, &rule.name);
                rules.push(jadpo_std::write::KeptRule {
                    name: format!("{}.{}", entity.name, rule.name),
                    rule: across.iter().find(|r| r.name == rule.name)?.clone(),
                    fields,
                    refusal: refusals
                        .iter()
                        .position(|refusal| refusal.constraint == constraint)
                        .map(|at| at as u32),
                });
            }
        }
        let missing = if site.not_found {
            Some(self.not_found(
                entity,
                MissingValue::Arg {
                    index: 0,
                    path: Vec::new(),
                },
            )?)
        } else {
            None
        };
        Some(WriteSitePlan {
            plan: WritePlan {
                rules,
                entity: entity.name.clone(),
                apart: Vec::new(),
                store: redis_entity.store.clone(),
                op: site.op,
                sql: String::new(),
                unpoliced: None,
                policy: None,
                params: Vec::new(),
                returns: None,
                by_id: site.by_id,
                refusals,
                guard: None,
                missing,
                kept_in_tenant: false,
                row: None,
                files: Vec::new(),
                audit: None,
                cascades: None,
                erased: Vec::new(),
                signs_out: false,
                clears: Vec::new(),
                redis: Some(Box::new(jadpo_std::redis::RedisWrite {
                    entity: redis_entity,
                    target,
                    set,
                    conflicts,
                    expected,
                })),
                version: None,
                supplied: None,
            },
            inputs: writing.inputs,
        })
    }

    /// What an update by `id` of a record in Redis keeps from the value at
    /// `site`: a stored field, whole numbers added and taken away, or an
    /// input the executor works out.
    fn redis_kept(
        &mut self,
        body: &Body,
        site: SiteId,
        writing: &mut Writing,
    ) -> Option<jadpo_std::redis::Kept> {
        use jadpo_std::redis::Kept;
        if !stored_in(body, site) {
            return Some(Kept::Input(writing.input(site, None)));
        }
        Some(match &body.site(site).node {
            Node::Expr(Expr::Stored { field: key }) => {
                Kept::Stored(self.types.field_name(key).to_string())
            }
            Node::Expr(Expr::Binary {
                op: op @ (BinaryOp::Add | BinaryOp::Subtract),
                lhs,
                rhs,
            }) => {
                let lhs = Box::new(self.redis_kept(body, *lhs, writing)?);
                let rhs = Box::new(self.redis_kept(body, *rhs, writing)?);
                match op {
                    BinaryOp::Add => Kept::Add(lhs, rhs),
                    _ => Kept::Subtract(lhs, rhs),
                }
            }
            Node::Expr(Expr::Unary {
                op: UnaryOp::Negate,
                operand,
            }) => Kept::Negate(Box::new(self.redis_kept(body, *operand, writing)?)),
            Node::Expr(Expr::Call {
                callee: Callee::Construct(_),
                args,
                ..
            }) => {
                let [Some(inner)] = args.as_slice() else {
                    return None;
                };
                self.redis_kept(body, *inner, writing)?
            }
            _ => return None,
        })
    }

    /// The plan of a person's erasure, `User.erase(user_id)` (area 15,
    /// "Erasure"; chunk P3): one statement that finds the person's record
    /// by its `id` under the policy that lets the caller delete it,
    /// hidden or not, and every record erasure deletes with it, then
    /// clears what each record it keeps refers to, deletes them all with
    /// the sign-in state of anyone among them who signs in, and returns
    /// a row for each person it erased. Writing no row is the person's
    /// not-found failure, asked of the record without policy as a delete
    /// asks. As policy sees it, it is a `delete` of the person's record
    /// (area 9, "Grants"); the records of theirs it reaches need no grant,
    /// as purge needs none, since an erasure that stopped short would be
    /// worse than none. A record that belongs to several people loses its
    /// marked fields only once none of its other references leads to a
    /// person the erasure keeps (chunk P4). Only what is in their store:
    /// [`erasure_plan`] gives what the commit sets off in each other.
    fn erase(&mut self, person: &EntityModel, target: SiteId) -> Option<WriteSitePlan> {
        let model: &DataModel = self.model;
        let erasure = self.lookup.erasure(&person.name)?.clone();
        let store = person.store.clone()?;
        let here = erasure.stores.get(&store)?;
        let mut writing = Writing::default();
        let record = writing.input(target, None);
        let id = writing.param(WriteSource::Input(record), SqlType::Uuid);
        let parts = erase_parts(
            model,
            &self.sign_in,
            &self.retired,
            (&store, here),
            &mut writing,
            true,
            (
                &self.provider_keys,
                &self.flag_stores,
                &self.granting_entities,
                self.command_store.as_deref(),
            ),
        )?;
        let by_id = text::equal("id", &id);
        let granted = self.policy(&mut writing, person, Effect::Delete, &Row::Table)?;
        let plain = parts.statement(text::EraseRoot::Found(std::slice::from_ref(&by_id)));
        let (sql, unpoliced, policy) = if granted == jadpo_sql::policy::ANYONE {
            (plain, None, None)
        } else {
            let mut asking = Writing::default();
            let asked = asking.param(WriteSource::Input(record), SqlType::Uuid);
            let mut probe = text::select_one(&person.table);
            text::where_clause(&mut probe, &[text::equal("id", &asked)], "");
            let sql = parts.statement(text::EraseRoot::Found(&[by_id, granted]));
            (
                sql,
                Some(plain),
                Some(PolicyRefusal::Probe {
                    sql: probe,
                    params: asking.params,
                    fields: None,
                }),
            )
        };
        let erased = parts.erased();
        drop(parts);
        let missing = self.not_found(
            person,
            MissingValue::Arg {
                index: 0,
                path: Vec::new(),
            },
        )?;
        Some(WriteSitePlan {
            plan: WritePlan {
                clears: Vec::new(),
                entity: person.name.clone(),
                apart: Vec::new(),
                store,
                op: WriteOp::Delete,
                sql,
                unpoliced,
                policy,
                params: writing.params,
                returns: None,
                by_id: true,
                refusals: Vec::new(),
                guard: None,
                missing: Some(missing),
                kept_in_tenant: false,
                row: None,
                files: Vec::new(),
                audit: None,
                cascades: None,
                erased,
                signs_out: false,
                redis: None,
                version: None,
                rules: Vec::new(),
                supplied: None,
            },
            inputs: writing.inputs,
        })
    }

    /// A value an update by `id` works out from stored fields, as SQL: a
    /// stored field is its column, `+` (`||` joining text), `-` and a
    /// construction (which the
    /// checker proved can't fail) are worked out by the database, and
    /// anything else is an input the executor works out first.
    fn stored_sql(
        &mut self,
        body: &Body,
        site: SiteId,
        entity: &EntityModel,
        ty: SqlType,
        writing: &mut Writing,
    ) -> Option<String> {
        if !stored_in(body, site) {
            let input = writing.input(site, None);
            return Some(writing.param(WriteSource::Input(input), ty));
        }
        Some(match &body.site(site).node {
            Node::Expr(Expr::Stored { field: key }) => {
                let field = field(entity, self.types.field_name(key))?;
                text::column(&field.column)
            }
            Node::Expr(Expr::Binary {
                op: op @ (BinaryOp::Add | BinaryOp::Subtract),
                lhs,
                rhs,
            }) => {
                let lhs = self.stored_sql(body, *lhs, entity, ty, writing)?;
                let rhs = self.stored_sql(body, *rhs, entity, ty, writing)?;
                // Jadpo's `+` joins text, which SQL writes `||`.
                match op {
                    BinaryOp::Add => text::plus(&lhs, &rhs, ty == SqlType::Text),
                    _ => text::minus(&lhs, &rhs),
                }
            }
            Node::Expr(Expr::Unary {
                op: UnaryOp::Negate,
                operand,
            }) => text::negate(&self.stored_sql(body, *operand, entity, ty, writing)?),
            Node::Expr(Expr::Call {
                callee: Callee::Construct(_),
                args,
                ..
            }) => {
                let [Some(inner)] = args.as_slice() else {
                    return None;
                };
                self.stored_sql(body, *inner, entity, ty, writing)?
            }
            _ => return None,
        })
    }

    /// The SQL of the value `how` gives `field`, bound in `writing`: what a
    /// probe works out again of a write's new record (chunk Q14).
    fn new_value(
        &mut self,
        body: &Body,
        entity: &EntityModel,
        field: &jadpo_check::data::FieldModel,
        how: &How,
        writing: &mut Writing,
    ) -> Option<String> {
        let first = |parts: Vec<(String, String)>| parts.first().map(|(_, sql)| sql.clone());
        match how {
            How::Fixed(value) => jadpo_sql::value(writing, value, &field.column()),
            How::Stored(site) => {
                let ty = column_type(field)?.param();
                self.stored_sql(body, *site, entity, ty, writing)
            }
            How::Input(input) => first(field_columns(
                writing,
                entity,
                field,
                &WriteSource::Input(*input),
                None,
                None,
            )?),
            How::Patched { supplied, value } => {
                let supplied = writing.param(supplied.clone(), SqlType::Bool);
                let value = first(field_columns(writing, entity, field, value, None, None)?)?;
                Some(supplied_value(
                    &entity.table,
                    &field.column,
                    &supplied,
                    &value,
                ))
            }
        }
    }

    /// A lifecycle's `initial:` value for `field`, as a rule across the
    /// entity's fields reads it before a create (chunk Q14).
    fn fixed_value(
        &self,
        entity: &EntityModel,
        field: &jadpo_check::data::FieldModel,
        value: &jadpo_sql::Value,
    ) -> Option<RuleValue> {
        use jadpo_std::Constant;
        Some(match value {
            jadpo_sql::Value::Now => RuleValue::Source(WriteSource::Now),
            jadpo_sql::Value::Literal(literal) => {
                let key = self
                    .types
                    .graph()
                    .named(Kind::Field, &format!("{}.{}", entity.name, field.name))
                    .map(|id| self.types.graph().node(id).key.clone())?;
                RuleValue::Constant(self.types.literal(literal, &TypeRef::Field(key))?)
            }
            jadpo_sql::Value::Variant { ty, variant } => {
                let shape = self
                    .types
                    .shape_plan(&self.types.variant_named(ty, variant))?;
                let plan = shape.variant?;
                RuleValue::Constant(Constant::Variant {
                    ty: ty.clone(),
                    ordinal: plan.ordinal,
                    name: plan.name,
                    fields: Vec::new(),
                })
            }
            _ => return None,
        })
    }

    /// Each rule a construction over stored fields can break, with the arm
    /// that maps it, its own or `invalid:` (area 6, "A one-step update that
    /// refuses"; chunk Q2b): construction by construction in the order
    /// `set:` gives them, each one's rules in the order the checker found
    /// them breakable.
    fn rule_checks(
        &self,
        body: &Body,
        conflicts: &[ConflictArm],
        entity: &EntityModel,
    ) -> Option<Vec<RuleCheck>> {
        let mut constructions: Vec<(SiteId, String)> = Vec::new();
        for arm in conflicts {
            if let Some(stored) = &arm.stored
                && !constructions
                    .iter()
                    .any(|(site, _)| *site == stored.construction)
            {
                let name = self.types.field_name(&arm.rule).to_string();
                field(entity, &name)?;
                constructions.push((stored.construction, name));
            }
        }
        let mut out = Vec::new();
        for (construction, field) in constructions {
            let Node::Expr(Expr::Call {
                callee: Callee::Construct(target),
                fallible: Fallible::Construction { rules, .. },
                ..
            }) = &body.site(construction).node
            else {
                return None;
            };
            let mapping = |rule: Option<jadpo_std::RuleKey>| {
                conflicts.iter().position(|arm| {
                    arm.stored.as_ref().is_some_and(|stored| {
                        stored.construction == construction && stored.rule == rule
                    })
                })
            };
            for rule in rules {
                let arm = mapping(Some(*rule)).or_else(|| mapping(None))?;
                out.push(RuleCheck {
                    construction,
                    target: target.clone(),
                    rule: *rule,
                    field: field.clone(),
                    arm: u32::try_from(arm).ok()?,
                });
            }
        }
        Some(out)
    }

    /// Whether the value `check`'s construction holds keeps its rule, as
    /// SQL the statement works out where it works the value out:
    /// `("stock" - $1) >= 0`, a bound for each type along the chain that
    /// sets one. An amount of money is held by its minor units, a duration
    /// by its milliseconds and text by its length in characters, as Jadpo
    /// holds them.
    fn rule_holds(
        &mut self,
        body: &Body,
        check: &RuleCheck,
        entity: &EntityModel,
        writing: &mut Writing,
    ) -> Option<String> {
        use jadpo_std::RuleKey;
        let Node::Expr(Expr::Call { args, .. }) = &body.site(check.construction).node else {
            return None;
        };
        let [Some(inner)] = args.as_slice() else {
            return None;
        };
        let target = field(entity, &check.field)?;
        let value = if target.compound == Some(MONEY) {
            let amount = jadpo_std::standard_type(MONEY)?
                .columns()
                .iter()
                .position(|(part, _)| *part == "amount")?;
            self.stored_parts(body, *inner, entity, target, writing)?
                .get(amount)?
                .clone()
        } else {
            let ty = column_type(target)?.param();
            self.stored_sql(body, *inner, entity, ty, writing)?
        };
        // A duration's bounds are its type's `min:` and `max:` too, held in
        // milliseconds as its column holds it.
        let (_, chain) = self.types.chain(&check.target)?;
        let mut held = Vec::new();
        for rules in &chain {
            let millis = |bound: Option<jadpo_std::Dur>| bound.map(|d| d.millis.to_string());
            let (bounded, bound): (fn(&str, &str) -> String, _) = match check.rule {
                RuleKey::Min => (
                    text::at_least,
                    rules
                        .min
                        .map(|n| n.to_string())
                        .or_else(|| millis(rules.min_duration)),
                ),
                RuleKey::Max => (
                    text::at_most,
                    rules
                        .max
                        .map(|n| n.to_string())
                        .or_else(|| millis(rules.max_duration)),
                ),
                RuleKey::MinLength => (text::at_least, rules.min_length.map(|n| n.to_string())),
                RuleKey::MaxLength => (text::at_most, rules.max_length.map(|n| n.to_string())),
                _ => return None,
            };
            let Some(bound) = bound else {
                continue;
            };
            let subject = match check.rule {
                RuleKey::MinLength | RuleKey::MaxLength => text::char_length(&value),
                _ => value.clone(),
            };
            held.push(bounded(&subject, &bound));
        }
        match held.len() {
            0 => None,
            1 => held.pop(),
            _ => Some(jadpo_sql::policy::grouped(&held)),
        }
    }

    /// A value of `target`'s type, kept in several columns or whole as its
    /// JSON in one, that an update by `id` works out from stored fields, as
    /// SQL for each of `target`'s columns (chunk Q2): a stored field is its
    /// columns, copied; a construction (which the checker proved can't
    /// fail) is what it holds; an amount of money's `+` and `-` add its
    /// minor units, held to what an amount holds, in the currency both
    /// sides' types fix, which the left one's column gives; and any other
    /// part of an amount is an input the executor works out first, its
    /// columns its parts. The checker allows nothing else.
    fn stored_parts(
        &mut self,
        body: &Body,
        site: SiteId,
        entity: &EntityModel,
        target: &jadpo_check::data::FieldModel,
        writing: &mut Writing,
    ) -> Option<Vec<String>> {
        let money = target.compound == Some(MONEY);
        if !stored_in(body, site) {
            if !money {
                return None;
            }
            let input = writing.input(site, None);
            return target
                .columns()
                .into_iter()
                .enumerate()
                .map(|(index, (_, sql_type))| {
                    let part = WriteSource::Part {
                        of: Box::new(WriteSource::Input(input)),
                        index: u32::try_from(index).ok()?,
                    };
                    let ty = SqlType::of_column(&sql_type)?.param();
                    Some(writing.param(part, ty))
                })
                .collect();
        }
        Some(match &body.site(site).node {
            Node::Expr(Expr::Stored { field: key }) => {
                let field = field(entity, self.types.field_name(key))?;
                let columns: Vec<String> = field
                    .columns()
                    .into_iter()
                    .map(|(column, _)| text::column(&column))
                    .collect();
                if columns.len() != target.columns().len() {
                    return None;
                }
                columns
            }
            Node::Expr(Expr::Call {
                callee: Callee::Construct(_),
                args,
                ..
            }) => {
                let [Some(inner)] = args.as_slice() else {
                    return None;
                };
                self.stored_parts(body, *inner, entity, target, writing)?
            }
            Node::Expr(Expr::Binary {
                op: op @ (BinaryOp::Add | BinaryOp::Subtract),
                lhs,
                rhs,
            }) if money => {
                let amount = jadpo_std::standard_type(MONEY)?
                    .columns()
                    .iter()
                    .position(|(part, _)| *part == "amount")?;
                let lhs = self.stored_parts(body, *lhs, entity, target, writing)?;
                // The right amount gives only its minor units: its currency
                // is the left one's.
                let rhs = if stored_in(body, *rhs) {
                    self.stored_parts(body, *rhs, entity, target, writing)?
                        .get(amount)?
                        .clone()
                } else {
                    let input = writing.input(*rhs, None);
                    let part = WriteSource::Part {
                        of: Box::new(WriteSource::Input(input)),
                        index: u32::try_from(amount).ok()?,
                    };
                    let ty = SqlType::of_column(&target.columns().get(amount)?.1)?.param();
                    writing.param(part, ty)
                };
                let sum = match op {
                    BinaryOp::Add => text::plus(lhs.get(amount)?, &rhs, false),
                    _ => text::minus(lhs.get(amount)?, &rhs),
                };
                let mut out = lhs;
                out[amount] = text::money_minor(&sum);
                out
            }
            _ => return None,
        })
    }

    /// The constraint the database knows a rule by: a unique field's or a
    /// named unique rule's key, or a reference's foreign key.
    /// Whether a create of `entity` setting `set` founds a tenant (area 9,
    /// "Tenancy"): it is a membership scoped to the tenant, in the action
    /// that created the tenant's record, whose scope it sets from that
    /// record's `id`. A `var` holding the create, or the create itself,
    /// names the record; it runs before the membership's create whenever
    /// that does, since the variable is in scope there.
    fn founds(&self, body: &Body, entity: &EntityModel, set: &[(Key, SiteId)]) -> bool {
        let Some(scope) = self
            .access
            .membership(&entity.name)
            .and_then(|held| held.scope.as_deref())
        else {
            return false;
        };
        let Some(tenancy) = self
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.tenancy.as_ref())
            .filter(|tenancy| tenancy.via == scope)
        else {
            return false;
        };
        let Some((_, value)) = set
            .iter()
            .find(|(key, _)| self.types.field_name(key) == scope)
        else {
            return false;
        };
        let Node::Expr(Expr::Field { receiver, field }) = &body.site(*value).node else {
            return false;
        };
        if self.types.field_name(field) != "id" {
            return false;
        }
        let mut record = *receiver;
        if let Node::Expr(Expr::Local(local)) = &body.site(record).node {
            if body.local(*local).kind != LocalKind::Var {
                return false;
            }
            let declared = body.sites.iter().find_map(|site| match &site.node {
                Node::Stmt(Stmt::Var {
                    local: Some(at),
                    value: Some(value),
                }) if at == local => Some(*value),
                _ => None,
            });
            let Some(declared) = declared else {
                return false;
            };
            record = declared;
        }
        if let Node::Expr(Expr::Attempt {
            inner: Some(inner), ..
        }) = &body.site(record).node
        {
            record = *inner;
        }
        matches!(
            &body.site(record).node,
            Node::Expr(Expr::Write { entity, op: WriteOp::Create, .. })
                if self.types.name(entity) == tenancy.entity
        )
    }

    /// Whether a create of `entity` setting `set` joins its tenant by an
    /// invitation (area 9, "Joining by an invitation"; chunk F3): it is a
    /// membership scoped to the tenant whose scope and role it sets from
    /// the scope and role of one record an invitation entity's `redeem`
    /// in the same action's body gave back, through a `var`, so the
    /// invitee neither picks the tenant nor the role. The redeem runs
    /// before the create whenever that does, since the variable is in
    /// scope there; who the member is, the caller, its statement checks.
    fn joins(&self, body: &Body, entity: &EntityModel, set: &[(Key, SiteId)]) -> bool {
        let Some(held) = self.access.membership(&entity.name) else {
            return false;
        };
        let Some(scope) = held.scope.as_deref() else {
            return false;
        };
        if !self
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.tenancy.as_ref())
            .is_some_and(|tenancy| tenancy.via == scope)
        {
            return false;
        }
        // The `var` and the invitation field a value of `set` is read from.
        let read_from = |name: &str| -> Option<(jadpo_graph::body::LocalId, String)> {
            let (_, value) = set
                .iter()
                .find(|(key, _)| self.types.field_name(key) == name)?;
            let Node::Expr(Expr::Field { receiver, field }) = &body.site(*value).node else {
                return None;
            };
            let Node::Expr(Expr::Local(local)) = &body.site(*receiver).node else {
                return None;
            };
            if body.local(*local).kind != LocalKind::Var {
                return None;
            }
            Some((*local, self.types.field_name(field).to_string()))
        };
        let (Some((from, scope_field)), Some((also, role_field))) =
            (read_from(scope), read_from(&held.role))
        else {
            return false;
        };
        if from != also {
            return false;
        }
        let declared = body.sites.iter().find_map(|site| match &site.node {
            Node::Stmt(Stmt::Var {
                local: Some(at),
                value: Some(value),
            }) if *at == from => Some(*value),
            _ => None,
        });
        let Some(mut record) = declared else {
            return false;
        };
        // A `var mut` given another record later holds what that gave.
        if body.sites.iter().any(|site| {
            matches!(&site.node, Node::Stmt(Stmt::Assign { local: Some(at), .. }) if *at == from)
        }) {
            return false;
        }
        if let Node::Expr(Expr::Attempt {
            inner: Some(inner), ..
        }) = &body.site(record).node
        {
            record = *inner;
        }
        let Node::Expr(Expr::Call {
            callee:
                jadpo_graph::body::Callee::Entity {
                    entity: invited,
                    operation,
                },
            ..
        }) = &body.site(record).node
        else {
            return false;
        };
        if operation != jadpo_check::policy::invitations::REDEEM {
            return false;
        }
        self.access
            .invitation(self.types.name(invited))
            .is_some_and(|invitation| {
                invitation.scope == scope_field
                    && invitation.role == role_field
                    && held.scope_entity.as_deref() == Some(invitation.scope_entity.as_str())
                    && held.roles == invitation.roles
            })
    }

    fn constraint(&self, rule: &Key) -> Option<String> {
        let name = self.types.name(rule).to_string();
        let (holder, part) = name.split_once('.')?;
        let entity = self.model.entity(holder)?;
        match rule.kind()? {
            // A total's bound, which the database refuses a write to a
            // record it counts by (chunk Q17); any other field's is its
            // unique rule.
            Kind::Field if field(entity, part)?.total.is_some() => {
                let column = field(entity, part)?.columns().first()?.0.clone();
                Some(jadpo_graph::migration::total_check_name(
                    &entity.table,
                    &column,
                ))
            }
            // The identity a create gives (chunk F2): the primary key.
            Kind::Field if part == "id" => Some(object_name(&[&entity.table], "pkey")),
            Kind::Field => {
                let field = field(entity, part)?;
                Some(object_name(&[&entity.table, &field.column], "key"))
            }
            Kind::UniqueRule => Some(unique_constraint(entity, part)),
            Kind::Reference => Some(foreign_key(entity, field(entity, part)?)),
            // A rule across the entity's fields (chunk Q14): its check's
            // name, which also maps the database's own refusal.
            Kind::Rule => Some(jadpo_check::data::entity_rules::rule_check_name(
                &entity.table,
                part,
            )),
            _ => None,
        }
    }

    /// The record a written row becomes: every column of the entity.
    pub(crate) fn returned(&mut self, entity: &EntityModel) -> Option<Returned> {
        let mut columns = Vec::new();
        let mut held = Vec::new();
        let mut fields = Vec::new();
        for field in &entity.fields {
            let at = columns.len() as u32;
            let column = self.column(entity, field)?;
            // A compound type comes back in its several columns (area 19).
            let parts = field.columns().len().max(1);
            // Every stored field is read back, held to its rules (chunk
            // 5.9d); a JSON-held one by its codec.
            held.push(
                (!matches!(
                    column,
                    jadpo_std::read::Column::Json(_) | jadpo_std::read::Column::Sealed { .. }
                ))
                .then(|| self.held_field(entity, field)),
            );
            columns.push(column);
            for _ in 1..parts {
                columns.push(jadpo_std::read::Column::Part);
                held.push(None);
            }
            fields.push((field.name.clone(), Field::Column(at)));
        }
        // A sealed value is opened for its own record (chunk P9).
        let id = fields
            .iter()
            .find_map(|(name, field)| match (name.as_str(), field) {
                ("id", Field::Column(at)) => Some(*at),
                _ => None,
            });
        for column in &mut columns {
            if let jadpo_std::read::Column::Sealed { id: at, .. } = column {
                *at = id?;
            }
        }
        Some(Returned {
            columns,
            rules: self.read_checks(&held),
            held,
            record: Record {
                ty: entity.name.clone(),
                fields,
            },
        })
    }
}

/// A patched field's value once written, as the `WHERE` of its update
/// reads it: the value when the request supplies it, the column otherwise.
/// A record's version one more than it was, as a change's statement sets
/// it (area 6, "A change made from an old copy"; chunk Q16).
pub(crate) fn version_bumped(version: &jadpo_check::data::FieldModel) -> String {
    format!("{} + 1", text::column(&version.column))
}

fn supplied_value(table: &str, column: &str, supplied: &str, value: &str) -> String {
    jadpo_sql::policy::supplied_value(table, column, supplied, value)
}

/// `condition` and each of `fields`: [`jadpo_sql::policy::ANYONE`] when
/// both let anyone in.
fn all_of(condition: String, fields: Vec<String>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if condition != jadpo_sql::policy::ANYONE {
        parts.push(condition);
    }
    parts.extend(fields);
    jadpo_sql::policy::all_of(&parts)
}

/// Every column of an entity, as `RETURNING` lists them: a compound
/// type's several (area 19).
fn returning(entity: &EntityModel) -> Vec<String> {
    entity
        .fields
        .iter()
        .flat_map(|field| field.columns().into_iter().map(|(column, _)| column))
        .collect()
}

/// The columns `field` is written to with the value from `source`, each
/// with its value as SQL: one, or each of a compound type's (`Money`'s
/// minor units and currency code, area 19). A sealed field's `sealed` is
/// how its bytes read and where its record's `id` comes from.
/// Each table's retired columns, by store and table, from the latest
/// migration, leaving out a generated column, which nothing can set, and
/// the column erasure itself notes the time in.
fn retired_columns(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
) -> std::collections::BTreeMap<(String, String), Vec<String>> {
    let schema = jadpo_check::data::migrations::migrations(db, project).latest_schema();
    let mut out = std::collections::BTreeMap::new();
    for (store, tables) in &schema.stores {
        for (name, table) in &tables.tables {
            let columns: Vec<String> = table
                .columns
                .iter()
                .filter(|(column, held)| {
                    held.retired && held.generated.is_none() && *column != jadpo_std::ERASED_AT
                })
                .map(|(column, _)| column.clone())
                .collect();
            if !columns.is_empty() {
                out.insert((store.clone(), name.clone()), columns);
            }
        }
    }
    out
}

/// The stores whose latest migration holds the feature flags' two tables:
/// what an erasure reaches, as long as they are there, whether or not a flag
/// is still declared (area 16, "Removing").
pub(crate) fn stores_holding_flags(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
) -> Vec<String> {
    jadpo_check::data::migrations::migrations(db, project)
        .latest_schema()
        .stores
        .iter()
        .filter(|(_, store)| store.tables.contains_key(jadpo_std::system::FLAGS.table))
        .map(|(name, _)| name.clone())
        .collect()
}

/// The records of one entity that own OAuth grants in one store (area 11,
/// "OAuth grants"; chunk K12): the connections whose grants they own, and
/// those whose provider takes a revocation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GrantOwner {
    pub entity: String,
    pub store: String,
    pub connections: Vec<String>,
    pub revocable: Vec<String>,
}

/// Each entity that owns OAuth grants, in a store whose latest migration
/// holds `jadpo_grants`, so an erasure's statement runs against the tables
/// it names (chunk K12).
pub(crate) fn granting_entities(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
) -> Vec<GrantOwner> {
    let migrated = jadpo_check::data::migrations::migrations(db, project).latest_schema();
    let mut found: Vec<GrantOwner> = Vec::new();
    for connection in &jadpo_check::grants::grants(db, project).connections {
        let held = migrated.stores.get(&connection.store).is_some_and(|store| {
            store
                .tables
                .contains_key(jadpo_std::system::GRANT_REVOCATIONS.table)
        });
        if !held {
            continue;
        }
        let at = match found
            .iter()
            .position(|owner| owner.entity == connection.owner && owner.store == connection.store)
        {
            Some(at) => at,
            None => {
                found.push(GrantOwner {
                    entity: connection.owner.clone(),
                    store: connection.store.clone(),
                    ..GrantOwner::default()
                });
                found.len() - 1
            }
        };
        found[at].connections.push(connection.name.clone());
        if connection.revoke.is_some() {
            found[at].revocable.push(connection.name.clone());
        }
    }
    found
}

/// A person's erasure from the feature flags in each of `stores`, on its
/// own: `table`, the person's, names nothing here (area 16, "The log").
/// The store holding the Matter command log, when the app has a Matter
/// connection (chunk MT5).
pub(crate) fn store_holding_commands(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
) -> Option<String> {
    jadpo_check::data::migrations::migrations(db, project)
        .latest_schema()
        .stores
        .iter()
        .find(|(_, store)| {
            store
                .tables
                .contains_key(jadpo_std::system::MATTER_LOG.table)
        })
        .map(|(name, _)| name.clone())
}

/// A person's share of an erasure in the store holding the Matter command
/// log: their id written `<erased>` in the entries they made, and nothing
/// else, as a store with none of their records needs, and as a replay does.
fn commands_erasure(store: &str, table: &str) -> jadpo_std::erasure::StoreErasure {
    let mut writing = Writing::default();
    let id = writing.param(WriteSource::Input(0), SqlType::Uuid);
    let sql = text::erase(text::Erase {
        root: text::EraseRoot::Given(&id),
        tables: &[table],
        follows: &[],
        keeps: &[],
        signed_in: &[],
        audited: &[],
        own: &[],
        people: &[],
        keys: &[],
        flags: None,
        commanded: true,
        grants: &[],
    });
    jadpo_std::erasure::StoreErasure {
        store: store.to_string(),
        sql,
        params: writing.params.clone(),
        present: text::commands_naming(),
        people: Vec::new(),
    }
}

fn flags_erasures(stores: &[String], table: &str) -> Vec<jadpo_std::erasure::StoreErasure> {
    stores
        .iter()
        .map(|store| {
            let mut writing = Writing::default();
            let id = writing.param(WriteSource::Input(0), SqlType::Uuid);
            let now = writing.param(WriteSource::Now, SqlType::Timestamp);
            let sql = text::erase(text::Erase {
                root: text::EraseRoot::Given(&id),
                tables: &[table],
                follows: &[],
                keeps: &[],
                signed_in: &[],
                audited: &[],
                own: &[],
                people: &[],
                keys: &[],
                flags: Some(&now),
                commanded: false,
                grants: &[],
            });
            jadpo_std::erasure::StoreErasure {
                store: store.clone(),
                sql,
                params: writing.params.clone(),
                present: text::flags_naming(),
                people: Vec::new(),
            }
        })
        .collect()
}

fn field_columns(
    writing: &mut Writing,
    entity: &EntityModel,
    field: &jadpo_check::data::FieldModel,
    source: &WriteSource,
    json: Option<u32>,
    sealed: Option<(jadpo_std::read::SealedForm, WriteSource)>,
) -> Option<Vec<(String, String)>> {
    let ty = column_type(field)?.param();
    if let Some((form, id)) = sealed {
        let source = WriteSource::Sealed {
            of: Box::new(source.clone()),
            form,
            bound: crate::queries::sealed_bound(entity, field),
            id: Box::new(id),
        };
        return Some(vec![(field.column.clone(), writing.param(source, ty))]);
    }
    // A `File` it sets is held to the field's settings before the
    // statement runs (area 16, "What a write checks"; chunk B1).
    if let Some(file) = &field.file {
        writing.files.push(FileCheck {
            field: format!("{}.{}", entity.name, field.name),
            source: source.clone(),
            store: file.store.clone(),
            max_size: file.max_size,
            types: file.types.clone(),
        });
    }
    // A JSON-held standard value, written as its contract's JSON by the
    // route codec (chunk 5.5w2b).
    if let Some(codec) = json {
        let source = WriteSource::Json {
            of: Box::new(source.clone()),
            codec,
        };
        return Some(vec![(field.column.clone(), writing.param(source, ty))]);
    }
    // A variant, by the name it was born with where any differs from its
    // own (area 5, "What a rename keeps").
    if field.born_variants.is_some() {
        let source = WriteSource::Variant {
            of: Box::new(source.clone()),
            stored: crate::queries::stored_names(field),
        };
        return Some(vec![(field.column.clone(), writing.param(source, ty))]);
    }
    if field.compound.is_none() {
        return Some(vec![(
            field.column.clone(),
            writing.param(source.clone(), ty),
        )]);
    }
    field
        .columns()
        .into_iter()
        .enumerate()
        .map(|(index, (column, sql_type))| {
            let part = WriteSource::Part {
                of: Box::new(source.clone()),
                index: u32::try_from(index).ok()?,
            };
            let ty = SqlType::of_column(&sql_type)?.param();
            Some((column, writing.param(part, ty)))
        })
        .collect()
}

/// The standard type an amount of money is.
const MONEY: &str = "Money";

/// Whether the value at `site` reads a stored field.
fn stored_in(body: &Body, site: SiteId) -> bool {
    match &body.site(site).node {
        Node::Expr(Expr::Stored { .. }) => true,
        Node::Expr(Expr::Binary { lhs, rhs, .. }) => stored_in(body, *lhs) || stored_in(body, *rhs),
        Node::Expr(Expr::Unary { operand, .. }) => stored_in(body, *operand),
        Node::Expr(Expr::Call { args, .. }) => {
            args.iter().flatten().any(|arg| stored_in(body, *arg))
        }
        _ => false,
    }
}

/// Every write of a project's bodies, planned: the plans, in the order the
/// callables are numbered, and where each callable's write sites are.
pub(crate) fn plans(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    bodies: &[(Key, &Body)],
    json: &std::cell::RefCell<Vec<TypeRef>>,
) -> (Vec<WriteSitePlan>, HashMap<(Key, u32), u32>) {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: crate::purge::sign_in_state(db, project),
        retired: retired_columns(db, project),
        flag_stores: stores_holding_flags(db, project),
        command_store: store_holding_commands(db, project),
        granting_entities: granting_entities(db, project),
        apart: crate::caches::apart_columns(db, project),
        provider_keys: jadpo_check::provider_erasure::provider_keys(db, project),
    };
    let mut out = Vec::new();
    let mut at = HashMap::new();
    for (key, body) in bodies {
        planner.action = (key.kind() == Some(Kind::Action)).then(|| key.name().to_string());
        for (site, _, _) in body.writes() {
            if let Some(plan) = planner.write(body, site) {
                at.insert((key.clone(), site.0), out.len() as u32);
                out.push(plan);
            }
        }
    }
    (out, at)
}

/// What the test generated for each person entity makes and erases (area
/// 13, "Tests generated for each route"; area 15, "Export"; chunk W2b): the
/// person's record, one record of each kind that belongs to them and the
/// records those can't be without, each made as a data builder makes one
/// (area 13, "Data builders"), then the person's erasure. Each create and
/// the erasure are planned as a site of a body of their own would be, so
/// they run what `make` and `erase` run; both run with no caller, as a
/// builder's create runs in a test. A person no builder can make, or
/// whose erasure isn't built, has none; a kind of theirs no builder can
/// make is left out.
pub(crate) fn erasure_tests(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &std::cell::RefCell<Vec<TypeRef>>,
) -> Vec<jadpo_std::testing::ErasureTest> {
    let persons = jadpo_check::persons::persons(db, project);
    if persons.people.is_empty() {
        return Vec::new();
    }
    let model = jadpo_check::data::data_model(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: crate::purge::sign_in_state(db, project),
        retired: retired_columns(db, project),
        flag_stores: stores_holding_flags(db, project),
        command_store: store_holding_commands(db, project),
        granting_entities: granting_entities(db, project),
        apart: crate::caches::apart_columns(db, project),
        provider_keys: jadpo_check::provider_erasure::provider_keys(db, project),
    };
    persons
        .people
        .iter()
        .filter_map(|(name, person)| planner.erasure_test(name, person))
        .collect()
}

impl Planner<'_> {
    /// The test generated for person entity `name`, whose records are
    /// `person`'s.
    fn erasure_test(
        &mut self,
        name: &str,
        person: &jadpo_check::persons::Person,
    ) -> Option<jadpo_std::testing::ErasureTest> {
        use jadpo_std::testing::{ErasureTest, Role};
        let model: &DataModel = self.model;
        let person_model = model.entity(name)?;
        let mut makes = Vec::new();
        let fills = jadpo_check::types::builder_fills(self.lookup, name, &[])?;
        let own = self.making(name, Role::Person, (&[], fills), None, &mut makes)?;
        for kind in &person.records {
            // Every reference it has to the person names them, so the
            // record belongs to them through each.
            let through: Vec<String> = person
                .through
                .iter()
                .filter(|(entity, _)| entity == kind)
                .map(|(_, field)| field.clone())
                .collect();
            let Some(fills) = jadpo_check::types::builder_fills(self.lookup, kind, &through) else {
                continue;
            };
            let role = if model.entity(kind).is_some_and(|entity| entity.person) {
                Role::OtherPerson
            } else {
                Role::Theirs
            };
            let mut tried = makes.clone();
            if self
                .making(kind, role, (&through, fills), Some((name, own)), &mut tried)
                .is_some()
            {
                makes = tried;
            }
        }
        // The erasure's one input is the person's `id`.
        let erase = self.erase(person_model, SiteId(1))?;
        Some(ErasureTest {
            person: name.to_string(),
            makes,
            erase: unpoliced(erase.plan),
        })
    }

    /// Plans the create of one record of `entity`, after each record it
    /// can't be without, adding them to `makes`: its place there. `given`
    /// are its references to the person, `person`'s record at its place,
    /// and `fills` what fills its other fields; a reference to the person
    /// among those it needs names theirs too.
    fn making(
        &mut self,
        entity: &str,
        role: jadpo_std::testing::Role,
        (given, fills): (&[String], Vec<(String, jadpo_check::types::Filled)>),
        person: Option<(&str, u32)>,
        makes: &mut Vec<jadpo_std::testing::Making>,
    ) -> Option<u32> {
        use jadpo_check::types::Filled;
        use jadpo_std::testing::{Fill, Making, Role};
        let mut sites = vec![placeholder(Expr::Unchecked)];
        let mut set: Vec<(Key, SiteId)> = Vec::new();
        let mut filling: Vec<Fill> = Vec::new();
        let value = |sites: &mut Vec<jadpo_graph::body::Site>, ty: TypeRef| {
            let mut site = placeholder(Expr::Made { distinct: false });
            site.ty = ty;
            sites.push(site);
            SiteId(sites.len() as u32 - 1)
        };
        for field in given {
            let key =
                jadpo_check::graph::field_key(self.lookup, entity, std::slice::from_ref(field));
            let (_, at) = person?;
            set.push((key.clone(), value(&mut sites, TypeRef::Field(key))));
            filling.push(Fill::Record(at));
        }
        for (field, filled) in fills {
            let key =
                jadpo_check::graph::field_key(self.lookup, entity, std::slice::from_ref(&field));
            let fill = match filled {
                Filled::Absent(_) => Fill::Absent,
                Filled::Made { ty, distinct } => {
                    let ty = jadpo_check::graph::type_ref(self.lookup, &ty);
                    let mut json = self.json.borrow_mut();
                    let number = match json.iter().position(|known| *known == ty) {
                        Some(at) => at,
                        None => {
                            json.push(ty);
                            json.len() - 1
                        }
                    };
                    Fill::Made {
                        json: number as u32,
                        distinct,
                        validator: None,
                    }
                }
                Filled::Reference(nested) => match person {
                    Some((name, at)) if nested.entity == name => Fill::Record(at),
                    _ => {
                        let at = self.making(
                            &nested.entity,
                            Role::Needed,
                            (&[], nested.filled),
                            person,
                            makes,
                        )?;
                        Fill::Record(at)
                    }
                },
            };
            set.push((key.clone(), value(&mut sites, TypeRef::Field(key))));
            filling.push(fill);
        }
        sites[0] = placeholder(Expr::Write {
            entity: self.types.named(entity)?,
            op: WriteOp::Create,
            transition: None,
            target: None,
            erase: false,
            by_id: false,
            set,
            patch: None,
            when_supplied: Vec::new(),
            expected_version: None,
            conflicts: Vec::new(),
            missing: Vec::new(),
            not_found: None,
            fallible: Fallible::Never,
            attaches: false,
        });
        let body = Body {
            sites,
            ..Body::default()
        };
        let planned = self.write(&body, SiteId(0))?;
        // Each input in the create's order, the value its site stands for,
        // kept as its field keeps it.
        let inputs = planned
            .inputs
            .iter()
            .map(|(site, validator)| {
                let fill = filling.get((site.0 as usize).checked_sub(1)?)?.clone();
                Some(match fill {
                    Fill::Made { json, distinct, .. } => Fill::Made {
                        json,
                        distinct,
                        validator: validator.map(|id| id.0),
                    },
                    other => other,
                })
            })
            .collect::<Option<Vec<Fill>>>()?;
        makes.push(Making {
            entity: entity.to_string(),
            role,
            create: unpoliced(planned.plan),
            inputs,
        });
        Some(makes.len() as u32 - 1)
    }
}

/// A site of a body planned on its own, at no place, holding `expr`.
fn placeholder(expr: Expr) -> jadpo_graph::body::Site {
    jadpo_graph::body::Site {
        start: 0,
        end: 0,
        line: 0,
        ty: TypeRef::None,
        node: Node::Expr(expr),
        pauses: false,
    }
}

/// `plan` as it runs with no caller: its statement without policy.
fn unpoliced(mut plan: WritePlan) -> WritePlan {
    if let Some(sql) = plan.unpoliced.take() {
        plan.sql = sql;
    }
    plan.policy = None;
    if let Some(guard) = &mut plan.guard
        && let Some(sql) = guard.unpoliced.take()
    {
        guard.sql = sql;
    }
    plan
}
