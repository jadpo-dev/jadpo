//! Rules across an entity's fields (area 5, "Rules across an entity's
//! fields"; chunk Q14): each rule as the data model holds it, the fields it
//! reads, and its exact SQL form, which a `CHECK` constraint holds and an
//! update by `id` checks in its statement.
//!
//! A condition has an exact SQL form when PostgreSQL works it out as Jadpo
//! does for every value: it reads only fields kept whole in one column that
//! can't be `none` (numbers, durations, instants, dates, `Bool`, `Uuid`,
//! text and enums without data), literals of numbers and `Bool`, enum
//! variants, `and`, `or`, `not`, `+` and `-` of numbers and durations, and
//! comparisons: `==` and `!=` of any two values of one kind, and the
//! orderings of numbers, durations, instants and dates, never of text,
//! which PostgreSQL orders by its collation. Anything else, a `match`, a
//! call, a field that may be `none` or one kept as JSON, sealed or
//! generated, is the application's alone.

use jadpo_diag::Span;
use jadpo_std::Builtin;
use jadpo_syntax::ast::{self, AstNode};

use super::{EntityModel, FieldModel};
use crate::tree;
use crate::types::across::{Cond, CrossDef};

/// One rule across an entity's stored fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleModel {
    pub name: String,
    /// Its condition, as its proof and its SQL form read it.
    pub condition: Cond,
    /// As written, on one line: `ends > starts`.
    pub written: String,
    /// The entity's fields it reads, each once, in the order written.
    pub reads: Vec<String>,
    /// Where its name is written.
    pub span: Span,
}

impl RuleModel {
    /// `rule` as written in the entity `fields` belong to.
    pub(crate) fn read(path: &str, rule: &ast::RuleMember, fields: &[String]) -> Option<RuleModel> {
        let def = CrossDef::from_member(rule)?;
        let mut reads: Vec<String> = Vec::new();
        if let Some(condition) = rule.condition() {
            for node in condition.syntax().descendants() {
                let Some(name) = ast::NameRef::cast(node.clone()) else {
                    continue;
                };
                // `stay.ends` reads `stay`, not a field called `ends`.
                if let Some(parent) = node.parent().and_then(ast::FieldExpr::cast)
                    && parent.name_ref().is_some_and(|n| n.syntax() == &node)
                {
                    continue;
                }
                let Some(text) = tree::name_ref_text(&name) else {
                    continue;
                };
                if fields.contains(&text) && !reads.contains(&text) {
                    reads.push(text);
                }
            }
        }
        let span = rule
            .name()
            .map(|n| tree::node_span(path, n.syntax()))
            .unwrap_or_else(|| tree::node_span(path, rule.syntax()));
        Some(RuleModel {
            name: def.name,
            condition: def.condition,
            written: def.written,
            reads,
            span,
        })
    }

    /// As a `conflict:` arm keys it: `Booking.ends_after_start`.
    pub fn key(&self, entity: &str) -> String {
        format!("{entity}.{}", self.name)
    }
}

/// The name of the check holding `rule` of the entity kept in `table`:
/// `booking_ends_after_start_rule`. A field's check ends `_rules`, so the
/// two never share a name.
pub fn rule_check_name(table: &str, rule: &str) -> String {
    jadpo_graph::schema::object_name(&[table, rule], "rule")
}

/// What a value is, as its SQL form compares it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Number,
    Duration,
    Instant,
    Date,
    Bool,
    Uuid,
    Text,
    /// An enum without data, by the field's name, its variants stored as
    /// text.
    Enum(String),
}

/// The kind of value `field` keeps in its one column, when SQL can test
/// it as Jadpo does.
fn field_kind(field: &FieldModel) -> Option<Kind> {
    if field.nullable
        || field.compound.is_some()
        || field.json.is_some()
        || field.sealed.is_some()
        || field.generated.is_some()
        || field.geometry.is_some()
        || field.file.is_some()
        || field.range_item.is_some()
    {
        return None;
    }
    Some(match field.builtin {
        Some(Builtin::Int | Builtin::Decimal) => Kind::Number,
        Some(Builtin::Duration) => Kind::Duration,
        Some(Builtin::Instant) => Kind::Instant,
        Some(Builtin::CalendarDate) => Kind::Date,
        Some(Builtin::Bool) => Kind::Bool,
        Some(Builtin::Uuid) => Kind::Uuid,
        Some(Builtin::Text) if field.allows.values.is_empty() => Kind::Text,
        None if !field.allows.values.is_empty() => Kind::Enum(field.name.clone()),
        _ => return None,
    })
}

/// The text `field`'s column stores for its variant `variant`.
fn stored_variant(field: &FieldModel, variant: &str) -> Option<String> {
    match &field.born_variants {
        Some(born) => born
            .iter()
            .find(|(name, _)| name == variant)
            .map(|(_, stored)| stored.clone()),
        None => field
            .allows
            .values
            .iter()
            .any(|value| value == variant)
            .then(|| variant.to_string()),
    }
}

fn quoted(text: &str) -> String {
    jadpo_sql::text_literal(text)
}

/// `condition`'s exact SQL form over `entity`'s fields, each field's value
/// the SQL `value` gives for it (its column, or what a write sets it to);
/// `None` when it has none.
pub fn rule_sql(
    entity: &EntityModel,
    condition: &Cond,
    value: &mut dyn FnMut(&FieldModel) -> Option<String>,
) -> Option<String> {
    let (sql, kind) = form(entity, condition, value, None)?;
    (kind == Some(Kind::Bool)).then_some(sql)
}

/// Whether `rule` has an exact SQL form.
pub fn has_sql_form(entity: &EntityModel, rule: &RuleModel) -> bool {
    rule_sql(entity, &rule.condition, &mut |field| {
        Some(jadpo_sql::statement::column(&field.column))
    })
    .is_some()
}

/// The SQL of `cond` and its kind; a literal number's kind is `None`
/// until the other side of its comparison says, and a variant needs the
/// enum field it is compared with, `against`.
fn form(
    entity: &EntityModel,
    cond: &Cond,
    value: &mut dyn FnMut(&FieldModel) -> Option<String>,
    against: Option<&Kind>,
) -> Option<(String, Option<Kind>)> {
    let field_of = |name: &str| entity.fields.iter().find(|f| f.name == name);
    Some(match cond {
        Cond::Name(name) => {
            let field = field_of(name)?;
            let kind = field_kind(field)?;
            (value(field)?, Some(kind))
        }
        Cond::Number(num) => (num.to_string(), None),
        Cond::Bool(flag) => (
            (if *flag { "TRUE" } else { "FALSE" }).to_string(),
            Some(Kind::Bool),
        ),
        // `Status.open`, compared with an enum field.
        Cond::Field(receiver, variant) => {
            let Cond::Name(ty) = receiver.as_ref() else {
                return None;
            };
            if field_of(ty).is_some() {
                // A field read through: a structured value, kept as JSON.
                return None;
            }
            let Some(Kind::Enum(field)) = against else {
                return None;
            };
            let field = field_of(field)?;
            (
                quoted(&stored_variant(field, variant)?),
                Some(Kind::Enum(field.name.clone())),
            )
        }
        Cond::Not(inner) => {
            let (sql, kind) = form(entity, inner, value, None)?;
            if kind != Some(Kind::Bool) {
                return None;
            }
            (format!("NOT ({sql})"), Some(Kind::Bool))
        }
        Cond::Negate(inner) => {
            let (sql, kind) = form(entity, inner, value, None)?;
            if !matches!(kind, Some(Kind::Number | Kind::Duration)) {
                return None;
            }
            (format!("(-{sql})"), kind)
        }
        Cond::Binary(op, lhs, rhs) => {
            // Each side, a variant read against the other side's enum.
            let side = |cond: &Cond| matches!(cond, Cond::Field(..));
            let (left, right) = if side(lhs) && !side(rhs) {
                let right = form(entity, rhs, value, None)?;
                let left = form(entity, lhs, value, right.1.as_ref())?;
                (left, right)
            } else {
                let left = form(entity, lhs, value, None)?;
                let right = form(entity, rhs, value, left.1.as_ref())?;
                (left, right)
            };
            let ((l, lk), (r, rk)) = (left, right);
            match op.as_str() {
                "and" | "or" => {
                    if lk != Some(Kind::Bool) || rk != Some(Kind::Bool) {
                        return None;
                    }
                    let word = if op == "and" { "AND" } else { "OR" };
                    (format!("({l} {word} {r})"), Some(Kind::Bool))
                }
                "+" | "-" => {
                    let kind = same(lk, rk)?;
                    if !matches!(kind, Kind::Number | Kind::Duration) {
                        return None;
                    }
                    (format!("({l} {op} {r})"), Some(kind))
                }
                "==" | "!=" => {
                    same(lk, rk)?;
                    let sql_op = if op == "==" { "=" } else { "<>" };
                    (format!("{l} {sql_op} {r}"), Some(Kind::Bool))
                }
                "<" | "<=" | ">" | ">=" => {
                    let kind = same(lk, rk)?;
                    if !matches!(
                        kind,
                        Kind::Number | Kind::Duration | Kind::Instant | Kind::Date
                    ) {
                        return None;
                    }
                    (format!("{l} {op} {r}"), Some(Kind::Bool))
                }
                _ => return None,
            }
        }
        Cond::Text(_) | Cond::Other => return None,
    })
}

/// The kind both sides share: a literal number takes a number's or a
/// duration's; two literals have none.
fn same(left: Option<Kind>, right: Option<Kind>) -> Option<Kind> {
    match (left, right) {
        (Some(a), Some(b)) if a == b => Some(a),
        (Some(Kind::Number), None) | (None, Some(Kind::Number)) => Some(Kind::Number),
        _ => None,
    }
}
