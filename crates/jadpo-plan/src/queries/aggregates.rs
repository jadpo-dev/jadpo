//! The one statement an aggregate query runs (area 6, "Counts, sums and
//! groups"; chunk 5.6c): a `SELECT` of each group and aggregate, the
//! query's conditions with the lifecycle's and policy's, `GROUP BY` the
//! groups, its order and its limit.
//!
//! Each aggregate gives what code working from the records gives:
//!
//! - `count()` is `count(*)`, a `bigint`.
//! - `sum` is PostgreSQL's exact `sum`, zero for no values, at the field's
//!   places for a decimal; a whole number, a duration and money's minor
//!   units are cast back to `bigint`, so a sum past 64 bits stops the
//!   read, as it is a defect in code. Money's currency is the one its type
//!   fixes, sent as a parameter.
//! - `min` and `max` are PostgreSQL's, text compared by code point
//!   (`COLLATE "C"`).
//! - `average` is `decimal.divide`'s SQL form (area 19) of the sum, at
//!   `scale:` places, by the count of values, `NULL` when there are none.
//! - A time bucket is its `temporal` operation's SQL form; an instant's,
//!   `temporal.bucket`, is TimescaleDB's `time_bucket` on a time-series
//!   entity (chunk TS2).
//!
//! With a `geo.` condition (area 20, "In an include or an aggregate";
//! chunk Q4) it sends two: the records first, found through the index and
//! each decided in Jadpo's own code, then the totals of those it kept,
//! `"id" = ANY($n)` beside the query's conditions.
//!
//! A group sorts in Jadpo's own order: text by code point, an enum's
//! variants in their declared order (`array_position` of the codes they
//! are stored as), the rest as PostgreSQL orders them.

use super::*;
use jadpo_check::data::queries::{AggregateKind, Entry, GroupKey, Grouping};
use jadpo_sql::aggregate;
use jadpo_sql::form::{self, Arg, Held};
use jadpo_std::read::Decided;
use jadpo_std::{Builtin, Op};

/// One entry's SQL: what the grouped rows select for it, each with the
/// name it is selected as; what the outer statement selects from those,
/// the first part's value what its first column becomes; the expression
/// it is grouped by, for a group; and how rows sort by it, of the grouped
/// rows' names.
struct Selected {
    inner: Vec<(String, String)>,
    outer: Vec<(String, String)>,
    column: Column,
    /// For a group by a field, and a field's `min` or `max`: a stored
    /// value of the field, held to its rules when read (chunk 5.9d). A
    /// count, a sum, an average and a bucket are worked out, and hold none.
    held: Option<FieldRules>,
    group: Option<String>,
    sort: String,
}

impl Planner<'_> {
    /// An aggregate query's plan.
    pub(super) fn aggregate(
        &mut self,
        query: &QueryModel,
        grouping: &Grouping,
    ) -> Option<QueryPlan> {
        let entity = self.model.entity(&query.entity)?;
        let store = entity.store.clone()?;
        let mut statement = Statement::default();
        let mut selected = Vec::new();
        for (name, entry) in &grouping.entries {
            selected.push(self.entry(&mut statement, entity, name, entry)?);
        }
        // A related record's lines are written with its policy and without
        // (chunk 10.11c).
        let super::Filter {
            lines: mut conditions,
            policed: related,
            open: related_open,
        } = self.filter(&mut statement, entity, &query.filter)?;
        let reach = Reach::of_query(query.include_erased, query.include_hidden);
        conditions.extend(self.access(&mut statement, entity, reach)?);
        let policy = self.policy(&mut statement, entity, Effect::Read, &Row::Table)?;
        // With `geo.` conditions (chunk Q4), the records are found first and
        // decided in code, and the totals count only those kept, by `id`.
        let decided = if jadpo_sql::condition::search_calls(&query.filter).is_empty() {
            None
        } else {
            let id = field(entity, "id")?;
            let kept = statement.param(Source::Kept, SqlType::Uuid.array());
            conditions.push(text::any(&id.born, &kept));
            Some(self.decided(query, entity, reach)?)
        };
        let limit = match &query.limit {
            Some(Bound::Literal(n)) => Some(n.to_string()),
            Some(Bound::Value(value)) => {
                let source = self.source(value)?;
                Some(statement.param(source, SqlType::Int8))
            }
            // `query` reads `every` as one more than the most first.
            Some(Bound::Every) => return None,
            None => None,
        };
        // The grouped rows' columns, then the outer statement's, each
        // entry's parts in turn, and where each entry's value starts.
        let inner: Vec<(String, String)> = selected
            .iter()
            .flat_map(|s| s.inner.iter().cloned())
            .collect();
        let mut rows: Vec<(String, String)> = Vec::new();
        let mut kinds: Vec<Column> = Vec::new();
        let mut held: Vec<Option<FieldRules>> = Vec::new();
        let mut starts: Vec<u32> = Vec::new();
        for entry in &selected {
            starts.push(u32::try_from(rows.len()).ok()?);
            for (at, part) in entry.outer.iter().enumerate() {
                rows.push(part.clone());
                kinds.push(if at == 0 {
                    entry.column.clone()
                } else {
                    Column::Part
                });
                held.push(if at == 0 { entry.held.clone() } else { None });
            }
        }
        let groups: Vec<String> = selected.iter().filter_map(|s| s.group.clone()).collect();
        let order: Vec<(String, bool)> = grouping
            .order
            .iter()
            .filter_map(|o| Some((selected.get(o.entry)?.sort.clone(), o.descending)))
            .collect();
        let write = |conditions: &[String]| {
            text::grouped(
                &inner,
                &entity.table,
                conditions,
                &groups,
                &rows,
                &order,
                limit.as_deref(),
            )
        };
        let (sql, unpoliced) =
            super::both_filtered(&write, conditions, related, related_open, policy);
        let mut fields = Vec::new();
        for (name, source) in &query.element.fields {
            let model::Source::Entry { at, .. } = source else {
                return None;
            };
            fields.push((name.clone(), Field::Column(*starts.get(*at)?)));
        }
        let caller = query
            .params
            .iter()
            .position(|(_, ty)| crate::holds_caller_ty(ty))
            .and_then(|at| u32::try_from(at).ok());
        Some(QueryPlan {
            key: query.key.clone(),
            name: query.name.clone(),
            caller,
            read: ReadPlan {
                store,
                settings: Vec::new(),
                cardinality: query.cardinality,
                select: Select {
                    sql,
                    unpoliced,
                    permitted: None,
                    params: statement.into_params(),
                    columns: kinds,
                    held,
                    record: Record {
                        ty: query.element.ty.clone(),
                        fields,
                    },
                    includes: Vec::new(),
                    // A group's rows name no record.
                    versions: None,
                    sensitive: None,
                    rules: Vec::new(),
                },
                page: None,
                missing: None,
                recheck: None,
                layer: false,
                decided,
                gate: self.query_gate(&query.name),
                redis: None,
                every: None,
                engine: None,
                writes: false,
            },
            records: None,
        })
    }

    /// The statement finding an aggregate query's records when it has
    /// `geo.` conditions, and what the code holds each to (chunk Q4): each
    /// record's `id` and the fields the conditions test, under every
    /// condition, the lifecycle's and policy's, the `geo.` tests searching
    /// their index a millimetre wide, as a query's do.
    fn decided(
        &mut self,
        query: &QueryModel,
        entity: &EntityModel,
        reach: Reach,
    ) -> Option<Decided> {
        let mut statement = Statement::default();
        let mut columns = Columns::default();
        let id = field(entity, "id")?;
        let id_at = columns.add(&id.name, self.column(entity, id)?);
        let mut checks = Vec::new();
        for call in jadpo_sql::condition::search_calls(&query.filter) {
            let tested = field(entity, &call.field)?;
            let column = columns.add(&tested.name, self.column(entity, tested)?);
            checks.push(self.check(call, column)?);
        }
        // Deciding reads each record's tested fields, so a sensitive one
        // is an access record of each, as a list of them would be.
        let sensitive = self.sensitive_read(entity, &mut columns, false);
        let super::Filter {
            lines: mut conditions,
            policed: related,
            open: related_open,
        } = self.filter(&mut statement, entity, &query.filter)?;
        conditions.extend(self.access(&mut statement, entity, reach)?);
        let policy = self.policy(&mut statement, entity, Effect::Read, &Row::Table)?;
        let names = borns(entity, &columns.names);
        let write = |conditions: &[String]| {
            let mut sql = text::select(&names, &entity.table, "");
            text::where_clause(&mut sql, conditions, "");
            sql
        };
        let (sql, unpoliced) =
            super::both_filtered(&write, conditions, related, related_open, policy);
        let held = self.rules_held(entity, &columns.names, &columns.kinds);
        Some(Decided {
            select: Select {
                sql,
                unpoliced,
                permitted: None,
                params: statement.into_params(),
                columns: columns.kinds,
                held,
                record: Record {
                    ty: entity.name.clone(),
                    fields: Vec::new(),
                },
                includes: Vec::new(),
                versions: None,
                sensitive,
                rules: Vec::new(),
            },
            recheck: Recheck {
                checks,
                order: None,
                limit: None,
            },
            id: id_at,
        })
    }

    /// One group's or aggregate's SQL.
    fn entry(
        &mut self,
        statement: &mut Statement,
        entity: &EntityModel,
        name: &str,
        entry: &Entry,
    ) -> Option<Selected> {
        let alias = jadpo_sql::ident(name);
        let field = match entry.field() {
            Some(field_name) => Some(field(entity, field_name)?),
            None => None,
        };
        let column = field.map(|f| jadpo_sql::ident(&f.column));
        // Most entries are one expression, selected by name and passed
        // out as it is.
        let one = |expr: String, kind: Column, group: bool| Selected {
            inner: vec![(expr.clone(), name.to_string())],
            outer: vec![(alias.clone(), name.to_string())],
            column: kind,
            held: None,
            group: group.then_some(expr),
            sort: alias.clone(),
        };
        Some(match entry {
            Entry::Group(GroupKey::Field(_)) => {
                let (field, column) = (field?, column?);
                let kind = self.column(entity, field)?;
                let sort = match &kind {
                    Column::Text => aggregate::text_order(&alias),
                    Column::Enum {
                        ty,
                        variants,
                        stored,
                    } => {
                        let codes: Vec<&str> = if stored.is_empty() {
                            variants
                                .iter()
                                .map(|variant| jadpo_std::standard::stored_variant(ty, variant))
                                .collect()
                        } else {
                            stored.iter().map(String::as_str).collect()
                        };
                        aggregate::enum_order(&alias, &codes)
                    }
                    _ => alias.clone(),
                };
                let held =
                    (!matches!(kind, Column::Json(_))).then(|| self.held_field(entity, field));
                Selected {
                    sort,
                    held,
                    ..one(column, kind, true)
                }
            }
            // An instant's span (chunk TS2): TimescaleDB's `time_bucket` on
            // a time-series entity's hypertable, `date_bin` on any other
            // table, both from the runtime's origin.
            Entry::Group(GroupKey::Bucket {
                every: Some(every), ..
            }) => {
                let column = column?;
                let start = match &entity.time_series {
                    Some(_) => form::time_bucket(&column, *every)?,
                    None => form::operation(
                        Op::TemporalBucket,
                        &[
                            Arg::Value(&column, Held::Builtin(Builtin::Instant)),
                            Arg::Duration(*every),
                        ],
                    )?
                    .value()?
                    .to_string(),
                };
                one(start, Column::Instant, true)
            }
            Entry::Group(GroupKey::Bucket { op, .. }) => {
                let (field, column) = (field?, column?);
                let builtin = field.builtin.unwrap_or(Builtin::CalendarDate);
                let form = form::operation(*op, &[Arg::Value(&column, Held::Builtin(builtin))])?;
                one(form.value()?.to_string(), Column::Int, true)
            }
            Entry::Aggregate {
                kind: AggregateKind::Count,
                ..
            } => one(aggregate::count(), Column::Int, false),
            Entry::Aggregate {
                kind: AggregateKind::Sum,
                ..
            } => {
                let (field, column) = (field?, column?);
                let kind = self.column(entity, field)?;
                match &kind {
                    Column::Int | Column::Duration => {
                        one(aggregate::sum_whole(&column), kind, false)
                    }
                    Column::Decimal => one(
                        aggregate::sum_at(&column, field.scale.unwrap_or(0)),
                        kind,
                        false,
                    ),
                    Column::Quantity(quantity) => {
                        one(aggregate::sum_at(&column, quantity.scale()), kind, false)
                    }
                    // Money: its minor units added up, and the currency its
                    // type fixes.
                    Column::Compound { .. } => {
                        let (_, code) = field.fixed.iter().find(|(part, _)| *part == "currency")?;
                        let amount = jadpo_sql::ident(&field.columns().first()?.0);
                        let currency = statement.stored(jadpo_std::SqlValue::Text(code.clone()))?;
                        let part = format!("{name}_currency");
                        Selected {
                            inner: vec![
                                (aggregate::sum_whole(&amount), name.to_string()),
                                (aggregate::as_text(&currency), part.clone()),
                            ],
                            outer: vec![
                                (alias.clone(), name.to_string()),
                                (jadpo_sql::ident(&part), part),
                            ],
                            column: Column::Compound {
                                ty: "Money".to_string(),
                                may_be_none: false,
                            },
                            held: None,
                            group: None,
                            sort: alias.clone(),
                        }
                    }
                    _ => return None,
                }
            }
            Entry::Aggregate {
                kind: kind @ (AggregateKind::Min | AggregateKind::Max),
                ..
            } => {
                let (field, column) = (field?, column?);
                let read = self.column(entity, field)?;
                let max = *kind == AggregateKind::Max;
                let text = read == Column::Text;
                let held =
                    (!matches!(read, Column::Json(_))).then(|| self.held_field(entity, field));
                Selected {
                    held,
                    ..one(aggregate::extreme(&column, max, text), read, false)
                }
            }
            // The sum at `scale:` places and how many values there are,
            // grouped; outside, `decimal.divide`'s form of the one by the
            // other, `NULL` when there are no values, so it never divides
            // by zero.
            Entry::Aggregate {
                kind: AggregateKind::Average { scale, rounding },
                ..
            } => {
                let column = column?;
                let (sum, count) = (format!("{name}_sum"), format!("{name}_count"));
                let dividend = jadpo_sql::ident(&sum);
                let divisor = aggregate::nonzero(&count);
                let form = form::operation(
                    Op::DecimalDivide,
                    &[
                        Arg::Value(&dividend, Held::Builtin(Builtin::Decimal)),
                        Arg::Value(&divisor, Held::Builtin(Builtin::Int)),
                        Arg::Rounding(*rounding),
                    ],
                )?;
                Selected {
                    inner: vec![
                        (aggregate::sum_rounded(&column, *scale), sum),
                        (aggregate::count_of(&column), count),
                    ],
                    outer: vec![(form.value()?.to_string(), name.to_string())],
                    column: Column::Decimal,
                    held: None,
                    group: None,
                    sort: alias.clone(),
                }
            }
        })
    }
}

/// The codes an enum's column holds, in its declared order: what it
/// sorts by in a query's `order:` and in a group (area 6).
pub(crate) fn enum_codes(kind: &Column) -> Option<Vec<String>> {
    let Column::Enum {
        ty,
        variants,
        stored,
    } = kind
    else {
        return None;
    };
    Some(if stored.is_empty() {
        variants
            .iter()
            .map(|variant| jadpo_std::standard::stored_variant(ty, variant).to_string())
            .collect()
    } else {
        stored.clone()
    })
}
