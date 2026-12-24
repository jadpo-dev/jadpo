//! Caches in the plan (area 5, "Caches" and "What a change clears";
//! chunks Q9, Q9b and Q15): each route's display read of a query with
//! `cache:`, with the entities its statements read and how its own
//! entity's entries are kept apart, or of one record by `id` through its
//! entity's record cache, and what each committed change clears.
//!
//! An entity's statements name its table as an identifier
//! (`jadpo_sql::ident`), so the entities a read depends on are those whose
//! table any of its statements names: its own, an include's, and each one
//! its policy reads. A query's own entity's entries are kept apart by the
//! fields its `where:` compares with `==` to an argument, else by the
//! tenants its caller belongs to, unless its statements read the entity's
//! table again ([`kept_apart`]); a record cache's copies by `id`. A write
//! changes its own entity, by the values it held and holds where entries
//! are kept apart; a delete every entity referring to one of its records
//! too, which its references' `on_delete:` may change in turn, whole; and
//! an erasure everything every cache holds.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_check::data::queries::{QueryModel, Source as QuerySource};
use jadpo_check::data::{DataModel, EntityModel, FieldModel};
use jadpo_check::policy::{Access, Effect};
use jadpo_db::{Db, Project};
use jadpo_sql::condition::{Compare, Condition, Value as ConditionValue};
use jadpo_sql::statement as text;
use jadpo_std::caches::{
    Apart, By, Clear, ClearApart, KeptField, RecordRead, RouteCache, whole_tag,
};
use jadpo_std::policy::CallerPart;
use jadpo_std::read::{
    Cardinality, Column, Field, Param, ReadPlan, Record, Select, Source, SqlType,
};
use jadpo_std::redis::Element;
use jadpo_std::write::{PurgePlan, WriteOp, WritePlan};

use crate::queries::{Columns, Planner, QueryPlan, Reach, Statement, borns};

/// The application's entities' tables, and what refers to each.
pub(crate) struct Tables {
    /// Each entity's name and its table as a statement names it.
    tables: Vec<(String, String)>,
    /// Each entity's name, with the entities whose references point at it.
    referrers: BTreeMap<String, BTreeSet<String>>,
    /// Each entity whose records a total counts, with the entities the
    /// totals are kept on (area 5, "Totals the runtime keeps"; chunk Q17):
    /// the database moves those as it changes these.
    totalled: BTreeMap<String, BTreeSet<String>>,
}

impl Tables {
    pub(crate) fn of(db: &dyn Db, project: Project) -> Tables {
        let model = jadpo_check::data::data_model(db, project);
        let mut referrers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for entity in &model.entities {
            for field in &entity.fields {
                if let Some(reference) = &field.reference {
                    referrers
                        .entry(reference.target.clone())
                        .or_default()
                        .insert(entity.name.clone());
                }
            }
        }
        let mut totalled: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for total in jadpo_check::data::totals::totals(db, project).iter() {
            totalled
                .entry(total.counted.clone())
                .or_default()
                .insert(total.entity.clone());
        }
        Tables {
            tables: model
                .entities
                .iter()
                .map(|entity| (entity.name.clone(), jadpo_sql::ident(&entity.table)))
                .collect(),
            referrers,
            totalled,
        }
    }

    /// The entities whose totals the database moves as it changes records
    /// of `changed`, and of those, to the end (chunk Q17).
    fn totals_of(&self, changed: &BTreeSet<String>) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        let mut pending: Vec<&String> = changed.iter().collect();
        while let Some(entity) = pending.pop() {
            for kept in self.totalled.get(entity).into_iter().flatten() {
                if out.insert(kept.clone()) {
                    pending.push(kept);
                }
            }
        }
        out
    }

    /// The entities whose tables `statements` name, in name order.
    fn named_in<'s>(&self, statements: impl IntoIterator<Item = &'s str>) -> BTreeSet<String> {
        let statements: Vec<&str> = statements.into_iter().collect();
        self.tables
            .iter()
            .filter(|(_, table)| statements.iter().any(|sql| sql.contains(table.as_str())))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// `entities` with every entity referring to one of them, and to
    /// those, to the end.
    fn with_referrers(&self, mut entities: BTreeSet<String>) -> BTreeSet<String> {
        let mut pending: Vec<String> = entities.iter().cloned().collect();
        while let Some(entity) = pending.pop() {
            for referrer in self.referrers.get(&entity).into_iter().flatten() {
                if entities.insert(referrer.clone()) {
                    pending.push(referrer.clone());
                }
            }
        }
        entities
    }

    /// The entities `read` depends on.
    pub(crate) fn read_by(&self, read: &ReadPlan) -> Vec<String> {
        self.named_in(read.statements()).into_iter().collect()
    }

    /// Whether `read` reads `entity`'s table anywhere but the one `FROM`
    /// of its own statement, with policy and without: through an include,
    /// a related record, a policy's subquery or a first read of its own
    /// (chunk Q15). Then a change to any record of the entity may change
    /// what it gives, and its entries aren't kept apart.
    fn reads_again(&self, read: &ReadPlan, entity: &str) -> bool {
        let Some((_, table)) = self.tables.iter().find(|(name, _)| name == entity) else {
            return true;
        };
        let reads = |sql: &str| {
            sql.matches(&format!("FROM {table}")).count()
                + sql.matches(&format!("JOIN {table}")).count()
        };
        fn others<'s>(select: &'s Select, out: &mut Vec<&'s str>) {
            for include in &select.includes {
                out.push(&include.select.sql);
                out.extend(include.select.unpoliced.as_deref());
                others(&include.select, out);
            }
        }
        let mut elsewhere: Vec<&str> = Vec::new();
        others(&read.select, &mut elsewhere);
        if let Some(decided) = &read.decided {
            elsewhere.push(&decided.select.sql);
            elsewhere.extend(decided.select.unpoliced.as_deref());
            others(&decided.select, &mut elsewhere);
        }
        reads(&read.select.sql) != 1
            || read
                .select
                .unpoliced
                .as_deref()
                .is_some_and(|sql| reads(sql) != 1)
            || elsewhere.iter().any(|sql| reads(sql) > 0)
    }
}

/// How a cached query's entries of its own entity are kept apart, as its
/// model and its entity's policy say (area 5, "What a change clears";
/// chunk Q15).
pub(crate) struct KeptApart {
    /// The fields, by the names their columns were born with, in name
    /// order.
    pub(crate) fields: Vec<String>,
    pub(crate) by: KeptBy,
}

pub(crate) enum KeptBy {
    /// Each field's value from an argument, as the statement binds it.
    Arguments(Vec<Param>),
    /// The tenants the caller belongs to, its one field the tenancy
    /// reference.
    Tenants,
}

/// The type a value compared with `field` is sent as, when an entry can
/// be kept apart by it (chunk Q15): a field held whole in one column of
/// its own type, an id or a reference, text, an enum stored by its own
/// names, a whole number or a duration, or `Bool`, whose values the
/// database holds equal exactly when their bytes are, so a write's value
/// and a read's argument make one tag. Anything else, a decimal, a time,
/// a value held as JSON or in several columns, sealed or renamed, keeps
/// nothing apart.
fn keeps_apart(field: &FieldModel) -> Option<SqlType> {
    if field.sealed.is_some()
        || field.json.is_some()
        || field.compound.is_some()
        || field.born_variants.is_some()
        || field.file.is_some()
        || field.geometry.is_some()
    {
        return None;
    }
    let column = field.column();
    if column.kept != jadpo_sql::Kept::One || column.variants.is_some() {
        return None;
    }
    let ty = column.ty?.param();
    matches!(
        ty,
        SqlType::Uuid | SqlType::Text | SqlType::Int8 | SqlType::Bool
    )
    .then_some(ty)
}

/// How `query`'s entries are kept apart, by its model alone: by each
/// field of its own entity a `where:` line, or a part of one joined with
/// `and`, compares with `==` to an argument; with none, on a tenant's
/// records, by the tenants its caller belongs to. `None` when nothing
/// keeps them apart: a line with `in`, `or`, `not` or any other test, a
/// `where_present:` line, a field nothing can be kept apart by
/// ([`keeps_apart`]), or an entity every tenant shares.
pub(crate) fn kept_apart(
    model: &DataModel,
    access: &Access,
    query: &QueryModel,
) -> Option<KeptApart> {
    let entity = model.entity(&query.entity)?;
    if entity.redis {
        return None;
    }
    fn equal(condition: &Condition, out: &mut Vec<(String, u32, Vec<String>)>) {
        match condition {
            Condition::Compare {
                field,
                op: Compare::Equal,
                value: ConditionValue::Param { index, path },
            } => out.push((field.clone(), *index, path.clone())),
            Condition::And(all) => all.iter().for_each(|part| equal(part, out)),
            _ => {}
        }
    }
    let mut lines = Vec::new();
    for line in &query.filter {
        equal(line, &mut lines);
    }
    // By column, the first line on a field: two lines on one field with
    // different values find nothing whatever is written.
    let mut by: BTreeMap<String, Param> = BTreeMap::new();
    for (name, index, path) in lines {
        let Some(field) = entity.fields.iter().find(|field| field.name == name) else {
            continue;
        };
        let Some(ty) = keeps_apart(field) else {
            continue;
        };
        by.entry(field.column.clone()).or_insert(Param {
            source: Source::Arg { index, path },
            ty,
        });
    }
    if !by.is_empty() {
        return Some(KeptApart {
            fields: by.keys().cloned().collect(),
            by: KeptBy::Arguments(by.into_values().collect()),
        });
    }
    let tenancy = access.entity(&entity.name)?.tenancy.as_ref()?;
    let field = entity
        .fields
        .iter()
        .find(|field| field.name == tenancy.via)?;
    (keeps_apart(field)? == SqlType::Uuid).then(|| KeptApart {
        fields: vec![field.column.clone()],
        by: KeptBy::Tenants,
    })
}

/// The read that finds the tenants the caller belongs to, for `entity`'s
/// entries kept apart by tenant (chunk Q15): each tenant any of the
/// application's tenant memberships names the caller's user in, hidden or
/// not, whatever its role, as `id`s of the tenant entity. Policy lets a
/// caller read a tenant's records only where they hold one, so a record
/// of any other tenant is never in their entry. `None` when a membership
/// is kept in another store.
fn tenants_read(model: &DataModel, access: &Access, entity: &EntityModel) -> Option<ReadPlan> {
    let tenancy = access.entity(&entity.name)?.tenancy.as_ref()?;
    let store = entity.store.clone()?;
    let mut parts = Vec::new();
    for name in &access.root.tenant_memberships {
        let held = access.membership(name)?;
        let membership = model.entity(&held.entity)?;
        if membership.store.as_deref() != Some(store.as_str()) {
            return None;
        }
        let column = |name: &str| {
            membership
                .fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| field.column.clone())
        };
        let scope = column(held.scope.as_deref()?)?;
        let member = column(&held.member)?;
        parts.push((membership.table.clone(), scope, member));
    }
    if parts.is_empty() {
        return None;
    }
    let parts: Vec<(&str, &str, &str)> = parts
        .iter()
        .map(|(table, scope, member)| (table.as_str(), scope.as_str(), member.as_str()))
        .collect();
    Some(ReadPlan {
        store,
        settings: Vec::new(),
        cardinality: Cardinality::List,
        select: Select {
            sql: text::tenants_of(&parts),
            unpoliced: None,
            permitted: None,
            params: vec![Param {
                source: Source::Caller(CallerPart::User),
                ty: SqlType::Uuid,
            }],
            columns: vec![Column::Uuid],
            held: vec![None],
            record: Record {
                ty: tenancy.entity.clone(),
                fields: vec![("id".to_string(), Field::Column(0))],
            },
            includes: Vec::new(),
            versions: None,
            sensitive: None,
            rules: Vec::new(),
        },
        page: None,
        missing: None,
        recheck: None,
        layer: false,
        decided: None,
        gate: None,
        redis: None,
        every: None,
        engine: None,
        writes: false,
    })
}

/// Each entity's fields a cache keeps its entries apart by, by the names
/// their columns were born with, in name order: those of every query with
/// `cache:` and `id` for a record cache, whose values each write of the
/// entity gives back (chunk Q15). As the queries' models say, before their
/// statements are looked at, so a write gives back every value a read may
/// keep its entries apart by.
pub(crate) fn apart_columns(db: &dyn Db, project: Project) -> BTreeMap<String, Vec<String>> {
    let model = jadpo_check::data::data_model(db, project);
    let access = jadpo_check::policy::access(db, project);
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for query in &jadpo_check::data::queries::query_models(db, project).queries {
        if jadpo_check::caches::query_cache(db, project, &query.name).is_none() {
            continue;
        }
        if let Some(kept) = kept_apart(model, access, query) {
            out.entry(query.entity.clone())
                .or_default()
                .extend(kept.fields);
        }
    }
    for entity in jadpo_check::data::entity_names(db, project) {
        if jadpo_check::caches::record_cache(db, project, entity).is_some() {
            out.entry(entity.clone())
                .or_default()
                .insert("id".to_string());
        }
    }
    out.into_iter()
        .map(|(entity, fields)| (entity, fields.into_iter().collect()))
        .collect()
}

/// The cache a route's display read of `query` keeps: the query's own,
/// when it says `cache:` and reads no sensitive field, whose every read is
/// recorded; else its entity's record cache, when the query finds one
/// record by `id` and gives only what that keeps.
pub(crate) fn route_cache(
    db: &dyn Db,
    project: Project,
    tables: &Tables,
    query: &QueryPlan,
) -> Option<RouteCache> {
    let Some(cache) = jadpo_check::caches::query_cache(db, project, &query.name) else {
        let records = query.records.as_deref()?;
        let cache = jadpo_check::caches::record_cache(db, project, &records.entity)?;
        // What a copy is read with and holds: every query of the entity
        // shares its copies, and a build that keeps records differently
        // reads none of an earlier one's.
        let digest =
            blake3::hash(format!("{:?}", (&records.fill, &records.fields)).as_bytes()).to_hex();
        return Some(RouteCache {
            key: format!(
                "{} records {}",
                records.entity,
                digest.get(..32).unwrap_or(digest.as_str())
            ),
            records: Some(Box::new(records.clone())),
            ..record_cache(tables, &records.entity, &records.fill, &cache)
        });
    };
    if query.read.reads_sensitive() {
        return None;
    }
    // The read plan's every part, statements and codecs alike: a build that
    // reads differently keeps its entries apart.
    let digest = blake3::hash(format!("{:?}", query.read).as_bytes()).to_hex();
    let mut tags = tables.read_by(&query.read);
    let apart = query_apart(db, project, tables, query);
    if let Some(apart) = &apart {
        tags.retain(|tag| *tag != apart.entity);
    }
    Some(RouteCache {
        store: cache.store,
        keep_ms: cache.keep_ms,
        tags,
        key: format!(
            "{} {}",
            query.key.as_str(),
            digest.get(..32).unwrap_or(digest.as_str())
        ),
        records: None,
        apart: apart.map(Box::new),
    })
}

/// How `query`'s cached entries of its own entity are kept apart (chunk
/// Q15): as [`kept_apart`] says, when its statements read the entity's
/// table only in their own `FROM`, and, kept apart by tenant, when its
/// statement holds the tenancy policy compiles into it.
fn query_apart(db: &dyn Db, project: Project, tables: &Tables, query: &QueryPlan) -> Option<Apart> {
    let model = jadpo_check::data::data_model(db, project);
    let access = jadpo_check::policy::access(db, project);
    let name = jadpo_check::lookups::Name::new(db, query.name.clone());
    let queried = jadpo_check::data::queries::query_model(db, project, name).clone()?;
    let kept = kept_apart(model, access, &queried)?;
    if tables.reads_again(&query.read, &queried.entity) {
        return None;
    }
    let by = match kept.by {
        KeptBy::Arguments(params) => By::Arguments(params),
        KeptBy::Tenants => {
            query.read.select.unpoliced.as_ref()?;
            let entity = model.entity(&queried.entity)?;
            By::Tenants(Box::new(tenants_read(model, access, entity)?))
        }
    };
    Some(Apart {
        entity: queried.entity.clone(),
        fields: kept.fields,
        by,
    })
}

/// Entity `entity`'s record cache `cache`, whose copies `fill` reads:
/// kept apart by `id`, and cleared whole by a change to anything else
/// `fill` reads, or by any change to the entity when it reads the
/// entity's table again.
fn record_cache(
    tables: &Tables,
    entity: &str,
    fill: &ReadPlan,
    cache: &jadpo_check::caches::RecordCache,
) -> RouteCache {
    let mut tags = tables.read_by(fill);
    let apart = (!tables.reads_again(fill, entity)).then(|| Apart {
        entity: entity.to_string(),
        fields: vec!["id".to_string()],
        by: By::Record,
    });
    if apart.is_some() {
        tags.retain(|tag| tag != entity);
    } else if !tags.iter().any(|tag| tag == entity) {
        tags.push(entity.to_string());
        tags.sort();
    }
    RouteCache {
        store: cache.store.clone(),
        keep_ms: cache.keep_ms,
        tags,
        key: String::new(),
        records: None,
        apart: apart.map(Box::new),
    }
}

/// Every entity's record cache, whether or not a route reads it, since
/// each write of the entity clears it.
pub(crate) fn record_caches(
    db: &dyn Db,
    project: Project,
    tables: &Tables,
    queries: &[QueryPlan],
) -> Vec<RouteCache> {
    jadpo_check::data::entity_names(db, project)
        .iter()
        .filter_map(|entity| {
            let cache = jadpo_check::caches::record_cache(db, project, entity)?;
            // Its copies are filled by any query's read of one record, all
            // alike; an entity no route reads one record of is kept apart
            // by `id` as every other.
            let fill = queries
                .iter()
                .filter_map(|query| query.records.as_deref())
                .find(|records| records.entity == *entity)
                .map(|records| &records.fill);
            Some(match fill {
                Some(fill) => record_cache(tables, entity, fill, &cache),
                None => RouteCache {
                    store: cache.store.clone(),
                    keep_ms: cache.keep_ms,
                    tags: Vec::new(),
                    key: String::new(),
                    records: None,
                    apart: Some(Box::new(Apart {
                        entity: entity.clone(),
                        fields: vec!["id".to_string()],
                        by: By::Record,
                    })),
                },
            })
        })
        .collect()
}

/// Each query's cache a route's display read of it keeps, by the query's
/// name, in the plan's order: what the query report says each is kept
/// apart by (area 14, "The `build/` folder"; chunk Q15).
pub fn query_caches(
    db: &dyn Db,
    project: Project,
    plan: &crate::Plan,
) -> Vec<(String, RouteCache)> {
    let tables = Tables::of(db, project);
    plan.queries()
        .iter()
        .filter_map(|query| {
            route_cache(db, project, &tables, query).map(|cache| (query.name.clone(), cache))
        })
        .collect()
}

impl Planner<'_> {
    /// How a route's display read of `query`, a query of `entity`, is
    /// served from the entity's record cache, when it is (area 5, "A record
    /// cache"; chunk Q9b): the `id` it looks for, the fields a copy keeps,
    /// the entity's `read:` grants as a record read whole is tested, what
    /// the record becomes, and the read that fills a copy.
    pub(crate) fn record_read(
        &mut self,
        query: &QueryModel,
        entity: &EntityModel,
    ) -> Option<RecordRead> {
        let (db, project) = (self.lookup.db(), self.lookup.project());
        let (cache, value) = jadpo_check::caches::record_lookup(db, project, query)?;
        let id = self.redis_given(entity, "id", value)?;
        let element = Element::Picked {
            ty: query.element.ty.clone(),
            fields: query
                .element
                .fields
                .iter()
                .map(|(name, source)| match source {
                    QuerySource::Column(from) => Some((name.clone(), from.clone())),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?,
        };
        let mut fields = Vec::new();
        for name in &cache.kept {
            let keyed = self.keyed(entity, name)?;
            fields.push(KeptField {
                field: keyed.field,
                born: keyed.born,
                codec: keyed.codec,
            });
        }
        let fill = self.record_fill(entity, &cache.kept)?;
        Some(RecordRead {
            entity: entity.name.clone(),
            id,
            fields,
            grants: self.record_grants(entity, Effect::Read),
            element,
            fill: Box::new(fill),
        })
    }

    /// The read that fills a copy of one of `entity`'s records: its fields
    /// `kept`, by `id`, its one argument, as `visible:` lets reads see it,
    /// with no policy, which each read of the copy applies.
    fn record_fill(&mut self, entity: &EntityModel, kept: &[String]) -> Option<ReadPlan> {
        let store = entity.store.clone()?;
        let mut columns = Columns::default();
        let mut fields = Vec::new();
        for field in entity
            .fields
            .iter()
            .filter(|field| kept.contains(&field.name))
        {
            let kind = self.column(entity, field)?;
            let at = columns.add(&field.name, kind);
            fields.push((field.name.clone(), Field::Column(at)));
        }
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
        let mut sql = text::select(&borns(entity, &columns.names), &entity.table, "");
        text::where_clause(&mut sql, &conditions, "");
        let held = self.rules_held(entity, &columns.names, &columns.kinds);
        Some(ReadPlan {
            store,
            settings: Vec::new(),
            cardinality: Cardinality::Optional,
            select: Select {
                sql,
                unpoliced: None,
                permitted: None,
                params: statement.into_params(),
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
            missing: None,
            recheck: None,
            layer: false,
            decided: None,
            gate: None,
            redis: None,
            every: None,
            engine: None,
            writes: false,
        })
    }
}

/// What one cache store's caches read.
#[derive(Default)]
struct Read {
    /// The entities whose every change clears an entry: its own when its
    /// entries aren't kept apart, its includes', its policy's.
    whole: BTreeSet<String>,
    /// For each entity whose entries are kept apart, each set of fields
    /// they are kept apart by.
    apart: BTreeMap<String, BTreeSet<Vec<String>>>,
}

impl Read {
    fn reads(&self, entity: &str) -> bool {
        self.whole.contains(entity) || self.apart.contains_key(entity)
    }

    /// The tags a change to `entity` the runtime can't see record by
    /// record clears: its own, and its whole when its entries are kept
    /// apart, moving its own without its covered tags.
    fn whole_of(&self, entity: &str, tags: &mut Vec<String>) {
        if self.reads(entity) {
            tags.push(entity.to_string());
        }
        if self.apart.contains_key(entity) {
            tags.push(whole_tag(entity));
        }
    }
}

/// What the application's caches read: each cache's entities, by store.
pub(crate) struct Caching<'t> {
    tables: &'t Tables,
    by_store: BTreeMap<String, Read>,
    longest: Option<u64>,
}

impl<'t> Caching<'t> {
    /// From every cache the application keeps.
    pub(crate) fn of(
        tables: &'t Tables,
        caches: impl IntoIterator<Item = RouteCache>,
    ) -> Caching<'t> {
        let mut by_store: BTreeMap<String, Read> = BTreeMap::new();
        let mut longest = None;
        for cache in caches {
            let read = by_store.entry(cache.store.clone()).or_default();
            read.whole.extend(cache.tags.iter().cloned());
            if let Some(apart) = &cache.apart {
                read.apart
                    .entry(apart.entity.clone())
                    .or_default()
                    .insert(apart.fields.clone());
            }
            longest = longest.max(Some(cache.keep_ms));
        }
        Caching {
            tables,
            by_store,
            longest,
        }
    }

    /// The longest `keep:` of any cache: how long a write's revision
    /// cookie lasts; `None` with no cache.
    pub(crate) fn longest_keep(&self) -> Option<u64> {
        self.longest
    }

    /// Everything every cache holds: what an erasure clears.
    pub(crate) fn everything(&self) -> Vec<Clear> {
        self.by_store
            .iter()
            .map(|(store, read)| {
                let mut tags: Vec<String> = read.whole.iter().cloned().collect();
                for entity in read.apart.keys() {
                    read.whole_of(entity, &mut tags);
                }
                tags.sort();
                tags.dedup();
                Clear {
                    store: store.clone(),
                    tags,
                    apart: Vec::new(),
                }
            })
            .collect()
    }

    /// What `write` clears once it commits (area 5, "What a change
    /// clears"; chunk Q15): its own entity's entries read whole, and,
    /// where they are kept apart, those of the values it held and holds,
    /// which its statement gives back, moving the fields' covered tags
    /// with the entity's own, or its entity's whole when the statement
    /// doesn't give one back; and for a delete, each entity its cascade
    /// may reach, whole, since the database changes those itself. The
    /// other tables a statement names it only reads, in its policy or to
    /// keep a reference inside its tenant, and changes none of: clearing
    /// them would clear every tenant's entries at each tenant's change,
    /// since every statement on a tenant's records reads memberships.
    pub(crate) fn of_write(&self, write: &WritePlan) -> Vec<Clear> {
        if self.by_store.is_empty() {
            return Vec::new();
        }
        if !write.erased.is_empty() {
            return self.everything();
        }
        let own = write.entity.as_str();
        let mut reached: BTreeSet<String> = if write.op == WriteOp::Delete {
            let mut reached = self
                .tables
                .with_referrers(BTreeSet::from([own.to_string()]));
            reached.remove(own);
            reached
        } else {
            BTreeSet::new()
        };
        // The records whose totals count what it changes, and what its
        // cascade does, whole: the database moves their totals itself
        // (chunk Q17).
        let mut changed = reached.clone();
        changed.insert(own.to_string());
        for kept in self.tables.totals_of(&changed) {
            if kept != own {
                reached.insert(kept);
            }
        }
        self.by_store
            .iter()
            .filter_map(|(store, read)| {
                let mut tags: Vec<String> = Vec::new();
                let mut apart: Vec<ClearApart> = Vec::new();
                if read.reads(own) {
                    tags.push(own.to_string());
                    if let Some(sets) = read.apart.get(own) {
                        if sets.iter().all(|fields| gives_back(write, fields)) {
                            apart.extend(sets.iter().map(|fields| ClearApart {
                                entity: own.to_string(),
                                fields: fields.clone(),
                            }));
                        } else {
                            tags.push(whole_tag(own));
                        }
                    }
                }
                for entity in &reached {
                    read.whole_of(entity, &mut tags);
                }
                tags.sort();
                tags.dedup();
                (!tags.is_empty() || !apart.is_empty()).then(|| Clear {
                    store: store.clone(),
                    tags,
                    apart,
                })
            })
            .collect()
    }

    /// What a batch of `purge` clears once it commits: its entity and
    /// every entity referring to it, whole, since a batch changes records
    /// it doesn't give back.
    pub(crate) fn of_purge(&self, purge: &PurgePlan) -> Vec<Clear> {
        if self.by_store.is_empty() {
            return Vec::new();
        }
        let mut changed = self
            .tables
            .with_referrers(BTreeSet::from([purge.entity.clone()]));
        // And those whose totals count them (chunk Q17).
        let totals = self.tables.totals_of(&changed);
        changed.extend(totals);
        self.by_store
            .iter()
            .filter_map(|(store, read)| {
                let mut tags = Vec::new();
                for entity in &changed {
                    read.whole_of(entity, &mut tags);
                }
                tags.sort();
                tags.dedup();
                (!tags.is_empty()).then(|| Clear {
                    store: store.clone(),
                    tags,
                    apart: Vec::new(),
                })
            })
            .collect()
    }
}

/// Whether `write`'s statement gives back the values of `fields` it needs
/// to clear the entries kept apart by them: a create's after it, a
/// delete's before it, an update's both.
fn gives_back(write: &WritePlan, fields: &[String]) -> bool {
    fields.iter().all(|field| {
        write
            .apart
            .iter()
            .find(|held| held.field == *field)
            .is_some_and(|held| match write.op {
                WriteOp::Create => held.after.is_some(),
                WriteOp::Delete => held.before.is_some(),
                WriteOp::Update => held.before.is_some() && held.after.is_some(),
            })
    })
}

/// Every query a cache keeps, whether or not this deployable serves the
/// routes that read it, since each write it runs clears them (area 5,
/// "Caches"; chunk Q9): planned apart for a deployable, whose own plan
/// keeps only what it reaches, from scratch copies of `types` and
/// `json_types`.
pub(crate) fn cached_queries(
    db: &dyn Db,
    project: Project,
    pruning: Option<&crate::deployable::Pruning<'_>>,
    queries: &[QueryPlan],
    types: &crate::Types,
    json_types: &std::cell::RefCell<Vec<jadpo_graph::TypeRef>>,
) -> Vec<QueryPlan> {
    let is_cached = |key: &jadpo_graph::Key| {
        jadpo_check::caches::query_cache(db, project, key.name()).is_some()
    };
    match pruning {
        None => queries
            .iter()
            .filter(|query| is_cached(&query.key))
            .cloned()
            .collect(),
        Some(_) => {
            let mut scratch = types.clone();
            let json = std::cell::RefCell::new(json_types.borrow().clone());
            crate::queries::plans(db, project, &mut scratch, &json, &is_cached).0
        }
    }
}
