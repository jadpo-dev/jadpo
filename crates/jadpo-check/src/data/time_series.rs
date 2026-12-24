//! `time_series: { time: partition: }` on an entity (area 5, "Time-series
//! entities on TimescaleDB"; chunk TS1): its records are kept in a
//! TimescaleDB hypertable, partitioned by `time:`, each partition holding
//! `partition:` of time. Read once per entity by [`read`], once its fields
//! and sections are, into the [`TimeSeriesModel`] the schema reads: the
//! table's primary key becomes `id` and the time field's column, and the
//! migration that adds it makes the hypertable.
//!
//! What a hypertable can't keep is refused where it is written, each as
//! `data.time_series_invalid`: here, what the entity itself says (its
//! store, a supplied `id`, a unique rule without the time field, a `File`
//! field, `audit:`, a time field an update would set); in
//! [`time_series_problems`], what other entities say of it (a reference
//! to it, a `total:` counting its records) and its being the principal's
//! user or service entity; and an update setting the time field, in the
//! write checks ([`super::WriteRules::time`]).

use jadpo_db::{Db, File, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::Generated;
use jadpo_syntax::ast::{self, AstNode, Expr, MemberItem};

use super::{ConnectionKind, Connections, EntityModel, entity_read};
use crate::lookups::Name;
use crate::tree::{self, node_span};
use crate::types::TypeView;

/// One entity's `time_series:`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TimeSeriesModel {
    /// The field its records are kept by, by name: a required `Instant`
    /// or `CalendarDate`.
    pub time: String,
    /// How much time one partition holds, in milliseconds.
    pub partition_ms: i64,
}

/// The partition when `partition:` is left out: TimescaleDB's own default.
pub const DEFAULT_PARTITION_MS: i64 = 7 * DAY;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// The least and most one partition may hold.
const LEAST_MS: i64 = HOUR;
const MOST_MS: i64 = 365 * DAY;

impl TimeSeriesModel {
    /// The partition as PostgreSQL writes an interval: `1 day`, `6 hours`.
    pub fn interval(&self) -> String {
        interval(self.partition_ms)
    }
}

/// `ms` as an interval in the largest unit that divides it exactly.
pub fn interval(ms: i64) -> String {
    let units = [
        (DAY, "day"),
        (HOUR, "hour"),
        (60_000, "minute"),
        (1_000, "second"),
    ];
    for (size, word) in units {
        if ms % size == 0 {
            let n = ms / size;
            return format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        }
    }
    format!("{} milliseconds", ms)
}

const TAKES: &str = "`time_series:` keeps the entity's records in a TimescaleDB hypertable: `time:` names the field they are kept by, a required `Instant` or `CalendarDate`, and `partition:` how much time one partition holds, from `1h` to `365d`, 7 days when left out.";

fn invalid(title: String, at: Span, label: &str, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::DATA_TIME_SERIES_INVALID, title)
        .at(at, label.to_string())
        .reason(reason)
        .next(next)
}

/// Reads `time_series: { ... }` on `entity`, whose fields and sections are
/// read already, reporting what the entity holds that a hypertable can't
/// keep. `None` when `time:` or `partition:` doesn't read; the model is
/// kept even when the entity is refused, so what refers to it is still
/// refused too.
#[allow(clippy::too_many_arguments)]
pub(super) fn read(
    lookup: &dyn TypeView,
    connections: &Connections,
    path: &str,
    entity: &EntityModel,
    field_spans: &[Span],
    unique: Option<&ast::Member>,
    sections: (&Span, Option<&Span>),
    member: &ast::Member,
    out: &mut Vec<Diagnostic>,
) -> Option<TimeSeriesModel> {
    let (key_span, audit_span) = sections;
    let name = &entity.name;
    let Some(block) = member.block() else {
        let at = member
            .value()
            .map_or_else(|| key_span.clone(), |value| node_span(path, value.syntax()));
        out.push(
            Diagnostic::new(
                &rule::TYPE_SETTING_VALUE,
                "`time_series:` takes `{ time: partition: }`",
            )
            .at(at, "not a time-series block")
            .reason(TAKES)
            .next("Write `time_series: { time: <field> partition: 1d }`"),
        );
        return None;
    };
    let mut time = None;
    let mut partition = None;
    let mut seen: Vec<(String, Span)> = Vec::new();
    for item in block.member_items() {
        let (word, node) = match &item {
            MemberItem::Member(found) => match found.member_key() {
                Some(key) => (tree::written(key.syntax()), key.syntax().clone()),
                None => continue,
            },
            MemberItem::Elision(_) => continue,
            other => (tree::written(other.syntax()), other.syntax().clone()),
        };
        let span = node_span(path, &node);
        if let Some((_, first)) = seen.iter().find(|(written, _)| *written == word) {
            out.push(
                Diagnostic::new(
                    &rule::TYPE_CONSTRAINT_REPEATED,
                    format!("`{word}` is given twice"),
                )
                .at(span, "given again")
                .also(first.clone(), "first given here")
                .reason("Each part of `time_series:` is given once, so there is never a question of which counts.")
                .next(format!("Remove one `{word}:`")),
            );
            continue;
        }
        seen.push((word.clone(), span.clone()));
        match (&item, word.as_str()) {
            (MemberItem::Member(found), "time") => time = Some((found.clone(), span)),
            (MemberItem::Member(found), "partition") => partition = Some(found.clone()),
            _ => {
                let near = nearest(&word, ["time", "partition"]);
                let problem = Diagnostic::new(
                    &rule::TYPE_UNKNOWN_SETTING,
                    format!("`{word}` isn't part of `time_series:`"),
                )
                .at(span.clone(), "not a part of `time_series:`")
                .reason(match near {
                    Some(near) => format!("{TAKES} Did you mean `{near}`?"),
                    None => TAKES.to_string(),
                });
                out.push(match near {
                    Some(near) => problem.next(format!("Use `{near}`")).edit(span, near),
                    None => problem.next(format!("Remove `{word}` from `time_series:`")),
                });
            }
        }
    }
    let time = match time {
        Some((found, _)) => time_field(lookup, path, entity, field_spans, &found, out),
        None => {
            out.push(invalid(
                format!("`{name}`'s `time_series:` has no `time:`"),
                key_span.clone(),
                "no `time:`",
                TAKES.to_string(),
                "Add `time: <field>`, naming the `Instant` field the records are kept by"
                    .to_string(),
            ));
            None
        }
    };
    let partition_ms = match partition {
        Some(found) => partition_of(path, name, &found, out),
        None => Some(DEFAULT_PARTITION_MS),
    };
    let model = TimeSeriesModel {
        time: time?,
        partition_ms: partition_ms?,
    };
    refusals(
        connections,
        entity,
        field_spans,
        unique,
        (key_span, audit_span),
        &model,
        path,
        out,
    );
    Some(model)
}

/// `time:`: one of the record's required `Instant` or `CalendarDate`
/// fields, by name, that no update sets.
fn time_field(
    lookup: &dyn TypeView,
    path: &str,
    entity: &EntityModel,
    field_spans: &[Span],
    member: &ast::Member,
    out: &mut Vec<Diagnostic>,
) -> Option<String> {
    let name = &entity.name;
    let value = member.value()?;
    let span = node_span(path, value.syntax());
    let Expr::NameRef(found) = value else {
        out.push(invalid(
            format!("`time: {}` isn't a field", tree::written(value.syntax())),
            span,
            "not a field",
            TAKES.to_string(),
            "Name the `Instant` field the records are kept by, bare".to_string(),
        ));
        return None;
    };
    let field_name = tree::name_ref_text(&found)?;
    let Some(at) = entity.fields.iter().position(|f| f.name == field_name) else {
        let names: Vec<&str> = entity.fields.iter().map(|f| f.name.as_str()).collect();
        let near = nearest(&field_name, names.iter().copied());
        let problem = invalid(
            format!("`{name}` has no field `{field_name}`"),
            span.clone(),
            "not declared",
            format!(
                "{TAKES}{}",
                near.map(|n| format!(" Did you mean `{n}`?"))
                    .unwrap_or_default()
            ),
            "Name one of the record's `Instant` fields".to_string(),
        );
        out.push(match near {
            Some(near) => problem.edit(span, near),
            None => problem,
        });
        return None;
    };
    let field = &entity.fields[at];
    let builtin = lookup.representation(&field.ty);
    let timed = matches!(
        builtin,
        Some(jadpo_std::Builtin::Instant | jadpo_std::Builtin::CalendarDate)
    ) && field.sql_type.is_some()
        && field.sealed.is_none();
    if !timed {
        out.push(invalid(
            format!("`{name}.{field_name}` isn't a time to keep records by"),
            span,
            "not an `Instant` or a `CalendarDate`",
            format!(
                "`time:` names the field each record's partition is chosen by, so it holds an `Instant` or a `CalendarDate`, stored in its own column{}.",
                if field.sealed.is_some() { " and never encrypted" } else { "" }
            ),
            "Name an `Instant` or `CalendarDate` field of the record".to_string(),
        ));
        return None;
    }
    if field.nullable {
        out.push(
            invalid(
                format!("`{name}.{field_name}` can be `none`"),
                field_spans.get(at).cloned().unwrap_or_else(|| span.clone()),
                "can be `none`",
                "Every record's time decides which partition holds it, so the field `time:` names is required.".to_string(),
                format!("Make `{field_name}` required, removing its `?`"),
            )
            .also(span.clone(), "kept by it here"),
        );
        return None;
    }
    // A time set on every change would move the record to another
    // partition, which is an update TimescaleDB makes as a delete and an
    // insert.
    if field.generated == Some(Generated::OnChange) {
        out.push(
            invalid(
                format!("`{name}.{field_name}` changes with every update"),
                field_spans.get(at).cloned().unwrap_or_else(|| span.clone()),
                "`Generated.on_change`",
                "A record's time decides its partition, so no update sets the field `time:` names; one generated on every change would be set by each.".to_string(),
                format!("Write `generated: Generated.on_create` on `{field_name}`, or name a field that keeps the time the record was taken"),
            )
            .also(span.clone(), "kept by it here"),
        );
        return None;
    }
    Some(field_name)
}

/// `partition:`: a duration written out, from an hour to 365 days.
fn partition_of(
    path: &str,
    name: &str,
    member: &ast::Member,
    out: &mut Vec<Diagnostic>,
) -> Option<i64> {
    let value = member.value()?;
    let span = node_span(path, value.syntax());
    let millis = match crate::types::Const::from_expr(&value) {
        crate::types::Const::Duration(_) => jadpo_std::Dur::parse(&tree::written(value.syntax()))
            .and_then(|dur| i64::try_from(dur.millis).ok()),
        _ => None,
    };
    match millis {
        Some(ms) if (LEAST_MS..=MOST_MS).contains(&ms) => Some(ms),
        _ => {
            out.push(invalid(
                format!("`{name}`'s `partition:` must be a time from `1h` to `365d`"),
                span,
                "not a time from 1h to 365d",
                "`partition:` is how much time one partition of the hypertable holds, written out as a duration (`6h`, `1d`, `7d`): long enough that a read of a span reads few partitions, short enough that one partition's rows fit well within the server's memory.".to_string(),
                "Write how much time one partition holds, such as `partition: 1d`".to_string(),
            ));
            None
        }
    }
}

/// What `entity` itself holds that its hypertable can't keep.
#[allow(clippy::too_many_arguments)]
fn refusals(
    connections: &Connections,
    entity: &EntityModel,
    field_spans: &[Span],
    unique: Option<&ast::Member>,
    (key_span, audit_span): (&Span, Option<&Span>),
    model: &TimeSeriesModel,
    path: &str,
    out: &mut Vec<Diagnostic>,
) {
    let name = &entity.name;
    let time = &model.time;
    if let Some(store) = entity.store.as_deref() {
        let kind = connections.kind(store);
        if kind != Some(ConnectionKind::Postgres) {
            let what = match kind {
                Some(ConnectionKind::D1) => "a D1 database",
                Some(ConnectionKind::Redis) => "a Redis connection",
                _ => "not a PostgreSQL database",
            };
            out.push(invalid(
                format!("`{name}` is a time-series entity in `{store}`, which is {what}"),
                key_span.clone(),
                "needs PostgreSQL",
                "A time-series entity is kept in a TimescaleDB hypertable, which only PostgreSQL with the TimescaleDB extension keeps.".to_string(),
                format!("Keep `{name}` in a PostgreSQL store, or remove `time_series:`"),
            ));
        }
    }
    let field_at = |field: &str| {
        entity
            .fields
            .iter()
            .position(|f| f.name == field)
            .and_then(|at| field_spans.get(at).cloned())
            .unwrap_or_else(|| key_span.clone())
    };
    if entity.fields.iter().any(|f| f.name == "id" && f.supplied) {
        out.push(
            invalid(
                format!("`{name}` is a time-series entity whose `id` callers supply"),
                field_at("id"),
                "`supplied: true`",
                format!(
                    "A hypertable's primary key holds its time field, so the database keeps only the pair of `id` and `{time}` unique; an `id` Jadpo makes is unique all the same, and one a caller supplies may not be."
                ),
                "Remove `supplied: true` from `id`".to_string(),
            )
            .also(key_span.clone(), "a time series"),
        );
    }
    for field in &entity.fields {
        if field.unique && field.name != "id" && &field.name != time {
            out.push(
                invalid(
                    format!("`{name}.{}` is unique without `{time}`", field.name),
                    field_at(&field.name),
                    "`unique: true`",
                    format!(
                        "TimescaleDB keeps a unique rule on a hypertable only when it holds the time field, so each partition can check its own records: a rule over `{}` alone would have to search every partition.",
                        field.name
                    ),
                    format!(
                        "Remove `unique: true`, and write the rule in `unique:` with `{time}`: `[{}, {time}]`",
                        field.name
                    ),
                )
                .also(key_span.clone(), "a time series"),
            );
        }
        if field.file.is_some() {
            out.push(
                invalid(
                    format!("`{name}.{}` is a `File` on a time-series entity", field.name),
                    field_at(&field.name),
                    "a `File`",
                    "TimescaleDB drops old records a partition at a time, without the writes that let go of each record's stored files, so a file would outlive its record.".to_string(),
                    format!("Keep the file on an ordinary entity that refers to the record's `{time}`, or remove `time_series:`"),
                )
                .also(key_span.clone(), "a time series"),
            );
        }
    }
    for rule in &entity.unique {
        if rule.fields.iter().any(|field| field == time) {
            continue;
        }
        let at = unique
            .and_then(|member| {
                tree::members(member.block())
                    .into_iter()
                    .find(|(key, _)| tree::name_text(key).as_deref() == Some(rule.name.as_str()))
                    .map(|(key, _)| node_span(path, key.syntax()))
            })
            .unwrap_or_else(|| key_span.clone());
        out.push(
            invalid(
                format!("`{name}`'s unique rule `{}` doesn't hold `{time}`", rule.name),
                at,
                "without the time field",
                format!(
                    "TimescaleDB keeps a unique rule on a hypertable only when it holds the time field, so each partition can check its own records: a rule over {} alone would have to search every partition.",
                    rule.fields
                        .iter()
                        .map(|f| format!("`{f}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                format!("Add `{time}` to `{}`", rule.name),
            )
            .also(key_span.clone(), "a time series"),
        );
    }
    if entity.audit.is_some() {
        out.push(
            invalid(
                format!("`{name}` is a time-series entity with an `audit:`"),
                audit_span.cloned().unwrap_or_else(|| key_span.clone()),
                "an audit trail",
                "TimescaleDB drops old records a partition at a time, without the writes an audit trail keeps, so its history would say a record still exists that is gone.".to_string(),
                "Remove `audit:`, or remove `time_series:`".to_string(),
            )
            .also(key_span.clone(), "a time series"),
        );
    }
    if let Some(lifecycle) = &entity.lifecycle
        && lifecycle.owned.iter().any(|field| field == time)
    {
        out.push(invalid(
            format!("`{name}`'s lifecycle sets `{time}`, the field it is kept by"),
            field_at(time),
            "set by a transition",
            "A record's time decides its partition, so nothing changes the field `time:` names once the record is created.".to_string(),
            format!("Name another field in `time:`, or leave `{time}` out of the lifecycle's transitions"),
        ));
    }
}

/// A time-series entity's `retention:` (area 15, "On a time-series
/// entity"; chunk TS2): its records go a partition at a time, so `since:`
/// is the time field; another would need them deleted one by one, which
/// is `data.retention_since` at `at`, where `since:` is written. A record
/// kept by its date counts from no `Instant`, so it keeps no retention.
pub(super) fn retention_since(
    lookup: &dyn TypeView,
    entity: &EntityModel,
    series: &TimeSeriesModel,
    retention: &super::retention::RetentionModel,
    at: Span,
    out: &mut Vec<Diagnostic>,
) {
    let time = &series.time;
    if &retention.since == time {
        return;
    }
    let name = &entity.name;
    let since = &retention.since;
    let by_date = entity
        .fields
        .iter()
        .find(|field| &field.name == time)
        .is_some_and(|field| {
            lookup.representation(&field_ty(entity, field))
                == Some(crate::types::Prim::CalendarDate)
        });
    let reason = format!(
        "`{name}`'s records go a partition at a time, each dropped once its whole span is longer ago than `after:`, so its retention counts from `{time}`, the field its partitions are kept by; counting from `{since}` would need its records deleted one by one."
    );
    let problem = Diagnostic::new(
        &rule::DATA_RETENTION_SINCE,
        format!("`{name}`'s retention counts from `{since}`, not `{time}`"),
    )
    .at(at.clone(), "not the time field")
    .reason(reason);
    out.push(if by_date {
        problem.next(format!(
            "Keep `{name}`'s records by an `Instant` field, or remove `retention:`"
        ))
    } else {
        problem
            .next(format!("Write `since: {time}`"))
            .edit(at, time)
    });
}

/// The type of `entity`'s `field`, as the lookups read it.
fn field_ty(entity: &EntityModel, field: &super::FieldModel) -> crate::types::Ty {
    crate::types::Ty::Field(entity.name.clone(), vec![field.name.clone()])
}

/// What the entities `file` declares say of a time-series entity that a
/// hypertable can't keep: a reference to one, a `total:` counting its
/// records, being the principal's user or service entity, and a
/// hypertable an earlier migration made that would stop being one or be
/// kept by another field.
#[salsa::tracked(returns(ref))]
pub fn time_series_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let path = file.path(db);
    refused(db, project)
        .iter()
        .filter(|(at, _)| at == path)
        .map(|(_, diagnostic)| diagnostic.clone())
        .collect()
}

/// Whether no entity refers to, totals or signs in as a time-series
/// entity, and no hypertable would be undone: until then the migrations
/// aren't compared, since `jadpo migrate new` would refuse them.
pub fn time_series_clean(db: &dyn Db, project: Project) -> bool {
    refused(db, project).is_empty()
}

/// [`time_series_problems`] for the whole project, each with the path of
/// the file it is in.
#[salsa::tracked(returns(ref))]
fn refused(db: &dyn Db, project: Project) -> Vec<(String, Diagnostic)> {
    let model = super::data_model(db, project);
    let series: Vec<&EntityModel> = model
        .entities
        .iter()
        .filter(|entity| entity.time_series.is_some())
        .collect();
    // The hypertables the latest migration made, by store and table.
    let latest = super::migrations::migrations(db, project).latest_schema();
    let made: Vec<(&str, &str, &str)> = latest
        .stores
        .iter()
        .flat_map(|(store, found)| {
            found.tables.iter().filter_map(move |(table, held)| {
                let hypertable = held.hypertable.as_ref().filter(|_| !held.retired)?;
                Some((store.as_str(), table.as_str(), hypertable.time.as_str()))
            })
        })
        .collect();
    if series.is_empty() && made.is_empty() {
        return Vec::new();
    }
    let is_series = |entity: &str| series.iter().any(|found| found.name == entity);
    let identity = crate::identity::identity(db, project);
    let totals = super::totals::totals(db, project);
    let mut found = Vec::new();
    for name in super::entity_names(db, project) {
        let Some(read) = entity_read(db, project, Name::new(db, name)) else {
            continue;
        };
        let entity = &read.model;
        let mut out = Vec::new();
        for (field, at) in entity.fields.iter().zip(&read.spans.fields) {
            if let Some(reference) = &field.reference
                && is_series(&reference.target)
            {
                out.push(invalid(
                    format!(
                        "`{}.{}` refers to `{}`, a time-series entity",
                        entity.name, field.name, reference.target
                    ),
                    at.clone(),
                    "a reference to a time series",
                    format!(
                        "TimescaleDB drops old `{}` records a partition at a time, which a reference to one couldn't follow, so nothing may refer to a time-series entity.",
                        reference.target
                    ),
                    format!(
                        "Keep what `{}` needs of the record on `{}` itself, or remove `time_series:` from `{}`",
                        field.name, entity.name, reference.target
                    ),
                ));
            }
            if field.total.is_some()
                && let Some(total) = totals
                    .iter()
                    .find(|total| total.entity == entity.name && total.field == field.name)
                && is_series(&total.counted)
            {
                out.push(invalid(
                    format!(
                        "`{}.{}` totals `{}`, a time-series entity",
                        entity.name, field.name, total.counted
                    ),
                    at.clone(),
                    "counts a time series",
                    format!(
                        "TimescaleDB drops old `{}` records a partition at a time, without the writes that keep a total, so `{}` would go on counting records that are gone.",
                        total.counted, field.name
                    ),
                    format!(
                        "Work the total out with an aggregate query over `{}`, which a `cache:` keeps if it is read often, and remove `total:`",
                        total.counted
                    ),
                ));
            }
        }
        // What TimescaleDB can't undo: a hypertable made back into a table,
        // or partitioned by another column.
        let was = made.iter().find(|(store, table, _)| {
            entity.store.as_deref() == Some(*store) && *table == entity.table
        });
        if let Some((_, _, column)) = was {
            match &entity.time_series {
                None => out.push(invalid(
                    format!("`{}` is no longer a time-series entity", entity.name),
                    read.spans.name.clone(),
                    "`time_series:` removed",
                    "Its table is a TimescaleDB hypertable, made by an earlier migration, and TimescaleDB can't turn a hypertable back into a table.".to_string(),
                    format!(
                        "Keep `time_series:` on `{}`; for a table that isn't one, declare a new entity and copy the records across in an action",
                        entity.name
                    ),
                )),
                Some(series) => {
                    let now = entity
                        .fields
                        .iter()
                        .find(|field| field.name == series.time)
                        .map(|field| field.column.as_str());
                    if now.is_some_and(|now| now != *column) {
                        out.push(invalid(
                            format!(
                                "`{}` would be kept by `{}` instead of `{column}`",
                                entity.name, series.time
                            ),
                            read.spans.time_series.clone().unwrap_or_else(|| read.spans.name.clone()),
                            "`time:` changed",
                            format!(
                                "Its table is a TimescaleDB hypertable partitioned by `{column}`, made by an earlier migration, and TimescaleDB can't partition a hypertable by another column."
                            ),
                            format!(
                                "Keep `time: {column}`; to keep the records by `{}`, declare a new entity and copy them across in an action",
                                series.time
                            ),
                        ));
                    }
                }
            }
        }
        if entity.time_series.is_some() {
            for kind in [
                jadpo_std::http::PrincipalKind::User,
                jadpo_std::http::PrincipalKind::Service,
            ] {
                if identity
                    .variant(kind)
                    .is_some_and(|variant| variant.entity == entity.name)
                {
                    let word = match kind {
                        jadpo_std::http::PrincipalKind::User => "user",
                        _ => "service",
                    };
                    out.push(invalid(
                        format!("`{}` is the principal's `{word}:` and a time-series entity", entity.name),
                        read.spans.name.clone(),
                        "signs in",
                        format!(
                            "Sign-in keeps its sessions, keys and memberships by reference to the `{word}:` entity's records, and TimescaleDB drops old records a partition at a time, which those references couldn't follow."
                        ),
                        format!("Remove `time_series:` from `{}`", entity.name),
                    ));
                }
            }
        }
        found.extend(
            out.into_iter()
                .map(|diagnostic| (entity.path.clone(), diagnostic)),
        );
    }
    found
}
