//! A Matter cluster's calls in a body (area 11, "Commands, reads and
//! writes"; area 9, "Commands to a Matter device"; chunk MT5):
//!
//! - `home.<cluster>.<command>(endpoint, field: value, ...)` sends one of
//!   the cluster's commands, its fields as named arguments; a field the
//!   device may go without (one Matter lets be null or absent, or a
//!   bitmap) may be left out.
//! - `home.<cluster>.write_<attribute>(endpoint, value)` sets one
//!   attribute the cluster lets a client write.
//! - `home.<cluster>.read(endpoint)` reads the cluster's attributes now,
//!   as its `Matter.<Cluster>.State`.
//!
//! Each is an outside call: only an action of a domain the connection
//! lists makes one, never a function or a test. Each fails on
//! `unreachable`, `unsupported`, `refused` and `device_gone`, mapped at
//! the call; one its `attempt` doesn't map is a fault when it comes. A
//! command to an endpoint read from a record of an entity is an update of
//! that record, checked before it is sent ([`ClusterCall::subject`]). The
//! endpoint is followed back to that record through the names that hold it
//! ([`ReadFrom`]); one that can't be is of no record, and its command
//! needs the action's own line under `actions:`
//! ([`crate::policy::reach::Act::Commands`]).

use jadpo_diag::{Diagnostic, nearest, rule};
use jadpo_std::matter::{CALL_CONDITIONS, CallKind as Kind, ClusterCall, ENDPOINT};
use jadpo_std_data::matter::{Cluster, Value};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::super::shape::FieldsBase;
use super::super::table::Def;
use super::super::ty::{Prim, Ty};
use super::facts::Reach;
use super::{Body, CallKind, Context, Fallible, LocalKind, node_key};

/// The record an endpoint was read from (area 9, "Commands to a Matter
/// device"): `lamp`, a `Lamp`, for `lamp.endpoint`.
#[derive(Clone, Debug)]
pub(super) struct ReadFrom {
    /// The record's entity.
    entity: String,
    /// The record, as it is written: names alone, which read again give
    /// the same record while the local they start at holds it.
    pub(super) record: Expr,
    /// The local it starts at, and the fields after it.
    local: usize,
    fields: Vec<String>,
}

/// The Matter cluster whose calls `group` names, in snake case.
pub(super) fn cluster_named(group: &str) -> Option<&'static Cluster> {
    jadpo_std_data::matter::model::CLUSTERS
        .iter()
        .find(|cluster| cluster.snake == group)
}

/// Whether a command's field may be left out: Matter lets it be null or
/// absent, or it is a bitmap, sent empty.
pub(crate) fn may_omit(field: &jadpo_std_data::matter::Field) -> bool {
    field.nullable || field.optional || matches!(field.value, Value::Bits(_))
}

impl Body<'_> {
    /// `connection.<group>.<member>(...)` on the Matter connection
    /// `connection`, `group` being `cluster`'s calls.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cluster_call(
        &mut self,
        cluster: &'static Cluster,
        member: &str,
        connection: &str,
        call: &ast::CallExpr,
        callee: &Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        let group = format!("{connection}.{}", cluster.snake);
        let kind = if member == "read" {
            Some(Kind::Read)
        } else if let Some(attribute) = member.strip_prefix("write_") {
            match cluster.attribute(attribute) {
                Some(found) if found.writable => Some(Kind::Write(found.name.to_string())),
                Some(found) => {
                    let span = self.span(callee);
                    self.out.push(
                        Diagnostic::new(
                            &rule::SEMANTIC_UNKNOWN_CALLEE,
                            format!("`{group}` can't write `{}`", found.name),
                        )
                        .at(span, "not a writable attribute")
                        .reason(format!(
                            "Matter lets a client write only some of a cluster's attributes, and `{}` of {} isn't one of them; the device sets it itself.",
                            found.name, cluster.name
                        ))
                        .next(format!(
                            "Read it with `{group}.read(endpoint)`, or write one of {}",
                            writable_list(cluster)
                        )),
                    );
                    return failed(self);
                }
                None => None,
            }
        } else {
            cluster
                .commands
                .iter()
                .find(|command| command.snake == member)
                .map(|command| Kind::Command(command.name.to_string()))
        };
        let Some(kind) = kind else {
            let span = self.span(callee);
            let mut known: Vec<String> = cluster
                .commands
                .iter()
                .map(|command| command.snake.to_string())
                .collect();
            known.extend(
                cluster
                    .attributes
                    .iter()
                    .filter(|attribute| attribute.writable)
                    .map(|attribute| format!("write_{}", attribute.name)),
            );
            known.push("read".to_string());
            let near = nearest(member, known.iter().map(String::as_str));
            let mut problem = Diagnostic::new(
                &rule::SEMANTIC_UNKNOWN_CALLEE,
                format!("`{group}` has no `{member}`"),
            )
            .at(span, "not one of the cluster's calls")
            .reason(format!(
                "`{group}` holds {}'s commands, a `write_` for each attribute a client may write, and `read`.",
                cluster.name
            ));
            problem = match near {
                Some(near) => problem.next(format!("Use `{group}.{near}` instead")),
                None => problem.next(format!(
                    "Call one of {}'s commands, a `write_<attribute>` or `read`",
                    cluster.name
                )),
            };
            self.out.push(problem);
            return failed(self);
        };
        let does = match &kind {
            Kind::Command(_) => "sends a command to a device",
            Kind::Write(_) => "writes an attribute of a device",
            Kind::Read => "reads a device's attributes",
        };
        if self.context.is_pure() {
            let span = self.span(callee);
            let who = super::capital(self.context.with_a());
            self.out.push(
                Diagnostic::new(
                    &rule::EFFECT_FUNCTION_PERSISTENCE,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "a Matter connection")
                .reason(format!(
                    "{who} is pure, and `{written}` {does}, outside the program; only an action calls a connection."
                ))
                .next(format!("Call `{written}` in an action, and pass in what it gives")),
            );
            return failed(self);
        }
        if self.context == Context::Test {
            let span = self.span(callee);
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("A test can't call `{written}`"),
                )
                .at(span, "a Matter connection")
                .reason(format!(
                    "`{written}` {does}; a test reaches its devices through the application's actions, which answer through the connection's fake (Testing)."
                ))
                .next("Call an action that does this"),
            );
            return failed(self);
        }
        let span = self.span(callee);
        if !self.reaches_matter(connection, span) {
            return failed(self);
        }
        let args = Self::arguments(call);
        let endpoint_ty = Ty::Named(ENDPOINT.to_string());
        let positional: Vec<&ast::Arg> = args.iter().filter(|arg| arg.name().is_none()).collect();
        let named_args: Vec<(String, &ast::Arg)> = args
            .iter()
            .filter_map(|arg| Some((Self::arg_name(arg)?, arg)))
            .collect();
        let out_of_order = args
            .iter()
            .position(|arg| arg.name().is_some())
            .is_some_and(|first| args.iter().skip(first).any(|arg| arg.name().is_none()));
        // What each kind takes after the endpoint.
        let (in_order, by_name, required): (Vec<Ty>, Vec<(String, Ty)>, Vec<String>) = match &kind {
            Kind::Read => (Vec::new(), Vec::new(), Vec::new()),
            Kind::Write(attribute) => {
                let state = format!("Matter.{}.State", cluster.name);
                let declared = self
                    .table
                    .fields(&state)
                    .and_then(|fields| fields.iter().find(|field| field.name == *attribute))
                    .map_or(Ty::Error, |field| field.declared.clone());
                let nullable = cluster
                    .attribute(attribute)
                    .is_some_and(|found| found.nullable);
                let ty = if nullable {
                    declared
                } else {
                    declared.strip_nullable().clone()
                };
                (vec![ty], Vec::new(), Vec::new())
            }
            Kind::Command(name) => {
                let request = format!("Matter.{}.{name}", cluster.name);
                let fields = self
                    .table
                    .fields(&request)
                    .map(<[_]>::to_vec)
                    .unwrap_or_default();
                let command = cluster.command(name);
                let mut by_name = Vec::new();
                let mut required = Vec::new();
                for field in fields.iter().filter(|field| field.name != "endpoint") {
                    let omissible = command
                        .and_then(|command| {
                            command.fields.iter().find(|known| known.name == field.name)
                        })
                        .is_some_and(may_omit);
                    if !omissible {
                        required.push(field.name.clone());
                    }
                    by_name.push((field.name.clone(), field.declared.clone()));
                }
                (Vec::new(), by_name, required)
            }
        };
        let unknown = named_args
            .iter()
            .find(|(name, _)| !by_name.iter().any(|(known, _)| known == name));
        let missing: Vec<&String> = required
            .iter()
            .filter(|name| !named_args.iter().any(|(given, _)| given == *name))
            .collect();
        if positional.len() != 1 + in_order.len()
            || unknown.is_some()
            || out_of_order
            || !missing.is_empty()
        {
            let at = self.arg_list_span(call);
            let takes = match &kind {
                Kind::Read => "the endpoint alone".to_string(),
                Kind::Write(_) => "the endpoint, then the value to write".to_string(),
                Kind::Command(_) if by_name.is_empty() => "the endpoint alone".to_string(),
                Kind::Command(_) => {
                    let fields: Vec<String> = by_name
                        .iter()
                        .map(|(name, _)| {
                            if required.contains(name) {
                                format!("`{name}:`")
                            } else {
                                format!("`{name}:` if you give it")
                            }
                        })
                        .collect();
                    format!("the endpoint, then {}", crate::and_list(&fields))
                }
            };
            let example = match &kind {
                Kind::Read | Kind::Command(_) if required.is_empty() => {
                    format!("Write `{written}(device.endpoint)`")
                }
                Kind::Write(_) => format!("Write `{written}(device.endpoint, value)`"),
                _ => format!(
                    "Write `{written}(device.endpoint, {})`",
                    required
                        .iter()
                        .map(|name| format!("{name}: ..."))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            let headline = match (unknown, missing.first()) {
                (Some((name, _)), _) => format!("`{written}` has no `{name}:`"),
                (None, Some(name)) => format!("`{written}` needs `{name}:`"),
                (None, None) => format!("`{written}` takes {takes}"),
            };
            self.out.push(
                Diagnostic::new(&rule::TYPE_ARGUMENT_COUNT, headline)
                    .at(at, format!("{} given", args.len()))
                    .reason(format!(
                        "`{written}` takes {takes}; a field the device may go without may be left out."
                    ))
                    .next(example),
            );
            return failed(self);
        }
        let mut given = Vec::new();
        let mut subject = None;
        for (at, (arg, ty)) in positional
            .iter()
            .zip(std::iter::once(&endpoint_ty).chain(&in_order))
            .enumerate()
        {
            let Some(value) = arg.expr() else {
                continue;
            };
            self.check(&value, ty);
            if at == 0
                && let Some(from) = self.read_from(&value)
            {
                subject = Some(from.entity);
                self.facts
                    .commanded
                    .insert(node_key(call.syntax()), from.record);
            }
        }
        for (name, arg) in &named_args {
            let Some((_, ty)) = by_name.iter().find(|(known, _)| known == name) else {
                continue;
            };
            if let Some(value) = arg.expr() {
                self.check(&value, ty);
            }
            given.push(name.clone());
        }
        let key = node_key(call.syntax());
        self.facts.constructions.insert(
            key,
            Fallible::Construction(
                CALL_CONDITIONS
                    .iter()
                    .map(|(condition, _)| (*condition).to_string())
                    .collect(),
            ),
        );
        let result = match &kind {
            Kind::Read => Ty::Named(
                self.table
                    .canonical(&format!("Matter.{}.State", cluster.name)),
            ),
            _ => Ty::Prim(Prim::Unit),
        };
        let reach = Reach::Cluster(
            connection.to_string(),
            Box::new(ClusterCall {
                cluster: cluster.name.to_string(),
                kind,
                given,
                subject,
                mapped: Vec::new(),
            }),
        );
        (result, CallKind::Effect(written.to_string()), reach)
    }

    /// The record the endpoint `value` was read from, when every step from
    /// one to the other is sure (area 9, "Commands to a Matter device"): a
    /// field of a record, of an `Object` a record holds, or a name that
    /// never changes and was given one ([`Self::reads_endpoint`]). `None`
    /// for any other, such as a parameter, an item of a list, what a call
    /// gives or a `var mut`.
    fn read_from(&self, value: &Expr) -> Option<ReadFrom> {
        match value {
            Expr::ParenExpr(paren) => self.read_from(&paren.expr()?),
            Expr::NameRef(name) => {
                let local = self.facts.reads.get(&node_key(name.syntax()))?;
                self.endpoints.get(local).cloned()
            }
            Expr::FieldExpr(field) => self.record_of(field),
            // A `match` that gives one record's endpoint whichever arm
            // runs, the arms that stop the action aside.
            Expr::MatchExpr(node) => {
                let mut found: Option<ReadFrom> = None;
                for arm in node.match_arm_list()?.match_arms() {
                    let from = match arm.expr() {
                        Some(Expr::RejectExpr(_) | Expr::PropagateExpr(_)) => continue,
                        Some(value) => self.read_from(&value)?,
                        // A block gives no value: it stops the action.
                        None => continue,
                    };
                    let agrees = found.as_ref().is_none_or(|first| {
                        first.local == from.local && first.fields == from.fields
                    });
                    // An arm's own name means nothing outside the arm.
                    if !agrees || !self.settled(&from) {
                        return None;
                    }
                    found = Some(from);
                }
                found
            }
            _ => None,
        }
    }

    /// The record `field` is read from: `lamp` of `lamp.endpoint`, or of
    /// `lamp.place.endpoint` where `place` is an `Object` it holds.
    fn record_of(&self, field: &ast::FieldExpr) -> Option<ReadFrom> {
        let mut record = bare(field.expr()?);
        loop {
            let (local, fields, ty) = self.names_value(&record)?;
            let host = self.object_of(&ty)?;
            match self.table.def(&host) {
                Some(Def::Fields {
                    base: FieldsBase::Entity,
                    ..
                }) => {
                    return Some(ReadFrom {
                        entity: host,
                        record,
                        local,
                        fields,
                    });
                }
                Some(Def::Fields {
                    base: FieldsBase::Object,
                    ..
                }) => match record {
                    Expr::FieldExpr(outer) => record = bare(outer.expr()?),
                    _ => return None,
                },
                _ => return None,
            }
        }
    }

    /// What names alone read, `lamp` or `visit.lamp`: the local they start
    /// at, the fields after it and the value's type. Everything is what the
    /// check already found, so nothing is reported again.
    fn names_value(&self, value: &Expr) -> Option<(usize, Vec<String>, Ty)> {
        match value {
            Expr::NameRef(name) => {
                let local = *self.facts.reads.get(&node_key(name.syntax()))?;
                let ty = self.facts.locals.get(local)?.ty.clone();
                Some((local, Vec::new(), ty))
            }
            Expr::FieldExpr(field) => {
                let (local, mut fields, receiver) = self.names_value(&bare(field.expr()?))?;
                let name = crate::tree::name_ref_text(&field.name_ref()?)?;
                let host = self.object_of(&receiver)?;
                let ty = self
                    .table
                    .fields(&host)?
                    .iter()
                    .find(|known| known.name == name)?
                    .declared
                    .clone();
                fields.push(name);
                Some((local, fields, ty))
            }
            _ => None,
        }
    }

    /// Whether the record stays the one its name holds from here on: the
    /// name is in scope, and is no `var mut`, which may be given another
    /// record before the command is sent.
    fn settled(&self, from: &ReadFrom) -> bool {
        self.scopes
            .iter()
            .flatten()
            .any(|local| local.id == from.local && local.kind != LocalKind::VarMut)
    }

    /// Notes that the local `name` brings in, given `value` (a variable) or
    /// what `some` holds of it (a `match` binding), is an endpoint read
    /// from a record, when it is one for good.
    pub(super) fn reads_endpoint(&mut self, name: &ast::Name, value: &Expr) {
        let Some(local) = self.facts.declared.get(&node_key(name.syntax())).copied() else {
            return;
        };
        let endpoint = self.facts.locals.get(local).is_some_and(|local| {
            local.kind != LocalKind::VarMut
                && self.object_of(&local.ty).as_deref() == Some(ENDPOINT)
        });
        if endpoint
            && let Some(from) = self.read_from(value)
            && self.settled(&from)
        {
            self.endpoints.insert(local, from);
        }
    }
}

/// `value` without the parentheses around it.
fn bare(mut value: Expr) -> Expr {
    while let Expr::ParenExpr(paren) = &value {
        match paren.expr() {
            Some(inner) => value = inner,
            None => break,
        }
    }
    value
}

/// The attributes a client may write of `cluster`, as calls.
fn writable_list(cluster: &Cluster) -> String {
    let writable: Vec<String> = cluster
        .attributes
        .iter()
        .filter(|attribute| attribute.writable)
        .map(|attribute| format!("`write_{}`", attribute.name))
        .collect();
    if writable.is_empty() {
        "nothing: it has no attribute a client writes".to_string()
    } else {
        crate::or_list(&writable)
    }
}
