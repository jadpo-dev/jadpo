//! Totals the runtime keeps (area 5, "Totals the runtime keeps"; chunk
//! Q17): a field with `total: count(<reference>[, condition])` or
//! `total: sum(<reference>, <field>[, condition])` holds how many records
//! of another entity refer to its record, or what one of their fields adds
//! up to, kept by the database in the same transaction as every change to
//! those records.
//!
//! A field's `total:` is read with its entity ([`written`]), as names
//! only, since what it counts is another entity's. [`totals_read`] reads
//! every total once every entity is read: the counted entity and its
//! reference, the summed field, the condition, written as a lifecycle's
//! `when:` is on the counted record's fields, and the total's type, which
//! a count builds on `Int` with `min: 0` and a sum on the summed field's
//! own built-in type. A bound on its type is a limit: the write that would
//! take it past maps it in `conflict:`, keyed by the total
//! ([`Total::limited`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use jadpo_db::{Db, ItemKind, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::Num;
use jadpo_syntax::ast::{self, AstNode, Decl, Expr};

use super::queries::Condition;
use super::{EntityModel, FieldModel};
use crate::lookups::{Lookup, Name, NameView};
use crate::tree::{self, node_span};
use crate::types::TypeView;

/// What a total adds up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TotalKind {
    /// `count(...)`: one for each record.
    Count,
    /// `sum(...)`: a field of each record.
    Sum,
}

impl TotalKind {
    pub fn word(self) -> &'static str {
        match self {
            TotalKind::Count => "count",
            TotalKind::Sum => "sum",
        }
    }
}

/// A field's `total:` as written, read with its entity: the names it
/// gives, which [`totals_read`] checks against the entity it counts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TotalModel {
    pub kind: TotalKind,
    /// As written, on one line: `count(Cheer.story_id)`.
    pub written: String,
    /// The entity whose records it counts.
    pub counted: String,
    /// That entity's reference to this one.
    pub reference: String,
    /// What a sum adds up: a field of the counted entity.
    pub summed: Option<String>,
    /// The condition, as written, when it has one.
    pub condition: Option<String>,
}

/// A total as every check, the schema and the plan read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Total {
    /// The entity it is kept on, and its field.
    pub entity: String,
    pub field: String,
    pub kind: TotalKind,
    /// As written: `count(Cheer.story_id)`.
    pub written: String,
    pub counted: String,
    pub reference: String,
    pub summed: Option<String>,
    pub condition: Option<Condition>,
    /// The counted entity's fields its condition tests, in name order.
    pub reads: Vec<String>,
    /// Whether a record added to it can take it past a bound of its type:
    /// then each write that can add one maps the bound in `conflict:`,
    /// keyed `Entity.field`. A removed record never can, since a total's
    /// parts all have one sign ([`totals_read`] refuses a bound on one
    /// whose parts may have either).
    pub limited: bool,
}

impl Total {
    /// As a `conflict:` arm keys it: `Project.todo_count`.
    pub fn key(&self) -> String {
        format!("{}.{}", self.entity, self.field)
    }

    /// The counted entity's fields a write may change and so move a record
    /// into or out of it: its reference, the summed field and what its
    /// condition tests.
    pub fn moved_by(&self) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = self.reads.iter().cloned().collect();
        out.insert(self.reference.clone());
        if let Some(summed) = &self.summed {
            out.insert(summed.clone());
        }
        out
    }
}

/// Every total, with the problems found reading them, each with the path of
/// the file it is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TotalsRead {
    pub totals: Arc<Vec<Total>>,
    pub problems: Vec<(String, Diagnostic)>,
}

/// A field's `total:` (`value`, at `at`), read with its entity: its form,
/// `count(<Entity>.<reference>[, condition])` or
/// `sum(<Entity>.<reference>, <Entity>.<field>[, condition])`.
pub(super) fn written(
    path: &str,
    entity: &str,
    field: &str,
    value: &Expr,
    out: &mut Vec<Diagnostic>,
) -> Option<TotalModel> {
    let at = node_span(path, value.syntax());
    let shape = |out: &mut Vec<Diagnostic>, what: String| {
        out.push(
            Diagnostic::new(
                &rule::DATA_TOTAL_INVALID,
                format!("`{entity}.{field}`'s `total:` isn't a count or a sum"),
            )
            .at(at.clone(), "not a total")
            .reason(format!(
                "{what} A total is `count(<Entity>.<reference>)`, how many records refer to this one, or `sum(<Entity>.<reference>, <Entity>.<field>)`, what one of their fields adds up to, either with a condition on those records last."
            ))
            .next("Write `count(<Entity>.<reference>)` or `sum(<Entity>.<reference>, <Entity>.<field>)`"),
        );
    };
    let Expr::CallExpr(call) = value else {
        shape(
            out,
            format!("`{}` isn't a call.", tree::written(value.syntax())),
        );
        return None;
    };
    let kind = match call.expr() {
        Some(Expr::NameRef(name)) => match tree::name_ref_text(&name).as_deref() {
            Some("count") => TotalKind::Count,
            Some("sum") => TotalKind::Sum,
            Some(other) => {
                shape(out, format!("`{other}` isn't `count` or `sum`."));
                return None;
            }
            None => return None,
        },
        _ => {
            shape(
                out,
                format!(
                    "`{}` isn't `count` or `sum`.",
                    call.expr()
                        .map(|e| tree::written(e.syntax()))
                        .unwrap_or_default()
                ),
            );
            return None;
        }
    };
    let args: Vec<Expr> = call
        .arg_list()
        .iter()
        .flat_map(|list| list.args())
        .filter_map(|arg| arg.expr())
        .collect();
    let fields = match kind {
        TotalKind::Count => 1,
        TotalKind::Sum => 2,
    };
    if args.len() < fields || args.len() > fields + 1 {
        shape(
            out,
            format!(
                "`{}` takes {} and a condition if any, and is given {}.",
                kind.word(),
                if fields == 1 {
                    "a reference"
                } else {
                    "a reference and a field"
                },
                args.len()
            ),
        );
        return None;
    }
    let field_of = |expr: &Expr| -> Option<(String, String)> {
        let (first, rest) = tree::dotted(expr)?;
        match rest.as_slice() {
            [name] => Some((tree::name_ref_text(&first)?, tree::name_ref_text(name)?)),
            _ => None,
        }
    };
    let Some((counted, reference)) = field_of(&args[0]) else {
        shape(
            out,
            format!(
                "`{}` isn't a reference written `<Entity>.<field>`.",
                tree::written(args[0].syntax())
            ),
        );
        return None;
    };
    let summed = if kind == TotalKind::Sum {
        match field_of(&args[1]) {
            Some((holder, summed)) if holder == counted => Some(summed),
            Some((holder, summed)) => {
                shape(
                    out,
                    format!(
                        "`{holder}.{summed}` isn't a field of `{counted}`, whose records the sum adds up."
                    ),
                );
                return None;
            }
            None => {
                shape(
                    out,
                    format!(
                        "`{}` isn't a field written `{counted}.<field>`.",
                        tree::written(args[1].syntax())
                    ),
                );
                return None;
            }
        }
    } else {
        None
    };
    let condition = args.get(fields).map(|expr| on_one_line(expr.syntax()));
    Some(TotalModel {
        kind,
        written: on_one_line(value.syntax()),
        counted,
        reference,
        summed,
        condition,
    })
}

/// `node` as written, on one line: `count(Cheer.story_id, Cheer.loud ==
/// true)`.
fn on_one_line(node: &jadpo_syntax::SyntaxNode) -> String {
    node.text()
        .to_string()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
}

/// Every total in the project, read against the entities it counts.
#[salsa::tracked(returns(ref))]
pub fn totals_read(db: &dyn Db, project: Project) -> TotalsRead {
    let entities = super::Entities::new(db, project);
    let mut totals = Vec::new();
    let mut problems = Vec::new();
    for name in super::entity_names(db, project) {
        let Some(read) = super::entity_read(db, project, Name::new(db, name.clone())).as_ref()
        else {
            continue;
        };
        let entity = &read.model;
        if !entity.fields.iter().any(|field| field.total.is_some()) {
            continue;
        }
        let mut reader = Reading {
            db,
            project,
            entities,
            entity,
            out: Vec::new(),
        };
        for (at, field) in entity.fields.iter().enumerate() {
            let Some(model) = &field.total else {
                continue;
            };
            let span = read
                .spans
                .fields
                .get(at)
                .cloned()
                .unwrap_or_else(|| read.spans.name.clone());
            if let Some(total) = reader.total(field, model, span) {
                totals.push(total);
            }
        }
        reader.unique_and_rules(&read.spans);
        problems.extend(
            reader
                .out
                .into_iter()
                .map(|problem| (entity.path.clone(), problem)),
        );
    }
    TotalsRead {
        totals: Arc::new(totals),
        problems,
    }
}

/// Every total in the project, without positions: what the schema, the
/// write checks and the plan read.
#[salsa::tracked(returns(ref))]
pub fn totals(db: &dyn Db, project: Project) -> Arc<Vec<Total>> {
    Arc::clone(&totals_read(db, project).totals)
}

/// The problems of the totals written in the file at `path`.
pub fn total_problems(db: &dyn Db, project: Project, path: &str) -> Vec<Diagnostic> {
    totals_read(db, project)
        .problems
        .iter()
        .filter(|(at, _)| at == path)
        .map(|(_, problem)| problem.clone())
        .collect()
}

/// The totals that count records of `entity`.
pub fn counting<'t>(totals: &'t [Total], entity: &str) -> impl Iterator<Item = &'t Total> {
    totals.iter().filter(move |total| total.counted == entity)
}

/// The total kept in `field` of `entity`, if it is one.
pub fn total_of<'t>(totals: &'t [Total], entity: &str, field: &str) -> Option<&'t Total> {
    totals
        .iter()
        .find(|total| total.entity == entity && total.field == field)
}

struct Reading<'db, 'e> {
    db: &'db dyn Db,
    project: Project,
    entities: super::Entities<'db>,
    entity: &'e EntityModel,
    out: Vec<Diagnostic>,
}

/// A number's least and greatest values, as its type's rules say.
#[derive(Clone, Copy, Debug, Default)]
struct Range {
    min: Option<Num>,
    max: Option<Num>,
}

impl Range {
    fn of(lookup: &dyn TypeView, ty: &crate::types::Ty) -> Range {
        let mut out = Range::default();
        for (_, rules) in lookup.rule_chain(ty) {
            if out.min.is_none() {
                out.min = rules.min;
            }
            if out.max.is_none() {
                out.max = rules.max;
            }
        }
        out
    }

    /// Whether a value may be above 0.
    fn above_zero(&self) -> bool {
        self.max
            .is_none_or(|max| max.compare(Num::whole(0)).is_gt())
    }

    /// Whether a value may be below 0.
    fn below_zero(&self) -> bool {
        self.min
            .is_none_or(|min| min.compare(Num::whole(0)).is_lt())
    }

    /// Whether 0 is among its values.
    fn holds_zero(&self) -> bool {
        self.min
            .is_none_or(|min| min.compare(Num::whole(0)).is_le())
            && self
                .max
                .is_none_or(|max| max.compare(Num::whole(0)).is_ge())
    }
}

/// What a sum adds up, by its built-in type.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Adds {
    Int,
    /// A decimal with this many places.
    Decimal(u32),
    /// An amount of money in this one currency.
    Money(String),
}

fn adds(field: &FieldModel) -> Option<Adds> {
    if field.json.is_some() || field.sealed.is_some() {
        return None;
    }
    match (field.compound, field.builtin) {
        (Some("Money"), _) => field
            .fixed
            .iter()
            .find(|(suffix, _)| *suffix == "currency")
            .map(|(_, code)| Adds::Money(code.clone())),
        (None, Some(jadpo_std::Builtin::Int)) => Some(Adds::Int),
        (None, Some(jadpo_std::Builtin::Decimal)) => field.scale.map(Adds::Decimal),
        _ => None,
    }
}

impl Adds {
    fn written(&self) -> String {
        match self {
            Adds::Int => "`Int`".to_string(),
            Adds::Decimal(scale) => format!("`Decimal` with `scale: {scale}`"),
            Adds::Money(code) => format!("`Money` in `{code}`"),
        }
    }
}

impl Reading<'_, '_> {
    fn invalid(&mut self, at: Span, headline: String, label: &str, reason: String, next: String) {
        self.out.push(
            Diagnostic::new(&rule::DATA_TOTAL_INVALID, headline)
                .at(at, label.to_string())
                .reason(reason)
                .next(next),
        );
    }

    fn type_problem(
        &mut self,
        at: Span,
        headline: String,
        label: &str,
        reason: String,
        next: String,
    ) {
        self.out.push(
            Diagnostic::new(&rule::DATA_TOTAL_TYPE, headline)
                .at(at, label.to_string())
                .reason(reason)
                .next(next),
        );
    }

    /// The syntax of `field`'s `total:` call, for its condition and for
    /// where a problem points.
    fn call(&self, field: &str) -> Option<(String, ast::CallExpr)> {
        let lookup = Lookup::new(self.db, self.project);
        let symbol = lookup
            .declared(&self.entity.name)
            .iter()
            .find(|s| s.kind == ItemKind::Entity)?
            .clone();
        let file = crate::lookups::file_at(
            self.db,
            self.project,
            Name::new(self.db, symbol.path.clone()),
        )?;
        let source = tree::source(self.db, file)?;
        let Some(Decl::EntityDecl(decl)) = tree::decl_at(&source, symbol.index) else {
            return None;
        };
        let (_, member) = tree::members(decl.member_list())
            .into_iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some(field))?;
        let Some(Expr::RecordExpr(record)) = member.value() else {
            return None;
        };
        let (_, total) = tree::members(record.member_list())
            .into_iter()
            .find(|(name, _)| tree::name_text(name).as_deref() == Some("total"))?;
        match total.value()? {
            Expr::CallExpr(call) => Some((symbol.path, call)),
            _ => None,
        }
    }

    fn total(&mut self, field: &FieldModel, model: &TotalModel, field_span: Span) -> Option<Total> {
        let entity = self.entity;
        let name = &entity.name;
        let (path, call) = self.call(&field.name)?;
        let at = node_span(&path, call.syntax());
        let args: Vec<Expr> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .filter_map(|arg| arg.expr())
            .collect();
        let arg_span = |at_arg: usize| {
            args.get(at_arg)
                .map_or_else(|| at.clone(), |arg| node_span(&path, arg.syntax()))
        };
        let lookup = Lookup::new(self.db, self.project);
        // The entity it counts. A name that is nothing is resolution's.
        let Some(counted) = self.entities.get(&model.counted) else {
            let declared = lookup.declared(&model.counted);
            if !declared.is_empty() {
                self.invalid(
                    arg_span(0),
                    format!("`{name}.{}` counts `{}`, which isn't an entity", field.name, model.counted),
                    "not an entity",
                    "A total counts the records of another entity that refer to this one, so it names one of that entity's references.".to_string(),
                    "Name a reference of the entity whose records it counts".to_string(),
                );
            }
            return None;
        };
        let written_reference = format!("{}.{}", counted.name, model.reference);
        let Some(reference) = counted.fields.iter().find(|f| f.name == model.reference) else {
            let near = nearest(
                &model.reference,
                counted.fields.iter().map(|f| f.name.as_str()),
            );
            self.invalid(
                arg_span(0),
                format!("`{}` has no field `{}`", counted.name, model.reference),
                "not declared",
                format!(
                    "A total counts the `{}` records whose reference names this `{name}`, so it names that reference.{}",
                    counted.name,
                    near.map(|n| format!(" Did you mean `{n}`?")).unwrap_or_default()
                ),
                format!("Name the reference of `{}` to `{name}`", counted.name),
            );
            return None;
        };
        if reference
            .reference
            .as_ref()
            .is_none_or(|target| target.target != *name)
        {
            let points = match &reference.reference {
                Some(target) => format!("refers to `{}`", target.target),
                None => "isn't a reference".to_string(),
            };
            self.invalid(
                arg_span(0),
                format!("`{written_reference}` doesn't refer to `{name}`"),
                &format!("{points}, not to `{name}`"),
                format!(
                    "`{name}.{}` counts the records that refer to its own record, so it names a reference to `{name}`, a field typed `{name}.id`; `{written_reference}` {points}.",
                    field.name
                ),
                format!("Name a reference of `{}` typed `{name}.id`", counted.name),
            );
            return None;
        }
        // One store, one domain, and a database.
        let place = |entity: &EntityModel| {
            lookup
                .declared(&entity.name)
                .iter()
                .find(|s| s.kind == ItemKind::Entity)
                .map(|s| s.ownership.clone())
        };
        if counted.store != entity.store || place(counted) != place(entity) {
            let what = if counted.store != entity.store {
                format!(
                    "`{}` is kept in `{}` and `{name}` in `{}`",
                    counted.name,
                    counted.store.as_deref().unwrap_or_default(),
                    entity.store.as_deref().unwrap_or_default()
                )
            } else {
                format!("`{}` is in another domain than `{name}`", counted.name)
            };
            self.invalid(
                arg_span(0),
                format!("`{name}.{}` counts records kept apart from it", field.name),
                "in another store or domain",
                format!(
                    "A total is kept in the same transaction as each write to the records it counts, which only one database and one domain can share, and {what}."
                ),
                "Count them with an event and a subscriber's counter instead".to_string(),
            );
            return None;
        }
        if entity.redis || counted.redis {
            let holder = if entity.redis { name } else { &counted.name };
            self.invalid(
                at.clone(),
                format!("`{name}.{}` can't be kept in Redis", field.name),
                "in Redis",
                format!(
                    "`{holder}` is kept in Redis, which runs no statement a total could be kept in; a total is kept by the database, in the same transaction as each write to the records it counts."
                ),
                "Count them with an event and a subscriber's counter instead".to_string(),
            );
            return None;
        }
        // The field it is kept in.
        let mut clean = true;
        if field.nullable {
            self.type_problem(
                field_span.clone(),
                format!("`{name}.{}` is a total, so it is never `none`", field.name),
                "can be `none`",
                "A total of no records is 0, so every record holds a total.".to_string(),
                format!("Make `{}` required", field.name),
            );
            clean = false;
        }
        let settings: Vec<&str> = [
            (field.unique, "unique"),
            (field.generated.is_some(), "generated"),
            (field.immutable, "immutable"),
            (field.retention.is_some(), "retention"),
            (field.erase.is_some(), "erase"),
            (field.sealed.is_some(), "encrypted"),
        ]
        .into_iter()
        .filter(|(set, _)| *set)
        .map(|(_, word)| word)
        .collect();
        if let Some(word) = settings.first() {
            self.invalid(
                at.clone(),
                format!("`{name}.{}` is a total and has `{word}:`", field.name),
                "a total",
                format!(
                    "The runtime keeps a total from the records it counts, in the same transaction as each write to them, so nothing else sets, clears or seals it, and `{word}:` says something only a field a write sets can mean."
                ),
                format!("Remove `{word}:`"),
            );
            clean = false;
        }
        let own = Range::of(
            &lookup,
            &crate::types::Ty::Field(name.clone(), vec![field.name.clone()]),
        );
        // What each record adds.
        let parts = match model.kind {
            TotalKind::Count => {
                let zero = own
                    .min
                    .is_some_and(|min| min.compare(Num::whole(0)).is_eq());
                if field.builtin != Some(jadpo_std::Builtin::Int)
                    || field.compound.is_some()
                    || field.json.is_some()
                    || !zero
                {
                    self.type_problem(
                        field_span.clone(),
                        format!("`{name}.{}` counts records, so its type is built on `Int` with `min: 0`", field.name),
                        "not a count's type",
                        format!(
                            "A count is a whole number of records, never below none, so its type says so: built on `Int`, with `min: 0`, and a `max:` if it has a limit. `{name}.{}` is `{}`.",
                            field.name,
                            field.ty
                        ),
                        "Type it as one built on `Int` with `min: 0`".to_string(),
                    );
                    return None;
                }
                Range {
                    min: Some(Num::whole(1)),
                    max: Some(Num::whole(1)),
                }
            }
            TotalKind::Sum => {
                let summed_name = model.summed.clone().unwrap_or_default();
                let written_summed = format!("{}.{summed_name}", counted.name);
                let Some(summed) = counted.fields.iter().find(|f| f.name == summed_name) else {
                    let near =
                        nearest(&summed_name, counted.fields.iter().map(|f| f.name.as_str()));
                    self.invalid(
                        arg_span(1),
                        format!("`{}` has no field `{summed_name}`", counted.name),
                        "not declared",
                        format!(
                            "A sum adds up a field of the `{}` records it counts.{}",
                            counted.name,
                            near.map(|n| format!(" Did you mean `{n}`?"))
                                .unwrap_or_default()
                        ),
                        format!("Name a field of `{}`", counted.name),
                    );
                    return None;
                };
                let Some(kind) =
                    adds(summed).filter(|_| !summed.nullable && summed.total.is_none())
                else {
                    let why = if summed.nullable {
                        "it can be `none`, which adds nothing a reader can tell from 0".to_string()
                    } else if summed.total.is_some() {
                        "it is a total itself, which the runtime keeps from other records"
                            .to_string()
                    } else {
                        format!("it is `{}`", summed.ty)
                    };
                    self.invalid(
                        arg_span(1),
                        format!("`{written_summed}` can't be summed"),
                        "not a number a sum adds",
                        format!(
                            "A sum adds up a required `Int`, a `Decimal` with a `scale:`, or an amount of money whose type fixes its currency, the same way in the database as in Jadpo; {why}."
                        ),
                        format!("Sum another field of `{}`, or count its records", counted.name),
                    );
                    return None;
                };
                let total_kind = adds(field);
                if total_kind.as_ref() != Some(&kind) {
                    self.type_problem(
                        field_span.clone(),
                        format!("`{name}.{}` adds up `{written_summed}`, so its type is built on the same", field.name),
                        "not the summed field's type",
                        format!(
                            "A sum holds what its parts add up to, so its type is built on what `{written_summed}` is, {}, with bounds of its own; `{name}.{}` is `{}`.",
                            kind.written(),
                            field.name,
                            field.ty
                        ),
                        format!("Type `{}` on {}", field.name, kind.written()),
                    );
                    return None;
                }
                Range::of(
                    &lookup,
                    &crate::types::Ty::Field(counted.name.clone(), vec![summed_name]),
                )
            }
        };
        if !own.holds_zero() {
            self.type_problem(
                field_span.clone(),
                format!("`{name}.{}` can't be 0, which a record with nothing counted holds", field.name),
                "0 not allowed",
                "A total of no records is 0: a new record starts there, and goes back there when what it counts is gone, so its type allows 0.".to_string(),
                "Give its type a `min:` of at most 0 and a `max:` of at least 0".to_string(),
            );
            return None;
        }
        let bounded = own.min.is_some() || own.max.is_some();
        if model.kind == TotalKind::Sum && parts.above_zero() && parts.below_zero() && bounded {
            self.type_problem(
                field_span.clone(),
                format!("`{name}.{}` has a bound, and adds up values above and below 0", field.name),
                "a bound removing a record could break",
                format!(
                    "Removing a record takes its part off the total, which for a part below 0 raises it and above 0 lowers it, so removing one could take the total past its bound; a cascade, a purge or an erasure removes records and can't be refused. The bound holds when every part has one sign: give `{}.{}`'s type a `min: 0`, or a `max: 0`.",
                    counted.name,
                    model.summed.clone().unwrap_or_default()
                ),
                format!("Give the summed field's type a `min: 0`, or remove `{}`'s bound", field.name),
            );
            return None;
        }
        // Adding a record can take it past `max` when parts may be above 0,
        // and past `min` when they may be below.
        let limited = (own.max.is_some() && parts.above_zero())
            || (own.min.is_some() && parts.below_zero() && model.kind == TotalKind::Sum);
        // Its condition, on the counted record's own stored fields.
        let mut reads = Vec::new();
        let condition = match &model.condition {
            None => None,
            Some(_) => {
                let expr = args.last()?;
                let file_lookup = match crate::lookups::file_at(
                    self.db,
                    self.project,
                    Name::new(self.db, path.clone()),
                ) {
                    Some(file) => Lookup::for_file(self.db, self.project, file),
                    None => Lookup::new(self.db, self.project),
                };
                let mut problems = Vec::new();
                let condition = super::lifecycle::total_condition(
                    &file_lookup,
                    &path,
                    counted,
                    expr,
                    &mut problems,
                );
                let failed = !problems.is_empty();
                self.out.extend(problems);
                let condition = condition.filter(|_| !failed)?;
                let span = node_span(&path, expr.syntax());
                if super::lifecycle::reads_now(&condition) {
                    self.invalid(
                        span,
                        format!("`{name}.{}`'s condition reads `clock.now`", field.name),
                        "changes with time",
                        "A total changes only when a record it counts does, so its condition tests what is stored, never the time.".to_string(),
                        "Test the counted records' stored fields alone".to_string(),
                    );
                    return None;
                }
                let mut tested = BTreeSet::new();
                condition.fields(&mut tested);
                if let Some(total) = tested.iter().find(|f| {
                    counted
                        .fields
                        .iter()
                        .any(|c| &c.name == *f && c.total.is_some())
                }) {
                    self.invalid(
                        span,
                        format!("`{name}.{}`'s condition tests `{}.{total}`, a total", field.name, counted.name),
                        "tests a total",
                        "A total's condition tests the counted records' own stored fields; one the runtime keeps from other records changes without a write to the record it is on.".to_string(),
                        "Test another field".to_string(),
                    );
                    return None;
                }
                if jadpo_sql::condition(&mut jadpo_sql::Fixed, counted, &condition, false).is_none()
                {
                    self.invalid(
                        span,
                        format!("`{name}.{}`'s condition has no SQL form", field.name),
                        "the database can't test it",
                        "The database keeps a total, testing its condition on each record a write changes, so the condition is one SQL can test exactly as Jadpo does.".to_string(),
                        "Test the counted records' fields with `==`, `!=`, orderings and `none` checks".to_string(),
                    );
                    return None;
                }
                // A reference the database clears when what it names is
                // deleted could add a record to a total with a bound, by a
                // delete that can't be refused for it.
                if limited
                    && let Some(cleared) = tested.iter().find(|f| {
                        counted.fields.iter().any(|c| {
                            &c.name == *f
                                && c.reference.as_ref().is_some_and(|r| {
                                    r.on_delete == Some(jadpo_std::OnDelete::Cleared)
                                })
                        })
                    })
                {
                    self.invalid(
                        span,
                        format!("`{name}.{}` has a bound and tests `{}.{cleared}`, which a delete clears", field.name, counted.name),
                        "cleared by `OnDelete.cleared`",
                        format!(
                            "Deleting the record `{}.{cleared}` names clears it, which could add a `{}` to the total and take it past its bound, and nothing maps a refusal of that delete for it.",
                            counted.name, counted.name
                        ),
                        "Test another field, or remove the bound from the total's type".to_string(),
                    );
                    return None;
                }
                reads = tested.into_iter().collect();
                Some(condition)
            }
        };
        if !clean {
            return None;
        }
        Some(Total {
            entity: name.clone(),
            field: field.name.clone(),
            kind: model.kind,
            written: model.written.clone(),
            counted: counted.name.clone(),
            reference: model.reference.clone(),
            summed: model.summed.clone(),
            condition,
            reads,
            limited,
        })
    }

    /// A unique rule over a total, and a rule across the entity's fields
    /// reading one: each would refuse a write to another record, the one
    /// the total counts, that can't map it.
    fn unique_and_rules(&mut self, spans: &super::EntitySpans) {
        let entity = self.entity;
        let totals: Vec<&str> = entity
            .fields
            .iter()
            .filter(|field| field.total.is_some())
            .map(|field| field.name.as_str())
            .collect();
        for rule in &entity.unique {
            if let Some(total) = rule.fields.iter().find(|f| totals.contains(&f.as_str())) {
                self.invalid(
                    spans.name.clone(),
                    format!("`{}.{}` covers `{total}`, a total", entity.name, rule.name),
                    "a unique rule over a total",
                    format!(
                        "The runtime changes `{total}` as the records it counts are written, and a write to one of those can't be refused by another record's unique rule."
                    ),
                    format!("Leave `{total}` out of `{}`", rule.name),
                );
            }
        }
        for rule in &entity.rules {
            if let Some(total) = rule.reads.iter().find(|f| totals.contains(&f.as_str())) {
                self.invalid(
                    rule.span.clone(),
                    format!("`{}.{}` reads `{total}`, a total", entity.name, rule.name),
                    "a rule over a total",
                    format!(
                        "The runtime changes `{total}` as the records it counts are written, and a write to one of those isn't checked against `{}`'s rules. A limit on a total is a bound on its type, which those writes map in `conflict:`.",
                        entity.name
                    ),
                    format!("Put the limit in `{total}`'s type as a `max:`, or test another field"),
                );
            }
        }
    }
}
