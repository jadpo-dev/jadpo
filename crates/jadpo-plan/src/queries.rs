//! The SQL each query and `get` runs on PostgreSQL (area 6;
//! docs/compiler-runtime.md §2.1, `jadpo-plan`), as [`jadpo_std::read`] plans both executors run.
//!
//! - A query is one `SELECT` of only the columns its result needs, plus its
//!   order's columns when it pages and the keys its includes match;
//!   conditions keep Jadpo's meaning where a field is `none` (it meets no
//!   comparison but `!=`), with `not` pushed down to the comparisons so
//!   SQL's three-valued logic never shows; `where_present:` and a page's
//!   cursor are `($n IS NULL OR ...)`, so the text never changes with the
//!   arguments.
//! - Order is the written fields with `id` added as the tie-break; text
//!   sorts by code point (`COLLATE "C"`), as Jadpo compares it. A page is
//!   keyset pagination: the rows after the cursor's values, one more than
//!   the page's size to know whether another page follows.
//! - Each include is one more statement however many records it is
//!   included in: a parent or a unique child by `= ANY($1)` of the keys,
//!   children through a `LATERAL` subquery that orders and limits each
//!   record's list. Never one statement per record.
//! - The conditions an entity's lifecycle (`visible:`, chunk 3.4) and
//!   policy (chunk 4.4) add join every statement's `WHERE` at one place,
//!   [`Planner::access`], which adds none yet.

use jadpo_check::data::queries::{
    self as model, Bound, Call, CallArg, Condition, Include, IncludeKind, OrderField, QueryModel,
    Source as From, Value, VectorSearch,
};
use jadpo_check::data::{DataModel, EntityModel, FieldModel};
use jadpo_check::lookups::Lookup;
use jadpo_check::types::{Def, Ty, TypeView};
use std::cell::RefCell;

use jadpo_graph::{Key, Kind, TypeRef};
use jadpo_sql::Bind;
use jadpo_sql::form::Held;
use jadpo_sql::statement::{self as text, After, Order};
use jadpo_std::Op;
use jadpo_std::read::{
    Cardinality, Check, Column, EVERY_MOST, EnvelopePart, Field, FieldRules, IncludeRead,
    IncludeShape, MissingPlan, MissingValue, Operand, PageRead, Param, ReadPlan, Recheck,
    RecheckOrder, Record, RowVersions, Select, SensitiveRead, Size, Source, SqlType,
};

use crate::constant::Constant;

mod aggregates;
mod related;
use crate::policy::Row;
use crate::types::Types;
use jadpo_check::policy::Effect;
use related::{Filter, both_filtered};

/// A query's plan: its read, with the failure when a query for exactly
/// one record finds none (`ReadPlan::missing`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryPlan {
    pub key: Key,
    pub name: String,
    pub read: ReadPlan,
    /// The parameter whose type is a `Principal`, when it has one: the
    /// caller a test's, fixture's or seed's call of it runs as (area 9).
    pub caller: Option<u32>,
    /// For a query that finds one record by `id`, its entity's record
    /// cache, which a route's display read of it is served from (area 5,
    /// "A record cache"; chunk Q9b).
    pub records: Option<Box<jadpo_std::caches::RecordRead>>,
}

/// What an entity's operations run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityPlan {
    pub key: Key,
    pub name: String,
    /// `Entity.get(id)`, with the not-found failure it raises, each of its
    /// fields given the `id` it looked for: the domain's, or the one the
    /// compiler provides.
    pub get: ReadPlan,
}

/// How a statement reaches an entity, which decides what [`Planner::access`]
/// adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// A query, `get`, or the children an include reads.
    Read,
    /// The record a reference points at, through an include.
    Parent,
    /// An update, a delete or a transition.
    Write,
    /// A query saying `include_erased: true` (area 15, "The person's own
    /// record"): the people erasure keeps a record of are found too.
    Erased,
    /// A transition saying `reaches: hidden` (area 5, "Restoring a hidden
    /// record"): only the records `visible:` hides are found.
    Hidden,
    /// A query, or a related record `exists` asks for, saying
    /// `include_hidden: true` (area 6, "Records a lifecycle hides"; chunk
    /// 10.11d): every record, whatever `visible:` says, except a person's
    /// record erasure kept.
    Every,
    /// A query saying both `include_hidden: true` and `include_erased:
    /// true`: every record, those erasure kept among them.
    EveryErased,
}

impl Reach {
    /// How a query saying `include_erased:` and `include_hidden:` as
    /// given reads its own entity.
    pub(crate) fn of_query(erased: bool, hidden: bool) -> Reach {
        match (erased, hidden) {
            (true, true) => Reach::EveryErased,
            (true, false) => Reach::Erased,
            (false, true) => Reach::Every,
            (false, false) => Reach::Read,
        }
    }
}

/// `filter` without its `matches`, which an engine answers.
fn without_matches(filter: &[Condition]) -> Vec<Condition> {
    filter
        .iter()
        .filter_map(|line| match line {
            Condition::Matches(_) => None,
            Condition::And(parts) => {
                let kept = without_matches(parts);
                (!kept.is_empty()).then_some(Condition::And(kept))
            }
            other => Some(other.clone()),
        })
        .collect()
}

/// The equality filters `line` asks an engine for, each a field's name and
/// where its text comes from, and its column, in turn.
fn engine_filters(
    line: &Condition,
    entity: &EntityModel,
    filters: &mut Vec<(String, jadpo_std::search::FilterValue)>,
    columns: &mut Vec<String>,
) {
    use jadpo_std::search::FilterValue;
    match line {
        Condition::And(parts) => {
            for part in parts {
                engine_filters(part, entity, filters, columns);
            }
        }
        Condition::Present { condition, .. } => engine_filters(condition, entity, filters, columns),
        Condition::Compare {
            field: name,
            op: jadpo_sql::Compare::Equal,
            value,
        } => {
            let given = match value {
                Value::Param { index, path } => FilterValue::Param(*index, path.clone()),
                Value::Literal(jadpo_std::Literal::Text(text)) => FilterValue::Text(text.clone()),
                _ => return,
            };
            let Some(found) = entity.fields.iter().find(|f| &f.name == name) else {
                return;
            };
            filters.push((name.clone(), given));
            columns.push(found.column.clone());
        }
        _ => {}
    }
}

/// Builds the plans of a project's queries and entities.
pub(crate) struct Planner<'a> {
    pub model: &'a DataModel,
    pub lookup: &'a Lookup<'a>,
    pub types: &'a mut Types,
    /// Every entity's policy (area 9).
    pub access: &'a jadpo_check::policy::Access,
    /// The action whose writes are being planned, whose line under root
    /// `policy { actions: }` replaces its entities' grants on them.
    pub action: Option<String>,
    /// The types the plan's JSON table numbers, `json.read`'s and
    /// `json.write`'s with each JSON-held field's (chunk 5.5w2b).
    pub json: &'a RefCell<Vec<TypeRef>>,
    /// Each entity someone signs in as, with the tables of their sign-in
    /// state its store holds, each with the column holding their `id`:
    /// what a person's erasure deletes with them (area 15; chunk P3).
    pub sign_in: std::collections::BTreeMap<String, Vec<(&'static str, &'static str)>>,
    /// Each connection's key at its provider, copied into an erasure's
    /// event (area 15, "Erasure at providers").
    pub provider_keys: Vec<jadpo_check::provider_erasure::ProviderKey>,
    /// Each table's retired columns, by store and table, from the latest
    /// migration: a person's erasure clears them on a record it clears the
    /// marked fields of, since it can't know which held personal data once
    /// the field has left the source (area 15; chunk P4b).
    pub retired: std::collections::BTreeMap<(String, String), Vec<String>>,
    /// The stores holding the feature flags' two tables, by the latest
    /// migration, which a person's erasure takes them out of.
    pub flag_stores: Vec<String>,
    /// The store holding the Matter command log, where a person's erasure
    /// writes `<erased>` for them (chunk MT5).
    pub command_store: Option<String>,
    /// The entities owning OAuth grants and the stores they are kept in,
    /// which a person's erasure deletes and revokes with their records
    /// (chunk K12).
    pub granting_entities: Vec<crate::writes::GrantOwner>,
    /// Each entity's fields a cache keeps its entries apart by, by the
    /// names their columns were born with, in name order: what each write
    /// of the entity gives back the values of, before it and after (area
    /// 5, "What a change clears"; chunk Q15).
    pub apart: std::collections::BTreeMap<String, Vec<String>>,
}

/// One statement being written: its parameters, deduplicated, so a value
/// used twice is sent once.
#[derive(Default)]
pub(crate) struct Statement {
    params: Vec<Param>,
}

impl Statement {
    /// Its parameters, in order.
    pub(crate) fn into_params(self) -> Vec<Param> {
        self.params
    }

    /// `$n` for `source` sent as `ty`.
    pub(crate) fn param(&mut self, source: Source, ty: SqlType) -> String {
        let param = Param { source, ty };
        let at = match self.params.iter().position(|p| *p == param) {
            Some(at) => at,
            None => {
                self.params.push(param);
                self.params.len() - 1
            }
        };
        jadpo_sql::placeholder(at)
    }
}

/// A statement's parameters while a condition on `entity` is written, with
/// what the plan knows of its fields (chunk Q1): a value compared with a
/// field kept in several columns or as JSON is laid out as the field keeps
/// it when the read runs, a literal or an enum value as the constant code
/// makes of it.
struct Laying<'p, 'a, 's> {
    planner: &'p Planner<'a>,
    entity: &'p EntityModel,
    statement: &'s mut Statement,
}

impl Bind for Laying<'_, '_, '_> {
    fn bind(&mut self, value: &Value, ty: SqlType) -> Option<String> {
        self.statement.bind(value, ty)
    }

    fn stored(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        self.statement.stored(value)
    }

    fn variant(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        self.statement.variant(value)
    }

    fn envelope(&mut self, bounds: &Value, part: EnvelopePart) -> Option<String> {
        self.statement.envelope(bounds, part)
    }

    fn search_phrase(&mut self, value: &Value) -> Option<String> {
        self.statement.search_phrase(value)
    }

    fn substring(&mut self, value: &Value) -> Option<String> {
        self.statement.substring(value)
    }

    fn distance_bound(&mut self, bound: &Value, strict: bool) -> Option<String> {
        self.statement.distance_bound(bound, strict)
    }

    fn laid(
        &mut self,
        column: &str,
        value: &Value,
        laying: jadpo_std::read::Laying,
        ty: SqlType,
    ) -> Option<String> {
        let field = self.entity.fields.iter().find(|f| f.column == column)?;
        let of = self.planner.given(self.entity, field, value)?;
        Some(self.statement.param(
            Source::Laid {
                of: Box::new(of),
                laying,
            },
            ty,
        ))
    }
}

/// An entity's columns as the plan sees them: a JSON-held field's with the
/// number of the codec its value is written with (chunk Q1).
struct Coded<'p, 'a> {
    planner: &'p Planner<'a>,
    entity: &'p EntityModel,
}

impl jadpo_sql::Columns for Coded<'_, '_> {
    fn column(&self, name: &str) -> Option<jadpo_sql::Column<'_>> {
        let field = field(self.entity, name)?;
        let mut column = field.column();
        if let jadpo_sql::Kept::Json(_) = column.kept {
            column.kept = jadpo_sql::Kept::Json(self.planner.json_codec(self.entity, field));
        }
        Some(column)
    }
}

impl Bind for Statement {
    fn bind(&mut self, value: &Value, ty: SqlType) -> Option<String> {
        let source = match value {
            Value::Param { index, path } => Source::Arg {
                index: *index,
                path: path.clone(),
            },
            Value::Now => Source::Now,
            _ => return None,
        };
        Some(self.param(source, ty))
    }

    /// A literal or an enum value, bound as the storage codec made it
    /// (chunk 5.5w3b).
    fn stored(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        let ty = value.ty();
        Some(self.param(Source::Stored(value), ty))
    }

    /// An enum's variant, bound as a literal is, marked so a development
    /// timeline shows it (chunk E2).
    fn variant(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        let ty = value.ty();
        Some(self.param(Source::StoredVariant(value), ty))
    }

    /// A side of a `BoundingBox` filter's envelopes, worked out from the
    /// box when the read runs (area 20, chunk 5.5u5).
    fn envelope(&mut self, bounds: &Value, part: EnvelopePart) -> Option<String> {
        let Value::Param { index, path } = bounds else {
            return None;
        };
        Some(self.param(
            Source::Envelope {
                index: *index,
                path: path.clone(),
                part,
            },
            SqlType::Numeric,
        ))
    }

    /// What a `matches` condition searches for, its `or` a word (area 16,
    /// "Search"; chunk B12).
    fn search_phrase(&mut self, value: &Value) -> Option<String> {
        let Value::Param { index, path } = value else {
            return None;
        };
        Some(self.param(
            Source::SearchPhrase {
                index: *index,
                path: path.clone(),
            },
            SqlType::Text,
        ))
    }

    /// The pattern a search inside text looks for, made from its text
    /// when the read runs (chunk 10.3).
    fn substring(&mut self, value: &Value) -> Option<String> {
        let Value::Param { index, path } = value else {
            return None;
        };
        Some(self.param(
            Source::Substring {
                index: *index,
                path: path.clone(),
            },
            SqlType::Text,
        ))
    }

    /// The double an `ai.distance` condition compares with, worked out
    /// from its bound when the read runs (chunk 5.8c).
    fn distance_bound(&mut self, bound: &Value, strict: bool) -> Option<String> {
        let Value::Param { index, path } = bound else {
            return None;
        };
        Some(self.param(
            Source::DistanceBound {
                index: *index,
                path: path.clone(),
                strict,
            },
            SqlType::Float8,
        ))
    }
}

/// The columns a statement selects, each a field of its entity once, with
/// what it becomes.
#[derive(Default)]
pub(crate) struct Columns {
    pub(crate) names: Vec<String>,
    pub(crate) kinds: Vec<Column>,
}

/// What a sealed field's values are bound to besides their record's `id`:
/// the column it is kept in, by the names it was born with, which never
/// change (area 5, "Migrations").
pub(crate) fn sealed_bound(entity: &EntityModel, field: &FieldModel) -> String {
    format!("{}.{}", entity.table, field.column)
}

/// One column an order sorts by (chunk Q1): a field's own, or a part of a
/// standard type kept in several columns.
pub(crate) struct Sorted {
    /// The column's name.
    pub(crate) column: String,
    /// The type its value is sent as, a page's cursor holding it.
    pub(crate) ty: SqlType,
    /// Whether it sorts text by code point.
    pub(crate) collate: bool,
    pub(crate) descending: bool,
    /// The field it is a column of, by its name now.
    pub(crate) field: String,
    /// Its place among the field's columns.
    pub(crate) part: u32,
    /// Whether the field may be `none`, which sorts last either way.
    pub(crate) nullable: bool,
    /// An enum's codes in its declared order, which it sorts by (chunk
    /// 10.13).
    pub(crate) codes: Option<Vec<String>>,
}

/// How a later column of a compound standard type (`Money`, area 19) is
/// named among a statement's columns, after its field's name and before
/// its place among the type's columns: `total#part1`.
const PART_COLUMN: &str = "#part";

/// `hnsw.max_scan_tuples` for a nearest-neighbour query (chunk 5.8c):
/// pgvector's most, so an iterative scan ends only when it has filled the
/// query's limit or run out of records, as area 21 says a filtered search
/// does. pgvector's default, 20,000, stops a filtered search early and
/// silently, returning fewer records than match. What the scan may hold
/// in memory stays pgvector's own bound, `work_mem` times
/// `hnsw.scan_mem_multiplier`, the database's to set.
const MAX_SCAN_TUPLES: u32 = 2_147_483_647;

/// pgvector's default `hnsw.ef_search`: a nearest-neighbour query never
/// searches fewer candidates than this (area 21, chunk 5.5v1b).
const EF_SEARCH: u64 = 40;

impl Columns {
    /// The field's column, added once; a compound type's every column.
    pub(crate) fn add(&mut self, field: &str, mut kind: Column) -> u32 {
        // A sealed value is opened for its own record: its `id` is read
        // with it, whatever else the read keeps (area 15; chunk P9).
        if let Column::Sealed { id, .. } = &mut kind {
            *id = self.add("id", Column::Uuid);
        }
        let at = match self.names.iter().position(|n| n == field) {
            Some(at) => at,
            None => {
                let at = self.names.len();
                let parts = match &kind {
                    Column::Compound { ty, .. } => {
                        jadpo_std::standard_type(ty.split('<').next().unwrap_or(ty))
                            .map_or(1, |entry| entry.columns().len())
                    }
                    _ => 1,
                };
                self.names.push(field.to_string());
                self.kinds.push(kind);
                for part in 1..parts {
                    self.names.push(format!("{field}{PART_COLUMN}{part}"));
                    self.kinds.push(Column::Part);
                }
                at
            }
        };
        at as u32
    }
}

impl Planner<'_> {
    // --- queries -----------------------------------------------------------------

    pub fn query(&mut self, query: &QueryModel) -> Option<QueryPlan> {
        self.query_with(query, false)
    }

    /// A query's plan; with `by_ids`, its statement reads only the records
    /// an engine found, by [`Source::SearchIds`], selecting each one's `id`
    /// (area 16, "An engine instead of PostgreSQL"; chunk C4).
    fn query_with(&mut self, query: &QueryModel, by_ids: bool) -> Option<QueryPlan> {
        // `limit: every` (area 6, "Every record that matches") reads one
        // more than the most it gives, so the runtime knows when more
        // match, on PostgreSQL and in Redis alike.
        if query.limit == Some(Bound::Every) {
            let mut asked = query.clone();
            asked.limit = Some(Bound::Literal(EVERY_MOST + 1));
            let mut plan = self.query_with(&asked, by_ids)?;
            plan.read.every = Some(EVERY_MOST);
            return Some(plan);
        }
        // A search of an entity whose words an engine keeps asks the
        // engine, then reads the records it found through the query.
        if !by_ids
            && let Some(entity) = self.model.entity(&query.entity)
            && entity
                .search
                .as_ref()
                .is_some_and(|search| search.store.is_some())
            && !model::searches(&query.filter).is_empty()
        {
            let entity = entity.clone();
            return self.engine_query(query, &entity);
        }
        // A query of an entity kept in Redis runs no statement (chunk Q10).
        if let Some(entity) = self.model.entity(&query.entity)
            && entity.redis
        {
            let entity = entity.clone();
            return self.redis_query(query, &entity);
        }
        // An aggregate query (chunk 5.6c) is one grouped statement.
        if let Some(grouping) = &query.grouping {
            return self.aggregate(query, grouping);
        }
        let entity = self.model.entity(&query.entity)?;
        let store = entity.store.clone()?;
        let cardinality = query.cardinality;
        let page = cardinality == Cardinality::Page;
        let mut statement = Statement::default();
        let mut columns = Columns::default();
        // The record's own columns first, in its type's order.
        let mut record = self.record(entity, &query.element, &query.includes, &mut columns)?;
        // Each record an engine found, by its `id`, which orders them.
        let by_ids = if by_ids {
            let id = field(entity, "id")?;
            Some((
                columns.add(&id.name, self.column(entity, id)?),
                id.column.clone(),
            ))
        } else {
            None
        };
        // An access record for each record a read of a sensitive field
        // reads (area 15, "Access records"), a search's words among them.
        let sensitive = self.sensitive_read(
            entity,
            &mut columns,
            !model::searches(&query.filter).is_empty(),
        );
        // A map layer (chunk 5.5u8): each record a `Feature`, its geometry
        // the field `geometry:` names and its properties the record.
        if let Some(geometry) = &query.geometry {
            let shape = field(entity, geometry)?;
            let at = columns.add(&shape.name, self.column(entity, shape)?);
            record = Record {
                ty: jadpo_std::standard::geo::FEATURE.to_string(),
                fields: vec![
                    (
                        jadpo_std::standard::geo::FEATURE_FIELDS[0].to_string(),
                        Field::Column(at),
                    ),
                    (
                        jadpo_std::standard::geo::FEATURE_FIELDS[1].to_string(),
                        Field::Record(Box::new(record)),
                    ),
                ],
            };
        }
        // A nearest-neighbour query (area 21, chunk 5.5v1b): the distance
        // from its vector, `$1`, the `id` its rows tie-break on, and each
        // record a `Nearest<T>` of what its type holds.
        let nearest = match &query.nearest {
            Some(nearest) => {
                let vector = field(entity, &nearest.field)?;
                let id = field(entity, "id")?;
                columns.add(&id.name, self.column(entity, id)?);
                // The distance is `ai.distance`'s form, as a condition on it
                // is (chunk 6.3b).
                let measure = Call {
                    op: Op::AiDistance,
                    field: vector.name.clone(),
                    args: vec![
                        CallArg::Value(nearest.value.clone(), Held::Vector),
                        CallArg::Metric(nearest.metric),
                    ],
                    result: Held::Double,
                };
                let distance = jadpo_sql::condition::expression(&mut statement, entity, &measure)?;
                // A vector of 2,001 to 4,000 dimensions is ordered by the
                // distance between `halfvec` casts, the expression its
                // index holds; the distance read back stays the full
                // one, as `ai.distance` gives it (chunk 5.5v1c).
                let order = match nearest.search {
                    VectorSearch::HalfPrecision(n) => {
                        let from = statement.bind(&nearest.value, SqlType::Vector)?;
                        Some(text::half_precision_distance(
                            &vector.column,
                            nearest.metric,
                            &from,
                            n,
                        ))
                    }
                    VectorSearch::Index => Some(distance.clone()),
                    VectorSearch::Exact => None,
                };
                let at = u32::try_from(columns.names.len()).ok()?;
                record = Record {
                    ty: model::NEAREST.to_string(),
                    fields: vec![
                        ("item".to_string(), Field::Record(Box::new(record))),
                        ("distance".to_string(), Field::Column(at)),
                    ],
                };
                Some((distance, order, vector.column.clone(), nearest.most))
            }
            None => None,
        };
        // The calls the statement searches an index for (the `geo.` tests,
        // chunk 6.3b), each worked out again in code on the rows the
        // statement finds, from the field's own column; and an order by
        // `geo.distance`, by PostGIS's distance in the statement and the
        // code's after (area 20, chunk 5.5u5).
        let mut checks = Vec::new();
        for call in jadpo_sql::condition::search_calls(&query.filter) {
            let tested = field(entity, &call.field)?;
            let column = columns.add(&tested.name, self.column(entity, tested)?);
            checks.push(self.check(call, column)?);
        }
        let by_distance = match &query.distance {
            Some(order) => {
                let point_field = field(entity, &order.field)?;
                let column = columns.add(&point_field.name, self.column(entity, point_field)?);
                let id = field(entity, "id")?;
                let id_at = columns.add(&id.name, self.column(entity, id)?);
                let measured = jadpo_sql::condition::measured(
                    &mut statement,
                    &point_field.column,
                    &order.point,
                )?;
                let key = Check {
                    op: Op::GeoDistance,
                    args: vec![
                        Operand::Column(column),
                        Operand::Value(self.source(&order.point)?),
                    ],
                };
                Some((measured, key, id_at))
            }
            None => None,
        };
        let rechecked = !checks.is_empty() || by_distance.is_some();
        // A search with no `order:` (area 16, "Search"; chunk B12): the best
        // matches first, then by `id`, a page continuing after the last
        // record's rank and `id`.
        let ranked = match model::searches(&query.filter).first() {
            Some(search)
                if query.order.is_empty()
                    && matches!(cardinality, Cardinality::List | Cardinality::Page) =>
            {
                let id = field(entity, "id")?;
                let id_at = columns.add(&id.name, self.column(entity, id)?);
                let asked = jadpo_sql::condition::search_query(&mut statement, search)?;
                Some((jadpo_sql::search::rank(&asked), id_at))
            }
            _ => None,
        };
        let mut cursor = Vec::new();
        if page {
            for sorted in self.sorted(entity, &query.order)? {
                let field = field(entity, &sorted.field)?;
                let kind = self.column(entity, field)?;
                let at = columns.add(&field.name, kind);
                cursor.push((at + sorted.part, sorted.ty));
            }
        }
        // A related record's lines are written with its policy and without
        // (chunk 10.11c).
        let Filter {
            lines: mut conditions,
            policed: related,
            open: related_open,
        } = self.filter(&mut statement, entity, &query.filter)?;
        // A record whose vector is `none` is never near anything.
        if let Some((_, _, column, _)) = &nearest {
            conditions.push(jadpo_sql::condition::present(column));
        }
        if let Some((_, id)) = &by_ids {
            let ids = statement.param(Source::SearchIds, SqlType::Uuid.array());
            conditions.push(text::any(id, &ids));
        }
        let reach = Reach::of_query(query.include_erased, query.include_hidden);
        conditions.extend(self.access(&mut statement, entity, reach)?);
        let policy = self.policy(&mut statement, entity, Effect::Read, &Row::Table)?;
        let size = match &query.limit {
            Some(Bound::Value(value)) => Some(self.source(value)?),
            _ => None,
        };
        let after = match &query.after {
            Some(value) => Some(self.source(value)?),
            None => None,
        };
        if page {
            match &ranked {
                Some((rank, id_at)) => {
                    let rank_at = u32::try_from(columns.kinds.len()).ok()?;
                    let rank_param = statement.param(Source::Cursor(0), SqlType::Float8);
                    let id_param = statement.param(Source::Cursor(1), SqlType::Uuid);
                    conditions.push(text::after_rank(rank, &rank_param, "id", &id_param));
                    cursor = vec![(rank_at, SqlType::Float8), (*id_at, SqlType::Uuid)];
                }
                None => conditions.push(self.after(&mut statement, entity, &query.order)?),
            }
        }
        let sorted = self.sorted(entity, &query.order)?;
        let order = if query.order.is_empty() {
            None
        } else {
            Some(self.order(&sorted))
        };
        let limit = match (&query.limit, page) {
            // A read whose rows are rechecked asks for as many as it needs,
            // and more if the recheck leaves it short.
            (Some(_), _) if rechecked => Some(statement.param(Source::Fetch, SqlType::Int8)),
            (Some(Bound::Literal(n)), true) => Some((n + 1).to_string()),
            (Some(Bound::Value(_)), true) => {
                Some(statement.param(Source::SizePlusOne, SqlType::Int8))
            }
            (Some(Bound::Literal(n)), false) => Some(n.to_string()),
            (Some(Bound::Value(value)), false) => {
                let source = self.source(value)?;
                Some(statement.param(source, SqlType::Int8))
            }
            // Read above as one more than the most.
            (Some(Bound::Every), _) => return None,
            (None, _) => None,
        };
        // The statement with its policy, and without, which a test's call
        // without a caller runs.
        let write = |conditions: &[String]| {
            if let Some((rank, _)) = &ranked {
                return text::ranked(
                    &borns(entity, &columns.names),
                    &entity.table,
                    rank,
                    conditions,
                    limit.as_deref(),
                    "id",
                );
            }
            if let (Some((measured, ..)), Some(n)) = (&by_distance, &limit) {
                return text::by_distance(
                    &borns(entity, &columns.names),
                    &entity.table,
                    measured,
                    conditions,
                    n,
                    "id",
                );
            }
            if let (Some((distance, order, _, _)), Some(n)) = (&nearest, &limit) {
                return match order {
                    Some(order) => text::nearest(
                        &borns(entity, &columns.names),
                        &entity.table,
                        distance,
                        order,
                        conditions,
                        n,
                        "id",
                    ),
                    None => text::nearest_exact(
                        &borns(entity, &columns.names),
                        &entity.table,
                        distance,
                        conditions,
                        n,
                        "id",
                    ),
                };
            }
            let mut sql = text::select(&borns(entity, &columns.names), &entity.table, "");
            text::where_clause(&mut sql, conditions, "");
            if let Some(order) = &order {
                text::order_by(&mut sql, order, "");
            }
            if let Some(n) = &limit {
                text::limit(&mut sql, n, "");
            }
            sql
        };
        // A read of exactly one record selects its grant, so the one
        // statement tells a hidden record from one that isn't there.
        let (sql, unpoliced, permitted) = if cardinality == Cardinality::One && limit.is_none() {
            // One statement for every call, so a related record's policy
            // holds in it.
            let mut conditions = conditions;
            conditions.extend(related);
            granted(
                &borns(entity, &columns.names),
                entity,
                conditions,
                policy,
                &|sql| {
                    if let Some(order) = &order {
                        text::order_by(sql, order, "");
                    }
                },
            )
        } else {
            let (sql, unpoliced) = both_filtered(&write, conditions, related, related_open, policy);
            (sql, unpoliced, None)
        };
        let includes = self.includes(entity, &query.includes, &columns)?;
        let measured_at = u32::try_from(columns.kinds.len()).ok()?;
        let mut kinds = columns.kinds.clone();
        if nearest.is_some() {
            kinds.push(Column::Distance);
        }
        if ranked.is_some() {
            kinds.push(Column::Rank);
        }
        if by_distance.is_some() {
            kinds.push(Column::Measured);
        }
        let recheck = rechecked.then(|| Recheck {
            checks,
            order: by_distance.map(|(_, key, id)| RecheckOrder {
                key,
                measured: measured_at,
                id,
            }),
            limit: match (&query.limit, cardinality) {
                (Some(Bound::Literal(n)), Cardinality::List) => Some(Size::Fixed(*n)),
                (Some(Bound::Value(value)), Cardinality::List) => {
                    self.source(value).map(Size::From)
                }
                _ => None,
            },
        });
        if permitted.is_some() {
            kinds.push(Column::Bool);
        }
        // pgvector's search settings for the rest of the transaction: at
        // least as many candidates as the query returns, and iterative
        // scans in strict order, so a filtered search still fills its
        // limit (pgvector 0.8.0 and later), visiting as many records as
        // that takes rather than stopping at 20,000 (chunk 5.8c).
        // An exact search reads no index, and needs none of them.
        let settings = match &nearest {
            Some((_, Some(_), _, most)) => {
                text::search_settings((*most).max(EF_SEARCH), MAX_SCAN_TUPLES)
            }
            _ => Vec::new(),
        };
        let held = self.rules_held(entity, &columns.names, &kinds);
        let select = Select {
            sql,
            unpoliced,
            permitted,
            params: statement.params,
            columns: kinds,
            rules: self.read_checks(&held),
            held,
            record,
            includes,
            versions: versions(entity, &columns.names),
            sensitive,
        };
        let page = if page {
            let size = match (&query.limit, size) {
                (_, Some(source)) => Size::From(source),
                (Some(Bound::Literal(n)), None) => Size::Fixed(*n),
                _ => return None,
            };
            Some(PageRead {
                size,
                after: after?,
                cursor,
                tag: tag(&query.key),
            })
        } else {
            None
        };
        let missing = match &query.missing {
            Some(missing) => Some(self.missing(missing)?),
            None => None,
        };
        let caller = query
            .params
            .iter()
            .position(|(_, ty)| crate::holds_caller_ty(ty))
            .and_then(|at| u32::try_from(at).ok());
        let gate = self.query_gate(&query.name);
        let records = self.record_read(query, entity).map(Box::new);
        Some(QueryPlan {
            key: query.key.clone(),
            name: query.name.clone(),
            caller,
            records,
            read: ReadPlan {
                store,
                settings,
                cardinality,
                select,
                page,
                missing,
                recheck,
                layer: query.geometry.is_some(),
                decided: None,
                gate,
                redis: None,
                every: None,
                engine: by_ids.map(|(id_column, _)| {
                    Box::new(jadpo_std::search::EngineRead {
                        entity: entity.name.clone(),
                        phrase: (0, Vec::new()),
                        filters: Vec::new(),
                        id_column,
                        limit: None,
                        on_postgres: String::new(),
                    })
                }),
                writes: false,
            },
        })
    }

    /// A search of `entity`, whose words an engine keeps (area 16, "An
    /// engine instead of PostgreSQL"; chunk C4): the engine is asked for
    /// the records' ids, best first, with the query's equality filters,
    /// and the query's statement reads those records by `id`, its policy,
    /// lifecycle and every line applied again, a page or list made of them
    /// in the engine's order by the runtime.
    fn engine_query(&mut self, query: &QueryModel, entity: &EntityModel) -> Option<QueryPlan> {
        let search = entity.search.as_ref()?;
        let phrase = model::searches(&query.filter)
            .first()
            .map(|found| found.value.clone())?;
        let Value::Param { index, path } = phrase else {
            return None;
        };
        let mut filters = Vec::new();
        let mut columns = Vec::new();
        for line in &query.filter {
            engine_filters(line, entity, &mut filters, &mut columns);
        }
        let mut asked = query.clone();
        asked.filter = without_matches(&query.filter);
        asked.cardinality = Cardinality::List;
        asked.limit = None;
        asked.after = None;
        asked.order = Vec::new();
        let mut plan = self.query_with(&asked, true)?;
        let limit = match &query.limit {
            Some(Bound::Literal(n)) => Some(Size::Fixed(*n)),
            Some(Bound::Value(value)) => Some(Size::From(self.source(value)?)),
            _ => None,
        };
        plan.read.cardinality = query.cardinality;
        plan.read.page = if query.cardinality == Cardinality::Page {
            Some(PageRead {
                size: limit.clone()?,
                after: self.source(query.after.as_ref()?)?,
                cursor: Vec::new(),
                tag: tag(&query.key),
            })
        } else {
            None
        };
        let id = field(entity, "id")?;
        let read = plan.read.engine.as_mut()?;
        read.phrase = (index, path);
        read.filters = filters;
        read.limit = limit;
        read.on_postgres =
            jadpo_sql::search::on_postgres(&entity.table, &id.column, search.language, &columns);
        Some(plan)
    }

    /// The record a row becomes: each field from its column, or from an
    /// include, and the include keys selected.
    fn record(
        &mut self,
        entity: &EntityModel,
        element: &model::Element,
        includes: &[Include],
        columns: &mut Columns,
    ) -> Option<Record> {
        let mut fields = Vec::new();
        for (name, source) in &element.fields {
            match source {
                From::Column(column) => {
                    let field = field(entity, column)?;
                    let kind = self.column(entity, field)?;
                    let at = columns.add(&field.name, kind);
                    fields.push((name.clone(), Field::Column(at)));
                }
                From::Include(at) => fields.push((name.clone(), Field::Include(*at as u32))),
                // Only an aggregate query's rows hold entries, and it is
                // planned on its own.
                From::Entry { .. } => return None,
            }
        }
        // The keys the includes match.
        for include in includes {
            let key = match include.kind {
                IncludeKind::Parent => include.via.as_str(),
                IncludeKind::Children | IncludeKind::Child => "id",
            };
            let field = field(entity, key)?;
            let kind = self.column(entity, field)?;
            columns.add(&field.name, kind);
        }
        Some(Record {
            ty: element.ty.clone(),
            fields,
        })
    }

    /// One statement per include, matching the including statement's keys.
    fn includes(
        &mut self,
        entity: &EntityModel,
        includes: &[Include],
        outer: &Columns,
    ) -> Option<Vec<IncludeRead>> {
        let mut out = Vec::new();
        for include in includes {
            let target = self.model.entity(&include.entity)?;
            let (key_field, shape) = match include.kind {
                IncludeKind::Parent => (
                    include.via.as_str(),
                    if include.optional {
                        IncludeShape::Optional
                    } else {
                        IncludeShape::One
                    },
                ),
                IncludeKind::Child => ("id", IncludeShape::Optional),
                IncludeKind::Children => ("id", IncludeShape::List),
            };
            let key = outer.names.iter().position(|n| n == key_field)? as u32;
            let parent_key = field(entity, key_field)?;
            let key_type = column_type(parent_key)?.param();
            let mut statement = Statement::default();
            let keys = statement.param(Source::Keys, key_type.array());
            let mut columns = Columns::default();
            // The column each row matches comes first.
            let match_field = match include.kind {
                IncludeKind::Parent => "id",
                _ => include.via.as_str(),
            };
            let matched = field(target, match_field)?;
            columns.add(&matched.name, self.column(target, matched)?);
            let record = self.record(target, &include.element, &include.includes, &mut columns)?;
            let sensitive = self.sensitive_read(target, &mut columns, false);
            // The calls its `where:` searches an index for (`geo.` tests,
            // chunk Q4), each worked out again in code on the rows found,
            // from the field's own column, as a query's are.
            let mut checks = Vec::new();
            for call in jadpo_sql::condition::search_calls(&include.filter) {
                let tested = field(target, &call.field)?;
                let column = columns.add(&tested.name, self.column(target, tested)?);
                checks.push(self.check(call, column)?);
            }
            let rechecked = !checks.is_empty();
            let (sql, unpoliced) = match include.kind {
                IncludeKind::Parent | IncludeKind::Child => {
                    let mut conditions = vec![text::any(&matched.column, &keys)];
                    for line in &include.filter {
                        conditions.push(self.condition(&mut statement, target, line, false)?);
                    }
                    let reach = if include.kind == IncludeKind::Parent {
                        Reach::Parent
                    } else {
                        Reach::Read
                    };
                    conditions.extend(self.access(&mut statement, target, reach)?);
                    let policy = self.policy(&mut statement, target, Effect::Read, &Row::Table)?;
                    let write = |conditions: &[String]| {
                        let mut sql =
                            text::select(&borns(target, &columns.names), &target.table, "");
                        text::where_clause(&mut sql, conditions, "");
                        sql
                    };
                    both(&write, conditions, policy)
                }
                IncludeKind::Children => {
                    // Each record's list ordered and limited on its own.
                    for order in &include.order {
                        let f = field(target, &order.field)?;
                        columns.add(&f.name, self.column(target, f)?);
                    }
                    let mut conditions = vec![text::matches_key(&matched.column)];
                    for line in &include.filter {
                        conditions.push(self.condition(&mut statement, target, line, false)?);
                    }
                    conditions.extend(self.access(&mut statement, target, Reach::Read)?);
                    let policy = self.policy(&mut statement, target, Effect::Read, &Row::Table)?;
                    let inner_columns = borns(target, &columns.names);
                    let sorted = self.sorted(target, &include.order)?;
                    let order = self.order(&sorted);
                    let limit = match &include.limit {
                        // Each record's rows are rechecked, so it asks for
                        // as many as it keeps, and more if the recheck
                        // leaves one short.
                        Some(_) if rechecked => statement.param(Source::Fetch, SqlType::Int8),
                        Some(Bound::Literal(n)) => n.to_string(),
                        Some(Bound::Value(value)) => {
                            let source = self.source(value)?;
                            statement.param(source, SqlType::Int8)
                        }
                        // The checker refuses `every` on an include.
                        Some(Bound::Every) | None => return None,
                    };
                    // The outer statement gives the key, then each of the
                    // inner columns but the first, which is the key again.
                    let rest: Vec<&str> =
                        inner_columns.iter().skip(1).map(String::as_str).collect();
                    let write = |conditions: &[String]| {
                        let mut inner = text::select(&inner_columns, &target.table, "  ");
                        text::where_clause(&mut inner, conditions, "  ");
                        text::order_by(&mut inner, &order, "  ");
                        text::limit(&mut inner, &limit, "  ");
                        text::children(&keys, &rest, &inner, &order)
                    };
                    both(&write, conditions, policy)
                }
            };
            let includes = self.includes(target, &include.includes, &columns)?;
            let held = self.rules_held(target, &columns.names, &columns.kinds);
            let versions = versions(target, &columns.names);
            let recheck = if rechecked {
                Some(Recheck {
                    checks,
                    order: None,
                    limit: match &include.limit {
                        Some(Bound::Literal(n)) => Some(Size::Fixed(*n)),
                        Some(Bound::Value(value)) => Some(Size::From(self.source(value)?)),
                        Some(Bound::Every) => return None,
                        None => None,
                    },
                })
            } else {
                None
            };
            out.push(IncludeRead {
                shape,
                key,
                recheck,
                select: Select {
                    sql,
                    unpoliced,
                    permitted: None,
                    params: statement.params,
                    columns: columns.kinds,
                    rules: self.read_checks(&held),
                    held,
                    record,
                    includes,
                    versions,
                    sensitive,
                },
            });
        }
        Some(out)
    }

    /// The category of personal data `entity`'s field `field` is, marked or
    /// by its type (area 15, "Marking personal fields").
    pub(crate) fn personal_category(&self, entity: &EntityModel, field: &str) -> Option<String> {
        let marks = jadpo_check::ai_personal::marks(self.lookup.db(), self.lookup.project());
        marks
            .mark(&entity.name, field)
            .and_then(|mark| mark.category.clone())
            .or_else(|| {
                let model = entity.fields.iter().find(|f| f.name == field)?;
                jadpo_check::ai_personal::standard_personal(self.lookup, &model.ty)
                    .first()
                    .map(|(_, category)| category.clone())
            })
    }

    /// What an access record says of a read of `entity` that selects
    /// `columns`, each of its sensitive fields among them, and, for a
    /// search, those its words come from (area 15, "Access records"): the
    /// columns holding the record's `id` and its person's added if they
    /// aren't selected. `None` when it reads none.
    pub(crate) fn sensitive_read(
        &mut self,
        entity: &EntityModel,
        columns: &mut Columns,
        by_words: bool,
    ) -> Option<SensitiveRead> {
        let sensitive = |planner: &Self, field: &str| {
            planner
                .personal_category(entity, field)
                .is_some_and(|category| jadpo_check::ai_personal::is_sensitive(&category))
        };
        let mut fields: Vec<String> = entity
            .fields
            .iter()
            .filter(|field| columns.names.contains(&field.name) && sensitive(self, &field.name))
            .map(|field| field.name.clone())
            .collect();
        if by_words && let Some(search) = &entity.search {
            for field in &search.fields {
                if !fields.contains(field) && sensitive(self, field) {
                    fields.push(field.clone());
                }
            }
        }
        if fields.is_empty() {
            return None;
        }
        let id = field(entity, "id")?;
        let id = columns.add(&id.name, self.column(entity, id)?);
        // Whose it is: the person's own record, or the reference it holds
        // to a person's.
        let person = if entity.person {
            Some(id)
        } else {
            match entity.fields.iter().find(|field| {
                field
                    .reference
                    .as_ref()
                    .and_then(|reference| self.model.entity(&reference.target))
                    .is_some_and(|target| target.person)
            }) {
                Some(owner) => Some(columns.add(&owner.name, self.column(entity, owner)?)),
                None => None,
            }
        };
        Some(SensitiveRead {
            entity: entity.name.clone(),
            fields,
            id,
            person,
        })
    }

    /// The rules the field of each of `entity`'s columns `names`, read as
    /// `kinds`, is held to when read (chunk 5.9d): a compound type's later
    /// part has none of its own, and a JSON-held value is read by its
    /// codec with its rules and the field's (chunk 5.9b).
    pub(crate) fn rules_held(
        &mut self,
        entity: &EntityModel,
        names: &[String],
        kinds: &[Column],
    ) -> Vec<Option<FieldRules>> {
        names
            .iter()
            .zip(kinds)
            .map(|(name, kind)| {
                // A sealed value is what Jadpo wrote, authenticated (chunk
                // P9), and a sealed value's JSON is read by its codec.
                if matches!(kind, Column::Part | Column::Json(_) | Column::Sealed { .. }) {
                    return None;
                }
                let field = field(entity, name)?;
                Some(self.held_field(entity, field))
            })
            .collect()
    }

    /// The rules across an entity's fields a read whose columns are held
    /// to `held` checks of each row (area 5, "Rules across an entity's
    /// fields"; chunk Q14): each rule of an entity every field of which a
    /// column holds.
    pub(crate) fn read_checks(
        &self,
        held: &[Option<FieldRules>],
    ) -> Vec<jadpo_std::read::ReadCheck> {
        let mut by_entity: Vec<(&str, Vec<(&str, u32)>)> = Vec::new();
        for (at, rules) in held.iter().enumerate() {
            let Some((entity, field)) = rules.as_ref().and_then(|r| r.field.split_once('.')) else {
                continue;
            };
            match by_entity.iter_mut().find(|(name, _)| *name == entity) {
                Some((_, fields)) => fields.push((field, at as u32)),
                None => by_entity.push((entity, vec![(field, at as u32)])),
            }
        }
        let mut out = Vec::new();
        for (name, columns) in by_entity {
            let Some(entity) = self.model.entity(name) else {
                continue;
            };
            if entity.rules.is_empty() {
                continue;
            }
            let Some(key) = self.types.named(name) else {
                continue;
            };
            let across = self.types.across(&TypeRef::Node(key));
            let column = |field: &str| columns.iter().find(|(f, _)| *f == field).map(|(_, at)| *at);
            for rule in &entity.rules {
                if !rule.reads.iter().all(|field| column(field).is_some()) {
                    continue;
                }
                let Some(cross) = across.iter().find(|r| r.name == rule.name) else {
                    continue;
                };
                out.push(jadpo_std::read::ReadCheck {
                    entity: name.to_string(),
                    rule: cross.clone(),
                    columns: entity
                        .fields
                        .iter()
                        .map(|field| {
                            rule.reads
                                .contains(&field.name)
                                .then(|| column(&field.name))
                                .flatten()
                        })
                        .collect(),
                });
            }
        }
        out
    }

    /// The rules `entity`'s `field` is held to when read: its validator.
    pub(crate) fn held_field(&mut self, entity: &EntityModel, field: &FieldModel) -> FieldRules {
        let key = jadpo_check::graph::field_key(
            self.lookup,
            &entity.name,
            std::slice::from_ref(&field.name),
        );
        FieldRules {
            field: format!("{}.{}", entity.name, field.name),
            validator: self.types.validator_id(&TypeRef::Field(key)),
        }
    }

    /// The conditions an entity's lifecycle and policy add to every
    /// statement that reads or writes it, at this one place: the
    /// lifecycle's `visible:` (area 5), so a hidden record is in no query,
    /// `get`, update or delete, and policy grants with chunk 4.4. A parent
    /// a record refers to is read even when its lifecycle hides it, since
    /// the reference still holds (area 6, "Children and parents"). A
    /// person's record erasure kept is hidden everywhere, a parent included,
    /// except from a query that asks for it (`Reach::Erased`; area 15, "The
    /// person's own record"). A read saying `include_hidden: true`
    /// (`Reach::Every`) leaves `visible:` out and keeps the rest.
    pub(crate) fn access(
        &self,
        bind: &mut dyn Bind,
        entity: &EntityModel,
        reach: Reach,
    ) -> Option<Vec<String>> {
        let mut out = Vec::new();
        if !matches!(reach, Reach::Parent | Reach::Every | Reach::EveryErased)
            && let Some(visible) = entity.lifecycle.as_ref().and_then(|l| l.visible.as_ref())
        {
            let hidden = reach == Reach::Hidden;
            out.push(jadpo_sql::condition(bind, entity, visible, hidden)?);
        }
        if !matches!(reach, Reach::Erased | Reach::EveryErased) && entity.keeps_erased() {
            out.push(text::not_erased());
        }
        Some(out)
    }

    // --- conditions ----------------------------------------------------------------

    /// A condition as SQL, `negated` when a `not` above it was pushed
    /// down.
    pub(crate) fn condition(
        &mut self,
        statement: &mut Statement,
        entity: &EntityModel,
        condition: &Condition,
        negated: bool,
    ) -> Option<String> {
        let planner: &Planner<'_> = self;
        let mut laying = Laying {
            planner,
            entity,
            statement,
        };
        jadpo_sql::condition(&mut laying, &Coded { planner, entity }, condition, negated)
    }

    /// Where a value compared with `field`, kept in several columns or as
    /// JSON, comes from (chunk Q1): an argument, or a literal or an enum
    /// value made the constant code makes of it for the field's type.
    pub(crate) fn given(
        &self,
        entity: &EntityModel,
        field: &FieldModel,
        value: &Value,
    ) -> Option<Source> {
        Some(match value {
            Value::Param { .. } | Value::Now => self.source(value)?,
            Value::Literal(literal) => {
                let key = self
                    .types
                    .graph()
                    .named(Kind::Field, &format!("{}.{}", entity.name, field.name))
                    .map(|id| self.types.graph().node(id).key.clone())?;
                Source::Constant(self.types.literal(literal, &TypeRef::Field(key))?)
            }
            Value::Variant { ty, variant } => {
                let shape = self
                    .types
                    .shape_plan(&self.types.variant_named(ty, variant))?;
                let plan = shape.variant?;
                Source::Constant(Constant::Variant {
                    ty: ty.clone(),
                    ordinal: plan.ordinal,
                    name: plan.name,
                    fields: Vec::new(),
                })
            }
            // A list is compared item by item, each laid out on its own.
            Value::List(_) => return None,
        })
    }

    /// Where a value that isn't written into the text comes from.
    fn source(&self, value: &Value) -> Option<Source> {
        Some(match value {
            Value::Param { index, path } => Source::Arg {
                index: *index,
                path: path.clone(),
            },
            Value::Now => Source::Now,
            _ => return None,
        })
    }

    /// What the runtime holds each row a search found to (chunk 6.3b): the
    /// call's operation on the field's column at `column` and its other
    /// arguments, a value from the read's arguments or one written out, as
    /// code builds it.
    fn check(&self, call: &Call, column: u32) -> Option<Check> {
        let mut args = vec![Operand::Column(column)];
        for arg in &call.args {
            args.push(match arg {
                CallArg::Value(Value::Literal(literal), held) => {
                    let builtin = match held {
                        Held::Builtin(builtin) => Some(*builtin),
                        _ => None,
                    };
                    Operand::Constant(jadpo_std::constant::literal(literal, builtin, None)?)
                }
                CallArg::Value(value, _) => Operand::Value(self.source(value)?),
                CallArg::Absent => Operand::Absent,
                // A search's operation takes values only.
                _ => return None,
            });
        }
        Some(Check { op: call.op, args })
    }

    /// The condition that starts a page after its cursor: the rows past
    /// the cursor's values of the order's columns, or every row when there
    /// is no cursor.
    fn after(
        &mut self,
        statement: &mut Statement,
        entity: &EntityModel,
        order: &[OrderField],
    ) -> Option<String> {
        let sorted = self.sorted(entity, order)?;
        let mut parts = Vec::new();
        for (i, column) in sorted.iter().enumerate() {
            let param = statement.param(Source::Cursor(u32::try_from(i).ok()?), column.ty);
            parts.push(After {
                column: &column.column,
                param,
                collate: column.collate,
                descending: column.descending,
                nullable: column.nullable,
                codes: column.codes.as_deref(),
            });
        }
        text::after(&parts)
    }

    /// An order's fields as the columns they sort by, in turn (chunk Q1):
    /// a field's own column, text sorted by code point, or the parts of a
    /// standard type kept in several columns that its order reads
    /// ([`jadpo_sql::ordered_parts`]), each with its place among the
    /// field's columns.
    pub(crate) fn sorted(&self, entity: &EntityModel, order: &[OrderField]) -> Option<Vec<Sorted>> {
        let mut out = Vec::new();
        for order in order {
            let field = field(entity, &order.field)?;
            match (field.compound, field.column().parts()) {
                (Some(entry), Some(parts)) => {
                    for at in jadpo_sql::ordered_parts(entry) {
                        let part = parts.get(at as usize)?;
                        out.push(Sorted {
                            column: part.name.clone(),
                            ty: part.ty,
                            collate: false,
                            descending: order.descending,
                            field: field.name.clone(),
                            part: at,
                            nullable: field.nullable,
                            codes: None,
                        });
                    }
                }
                _ => out.push(Sorted {
                    column: field.column.clone(),
                    ty: column_type(field)?.param(),
                    collate: self.is_text(entity, field),
                    descending: order.descending,
                    field: field.name.clone(),
                    part: 0,
                    nullable: field.nullable,
                    codes: self
                        .column(entity, field)
                        .as_ref()
                        .and_then(aggregates::enum_codes),
                }),
            }
        }
        Some(out)
    }

    /// An order's columns, as a statement sorts by them.
    fn order<'s>(&self, sorted: &'s [Sorted]) -> Vec<Order<'s>> {
        sorted
            .iter()
            .map(|column| Order {
                column: &column.column,
                collate: column.collate,
                descending: column.descending,
                nullable: column.nullable,
                codes: column.codes.as_deref(),
            })
            .collect()
    }

    fn is_text(&self, entity: &EntityModel, field: &FieldModel) -> bool {
        self.column(entity, field) == Some(Column::Text)
    }

    /// The number of a JSON-held field's codec in the plan's JSON table
    /// (chunks 5.5w2b and 5.9b): its field's type, with the field's own
    /// rules, numbered once as `json.read`'s sites number theirs; `None`
    /// for any other field.
    pub(crate) fn json_codec(&self, entity: &EntityModel, field: &FieldModel) -> Option<u32> {
        field.json.as_ref()?;
        let id = self
            .types
            .graph()
            .named(Kind::Field, &format!("{}.{}", entity.name, field.name))?;
        self.json_number(stored_json(
            field,
            TypeRef::Field(self.types.graph().node(id).key.clone()),
        ))
    }

    /// How a sealed field's bytes read once opened (area 15, "Encrypted
    /// fields"; chunk P9): `None` for any other field.
    pub(crate) fn sealed_form(
        &self,
        entity: &EntityModel,
        field: &FieldModel,
    ) -> Option<jadpo_std::read::SealedForm> {
        use jadpo_check::data::sealed::Holds;
        use jadpo_std::read::SealedForm;
        Some(match field.sealed? {
            Holds::Value => {
                let id = self
                    .types
                    .graph()
                    .named(Kind::Field, &format!("{}.{}", entity.name, field.name))?;
                SealedForm::Json(self.json_number(stored_json(
                    field,
                    TypeRef::Field(self.types.graph().node(id).key.clone()),
                ))?)
            }
            Holds::Secret(kind) => SealedForm::Secret(kind.to_string()),
            Holds::Key => SealedForm::Key,
        })
    }

    /// `ty`'s number in the plan's JSON table, numbered once: a JSON-held
    /// field's type, or a type the runtime keeps as its contract's JSON
    /// (a passkey's `WebAuthnCredential`, chunk 5.9).
    pub(crate) fn json_number(&self, ty: TypeRef) -> Option<u32> {
        let mut json = self.json.borrow_mut();
        let at = match json.iter().position(|known| *known == ty) {
            Some(at) => at,
            None => {
                json.push(ty);
                json.len() - 1
            }
        };
        u32::try_from(at).ok()
    }

    /// What a field's column becomes.
    pub(crate) fn column(&self, entity: &EntityModel, field: &FieldModel) -> Option<Column> {
        // A sealed field, opened with the application's field key (chunk
        // P9). The statement's `id` column is [`Columns::add`]'s to say.
        if field.sealed.is_some() {
            return Some(Column::Sealed {
                form: self.sealed_form(entity, field)?,
                bound: sealed_bound(entity, field),
                id: 0,
            });
        }
        // A JSON-held standard value, read by the route codec (chunk
        // 5.5w2b).
        if field.json.is_some() {
            return self.json_codec(entity, field).map(Column::Json);
        }
        // A compound standard type, read from its several columns (area
        // 19): `Money`, a standard object (chunk 5.5l) or choice, and a type
        // stored natively in one column (chunk 5.5w).
        if field.compound_entry().is_some() {
            return Some(Column::Compound {
                ty: field.compound_type(),
                may_be_none: field.nullable,
            });
        }
        // A vector, in a pgvector column (area 21, chunk 5.5v1).
        if column_type(field) == Some(jadpo_std::SqlType::Vector) {
            return Some(Column::Vector);
        }
        // A geometry, in a PostGIS `geography` column (area 20, chunk
        // 5.5u4).
        if let Some(geometry) = field.geometry {
            return Some(Column::Geography(geometry.to_string()));
        }
        let ty = Ty::Field(entity.name.clone(), vec![field.name.clone()]);
        if let Some(prim) = self.lookup.representation(&ty) {
            return Column::of_builtin(prim);
        }
        match self.lookup.structure(&ty) {
            Ty::Named(name) => match self.lookup.def(&name) {
                Some(Def::Enum { variants }) if variants.iter().all(|v| v.fields.is_none()) => {
                    Some(Column::Enum {
                        ty: name.clone(),
                        variants: variants.iter().map(|v| v.name.clone()).collect(),
                        stored: stored_names(field),
                    })
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// A `missing:` failure with its fields.
    pub(crate) fn missing(&mut self, missing: &model::Missing) -> Option<MissingPlan> {
        let key = self.types.named(&missing.failure)?;
        let failure = self.types.failure_id(&key)?;
        let mut fields = Vec::new();
        for (name, value) in &missing.fields {
            let field_key = self
                .types
                .graph()
                .named(Kind::Field, &format!("{}.{name}", missing.failure))
                .map(|id| self.types.graph().node(id).key.clone())?;
            let slot = self
                .types
                .failure(failure)
                .and_then(|plan| plan.slot(field_key.as_str()));
            let value = match value {
                Value::Param { index, path } => MissingValue::Arg {
                    index: *index,
                    path: path.clone(),
                },
                Value::Now => MissingValue::Now,
                Value::Literal(literal) => MissingValue::Constant(
                    self.types
                        .literal(literal, &jadpo_graph::TypeRef::Field(field_key))?,
                ),
                Value::Variant { ty, variant } => {
                    let shape = self
                        .types
                        .shape_plan(&self.types.variant_named(ty, variant))?;
                    let plan = shape.variant?;
                    MissingValue::Constant(Constant::Variant {
                        ty: ty.clone(),
                        ordinal: plan.ordinal,
                        name: plan.name,
                        fields: Vec::new(),
                    })
                }
                Value::List(_) => return None,
            };
            fields.push((slot, value));
        }
        Some(MissingPlan { failure, fields })
    }

    // --- entities -----------------------------------------------------------------

    pub fn entity(&mut self, entity: &EntityModel) -> Option<EntityPlan> {
        if entity.redis {
            return self.redis_get(entity);
        }
        self.entity_read(entity, None)
    }

    /// Who may hear a channel keyed by `entity`'s `id` (area 9, "Who may
    /// subscribe to a channel"; chunk WS2): its `get`, by the record's own
    /// `read:` grants or, with a line under `channels:`, by `grants`; a
    /// caller hears the key when it finds the record.
    pub fn hearing(
        &mut self,
        entity: &EntityModel,
        grants: Option<&[jadpo_check::policy::Grant]>,
    ) -> Option<ReadPlan> {
        if entity.redis {
            return None;
        }
        self.entity_read(entity, grants).map(|plan| plan.get)
    }

    /// [`Planner::entity`] in a database, held to `grants` in place of its
    /// `read:` grants when given.
    fn entity_read(
        &mut self,
        entity: &EntityModel,
        grants: Option<&[jadpo_check::policy::Grant]>,
    ) -> Option<EntityPlan> {
        let store = entity.store.clone()?;
        let key = self.types.named(&entity.name)?;
        // `get`: every field, by `id`.
        let mut columns = Columns::default();
        let mut fields = Vec::new();
        for field in &entity.fields {
            let kind = self.column(entity, field)?;
            let at = columns.add(&field.name, kind);
            fields.push((field.name.clone(), Field::Column(at)));
        }
        let sensitive = self.sensitive_read(entity, &mut columns, false);
        let mut statement = Statement::default();
        let id = statement.param(
            Source::Arg {
                index: 0,
                path: Vec::new(),
            },
            SqlType::Uuid,
        );
        let mut conditions = vec![text::equal("id", &id)];
        conditions.extend(self.access(&mut statement, entity, Reach::Read)?);
        let policy = match grants {
            Some(grants) => {
                self.granted(&mut statement, entity, Effect::Read, grants, &Row::Table)?
            }
            None => self.policy(&mut statement, entity, Effect::Read, &Row::Table)?,
        };
        let (sql, unpoliced, permitted) = granted(
            &borns(entity, &columns.names),
            entity,
            conditions,
            policy,
            &|_| {},
        );
        let held = self.rules_held(entity, &columns.names, &columns.kinds);
        let versions = versions(entity, &columns.names);
        let mut kinds = columns.kinds;
        if permitted.is_some() {
            kinds.push(Column::Bool);
        }
        let not_found = self.not_found(
            entity,
            MissingValue::Arg {
                index: 0,
                path: Vec::new(),
            },
        );
        let get = ReadPlan {
            store: store.clone(),
            settings: Vec::new(),
            cardinality: Cardinality::One,
            select: Select {
                sql,
                unpoliced,
                permitted,
                params: statement.params,
                columns: kinds,
                rules: self.read_checks(&held),
                held,
                record: Record {
                    ty: entity.name.clone(),
                    fields: fields.clone(),
                },
                includes: Vec::new(),
                versions,
                sensitive,
            },
            page: None,
            missing: not_found,
            recheck: None,
            layer: false,
            decided: None,
            gate: None,
            redis: None,
            every: None,
            engine: None,
            writes: false,
        };
        Some(EntityPlan {
            key,
            name: entity.name.clone(),
            get,
        })
    }

    /// `Entity.lookup(<field>: address)` (chunk 10.13b): every field of
    /// the one record whose `field` is exactly `address`, the read's only
    /// argument, or none; hidden records aren't found, as a `get` finds
    /// none. No `read:` grant joins its `WHERE`: the calling action's own
    /// line decides who may look people up, checked as it starts. A
    /// narrowed token never looks anyone up, since no scope names a
    /// lookup.
    pub fn lookup(&mut self, entity: &EntityModel, by: &str) -> Option<QueryPlan> {
        if entity.redis {
            return None;
        }
        let store = entity.store.clone()?;
        let target = field(entity, by)?;
        let mut columns = Columns::default();
        let mut fields = Vec::new();
        for field in &entity.fields {
            let kind = self.column(entity, field)?;
            let at = columns.add(&field.name, kind);
            fields.push((field.name.clone(), Field::Column(at)));
        }
        let sensitive = self.sensitive_read(entity, &mut columns, false);
        let mut statement = Statement::default();
        let address = statement.param(
            Source::Arg {
                index: 0,
                path: Vec::new(),
            },
            column_type(target)?.param(),
        );
        let mut conditions = vec![text::equal(&target.column, &address)];
        conditions.extend(self.access(&mut statement, entity, Reach::Read)?);
        let (sql, unpoliced, permitted) = granted(
            &borns(entity, &columns.names),
            entity,
            conditions,
            jadpo_sql::policy::ANYONE.to_string(),
            &|_| {},
        );
        let held = self.rules_held(entity, &columns.names, &columns.kinds);
        let versions = versions(entity, &columns.names);
        let gate = self.access.narrows.then(|| jadpo_std::policy::Gate {
            callers: jadpo_std::policy::Callers::Anyone,
            system: true,
            scopes: Some(Vec::new()),
        });
        let read = ReadPlan {
            store,
            settings: Vec::new(),
            cardinality: Cardinality::Optional,
            select: Select {
                sql,
                unpoliced,
                permitted,
                params: statement.params,
                columns: columns.kinds,
                rules: self.read_checks(&held),
                held,
                record: Record {
                    ty: entity.name.clone(),
                    fields,
                },
                includes: Vec::new(),
                versions,
                sensitive,
            },
            page: None,
            missing: None,
            recheck: None,
            layer: false,
            decided: None,
            gate,
            redis: None,
            every: None,
            engine: None,
            writes: false,
        };
        let key = lookup_key(&entity.name, by);
        Some(QueryPlan {
            name: key.name().to_string(),
            key,
            read,
            caller: None,
            records: None,
        })
    }

    /// Every record of `entity`, read as the system (area 12, "At times
    /// kept in records"; chunk SC1): what a schedule over its records reads
    /// at each tick, in the order of their `id`s, at most [`EVERY_MOST`],
    /// finding more being the fault `too_many_records`. The checker holds
    /// the entity's `read:` to naming `Access.system`, so the statement
    /// passes every grant.
    pub fn every_record(&mut self, entity: &EntityModel) -> Option<ReadPlan> {
        if entity.redis {
            return None;
        }
        let store = entity.store.clone()?;
        let id = field(entity, "id")?.column.clone();
        let mut columns = Columns::default();
        let mut fields = Vec::new();
        for field in &entity.fields {
            let kind = self.column(entity, field)?;
            let at = columns.add(&field.name, kind);
            fields.push((field.name.clone(), Field::Column(at)));
        }
        let sensitive = self.sensitive_read(entity, &mut columns, false);
        let mut statement = Statement::default();
        let conditions = self.access(&mut statement, entity, Reach::Read)?;
        let finish = |sql: &mut String| {
            text::order_by(
                sql,
                &[Order {
                    column: &id,
                    collate: false,
                    descending: false,
                    nullable: false,
                    codes: None,
                }],
                "",
            );
            text::limit(sql, &(EVERY_MOST + 1).to_string(), "");
        };
        let (sql, unpoliced, permitted) = granted(
            &borns(entity, &columns.names),
            entity,
            conditions,
            jadpo_sql::policy::ANYONE.to_string(),
            &finish,
        );
        let held = self.rules_held(entity, &columns.names, &columns.kinds);
        let versions = versions(entity, &columns.names);
        Some(ReadPlan {
            store,
            settings: Vec::new(),
            cardinality: Cardinality::List,
            select: Select {
                sql,
                unpoliced,
                permitted,
                params: statement.params,
                columns: columns.kinds,
                rules: self.read_checks(&held),
                held,
                record: Record {
                    ty: entity.name.clone(),
                    fields,
                },
                includes: Vec::new(),
                versions,
                sensitive,
            },
            page: None,
            missing: None,
            recheck: None,
            layer: false,
            decided: None,
            gate: None,
            redis: None,
            every: Some(EVERY_MOST),
            engine: None,
            writes: false,
        })
    }

    /// `<Entity>.redeem(token)` of an invitation entity (area 9, "Joining
    /// by an invitation"; chunk F3), run as a query is, numbered by
    /// [`redeem_key`]: one `DELETE` of the record whose token's digest is
    /// `sha256` of the token given and whose `expires:` is after the
    /// operation's clock, giving every field of it back, so a token is used
    /// once however many requests race. It passes no grant, since holding
    /// the token is what lets someone in, but only someone signed in: for
    /// anyone else it finds nothing. A wrong, used or expired token is the
    /// entity's not-found failure. It runs in the action's transaction, as
    /// a write.
    pub fn redeem(
        &mut self,
        entity: &EntityModel,
        invitation: &jadpo_check::policy::invitations::Invitation,
    ) -> Option<QueryPlan> {
        if entity.redis {
            return None;
        }
        let store = entity.store.clone()?;
        let token = field(entity, &invitation.token)?;
        let expires = field(entity, &invitation.expires)?;
        let mut columns = Columns::default();
        let mut fields = Vec::new();
        for field in &entity.fields {
            let kind = self.column(entity, field)?;
            let at = columns.add(&field.name, kind);
            fields.push((field.name.clone(), Field::Column(at)));
        }
        let mut statement = Statement::default();
        let given = statement.param(
            Source::Arg {
                index: 0,
                path: Vec::new(),
            },
            SqlType::Text,
        );
        let now = statement.param(Source::Now, SqlType::Timestamp);
        let digest = format!("sha256(convert_to({given}, 'UTF8'))");
        let conditions = vec![
            text::equal(&token.column, &digest),
            format!("{} > {now}", text::column(&expires.column)),
        ];
        let signed = crate::policy::CallerBind::caller(
            &mut statement,
            jadpo_std::policy::CallerPart::Signed,
        );
        let write = |conditions: &[String]| {
            let mut sql = text::delete(&entity.table);
            text::where_clause(&mut sql, conditions, "");
            text::returning(&mut sql, &borns(entity, &columns.names));
            sql
        };
        let (sql, unpoliced) = both(&write, conditions, signed);
        let held = self.rules_held(entity, &columns.names, &columns.kinds);
        let missing = self.not_found(
            entity,
            MissingValue::Arg {
                index: 0,
                path: Vec::new(),
            },
        )?;
        let read = ReadPlan {
            store,
            settings: Vec::new(),
            cardinality: Cardinality::One,
            select: Select {
                sql,
                unpoliced,
                permitted: None,
                params: statement.params,
                columns: columns.kinds,
                rules: self.read_checks(&held),
                held,
                record: Record {
                    ty: entity.name.clone(),
                    fields,
                },
                includes: Vec::new(),
                versions: None,
                sensitive: None,
            },
            page: None,
            missing: Some(missing),
            recheck: None,
            layer: false,
            decided: None,
            gate: None,
            redis: None,
            every: None,
            engine: None,
            writes: true,
        };
        let key = redeem_key(&entity.name);
        Some(QueryPlan {
            name: key.name().to_string(),
            key,
            read,
            caller: None,
            records: None,
        })
    }

    /// `<Entity>NotFound`, each field (typed `<Entity>.id`, which the
    /// checker holds it to) given `value`, the `id` looked for.
    pub(crate) fn not_found(
        &mut self,
        entity: &EntityModel,
        value: MissingValue,
    ) -> Option<MissingPlan> {
        let name = format!("{}NotFound", entity.name);
        let key = self.types.named(&name)?;
        let failure = self.types.failure_id(&key)?;
        let plan = self.types.failure(failure)?.clone();
        let fields = plan
            .fields
            .iter()
            .enumerate()
            .map(|(at, _)| (Some(at as u32), value.clone()))
            .collect();
        Some(MissingPlan { failure, fields })
    }
}

/// A statement written by `write` with `policy` among its `conditions`,
/// and without it, which a test's call without a caller runs; just the
/// one when policy lets anyone in.
pub(crate) fn both(
    write: &dyn Fn(&[String]) -> String,
    mut conditions: Vec<String>,
    policy: String,
) -> (String, Option<String>) {
    if policy == jadpo_sql::policy::ANYONE {
        return (write(&conditions), None);
    }
    let unpoliced = write(&conditions);
    conditions.push(policy);
    (write(&conditions), Some(unpoliced))
}

/// The statement of a read of exactly one record: `columns` where
/// `conditions` hold, then what `finish` adds (its order), with `policy`
/// selected as the last column, whose position comes back, rather than
/// tested, unless policy lets anyone in. A call without a caller runs the
/// same statement, so there is no text without policy.
fn granted(
    columns: &[String],
    entity: &EntityModel,
    conditions: Vec<String>,
    policy: String,
    finish: &dyn Fn(&mut String),
) -> (String, Option<String>, Option<u32>) {
    let mut sql = if policy == jadpo_sql::policy::ANYONE {
        text::select(columns, &entity.table, "")
    } else {
        text::select_granted(columns, &policy, &entity.table)
    };
    text::where_clause(&mut sql, &conditions, "");
    finish(&mut sql);
    let permitted =
        (policy != jadpo_sql::policy::ANYONE).then(|| u32::try_from(columns.len()).unwrap_or(0));
    (sql, None, permitted)
}

/// How the rows a statement of `entity` reading the fields `names` loads
/// are checked unchanged when a write follows an outside call (area 6,
/// "Outside calls hold no transaction"; chunk 7.4): only a statement that
/// reads the entity's `id` names its rows.
fn versions(entity: &EntityModel, names: &[String]) -> Option<RowVersions> {
    let id = names.iter().position(|name| name == "id")?;
    Some(RowVersions {
        table: entity.table.clone(),
        id: u32::try_from(id).ok()?,
        sql: text::row_versions(&entity.table),
    })
}

// --- columns -------------------------------------------------------------------

pub(crate) use jadpo_check::data::{field, sql_type as column_type};

/// Fields' column names: each its born name, which survives a rename.
pub(crate) fn borns(entity: &EntityModel, names: &[String]) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            if let Some((name, part)) = name.split_once(PART_COLUMN)
                && let Some(field) = field(entity, name)
            {
                let part: usize = part.parse().unwrap_or(0);
                return field
                    .columns()
                    .get(part)
                    .map_or_else(|| field.column.clone(), |(column, _)| column.clone());
            }
            match field(entity, name) {
                Some(field) => field
                    .columns()
                    .first()
                    .map_or_else(|| field.column.clone(), |(column, _)| column.clone()),
                None => name.to_string(),
            }
        })
        .collect()
}

/// Which query made a cursor: the first eight bytes of its key's digest,
/// so a cursor survives a rename of the query but not another query.
pub(crate) fn tag(key: &Key) -> u64 {
    let digest = blake3::hash(key.as_str().as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest.as_bytes()[..8]);
    u64::from_be_bytes(bytes)
}

/// The plan of every query and every entity's `get` that `keeps` keeps,
/// each by key: every one but in a deployable's plan (chunk 8.1o3).
pub(crate) fn plans(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &RefCell<Vec<TypeRef>>,
    keeps: &dyn Fn(&Key) -> bool,
) -> (
    Vec<QueryPlan>,
    Vec<EntityPlan>,
    Option<jadpo_std::http::IdentityPlan>,
    Vec<jadpo_std::outgoing::WebhooksPlan>,
) {
    let model = jadpo_check::data::data_model(db, project);
    let queries = jadpo_check::data::queries::query_models(db, project);
    let lookup = Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: Default::default(),
        provider_keys: Default::default(),
        retired: Default::default(),
        flag_stores: Default::default(),
        command_store: None,
        granting_entities: Default::default(),
        apart: Default::default(),
    };
    let mut query_plans: Vec<QueryPlan> = queries
        .queries
        .iter()
        .filter(|query| keeps(&query.key))
        .filter_map(|query| planner.query(query))
        .collect();
    query_plans.sort_by(|a, b| a.key.cmp(&b.key));
    let kept: Vec<&EntityModel> = model
        .entities
        .iter()
        .filter(|entity| {
            planner
                .types
                .named(&entity.name)
                .is_some_and(|key| keeps(&key))
        })
        .collect();
    let mut entity_plans: Vec<EntityPlan> = kept
        .into_iter()
        .filter_map(|entity| planner.entity(entity))
        .collect();
    entity_plans.sort_by(|a, b| a.key.cmp(&b.key));
    let identity = planner.identity(db, project);
    let webhooks = planner.webhooks(db, project);
    (query_plans, entity_plans, identity, webhooks)
}

/// The key a lookup's plan is numbered by among the queries (area 15,
/// "Looking up one person by email"; chunk 10.13b): `User.lookup:email`,
/// which no declared query can have.
pub fn lookup_key(entity: &str, field: &str) -> Key {
    Key::new(
        Kind::Query,
        &format!("{entity}.{}", jadpo_std::read::lookup_operation(field)),
    )
}

/// The key a redeem's plan is numbered by among the queries (area 9,
/// "Joining by an invitation"; chunk F3): `CompanyInvitation.redeem`,
/// which no declared query can have.
pub fn redeem_key(entity: &str) -> Key {
    Key::new(
        Kind::Query,
        &format!("{entity}.{}", jadpo_check::policy::invitations::REDEEM),
    )
}

/// The plan of each invitation entity's `redeem` in `wanted`, by entity,
/// as a query numbered by [`redeem_key`], so both executors run it as
/// they run a query.
pub(crate) fn redeem_plans(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &RefCell<Vec<TypeRef>>,
    wanted: &std::collections::BTreeSet<String>,
) -> Vec<QueryPlan> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: Default::default(),
        provider_keys: Default::default(),
        retired: Default::default(),
        flag_stores: Default::default(),
        command_store: None,
        granting_entities: Default::default(),
        apart: Default::default(),
    };
    wanted
        .iter()
        .filter_map(|entity| {
            let invitation = planner.access.invitation(entity)?.clone();
            planner.redeem(model.entity(entity)?, &invitation)
        })
        .collect()
}

/// The plan of each lookup in `wanted`, by entity and field, as a query
/// numbered by [`lookup_key`], so both executors run it as they run a
/// query.
pub(crate) fn lookup_plans(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &RefCell<Vec<TypeRef>>,
    wanted: &std::collections::BTreeSet<(String, String)>,
) -> Vec<QueryPlan> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: Default::default(),
        provider_keys: Default::default(),
        retired: Default::default(),
        flag_stores: Default::default(),
        command_store: None,
        granting_entities: Default::default(),
        apart: Default::default(),
    };
    wanted
        .iter()
        .filter_map(|(entity, field)| planner.lookup(model.entity(entity)?, field))
        .collect()
}

/// Every record of each entity in `wanted`, as a schedule over its records
/// reads them (area 12, "At times kept in records"; chunk SC1), by the
/// entity's name.
pub(crate) fn every_record_plans(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &RefCell<Vec<TypeRef>>,
    wanted: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeMap<String, ReadPlan> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: Default::default(),
        provider_keys: Default::default(),
        retired: Default::default(),
        flag_stores: Default::default(),
        command_store: None,
        granting_entities: Default::default(),
        apart: Default::default(),
    };
    wanted
        .iter()
        .filter_map(|entity| {
            let read = planner.every_record(model.entity(entity)?)?;
            Some((entity.clone(), read))
        })
        .collect()
}

/// The name each variant of an enum field's column is stored by, in
/// declared order, where any is other than its own (area 5, "What a
/// rename keeps"); empty when each is stored by its own.
pub(crate) fn stored_names(field: &FieldModel) -> Vec<String> {
    field
        .born_variants
        .iter()
        .flatten()
        .map(|(_, stored)| stored.clone())
        .collect()
}

/// The type a field's stored JSON is written and read as: its own, by the
/// names born with where any inside it was renamed (area 5, "What a rename
/// keeps").
pub(crate) fn stored_json(field: &FieldModel, ty: TypeRef) -> TypeRef {
    if field.json_renamed {
        crate::routes::with_born_names(ty)
    } else {
        ty
    }
}

/// How a page tells whether its reader is each of `people` (area 22, "Who
/// sees what"; chunk PG6): `entity`'s record by its `id`, held to the
/// grants of its `read:` that name that person and no other.
pub(crate) fn page_people(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &RefCell<Vec<TypeRef>>,
    entity: &str,
    people: &[&jadpo_check::journeys::Person],
) -> Option<Vec<jadpo_std::pages::PagePerson>> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = Lookup::new(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access: jadpo_check::policy::access(db, project),
        action: None,
        json,
        sign_in: Default::default(),
        provider_keys: Default::default(),
        retired: Default::default(),
        flag_stores: Default::default(),
        command_store: None,
        granting_entities: Default::default(),
        apart: Default::default(),
    };
    let entity = model.entity(entity)?;
    let granted = planner.grants(entity, jadpo_check::policy::Effect::Read);
    people
        .iter()
        .map(|person| {
            let mut grants: Vec<_> = granted
                .iter()
                .filter(|grant| person.is_named_by(grant))
                .cloned()
                .collect();
            // Someone the record's grants let in without naming, such as a
            // role `only:` keeps the page to among everyone signed in.
            if grants.is_empty() {
                let named = jadpo_check::policy::ActionGrants {
                    action: String::new(),
                    born: String::new(),
                    written: String::new(),
                    who: vec![person.who.clone()],
                    written_who: vec![person.written.clone()],
                };
                grants = named.on(entity, jadpo_check::policy::memberships(db, project));
            }
            Some(jadpo_std::pages::PagePerson {
                written: person.written.clone(),
                read: planner.hearing(entity, Some(&grants))?,
            })
        })
        .collect()
}

/// Every channel that checks (area 12, "Channels"; chunk WS2): its wire
/// name, its message type's number in the JSON table, and who may hear
/// it, a read of its key's record held to the record's `read:` grants or
/// to its line under `channels:`, or, without a key, its line's gate. The
/// subscriptions are the routes' ([`crate::routes::subscriptions`]).
pub(crate) fn channel_plans(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut Types,
    json: &RefCell<Vec<TypeRef>>,
) -> Vec<jadpo_std::channel::ChannelPlan> {
    use jadpo_std::channel::{ChannelPlan, Hears};
    let channels = jadpo_check::channels::analysis(db, project);
    if channels.channels.is_empty() {
        return Vec::new();
    }
    let model = jadpo_check::data::data_model(db, project);
    let lookup = Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let root = jadpo_check::policy::root_policy(db, project);
    let memberships = jadpo_check::policy::memberships(db, project);
    let mut planner = Planner {
        model,
        lookup: &lookup,
        types,
        access,
        action: None,
        json,
        sign_in: Default::default(),
        provider_keys: Default::default(),
        retired: Default::default(),
        flag_stores: Default::default(),
        command_store: None,
        granting_entities: Default::default(),
        apart: Default::default(),
    };
    let mut out = Vec::new();
    for facts in channels.channels.iter().filter(|facts| facts.sound) {
        let Some(key) = jadpo_check::graph::declaration_key(&lookup, &facts.name) else {
            continue;
        };
        let Some(message) = facts
            .message
            .as_ref()
            .and_then(|message| jadpo_check::graph::declaration_key(&lookup, message))
        else {
            continue;
        };
        let message = {
            let mut json = json.borrow_mut();
            let ty = TypeRef::Node(message);
            match json.iter().position(|known| *known == ty) {
                Some(at) => at,
                None => {
                    json.push(ty);
                    json.len() - 1
                }
            }
        };
        let line = root.channel(&facts.born);
        let hears = match &facts.key {
            Some(key) => match model.entity(key) {
                Some(entity) => {
                    let grants = line.map(|line| line.on(entity, memberships));
                    planner
                        .hearing(entity, grants.as_deref())
                        .map_or(Hears::Nobody, |read| Hears::Record(Box::new(read)))
                }
                None => Hears::Nobody,
            },
            None => match line {
                Some(line) => {
                    let system = line.who.contains(&jadpo_check::policy::ActionWho::System);
                    match line.gate(&[], memberships) {
                        jadpo_check::policy::LineGate::Anyone => {
                            Hears::Gate(jadpo_std::policy::Gate {
                                callers: jadpo_std::policy::Callers::Anyone,
                                system,
                                scopes: None,
                            })
                        }
                        gate => planner
                            .gate(&gate, system, None)
                            .map_or(Hears::Nobody, Hears::Gate),
                    }
                }
                None => Hears::Nobody,
            },
        };
        out.push(ChannelPlan {
            key: key.as_str().to_string(),
            name: facts.born.clone(),
            wire_name: facts.wire_name.clone(),
            message: u32::try_from(message).unwrap_or(u32::MAX),
            keyed: facts.key.is_some(),
            hears,
        });
    }
    out
}
