//! Column types (area 5, "Storage types"): each field's type maps to its
//! store engine's native column type, and the source never names one; and
//! the system tables' columns.

use std::collections::BTreeMap;

use jadpo_graph::schema::{Allows, Column, Holds, Key, Table, object_name};
use jadpo_graph::stored_json;
use jadpo_std::{Builtin, Num};

use crate::lookups::NameView;
use crate::types::{Def, Ty, TypeView};

/// The names a stored value keeps (area 5, "What a rename keeps"): each
/// type, field and variant inside it by the name it was born with, read
/// through the identity registry, so `jadpo rename` keeps what is stored
/// under the old name. Without a symbol table, the names now.
#[derive(Clone, Copy)]
pub struct Born<'n>(pub Option<&'n dyn NameView>);

impl Born<'_> {
    /// The names now.
    pub const NOW: Born<'static> = Born(None);

    /// The born name of field `path` of the type or entity `host`, its own
    /// part only: `line` for `Label.text` born `Label.line`.
    pub fn field(&self, host: &str, path: &[String]) -> String {
        let now = path.last().cloned().unwrap_or_default();
        match self.0 {
            Some(names) => own(crate::graph::field_key(names, host, path).name(), &now),
            None => now,
        }
    }

    /// The born name of variant `variant` of enum `host`, its own part.
    pub fn variant(&self, host: &str, variant: &str) -> String {
        match self.0 {
            Some(names) => own(
                crate::graph::variant_key(names, host, variant).name(),
                variant,
            ),
            None => variant.to_string(),
        }
    }

    /// The name a stored value's reads know type `name` by: its name, its
    /// own part the one it was born with. A type that moves between
    /// domains keeps its own part, so its domain never shows.
    pub fn ty(&self, name: &str) -> String {
        let Some(names) = self.0 else {
            return name.to_string();
        };
        let born = crate::graph::type_born(names, name);
        let (outer, now) = match name.rsplit_once('.') {
            Some((outer, now)) => (Some(outer), now),
            None => (None, name),
        };
        let born = own(&born, now);
        match outer {
            _ if born == now => name.to_string(),
            Some(outer) => format!("{outer}.{born}"),
            None => born,
        }
    }
}

/// The last part of a dotted born name, or `now` when there is none.
fn own(born: &str, now: &str) -> String {
    born.rsplit('.')
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(now)
        .to_string()
}

/// The most digits a Jadpo decimal holds (area 2).
const DECIMAL_DIGITS: u32 = 38;

/// The PostgreSQL column type for a field of type `ty` (its `?` left
/// aside), or the type's name when it has none in this compiler.
pub fn column_type(table: &dyn TypeView, ty: &Ty) -> Result<String, String> {
    // A vector, whose structure is a list of decimals, is stored in a
    // pgvector `vector` (area 21, chunk 5.5v1).
    if table
        .rule_chain(ty)
        .iter()
        .any(|(_, rules)| rules.standard == Some(jadpo_std::standard::ai::VECTOR))
    {
        return Ok("vector".into());
    }
    let structure = table.structure(ty);
    Ok(match &structure {
        // A token or a key is kept only as its verifier, by the runtime
        // (area 8).
        // And a configuration value is a secret, which never leaves the
        // server (area 10).
        Ty::Prim(prim) if prim.is_secret() => {
            return Err(prim.name().to_string());
        }
        Ty::Prim(
            prim @ (Builtin::ApiToken
            | Builtin::ServiceKey
            | Builtin::WebhookSecret
            | Builtin::ClientSecret
            | Builtin::SignInCode
            | Builtin::SignInToken),
        ) => {
            return Err(prim.name().to_string());
        }
        // A standard type is stored as its data entry says (area 19).
        Ty::Prim(prim) if let Some(entry) = jadpo_std::standard::of_builtin(*prim) => {
            entry.column_type().into()
        }
        Ty::Prim(prim) => match prim.representation() {
            Builtin::Bool => "boolean".into(),
            Builtin::Text => "text".into(),
            Builtin::Bytes => "bytea".into(),
            Builtin::Int => integer(table, ty),
            Builtin::Decimal => decimal(table, ty),
            // A socket's id, made of a `Uuid` (area 7).
            Builtin::Uuid => "uuid".into(),
            // The standard types are stored as their entries say, above;
            // the page types are made of text and numbers, which
            // `representation` has already given.
            Builtin::Instant
            | Builtin::CalendarDate
            | Builtin::ZonedTime
            | Builtin::Duration
            | Builtin::Money
            | Builtin::Quantity(_)
            | Builtin::Percentage
            | Builtin::Unit
            | Builtin::Email
            | Builtin::Url
            | Builtin::IpAddress
            | Builtin::PageCursor
            | Builtin::PageSize
            | Builtin::SearchText
            | Builtin::ApiToken
            | Builtin::ServiceKey
            | Builtin::WebhookSecret
            | Builtin::ClientSecret
            | Builtin::SignInCode
            | Builtin::SignInToken
            | Builtin::PostgresUrl
            | Builtin::RedisUrl
            | Builtin::SigningKey
            | Builtin::EncryptionKey
            | Builtin::PrivateKey
            | Builtin::MatterFabric
            | Builtin::MatterThreadDataset
            // Text for people is shown, never stored (area 10), and a
            // plural count only picks the form of a message's wording.
            | Builtin::PresentationText
            | Builtin::PluralCount
            // Made of an `Int` or a `Uuid`, which `representation` has
            // already given.
            | Builtin::RecordVersion
            | Builtin::SocketId => {
                return Err(prim.name().to_string());
            }
        },
        // A range in PostgreSQL's range type of its ends (area 19,
        // "Ranges", chunk 5.5w).
        Ty::Opaque(name, args) if name == jadpo_std::RANGE => {
            let item = args.first().and_then(|item| table.representation(item));
            match item {
                Some(Builtin::Int | Builtin::Duration) => "int8range".into(),
                Some(Builtin::Decimal) => "numrange".into(),
                Some(Builtin::Instant) => "tstzrange".into(),
                Some(Builtin::CalendarDate) => "daterange".into(),
                _ => return Err(structure.to_string()),
            }
        }
        Ty::Named(name) | Ty::Opaque(name, _)
            if let Some(entry) = jadpo_std::standard_type(name) =>
        {
            entry.column_type().into()
        }
        // A batch run an entity keeps, as its type's JSON (area 12), and a
        // stored file (area 16, chunk 6.4b).
        Ty::Opaque(name, args)
            if args.is_empty() && jadpo_std::batch::kept_fields(name).is_some() =>
        {
            "jsonb".into()
        }
        Ty::Named(name) => match table.def(name) {
            Some(Def::Enum { variants }) => {
                if variants.iter().any(|v| v.fields.is_some()) {
                    "jsonb".into()
                } else {
                    "text".into()
                }
            }
            Some(Def::Fields { .. }) => "jsonb".into(),
            _ => return Err(name.clone()),
        },
        Ty::List(_) | Ty::Set(_) | Ty::Map(..) => "jsonb".into(),
        other => return Err(other.to_string()),
    })
}

/// What the field typed `field` (`Todo.priority`, so the field's own
/// settings count) allows beyond its column type: an enum's variants, and
/// the bounds, lengths and patterns its rules set, most specific first,
/// since a refinement only narrows.
pub fn allows(table: &dyn TypeView, born: Born<'_>, field: &Ty) -> Allows {
    let mut out = Allows::default();
    if let Some(stored) = born_variants(table, born, field) {
        // As the column holds them: `Currency`'s by code (area 19), and
        // each by the name it was born with (area 5).
        out.values = stored.into_iter().map(|(_, stored)| stored).collect();
        out.values.sort();
    }
    for (_, rules) in table.rule_chain(field) {
        if out.min.is_none() {
            out.min = rules.min.map(|n| n.to_string());
        }
        if out.max.is_none() {
            out.max = rules.max.map(|n| n.to_string());
        }
        out.min_length = out.min_length.or(rules.min_length);
        out.max_length = out.max_length.or(rules.max_length);
        if let Some(pattern) = &rules.pattern
            && !out.patterns.contains(pattern)
        {
            out.patterns.push(pattern.clone());
        }
        // A `Money` type's one currency, which its currency column holds
        // (area 19).
        if out.values.is_empty()
            && let Some(code) = rules.currency.and_then(jadpo_std::money::code)
        {
            out.values = vec![code.to_string()];
        }
    }
    out.patterns.sort();
    out
}

/// The variants of the enum without data a field typed `field` holds, in
/// declared order, each with the text its column stores it as: its code
/// for a standard enum stored by code (`Currency`, area 19), else the name
/// it was born with (area 5). `None` for any other type.
pub fn born_variants(
    table: &dyn TypeView,
    born: Born<'_>,
    field: &Ty,
) -> Option<Vec<(String, String)>> {
    let Ty::Named(name) = table.structure(field) else {
        return None;
    };
    let Some(Def::Enum { variants }) = table.def(&name) else {
        return None;
    };
    if variants.iter().any(|v| v.fields.is_some()) {
        return None;
    }
    let coded = jadpo_std::standard::stored_by_code(&name).is_some();
    Some(
        variants
            .iter()
            .map(|v| {
                let stored = if coded {
                    jadpo_std::standard::stored_variant(&name, &v.name).to_string()
                } else {
                    born.variant(&name, &v.name)
                };
                (v.name.clone(), stored)
            })
            .collect(),
    )
}

/// What a structured field typed `field` (`Parcel.label`, so its own
/// settings count) reads when stored whole as its type's JSON (area 5,
/// "Storage types"; chunk 5.9c): the value's shape and every object and
/// enum of the application's inside it, with the rules along each part's
/// chain, as the route codec reads it back. Its `?` is the column's
/// `NULL`, so the value itself is never `none`.
pub fn json_reads(table: &dyn TypeView, born: Born<'_>, field: &Ty) -> stored_json::Reads {
    let mut types = BTreeMap::new();
    let shape = match json_shape(table, born, field, &mut types) {
        stored_json::Shape::Optional(inner) => *inner,
        shape => shape,
    };
    stored_json::Reads { shape, types }
}

fn json_shape(
    table: &dyn TypeView,
    born: Born<'_>,
    ty: &Ty,
    types: &mut BTreeMap<String, stored_json::Named>,
) -> stored_json::Shape {
    use stored_json::Shape;
    let optional = match ty {
        Ty::Nullable(_) => true,
        Ty::Field(host, path) => table
            .field(host, path)
            .is_some_and(|f| matches!(f.declared, Ty::Nullable(_))),
        _ => false,
    };
    if optional {
        let inner = match ty {
            Ty::Nullable(inner) => (**inner).clone(),
            other => other.strip_nullable().clone(),
        };
        let shape = match &inner {
            // A field's own rules are kept with the type it is.
            Ty::Field(..) => json_shape_of(table, born, &inner, types),
            _ => json_shape(table, born, &inner, types),
        };
        return Shape::Optional(Box::new(shape));
    }
    json_shape_of(table, born, ty, types)
}

/// [`json_shape`] of a type that isn't `none`.
fn json_shape_of(
    table: &dyn TypeView,
    born: Born<'_>,
    ty: &Ty,
    types: &mut BTreeMap<String, stored_json::Named>,
) -> stored_json::Shape {
    use stored_json::{Named, Shape};
    let rules: Vec<&jadpo_std::Rules> = table.rule_chain(ty).into_iter().map(|(_, r)| r).collect();
    let lengths = || {
        (
            rules.iter().find_map(|r| r.min_length),
            rules.iter().find_map(|r| r.max_length),
        )
    };
    let structure = table.structure(ty);
    match &structure {
        Ty::List(item) | Ty::Set(item) => {
            let (min_length, max_length) = lengths();
            Shape::List {
                set: matches!(structure, Ty::Set(_)),
                item: Box::new(json_shape(table, born, item, types)),
                min_length,
                max_length,
            }
        }
        Ty::Map(key, value) => {
            let (min_length, max_length) = lengths();
            Shape::Map {
                key: Box::new(json_shape(table, born, key, types)),
                value: Box::new(json_shape(table, born, value, types)),
                min_length,
                max_length,
            }
        }
        Ty::Named(name) if jadpo_std::standard_type(name).is_none() => match table.def(name) {
            Some(Def::Fields { fields, rules, .. }) => {
                // Each by the name it was born with (area 5, "What a
                // rename keeps").
                let named = born.ty(name);
                if !types.contains_key(&named) {
                    // Held first, so a type that holds itself stops here.
                    types.insert(
                        named.clone(),
                        Named::Object {
                            fields: BTreeMap::new(),
                            rules: Vec::new(),
                        },
                    );
                    let fields: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
                    let mut written: Vec<String> = rules
                        .iter()
                        .map(|rule| format!("{}: {}", rule.name, rule.written))
                        .collect();
                    written.sort();
                    let fields = fields
                        .into_iter()
                        .map(|field| {
                            let at = Ty::Field(name.clone(), vec![field.clone()]);
                            let stored = born.field(name, std::slice::from_ref(&field));
                            (stored, json_shape(table, born, &at, types))
                        })
                        .collect();
                    types.insert(
                        named.clone(),
                        Named::Object {
                            fields,
                            rules: written,
                        },
                    );
                }
                Shape::Named(named)
            }
            Some(Def::Enum { variants }) => {
                let named = born.ty(name);
                if !types.contains_key(&named) {
                    types.insert(
                        named.clone(),
                        Named::Enum {
                            variants: BTreeMap::new(),
                        },
                    );
                    let variants: Vec<(String, Option<Vec<String>>)> = variants
                        .iter()
                        .map(|v| {
                            (
                                v.name.clone(),
                                v.fields
                                    .as_ref()
                                    .map(|fields| fields.iter().map(|f| f.name.clone()).collect()),
                            )
                        })
                        .collect();
                    let variants = variants
                        .into_iter()
                        .map(|(variant, fields)| {
                            let fields = fields.map(|fields| {
                                fields
                                    .into_iter()
                                    .map(|field| {
                                        let at = Ty::Field(
                                            name.clone(),
                                            vec![variant.clone(), field.clone()],
                                        );
                                        let stored =
                                            born.field(name, &[variant.clone(), field.clone()]);
                                        (stored, json_shape(table, born, &at, types))
                                    })
                                    .collect()
                            });
                            (born.variant(name, &variant), fields)
                        })
                        .collect();
                    types.insert(named.clone(), Named::Enum { variants });
                }
                Shape::Named(named)
            }
            _ => Shape::Value(json_scalar(structure.to_string(), &rules)),
        },
        _ => Shape::Value(json_scalar(structure.to_string(), &rules)),
    }
}

/// A value built on a built-in or standard type `ty`, with the rules along
/// its chain, most specific first: the first bound and length found hold,
/// since a refinement only narrows, and every pattern and other rule.
fn json_scalar(ty: String, chain: &[&jadpo_std::Rules]) -> stored_json::Scalar {
    let mut out = stored_json::Scalar {
        ty,
        ..stored_json::Scalar::default()
    };
    for rules in chain {
        if out.min.is_none() {
            out.min = rules.min.map(|n| n.to_string());
        }
        if out.max.is_none() {
            out.max = rules.max.map(|n| n.to_string());
        }
        out.min_length = out.min_length.or(rules.min_length);
        out.max_length = out.max_length.or(rules.max_length);
        out.scale = out.scale.or(rules.scale);
        if let Some(pattern) = &rules.pattern
            && !out.patterns.contains(pattern)
        {
            out.patterns.push(pattern.clone());
        }
        let other = jadpo_std::Rules {
            min: None,
            max: None,
            min_length: None,
            max_length: None,
            pattern: None,
            scale: None,
            ..(*rules).clone()
        };
        if other != jadpo_std::Rules::default() {
            let text = format!("{other:?}");
            if !out.other.contains(&text) {
                out.other.push(text);
            }
        }
    }
    out.patterns.sort();
    out.other.sort();
    out
}

/// The declared bounds of a number type, most specific first: a
/// refinement only narrows, so the first `min` and `max` found hold.
fn bounds(table: &dyn TypeView, ty: &Ty) -> (Option<Num>, Option<Num>, Option<u32>) {
    let (mut min, mut max, mut scale) = (None, None, None);
    for (_, rules) in table.rule_chain(ty) {
        min = min.or(rules.min);
        max = max.or(rules.max);
        scale = scale.or(rules.scale);
    }
    (min, max, scale)
}

/// `smallint`, `integer` or `bigint`, from the declared range.
fn integer(table: &dyn TypeView, ty: &Ty) -> String {
    let (min, max, _) = bounds(table, ty);
    let within = |low: i128, high: i128| {
        min.is_some_and(|n| n.compare(Num::whole(low)).is_ge())
            && max.is_some_and(|n| n.compare(Num::whole(high)).is_le())
    };
    if within(i128::from(i16::MIN), i128::from(i16::MAX)) {
        "smallint".into()
    } else if within(i128::from(i32::MIN), i128::from(i32::MAX)) {
        "integer".into()
    } else {
        "bigint".into()
    }
}

/// `numeric(p, s)`: the scale from `scale:`, the precision from the
/// declared range when there is one, else the most a decimal holds.
fn decimal(table: &dyn TypeView, ty: &Ty) -> String {
    let (min, max, scale) = bounds(table, ty);
    let Some(scale) = scale else {
        return "numeric".into();
    };
    let digits = |n: &Option<Num>| n.map(integer_digits);
    let precision = match (digits(&min), digits(&max)) {
        (Some(a), Some(b)) => (a.max(b) + scale).clamp(scale.max(1), DECIMAL_DIGITS),
        _ => DECIMAL_DIGITS,
    };
    format!("numeric({precision}, {scale})")
}

/// How many digits a number's whole part has: `123.45` has three.
fn integer_digits(n: Num) -> u32 {
    let whole = n.mantissa.unsigned_abs() / 10u128.pow(n.scale.min(38));
    let mut digits = 1;
    let mut rest = whole / 10;
    while rest > 0 {
        digits += 1;
        rest /= 10;
    }
    digits
}

fn column(position: u32, sql_type: &str, nullable: bool) -> Column {
    Column {
        position,
        field: None,
        sql_type: sql_type.to_string(),
        nullable,
        retired: false,
        sealed: false,
        version: false,
        searched: false,
        allows: None,
        comment: None,
        generated: None,
        total: None,
        default: None,
    }
}

/// A system table as a store's schema holds it (area 5, "System
/// tables"): its definition, made once in `jadpo-std` for the checker
/// and the runtime alike (chunk 6.8), with its constraints and indexes
/// named from its table and columns as an entity's are.
pub fn system_table(system: &jadpo_std::system::SystemTable) -> Table {
    use jadpo_graph::schema::{ForeignKey, Index, OnDelete, Unique};
    let table = system.table;
    let named = |columns: &[&str], suffix: &str| {
        object_name(
            &std::iter::once(table)
                .chain(columns.iter().copied())
                .collect::<Vec<_>>(),
            suffix,
        )
    };
    let strings = |columns: &[&str]| columns.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let columns = system
        .columns
        .iter()
        .enumerate()
        .map(|(position, c)| {
            let position = u32::try_from(position).unwrap_or(u32::MAX);
            let mut made = column(position, &c.sql_type.postgres_column(), c.nullable);
            made.default = c.default.map(str::to_string);
            (c.name.to_string(), made)
        })
        .collect();
    let unique = system
        .unique
        .iter()
        .map(|u| {
            (
                named(u.columns, "key"),
                Unique {
                    columns: strings(u.columns),
                    rule: u.rule.to_string(),
                    digest: Vec::new(),
                    nulls_not_distinct: false,
                    predicate: None,
                },
            )
        })
        .collect();
    let foreign_keys = system
        .foreign_keys
        .iter()
        .map(|f| {
            (
                named(f.columns, "fkey"),
                ForeignKey {
                    columns: strings(f.columns),
                    table: f.table.to_string(),
                    on_delete: OnDelete::Cascade,
                },
            )
        })
        .collect();
    let indexes = system
        .indexes
        .iter()
        .map(|i| {
            (
                named(i.columns, "idx"),
                Index {
                    expression: None,
                    columns: strings(i.columns),
                    reason: i.reason.to_string(),
                    predicate: None,
                    collate: Vec::new(),
                    digest: Vec::new(),
                    method: None,
                },
            )
        })
        .collect();
    Table {
        holds: Holds::System(system.name().to_string()),
        retired: false,
        columns,
        primary_key: Key {
            name: object_name(&[table], "pkey"),
            columns: strings(system.primary_key),
        },
        unique,
        foreign_keys,
        indexes,
        checks: BTreeMap::new(),
        hypertable: None,
    }
}
