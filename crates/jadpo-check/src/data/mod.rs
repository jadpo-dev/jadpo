//! Area 5's rules on entities, and the physical schema they ask for
//! (docs/compiler-runtime.md §2.2): an entity's `id`, its fields and their
//! settings (`generated:`, `unique:`, `on_delete:`), its references, its
//! `unique:` and `indexes:` sections, the store it lives in, and the
//! tables, columns, keys and indexes that follow, with the system tables
//! each store holds.
//!
//! Each entity is read by name ([`entity_read`]) into a model without
//! positions ([`entity_model`]) and the problems found in it, so an edit
//! reads again only the entity it is in, and what reads that entity
//! (docs/compiler-runtime.md §2.4) runs again only when its model changes.
//! What crosses entities, references to another store and cycles of
//! required references, is worked out from the models ([`entity_links`]);
//! [`data_problems`] gives one file's share, and [`schema`] the schema
//! `jadpo migrate new` records and `jadpo check` compares with the latest
//! migration ([`migrations`]).

pub mod audit;
pub mod backfill;
mod columns;
pub mod entity_rules;
pub mod event_retention;
pub mod held;

pub use columns::system_table;
pub mod lifecycle;
pub mod migrations;
pub mod older;
pub mod queries;
pub mod report;
pub mod retention;
pub mod sealed;
pub mod search;
pub mod time_series;
pub mod totals;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use jadpo_db::{Db, File, ItemKind, Project, item_tree, symbols};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_graph::Kind;
use jadpo_graph::schema::{self as physical, MAX_NAME, Schema};
use jadpo_std::{Driver, Generated, IndexKind, OnDelete};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr, MemberItem};

use crate::case::to_snake;
use crate::graph::{entity_field_key, registry};
use crate::lookups::{Lookup, Name, NameView};
use crate::tree::{self, node_span};
use crate::types::{Const, Def, FieldsBase, Ty, TypeRef, TypeView, json_form};

pub use columns::column_type;

/// The sections an entity may hold besides its fields (area 5, "Where
/// things live"), with area 9's `membership:` and `invitation:`. `policy:`,
/// `membership:` and `invitation:` are read by [`crate::policy`];
/// `caches:` by [`crate::caches`].
pub const SECTIONS: [&str; 8] = [
    "store",
    "unique",
    "indexes",
    "lifecycle",
    "caches",
    "policy",
    "membership",
    "invitation",
];

/// What an index's `kind:` might be written as when it means a full-text
/// index, which is an entity's `search:` instead (area 5; chunk B12).
const FULL_TEXT: [&str; 6] = ["full_text", "fulltext", "text", "gin", "tsvector", "search"];

/// The store an entity lives in when its file names none (area 5, "Stores").
pub const MAIN: &str = "main";

/// What a connection in `app.jadpo` is, as far as storing entities goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConnectionKind {
    Postgres,
    /// Cloudflare's D1, SQLite, `Driver.d1` (area 5, "Actions on D1";
    /// chunk Q20): a database, as PostgreSQL is.
    D1,
    Redis,
    /// A cache in each server's own memory, `Driver.memory` (area 16;
    /// chunk Q9).
    Memory,
    /// A store of files, `Driver.disk` (area 16; chunk 6.4b).
    Files,
    /// An SMTP server, `Driver.smtp`, which sends email (area 16; chunk
    /// 7.3).
    Smtp,
    /// A server that speaks OpenAI's API, `Driver.openai_compatible`,
    /// which answers `ai` calls (area 21; chunk 5.5v3).
    Model,
    /// A queue on Cloudflare Queues, `Driver.cloudflare_queues`, which
    /// `receiving:` reads on Workers (area 11; chunk 7.7c2).
    CloudflareQueue,
    /// Cloudflare's rate-limiting binding, `Driver.cloudflare_rate_limits`,
    /// which `rate_limits:` counts in on Workers (area 16; chunk 8.2m2).
    CloudflareRateLimits,
    /// An OpenID Connect provider people sign in with, `Driver.oidc`
    /// (area 8, "Providers"; chunk A7b).
    SignIn,
    /// One address chosen events are posted to, `Driver.webhook`, the
    /// `publishing` capability (area 12, "Where events travel").
    Webhook,
    /// A Kafka topic, `Driver.kafka`, which `receiving:` reads through a
    /// consumer group and `publishing:` publishes to, natively (area 11,
    /// "The Kafka driver"; chunk L2g).
    Kafka,
    /// Matter devices on the local network, `Driver.matter`, which Jadpo
    /// controls as one fabric's controller, natively (area 11, "Matter
    /// devices"; chunk MT1).
    Matter,
    /// A socket the app holds open to a device or another server,
    /// `Driver.websocket`, which `receiving:` reads and `publishing:`
    /// sends to, natively (area 11, "The WebSocket driver"; chunk WS4).
    WebSocket,
    /// An MQTT broker, `Driver.mqtt`, whose topic filters `receiving:`
    /// reads and whose topics `publishing:` sends to, natively (area 11,
    /// "The MQTT driver"; chunk WS5).
    Mqtt,
    /// A provider package (area 11).
    Package,
    /// Neither a built-in driver nor a package: area 11 reports it.
    Other,
}

impl ConnectionKind {
    /// Whether it is a database, which keeps entities in tables and the
    /// runtime's own records: PostgreSQL, or D1 (chunk Q20).
    pub fn is_database(self) -> bool {
        matches!(self, ConnectionKind::Postgres | ConnectionKind::D1)
    }
}

/// The connections `application { connections: { } }` declares, and
/// whether `main` on PostgreSQL is implied because none of them is a
/// database (area 5, "Stores").
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Connections {
    pub declared: Vec<(String, ConnectionKind)>,
    pub implied_main: bool,
}

impl Connections {
    pub fn kind(&self, name: &str) -> Option<ConnectionKind> {
        if self.implied_main && name == MAIN {
            return Some(ConnectionKind::Postgres);
        }
        self.declared
            .iter()
            .find(|(declared, _)| declared == name)
            .map(|(_, kind)| *kind)
    }

    /// The databases, PostgreSQL or D1, by name.
    pub fn databases(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .declared
            .iter()
            .filter(|(_, kind)| kind.is_database())
            .map(|(name, _)| name.clone())
            .collect();
        if self.implied_main {
            out.push(MAIN.to_string());
        }
        out.sort();
        out
    }

    /// The stores of files, by name (area 16).
    pub fn files(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .declared
            .iter()
            .filter(|(_, kind)| *kind == ConnectionKind::Files)
            .map(|(name, _)| name.clone())
            .collect();
        out.sort();
        out
    }
}

/// The connections declared in `app.jadpo`.
#[salsa::tracked(returns(ref))]
pub fn connections(db: &dyn Db, project: Project) -> Connections {
    let mut declared = Vec::new();
    let app = project
        .files(db)
        .iter()
        .find(|file| file.path(db) == jadpo_db::PROJECT_FILE);
    if let Some(source) = app.and_then(|file| tree::source(db, *file)) {
        for decl in source.decls() {
            let Decl::SingletonDecl(singleton) = decl else {
                continue;
            };
            if singleton.keyword().map(|t| t.text().to_string()).as_deref() != Some("application") {
                continue;
            }
            for (key, member) in tree::members(singleton.member_list()) {
                if tree::name_text(&key).as_deref() != Some("connections") {
                    continue;
                }
                for (name, entry) in tree::members(member.block()) {
                    let Some(name) = tree::name_text(&name) else {
                        continue;
                    };
                    declared.push((name, connection_kind(entry.block())));
                }
            }
        }
    }
    let implied_main = !declared.iter().any(|(_, kind)| kind.is_database());
    Connections {
        declared,
        implied_main,
    }
}

/// The connections that keep files (area 16; chunk 6.4b), each with its
/// driver and the folder `path:` names, which the disk driver keeps files
/// under in production; `jadpo dev` keeps them under `.jadpo/files/`.
#[salsa::tracked(returns(ref))]
pub fn files_connections(db: &dyn Db, project: Project) -> Vec<jadpo_std::files::FilesConnection> {
    let mut out = Vec::new();
    let app = project
        .files(db)
        .iter()
        .find(|file| file.path(db) == jadpo_db::PROJECT_FILE);
    let Some(source) = app.and_then(|file| tree::source(db, *file)) else {
        return out;
    };
    for decl in source.decls() {
        let Decl::SingletonDecl(singleton) = decl else {
            continue;
        };
        if singleton.keyword().map(|t| t.text().to_string()).as_deref() != Some("application") {
            continue;
        }
        for (key, member) in tree::members(singleton.member_list()) {
            if tree::name_text(&key).as_deref() != Some("connections") {
                continue;
            }
            for (name, entry) in tree::members(member.block()) {
                let Some(name) = tree::name_text(&name) else {
                    continue;
                };
                if connection_kind(entry.block()) != ConnectionKind::Files {
                    continue;
                }
                let path = tree::members(entry.block())
                    .into_iter()
                    .find(|(setting, _)| tree::name_text(setting).as_deref() == Some("path"))
                    .and_then(|(_, setting)| {
                        match setting.value().as_ref().map(Const::from_expr) {
                            Some(Const::Str(path)) => Some(path),
                            _ => None,
                        }
                    });
                let floor = tree::members(entry.block())
                    .into_iter()
                    .find(|(setting, _)| {
                        tree::name_text(setting).as_deref() == Some("free_space_floor")
                    })
                    .and_then(
                        |(_, setting)| match setting.value().as_ref().map(Const::from_expr) {
                            Some(Const::Percentage(written)) => crate::disk::parse_floor(&written),
                            _ => None,
                        },
                    )
                    .unwrap_or(jadpo_std::files::DEFAULT_FREE_SPACE_FLOOR);
                out.push(jadpo_std::files::FilesConnection {
                    name,
                    driver: files_driver(entry.block()).unwrap_or(Driver::Disk),
                    path,
                    floor,
                });
            }
        }
    }
    out
}

/// The built-in driver of a connection that keeps files, `Driver.disk` or
/// `Driver.s3`, as its entry writes it.
pub(crate) fn files_driver(list: Option<ast::MemberList>) -> Option<Driver> {
    for (setting, member) in tree::members(list) {
        if tree::name_text(&setting).as_deref() == Some("driver") {
            let names = member.value().as_ref().map(path_names).unwrap_or_default();
            return match names.as_slice() {
                [host, variant] if host == Driver::NAME => Driver::from_name(variant),
                _ => None,
            };
        }
    }
    None
}

pub(crate) fn connection_kind(list: Option<ast::MemberList>) -> ConnectionKind {
    for (setting, member) in tree::members(list) {
        match tree::name_text(&setting).as_deref() {
            Some("package") => return ConnectionKind::Package,
            Some("driver") => {
                let names = member.value().as_ref().map(path_names).unwrap_or_default();
                return match names.as_slice() {
                    [host, variant] if host == Driver::NAME => match Driver::from_name(variant) {
                        Some(Driver::Postgres) => ConnectionKind::Postgres,
                        Some(Driver::D1) => ConnectionKind::D1,
                        Some(Driver::Redis) => ConnectionKind::Redis,
                        Some(Driver::Memory) => ConnectionKind::Memory,
                        Some(Driver::Disk | Driver::S3) => ConnectionKind::Files,
                        Some(Driver::Smtp) => ConnectionKind::Smtp,
                        Some(Driver::OpenaiCompatible) => ConnectionKind::Model,
                        Some(Driver::CloudflareQueues) => ConnectionKind::CloudflareQueue,
                        Some(Driver::CloudflareRateLimits) => ConnectionKind::CloudflareRateLimits,
                        Some(Driver::Oidc | Driver::Github | Driver::Apple) => {
                            ConnectionKind::SignIn
                        }
                        Some(Driver::Webhook) => ConnectionKind::Webhook,
                        Some(Driver::Kafka) => ConnectionKind::Kafka,
                        Some(Driver::Matter) => ConnectionKind::Matter,
                        Some(Driver::Websocket) => ConnectionKind::WebSocket,
                        Some(Driver::Mqtt) => ConnectionKind::Mqtt,
                        None => ConnectionKind::Other,
                    },
                    _ => ConnectionKind::Other,
                };
            }
            _ => {}
        }
    }
    ConnectionKind::Other
}

/// `a.b.c` as its names; empty for anything else.
fn path_names(expr: &Expr) -> Vec<String> {
    match tree::dotted(expr) {
        Some((first, rest)) => std::iter::once(first)
            .chain(rest)
            .filter_map(|name| tree::name_ref_text(&name))
            .collect(),
        None => Vec::new(),
    }
}

/// One entity as area 5 reads it, without positions: a comment or a blank
/// line moves none of it, so what reads it is checked again only when the
/// entity itself changes ([`EntitySpans`] says where its parts are).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityModel {
    pub name: String,
    /// Its born name, which its table is named after.
    pub born: String,
    pub path: String,
    /// The store it lives in; `None` when its `store:` is wrong.
    pub store: Option<String>,
    pub table: String,
    pub fields: Vec<FieldModel>,
    pub unique: Vec<ListRule>,
    pub indexes: Vec<ListRule>,
    /// Its `lifecycle:` (chunk 3.4), when it has one.
    pub lifecycle: Option<lifecycle::LifecycleModel>,
    /// `person: true` (area 15, "The person"; chunk P1): each record is a
    /// person, whose records erasure and export find by following the
    /// references to it ([`crate::persons`]).
    pub person: bool,
    /// Its `retention:` (area 15, "Retention"; chunk P2), when it has one
    /// that reads cleanly: each record is deleted, with what cascades from
    /// it, once its time is up.
    pub retention: Option<retention::RetentionModel>,
    /// Its `search:` (area 16, "Search"; chunk B12), when it has one that
    /// reads cleanly: the text fields people search its records by.
    pub search: Option<search::SearchModel>,
    /// Whether it has a `search:` section, read cleanly or not, so a query
    /// searching it isn't told it has none.
    pub search_written: bool,
    /// Its `audit:` (area 16, "Audit trail"; chunk B11), when it has one
    /// that reads: every change to its records is kept in its history.
    pub audit: Option<audit::AuditModel>,
    /// Whether it has a `webhooks:` section (area 16, "Outgoing webhooks";
    /// chunk C1b): its records register addresses that receive the events
    /// it lists, kept in its store. [`crate::outgoing`] reads the section.
    pub webhooks: bool,
    /// Whether its `store:` is a Redis connection (area 5, "Entities in
    /// Redis"; chunk Q10): its records are kept there, whole, by `id`, and
    /// no database holds a table for it.
    pub redis: bool,
    /// Its `expires_after:`, in milliseconds, when it reads: how long a
    /// record in Redis lives after its last write.
    pub expires_after_ms: Option<i64>,
    /// Its `caches: { records: }`, when it reads cleanly (area 5, "A record
    /// cache"; chunk Q9b): each record kept whole, by `id`, in a cache.
    /// Whether its policy can be held to a cached copy is
    /// [`crate::caches::record_cache`]'s to say.
    pub records_cache: Option<crate::caches::QueryCache>,
    /// Its rules across its stored fields, in the order written (area 5,
    /// "Rules across an entity's fields"; chunk Q14).
    pub rules: Vec<entity_rules::RuleModel>,
    /// Its `time_series:` (area 5, "Time-series entities on TimescaleDB";
    /// chunk TS1), when `time:` and `partition:` read: its records are
    /// kept in a TimescaleDB hypertable, partitioned by `time:`.
    pub time_series: Option<time_series::TimeSeriesModel>,
}

/// One field of an entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldModel {
    pub name: String,
    pub born: String,
    /// The name its column, or a compound type's columns, are named from:
    /// its born name, until a migration changes its column's type other
    /// than by widening it, which keeps the old column for servers still
    /// on the old build and moves the field to a new one, `<born>__2`
    /// (area 5, "Changing a column's type"; chunk Q3b).
    pub column: String,
    pub ty: Ty,
    pub nullable: bool,
    /// The column type; `None` when the field can't be stored.
    pub sql_type: Option<String>,
    pub unique: bool,
    pub generated: Option<Generated>,
    pub reference: Option<Reference>,
    /// `immutable: true`: no ordinary update changes it (area 9).
    pub immutable: bool,
    /// `supplied: true` on an entity's `id` (area 5, "Ids the client
    /// makes"; chunk F2): a create may give the record's id, a version 7
    /// UUID; one that doesn't gets a generated one.
    pub supplied: bool,
    /// What its type allows beyond its column type, which a migration
    /// snapshot records.
    pub allows: physical::Allows,
    /// A compound standard type stored in more than one column, by name
    /// (area 19): `Money`, in `<column>_amount`, a `bigint` of minor units
    /// that `sql_type` is, and `<column>_currency`, the currency's code.
    pub compound: Option<&'static str>,
    /// For a `Range<T>` field, the built-in type its ends are built on
    /// (chunk 5.5w): `Duration` for a `Range<Duration>`.
    pub range_item: Option<&'static str>,
    /// Of a compound type's columns, those its type fixes to one currency,
    /// each by its suffix with that currency's code (chunk 5.5w): a
    /// `Money` type's `currency:`, a rate type's `from:` and `to:`.
    pub fixed: Vec<(&'static str, String)>,
    /// The comment on its column, for a quantity: its kind and the SI unit
    /// it holds (area 19, chunk 5.5w). A compound type's columns take
    /// theirs from its layout.
    pub comment: Option<String>,
    /// A value stored whole as its type's JSON in the one `jsonb` column
    /// `sql_type` is, written and read by the route codec, by its type as
    /// written without `?` (area 5, "Storage types"): a standard collection
    /// (`RichText`, `RichTextBlock`, `LocalisedText`, chunk 5.5w2b) or an
    /// application's enum with data, object, list, set or map (chunk 5.9b).
    pub json: Option<String>,
    /// The built-in type its type is built on, which a literal compared
    /// with it or backfilled into it is decoded for, as the plan decodes a
    /// body's (chunk 5.5w3b); `None` for an enum, an object or a container.
    pub builtin: Option<jadpo_std::Builtin>,
    /// The places its type's values keep, for a decimal.
    pub scale: Option<u32>,
    /// The geometry its `geography` column holds (area 20, chunk 5.5u4):
    /// one of the six geometries, or `Geometry` for any of them.
    pub geometry: Option<&'static str>,
    /// For a `File` field, its store and what it holds (area 16; chunk
    /// 6.4b).
    pub file: Option<FileField>,
    /// Its `retention:` (area 15, "Retention"; chunk P2), when it has one
    /// that reads cleanly: its value is cleared once its time is up.
    pub retention: Option<retention::RetentionModel>,
    /// Its `erase:` (area 15, "Erasure"; chunk P3), when it reads
    /// cleanly: on a reference, what erasing a person does to this record
    /// when erasure deletes the record it refers to. Where it may be
    /// written is [`crate::erasure`]'s to check.
    pub erase: Option<jadpo_std::Erasure>,
    /// What it keeps sealed in its `bytea`, when it is kept sealed with the
    /// application's `field_encryption_key:` (area 15, "Encrypted fields";
    /// chunk P9), which no SQL reads or writes.
    pub sealed: Option<sealed::Holds>,
    /// For an enum without data whose column holds a variant by a name
    /// other than its own, each variant in declared order with the name its
    /// column stores: the name it was born with (area 5, "What a rename
    /// keeps"). `None` when each is stored by its own name, or by its code.
    pub born_variants: Option<Vec<(String, String)>>,
    /// For a value stored as JSON, whether a type, field or variant inside
    /// it was born with another name, which its JSON keeps (area 5, "What
    /// a rename keeps"): its codec writes and reads the born names.
    pub json_renamed: bool,
    /// Its `total:` as written (area 5, "Totals the runtime keeps"; chunk
    /// Q17): a count or a sum of another entity's records that refer to
    /// this one, which the runtime keeps and no write sets. What it counts
    /// is [`totals::totals`]'s to check.
    pub total: Option<totals::TotalModel>,
}

/// A `File` field's settings (area 16, "Files"): the `files` connection
/// its bytes go to, the most bytes it holds, and the types it takes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileField {
    pub store: String,
    /// `max_size:`, in bytes.
    pub max_size: u64,
    /// `types:`, by `FileType`'s variants; empty when it names none.
    pub types: Vec<String>,
}

impl FieldModel {
    /// Whether it is its entity's `RecordVersion` (area 6, "A change made
    /// from an old copy"; chunk Q16): 1 on create and one more in every
    /// change Jadpo makes, which code never sets.
    pub fn version(&self) -> bool {
        self.builtin == Some(jadpo_std::Builtin::RecordVersion)
    }

    /// Its column as a condition or a literal written into SQL sees it.
    pub fn column(&self) -> jadpo_sql::Column<'_> {
        jadpo_sql::Column {
            name: &self.column,
            nullable: self.nullable,
            ty: sql_type(self),
            builtin: self.builtin,
            scale: self.scale,
            // The codec a JSON-held value is written with is the plan's to
            // number.
            kept: match (self.compound, &self.json) {
                (Some(entry), _) => jadpo_sql::Kept::Parts(entry),
                (None, Some(_)) => jadpo_sql::Kept::Json(None),
                (None, None) => jadpo_sql::Kept::One,
            },
            variants: self.born_variants.as_deref(),
        }
    }

    /// The data entry of the compound standard type the field holds, if it
    /// holds one.
    pub fn compound_entry(&self) -> Option<&'static jadpo_std::StandardType> {
        self.compound.and_then(jadpo_std::standard_type)
    }

    /// The compound type's name as a read takes it: its entry's, or a
    /// range's with its item, `Range<Duration>` (chunk 5.5w).
    pub fn compound_type(&self) -> String {
        match (self.compound, self.range_item) {
            (Some(name), Some(item)) => format!("{name}<{item}>"),
            (Some(name), None) => name.to_string(),
            (None, _) => String::new(),
        }
    }

    /// The columns the field is stored in, by name, each with its type: one,
    /// or a compound type's, its column suffixes joined to the field's
    /// column name with `_`, in its entry's order; a suffix of `""` is the
    /// field's own column, of the type it was given (a range's, by its
    /// item, chunk 5.5w).
    pub fn columns(&self) -> Vec<(String, String)> {
        let Some(sql_type) = &self.sql_type else {
            return Vec::new();
        };
        match self.compound_entry() {
            Some(entry) => entry
                .columns()
                .iter()
                .map(|(part, ty)| {
                    if part.is_empty() {
                        (self.column.clone(), sql_type.clone())
                    } else {
                        (format!("{}_{part}", self.column), (*ty).to_string())
                    }
                })
                .collect(),
            None => vec![(self.column.clone(), sql_type.clone())],
        }
    }
}

/// The currency a compound field's column `column` holds, when its type
/// fixes it: a `Money` type's `currency:`.
fn fixed_currency(field: &FieldModel, column: &str) -> Option<String> {
    field
        .fixed
        .iter()
        .find(|(suffix, _)| column == format!("{}_{suffix}", field.column))
        .map(|(_, code)| code.clone())
}

/// What `total` keeps, as the column holding it records it (chunk Q17):
/// the counted table, its reference's column, the column a sum adds up and
/// the condition as SQL over the counted table's own columns.
fn total_held(
    total: &totals::Total,
    by_name: &BTreeMap<&str, &EntityModel>,
) -> Option<physical::TotalHeld> {
    let counted = by_name.get(total.counted.as_str())?;
    let reference = counted.fields.iter().find(|f| f.name == total.reference)?;
    let part = match &total.summed {
        Some(summed) => {
            let field = counted.fields.iter().find(|f| &f.name == summed)?;
            Some(field.columns().first()?.0.clone())
        }
        None => None,
    };
    let condition = match &total.condition {
        Some(condition) => Some(jadpo_sql::condition(
            &mut jadpo_sql::Fixed,
            *counted,
            condition,
            false,
        )?),
        None => None,
    };
    Some(physical::TotalHeld {
        written: total.written.clone(),
        counted: counted.table.clone(),
        reference: reference.column.clone(),
        part,
        condition,
    })
}

/// The geometry a field of type `ty` holds in its one `geography` column
/// (area 20, chunk 5.5u4): one of the six geometries, or `Geometry`; none
/// for any other type, a `Circle`'s centre included, which is one of its
/// named columns.
fn geometry_of(lookup: &dyn TypeView, ty: &Ty) -> Option<&'static str> {
    match lookup.structure(ty) {
        Ty::Named(name) | Ty::Opaque(name, _) => jadpo_std::standard_type(&name)
            .filter(|entry| entry.storage == jadpo_std::standard::Storage::Geography)
            .map(|entry| entry.name),
        _ => None,
    }
}

/// Whether a field keeps a vector: a vector type's column, or an
/// `Embedding`'s vector column (area 21, chunk 5.5v1).
pub fn holds_vector(field: &FieldModel) -> bool {
    field
        .columns()
        .iter()
        .any(|(_, sql_type)| sql_type.split('(').next() == Some("vector"))
}

/// A reference: the entity a field typed `X.id` points at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    pub target: String,
    /// `None` when the field doesn't say, which is an error unless it is a
    /// reference to a person in another store ([`DataModel::across`]).
    pub on_delete: Option<OnDelete>,
}

impl Reference {
    /// Whether `field`, this reference, may cross to `target` in another
    /// store: `target` is a person, and it says `erase:` and no
    /// `on_delete:` (area 15, "What erasure reaches"; chunk P4c).
    pub fn crosses_for_erasure(&self, field: &FieldModel, target: &EntityModel) -> bool {
        target.person && self.on_delete.is_none() && field.erase.is_some()
    }
}

/// A compound unique rule or a declared index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRule {
    pub name: String,
    /// The fields it names that exist, in order.
    pub fields: Vec<String>,
    /// An index's `kind:`, where it has one: `IndexKind.geographic`, a
    /// GiST index on a geometry (area 20, "Indexes"; chunk 5.5u4).
    pub kind: Option<IndexKind>,
    /// An `IndexKind.hnsw` index's vector and tuning (area 21, "The
    /// index"; chunk 5.5v1c).
    pub hnsw: Option<HnswIndex>,
}

/// A declared HNSW index's vector, and the tuning its entry writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HnswIndex {
    /// How the field's type measures.
    pub metric: jadpo_std::VectorDistance,
    /// The field's type's `dimensions:`.
    pub dimensions: u64,
    /// `m:` and `ef_construction:` as written, in that order.
    pub with: Vec<(String, u32)>,
}

/// pgvector's HNSW index for a vector of `dimensions` measured by
/// `metric`, with storage parameters `with` (area 21, "The index"): on the
/// column with the metric's operator class up to 2,000 dimensions, and on
/// the column cast to `halfvec(n)` with the half-precision class up to
/// 4,000, the expression a query orders by (chunk 5.5v1c).
pub fn hnsw_method(
    metric: jadpo_std::VectorDistance,
    dimensions: u64,
    with: Vec<(String, u32)>,
) -> physical::IndexMethod {
    let half = matches!(
        queries::VectorSearch::of(dimensions),
        queries::VectorSearch::HalfPrecision(_)
    );
    physical::IndexMethod {
        name: "hnsw".to_string(),
        operator_class: if half {
            metric.half_operator_class()
        } else {
            metric.operator_class()
        }
        .to_string(),
        cast: half.then(|| format!("halfvec({dimensions})")),
        with,
    }
}

/// pgvector's bounds for an HNSW index's `m` and `ef_construction`, and
/// their defaults (pgvector's `hnsw.h`, verified on pgvector 0.7.0).
const HNSW_M: (u64, u64, u64) = (2, 100, 16);
const HNSW_EF_CONSTRUCTION: (u64, u64, u64) = (4, 1000, 64);

/// Where an entity's parts are written: what a problem points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntitySpans {
    /// Its name.
    pub name: Span,
    /// Each field's key, in the order of [`EntityModel::fields`].
    pub fields: Vec<Span>,
    /// Its lifecycle's `purge:` key, when it purges: where its built-in
    /// purge schedule is declared (area 12; chunk 6.2c).
    pub purge: Option<Span>,
    /// Its `person:` key, when it has one (area 15; chunk P1): where its
    /// `person` node is placed when it is a person.
    pub person: Option<Span>,
    /// Its own `retention:` key, when it has one that reads cleanly (area
    /// 15; chunk P2): where its `retention` node is placed.
    pub retention: Option<Span>,
    /// Each field's `retention:` key that reads cleanly, by the field's
    /// name, in field order.
    pub field_retentions: Vec<(String, Span)>,
    /// Each field's `erase:` that reads cleanly (area 15; chunk P3), by
    /// the field's name, in field order: its key and its value.
    pub field_erasures: Vec<(String, Span, Span)>,
    /// Its `audit:` key, when it has one that reads (area 16; chunk B11):
    /// where its `audit` node is placed and its problems are reported.
    pub audit: Option<Span>,
    /// Its audit's `retention:` key, when that reads cleanly.
    pub audit_retention: Option<Span>,
    /// Its `caches:` key, when it has one (area 5, "A record cache"; chunk
    /// Q9b): where its `cache` node is placed and the problems of its
    /// policy are reported.
    pub caches: Option<Span>,
    /// Its search's `store:` value, when it names an engine's connection
    /// (area 16, "An engine instead of PostgreSQL"; chunk C4).
    pub search_store: Option<Span>,
    /// Its `time_series:` key, when it has one (area 5; chunk TS1).
    pub time_series: Option<Span>,
}

/// Where an entity kept in Redis declares what only a database keeps
/// (chunk Q10).
struct RedisSections {
    lifecycle: Option<Span>,
    unique: Option<Span>,
    indexes: Option<Span>,
    retention: Option<Span>,
    search: Option<Span>,
    audit: Option<Span>,
    webhooks: Option<Span>,
    person: Option<Span>,
    field_retentions: Vec<(String, Span)>,
}

/// `data.redis_unsupported` (area 5, "Entities in Redis"; chunk Q10):
/// `entity`, kept in Redis, has `what`, at `at`, which only a database
/// keeps, for the reason `why` gives.
pub fn redis_unsupported(
    entity: &EntityModel,
    at: Span,
    label: &str,
    what: &str,
    why: &str,
) -> Diagnostic {
    let name = &entity.name;
    let store = entity.store.as_deref().unwrap_or_default();
    Diagnostic::new(
        &rule::DATA_REDIS_UNSUPPORTED,
        format!("`{name}` is kept in Redis, which can't keep {what}"),
    )
    .at(at, label)
    .reason(format!(
        "`{store}` is a Redis connection. {why} An entity in Redis keeps each record whole, by its `id`, with a key for each unique field's value and a set for each indexed field's, and nothing more."
    ))
    .next(format!(
        "Keep `{name}` in a PostgreSQL store, or do without {what}"
    ))
}

/// One entity read from its file: its model, where its parts are, and the
/// problems found in it alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityRead {
    pub model: Arc<EntityModel>,
    pub spans: EntitySpans,
    pub problems: Vec<Diagnostic>,
}

/// Every entity, for what reads them all: the schema, the migrations and
/// the plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataModel {
    pub entities: Vec<EntityModel>,
}

impl DataModel {
    pub fn entity(&self, name: &str) -> Option<&EntityModel> {
        self.entities.iter().find(|entity| entity.name == name)
    }
}

/// The names of the project's entities, in name order.
#[salsa::tracked(returns(ref))]
pub fn entity_names(db: &dyn Db, project: Project) -> Vec<String> {
    symbols(db, project)
        .declarations
        .iter()
        .filter(|(_, found)| found.iter().any(|s| s.kind == ItemKind::Entity))
        .map(|(name, _)| name.clone())
        .collect()
}

/// The entity called `name`, read from the first file that declares one:
/// a query of its own, which reads that file and the names the entity
/// uses, so an edit elsewhere never reads it again.
#[salsa::tracked(returns(ref))]
pub fn entity_read<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> Option<EntityRead> {
    let lookup = Lookup::new(db, project);
    let symbol = lookup
        .declared(name.text(db))
        .iter()
        .find(|s| s.kind == ItemKind::Entity)?;
    let file = crate::lookups::file_at(db, project, Name::new(db, symbol.path.clone()))?;
    // Field types are written in the entity's domain, where an own type
    // can share its short name with a provider's qualified public type.
    let lookup = Lookup::for_file(db, project, file);
    let source = tree::source(db, file)?;
    let Some(Decl::EntityDecl(decl)) = tree::decl_at(&source, symbol.index) else {
        return None;
    };
    let mut reader = Reader {
        lookup: &lookup,
        registry: registry(db, project),
        connections: connections(db, project),
        spans: EntitySpans {
            name: Span::new(&symbol.path, 0, 0),
            fields: Vec::new(),
            purge: None,
            person: None,
            retention: None,
            field_retentions: Vec::new(),
            field_erasures: Vec::new(),
            audit: None,
            audit_retention: None,
            caches: None,
            search_store: None,
            time_series: None,
        },
        retentions: Vec::new(),
        out: Vec::new(),
    };
    let mut model = reader.entity(&symbol.path, &decl)?;
    place_columns(db, project, &mut model);
    Some(EntityRead {
        model: Arc::new(model),
        spans: reader.spans,
        problems: reader.out,
    })
}

/// Names each field's columns from the one the latest migration's
/// snapshot holds it in (area 5, "Changing a column's type"; chunk Q3b).
/// A column whose type changes other than by widening is never altered in
/// place, since servers still on the old build read and write it: the
/// field moves to new columns, named `<born>__2` (then `__3`), which no
/// field's own name can be, and the migration fills them from the old
/// ones, which stay until a later migration drops them. So does a field
/// whose columns would take back a retired column's name.
fn place_columns(db: &dyn Db, project: Project, entity: &mut EntityModel) {
    let set = migrations::migrations(db, project);
    let Some(latest) = set.list.last().and_then(migrations::Migration::schema) else {
        return;
    };
    let Some(table) = entity
        .store
        .as_ref()
        .and_then(|store| latest.stores.get(store))
        .and_then(|store| store.tables.get(&entity.table))
    else {
        return;
    };
    let generation = |name: &str, born: &str| -> Option<u32> {
        let rest = name.strip_prefix(born)?.strip_prefix("__")?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let after = &rest[digits.len()..];
        (after.is_empty() || after.starts_with('_'))
            .then(|| digits.parse().ok())
            .flatten()
    };
    for field in &mut entity.fields {
        let live: Vec<&String> = table
            .columns
            .iter()
            .filter(|(_, column)| !column.retired && column.field.as_deref() == Some(&field.born))
            .map(|(name, _)| name)
            .collect();
        if live.is_empty() {
            continue;
        }
        if let Some(at) = live
            .iter()
            .filter_map(|name| generation(name, &field.born))
            .max()
        {
            field.column = format!("{}__{at}", field.born);
        }
        // A sealed column's type is `bytea` either way; turning
        // `encrypted:` on or off is refused, not moved (area 15).
        let moves = field.columns().iter().any(|(name, sql_type)| {
            table.columns.get(name).is_some_and(|held| {
                held.retired
                    || (!held.sealed
                        && field.sealed.is_none()
                        && held.sql_type != *sql_type
                        && !jadpo_graph::migration::widens(&held.sql_type, sql_type))
            })
        });
        if !moves {
            continue;
        }
        let taken = |base: &str| {
            table
                .columns
                .keys()
                .any(|name| name == base || name.starts_with(&format!("{base}_")))
        };
        let next = (2u32..)
            .map(|at| format!("{}__{at}", field.born))
            .find(|base| !taken(base));
        if let Some(next) = next {
            field.column = next;
        }
    }
}

/// The entity called `name`, without positions: what every check that
/// reads an entity depends on.
#[salsa::tracked(returns(ref))]
pub fn entity_model<'db>(
    db: &'db dyn Db,
    project: Project,
    name: Name<'db>,
) -> Option<Arc<EntityModel>> {
    entity_read(db, project, name)
        .as_ref()
        .map(|read| Arc::clone(&read.model))
}

/// Whether the entity called `name` read without a problem.
#[salsa::tracked(returns(copy))]
fn entity_clean<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> bool {
    entity_read(db, project, name)
        .as_ref()
        .is_none_or(|read| read.problems.is_empty())
}

/// The project's entities, read by name: each read is the dependency of
/// the check that makes it on that one entity.
#[derive(Clone, Copy)]
pub struct Entities<'db> {
    db: &'db dyn Db,
    project: Project,
}

impl std::fmt::Debug for Entities<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entities").finish_non_exhaustive()
    }
}

impl<'db> Entities<'db> {
    pub fn new(db: &'db dyn Db, project: Project) -> Entities<'db> {
        Entities { db, project }
    }

    pub fn get(&self, name: &str) -> Option<&'db EntityModel> {
        entity_model(self.db, self.project, Name::new(self.db, name.to_string())).as_deref()
    }

    /// Every entity: for suggestions on a mistake, since reading them all
    /// depends on every entity.
    pub fn all(&self) -> &'db DataModel {
        data_model(self.db, self.project)
    }

    /// The tenancy reference the unique rules of the entity called `name`
    /// hold within, which each rule's key holds too (area 9, "A unique
    /// rule holds within its tenant").
    pub fn unique_within(&self, name: &str) -> Option<String> {
        crate::policy::unique_within(self.db, self.project, name)
    }

    /// Whether testing the fields `pinned` says with `==` finds at most one
    /// record of `entity` through its unique rule over `fields`: every one
    /// of them is tested and, on a tenant's records, whose key holds the
    /// tenancy reference too, so is the tenancy, or a reference to another
    /// of the tenant's records, which stays inside the tenant.
    pub fn key_decides(
        &self,
        entity: &EntityModel,
        fields: &[&str],
        pinned: &dyn Fn(&str) -> bool,
    ) -> bool {
        if !fields.iter().all(|field| pinned(field)) {
            return false;
        }
        let Some(via) = self.unique_within(&entity.name) else {
            return true;
        };
        fields.contains(&via.as_str())
            || pinned(&via)
            || entity.fields.iter().any(|field| {
                pinned(&field.name)
                    && field
                        .reference
                        .as_ref()
                        .is_some_and(|reference| self.unique_within(&reference.target).is_some())
            })
    }

    /// Whether `field` of `entity`, `unique: true`, finds at most one
    /// record on its own (see [`Entities::key_decides`]).
    pub fn unique_alone(&self, entity: &EntityModel, field: &FieldModel) -> bool {
        field.unique && {
            let name = field.name.as_str();
            self.key_decides(entity, &[name], &|pinned| pinned == name)
        }
    }
}

/// The columns of a unique key over `columns` of a record whose rules
/// hold within the tenancy reference's `within` (area 9, "A unique rule
/// holds within its tenant"): the tenancy column added last, unless the
/// rule holds it already.
pub fn key_columns(mut columns: Vec<String>, within: Option<&str>) -> Vec<String> {
    if let Some(within) = within
        && !columns.iter().any(|column| column == within)
    {
        columns.push(within.to_string());
    }
    columns
}

/// Every entity, without positions, in name order.
#[salsa::tracked(returns(ref))]
pub fn data_model(db: &dyn Db, project: Project) -> Arc<DataModel> {
    let entities = Entities::new(db, project);
    Arc::new(DataModel {
        entities: entity_names(db, project)
            .iter()
            .filter_map(|name| entities.get(name).cloned())
            .collect(),
    })
}

/// Whether every entity and every query read without a problem, so the
/// schema they ask for is whole. It holds no positions, so a comment
/// doesn't compare the migrations again.
#[salsa::tracked(returns(copy))]
pub fn data_clean(db: &dyn Db, project: Project) -> bool {
    let entities = entity_names(db, project)
        .iter()
        .all(|name| entity_clean(db, project, Name::new(db, name.clone())));
    let links = entity_links(db, project);
    entities
        && links.values().all(|links| {
            links.across.is_empty() && links.cycles.is_empty() && links.saying_nothing.is_empty()
        })
        && queries::queries_clean(db, project)
        && totals::totals_read(db, project).problems.is_empty()
        && time_series::time_series_clean(db, project)
}

/// Area 5's problems in one file: those of the entities it declares, and
/// of their references to other entities.
#[salsa::tracked(returns(ref))]
pub fn data_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let path = file.path(db);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &item_tree(db, file).items {
        if item.kind != ItemKind::Entity || !seen.insert(item.name.as_str()) {
            continue;
        }
        let name = Name::new(db, item.name.clone());
        let Some(read) = entity_read(db, project, name) else {
            continue;
        };
        if read.model.path != *path {
            continue;
        }
        out.extend(read.problems.iter().cloned());
        out.extend(link_problems(
            db,
            project,
            read,
            links_of(db, project, name),
        ));
    }
    // What each total counts, once every entity is read (chunk Q17).
    out.extend(totals::total_problems(db, project, path));
    out
}

struct Reader<'a> {
    lookup: &'a Lookup<'a>,
    registry: &'a jadpo_graph::Registry,
    connections: &'a Connections,
    spans: EntitySpans,
    /// Each field's `retention:` as written, read once every field is
    /// (area 15; chunk P2): the field's name, the key's place and the
    /// block.
    retentions: Vec<(String, Span, ast::Member)>,
    out: Vec<Diagnostic>,
}

impl Reader<'_> {
    fn entity(&mut self, path: &str, decl: &ast::EntityDecl) -> Option<EntityModel> {
        let name_node = decl.name()?;
        let name = tree::name_text(&name_node)?;
        let name_span = node_span(path, name_node.syntax());
        let born = self.registry.born(Kind::Entity, &name, None);
        let table = to_snake(&born);
        self.spans.name = name_span.clone();
        let mut entity = EntityModel {
            name: name.clone(),
            born,
            path: path.to_string(),
            store: Some(MAIN.to_string()),
            table: table.clone(),
            fields: Vec::new(),
            unique: Vec::new(),
            indexes: Vec::new(),
            lifecycle: None,
            person: false,
            retention: None,
            search: None,
            search_written: false,
            audit: None,
            webhooks: false,
            redis: false,
            expires_after_ms: None,
            records_cache: None,
            rules: Vec::new(),
            time_series: None,
        };
        let mut store: Option<(String, Span)> = None;
        let mut expiry: Option<(ast::Member, Span)> = None;
        let mut webhooks: Option<Span> = None;
        let mut lifecycle = None;
        let mut retention: Option<(ast::Member, Span)> = None;
        let mut with_matches: Option<(ast::Member, Span)> = None;
        let mut audited: Option<(ast::Member, Span)> = None;
        let mut series: Option<(ast::Member, Span)> = None;
        let mut cached: Option<(ast::Member, Span)> = None;
        let mut unique = None;
        let mut indexes = None;
        let items: Vec<MemberItem> = decl
            .member_list()
            .iter()
            .flat_map(|list| list.member_items())
            .collect();
        for item in &items {
            let member = match item {
                MemberItem::Member(member) => member,
                MemberItem::Decl(inner) => {
                    self.unknown_section(path, inner.syntax(), &head(inner.syntax()), &name);
                    continue;
                }
                MemberItem::BareMember(bare) => {
                    self.unknown_section(path, bare.syntax(), &tree::written(bare.syntax()), &name);
                    continue;
                }
                MemberItem::RouteEntry(entry) => {
                    self.unknown_section(path, entry.syntax(), &head(entry.syntax()), &name);
                    continue;
                }
                // A rule here is reported where it is written (area 2).
                MemberItem::Elision(_) | MemberItem::RuleMember(_) => continue,
            };
            let Some(key) = member.member_key() else {
                continue;
            };
            let names: Vec<String> = key.names().filter_map(|n| tree::name_text(&n)).collect();
            let key_span = node_span(path, key.syntax());
            let word = match names.as_slice() {
                [word] => word.clone(),
                _ => {
                    self.unknown_section(path, key.syntax(), &names.join("."), &name);
                    continue;
                }
            };
            match word.as_str() {
                "store" => store = Some(self.store_value(path, member, &key_span)),
                "unique" => unique = Some(member.clone()),
                "indexes" => indexes = Some(member.clone()),
                "lifecycle" => lifecycle = Some(member.clone()),
                // Read by `crate::policy` (area 9).
                "policy" | "membership" | "invitation" => {}
                // A record cache (area 5, "A record cache"; chunk Q9b), read
                // once the store is.
                "caches" => cached = Some((member.clone(), key_span)),
                // `person: true` (area 15; chunk P1). A field may still be
                // named `person` (`person: Amount?`).
                "person"
                    if !member
                        .value()
                        .is_some_and(|value| crate::types::looks_like_type(&value)) =>
                {
                    entity.person = self.person(member, &key_span);
                    self.spans.person = Some(key_span.clone());
                }
                // `retention:` (area 15; chunk P2), read once every field
                // is. A field may still be named `retention`.
                "retention"
                    if !member
                        .value()
                        .is_some_and(|value| crate::types::looks_like_type(&value)) =>
                {
                    retention = Some((member.clone(), key_span));
                }
                // `search:` (area 16; chunk B12), read once every field
                // is. A field may still be named `search`.
                "search"
                    if !member
                        .value()
                        .is_some_and(|value| crate::types::looks_like_type(&value)) =>
                {
                    with_matches = Some((member.clone(), key_span));
                }
                // `audit:` (area 16; chunk B11), read once every field is.
                // A field may still be named `audit` (`audit: Amount?`).
                "audit"
                    if !member
                        .value()
                        .is_some_and(|value| crate::types::looks_like_type(&value)) =>
                {
                    audited = Some((member.clone(), key_span));
                }
                // `time_series:` (area 5, "Time-series entities on
                // TimescaleDB"; chunk TS1), read once every field and
                // section is. A field may still be named `time_series`.
                "time_series"
                    if !member
                        .value()
                        .is_some_and(|value| crate::types::looks_like_type(&value)) =>
                {
                    series = Some((member.clone(), key_span));
                }
                // `webhooks:` (area 16, "Outgoing webhooks"; chunk C1b),
                // whose events [`crate::outgoing`] reads. A field may still
                // be named `webhooks`.
                "webhooks"
                    if !member
                        .value()
                        .is_some_and(|value| crate::types::looks_like_type(&value)) =>
                {
                    entity.webhooks = true;
                    webhooks = Some(key_span);
                }
                // `expires_after:` (area 5, "Entities in Redis"; chunk
                // Q10), read once the store is. A field may still be named
                // `expires_after`.
                "expires_after"
                    if !member
                        .value()
                        .is_some_and(|value| crate::types::looks_like_type(&value)) =>
                {
                    expiry = Some((member.clone(), key_span));
                }
                _ => match member.value() {
                    Some(value) if crate::types::looks_like_type(&value) => {
                        if let Some(field) = self.field(path, &name, &word, &value) {
                            entity.fields.push(field);
                            self.spans.fields.push(key_span.clone());
                        }
                    }
                    // `status: Status("open")`: a field whose type is
                    // written as a call or a value (area 2, chunk 7.9f),
                    // unless the name is a section's, misspelt.
                    Some(value)
                        if nearest(&word, SECTIONS.iter().copied()).is_none()
                            && !matches!(value, Expr::ListExpr(_) | Expr::RecordExpr(_))
                            && let Some(found) = crate::not_type::in_value(path, &value, None) =>
                    {
                        self.out.push(found.diagnostic(Some(("field", &word))));
                    }
                    _ => self.unknown_section(path, key.syntax(), &word, &name),
                },
            }
        }
        // Its rules across its stored fields (area 5, "Rules across an
        // entity's fields"; chunk Q14), each reported where it is written.
        let field_names: Vec<String> = entity.fields.iter().map(|f| f.name.clone()).collect();
        entity.rules = items
            .iter()
            .filter_map(|item| match item {
                MemberItem::RuleMember(rule) => {
                    entity_rules::RuleModel::read(path, rule, &field_names)
                }
                _ => None,
            })
            .collect();
        // The identity (area 5, "Entities and the `id`").
        match entity.fields.iter().position(|f| f.name == "id") {
            None => self.out.push(
                Diagnostic::new(
                    &rule::DATA_IDENTITY_MISSING,
                    format!("`{name}` has no `id` field"),
                )
                .at(name_span.clone(), "no `id`")
                .reason("Every entity's identity is one field, `id`, based on `Uuid`, which Jadpo generates when a record is created, so other code can refer to it as `Entity.id`.")
                .next("Add `id: Uuid` as the entity's first field"),
            ),
            Some(at) => {
                let id = &entity.fields[at];
                let uuid = self.lookup.representation(&id.ty)
                    == Some(jadpo_std::Builtin::Uuid)
                    && !matches!(id.ty.strip_nullable(), Ty::Field(..));
                let problem = if id.nullable {
                    Some(("can be `none`", "An identity always exists, so `id` can't be optional."))
                } else if !uuid {
                    Some(("not a `Uuid`", "An entity's `id` is a `Uuid`, or a named type built on one; links between entities are references to it."))
                } else if id.unique || id.generated.is_some() || id.reference.is_some() {
                    Some(("has data settings", "`id` is always unique and generated on create, so it takes no `unique:`, `generated:` or `on_delete:`."))
                } else {
                    None
                };
                // A supplied id is a version 7 UUID (chunk F2), so a type
                // pinning another version can't be one.
                let pinned = if problem.is_none() && id.supplied {
                    let typed = Ty::Field(name.to_string(), vec!["id".to_string()]);
                    self.lookup
                        .rule_chain(&typed)
                        .iter()
                        .filter_map(|(_, rules)| rules.version)
                        .find(|version| *version != jadpo_std::UuidVersion::V7)
                } else {
                    None
                };
                if let Some(version) = pinned {
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_IDENTITY_TYPE,
                            format!("`{name}.id` is supplied, so it must be a version 7 `Uuid`"),
                        )
                        .at(
                            self.spans.fields[at].clone(),
                            format!("pins version {}", version.digit()),
                        )
                        .reason("A supplied `id` is a version 7 UUID, which a client makes from its clock and random bits, so records sort by when they were made; its type can't pin another version.")
                        .next("Write `id: Uuid { supplied: true }`"),
                    );
                }
                if let Some((label, reason)) = problem {
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_IDENTITY_TYPE,
                            format!("`{name}.id` must be a required `Uuid`"),
                        )
                        .at(self.spans.fields[at].clone(), label)
                        .reason(reason)
                        .next("Write `id: Uuid`"),
                    );
                }
            }
        }
        // A record's version (area 6, "A change made from an old copy";
        // chunk Q16): at most one, and always there.
        let versions: Vec<usize> = entity
            .fields
            .iter()
            .enumerate()
            .filter(|(_, field)| field.version())
            .map(|(at, _)| at)
            .collect();
        if let Some(&first) = versions.first() {
            let first_name = entity.fields[first].name.clone();
            if entity.fields[first].nullable {
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_RECORD_VERSION_INVALID,
                        format!("`{name}.{first_name}` can be `none`"),
                    )
                    .at(self.spans.fields[first].clone(), "can be `none`")
                    .reason("A record's version is 1 when it is created and one more after every change, so every record has one; `RecordVersion` is never optional.")
                    .next(format!("Write `{first_name}: RecordVersion`")),
                );
            }
            for &again in versions.iter().skip(1) {
                let again_name = entity.fields[again].name.clone();
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_RECORD_VERSION_INVALID,
                        format!("`{name}` keeps a second version, `{again_name}`"),
                    )
                    .at(self.spans.fields[again].clone(), "a second `RecordVersion`")
                    .also(self.spans.fields[first].clone(), "its version")
                    .reason(format!(
                        "Jadpo keeps one version a record, which every change moves on; a second would always hold the same number as `{first_name}`."
                    ))
                    .next(format!("Remove `{again_name}`, and read `{name}.{first_name}` instead")),
                );
            }
        }
        let section = |member: &Option<ast::Member>| {
            member
                .as_ref()
                .and_then(|member| member.member_key().map(|key| node_span(path, key.syntax())))
        };
        let (unique_span, indexes_span) = (section(&unique), section(&indexes));
        let unique_written = unique.clone();
        if let Some(member) = unique {
            entity.unique = self.rules(path, &entity, &member, true);
        }
        if let Some(member) = indexes {
            entity.indexes = self.rules(path, &entity, &member, false);
        }
        let field_spans = self.spans.fields.clone();
        entity.store = self.placement(store, &name, &name_span, (&entity.fields, &field_spans));
        entity.redis = entity
            .store
            .as_deref()
            .is_some_and(|store| self.connections.kind(store) == Some(ConnectionKind::Redis));
        let lifecycle_span = lifecycle
            .as_ref()
            .and_then(|member| member.member_key().map(|key| node_span(path, key.syntax())));
        self.expiry(&mut entity, expiry, &name_span);
        if let Some((member, key_span)) = cached {
            self.spans.caches = Some(key_span.clone());
            entity.records_cache = crate::caches::records_read(
                self.connections,
                path,
                &entity,
                (&member, &key_span),
                &mut self.out,
            );
        }
        if entity.redis {
            let sections = RedisSections {
                lifecycle: lifecycle_span.clone(),
                unique: unique_span,
                indexes: indexes_span,
                retention: retention.as_ref().map(|(_, span)| span.clone()),
                search: with_matches.as_ref().map(|(_, span)| span.clone()),
                audit: audited.as_ref().map(|(_, span)| span.clone()),
                webhooks: webhooks.clone(),
                person: self.spans.person.clone(),
                field_retentions: self
                    .retentions
                    .iter()
                    .map(|(field, span, _)| (field.clone(), span.clone()))
                    .collect(),
            };
            self.redis_refusals(&entity, &sections);
        }
        if let Some(member) = lifecycle {
            let lookup = self.lookup;
            entity.lifecycle = lifecycle::read(
                lookup,
                &|name| lookup.setting(name).cloned(),
                path,
                &entity,
                &self.spans,
                &member,
                &mut self.out,
            );
            if entity
                .lifecycle
                .as_ref()
                .is_some_and(|lifecycle| lifecycle.purge.is_some())
            {
                self.spans.purge = tree::members(member.block())
                    .into_iter()
                    .find(|(key, _)| tree::name_text(key).as_deref() == Some("purge"))
                    .map(|(key, _)| node_span(path, key.syntax()));
            }
        }
        // Where `retention:` names its `since:`, which on a time-series
        // entity is the time field (area 15, "On a time-series entity").
        let retention_since = retention.as_ref().and_then(|(member, _)| {
            tree::members(member.block())
                .into_iter()
                .find(|(key, _)| tree::name_text(key).as_deref() == Some("since"))
                .and_then(|(_, found)| found.value())
                .map(|value| node_span(path, value.syntax()))
        });
        self.retentions(path, &mut entity, retention, lifecycle_span.as_ref());
        if let Some((member, key_span)) = audited {
            let lookup = self.lookup;
            let settings = |name: &str| lookup.setting(name).cloned();
            if let Some((model, retention)) = audit::read(
                lookup,
                &settings,
                path,
                &entity,
                &member,
                &key_span,
                &mut self.out,
            ) {
                entity.audit = Some(model);
                self.spans.audit = Some(key_span);
                self.spans.audit_retention = retention;
            }
        }
        if let Some((member, key_span)) = series {
            self.spans.time_series = Some(key_span.clone());
            let field_spans = self.spans.fields.clone();
            entity.time_series = time_series::read(
                self.lookup,
                self.connections,
                path,
                &entity,
                &field_spans,
                unique_written.as_ref(),
                (&key_span, self.spans.audit.as_ref()),
                &member,
                &mut self.out,
            );
            if let (Some(series), Some(retention), Some(at)) =
                (&entity.time_series, &entity.retention, retention_since)
            {
                time_series::retention_since(
                    self.lookup,
                    &entity,
                    series,
                    retention,
                    at,
                    &mut self.out,
                );
            }
        }
        if let Some((member, key_span)) = with_matches {
            entity.search_written = true;
            entity.search = search::read(
                self.lookup,
                path,
                &entity,
                &member,
                &key_span,
                &mut self.out,
                &mut self.spans.search_store,
            );
        }
        // Names the database keeps (area 5, "Storage types").
        if table.starts_with("jadpo_") {
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_RESERVED_TABLE_NAME,
                    format!("`{name}`'s table would be called `{table}`"),
                )
                .at(name_span.clone(), "a system table's prefix")
                .reason("Tables whose names start with `jadpo_` are the runtime's own (the outbox, event deliveries, idempotency keys), so no entity's table may take that prefix.")
                .next(format!("Rename `{name}`")),
            );
        } else if table.len() > MAX_NAME {
            self.too_long(&name_span, &name, &table, "table");
        }
        let spans = self.spans.fields.clone();
        for (field, span) in entity.fields.iter().zip(&spans) {
            if field.born.len() > MAX_NAME {
                self.too_long(
                    span,
                    &format!("{name}.{}", field.name),
                    &field.born,
                    "column",
                );
            }
        }
        Some(entity)
    }

    /// The entity's `expires_after:` (area 5, "Entities in Redis"; chunk
    /// Q10): required of an entity in Redis, a duration written out of at
    /// least a second, and refused on one in a database.
    fn expiry(&mut self, entity: &mut EntityModel, expiry: Option<(ast::Member, Span)>, at: &Span) {
        let name = entity.name.clone();
        match (entity.redis, expiry) {
            (true, None) => {
                let store = entity.store.clone().unwrap_or_default();
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_EXPIRY_REQUIRED,
                        format!("`{name}` is kept in Redis and doesn't say when its records expire"),
                    )
                    .at(at.clone(), "no `expires_after:`")
                    .reason(format!(
                        "`{store}` is a Redis connection, which keeps data that is short-lived and harmless to lose, so every record kept there expires: `expires_after:` says how long one lives after its last write."
                    ))
                    .next(format!("Add `expires_after:` to `{name}`, such as `expires_after: 2h`")),
                );
            }
            (true, Some((member, key_span))) => {
                let millis = member.value().and_then(|value| {
                    let crate::types::Const::Duration(_) = crate::types::Const::from_expr(&value)
                    else {
                        return None;
                    };
                    jadpo_std::Dur::parse(&tree::written(value.syntax()))
                        .and_then(|dur| i64::try_from(dur.millis).ok())
                });
                match millis {
                    Some(millis) if millis >= jadpo_std::redis::LEAST_EXPIRY_MS => {
                        entity.expires_after_ms = Some(millis);
                    }
                    _ => {
                        let at = member.value().map_or(key_span.clone(), |value| {
                            node_span(&key_span.path, value.syntax())
                        });
                        self.out.push(
                            Diagnostic::new(
                                &rule::TYPE_SETTING_VALUE,
                                format!("`{name}`'s `expires_after:` must be a time of at least `1s`"),
                            )
                            .at(at, "not a time of at least 1s")
                            .reason("`expires_after:` is how long a record in Redis lives after its last write, written out as a duration (`30m`, `2h`, `7d`) of at least a second, the finest expiry every Redis-compatible service keeps.")
                            .next("Write how long a record lives, such as `expires_after: 2h`"),
                        );
                    }
                }
            }
            (false, Some((_, key_span))) if entity.store.is_some() => {
                let store = entity.store.clone().unwrap_or_default();
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_EXPIRY_UNEXPECTED,
                        format!("`{name}` is kept in a database, where records don't expire"),
                    )
                    .at(key_span.clone(), "only an entity in Redis expires")
                    .reason(format!(
                        "`{store}` is a PostgreSQL store, which keeps a record until something deletes it. Only an entity kept in Redis, for data that is short-lived and harmless to lose, says how long its records live. A record that should go after a while is deleted by a lifecycle's `purge:` or a `retention:`."
                    ))
                    .next(format!("Remove `expires_after:` from `{name}`, or keep it in a Redis store")),
                );
            }
            _ => {}
        }
    }

    /// What `entity`, kept in Redis, declares that only a database keeps
    /// (area 5, "Entities in Redis"; chunk Q10): each one
    /// `data.redis_unsupported`, naming PostgreSQL.
    fn redis_refusals(&mut self, entity: &EntityModel, sections: &RedisSections) {
        let refuse = |out: &mut Vec<Diagnostic>, at: &Span, label: &str, what: &str, why: &str| {
            out.push(redis_unsupported(entity, at.clone(), label, what, why));
        };
        let out = &mut self.out;
        if let Some(at) = &sections.lifecycle {
            refuse(
                out,
                at,
                "a lifecycle",
                "a `lifecycle:`",
                "Its records expire `expires_after:` from their last write instead, which takes a lifecycle's place.",
            );
        }
        if let Some(at) = &sections.unique
            && entity.unique.iter().any(|rule| rule.fields.len() > 1)
        {
            refuse(
                out,
                at,
                "a rule over several fields",
                "a unique rule over several fields",
                "Jadpo keeps one key for each value of a field with `unique: true`, which a lookup by that field reads; nothing reads a key over several fields.",
            );
        }
        if let Some(at) = &sections.indexes {
            if entity.indexes.iter().any(|rule| rule.fields.len() > 1) {
                refuse(
                    out,
                    at,
                    "an index over several fields",
                    "an index over several fields",
                    "Jadpo keeps a set for each value of a field `indexes:` lists, which a query by equality on that one field reads; a set over several fields would need a query on all of them that Redis can't run.",
                );
            } else if entity.indexes.iter().any(|rule| rule.kind.is_some()) {
                refuse(
                    out,
                    at,
                    "a special kind of index",
                    "an index with a `kind:`",
                    "Redis keeps no index of its own: Jadpo keeps a set for each value of a field `indexes:` lists, which only equality reads.",
                );
            }
        }
        for (at, label, what, why) in [
            (
                &sections.retention,
                "a retention",
                "a `retention:`",
                "Its records expire `expires_after:` from their last write, which is how long Redis keeps them.",
            ),
            (
                &sections.search,
                "a search",
                "a `search:`",
                "A search reads a full-text index, which only PostgreSQL keeps.",
            ),
            (
                &sections.audit,
                "an audit trail",
                "an `audit:`",
                "An audit trail's entries are kept in a database, in the same transaction as each change, and a write to Redis commits with no database.",
            ),
            (
                &sections.webhooks,
                "webhooks",
                "`webhooks:`",
                "The addresses a record registers are kept beside its events in a database, which a write to Redis doesn't commit with.",
            ),
            (
                &sections.person,
                "a person",
                "`person: true`",
                "Erasing and exporting a person find their records by the references to them, which only a database can search.",
            ),
        ] {
            if let Some(at) = at {
                refuse(out, at, label, what, why);
            }
        }
        for (field, at) in &sections.field_retentions {
            refuse(
                out,
                at,
                "a retention",
                &format!("`{field}`'s `retention:`"),
                "Its records expire `expires_after:` from their last write, which is how long Redis keeps every field.",
            );
        }
        for (field, at) in entity.fields.iter().zip(&self.spans.fields) {
            // A supplied id (chunk F2): a create's id that is taken is the
            // database's own refusal, and Redis keeps none.
            if field.supplied {
                refuse(
                    out,
                    at,
                    "a supplied `id`",
                    "a supplied `id`",
                    "A create that gives its record's `id` is refused when another record holds it, which a database's primary key says in the create's own statement; a record in Redis is written by its `id`, with nothing to refuse it.",
                );
            } else if field.file.is_some() {
                refuse(
                    out,
                    at,
                    "a `File`",
                    &format!("`{}`, a `File`", field.name),
                    "A store of files keeps a record of which records hold each file, in a database, so a file nothing holds is deleted; a record in Redis expires without it.",
                );
            } else if field.sealed.is_some() {
                refuse(
                    out,
                    at,
                    "a sealed field",
                    &format!("`{}`, a sealed field", field.name),
                    "A sealed field's bytes are re-sealed in batches when the key changes, which reads every record of the entity, and Redis can't list them.",
                );
            } else if field
                .reference
                .as_ref()
                .is_some_and(|reference| reference.on_delete.is_some())
            {
                refuse(
                    out,
                    at,
                    "a reference saying `on_delete:`",
                    &format!("`{}`'s `on_delete:`", field.name),
                    "`on_delete:` is what a database does to the records holding a foreign key when the record it refers to goes, and Redis keeps no foreign key: a record here keeps the `id` it holds until it expires.",
                );
            }
        }
    }

    /// The entity's `retention:` and its fields' (area 15, "Retention";
    /// chunk P2), once every field and the lifecycle are read: each read
    /// and checked, and kept where it reads cleanly.
    fn retentions(
        &mut self,
        path: &str,
        entity: &mut EntityModel,
        own: Option<(ast::Member, Span)>,
        lifecycle_span: Option<&Span>,
    ) {
        let lookup = self.lookup;
        let settings = |name: &str| lookup.setting(name).cloned();
        let holder = retention::Holder::entity(entity);
        for (field, key_span, member) in std::mem::take(&mut self.retentions) {
            let Some(at) = entity.fields.iter().position(|f| f.name == field) else {
                continue;
            };
            let read = retention::read(
                lookup,
                &settings,
                path,
                &holder,
                retention::On::Field(&field),
                &member,
                &key_span,
                &mut self.out,
            );
            let kept = retention::field_problems(
                entity,
                &entity.fields[at],
                &key_span,
                lifecycle_span,
                &mut self.out,
            );
            if let (Some(read), true) = (read, kept) {
                entity.fields[at].retention = Some(read);
                self.spans.field_retentions.push((field, key_span));
            }
        }
        if let Some((member, key_span)) = own {
            entity.retention = retention::read(
                lookup,
                &settings,
                path,
                &holder,
                retention::On::Entity,
                &member,
                &key_span,
                &mut self.out,
            );
            if entity.retention.is_some() {
                self.spans.retention = Some(key_span);
            }
        }
    }

    /// `person: true` (area 15, "The person"): whether it says so, or the
    /// problem with anything else written there (`type.setting_value`).
    fn person(&mut self, member: &ast::Member, key_span: &Span) -> bool {
        let value = member.value();
        if value.as_ref().is_some_and(|value| {
            crate::types::Const::from_expr(value) == crate::types::Const::Bool(true)
        }) {
            return true;
        }
        let at = value.as_ref().map_or_else(
            || key_span.clone(),
            |value| node_span(&key_span.path, value.syntax()),
        );
        self.out.push(
            Diagnostic::new(&rule::TYPE_SETTING_VALUE, "`person:` takes only `true`")
                .at(at, "not `true`")
                .reason("`person: true` says each record of the entity is a person, whose records erasing and exporting them find by following the references to it; an entity that isn't a person leaves the line out.")
                .next("Write `person: true`, or remove the line"),
        );
        false
    }

    fn too_long(&mut self, span: &Span, what: &str, physical: &str, kind: &str) {
        self.out.push(
            Diagnostic::new(
                &rule::DATA_NAME_TOO_LONG,
                format!("`{what}` is too long a name for a {kind}"),
            )
            .at(span.clone(), format!("{} characters", physical.len()))
            .reason(format!(
                "Its {kind} would be called `{physical}`, and PostgreSQL keeps names of at most {MAX_NAME} bytes, so a longer one would be cut and could clash with another."
            ))
            .next("Choose a shorter name"),
        );
    }

    fn unknown_section(
        &mut self,
        path: &str,
        node: &jadpo_syntax::SyntaxNode,
        written: &str,
        entity: &str,
    ) {
        let span = node_span(path, node);
        // `person:`, `retention:`, `search:` and `audit:` too, which aren't
        // in [`SECTIONS`] so that a field may still be named any of them.
        let near = nearest(
            written,
            SECTIONS.iter().copied().chain([
                "person",
                "retention",
                "search",
                "audit",
                "webhooks",
                "time_series",
            ]),
        );
        let mut problem = Diagnostic::new(
            &rule::DATA_UNKNOWN_SECTION,
            format!("`{written}` isn't something an entity holds"),
        )
        .at(span.clone(), "not a field or a section");
        let reason = "An entity's file holds only its data definition: fields (`name: Type`), and the sections `store:`, `unique:`, `indexes:`, `lifecycle:`, `caches:`, `policy:`, `membership:`, `person:`, `retention:`, `search:`, `audit:`, `webhooks:` and `time_series:`. Its identity is always the field `id`; actions, queries and failures go in the domain's own folders.";
        problem = match near {
            Some(near) if near != written => problem
                .reason(format!("{reason} Did you mean `{near}`?"))
                .next(format!("Use `{near}`")),
            _ => problem.reason(reason).next(format!(
                "Remove it from `{entity}`, or move it where it belongs"
            )),
        };
        self.out.push(problem);
    }

    /// `store: name`, as written, with where.
    fn store_value(&mut self, path: &str, member: &ast::Member, key_span: &Span) -> (String, Span) {
        match member.value() {
            Some(value) => {
                let span = node_span(path, value.syntax());
                match value {
                    Expr::NameRef(name) => (tree::name_ref_text(&name).unwrap_or_default(), span),
                    other => (tree::written(other.syntax()), span),
                }
            }
            None => (String::new(), key_span.clone()),
        }
    }

    /// The store an entity lives in, checked against the connections.
    fn placement(
        &mut self,
        store: Option<(String, Span)>,
        entity: &str,
        at: &Span,
        (fields, field_spans): (&[FieldModel], &[Span]),
    ) -> Option<String> {
        let databases = self.connections.databases();
        let Some((name, span)) = store else {
            if self
                .connections
                .kind(MAIN)
                .is_some_and(ConnectionKind::is_database)
            {
                return Some(MAIN.to_string());
            }
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_STORE_REQUIRED,
                    format!("`{entity}` names no store, and there is no `main`"),
                )
                .at(at.clone(), "which store?")
                .reason(format!(
                    "An entity lives in `main` unless its file says `store: <connection>`, and `app.jadpo` declares no database called `main`; its databases are {}.",
                    crate::and_list(&databases.iter().map(|d| format!("`{d}`")).collect::<Vec<_>>())
                ))
                .next(match databases.first() {
                    Some(first) => format!("Add `store: {first}` to `{entity}`"),
                    None => format!("Add `store: <connection>` to `{entity}`"),
                }),
            );
            return None;
        };
        match self.connections.kind(&name) {
            Some(ConnectionKind::Postgres | ConnectionKind::D1) => Some(name),
            // A vector needs pgvector, which only PostgreSQL has (area 21,
            // "Without pgvector"): said before Redis entities' own gap,
            // since it stays when they are built.
            Some(ConnectionKind::Redis) if let Some(at) = fields.iter().position(holds_vector) => {
                let field = &fields[at];
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_VECTOR_STORE_UNSUPPORTED,
                        format!("`{entity}.{}` is a vector, which `{name}` can't store", field.name),
                    )
                    .at(field_spans[at].clone(), "a vector, in Redis")
                    .reason(format!(
                        "A vector is kept in a column of pgvector, an extension of PostgreSQL, and `{name}` is a Redis connection. There is no fallback, since a search held anywhere else would behave differently from the one that was tested."
                    ))
                    .next(if self.connections.kind(MAIN) == Some(ConnectionKind::Postgres) {
                        format!("Remove `store: {name}` to keep `{entity}` in `main`, a PostgreSQL store")
                    } else if let Some(first) = databases.first() {
                        format!("Write `store: {first}` to keep `{entity}` in a PostgreSQL store")
                    } else {
                        format!("Declare a connection with `driver: Driver.postgres` in `app.jadpo`, and keep `{entity}` there")
                    }),
                );
                None
            }
            // An entity in Redis (area 5, "Entities in Redis"; chunk Q10):
            // what it can't keep is the entity's own to report.
            Some(ConnectionKind::Redis) => {
                let _ = span;
                Some(name)
            }
            found => {
                let what = match found {
                    Some(ConnectionKind::Package) => {
                        format!("`{name}` is a provider package's connection")
                    }
                    Some(_) => format!("`{name}` has no database driver"),
                    None => format!("`app.jadpo` declares no connection called `{name}`"),
                };
                let near = nearest(&name, databases.iter().map(String::as_str));
                let problem = Diagnostic::new(
                    &rule::DATA_STORE_UNKNOWN,
                    format!("`{name}` isn't a database `{entity}` can live in"),
                )
                .at(span.clone(), "not a database")
                .reason(format!(
                    "{what}; an entity's `store:` names a connection with `driver: Driver.postgres` or `driver: Driver.redis`, or `main` when `app.jadpo` declares no database."
                ));
                self.out.push(match near {
                    Some(near) => problem
                        .next(format!("Use `store: {near}`"))
                        .edit(span, near),
                    None => {
                        problem.next("Name a database connection, or declare one in `app.jadpo`")
                    }
                });
                None
            }
        }
    }

    /// What field `name` of `entity` reads, kept as JSON, by the names
    /// they were born with (area 5, "What a rename keeps"); `renamed` says
    /// whether any of them is other than its name now.
    fn json_reads(
        &self,
        entity: &str,
        name: &str,
        renamed: &mut bool,
    ) -> jadpo_graph::stored_json::Reads {
        let typed = Ty::Field(entity.to_string(), vec![name.to_string()]);
        let reads = columns::json_reads(self.lookup, columns::Born(Some(self.lookup)), &typed);
        *renamed = reads != columns::json_reads(self.lookup, columns::Born::NOW, &typed);
        reads
    }

    /// One field, with its data settings checked.
    fn field(&mut self, path: &str, entity: &str, name: &str, value: &Expr) -> Option<FieldModel> {
        let written = TypeRef::from_expr(value);
        let ty = self.lookup.resolve(&written);
        let born = entity_field_key(self.registry, entity, &[name.to_string()])
            .name()
            .rsplit('.')
            .next()
            .unwrap_or(name)
            .to_string();
        let nullable = self.lookup.is_nullable(&ty);
        let mut field = FieldModel {
            name: name.to_string(),
            column: born.clone(),
            born,
            ty: ty.clone(),
            nullable,
            sql_type: None,
            unique: false,
            generated: None,
            reference: None,
            immutable: false,
            supplied: false,
            allows: physical::Allows::default(),
            compound: None,
            range_item: None,
            fixed: Vec::new(),
            comment: None,
            json: None,
            builtin: None,
            scale: None,
            geometry: None,
            file: None,
            retention: None,
            erase: None,
            sealed: None,
            born_variants: None,
            json_renamed: false,
            total: None,
        };
        if ty.has_error() {
            // A type that names nothing is resolution's one error: the
            // field keeps what its settings say, and whether it was written
            // optional, so no rule that reads it reports a second.
            field.nullable = matches!(written, TypeRef::Nullable(_))
                || matches!(value, Expr::NullableExpr(_))
                || matches!(value, Expr::RecordExpr(record)
                    if matches!(record.expr(), Some(Expr::NullableExpr(_))));
            if let Expr::RecordExpr(record) = value {
                field.unique = tree::members(record.member_list())
                    .iter()
                    .any(|(key, member)| {
                        tree::name_text(key).as_deref() == Some("unique")
                            && member.value().as_ref().map(Const::from_expr)
                                == Some(Const::Bool(true))
                    });
            }
            return Some(field);
        }
        if let Some(inner) = holds_entity(self.lookup, &ty) {
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_ENTITY_IN_FIELD,
                    format!("`{entity}.{name}` holds a whole `{inner}`"),
                )
                .at(node_span(path, value.syntax()), format!("a `{inner}` record"))
                .reason(format!(
                    "An entity value is a snapshot, never stored inside another record; a field refers to a record by its identity, `{inner}.id`, which the database keeps as a foreign key."
                ))
                .next(format!("Store `{inner}.id` instead")),
            );
            return Some(field);
        }
        // Text for people is shown, never stored (area 10).
        if let Some(held) = holds_presentation(self.lookup, &ty, &mut Vec::new()) {
            let through = if held == "PresentationText" {
                String::new()
            } else {
                format!(", through `{held}`,")
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_PRESENTATION_TEXT_PERSISTENCE,
                    format!("`{entity}.{name}` would store text formatted for a person"),
                )
                .at(node_span(path, value.syntax()), "`PresentationText`, stored")
                .reason(format!(
                    "`{entity}.{name}`{through} holds `PresentationText`: text in one reader's language and zone, which another reader, a change of locale or a correction to the zone database would show differently, and which can't be read back as a time. A record keeps the value itself and formats it when it is shown."
                ))
                .next(format!(
                    "Store the `Instant`, `CalendarDate` or `ZonedTime` instead, and format `{entity}.{name}` in the output that shows it"
                )),
            );
            return Some(field);
        }
        // A secret value is never stored as itself (area 19, chunk 5.5r2):
        // what checking it needs back is kept sealed, in a field of its own
        // (chunk P9).
        let kept = sealed::kept_sealed(self.lookup, &ty);
        if kept.is_none()
            && let Some(secret) =
                crate::types::secrets::held_secret(self.lookup, &ty, &mut Vec::new())
        {
            self.out.push(crate::types::secrets::stored(
                entity,
                name,
                secret,
                node_span(path, value.syntax()),
            ));
            return Some(field);
        }
        let typed = Ty::Field(entity.to_string(), vec![name.to_string()]);
        let born_names = columns::Born(Some(self.lookup));
        field.allows = columns::allows(self.lookup, born_names, &typed);
        if let Ty::Named(enum_name) = self.lookup.structure(&typed)
            && jadpo_std::standard::stored_by_code(&enum_name).is_none()
            && let Some(stored) = columns::born_variants(self.lookup, born_names, &typed)
            && stored.iter().any(|(now, stored)| now != stored)
        {
            field.born_variants = Some(stored);
        }
        if let Ty::Prim(builtin) = self.lookup.structure(ty.strip_nullable()) {
            field.builtin = Some(builtin);
        }
        field.scale = self
            .lookup
            .rule_chain(ty.strip_nullable())
            .into_iter()
            .find_map(|(_, rules)| rules.scale);
        // A token or a key is shown once and kept only as its verifier, by
        // the runtime (area 8), in a column of its own or inside a value
        // stored as JSON (chunk 5.9b).
        if let Some(credential) = held_credential(self.lookup, &ty, &mut Vec::new()) {
            let (what, kept, given) = match credential {
                jadpo_std::Builtin::ApiToken => ("An API token", "an API token", "token"),
                jadpo_std::Builtin::WebhookSecret => {
                    ("A webhook's secret", "a webhook's secret", "secret")
                }
                jadpo_std::Builtin::ClientSecret => {
                    ("A client's secret", "an OAuth client's secret", "secret")
                }
                jadpo_std::Builtin::SignInCode => ("A sign-in code", "a sign-in code", "code"),
                jadpo_std::Builtin::SignInToken => {
                    ("A sign-in link's token", "a sign-in link's token", "token")
                }
                _ => ("A service key", "a service key", "key"),
            };
            let reason = if credential == jadpo_std::Builtin::SignInCode {
                "A sign-in code is made as the email carrying it is sent, and the runtime keeps only its verifier, so a copy of the database signs no one in; the application's own email and sending are given it only to send it.".to_string()
            } else if credential == jadpo_std::Builtin::SignInToken {
                "A sign-in link's token is made as the email carrying it is sent, and the runtime keeps only its verifier, so a copy of the database signs no one in; the application's own route is given it only to redeem it.".to_string()
            } else if credential == jadpo_std::Builtin::ClientSecret {
                "An OAuth client's secret is shown once, in the output of the action that registers the client, and the runtime keeps only its verifier, so a copy of the database lets no client in.".to_string()
            } else if credential == jadpo_std::Builtin::WebhookSecret {
                "A webhook's secret is shown once, in the output of the action that registers its address, and the runtime keeps it sealed with the application's `field_encryption_key:` beside the address, where only its deliveries open it.".to_string()
            } else {
                format!(
                    "{what} is shown once, in the output of the action that issues it, and the runtime keeps only its verifier, so a copy of the database signs no one in."
                )
            };
            let next = if credential == jadpo_std::Builtin::SignInCode {
                format!("Remove `{name}`; send the code, never keep it")
            } else if credential == jadpo_std::Builtin::SignInToken {
                format!("Remove `{name}`; redeem the token, never keep it")
            } else {
                format!(
                    "Remove `{name}`, and give the {given} in the output of the action that {}",
                    if credential == jadpo_std::Builtin::WebhookSecret {
                        "registers its address"
                    } else if credential == jadpo_std::Builtin::ClientSecret {
                        "registers the client"
                    } else {
                        "issues it"
                    }
                )
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_AUTH_CREDENTIAL_STORED,
                    format!("`{entity}.{name}` keeps {kept}"),
                )
                .at(node_span(path, value.syntax()), "a secret, stored")
                .reason(reason)
                .next(next),
            );
            return Some(field);
        }
        let sealing = self.sealing(path, entity, name, value, &ty, kept);
        if let Some(holds) = sealing {
            // Kept whole in one `bytea` whatever its type, which only Jadpo
            // reads. What its type allows is recorded as it always is, so a
            // change to it is seen, and a structured value's reads besides.
            if let Ok(column) = column_type(self.lookup, &ty)
                && column == "jsonb"
            {
                field.allows = physical::Allows {
                    json: Some(self.json_reads(entity, name, &mut field.json_renamed)),
                    ..physical::Allows::default()
                };
            }
            field.builtin = None;
            field.scale = None;
            field.sealed = Some(holds);
            field.sql_type = Some("bytea".to_string());
        }
        match column_type(self.lookup, &ty) {
            // Read above.
            _ if field.sealed.is_some() => {}
            // A geometry is stored in a PostGIS `geography` column, checked
            // to hold its type's geometry in WGS84 (area 20, chunk 5.5u4).
            Ok(sql) if sql == "geography" && geometry_of(self.lookup, &ty).is_some() => {
                field.geometry = geometry_of(self.lookup, &ty);
                field.sql_type = Some(sql);
            }
            // A vector is stored in a pgvector `vector` column, fixed to its
            // type's `dimensions:` where it has them (area 21, chunk
            // 5.5v1). The column keeps its length, and pgvector its 1 to
            // 16,000 items, so no length is checked beside it.
            Ok(sql) if sql == "vector" => {
                let dimensions = self
                    .lookup
                    .rule_chain(&Ty::Field(entity.to_string(), vec![name.to_string()]))
                    .iter()
                    .find_map(|(_, rules)| rules.dimensions);
                field.sql_type = Some(match dimensions {
                    Some(n) => format!("vector({n})"),
                    None => sql,
                });
                field.allows.min_length = None;
                field.allows.max_length = None;
            }
            // A structured value is stored whole as its type's JSON, which
            // the route codec writes and reads back with the field's rules
            // (area 5, "Storage types"): a standard collection (chunk
            // 5.5w2b), or an application's enum with data, object, list,
            // set or map (chunk 5.9b), made of what that JSON can hold.
            Ok(sql) if sql == "jsonb" => {
                let shown = ty.strip_nullable().to_string();
                match json_form::no_json_form(
                    self.lookup,
                    &ty,
                    &mut BTreeSet::new(),
                    json_form::JsonUse::Store,
                ) {
                    Some((offending, what)) => {
                        let held = if offending == shown {
                            format!("`{entity}.{name}` is `{shown}`")
                        } else {
                            format!("`{entity}.{name}` holds `{offending}`")
                        };
                        self.out.push(
                            Diagnostic::new(
                                &rule::DATA_FIELD_WITHOUT_JSON,
                                format!("`{entity}.{name}` can't be stored as JSON"),
                            )
                            .at(
                                node_span(path, value.syntax()),
                                format!("`{offending}` has no stored form"),
                            )
                            .reason(format!(
                                "A structured field is stored whole as `jsonb` holding its type's JSON, made of values built on the built-in and standard types, enums, and objects made of them, in lists, sets and maps; {held}, {what}."
                            ))
                            .next(format!(
                                "Store what `{entity}.{name}` needs in an `Object` of the application's, or in fields of its own"
                            )),
                        );
                    }
                    None => field.json = Some(shown),
                }
                // The snapshot records the column as `jsonb` and what its
                // type reads, every rule inside the JSON included, which
                // no migration's SQL reads but `jadpo migrate apply` checks
                // stored values against (chunk 5.9c).
                field.allows = physical::Allows {
                    json: Some(self.json_reads(entity, name, &mut field.json_renamed)),
                    ..physical::Allows::default()
                };
                field.sql_type = Some(sql);
            }
            Ok(sql) => {
                // A compound standard type (area 19): `Money`, built in, or
                // an object stored in a column per part (`PostalAddress`,
                // chunk 5.5l).
                let structure = self.lookup.structure(&ty);
                let object = match &structure {
                    Ty::Named(name) | Ty::Opaque(name, _) => jadpo_std::standard_type(name),
                    _ => None,
                };
                // A range's ends' type, which its column and its reading
                // need (chunk 5.5w).
                if let Ty::Opaque(name, args) = &structure
                    && name == jadpo_std::RANGE
                    && let [item] = args.as_slice()
                {
                    field.range_item = self.lookup.representation(item).map(|item| item.name());
                }
                field.compound = self
                    .lookup
                    .representation(&ty)
                    .and_then(jadpo_std::standard::of_builtin)
                    .or(object)
                    .filter(|entry| !entry.columns().is_empty())
                    .map(|entry| entry.name);
                if let Some(jadpo_std::Builtin::Quantity(kind)) = self.lookup.representation(&ty) {
                    field.comment = Some(jadpo_std::standard::storage::unit_comment(kind));
                }
                // The columns its type fixes, each held to its currency by a
                // check constraint.
                if let Some(entry) = field.compound_entry() {
                    let field_ty = Ty::Field(entity.to_string(), vec![name.to_string()]);
                    let chain = self.lookup.rule_chain(&field_ty);
                    for (suffix, fixed) in entry.fixed_parts() {
                        if let Some(code) = chain
                            .iter()
                            .find_map(|(_, rules)| fixed.of(rules))
                            .and_then(jadpo_std::money::code)
                        {
                            field.fixed.push((suffix, code.to_string()));
                        }
                    }
                }
                field.sql_type = Some(sql);
            }
            Err(what) => {
                self.out.push(
                    Diagnostic::new(
                        &rule::TOOLCHAIN_NOT_BUILT_YET,
                        format!("Storing a `{what}` field isn't built yet"),
                    )
                    .at(node_span(path, value.syntax()), "no column type yet")
                    .reason(format!(
                        "Every stored field has a column type (Entities, stores and migrations), and `{what}` has none in this compiler yet."
                    ))
                    .next(format!("Store `{entity}.{name}` as another type for now")),
                );
            }
        }
        let target = match ty.strip_nullable() {
            Ty::Field(host, rest)
                if rest.len() == 1
                    && rest[0] == "id"
                    && self.lookup.base(host) == Some(FieldsBase::Entity) =>
            {
                Some(host.clone())
            }
            _ => None,
        };
        let settings = match value {
            Expr::RecordExpr(record) => tree::members(record.member_list()),
            _ => Vec::new(),
        };
        let file = matches!(
            self.lookup.structure(ty.strip_nullable()),
            Ty::Opaque(held, args) if held == jadpo_std::files::FILE && args.is_empty()
        );
        if file {
            field.file = self.file_field(path, entity, name, value, &settings);
        }
        let mut on_delete: Option<(OnDelete, Span)> = None;
        for (key, member) in settings {
            let Some(word) = tree::name_text(&key) else {
                continue;
            };
            let key_span = node_span(path, key.syntax());
            let value_span = member
                .value()
                .map_or(key_span.clone(), |v| node_span(path, v.syntax()));
            let names = member.value().as_ref().map(path_names).unwrap_or_default();
            match word.as_str() {
                "generated" => match names.as_slice() {
                    [host, variant]
                        if host == Generated::NAME && Generated::from_name(variant).is_some() =>
                    {
                        field.generated = Generated::from_name(variant);
                        let instant =
                            self.lookup.representation(&ty) == Some(jadpo_std::Builtin::Instant);
                        if !instant || nullable {
                            self.out.push(
                                Diagnostic::new(
                                    &rule::DATA_GENERATED_TYPE,
                                    format!("`{entity}.{name}` can't be generated"),
                                )
                                .at(key_span, if nullable { "can be `none`" } else { "not an `Instant`" })
                                .reason("A generated field is a required `Instant` set from the operation's clock, on create or on every change; code never assigns it.")
                                .next(if nullable {
                                    format!("Make `{name}` required, or remove `generated:`")
                                } else {
                                    format!("Type `{name}` as `Instant`, or remove `generated:`")
                                }),
                            );
                        }
                    }
                    _ => self.setting_value(
                        value_span,
                        "generated",
                        "`Generated.on_create` or `Generated.on_change`",
                    ),
                },
                // Read above, by `sealing`.
                "encrypted" => {}
                "unique" => match member.value().as_ref().map(Const::from_expr) {
                    // Sealed twice, one value's bytes differ, so no unique
                    // rule could compare it (area 15; chunk P9).
                    Some(Const::Bool(true)) if field.sealed.is_some() => {
                        self.out.push(sealed::used(
                            entity,
                            name,
                            "A unique rule",
                            key_span,
                            format!("Remove `unique:` from `{name}`, or `encrypted:`"),
                        ));
                    }
                    // A value stored whole as JSON is keyed by the digest
                    // of its JSON (chunk Q2), which tells two values apart
                    // only where the codec writes one spelling for each.
                    Some(Const::Bool(true))
                        if field.json.is_some()
                            && let Some(problem) =
                                self.unique_spelled_two_ways(entity, name, key_span.clone()) =>
                    {
                        self.out.push(problem);
                    }
                    Some(Const::Bool(true)) => field.unique = true,
                    _ => self.setting_value(value_span, "unique", "`true`"),
                },
                "immutable" => match member.value().as_ref().map(Const::from_expr) {
                    Some(Const::Bool(true)) => field.immutable = true,
                    Some(Const::Bool(false)) => {}
                    _ => self.setting_value(value_span, "immutable", "`true` or `false`"),
                },
                // A create may give the record's `id` (area 5, "Ids the
                // client makes"; chunk F2): a setting of `id` alone.
                "supplied" if name != "id" => {
                    self.out.push(
                        Diagnostic::new(
                            &rule::TYPE_UNKNOWN_SETTING,
                            "`supplied` is a setting of an entity's `id`",
                        )
                        .at(key_span, "not the `id`")
                        .reason(format!(
                            "`supplied: true` lets a create give its record's `id`, which a client made; `{entity}.{name}` is another field, which a create gives or Jadpo generates."
                        ))
                        .next("Remove `supplied:`"),
                    );
                }
                "supplied" => match member.value().as_ref().map(Const::from_expr) {
                    Some(Const::Bool(true)) => field.supplied = true,
                    Some(Const::Bool(false)) => {}
                    _ => self.setting_value(value_span, "supplied", "`true` or `false`"),
                },
                // A field's own grants narrow its entity's (area 9, "Field
                // restrictions"), read by `crate::policy`.
                "policy" => {}
                // Read once every field is (area 15; chunk P2).
                "retention" => {
                    self.retentions
                        .push((name.to_string(), key_span, member.clone()));
                }
                // A `File` field's, read above (area 16).
                "store" | "max_size" | "types" if !file => {
                    self.out.push(
                        Diagnostic::new(
                            &rule::TYPE_UNKNOWN_SETTING,
                            format!("`{word}` is a `File` field's setting"),
                        )
                        .at(key_span, "not a `File` field")
                        .reason(format!(
                            "`store:`, `max_size:` and `types:` say where a `File` field's bytes are kept, how many it holds and which types it takes (Built-in services); `{entity}.{name}` isn't a `File`."
                        ))
                        .next(format!("Remove `{word}`")),
                    );
                }
                // What erasing a person does to this record (area 15;
                // chunk P3), checked against the whole data model by
                // `crate::erasure`.
                "erase" => match names.as_slice() {
                    [host, variant]
                        if host == jadpo_std::Erasure::NAME
                            && jadpo_std::Erasure::from_name(variant).is_some() =>
                    {
                        field.erase = jadpo_std::Erasure::from_name(variant);
                        self.spans
                            .field_erasures
                            .push((name.to_string(), key_span, value_span));
                    }
                    _ => self.setting_value(
                        value_span,
                        "erase",
                        "`Erasure.deleted`, `Erasure.anonymised` or `Erasure.retained`",
                    ),
                },
                // What it totals, checked once every entity is read
                // (chunk Q17).
                "total" => {
                    if let Some(value) = member.value() {
                        field.total = totals::written(path, entity, name, &value, &mut self.out);
                    }
                }
                "on_delete" => match names.as_slice() {
                    [host, variant]
                        if host == OnDelete::NAME && OnDelete::from_name(variant).is_some() =>
                    {
                        on_delete = OnDelete::from_name(variant).map(|o| (o, value_span));
                    }
                    _ => self.setting_value(
                        value_span,
                        "on_delete",
                        "`OnDelete.restricted`, `OnDelete.cascade` or `OnDelete.cleared`",
                    ),
                },
                _ => {}
            }
        }
        match (&target, &on_delete) {
            // A reference that says nothing is reported with its links
            // (`link_problems`), since one to a person in another store
            // isn't asked for an `on_delete:`.
            (None, Some((_, at))) => self.out.push(
                Diagnostic::new(
                    &rule::DATA_ON_DELETE_NOT_REFERENCE,
                    format!("`{entity}.{name}` isn't a reference"),
                )
                .at(at.clone(), "nothing to delete")
                .reason("`on_delete:` says what deleting a referenced record does, so it belongs only on a field typed `X.id`.")
                .next("Remove `on_delete:`"),
            ),
            (Some(target), Some((OnDelete::Cleared, at))) if !nullable => self.out.push(
                Diagnostic::new(
                    &rule::DATA_CLEARED_REQUIRED_REFERENCE,
                    format!("`{entity}.{name}` can't be cleared"),
                )
                .at(at.clone(), "the field can't be `none`")
                .reason(format!(
                    "`OnDelete.cleared` sets the reference to `none` when the `{target}` is deleted, which only an optional reference (`{target}.id?`) can hold."
                ))
                .next(format!("Make it `{target}.id?`, or use `OnDelete.restricted` or `OnDelete.cascade`")),
            ),
            _ => {}
        }
        field.reference = target.map(|target| Reference {
            target,
            on_delete: on_delete.map(|(o, _)| o),
        });
        if field.sealed.is_some() {
            self.sealed_holds_up(path, entity, value, &field);
        }
        Some(field)
    }

    /// A `File` field's settings (area 16, "Files"; chunk 6.4b): `store:`
    /// naming a `files` connection, `max_size:` a size literal, and
    /// `types:` a list of `FileType`'s variants.
    fn file_field(
        &mut self,
        path: &str,
        entity: &str,
        name: &str,
        value: &Expr,
        settings: &[(ast::Name, ast::Member)],
    ) -> Option<FileField> {
        let setting = |word: &str| {
            settings
                .iter()
                .find(|(key, _)| tree::name_text(key).as_deref() == Some(word))
        };
        let at = node_span(path, value.syntax());
        let problem = |out: &mut Vec<Diagnostic>,
                       span: Span,
                       title: String,
                       label: &str,
                       reason: String,
                       next: String| {
            out.push(
                Diagnostic::new(&rule::DATA_FILE_FIELD_INVALID, title)
                    .at(span, label.to_string())
                    .reason(reason)
                    .next(next),
            );
        };
        let stores: Vec<String> = self
            .connections
            .declared
            .iter()
            .filter(|(_, kind)| *kind == ConnectionKind::Files)
            .map(|(store, _)| store.clone())
            .collect();
        let listed = || {
            if stores.is_empty() {
                "and `app.jadpo` declares none".to_string()
            } else {
                format!(
                    "and `app.jadpo` declares {}",
                    crate::and_list(&stores.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>())
                )
            }
        };
        let store = match setting("store") {
            None => {
                problem(
                    &mut self.out,
                    at.clone(),
                    format!("`{entity}.{name}` names no store for its bytes"),
                    "no `store:`",
                    format!(
                        "A `File` field's bytes live in a connection that provides `files`, `driver: Driver.disk` or a store of its own, which its `store:` names, {}.",
                        listed()
                    ),
                    match stores.first() {
                        Some(first) => format!("Add `store: {first}` to `{name}`'s block"),
                        None => format!(
                            "Declare a connection with `driver: Driver.disk` in `app.jadpo`, and name it in `{name}`'s `store:`"
                        ),
                    },
                );
                None
            }
            Some((_, member)) => {
                let (written, span) = self.store_value(path, member, &at);
                if self.connections.kind(&written) == Some(ConnectionKind::Files) {
                    Some(written)
                } else {
                    let what = match self.connections.kind(&written) {
                        Some(_) => format!("`{written}` is a connection that keeps no files"),
                        None => format!("`{written}` is no connection"),
                    };
                    problem(
                        &mut self.out,
                        span,
                        format!("`{entity}.{name}`'s `store:` isn't a store of files"),
                        "not a `files` connection",
                        format!(
                            "A `File` field's `store:` names a connection that provides `files`; {what}, {}.",
                            listed()
                        ),
                        match stores.first() {
                            Some(first) => format!("Write `store: {first}`"),
                            None => "Declare a connection with `driver: Driver.disk` in `app.jadpo`, and name it here".to_string(),
                        },
                    );
                    None
                }
            }
        };
        let max_size = match setting("max_size").map(|(key, member)| (key, member.value())) {
            None => {
                problem(
                    &mut self.out,
                    at.clone(),
                    format!("`{entity}.{name}` doesn't say how large a file it holds"),
                    "no `max_size:`",
                    "A `File` field's `max_size:` is the most bytes it holds, written as a size such as `5mb`: an upload past it is refused, and it decides whether `store.read` may read the file whole.".to_string(),
                    format!("Add `max_size:` to `{name}`'s block, such as `max_size: 5mb`"),
                );
                None
            }
            Some((key, given)) => {
                let written = given
                    .as_ref()
                    .map(|v| tree::written(v.syntax()))
                    .unwrap_or_default();
                match jadpo_std::files::size(&written) {
                    Some(bytes) if bytes > 0 => Some(bytes),
                    _ => {
                        let span = given.as_ref().map_or_else(
                            || node_span(path, key.syntax()),
                            |v| node_span(path, v.syntax()),
                        );
                        problem(
                            &mut self.out,
                            span,
                            format!("`{entity}.{name}`'s `max_size:` isn't a size"),
                            "not a size",
                            "`max_size:` is a whole number of bytes, kilobytes, megabytes or gigabytes, written `700b`, `512kb`, `5mb` or `2gb`, each a thousand times the last.".to_string(),
                            "Write the size as a whole number and its unit, such as `5mb`".to_string(),
                        );
                        None
                    }
                }
            }
        };
        let mut types = Vec::new();
        if let Some((_, member)) = setting("types") {
            let items: Option<Vec<Expr>> = match member.value() {
                Some(Expr::ListExpr(list)) => Some(list.exprs().collect()),
                _ => None,
            };
            let mut wrong: Option<Span> = None;
            match items {
                Some(items) if !items.is_empty() => {
                    for item in items {
                        match path_names(&item).as_slice() {
                            [host, variant]
                                if host == jadpo_std::FILE_TYPE
                                    && jadpo_std::FILE_TYPES.iter().any(|(v, _)| v == variant) =>
                            {
                                if !types.contains(variant) {
                                    types.push(variant.clone());
                                }
                            }
                            _ => {
                                wrong.get_or_insert(node_span(path, item.syntax()));
                            }
                        }
                    }
                }
                _ => {
                    wrong = Some(
                        member
                            .value()
                            .map_or_else(|| at.clone(), |v| node_span(path, v.syntax())),
                    );
                }
            }
            if let Some(span) = wrong {
                let known: Vec<String> = jadpo_std::FILE_TYPES
                    .iter()
                    .map(|(variant, _)| format!("`FileType.{variant}`"))
                    .collect();
                problem(
                    &mut self.out,
                    span,
                    format!("`{entity}.{name}`'s `types:` isn't a list of file types"),
                    "not a `FileType`",
                    format!(
                        "`types:` lists the types a `File` field takes, each one of `FileType`'s: {}.",
                        crate::and_list(&known)
                    ),
                    "List the file types it takes, such as `types: [FileType.csv]`".to_string(),
                );
            }
        }
        Some(FileField {
            store: store?,
            max_size: max_size?,
            types,
        })
    }

    fn setting_value(&mut self, span: Span, setting: &str, takes: &str) {
        self.out.push(
            Diagnostic::new(
                &rule::TYPE_SETTING_VALUE,
                format!("`{setting}` takes {takes}"),
            )
            .at(span, "not one of these")
            .reason(format!("A field's `{setting}:` setting is one of {takes}."))
            .next(format!("Give `{setting}` {takes}")),
        );
    }

    /// An `IndexKind.hnsw` entry's vector and tuning, checked: one field
    /// holding a vector of fixed length, at most 4,000 dimensions, and
    /// `m:` and `ef_construction:` whole numbers within pgvector's bounds,
    /// `ef_construction` at least twice `m` (area 21, "The index").
    fn hnsw_index(
        &mut self,
        entity: &EntityModel,
        rule_name: &str,
        fields: &[String],
        at: &Span,
        tuning: &[(&'static str, Option<Expr>, Span, Span)],
    ) -> Option<HnswIndex> {
        let vector = match fields {
            [only] => entity
                .fields
                .iter()
                .find(|f| f.name == *only)
                .filter(|f| f.compound.is_none())
                .and_then(|f| {
                    let dimensions = f
                        .sql_type
                        .as_deref()?
                        .strip_prefix("vector(")?
                        .strip_suffix(')')?
                        .parse::<u64>()
                        .ok()?;
                    let ty = queries::vector_type(
                        self.lookup,
                        &Ty::Field(entity.name.clone(), vec![f.name.clone()]),
                    )?;
                    Some((f, ty, dimensions))
                }),
            _ => None,
        };
        let Some((field, vector, dimensions)) = vector else {
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_SETTING_VALUE,
                    format!("The HNSW index `{rule_name}` isn't on one vector field of fixed length"),
                )
                .at(at.clone(), "hnsw")
                .reason("An HNSW index is pgvector's, on one field whose type is built on `Vector` with `dimensions:`, which `nearest` searches (AI, \"The index\").")
                .next(format!("List one such field in `{rule_name}`, or leave `kind:` out")),
            );
            return None;
        };
        if dimensions > queries::MOST_HALF_INDEXED_DIMENSIONS {
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_SETTING_VALUE,
                    format!("`{}.{}` is too long for an HNSW index", entity.name, field.name),
                )
                .at(at.clone(), format!("{} dimensions", queries::grouped(dimensions)))
                .reason(format!(
                    "pgvector's HNSW index takes a vector of up to {} dimensions, at half precision, and `{vector}` has {}, so no index can hold it; a `nearest` query on it reads every record (`query.nearest_exact`).",
                    queries::grouped(queries::MOST_HALF_INDEXED_DIMENSIONS),
                    queries::grouped(dimensions)
                ))
                .next(format!(
                    "Remove `{rule_name}`, or give `{vector}` at most {} `dimensions:`",
                    queries::grouped(queries::MOST_HALF_INDEXED_DIMENSIONS)
                )),
            );
            return None;
        }
        // Each setting a whole number within pgvector's bounds.
        let mut with: Vec<(String, u32)> = Vec::new();
        let mut spans: BTreeMap<&str, Span> = BTreeMap::new();
        let mut broken = false;
        for (setting, value, key_span, value_span) in tuning {
            let (least, most, default) = if *setting == "m" {
                HNSW_M
            } else {
                HNSW_EF_CONSTRUCTION
            };
            let what = if *setting == "m" {
                "how many neighbours each vector links to in pgvector's HNSW index: more finds the nearest more reliably, but builds slower and takes more space"
            } else {
                "how many candidates pgvector weighs as it links each vector into its HNSW index: more finds the nearest more reliably, but builds slower"
            };
            if with.iter().any(|(name, _)| name == setting) {
                broken = true;
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_DUPLICATE_RULE,
                        format!("The index `{rule_name}` sets `{setting}` twice"),
                    )
                    .at(key_span.clone(), "set again")
                    .reason(format!("An index's `{setting}:` has one value."))
                    .next(format!("Remove the second `{setting}`")),
                );
                continue;
            }
            let whole = match value.as_ref().map(Const::from_expr) {
                Some(Const::Number {
                    value: n,
                    decimal: false,
                }) => u64::try_from(n.mantissa).ok(),
                _ => None,
            };
            let label = match whole {
                Some(n) if n < least => format!("below {least}"),
                Some(n) if n > most => format!("above {}", queries::grouped(most)),
                Some(_) => String::new(),
                None => "not a whole number".to_string(),
            };
            if !label.is_empty() {
                broken = true;
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_SETTING_VALUE,
                        format!(
                            "`{setting}` takes a whole number from {least} to {}",
                            queries::grouped(most)
                        ),
                    )
                    .at(value_span.clone(), label)
                    .reason(format!(
                        "`{setting}` is {what}. pgvector takes {least} to {}, and {default} when it isn't set.",
                        queries::grouped(most)
                    ))
                    .next(format!(
                        "Give `{setting}` a value from {least} to {}, or leave it out for {default}",
                        queries::grouped(most)
                    )),
                );
                continue;
            }
            let value = u32::try_from(whole.unwrap_or_default()).unwrap_or_default();
            spans.insert(setting, value_span.clone());
            with.push(((*setting).to_string(), value));
        }
        if broken {
            return None;
        }
        // pgvector builds no index weighing fewer candidates than twice
        // each vector's links.
        let set = |name: &str| {
            with.iter()
                .find(|(setting, _)| setting == name)
                .map(|(_, value)| u64::from(*value))
        };
        let m = set("m").unwrap_or(HNSW_M.2);
        let ef_construction = set("ef_construction").unwrap_or(HNSW_EF_CONSTRUCTION.2);
        if ef_construction < 2 * m {
            let (headline, place, label, next) = match (set("m"), set("ef_construction")) {
                (_, Some(_)) => (
                    format!("`ef_construction` is {ef_construction}, less than twice `m`"),
                    spans.get("ef_construction"),
                    format!("below {}", 2 * m),
                    format!(
                        "Give `ef_construction` at least {}, or a smaller `m`",
                        2 * m
                    ),
                ),
                _ => (
                    format!("`m` is {m}, more than half of `ef_construction`"),
                    spans.get("m"),
                    format!("above {}", ef_construction / 2),
                    format!(
                        "Give `ef_construction` at least {}, or `m` at most {}",
                        2 * m,
                        ef_construction / 2
                    ),
                ),
            };
            let shown = |name: &str, value: u64, default: u64| {
                if set(name).is_some() {
                    format!("{value}")
                } else {
                    format!("{default} when it isn't set")
                }
            };
            self.out.push(
                Diagnostic::new(&rule::TYPE_SETTING_VALUE, headline)
                    .at(place.cloned().unwrap_or_else(|| at.clone()), label)
                    .reason(format!(
                        "pgvector weighs at least twice as many candidates as each vector's links as it builds an HNSW index, and refuses to build one with fewer; here `m` is {} and `ef_construction` {}.",
                        shown("m", m, HNSW_M.2),
                        shown("ef_construction", ef_construction, HNSW_EF_CONSTRUCTION.2)
                    ))
                    .next(next),
            );
            return None;
        }
        Some(HnswIndex {
            metric: queries::metric(self.lookup, &vector),
            dimensions,
            with,
        })
    }

    /// `data.unique_decimal_places`: a unique rule over `entity.field`,
    /// kept whole as its JSON, whose type holds a value its JSON can write
    /// two ways, a percentage or a standard type holding one, so the key, the digest of that JSON, could let two
    /// values code calls `==` both in (chunk Q2).
    fn unique_spelled_two_ways(&self, entity: &str, field: &str, at: Span) -> Option<Diagnostic> {
        let ty = Ty::Field(entity.to_string(), vec![field.to_string()]);
        let held = queries::kept::spelled_two_ways(self.lookup, &ty)?;
        Some(
            Diagnostic::new(
                &rule::DATA_UNIQUE_DECIMAL_PLACES,
                format!("`{entity}.{field}` can be written two ways, so no unique rule can compare it"),
            )
            .at(at, "kept as JSON")
            .reason(format!(
                "`{entity}.{field}` is kept as its JSON, and a unique rule compares the digest of that JSON; it holds {held}, whose JSON keeps its places, so `12.5%` and `12.50%` are `==` in code but written differently, and the rule would let both in."
            ))
            .next("Hold a decimal whose type has a `scale:` instead, or leave the field out of the unique rule"),
        )
    }

    /// The rules in a `unique:` or `indexes:` section.
    fn rules(
        &mut self,
        path: &str,
        entity: &EntityModel,
        member: &ast::Member,
        unique: bool,
    ) -> Vec<ListRule> {
        let section = if unique { "unique" } else { "indexes" };
        let what = if unique { "unique rule" } else { "index" };
        let a_what = if unique { "a unique rule" } else { "an index" };
        let Some(list) = member.block() else {
            let at = member
                .value()
                .map_or_else(|| member.syntax().clone(), |v| v.syntax().clone());
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_FIELD_LIST_REQUIRED,
                    format!("`{section}:` holds named lists of fields"),
                )
                .at(node_span(path, &at), "not a block")
                .reason(format!(
                    "`{section}:` is a block of named {what}s, each a list of the entity's fields: `{section}: {{ name: [field, other] }}`."
                ))
                .next(format!("Write `{section}: {{ ... }}`")),
            );
            return Vec::new();
        };
        let mut out: Vec<ListRule> = Vec::new();
        // Where each rule kept in `out` is written.
        let mut spans: Vec<Span> = Vec::new();
        for (name, rule_member) in tree::members(Some(list)) {
            let Some(rule_name) = tree::name_text(&name) else {
                continue;
            };
            let span = node_span(path, name.syntax());
            // An index with options: `{ fields: [spot], kind:
            // IndexKind.geographic }` (area 5, "Indexes"; area 20; chunk
            // 5.5u4).
            let mut kind: Option<(IndexKind, Span)> = None;
            let mut listed = None;
            // An HNSW index's tuning, each with where its key and value are.
            let mut tuning: Vec<(&'static str, Option<Expr>, Span, Span)> = Vec::new();
            if !unique && let Some(options) = rule_member.block() {
                let mut broken = false;
                for (key, option) in tree::members(Some(options)) {
                    let Some(word) = tree::name_text(&key) else {
                        continue;
                    };
                    let key_span = node_span(path, key.syntax());
                    let value_span = option
                        .value()
                        .map_or(key_span.clone(), |v| node_span(path, v.syntax()));
                    match word.as_str() {
                        "fields" => listed = Some(option.value()),
                        "kind" => {
                            match option
                                .value()
                                .as_ref()
                                .map(path_names)
                                .unwrap_or_default()
                                .as_slice()
                            {
                                [host, variant]
                                    if host == IndexKind::NAME
                                        && IndexKind::from_name(variant).is_some() =>
                                {
                                    kind = IndexKind::from_name(variant).map(|k| (k, value_span));
                                }
                                // A full-text index is the entity's
                                // `search:` (area 5, "Special kinds of
                                // index"; area 16, chunk B12).
                                [host, variant]
                                    if host == IndexKind::NAME
                                        && FULL_TEXT.contains(&variant.as_str()) =>
                                {
                                    broken = true;
                                    self.out.push(
                                        Diagnostic::new(
                                            &rule::TYPE_SETTING_VALUE,
                                            "A full-text index is the entity's `search:`",
                                        )
                                        .at(value_span, "not an index kind")
                                        .reason("Searching records by words is one declaration, the entity's `search:` section, which gives the index, keeps it up to date, writes its migration and lets a query find records with `matches` (Built-in services, \"Search\"), rather than an index and conditions written by hand.")
                                        .next(format!("Remove this index, and add `search: {{ fields: [...] language: SearchLanguage.english }}` to `{}`", entity.name)),
                                    );
                                }
                                _ => {
                                    broken = true;
                                    self.out.push(
                                        Diagnostic::new(
                                            &rule::TYPE_SETTING_VALUE,
                                            "`kind` takes `IndexKind.geographic`, `IndexKind.hnsw` or `IndexKind.json`",
                                        )
                                        .at(value_span, "not an index kind")
                                        .reason("An index's `kind:` names a special kind of index the store builds: `IndexKind.geographic`, a GiST index on a geometry field (Geospatial, \"Indexes\"), `IndexKind.hnsw`, pgvector's index on a vector field (AI, \"The index\"), or `IndexKind.json`, a GIN index on a field kept as JSON (Entities, stores and migrations, \"Special kinds of index\"). An index without `kind:` is an ordinary one.")
                                        .next("Write `kind: IndexKind.geographic`, `kind: IndexKind.hnsw` or `kind: IndexKind.json`, or leave `kind:` out"),
                                    );
                                }
                            }
                        }
                        "m" => tuning.push(("m", option.value(), key_span, value_span)),
                        "ef_construction" => {
                            tuning.push(("ef_construction", option.value(), key_span, value_span));
                        }
                        other => {
                            broken = true;
                            self.out.push(
                                Diagnostic::new(
                                    &rule::TYPE_UNKNOWN_SETTING,
                                    format!("An index has no setting `{other}`"),
                                )
                                .at(key_span, "not an index setting")
                                .reason("An index with options is a block of `fields:`, the list of the entity's fields it covers, and `kind:`, the kind of index (Entities, stores and migrations, \"Indexes\"); an HNSW index may add `m:` and `ef_construction:` (AI, \"The index\").")
                                .next(format!("Remove `{other}`")),
                            );
                        }
                    }
                }
                if !matches!(kind, Some((IndexKind::Hnsw, _))) {
                    for (setting, _, key_span, _) in &tuning {
                        broken = true;
                        self.out.push(
                            Diagnostic::new(
                                &rule::TYPE_UNKNOWN_SETTING,
                                format!("The index `{rule_name}` has no setting `{setting}`"),
                            )
                            .at(key_span.clone(), "only an HNSW index's")
                            .reason(format!(
                                "`m:` and `ef_construction:` tune pgvector's HNSW index on a vector field, which `kind: IndexKind.hnsw` asks for (AI, \"The index\"); `{rule_name}` isn't one."
                            ))
                            .next(format!("Remove `{setting}`, or add `kind: IndexKind.hnsw` if `{rule_name}` is on a vector field")),
                        );
                    }
                }
                if broken {
                    continue;
                }
            }
            let options = rule_member.block().is_some()
                || matches!(rule_member.value(), Some(Expr::RecordExpr(_)));
            let value = match listed {
                Some(value) => value,
                None if options && !unique => None,
                None => rule_member.value(),
            };
            let entries = match value {
                Some(Expr::ListExpr(entries)) => entries,
                other => {
                    let at = other.map_or(rule_member.syntax().clone(), |v| v.syntax().clone());
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_FIELD_LIST_REQUIRED,
                            format!("The {what} `{rule_name}` isn't a list of fields"),
                        )
                        .at(node_span(path, &at), "not a list")
                        .reason(if unique {
                            format!("Each unique rule is a list of the entity's fields in brackets: `{rule_name}: [field, other]`.")
                        } else {
                            format!("Each index is a list of the entity's fields in brackets, even with one: `{rule_name}: [field]`, or a block whose `fields:` is that list, beside its `kind:`.")
                        })
                        .next(format!("Write `{rule_name}: [field, ...]`")),
                    );
                    continue;
                }
            };
            let mut fields: Vec<String> = Vec::new();
            let mut broken = false;
            for entry in entries.exprs() {
                let entry_span = node_span(path, entry.syntax());
                let Expr::NameRef(field_ref) = &entry else {
                    broken = true;
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_FIELD_LIST_REQUIRED,
                            format!("The {what} `{rule_name}` lists something that isn't a field"),
                        )
                        .at(entry_span, "not a field's name")
                        .reason(format!(
                            "{} lists the entity's own fields by name.",
                            capitalise(a_what)
                        ))
                        .next("Write the field's name"),
                    );
                    continue;
                };
                let field = tree::name_ref_text(field_ref).unwrap_or_default();
                let Some(found) = entity.fields.iter().find(|f| f.name == field) else {
                    broken = true;
                    let near = nearest(&field, entity.fields.iter().map(|f| f.name.as_str()));
                    let problem = Diagnostic::new(
                        &rule::DATA_UNKNOWN_FIELD,
                        format!("`{}` has no field `{field}`", entity.name),
                    )
                    .at(entry_span.clone(), "no such field")
                    .reason(format!(
                        "The {what} `{rule_name}` names fields of `{}`, its own.",
                        entity.name
                    ));
                    self.out.push(match near {
                        Some(near) => problem.next(format!("Use `{near}`")).edit(entry_span, near),
                        None => problem.next(format!("Remove `{field}`")),
                    });
                    continue;
                };
                if let Some(first) = fields.iter().position(|f| *f == field) {
                    broken = true;
                    let _ = first;
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_REPEATED_FIELD,
                            format!("The {what} `{rule_name}` lists `{field}` twice"),
                        )
                        .at(entry_span, "listed again")
                        .reason(format!("Each field counts once in {a_what}."))
                        .next(format!("Remove the second `{field}`")),
                    );
                    continue;
                }
                // Sealed twice, one value's bytes differ, so neither could
                // compare it (area 15; chunk P9).
                if found.sealed.is_some() {
                    broken = true;
                    self.out.push(sealed::used(
                        &entity.name,
                        &field,
                        if unique { "A unique rule" } else { "An index" },
                        entry_span,
                        format!("Leave `{field}` out of `{rule_name}`, or remove its `encrypted:`"),
                    ));
                    continue;
                }
                // A value stored whole as JSON is keyed by the digest of its
                // JSON, which tells two values apart only where the codec
                // writes one spelling for each (chunk Q2).
                if unique
                    && found.json.is_some()
                    && let Some(problem) =
                        self.unique_spelled_two_ways(&entity.name, &field, entry_span.clone())
                {
                    broken = true;
                    self.out.push(problem);
                    continue;
                }
                if unique && found.nullable {
                    broken = true;
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_UNIQUE_NULLABLE_FIELD,
                            format!("`{}.{field}` can be `none`", entity.name),
                        )
                        .at(entry_span, "optional field")
                        .reason("The fields of a unique rule over several fields must be required, so every engine agrees on what a duplicate is.")
                        .next(format!("Make `{field}` required, or leave it out of `{rule_name}`")),
                    );
                    continue;
                }
                fields.push(field);
            }
            if broken {
                continue;
            }
            if unique && fields.len() == 1 {
                let only = &fields[0];
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_UNIQUE_SINGLE_FIELD,
                        format!("The unique rule `{rule_name}` has one field"),
                    )
                    .at(span, "one field")
                    .reason(format!(
                        "The `unique:` section holds rules over several fields; a single field is made unique in its own block, `{only}: ... {{ unique: true }}`."
                    ))
                    .next(format!("Move it to `{only}`'s block as `unique: true`")),
                );
                continue;
            }
            if fields.is_empty() {
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_FIELD_LIST_REQUIRED,
                        format!("The {what} `{rule_name}` lists no fields"),
                    )
                    .at(span, "empty")
                    .reason(format!(
                        "{} names at least one of the entity's fields.",
                        capitalise(a_what)
                    ))
                    .next(format!("List its fields, or remove `{rule_name}`")),
                );
                continue;
            }
            // A geographic index is a GiST index on one geometry field
            // (area 20, "Indexes").
            if let Some((IndexKind::Geographic, at)) = &kind {
                let geometry = match fields.as_slice() {
                    [only] => entity
                        .fields
                        .iter()
                        .find(|f| f.name == *only)
                        .and_then(|f| f.geometry),
                    _ => None,
                };
                if geometry.is_none() {
                    self.out.push(
                        Diagnostic::new(
                            &rule::TYPE_SETTING_VALUE,
                            format!("The geographic index `{rule_name}` isn't on one geometry field"),
                        )
                        .at(at.clone(), "geographic")
                        .reason("A geographic index is a GiST index on one field holding a geometry (`Point`, `LineString`, `Polygon`, their multi-part forms, or `Geometry`), which `geo.` conditions search (Geospatial, \"Indexes\").")
                        .next(format!("List one geometry field in `{rule_name}`, or leave `kind:` out")),
                    );
                    continue;
                }
            }
            // A JSON index is GIN, on one field kept whole as its JSON
            // (area 5, "Special kinds of index"; chunk Q2).
            if let Some((IndexKind::Json, at)) = &kind {
                let json = match fields.as_slice() {
                    [only] => entity
                        .fields
                        .iter()
                        .find(|f| f.name == *only)
                        .is_some_and(|f| f.json.is_some()),
                    _ => false,
                };
                if !json {
                    self.out.push(
                        Diagnostic::new(
                            &rule::TYPE_SETTING_VALUE,
                            format!("The JSON index `{rule_name}` isn't on one field kept as JSON"),
                        )
                        .at(at.clone(), "json")
                        .reason("A JSON index is PostgreSQL's GIN index on one field kept whole as its JSON (an object, an enum with data, a list, a set or a map of yours, or a standard collection), which finds records by what the value holds, for lookups made from outside the application (Entities, stores and migrations, \"Special kinds of index\").")
                        .next(format!("List one field kept as JSON in `{rule_name}`, or leave `kind:` out")),
                    );
                    continue;
                }
            }
            // An HNSW index is pgvector's, on one vector field of up to
            // 4,000 dimensions, tuned within pgvector's bounds (area 21,
            // "The index"; chunk 5.5v1c).
            let mut hnsw = None;
            if let Some((IndexKind::Hnsw, at)) = &kind {
                let Some(found) = self.hnsw_index(entity, &rule_name, &fields, at, &tuning) else {
                    continue;
                };
                hnsw = Some(found);
            }
            let kind = kind.map(|(kind, _)| kind);
            let same = |a: &[String], b: &[String]| {
                if unique {
                    let a: BTreeSet<&String> = a.iter().collect();
                    let b: BTreeSet<&String> = b.iter().collect();
                    a == b
                } else {
                    a == b
                }
            };
            if let Some(at) = out
                .iter()
                .position(|r| same(&r.fields, &fields) && r.kind == kind)
            {
                let earlier = &out[at];
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_DUPLICATE_RULE,
                        format!("The {what} `{rule_name}` repeats `{}`", earlier.name),
                    )
                    .at(span, "same fields")
                    .also(spans[at].clone(), "first here")
                    .reason(if unique {
                        "Both cover the same fields, in whatever order, so they are one rule; a write's conflict names one of them (Reads and writes).".to_string()
                    } else {
                        "Both list the same fields in the same order, so the database would keep the same index twice.".to_string()
                    })
                    .next(format!("Remove `{rule_name}`")),
                );
                continue;
            }
            out.push(ListRule {
                name: rule_name,
                fields,
                kind,
                hnsw,
            });
            spans.push(span);
        }
        out
    }
}

/// A field of an entity, by name and by its place among the entity's
/// fields.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldAt {
    pub entity: String,
    pub field: String,
    /// Its place in [`EntityModel::fields`].
    pub index: usize,
}

/// A reference another entity, or the entity itself, holds to an entity.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Referrer {
    pub holder: FieldAt,
    pub on_delete: Option<OnDelete>,
    /// Whether the entity holding it has a lifecycle.
    pub lifecycle: bool,
}

/// A reference to an entity in another store that isn't allowed there: it
/// says `on_delete:`, doesn't say `erase:`, or refers to something that
/// isn't a person.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Across {
    pub field: FieldAt,
    pub target: String,
    /// The holder's store and the target's.
    pub here: String,
    pub there: String,
}

/// One entity's links with the others, without positions (area 5,
/// "References").
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct EntityLinks {
    /// The references to it, in the holders' name order, then their
    /// fields' order.
    pub referrers: Vec<Referrer>,
    /// Its references to an entity in another store that aren't allowed.
    pub across: Vec<Across>,
    /// The references to it from another store that are allowed: each a
    /// person's, saying `erase:` and no `on_delete:`, which aren't foreign
    /// keys and which only erasure applies (area 15, "What erasure
    /// reaches"; chunk P4c). They aren't among `referrers`.
    pub erased_across: Vec<FieldAt>,
    /// Its references that say nothing about deleting what they refer to,
    /// and aren't across stores (`data.on_delete_required`).
    pub saying_nothing: Vec<FieldAt>,
    /// The cycles of required references reported at it, each as the
    /// fields it passes through, starting with one of its own.
    pub cycles: Vec<Vec<FieldAt>>,
}

/// Every entity's links, by name: what crosses entities, read once from
/// the models, so only a change to an entity can change it.
#[salsa::tracked(returns(ref))]
pub fn entity_links(db: &dyn Db, project: Project) -> BTreeMap<String, EntityLinks> {
    let entities = &data_model(db, project).entities;
    let by_name: BTreeMap<&str, &EntityModel> =
        entities.iter().map(|e| (e.name.as_str(), e)).collect();
    let mut out: BTreeMap<String, EntityLinks> = BTreeMap::new();
    // A reference held by an entity in Redis is no foreign key: it keeps the
    // `id` it holds until its record expires, and [`crate::redis`] says
    // what it may refer to (chunk Q10).
    for entity in entities.iter().filter(|entity| !entity.redis) {
        for (index, field) in entity.fields.iter().enumerate() {
            let Some(reference) = &field.reference else {
                continue;
            };
            let at = FieldAt {
                entity: entity.name.clone(),
                field: field.name.clone(),
                index,
            };
            let target = by_name.get(reference.target.as_str());
            let stores = target.and_then(|target| {
                let (here, there) = (entity.store.as_ref()?, target.store.as_ref()?);
                (here != there).then_some((here, there))
            });
            if let (Some((here, there)), Some(target)) = (stores, target) {
                if reference.crosses_for_erasure(field, target) {
                    out.entry(reference.target.clone())
                        .or_default()
                        .erased_across
                        .push(at);
                    continue;
                }
                out.entry(entity.name.clone())
                    .or_default()
                    .across
                    .push(Across {
                        field: at.clone(),
                        target: target.name.clone(),
                        here: here.clone(),
                        there: there.clone(),
                    });
            } else if reference.on_delete.is_none() {
                out.entry(entity.name.clone())
                    .or_default()
                    .saying_nothing
                    .push(at.clone());
            }
            out.entry(reference.target.clone())
                .or_default()
                .referrers
                .push(Referrer {
                    holder: at,
                    on_delete: reference.on_delete,
                    lifecycle: entity.lifecycle.is_some(),
                });
        }
    }
    // Required references between entities, in name order, for a cycle
    // found the same way every time.
    let edges: BTreeMap<&str, Vec<Hop>> = entities
        .iter()
        .filter(|entity| !entity.redis)
        .map(|entity| {
            let hops = entity
                .fields
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.nullable)
                .filter_map(|(index, f)| {
                    let target = f.reference.as_ref()?.target.as_str();
                    by_name.contains_key(target).then_some(Hop {
                        from: entity.name.as_str(),
                        to: target,
                        field: f.name.as_str(),
                        index,
                    })
                })
                .collect();
            (entity.name.as_str(), hops)
        })
        .collect();
    let mut reported: BTreeSet<Vec<String>> = BTreeSet::new();
    for start in edges.keys() {
        if let Some(cycle) = find_cycle(&edges, start) {
            let mut members: Vec<String> = cycle.iter().map(|hop| hop.from.to_string()).collect();
            members.sort();
            if !reported.insert(members) {
                continue;
            }
            out.entry(start.to_string()).or_default().cycles.push(
                cycle
                    .iter()
                    .map(|hop| FieldAt {
                        entity: hop.from.to_string(),
                        field: hop.field.to_string(),
                        index: hop.index,
                    })
                    .collect(),
            );
        }
    }
    out
}

/// What to do about a reference across stores that isn't allowed.
fn across_next(entity: &EntityModel, across: &Across) -> String {
    format!(
        "Keep `{}` and `{}` in one store, or store the id as a plain `Uuid`",
        entity.name, across.target
    )
}

/// The entity called `name`'s links: what its references to others, and
/// theirs to it, mean for it.
#[salsa::tracked(returns(ref))]
pub fn links_of<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> EntityLinks {
    entity_links(db, project)
        .get(name.text(db))
        .cloned()
        .unwrap_or_default()
}

/// The problems an entity's links bring: references to another store and
/// cycles of required references, at its own fields, naming the other
/// entities' parts where they are written.
fn link_problems(
    db: &dyn Db,
    project: Project,
    read: &EntityRead,
    links: &EntityLinks,
) -> Vec<Diagnostic> {
    let spans = |entity: &str| -> Option<&EntitySpans> {
        if entity == read.model.name {
            return Some(&read.spans);
        }
        entity_read(db, project, Name::new(db, entity.to_string()))
            .as_ref()
            .map(|read| &read.spans)
    };
    let field_span =
        |at: &FieldAt| -> Option<Span> { spans(&at.entity)?.fields.get(at.index).cloned() };
    let entity = &read.model;
    let mut out = Vec::new();
    for silent in &links.saying_nothing {
        let Some(at) = field_span(silent) else {
            continue;
        };
        let name = &silent.field;
        let target = entity
            .fields
            .get(silent.index)
            .and_then(|field| field.reference.as_ref())
            .map_or("", |reference| reference.target.as_str());
        out.push(
            Diagnostic::new(
                &rule::DATA_ON_DELETE_REQUIRED,
                format!("`{}.{name}` doesn't say what deleting its `{target}` does", entity.name),
            )
            .at(at, format!("refers to a `{target}`"))
            .reason(format!(
                "Any field typed `{target}.id` is a reference with a foreign key, and its block must say what happens when the `{target}` is deleted: `OnDelete.restricted` refuses the delete, `OnDelete.cascade` deletes this record too, and `OnDelete.cleared` sets an optional reference to `none`. There is no default."
            ))
            .next(format!("Add `on_delete:` to `{name}`'s block")),
        );
    }
    for across in &links.across {
        let (Some(at), here, there) = (field_span(&across.field), &across.here, &across.there)
        else {
            continue;
        };
        let mut problem = Diagnostic::new(
            &rule::DATA_REFERENCE_ACROSS_STORES,
            format!(
                "`{}.{}` refers to a `{}` in another store",
                entity.name, across.field.field, across.target
            ),
        )
        .at(at, format!("`{}` is in `{here}`", entity.name));
        if let Some(target) = spans(&across.target) {
            problem = problem.also(
                target.name.clone(),
                format!("`{}` is in `{there}`", across.target),
            );
        }
        out.push(
            problem
                .reason("A reference is a foreign key, which a database keeps only between its own tables; an action writes one store, and work across stores goes through an event and a subscriber. Only a reference to a person may cross, one that says `erase:` and no `on_delete:`, which isn't a foreign key: erasure applies it in this store after the person's commits.")
                .next(across_next(entity, across)),
        );
    }
    for cycle in &links.cycles {
        let Some(first) = cycle.first() else {
            continue;
        };
        let Some(at) = field_span(first) else {
            continue;
        };
        let path: Vec<String> = cycle
            .iter()
            .map(|at| format!("`{}.{}`", at.entity, at.field))
            .collect();
        let mut problem = Diagnostic::new(
            &rule::DATA_REFERENCE_CYCLE,
            if cycle.len() == 1 {
                format!(
                    "`{}.{}` requires a `{}` before any exists",
                    first.entity, first.field, first.entity
                )
            } else {
                format!(
                    "Required references form a cycle through `{}`",
                    first.entity
                )
            },
        )
        .at(at, "required reference");
        for other in &cycle[1..] {
            if let Some(span) = field_span(other) {
                problem = problem.also(span, "and this one");
            }
        }
        out.push(
            problem
                .reason(format!(
                    "{} {} required, so no record could be created first: each needs one that already exists.",
                    crate::and_list(&path),
                    match cycle.len() {
                        1 => "is",
                        2 => "are both",
                        _ => "are all",
                    }
                ))
                .next("Make one of these references optional (`X.id?`)"),
        );
    }
    out
}

/// One required reference, as a step of a cycle.
#[derive(Clone, Copy)]
struct Hop<'a> {
    from: &'a str,
    to: &'a str,
    field: &'a str,
    index: usize,
}

/// A cycle of required references back to `start`, as the fields it
/// passes through, shortest first by a breadth-first walk.
fn find_cycle<'a>(edges: &BTreeMap<&'a str, Vec<Hop<'a>>>, start: &'a str) -> Option<Vec<Hop<'a>>> {
    let mut queue: std::collections::VecDeque<Vec<Hop<'a>>> = std::collections::VecDeque::new();
    for hop in edges.get(start)? {
        queue.push_back(vec![*hop]);
        if hop.to == start {
            return Some(vec![*hop]);
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    while let Some(path) = queue.pop_front() {
        let to = path.last()?.to;
        if to == start {
            return Some(path);
        }
        if !seen.insert(to) {
            continue;
        }
        for next in edges.get(to).into_iter().flatten() {
            let mut longer = path.clone();
            longer.push(*next);
            queue.push_back(longer);
        }
    }
    None
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// The first two words of a declaration or entry, to name it by:
/// `action add`.
fn head(node: &jadpo_syntax::SyntaxNode) -> String {
    node.descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .take(2)
        .map(|token| token.text().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The entity a type holds, directly or inside a collection.
/// Whether a value of `ty` holds `PresentationText`, directly or in a
/// collection, an object's field or a variant's data: the type that holds
/// it, or `PresentationText` itself.
fn holds_presentation(lookup: &dyn TypeView, ty: &Ty, seen: &mut Vec<String>) -> Option<String> {
    if lookup.base_prim(ty) == Some(jadpo_std::Builtin::PresentationText) {
        return Some(match ty.strip_nullable() {
            Ty::Named(name) => name.clone(),
            _ => "PresentationText".to_string(),
        });
    }
    match lookup.structure(ty) {
        Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) => {
            holds_presentation(lookup, &inner, seen)
        }
        Ty::Map(key, value) => holds_presentation(lookup, &key, seen)
            .or_else(|| holds_presentation(lookup, &value, seen)),
        Ty::Named(name) if !seen.contains(&name) => {
            seen.push(name.clone());
            let held = match lookup.def(&name) {
                Some(Def::Fields { fields, base, .. }) if *base != FieldsBase::Entity => fields
                    .iter()
                    .any(|field| holds_presentation(lookup, &field.declared, seen).is_some()),
                Some(Def::Enum { variants }) => variants
                    .iter()
                    .filter_map(|variant| variant.fields.as_deref())
                    .flatten()
                    .any(|field| holds_presentation(lookup, &field.declared, seen).is_some()),
                _ => false,
            };
            held.then_some(name)
        }
        _ => None,
    }
}

/// The API token or service key a value of `ty` is or holds, however
/// deep: in a list, a set, a map or an option, in a field of an object, or
/// in a variant's data (area 8; chunk 5.9b).
fn held_credential(
    lookup: &dyn TypeView,
    ty: &Ty,
    seen: &mut Vec<String>,
) -> Option<jadpo_std::Builtin> {
    match lookup.structure(ty) {
        Ty::Prim(
            credential @ (jadpo_std::Builtin::ApiToken
            | jadpo_std::Builtin::ServiceKey
            | jadpo_std::Builtin::WebhookSecret
            | jadpo_std::Builtin::ClientSecret
            | jadpo_std::Builtin::SignInCode
            | jadpo_std::Builtin::SignInToken),
        ) => Some(credential),
        Ty::List(inner) | Ty::Set(inner) | Ty::Nullable(inner) => {
            held_credential(lookup, &inner, seen)
        }
        Ty::Map(key, value) => {
            held_credential(lookup, &key, seen).or_else(|| held_credential(lookup, &value, seen))
        }
        Ty::Opaque(_, args) => args
            .iter()
            .find_map(|arg| held_credential(lookup, arg, seen)),
        Ty::Named(name) => {
            if seen.contains(&name) {
                return None;
            }
            seen.push(name.clone());
            match lookup.def(&name) {
                Some(Def::Fields { fields, base, .. }) if *base != FieldsBase::Entity => fields
                    .iter()
                    .find_map(|field| held_credential(lookup, &field.declared, seen)),
                Some(Def::Enum { variants }) => variants
                    .iter()
                    .filter_map(|variant| variant.fields.as_deref())
                    .flatten()
                    .find_map(|field| held_credential(lookup, &field.declared, seen)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn holds_entity(lookup: &dyn TypeView, ty: &Ty) -> Option<String> {
    match ty {
        Ty::Named(name) if lookup.base(name) == Some(FieldsBase::Entity) => Some(name.clone()),
        Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) => holds_entity(lookup, inner),
        Ty::Map(key, value) => holds_entity(lookup, key).or_else(|| holds_entity(lookup, value)),
        _ => None,
    }
}

// --- the schema ---------------------------------------------------------------

/// The system tables a store holds (area 5, "System tables"): what must
/// commit with an action's own writes goes in every store that holds an
/// entity, since any of them can be written. Their behaviour comes with
/// areas 7 and 12; their schema is here so migrations create them.
pub use jadpo_std::system::IN_EVERY_STORE as SYSTEM_TABLES;

/// The tables of schedules' state and runs, in `schedules: { store: }`
/// (area 12, chunk 6.2).
pub use jadpo_std::system::SCHEDULE_TABLES;

/// The table of browser sessions and API tokens, in the store the
/// principal's users live in when anything signs one in (area 8).
pub const SESSIONS: &str = jadpo_std::system::SESSIONS.table;

/// The service keys' table, in the store the principal's services live in
/// when service keys are declared (area 8).
pub const SERVICE_KEYS: &str = jadpo_std::system::SERVICE_KEYS.table;

/// The passkeys' table and their ceremonies', beside the sessions they
/// start, when `passkey:` is declared (area 8, "Passkeys").
pub const PASSKEYS: &str = jadpo_std::system::PASSKEYS.table;
pub const PASSKEY_CHALLENGES: &str = jadpo_std::system::PASSKEY_CHALLENGES.table;

/// The magic links' table, beside the sessions they start, when
/// `magic_link:` is declared (area 8, "Magic links").
pub const SIGN_IN_REQUESTS: &str = jadpo_std::system::SIGN_IN_REQUESTS.table;

/// A data request's tables, beside the people they name, when `privacy:`
/// takes requests (area 15, "Data requests").
pub const PRIVACY_REQUESTS: &str = jadpo_std::system::PRIVACY_REQUESTS.table;
pub const PRIVACY_ADDRESS_CHECKS: &str = jadpo_std::system::PRIVACY_ADDRESS_CHECKS.table;

/// Who first sign-ins linked, beside the users they name, when
/// `on_first_sign_in:` decides an external token's (area 8, "A person the
/// app has not seen"; chunk A7).
pub const SIGN_IN_LINKS: &str = jadpo_std::system::SIGN_IN_LINKS.table;

/// Sign-ins through a provider under way, beside the sessions they start,
/// when `sign_in: { providers: }` names any (area 8, "Providers"; chunk
/// A7b).
pub const PROVIDER_SIGN_INS: &str = jadpo_std::system::PROVIDER_SIGN_INS.table;

/// The physical schema the source asks for: every entity's table in its
/// store, and the system tables. Fields that can't be stored and entities
/// in a wrong store are left out; their errors stop the build anyway.
#[salsa::tracked(returns(ref))]
pub fn schema(db: &dyn Db, project: Project) -> Arc<Schema> {
    use jadpo_std::system;
    let model = data_model(db, project);
    let mut schema = Schema::default();
    // What each total counts (chunk Q17).
    let totals: &[totals::Total] = totals::totals(db, project);
    let by_name: BTreeMap<&str, &EntityModel> = model
        .entities
        .iter()
        .map(|e| (e.name.as_str(), e))
        .collect();
    // An entity in Redis has no table (area 5, "Entities in Redis").
    for entity in model.entities.iter().filter(|entity| !entity.redis) {
        let Some(store) = &entity.store else {
            continue;
        };
        let tables = &mut schema
            .stores
            .entry(store.clone())
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            })
            .tables;
        let within = crate::policy::unique_within(db, project, &entity.name);
        // An invitation's token is found before its tenant is known, so its
        // key holds across the whole application (area 9, "Joining by an
        // invitation"; chunk F3).
        let token = crate::policy::invitations::invitation(db, project, &entity.name)
            .map(|invitation| invitation.token);
        let mut table = table_of(
            entity,
            &by_name,
            within.as_deref(),
            token.as_deref(),
            totals,
        );
        // What an engine keeps of its records, whose changes a trigger
        // notes for it, and the table it notes them in (area 16, "An
        // engine instead of PostgreSQL"; chunk C4).
        if let Some(search) = entity
            .search
            .as_ref()
            .filter(|search| search.store.is_some())
        {
            let tenancy = crate::policy::entity_policy(
                db,
                project,
                crate::lookups::Name::new(db, entity.name.clone()),
            )
            .as_ref()
            .and_then(|policy| policy.tenancy.as_ref().map(|tenancy| tenancy.via.clone()))
            .filter(|via| via != "id");
            let borns: Vec<String> = search
                .fields
                .iter()
                .chain(tenancy.iter())
                .filter_map(|name| entity.fields.iter().find(|field| &field.name == name))
                .map(|field| field.born.clone())
                .collect();
            for column in table.columns.values_mut() {
                if column
                    .field
                    .as_ref()
                    .is_some_and(|born| borns.contains(born))
                {
                    column.searched = true;
                }
            }
            tables.insert(
                system::SEARCH_PENDING.table.to_string(),
                columns::system_table(&system::SEARCH_PENDING),
            );
        }
        tables.insert(entity.table.clone(), table);
    }
    derived_indexes(db, project, model, &mut schema);
    // Batch runs live in the store each run's query reads, beside the
    // writes of its items (area 12; chunk 6.4); a run with no query whose
    // actions write nothing, in the store `events: { store: }` names,
    // which may hold no entity, with an outbox for what its items emit.
    for store in crate::types::batch_stores(db, project) {
        let found = schema
            .stores
            .entry(store.clone())
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            });
        for system in jadpo_std::system::BATCH_TABLES {
            found
                .tables
                .insert(system.table.to_string(), columns::system_table(system));
        }
    }
    // The store an action keeps its events in when it writes none, the
    // one `events: { store: }` names, which may hold no entity (area 12,
    // "Where the event is kept"): its outbox is there.
    let databases = connections(db, project);
    let emitting = crate::events::emitting(db, project);
    let cancelling = crate::types::cancelling(db, project);
    let later = crate::later::calling(db, project);
    for action in emitting.keys().chain(cancelling.iter()).chain(later.iter()) {
        if let Some(store) = crate::events::outbox_store(db, project, action)
            && databases
                .kind(&store)
                .is_some_and(ConnectionKind::is_database)
        {
            schema
                .stores
                .entry(store)
                .or_insert_with(|| physical::Store {
                    driver: Driver::Postgres.name().to_string(),
                    tables: BTreeMap::new(),
                });
        }
    }
    for store in schema.stores.values_mut() {
        for system in SYSTEM_TABLES {
            store
                .tables
                .insert(system.table.to_string(), columns::system_table(system));
        }
    }
    // The keys later runs wait under, beside the store each asking action
    // keeps its events in (area 12, "Running an action later"; chunk SC1).
    for action in later {
        if let Some(store) = crate::events::outbox_store(db, project, action)
            && let Some(found) = schema.stores.get_mut(&store)
        {
            found.tables.insert(
                system::LATER.table.to_string(),
                columns::system_table(&system::LATER),
            );
        }
    }
    // A channel's message too long for `NOTIFY` is kept beside the store
    // its action sends it from (area 7, "Where it runs"; chunk WS2).
    for store in crate::channels::sending_stores(db, project) {
        if let Some(found) = schema.stores.get_mut(store) {
            found.tables.insert(
                system::CHANNEL_MESSAGES.table.to_string(),
                columns::system_table(&system::CHANNEL_MESSAGES),
            );
        }
    }
    // The record of which files a store's records hold, beside the
    // records whose `File` fields hold them (area 16, "Deleting and
    // erasing"; chunk B3).
    for store in held::counters(db, project).values().flatten() {
        if let Some(found) = schema.stores.get_mut(store) {
            found.tables.insert(
                system::FILES.table.to_string(),
                columns::system_table(&system::FILES),
            );
        }
    }
    // The record of an action with several changing calls lives in the
    // store it writes, beside its outbox (area 12; chunk 7.5b).
    for plan in crate::types::record_plans(db, project).values() {
        if let Some(found) = schema.stores.get_mut(&plan.store) {
            for system in jadpo_std::system::STEP_TABLES {
                found
                    .tables
                    .insert(system.table.to_string(), columns::system_table(system));
            }
        }
    }
    // What the application's `ai` calls used is counted in the store
    // `ai: { limits: }` keeps it in (area 21, "Budgets"; chunk 5.5v5),
    // which may hold no entity, once `ai:` checks: one still being written
    // asks for no table yet.
    let ai = crate::ai::settings(db, project);
    if let Some(store) = ai.limits.store.clone().filter(|_| ai.problems.is_empty()) {
        schema
            .stores
            .entry(store)
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            })
            .tables
            .insert(
                system::AI_USAGE.table.to_string(),
                columns::system_table(&system::AI_USAGE),
            );
    }
    // The calls `ai: { keep_content: }` keeps (area 21, "Prompts and
    // answers in logs"; chunk K6), in the store it names, once `ai:`
    // checks.
    if let Some(store) = ai
        .keep
        .as_ref()
        .filter(|keep| keep.complete() && ai.problems.is_empty())
        .and_then(|keep| keep.store.clone())
    {
        schema
            .stores
            .entry(store)
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            })
            .tables
            .insert(
                system::AI_CONTENT.table.to_string(),
                columns::system_table(&system::AI_CONTENT),
            );
    }
    // The ids of webhooks' events already received are kept beside the
    // outbox they are written to (area 11, "Receiving from outside"; chunk
    // 7.7).
    if let Some(store) = crate::webhooks::webhooks(db, project)
        .routes
        .first()
        .map(|route| route.store.clone())
        && let Some(found) = schema.stores.get_mut(&store)
    {
        found.tables.insert(
            system::RECEIVED_EVENTS.table.to_string(),
            columns::system_table(&system::RECEIVED_EVENTS),
        );
    }
    // A queue's events are kept as a webhook's are, with the ids received
    // and the messages parked for an operator beside them (chunk 7.7c).
    if let Some(store) = crate::receiving::store(db, project)
        && let Some(found) = schema.stores.get_mut(&store)
    {
        for system in [&system::RECEIVED_EVENTS, &system::PARKED_MESSAGES] {
            found
                .tables
                .insert(system.table.to_string(), columns::system_table(system));
        }
        // An MQTT broker's messages carry no id of their own, so the
        // packets kept are told apart by their packet ids and digests, and
        // the filters a session holds are kept with it (chunk WS5).
        let brokered = crate::receiving::receiving(db, project)
            .queues
            .iter()
            .any(|queue| matches!(queue.source, crate::receiving::SourceModel::Mqtt(_)));
        if brokered {
            for system in [&system::MQTT_PACKETS, &system::MQTT_SESSIONS] {
                found
                    .tables
                    .insert(system.table.to_string(), columns::system_table(system));
            }
        }
    }
    // A Matter connection's fabric, its devices and what they reported are
    // kept in the events store, beside the outbox the devices' events are
    // written to (area 11, "How the Matter controller works"; chunk MT1).
    if !crate::matter::matter_connections(db, project)
        .list
        .is_empty()
        && let Some(store) = crate::webhooks::store(db, project)
        && let Some(found) = schema.stores.get_mut(&store)
    {
        for system in system::MATTER {
            found
                .tables
                .insert(system.table.to_string(), columns::system_table(system));
        }
    }
    // What each poll last saw is kept beside the outbox its changes are
    // written to (area 11, "Polls"; chunk 7.6c).
    if let Some(store) = crate::polls::polls(db, project)
        .polls
        .first()
        .map(|poll| poll.store.clone())
        && let Some(found) = schema.stores.get_mut(&store)
    {
        found.tables.insert(
            system::POLLS.table.to_string(),
            columns::system_table(&system::POLLS),
        );
    }
    // Sessions live beside the users they sign in, so one statement reads
    // a session with its user's record (area 8).
    if let Some(store) = crate::identity::identity(db, project).sessions_store()
        && let Some(found) = schema.stores.get_mut(store)
    {
        let mut sessions = columns::system_table(&system::SESSIONS);
        // Which OAuth client an access token was given to, only where the
        // app acts as an OAuth provider (area 8, "Acting as an OAuth
        // provider").
        if crate::identity::identity(db, project).oauth().is_none() {
            for column in system::SESSIONS_OAUTH {
                sessions.columns.remove(column);
            }
        }
        found.tables.insert(SESSIONS.to_string(), sessions);
    }
    // The clients an OAuth provider keeps, the requests a person is asked
    // to approve, its refresh tokens and the key ID tokens are signed with, beside the
    // sessions its access tokens are.
    if let Some(store) = crate::identity::identity(db, project).sessions_store()
        && crate::identity::identity(db, project).oauth().is_some()
        && let Some(found) = schema.stores.get_mut(store)
    {
        for table in [
            &system::OAUTH_CLIENTS,
            &system::OAUTH_REQUESTS,
            &system::OAUTH_REFRESH_TOKENS,
            &system::OAUTH_KEYS,
        ] {
            found
                .tables
                .insert(table.table.to_string(), columns::system_table(table));
        }
        // The tokens a client tied to a service gets with the
        // `client_credentials` grant, beside that service's records (area
        // 8, "Client credentials").
        if crate::identity::identity(db, project)
            .oauth_service()
            .is_some()
        {
            found.tables.insert(
                system::OAUTH_SERVICE_TOKENS.table.to_string(),
                columns::system_table(&system::OAUTH_SERVICE_TOKENS),
            );
        }
    }
    if let Some(store) = crate::identity::identity(db, project).sessions_store()
        && crate::identity::identity(db, project).passkeys().is_some()
        && let Some(found) = schema.stores.get_mut(store)
    {
        found.tables.insert(
            PASSKEYS.to_string(),
            columns::system_table(&system::PASSKEYS),
        );
        found.tables.insert(
            PASSKEY_CHALLENGES.to_string(),
            columns::system_table(&system::PASSKEY_CHALLENGES),
        );
    }
    if let Some(store) = crate::identity::identity(db, project).sessions_store()
        && crate::identity::identity(db, project)
            .magic_links()
            .is_some()
        && let Some(found) = schema.stores.get_mut(store)
    {
        found.tables.insert(
            SIGN_IN_REQUESTS.to_string(),
            columns::system_table(&system::SIGN_IN_REQUESTS),
        );
    }
    if let Some(store) = crate::identity::identity(db, project).sessions_store()
        && !crate::identity::identity(db, project).providers.is_empty()
        && let Some(found) = schema.stores.get_mut(store)
    {
        found.tables.insert(
            PROVIDER_SIGN_INS.to_string(),
            columns::system_table(&system::PROVIDER_SIGN_INS),
        );
    }
    // OAuth grants, the connections under way and those waiting to be
    // revoked live beside the records that own them (area 11, "Where
    // grants are kept"; chunk K12).
    for store in crate::grants::grants(db, project).stores() {
        if let Some(found) = schema.stores.get_mut(&store) {
            for table in [
                &system::GRANTS,
                &system::GRANT_STARTS,
                &system::GRANT_COMPLETIONS,
                &system::GRANT_REVOCATIONS,
            ] {
                found
                    .tables
                    .insert(table.table.to_string(), columns::system_table(table));
            }
        }
    }
    if crate::privacy::privacy(db, project).takes_requests()
        && let Some(user) =
            crate::identity::identity(db, project).variant(jadpo_std::http::PrincipalKind::User)
        && let Some(found) = schema.stores.get_mut(&user.store)
    {
        found.tables.insert(
            PRIVACY_ADDRESS_CHECKS.to_string(),
            columns::system_table(&system::PRIVACY_ADDRESS_CHECKS),
        );
        found.tables.insert(
            PRIVACY_REQUESTS.to_string(),
            columns::system_table(&system::PRIVACY_REQUESTS),
        );
    }
    if let Some(store) = crate::identity::identity(db, project).links_store()
        && let Some(found) = schema.stores.get_mut(store)
    {
        found.tables.insert(
            SIGN_IN_LINKS.to_string(),
            columns::system_table(&system::SIGN_IN_LINKS),
        );
    }
    if let Some(store) = crate::identity::identity(db, project).keys_store()
        && let Some(found) = schema.stores.get_mut(store)
    {
        found.tables.insert(
            SERVICE_KEYS.to_string(),
            columns::system_table(&system::SERVICE_KEYS),
        );
    }
    // Schedules' state, leases and run records go in `schedules: {
    // store: }`, or the only database (area 12; chunk 6.2).
    if *crate::schedules::declares_schedules(db, project)
        && let Some(store) = &crate::schedules::schedules_settings(db, project).store
    {
        let found = schema
            .stores
            .entry(store.clone())
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            });
        for system in SCHEDULE_TABLES {
            found
                .tables
                .insert(system.table.to_string(), columns::system_table(system));
        }
    }
    // An audited entity's history goes in its own store, so each entry
    // commits with the change it records (area 16, "Audit trail"; chunk
    // B11).
    for entity in &model.entities {
        if entity.audit.is_none() {
            continue;
        }
        if let Some(store) = entity.store.as_ref().and_then(|s| schema.stores.get_mut(s)) {
            store.tables.insert(
                system::AUDIT.table.to_string(),
                columns::system_table(&system::AUDIT),
            );
        }
    }
    // The addresses customers register go beside the records that register
    // them, so a registration is checked against its record's grants in
    // one statement; what each delivery has reached goes beside the
    // deliveries, in every store (area 16, "Outgoing webhooks"; chunk C1b).
    if model.entities.iter().any(|entity| entity.webhooks) {
        for entity in model.entities.iter().filter(|entity| entity.webhooks) {
            if let Some(store) = entity.store.as_ref().and_then(|s| schema.stores.get_mut(s)) {
                store.tables.insert(
                    system::WEBHOOK_ADDRESSES.table.to_string(),
                    columns::system_table(&system::WEBHOOK_ADDRESSES),
                );
            }
        }
        for store in schema.stores.values_mut() {
            store.tables.insert(
                system::WEBHOOK_SENDS.table.to_string(),
                columns::system_table(&system::WEBHOOK_SENDS),
            );
        }
    }
    // What a page with a script was sent is kept for an hour, for a report
    // of what goes wrong in a browser (area 22, "When a page goes wrong";
    // chunk PG16).
    if let Some(store) = crate::page_script::store(db, project)
        && let Some(found) = schema.stores.get_mut(&store)
    {
        found.tables.insert(
            system::PAGE_ANSWERS.table.to_string(),
            columns::system_table(&system::PAGE_ANSWERS),
        );
    }
    // What an app with `analytics: true` answered, and what it adds up to
    // (area 16, "Analytics"; chunks AN1 to AN5).
    if let Some(store) = crate::analytics::store(db, project)
        && let Some(found) = schema.stores.get_mut(&store)
    {
        for table in system::ANALYTICS_TABLES {
            found
                .tables
                .insert(table.table.to_string(), columns::system_table(table));
        }
    }
    // The erasure log goes in the database `privacy: { erasure_log: }`
    // names, which may hold no entity (area 15; chunk P4c).
    if let Some((store, crate::data::ConnectionKind::Postgres | crate::data::ConnectionKind::D1)) =
        &crate::privacy::privacy(db, project).log
    {
        schema
            .stores
            .entry(store.clone())
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            })
            .tables
            .insert(
                system::ERASURE_LOG.table.to_string(),
                columns::system_table(&system::ERASURE_LOG),
            );
    }
    // Flags' state goes in `flags: { store: }`, or the only database
    // (area 16; chunk B9).
    // The log of their changes goes beside it (chunk B10).
    if let Some(store) = crate::flags::store(db, project) {
        let tables = &mut schema
            .stores
            .entry(store)
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            })
            .tables;
        for table in [&system::FLAGS, &system::FLAG_CHANGES] {
            tables.insert(table.table.to_string(), columns::system_table(table));
        }
    }
    // The addresses that unsubscribed from bulk mail go in `email: { bulk:
    // { store: } }`, or the only database (area 16, "Bulk mail"; chunk
    // L2e).
    if let Some(store) = crate::emails::bulk_store(db, project) {
        schema
            .stores
            .entry(store)
            .or_insert_with(|| physical::Store {
                driver: Driver::Postgres.name().to_string(),
                tables: BTreeMap::new(),
            })
            .tables
            .insert(
                system::UNSUBSCRIBES.table.to_string(),
                columns::system_table(&system::UNSUBSCRIBES),
            );
    }
    // With runs kept in several stores, every store keeps the run tables,
    // so a cancel an action keeps beside its events finds its table there,
    // and `batches.status` may look in each (area 12; chunk J2).
    if crate::types::batch_stores(db, project).len() > 1 {
        for store in schema.stores.values_mut() {
            for system in jadpo_std::system::BATCH_TABLES {
                store
                    .tables
                    .insert(system.table.to_string(), columns::system_table(system));
            }
        }
    }
    // Every schema store keeps runtime state (entities have the outbox,
    // and state-only stores hold schedules or AI usage). Add this after
    // all feature stores have been collected, including AI-only stores.
    for store in schema.stores.values_mut() {
        store.tables.insert(
            system::HOUSEKEEPING.table.to_string(),
            columns::system_table(&system::HOUSEKEEPING),
        );
    }
    // A store on D1 is SQLite, whose migrations are written for it
    // (chunk Q20).
    for (name, store) in &mut schema.stores {
        if databases.kind(name) == Some(ConnectionKind::D1) {
            store.driver = Driver::D1.name().to_string();
        }
    }
    Arc::new(schema)
}

/// The indexes the queries need (area 5, "Indexes"): for each query, and
/// each list it includes, the fields it always tests with `==` or `in`,
/// in the order its lines name them, then its order's fields, unless an
/// index the table has already starts with those columns. The columns are
/// ascending: PostgreSQL reads an index backwards for a descending order.
/// The records of an entity with a lifecycle are indexed only as far as
/// its `visible:` lets queries see them. A related record a condition asks
/// for is indexed as an include's children are.
fn derived_indexes(db: &dyn Db, project: Project, model: &DataModel, schema: &mut Schema) {
    use queries::{Include, IncludeKind};
    let queries = queries::query_models(db, project);
    let lookup = Lookup::new(db, project);
    // Each entity, the columns, the query, and whether the read reaches
    // the records a lifecycle hides (chunk 10.11d), so its index holds
    // every record.
    #[allow(clippy::type_complexity)]
    let mut wanted: Vec<(String, (Vec<String>, usize), String, bool)> = Vec::new();
    use report::wanted_columns as columns;
    #[allow(clippy::type_complexity)]
    fn walk(
        includes: &[Include],
        query: &str,
        wanted: &mut Vec<(String, (Vec<String>, usize), String, bool)>,
    ) {
        for include in includes {
            if include.kind == IncludeKind::Children {
                let cols = columns(
                    std::slice::from_ref(&include.via),
                    &include.filter,
                    &include.order,
                );
                wanted.push((include.entity.clone(), cols, query.to_string(), false));
            }
            walk(&include.includes, query, wanted);
        }
    }
    for query in &queries.queries {
        let cols = columns(&[], &query.filter, &query.order);
        if !cols.0.is_empty() {
            wanted.push((
                query.entity.clone(),
                cols,
                query.name.clone(),
                query.include_hidden,
            ));
        }
        // A related record that refers here is found by its reference,
        // then what its condition tests for equality (chunk 10.11c); one
        // this record points at, by its `id`.
        let mut related = Vec::new();
        for line in &query.filter {
            line.related(&mut related);
        }
        for found in related.into_iter().filter(|found| !found.parent) {
            let cols = columns(
                std::slice::from_ref(&found.via),
                found.condition.as_slice(),
                &[],
            );
            wanted.push((found.entity.clone(), cols, query.name.clone(), found.hidden));
        }
        walk(&query.includes, &query.name, &mut wanted);
    }
    // A read of every record first, so the index it makes, holding every
    // record, serves the reads of the visible ones on the same columns.
    wanted.sort_by_key(|(.., whole)| !*whole);
    for (entity_name, (fields, equal), query, whole) in wanted {
        let Some(entity) = model.entity(&entity_name) else {
            continue;
        };
        let Some(store) = &entity.store else { continue };
        let Some(table) = schema
            .stores
            .get_mut(store)
            .and_then(|store| store.tables.get_mut(&entity.table))
        else {
            continue;
        };
        // A field kept in several columns gives the index each of them, and
        // one kept as its JSON none (area 5, "Indexes").
        let Some((born, collate, tested)) = report::index_columns(&lookup, entity, &fields, equal)
        else {
            continue;
        };
        if born.is_empty() {
            continue;
        }
        // An index that starts with these columns already serves the
        // query, and so does a unique key all of whose columns it tests
        // for equality: at most one record matches each value.
        let covered = report::serving(table, &born, &collate, &tested, whole).is_some();
        if covered {
            continue;
        }
        // Every query of an entity with a lifecycle reads only the
        // records its `visible:` lets through, so its index holds only
        // those: a partial index, unless `visible:` reads `clock.now`,
        // which changes as time passes (area 5, "Indexes"), or the query
        // says `include_hidden: true`.
        let predicate = entity
            .lifecycle
            .as_ref()
            .and_then(|lifecycle| lifecycle.visible.as_ref())
            .filter(|visible| !whole && !lifecycle::reads_now(visible))
            .and_then(|visible| {
                jadpo_sql::condition(&mut jadpo_sql::Fixed, entity, visible, false)
            });
        // A reference's own index is no longer needed once this one
        // starts with its column (area 5), unless this one is partial: a
        // delete of the record it points at still finds hidden records.
        if predicate.is_none() {
            table.indexes.retain(|_, index| {
                !(index.reason.starts_with("reference ")
                    && index.columns.len() == 1
                    && born.first() == index.columns.first()
                    && born.len() > 1)
            });
        }
        let mut parts: Vec<&str> = vec![entity.table.as_str()];
        parts.extend(born.iter().map(String::as_str));
        if !collate.is_empty() {
            // Apart from an index on the same columns that tests them.
            parts.push("sorted");
        }
        table.indexes.insert(
            physical::object_name(&parts, "idx"),
            physical::Index {
                expression: None,
                columns: born,
                reason: format!("query {query}"),
                predicate,
                collate,
                digest: Vec::new(),
                method: None,
            },
        );
    }
    nearest_indexes(model, &queries.queries, schema);
    search_indexes(model, &queries.queries, schema);
    expression_indexes(model, &queries.queries, schema);
}

/// The GiST indexes the `geo.` conditions search (area 20, "Indexes",
/// chunk 5.5u5): one on each geometry field a condition tests, with
/// `geography`'s own operator class, and one on a `Point` field cast to
/// `geometry` for each a `BoundingBox` filter tests, however many queries
/// test it, as [`jadpo_sql::condition::search_index`] says the search reads.
/// A field declared with `kind: IndexKind.geographic` already has the
/// first. An include's conditions are searched so too (chunk Q4). And the
/// GIN trigram index on each text field a search inside text tests,
/// `<table>_<column>_trgm_idx` (area 6, "Searching inside text"; chunk
/// 10.3).
fn search_indexes(model: &DataModel, queries: &[queries::QueryModel], schema: &mut Schema) {
    fn reads<'q>(
        entity: &'q str,
        filter: &'q [queries::Condition],
        includes: &'q [queries::Include],
        query: &'q str,
        out: &mut Vec<(&'q str, &'q [queries::Condition], &'q str)>,
    ) {
        out.push((entity, filter, query));
        for include in includes {
            reads(
                &include.entity,
                &include.filter,
                &include.includes,
                query,
                out,
            );
        }
    }
    let mut wanted = Vec::new();
    for query in queries {
        reads(
            &query.entity,
            &query.filter,
            &query.includes,
            &query.name,
            &mut wanted,
        );
    }
    for (entity_name, filter, query) in wanted {
        let Some(entity) = model.entity(entity_name) else {
            continue;
        };
        let Some(store) = &entity.store else { continue };
        for call in jadpo_sql::condition::search_calls(filter) {
            let Some(found) = jadpo_sql::condition::search_index(call) else {
                continue;
            };
            let Some(field) = entity.fields.iter().find(|f| f.name == call.field) else {
                continue;
            };
            let Some(table) = schema
                .stores
                .get_mut(store)
                .and_then(|store| store.tables.get_mut(&entity.table))
            else {
                continue;
            };
            let method = physical::IndexMethod {
                name: found.method.to_string(),
                operator_class: found.operator_class.to_string(),
                cast: found.cast.map(str::to_string),
                with: Vec::new(),
            };
            let column = field.column.clone();
            // A search inside text's index holds the column's text with its
            // ASCII letters lowered (area 6, "Searching inside text").
            let expression = found
                .folded
                .then(|| jadpo_sql::condition::folded(&jadpo_sql::ident(&column)));
            if table.indexes.values().any(|index| {
                index.columns == [column.clone()]
                    && index.method.as_ref() == Some(&method)
                    && index.expression == expression
            }) {
                continue;
            }
            let table_name = entity.table.as_str();
            let mut name = if found.folded {
                physical::object_name(&[table_name, column.as_str(), "trgm"], "idx")
            } else if found.cast.is_some() {
                physical::object_name(&[table_name, column.as_str(), "box"], "idx")
            } else {
                physical::object_name(&[table_name, column.as_str()], "idx")
            };
            if table.indexes.contains_key(&name) {
                name = physical::object_name(&[table_name, column.as_str(), "gist"], "idx");
            }
            // Only the records its `visible:` lets queries see, as every
            // query's index of an entity with a lifecycle (area 5).
            let predicate = visible_predicate(entity);
            table.indexes.insert(
                name,
                physical::Index {
                    expression,
                    columns: vec![column],
                    reason: format!("query {query}"),
                    predicate,
                    collate: Vec::new(),
                    digest: Vec::new(),
                    method: Some(method),
                },
            );
        }
    }
}

/// The B-tree index on each operation's expression a condition compares
/// (area 6, "Operations in conditions", chunk 6.3b): one for each
/// expression however many queries and lists they include test it,
/// `<table>_<column>_<operation>_idx`, holding the operation's SQL form on
/// the field's column with every other argument written out, as the
/// statement compares it, so PostgreSQL matches the two.
fn expression_indexes(model: &DataModel, queries: &[queries::QueryModel], schema: &mut Schema) {
    fn lines<'q>(
        entity: &'q str,
        filter: &'q [queries::Condition],
        includes: &'q [queries::Include],
        query: &'q str,
        out: &mut Vec<(&'q str, &'q queries::Call, &'q str)>,
    ) {
        let mut calls = Vec::new();
        for line in filter {
            line.calls(&mut calls);
        }
        out.extend(calls.into_iter().map(|call| (entity, call, query)));
        for include in includes {
            lines(
                &include.entity,
                &include.filter,
                &include.includes,
                query,
                out,
            );
        }
    }
    let mut wanted = Vec::new();
    for query in queries {
        lines(
            &query.entity,
            &query.filter,
            &query.includes,
            &query.name,
            &mut wanted,
        );
    }
    for (entity_name, call, query) in wanted {
        let Some(entity) = model.entity(entity_name) else {
            continue;
        };
        let Some(store) = &entity.store else { continue };
        let Some(expression) = jadpo_sql::condition::index_expression(entity, call) else {
            continue;
        };
        let Some(field) = entity.fields.iter().find(|f| f.name == call.field) else {
            continue;
        };
        let Some(table) = schema
            .stores
            .get_mut(store)
            .and_then(|store| store.tables.get_mut(&entity.table))
        else {
            continue;
        };
        if table
            .indexes
            .values()
            .any(|index| index.expression.as_ref() == Some(&expression))
        {
            continue;
        }
        let table_name = entity.table.as_str();
        let column = field.column.as_str();
        let mut name = physical::object_name(&[table_name, column, call.name()], "idx");
        // Another expression of the same operation and field: its own
        // index, named apart by its expression's digest.
        if table.indexes.contains_key(&name) {
            let digest = blake3::hash(expression.as_bytes()).to_hex();
            name = physical::object_name(&[table_name, column, call.name(), &digest[..8]], "idx");
        }
        table.indexes.insert(
            name,
            physical::Index {
                expression: Some(expression),
                // The columns it reads: an amount of money's two (chunk Q1).
                columns: match field.compound {
                    Some(_) => field
                        .columns()
                        .into_iter()
                        .map(|(column, _)| column)
                        .collect(),
                    None => vec![field.column.clone()],
                },
                reason: format!("query {query}"),
                predicate: visible_predicate(entity),
                collate: Vec::new(),
                digest: Vec::new(),
                method: None,
            },
        );
    }
}

/// The predicate of a derived index of `entity`'s records: the records its
/// lifecycle's `visible:` lets queries see, unless `visible:` reads
/// `clock.now`, which changes as time passes (area 5, "Indexes").
fn visible_predicate(entity: &EntityModel) -> Option<String> {
    entity
        .lifecycle
        .as_ref()
        .and_then(|lifecycle| lifecycle.visible.as_ref())
        .filter(|visible| !lifecycle::reads_now(visible))
        .and_then(|visible| jadpo_sql::condition(&mut jadpo_sql::Fixed, entity, visible, false))
}

/// The HNSW index each nearest-neighbour query searches (area 21, "The
/// index"): on its vector field's column, with the operator class of the
/// distance its type measures by, one for each field however many queries
/// search it.
fn nearest_indexes(model: &DataModel, queries: &[queries::QueryModel], schema: &mut Schema) {
    for query in queries {
        let Some(nearest) = &query.nearest else {
            continue;
        };
        let Some(entity) = model.entity(&query.entity) else {
            continue;
        };
        let Some(field) = entity.fields.iter().find(|f| f.name == nearest.field) else {
            continue;
        };
        let Some(store) = &entity.store else { continue };
        let Some(table) = schema
            .stores
            .get_mut(store)
            .and_then(|store| store.tables.get_mut(&entity.table))
        else {
            continue;
        };
        // Over 4,000 dimensions it is with_matches exactly, with no index
        // (chunk 5.5v1c).
        if nearest.search == queries::VectorSearch::Exact {
            continue;
        }
        let method = hnsw_method(nearest.metric, nearest.dimensions, Vec::new());
        let column = field.column.clone();
        // One the entity declares, tuned or not, serves it.
        if table.indexes.values().any(|index| {
            index.columns == [column.clone()]
                && index
                    .method
                    .as_ref()
                    .is_some_and(|found| found.same_but_tuning(&method))
        }) {
            continue;
        }
        let mut name = physical::object_name(&[entity.table.as_str(), column.as_str()], "idx");
        if table.indexes.contains_key(&name) {
            name = physical::object_name(&[entity.table.as_str(), column.as_str(), "hnsw"], "idx");
        }
        // Only the records its `visible:` lets queries see, as every
        // query's index of an entity with a lifecycle (area 5, "Indexes").
        let predicate = entity
            .lifecycle
            .as_ref()
            .and_then(|lifecycle| lifecycle.visible.as_ref())
            .filter(|visible| !lifecycle::reads_now(visible))
            .and_then(|visible| {
                jadpo_sql::condition(&mut jadpo_sql::Fixed, entity, visible, false)
            });
        table.indexes.insert(
            name,
            physical::Index {
                expression: None,
                columns: vec![column],
                reason: format!("query {}", query.name),
                predicate,
                collate: Vec::new(),
                digest: Vec::new(),
                method: Some(method),
            },
        );
    }
}

/// `entity`'s table; `within` names the tenancy reference its unique
/// rules hold within, which each key's columns end with (area 9).
fn table_of(
    entity: &EntityModel,
    by_name: &BTreeMap<&str, &EntityModel>,
    within: Option<&str>,
    token: Option<&str>,
    totals: &[totals::Total],
) -> physical::Table {
    let table = entity.table.as_str();
    // A time-series entity's hypertable (area 5, "Time-series entities on
    // TimescaleDB"; chunk TS1): its primary key holds the time field's
    // column after `id`, as TimescaleDB needs of every unique index, and
    // an index on that column serves a read of a span of time within
    // each partition.
    let series = entity.time_series.as_ref().and_then(|series| {
        let field = entity.fields.iter().find(|f| f.name == series.time)?;
        Some((series, field))
    });
    let mut key = vec!["id".to_string()];
    if let Some((_, field)) = series {
        key.push(field.column.clone());
    }
    let mut out = physical::Table {
        holds: physical::Holds::Entity(entity.born.clone()),
        retired: false,
        columns: BTreeMap::new(),
        primary_key: physical::Key {
            name: physical::object_name(&[table], "pkey"),
            columns: key,
        },
        unique: BTreeMap::new(),
        foreign_keys: BTreeMap::new(),
        indexes: BTreeMap::new(),
        checks: BTreeMap::new(),
        hypertable: series.map(|(series, field)| physical::Hypertable {
            time: field.column.clone(),
            partition: series.interval(),
        }),
    };
    if let Some((_, field)) = series {
        out.indexes.insert(
            physical::object_name(&[table, &field.column], "idx"),
            physical::Index {
                expression: None,
                columns: vec![field.column.clone()],
                reason: format!("time {}.{}", entity.born, field.born),
                predicate: None,
                collate: Vec::new(),
                digest: Vec::new(),
                method: None,
            },
        );
    }
    // A field's columns, by its name: a compound type's several.
    let column = |name: &str| -> Vec<String> {
        match entity.fields.iter().find(|f| f.name == name) {
            Some(field) => field.columns().into_iter().map(|(c, _)| c).collect(),
            None => vec![name.to_string()],
        }
    };
    let tenancy = within.and_then(|within| column(within).into_iter().next());
    // The columns of `fields` kept whole as their JSON, which a key or a
    // B-tree holds as each one's digest (area 5, "Unique rules"; chunk Q2).
    let digested = |fields: &[String]| -> Vec<String> {
        fields
            .iter()
            .filter_map(|name| entity.fields.iter().find(|f| &f.name == name))
            .filter(|field| field.json.is_some())
            .map(|field| field.column.clone())
            .collect()
    };
    // A field's columns, each with whether it may be `NULL` while the
    // field holds a value: an object's part that may be `none`
    // (`EmailWithName`'s name), or a choice's field its variant doesn't use.
    let parts = |field: &FieldModel| -> Vec<(String, bool)> {
        let entry = field.compound_entry();
        field
            .columns()
            .into_iter()
            .enumerate()
            .map(|(at, (column, _))| (column, entry.is_some_and(|e| e.part_may_be_none(at))))
            .collect()
    };
    // Whether a key over `fields` counts `NULL`s as equal: two values equal
    // in every part, an empty one included, are one value (area 5, "Unique
    // rules"; 2026-11-13).
    let empty_parts = |fields: &[String]| -> bool {
        fields
            .iter()
            .filter_map(|name| entity.fields.iter().find(|f| &f.name == name))
            .any(|field| parts(field).iter().any(|(_, empty)| *empty))
    };
    let mut position = 0u32;
    for field in &entity.fields {
        let columns = field.columns();
        let entry = field.compound_entry();
        for (at, (name, sql_type)) in columns.iter().enumerate() {
            // Of a compound type's columns (area 19), each one its type
            // fixes holds the currency it allows, under a check constraint,
            // and the first takes the field's other rules.
            let fixed = entry.and_then(|_| {
                field
                    .fixed
                    .iter()
                    .find(|(suffix, _)| name == &format!("{}_{suffix}", field.column))
                    .map(|(_, code)| vec![code.clone()])
            });
            let fixable = entry.is_some_and(|entry| {
                entry
                    .fixed_parts()
                    .iter()
                    .any(|(suffix, _)| name == &format!("{}_{suffix}", field.column))
            });
            let allows = match entry {
                None => field.allows.clone(),
                Some(_) if fixable => physical::Allows {
                    values: fixed.clone().unwrap_or_default(),
                    ..physical::Allows::default()
                },
                Some(_) if at == 0 => physical::Allows {
                    values: Vec::new(),
                    ..field.allows.clone()
                },
                Some(_) => physical::Allows::default(),
            };
            if let Some(values) = fixed {
                out.checks.insert(
                    physical::object_name(&[table, name], "check"),
                    physical::Check {
                        column: name.clone(),
                        values,
                        geography: false,
                        rules: None,
                        rule: None,
                    },
                );
            }
            // A `geography` column holds its type's geometry in WGS84
            // (area 20, "Storage"; chunk 5.5u4): a geometry field's own, a
            // circle's centre.
            let geometry = match entry {
                Some(entry) => jadpo_std::standard::storage::geometry_at(entry, at),
                None => field.geometry,
            };
            if sql_type == "geography"
                && let Some(geometry) = geometry
            {
                out.checks.insert(
                    physical::object_name(&[table, name], "check"),
                    physical::Check {
                        column: name.clone(),
                        values: jadpo_std::geography::geometry_types(geometry)
                            .into_iter()
                            .map(String::from)
                            .collect(),
                        geography: true,
                        rules: None,
                        rule: None,
                    },
                );
            }
            // A total's column, and its currency's when it holds money,
            // start at 0 and that currency, so a row added without them,
            // by Jadpo or a server on the build before, holds the total of
            // nothing (chunk Q17).
            let total = totals::total_of(totals, &entity.name, &field.name);
            let held = total
                .filter(|_| at == 0)
                .and_then(|total| total_held(total, by_name));
            let default = match (total, fixed_currency(field, name)) {
                (Some(_), Some(code)) => Some(jadpo_sql::text_literal(&code)),
                (Some(_), None) if at == 0 => Some("0".to_string()),
                _ => None,
            };
            out.columns.insert(
                name.clone(),
                physical::Column {
                    total: held,
                    default,
                    position,
                    field: Some(field.born.clone()),
                    sql_type: sql_type.clone(),
                    // An object's part that may be `none` (`PostalAddress`'s
                    // region) is a column that may be `NULL`.
                    nullable: field.nullable
                        || entry.is_some_and(|entry| entry.part_may_be_none(at)),
                    retired: false,
                    sealed: field.sealed.is_some(),
                    version: field.version(),
                    searched: false,
                    allows: Some(allows),
                    comment: match entry {
                        Some(entry) => entry.part_comment(at),
                        None => field.comment.clone(),
                    },
                    generated: None,
                },
            );
            position += 1;
        }
        if columns.is_empty() {
            continue;
        }
        if field.unique && field.name != "id" {
            let nulls_not_distinct = empty_parts(std::slice::from_ref(&field.name));
            // One that may be `none` keys only the records holding a
            // value, so any number may hold none.
            let predicate = (nulls_not_distinct && field.nullable).then(|| {
                let parts = parts(field);
                let parts: Vec<(&str, bool)> = parts
                    .iter()
                    .map(|(column, empty)| (column.as_str(), *empty))
                    .collect();
                jadpo_sql::table::holds_value(&parts)
            });
            out.unique.insert(
                physical::object_name(&[table, &field.column], "key"),
                physical::Unique {
                    columns: key_columns(
                        columns.iter().map(|(name, _)| name.clone()).collect(),
                        tenancy
                            .as_deref()
                            .filter(|_| token != Some(field.name.as_str())),
                    ),
                    rule: format!("{}.{}", entity.born, field.born),
                    // A value kept whole as its JSON is keyed by its
                    // digest (chunk Q2).
                    digest: digested(std::slice::from_ref(&field.name)),
                    nulls_not_distinct,
                    predicate,
                },
            );
        }
        if let Some(reference) = &field.reference
            && let Some(target) = by_name.get(reference.target.as_str())
            && (reference.on_delete.is_some() || reference.crosses_for_erasure(field, target))
        {
            // One to a person in another store is no foreign key (area 15,
            // "What erasure reaches"; chunk P4c), and is indexed all the
            // same, since erasure finds its records by it.
            if let Some(on_delete) = reference.on_delete {
                out.foreign_keys.insert(
                    physical::object_name(&[table, &field.column], "fkey"),
                    physical::ForeignKey {
                        columns: vec![field.column.clone()],
                        table: target.table.clone(),
                        on_delete: match on_delete {
                            OnDelete::Restricted => physical::OnDelete::Restrict,
                            OnDelete::Cascade => physical::OnDelete::Cascade,
                            OnDelete::Cleared => physical::OnDelete::SetNull,
                        },
                    },
                );
            }
            // A reference is indexed (area 5), unless a unique rule
            // starting with it already gives one.
            let covered = field.unique
                || entity
                    .unique
                    .iter()
                    .any(|rule| rule.fields.first() == Some(&field.name));
            if !covered {
                out.indexes.insert(
                    physical::object_name(&[table, &field.column], "idx"),
                    physical::Index {
                        expression: None,
                        columns: vec![field.column.clone()],
                        reason: format!("reference {}.{}", entity.born, field.born),
                        predicate: None,
                        collate: Vec::new(),
                        digest: Vec::new(),
                        method: None,
                    },
                );
            }
        }
    }
    // Each rule across its fields with an exact SQL form (area 5, "Rules
    // across an entity's fields"; chunk Q14).
    for rule in &entity.rules {
        let Some(condition) = entity_rules::rule_sql(entity, &rule.condition, &mut |field| {
            Some(jadpo_sql::statement::column(&field.column))
        }) else {
            continue;
        };
        out.checks.insert(
            entity_rules::rule_check_name(table, &rule.name),
            physical::Check {
                column: String::new(),
                values: Vec::new(),
                geography: false,
                rules: None,
                rule: Some(physical::RuleHeld {
                    name: rule.name.clone(),
                    written: rule.written.clone(),
                    conditions: vec![condition],
                    waiting: false,
                }),
            },
        );
    }
    for rule in &entity.unique {
        out.unique.insert(
            physical::object_name(&[table, &rule.name], "key"),
            physical::Unique {
                columns: key_columns(
                    rule.fields.iter().flat_map(|f| column(f)).collect(),
                    tenancy.as_deref(),
                ),
                rule: format!("{}.{}", entity.born, rule.name),
                digest: digested(&rule.fields),
                // A rule's fields are required, so none is `none` as a
                // whole (`data.unique_nullable_field`).
                nulls_not_distinct: empty_parts(&rule.fields),
                predicate: None,
            },
        );
    }
    for index in &entity.indexes {
        out.indexes.insert(
            physical::object_name(&[table, &index.name], "idx"),
            physical::Index {
                expression: None,
                columns: index.fields.iter().flat_map(|f| column(f)).collect(),
                reason: format!("index {}.{}", entity.born, index.name),
                predicate: None,
                collate: Vec::new(),
                // A B-tree holds a value kept as its JSON by its digest; a
                // JSON index holds the value itself (chunk Q2).
                digest: match index.kind {
                    None => digested(&index.fields),
                    Some(_) => Vec::new(),
                },
                // A geographic index is GiST, with `geography`'s own
                // operator class (area 20, "Indexes"; chunk 5.5u4).
                // An HNSW index is pgvector's, tuned as its entry says (area
                // 21, "The index"; chunk 5.5v1c). A JSON index is GIN, with
                // `jsonb`'s own operator class, `jsonb_ops` (area 5,
                // "Special kinds of index"; chunk Q2).
                method: index.kind.and_then(|kind| match kind {
                    IndexKind::Geographic => Some(physical::IndexMethod {
                        name: "gist".into(),
                        operator_class: String::new(),
                        cast: None,
                        with: Vec::new(),
                    }),
                    IndexKind::Json => Some(physical::IndexMethod {
                        name: "gin".into(),
                        operator_class: String::new(),
                        cast: None,
                        with: Vec::new(),
                    }),
                    IndexKind::Hnsw => index
                        .hnsw
                        .as_ref()
                        .map(|hnsw| hnsw_method(hnsw.metric, hnsw.dimensions, hnsw.with.clone())),
                }),
            },
        );
    }
    // The searchable words (area 16, "Search"; chunk B12): a `tsvector`
    // PostgreSQL works out from the fields on every write, after every
    // field's column, and its GIN index, holding only the records the
    // lifecycle's `visible:` lets queries see, as every derived index.
    if let Some(search) = &entity.search {
        let columns: Vec<String> = search
            .fields
            .iter()
            .filter_map(|name| entity.fields.iter().find(|f| &f.name == name))
            .map(|f| f.column.clone())
            .collect();
        let column = jadpo_std::search::COLUMN;
        out.columns.insert(
            column.to_string(),
            physical::Column {
                position,
                field: None,
                sql_type: "tsvector".to_string(),
                nullable: true,
                retired: false,
                sealed: false,
                version: false,
                searched: false,
                allows: None,
                comment: None,
                generated: Some(jadpo_sql::search::document(search.language, &columns)),
                total: None,
                default: None,
            },
        );
        let predicate = entity
            .lifecycle
            .as_ref()
            .and_then(|lifecycle| lifecycle.visible.as_ref())
            .filter(|visible| !lifecycle::reads_now(visible))
            .and_then(|visible| {
                jadpo_sql::condition(&mut jadpo_sql::Fixed, entity, visible, false)
            });
        out.indexes.insert(
            physical::object_name(&[table, column], "idx"),
            physical::Index {
                expression: None,
                columns: vec![column.to_string()],
                reason: format!("search {}", entity.born),
                predicate,
                collate: Vec::new(),
                digest: Vec::new(),
                method: Some(physical::IndexMethod {
                    name: "gin".into(),
                    operator_class: String::new(),
                    cast: None,
                    with: Vec::new(),
                }),
            },
        );
    }
    // When a person was erased (area 15, "The person's own record"; chunk
    // P4b), after the fields' columns and the searchable words.
    if entity.keeps_erased() {
        out.columns.insert(
            jadpo_std::ERASED_AT.to_string(),
            physical::Column {
                position: position + u32::from(entity.search.is_some()),
                field: None,
                sql_type: "timestamptz(3)".to_string(),
                nullable: true,
                retired: false,
                allows: None,
                comment: None,
                generated: None,
                sealed: false,
                version: false,
                searched: false,
                total: None,
                default: None,
            },
        );
    }
    out
}

impl EntityModel {
    /// Its `RecordVersion` field, when it has one (chunk Q16).
    pub fn version(&self) -> Option<&FieldModel> {
        self.fields.iter().find(|field| field.version())
    }

    /// Whether a create may give its record's `id`, `supplied: true` (area
    /// 5, "Ids the client makes"; chunk F2); never in Redis, which refuses
    /// it.
    pub fn supplied(&self) -> bool {
        !self.redis
            && self
                .fields
                .iter()
                .any(|field| field.name == "id" && field.supplied)
    }

    /// Whether erasing one of its records keeps it field by field (area
    /// 15, "The person's own record"; chunk P4b): it is a person, and a
    /// field of theirs that isn't a reference says `erase:
    /// Erasure.retained`. Its table then has a column for when each was
    /// erased ([`jadpo_std::ERASED_AT`]), and a record holding a value is
    /// hidden.
    pub fn keeps_erased(&self) -> bool {
        self.person
            && self.fields.iter().any(|field| {
                field.reference.is_none() && field.erase == Some(jadpo_std::Erasure::Retained)
            })
    }
}

/// The field called `name` of `entity`.
pub fn field<'e>(entity: &'e EntityModel, name: &str) -> Option<&'e FieldModel> {
    entity.fields.iter().find(|f| f.name == name)
}

/// A field's column type, as a parameter or column is sent; `None` when
/// the field can't be stored.
pub fn sql_type(field: &FieldModel) -> Option<jadpo_std::SqlType> {
    jadpo_std::SqlType::of_column(field.sql_type.as_deref()?)
}

/// An entity's fields as the columns a condition on them renders.
impl jadpo_sql::Columns for EntityModel {
    fn column(&self, name: &str) -> Option<jadpo_sql::Column<'_>> {
        Some(field(self, name)?.column())
    }
}

/// The name the database knows a unique rule by.
pub fn unique_constraint(entity: &EntityModel, rule: &str) -> String {
    physical::object_name(&[&entity.table, rule], "key")
}

/// The name the database knows a declared index by.
pub fn index_name(entity: &EntityModel, index: &str) -> String {
    physical::object_name(&[&entity.table, index], "idx")
}

/// The name the database knows a reference's foreign key by.
pub fn foreign_key(entity: &EntityModel, field: &FieldModel) -> String {
    physical::object_name(&[&entity.table, &field.column], "fkey")
}

/// One unique rule of an entity (area 5, "Unique rules"): a field's own
/// `unique: true`, named after the field, or a named rule over several.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UniqueRule {
    /// The field's name, or the rule's.
    pub name: String,
    /// Whether it is a field's own rule.
    pub field: bool,
    pub fields: Vec<String>,
}

/// What a write to one entity can break (area 6, "When a write is
/// refused"): its unique rules, its references, and the references that
/// can refuse deleting it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct WriteRules {
    pub unique: Vec<UniqueRule>,
    /// Each reference: the field and the entity it points at.
    pub references: Vec<(String, String)>,
    /// What can refuse deleting a record: each `restricted` reference to
    /// it, or to a record its delete cascades to, as the entity holding
    /// the reference and the field, in name order.
    pub restricting: Vec<(String, String)>,
    /// Whether the entity has a lifecycle, so code never removes its
    /// records (area 5): `delete` runs its `delete` transition.
    pub lifecycle: bool,
    /// The fields only the lifecycle's transitions change.
    pub owned: Vec<String>,
    /// The lifecycle's transitions, each an operation of the entity.
    pub transitions: Vec<TransitionRule>,
    /// A reference through which removing a record would cascade to an
    /// entity with a lifecycle: the entity holding it and the field.
    pub cascades_to_lifecycle: Option<(String, String)>,
    /// The fields no update changes: `immutable: true` (area 9).
    pub immutable: Vec<String>,
    /// The fields only an action listed in root `policy { actions: }`
    /// changes: those policy reaches the caller or the tenant through
    /// (area 9, "A user field on the record"), and those that decide who
    /// may reach a record (`decides`).
    pub fixed: Vec<String>,
    /// Of `fixed`, those a grant's `when:` tests or another record's grant
    /// goes through, its own or one a link entity's carries (area 9,
    /// "Readers chosen per record"; chunk F6).
    pub decides: Vec<String>,
    /// Whether the entity is a person (`person: true`), whose generated
    /// `erase` deletes their record and decides what happens to every
    /// record of theirs (area 15, "Erasure"; chunk P3).
    pub person: bool,
    /// Whether it keeps a history of its changes, `audit:` (area 16;
    /// chunk B11): its generated `history` reads it.
    pub audited: bool,
    /// A reference from another store to a person a delete would remove,
    /// the record's own or through a cascade: the person it would remove,
    /// the entity holding it and the field (area 15, "What erasure
    /// reaches"; chunk P4c). No foreign key would apply it.
    pub removes_across: Option<(String, String, String)>,
    /// Whether it is kept in Redis (area 5, "Entities in Redis"; chunk
    /// Q10): an update by `id` works out only whole numbers from what is
    /// stored, and its references hold no foreign key.
    pub redis: bool,
    /// Its `RecordVersion` field, by name, when it has one (area 6, "A
    /// change made from an old copy"; chunk Q16): `expected_version:`
    /// compares with it, and a stale one is mapped under it.
    pub version: Option<String>,
    /// Its rules across its stored fields (area 5, "Rules across an
    /// entity's fields"; chunk Q14), in the order written.
    pub rules: Vec<EntityRule>,
    /// Its totals a write to the records they count can take past a bound
    /// of their type, by field (area 5, "Totals the runtime keeps"; chunk
    /// Q17): what a `conflict:` arm keyed `Project.todo_count` names.
    pub limited: Vec<String>,
    /// Each such total, on any entity, counting this one's records.
    pub counted_in: Vec<CountedIn>,
    /// Every field of its that holds a total, which no write sets.
    pub totals: Vec<String>,
    /// Whether its `id` says `supplied: true` (area 5, "Ids the client
    /// makes"; chunk F2): a create may give it, and one that does can be
    /// refused by the identity, keyed `Note.id` in `conflict:`.
    pub supplied: bool,
    /// The field a time-series entity's records are kept by (area 5,
    /// "Time-series entities on TimescaleDB"; chunk TS1), which no update
    /// sets, since a record's time decides its partition.
    pub time: Option<String>,
}

/// A total with a bound that counts an entity's records (chunk Q17): a
/// create of one can take it past its bound, and so can a change to a
/// field it is moved by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CountedIn {
    /// The entity it is kept on, and its field: `Project.todo_count`.
    pub entity: String,
    pub field: String,
    /// The counted entity's fields a change to which can move a record
    /// into it: its reference, a sum's field, what its condition tests.
    pub moved_by: Vec<String>,
    /// Its condition on the counted record, when it has one: a write whose
    /// fixed values make it false leaves the record out, so can only take
    /// it off.
    pub condition: Option<queries::Condition>,
}

/// A rule across an entity's fields, as a write that can break it reads
/// it (chunk Q14).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EntityRule {
    pub name: String,
    pub condition: crate::types::across::Cond,
    /// The fields it reads.
    pub reads: Vec<String>,
    /// Whether its condition has an exact SQL form, which an update by
    /// `id` checks in its statement.
    pub sql: bool,
}

/// What one transition writes (area 5, "Lifecycle").
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TransitionRule {
    pub name: String,
    /// Whether its `when:` can refuse a visible record: a rule it can
    /// break, keyed `Entity.transition` in `conflict:`.
    pub guarded: bool,
    /// Whether its `when:` was refused where it is written.
    pub unread: bool,
    /// The fields it sets.
    pub sets: Vec<String>,
    /// Each with its fixed value, as written (chunk Q17).
    pub values: Vec<(String, queries::Value)>,
}

impl WriteRules {
    /// The unique rule called `name`: a field's own or a named one.
    pub fn unique(&self, name: &str) -> Option<&UniqueRule> {
        self.unique.iter().find(|rule| rule.name == name)
    }

    /// The transition called `name`.
    pub fn transition(&self, name: &str) -> Option<&TransitionRule> {
        self.transitions.iter().find(|t| t.name == name)
    }

    /// The rule across its fields called `name` (chunk Q14).
    pub fn rule(&self, name: &str) -> Option<&EntityRule> {
        self.rules.iter().find(|rule| rule.name == name)
    }

    /// The entity the reference field `field` points at.
    pub fn reference(&self, field: &str) -> Option<&str> {
        self.references
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, target)| target.as_str())
    }
}

/// What a write to the entity called `entity` can break: a query of its
/// own, which reads that entity and the references to it, so a body that
/// writes one entity is checked again only when that entity's rules, or
/// the references to it, change.
#[salsa::tracked(returns(ref))]
pub fn write_rules<'db>(
    db: &'db dyn Db,
    project: Project,
    entity: crate::lookups::Name<'db>,
) -> Option<WriteRules> {
    let found = entity_model(db, project, entity).as_deref()?;
    let mut rules = WriteRules {
        fixed: crate::policy::fixed_fields(db, project, &found.name),
        decides: crate::policy::deciding_fields(db, project, &found.name),
        person: found.person,
        audited: found.audit.is_some(),
        redis: found.redis,
        time: found.time_series.as_ref().map(|series| series.time.clone()),
        rules: found
            .rules
            .iter()
            .map(|rule| EntityRule {
                name: rule.name.clone(),
                condition: rule.condition.clone(),
                reads: rule.reads.clone(),
                sql: !found.redis && entity_rules::has_sql_form(found, rule),
            })
            .collect(),
        ..WriteRules::default()
    };
    for field in &found.fields {
        if field.immutable {
            rules.immutable.push(field.name.clone());
        }
        if field.supplied && field.name == "id" && !found.redis {
            rules.supplied = true;
        }
        if field.total.is_some() {
            rules.totals.push(field.name.clone());
        }
        if field.version() && rules.version.is_none() {
            rules.version = Some(field.name.clone());
        }
        if field.unique && field.name != "id" {
            rules.unique.push(UniqueRule {
                name: field.name.clone(),
                field: true,
                fields: vec![field.name.clone()],
            });
        }
        if let Some(reference) = &field.reference
            && !found.redis
        {
            // One to a person in another store is no foreign key, so
            // nothing refuses a write for what it names (chunk P4c); nor
            // is one held in Redis (chunk Q10).
            let across = reference.on_delete.is_none()
                && entity_model(db, project, Name::new(db, reference.target.clone()))
                    .as_deref()
                    .is_some_and(|target| target.store != found.store);
            if !across {
                rules
                    .references
                    .push((field.name.clone(), reference.target.clone()));
            }
        }
    }
    for rule in &found.unique {
        rules.unique.push(UniqueRule {
            name: rule.name.clone(),
            field: false,
            fields: rule.fields.clone(),
        });
    }
    if let Some(lifecycle) = &found.lifecycle {
        rules.lifecycle = true;
        rules.owned = lifecycle.owned.clone();
        rules.transitions = lifecycle
            .transitions
            .iter()
            .map(|t| TransitionRule {
                name: t.name.clone(),
                guarded: t.guarded,
                unread: t.unread,
                sets: t.set.iter().map(|(field, _)| field.clone()).collect(),
                values: t.set.clone(),
            })
            .collect();
    }
    // A delete cascades through every `cascade` reference to what it
    // deletes, and any `restricted` reference on the way refuses it.
    let mut seen: BTreeSet<String> = BTreeSet::from([found.name.clone()]);
    let mut queue: Vec<String> = vec![found.name.clone()];
    let mut restricting = BTreeSet::new();
    while let Some(current) = queue.pop() {
        let links = links_of(db, project, Name::new(db, current.clone()));
        if rules.removes_across.is_none()
            && let Some(holder) = links.erased_across.first()
        {
            rules.removes_across = Some((current, holder.entity.clone(), holder.field.clone()));
        }
        for referrer in &links.referrers {
            let holder = &referrer.holder;
            match referrer.on_delete {
                // A reference that doesn't say is reported where it is
                // declared; taken as refusing, nothing here reports a
                // knock-on of it.
                Some(OnDelete::Restricted) | None => {
                    restricting.insert((holder.entity.clone(), holder.field.clone()));
                }
                Some(OnDelete::Cascade) => {
                    if referrer.lifecycle && rules.cascades_to_lifecycle.is_none() {
                        rules.cascades_to_lifecycle =
                            Some((holder.entity.clone(), holder.field.clone()));
                    }
                    if seen.insert(holder.entity.clone()) {
                        queue.push(holder.entity.clone());
                    }
                }
                Some(OnDelete::Cleared) => {}
            }
        }
    }
    rules.restricting = restricting.into_iter().collect();
    // The totals with a bound, its own and those counting its records
    // (chunk Q17).
    for total in totals::totals(db, project).iter().filter(|t| t.limited) {
        if total.entity == found.name {
            rules.limited.push(total.field.clone());
        }
        if total.counted == found.name {
            rules.counted_in.push(CountedIn {
                entity: total.entity.clone(),
                field: total.field.clone(),
                moved_by: total.moved_by().into_iter().collect(),
                condition: total.condition.clone(),
            });
        }
    }
    Some(rules)
}
