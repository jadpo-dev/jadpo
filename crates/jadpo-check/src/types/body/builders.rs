//! Data builders and `assert emitted` in tests (area 13, "Data builders"
//! and "Events and query cost").
//!
//! `make.Todo { title: "Buy milk" }` creates one record through the
//! entity's real create, so the store's rules and policy apply as for any
//! create. It may set any field the store doesn't generate, a field only
//! the lifecycle changes included; every other field is filled with a
//! valid value: `none` where the field may be absent, a record made by the
//! referenced entity's own builder for a reference that can't, and
//! otherwise a value of the field's type keeping its rules, made as a
//! fake's generated default is, different each time for a field a unique
//! rule holds. A field no value can be made for (a file, a key, text that
//! must match a pattern, a field a rule across the entity's fields reads)
//! is given. Only tests, fixtures and seeds make
//! records, and a builder has no `fails` list: a failure inside one fails
//! the test, as a fixture's does.
//!
//! `assert emitted OrderPlaced { order_id: order.id }` holds when one of
//! the events of that type the test's committed steps kept has those
//! values; the fields it leaves out aren't compared.

use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::super::shape::FieldsBase;
use super::super::table::{Def, FieldDef};
use super::super::ty::Ty;
use super::{Body, Context, node_key, text};
use crate::resolve::Want;
use crate::tree;

/// The generated namespace a builder is written through.
pub(crate) const MAKE: &str = "make";

/// What checking one `make.Entity { ... }` decided, for its typed form.
#[derive(Clone, Debug)]
pub struct MakeFact {
    pub entity: String,
    /// Each field it leaves out, in the entity's order, with what fills
    /// it.
    pub filled: Vec<(String, Filled)>,
    /// Each reference given whose value may name a record that isn't
    /// there, with that entity's not-found failure.
    pub missing: Vec<(String, String)>,
    /// Whether a field given is a finished upload (area 16, "Uploading").
    pub attaches: bool,
}

/// What checking one `make.Matter.<Cluster>.State { ... }` decided: the
/// state's type, and what fills each attribute it leaves out (area 19,
/// "Matter types"; chunk MT4).
#[derive(Clone, Debug)]
pub struct StateMake {
    pub state: String,
    pub filled: Vec<(String, StateFill)>,
}

/// What checking one `make.Matter.Device { ... }` decided: the Matter
/// connection whose simulated fabric the device joins (area 11, "Matter in
/// development and tests"; chunk MT5).
#[derive(Clone, Debug)]
pub struct DeviceMake {
    pub connection: String,
    /// The cluster of each of `features:`, in order, by its Pascal name:
    /// a feature's value names its feature, and this its cluster.
    pub feature_clusters: Vec<String>,
}

/// The fields `make.Matter.Device` takes, in the order its call is given
/// them.
pub(crate) const DEVICE_FIELDS: [&str; 4] = ["device_types", "clusters", "features", "label"];

/// What fills an attribute `make.` leaves out of a cluster's state.
#[derive(Clone, Debug)]
pub enum StateFill {
    /// The specification's default, of the field's type.
    Default(Ty, jadpo_std_data::matter::Written),
    /// As a data builder fills a field: `none` or a value made.
    Filled(Filled),
}

/// The cluster whose state `state` is, `Matter.Thermostat.State`.
fn state_cluster(state: &str) -> Option<&'static jadpo_std_data::matter::Cluster> {
    let cluster = state.strip_prefix("Matter.")?.strip_suffix(".State")?;
    jadpo_std_data::matter::cluster(cluster)
}

/// What fills a field a builder leaves out.
#[derive(Clone, Debug)]
pub enum Filled {
    /// `none`, for a field that may be absent.
    Absent(Ty),
    /// A valid value of the field's type, `distinct` when a unique rule
    /// holds the field.
    Made { ty: Ty, distinct: bool },
    /// The `id` of a record of the referenced entity, made by its own
    /// builder with every field filled.
    Reference(Box<MakeFact>),
}

/// What a builder the test runner calls fills each field of `entity`
/// with when it is given `given` (area 13, "Data builders"; chunk W2b):
/// what `make.<entity> { ... }` giving those fields fills the rest with,
/// so the runner's builders and a test's are one generator. `None` when a
/// field, its own or a referenced record's, can't be filled.
pub fn builder_fills(
    lookup: &crate::lookups::Lookup<'_>,
    entity: &str,
    given: &[String],
) -> Option<Vec<(String, Filled)>> {
    let filling = Filling {
        table: lookup,
        writes: lookup,
    };
    filling
        .filled(entity, given, &mut vec![entity.to_string()])
        .ok()
}

/// Why a builder can't fill an entity's fields: the entities being made
/// when it gave up, the outermost first, and each field it can't fill
/// with why.
struct Unfillable {
    making: Vec<String>,
    fields: Vec<(String, &'static str)>,
}

/// What decides what a builder fills each field with: the type table and
/// what writes can break.
struct Filling<'a> {
    table: &'a dyn super::super::table::TypeView,
    writes: &'a dyn crate::lookups::WriteView,
}

impl Filling<'_> {
    /// What fills each field of `entity` not named in `given`, `making`
    /// being the entities whose records are being made around it.
    fn filled(
        &self,
        entity: &str,
        given: &[String],
        making: &mut Vec<String>,
    ) -> Result<Vec<(String, Filled)>, Unfillable> {
        let rules = self.writes.write_rules(entity).cloned().unwrap_or_default();
        let fields: Vec<FieldDef> = self
            .table
            .fields(entity)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        let mut out = Vec::new();
        let mut unfillable: Vec<(String, &'static str)> = Vec::new();
        for field in &fields {
            // A field the lifecycle owns starts at its `initial:` value.
            if field.name == "id"
                || field.generated
                || given.contains(&field.name)
                || rules.owned.contains(&field.name)
            {
                continue;
            }
            let ty = self
                .table
                .field_type(entity, std::slice::from_ref(&field.name));
            if self.table.is_nullable(&field.declared) {
                out.push((field.name.clone(), Filled::Absent(ty)));
                continue;
            }
            if let Some(target) = rules.reference(&field.name) {
                let target = target.to_string();
                if making.contains(&target) {
                    unfillable.push((
                        field.name.clone(),
                        "a reference back to a record being made",
                    ));
                    continue;
                }
                making.push(target.clone());
                let nested = self.filled(&target, &[], making)?;
                making.pop();
                out.push((
                    field.name.clone(),
                    Filled::Reference(Box::new(MakeFact {
                        entity: target,
                        filled: nested,
                        missing: Vec::new(),
                        attaches: false,
                    })),
                ));
                continue;
            }
            if let Some(why) = self.unmakeable(&field.declared, &ty) {
                unfillable.push((field.name.clone(), why));
                continue;
            }
            // A value made for it may break a rule across the entity's
            // fields (area 5, "Rules across an entity's fields"; chunk Q14).
            if rules
                .rules
                .iter()
                .any(|rule| rule.reads.contains(&field.name))
            {
                unfillable.push((
                    field.name.clone(),
                    "read by a rule across the entity's fields, which a value made for it may break",
                ));
                continue;
            }
            let distinct = rules
                .unique
                .iter()
                .any(|unique| unique.fields.contains(&field.name));
            out.push((field.name.clone(), Filled::Made { ty, distinct }));
        }
        if unfillable.is_empty() {
            Ok(out)
        } else {
            Err(Unfillable {
                making: making.clone(),
                fields: unfillable,
            })
        }
    }

    /// Why no value of a field declared `declared`, typed `ty`, can be
    /// made: a file, a key, or text that must match a pattern.
    fn unmakeable(&self, declared: &Ty, ty: &Ty) -> Option<&'static str> {
        let opaque = |wanted: &str| matches!(declared.strip_nullable(), Ty::Opaque(name, _) if name == wanted);
        if opaque(jadpo_std::files::FILE) || opaque(jadpo_std::files::FILE_UPLOAD) {
            return Some("a file, which only a store makes");
        }
        if self
            .table
            .base_prim(declared)
            .is_some_and(|prim| prim.is_key())
        {
            return Some("a key, which only `crypto.new_key` makes");
        }
        if self
            .table
            .rule_chain(ty)
            .iter()
            .any(|(_, rules)| rules.pattern.is_some())
        {
            return Some("text that must match a pattern");
        }
        None
    }
}

impl Body<'_> {
    /// `make.<entity> { ... }`: the record it makes.
    pub(super) fn make(&mut self, record: &ast::RecordExpr, entity: &ast::NameRef) -> Ty {
        let name = text(entity);
        let written = format!("{MAKE}.{name}");
        let head_span = record
            .expr()
            .map_or_else(|| self.span(record), |head| self.span(&head));
        if self.context != Context::Test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("`{written}` is used outside a test, fixture or seed"),
                )
                .at(head_span, "not in a test")
                .reason(format!(
                    "`{written}` is a data builder: it makes a record with valid values for a test to start from, so only tests, fixtures and seeds use it; application code creates records with `{name}.create` in an action."
                ))
                .next(format!(
                    "Create the record with `{name}.create {{ set: {{ ... }} }}` in an action, or move this into a test, fixture or seed"
                )),
            );
            self.walk(|walk| walk.member_values(record.member_list()));
            return Ty::Error;
        }
        if !self.resolved_by(|names, out| names.type_name(entity, Want::Type, out)) {
            self.walk(|walk| walk.member_values(record.member_list()));
            return Ty::Error;
        }
        if !matches!(
            self.table.def(&name),
            Some(Def::Fields {
                base: FieldsBase::Entity,
                ..
            })
        ) {
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_WRITE_NOT_ENTITY,
                    format!("`{name}` isn't an entity, so `{MAKE}` can't make one"),
                )
                .at(self.span(entity), "not an entity")
                .reason(format!(
                    "A data builder makes one stored record through its entity's create, so `{MAKE}` names an entity; `{name}` is a value, built with `{name} {{ ... }}`."
                ))
                .next(format!(
                    "Make an entity's record with `{MAKE}.<Entity> {{ ... }}`, or build the value with `{name} {{ ... }}`"
                )),
            );
            self.walk(|walk| walk.member_values(record.member_list()));
            return Ty::Error;
        }
        let rules = self.writes.write_rules(&name).cloned().unwrap_or_default();
        let fields: Vec<FieldDef> = self
            .table
            .fields(&name)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        // The fields it may set: any the store doesn't generate.
        let settable: Vec<FieldDef> = fields
            .iter()
            .filter(|field| field.name != "id" && !field.generated)
            .cloned()
            .map(super::writes::attachable)
            .collect();
        let given = tree::members(record.member_list());
        let mut skip: Vec<String> = Vec::new();
        for (field_name, member) in &given {
            let Some(field) = tree::name_text(field_name) else {
                continue;
            };
            if fields
                .iter()
                .any(|f| f.name == field && (f.name == "id" || f.generated))
            {
                let span = self.span(field_name);
                self.set_generated(&name, &field, span, &written, &format!("`{written}`"));
                skip.push(field);
                continue;
            }
            // A key held as data is kept sealed (area 19; chunk P9).
            if let (Some(target), Some(value)) =
                (fields.iter().find(|f| f.name == field), member.value())
                && self
                    .table
                    .base_prim(&target.declared)
                    .is_some_and(|prim| prim.is_key())
            {
                self.facts.key_sinks.insert(node_key(value.syntax()));
            }
        }
        let skipped: Vec<&str> = skip.iter().map(String::as_str).collect();
        self.fields_given(
            record.member_list(),
            &name,
            &[],
            &settable,
            super::expr::Required::None,
            head_span.clone(),
            &skipped,
        );
        let mut missing = Vec::new();
        let mut attaches = false;
        let mut named: Vec<String> = Vec::new();
        for (field_name, member) in &given {
            let Some(field) = tree::name_text(field_name) else {
                continue;
            };
            named.push(field.clone());
            let Some(value) = member.value() else {
                continue;
            };
            attaches |= self.attaches(&value);
            if let Some(target) = rules.reference(&field)
                && !self.holds(&value, target)
                && !missing.iter().any(|(given, _)| *given == field)
            {
                let failure = self.not_found_of(target, head_span.clone(), &written);
                missing.push((field, failure));
            }
        }
        let Some(filled) = self.filled(&name, &named, &written, &head_span) else {
            return Ty::Named(name);
        };
        self.facts.makes.insert(
            node_key(record.syntax()),
            MakeFact {
                entity: name.clone(),
                filled,
                missing,
                attaches,
            },
        );
        Ty::Named(name)
    }

    /// `make.Matter.<Cluster>.State { ... }`: a cluster's state for a
    /// test, each attribute left out at the specification's default, as a
    /// data builder fills a record's (area 19, "Matter types").
    pub(super) fn make_state(&mut self, record: &ast::RecordExpr, path: &[ast::NameRef]) -> Ty {
        let names: Vec<String> = path.iter().map(text).collect();
        let written = format!("{MAKE}.{}", names.join("."));
        let head_span = record
            .expr()
            .map_or_else(|| self.span(record), |head| self.span(&head));
        let reached = match self.package_path(&names) {
            Some(Some((reached, taken))) if taken == names.len() => Some(reached),
            _ => None,
        };
        let state = reached
            .filter(|state| state_cluster(state).is_some())
            .filter(|state| {
                matches!(
                    self.table.def(state),
                    Some(Def::Fields {
                        base: FieldsBase::Object,
                        ..
                    })
                )
            });
        let Some(state) = state else {
            let shown = names.join(".");
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_WRITE_NOT_ENTITY,
                    format!("`{shown}` isn't an entity or a Matter cluster's state, so `{MAKE}` can't make one"),
                )
                .at(head_span, "not an entity")
                .reason(format!(
                    "`{MAKE}.` makes an entity's record, or a Matter cluster's `State` with each attribute it isn't given at the specification's default; `{shown}` is neither."
                ))
                .next(format!(
                    "Make a record with `{MAKE}.<Entity> {{ ... }}` or a cluster's state with `{MAKE}.Matter.<Cluster>.State {{ ... }}`"
                )),
            );
            self.walk(|walk| walk.member_values(record.member_list()));
            return Ty::Error;
        };
        if self.context != Context::Test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("`{written}` is used outside a test, fixture or seed"),
                )
                .at(head_span, "not in a test")
                .reason(format!(
                    "`{written}` gives a state with valid values for a test to start from, so only tests, fixtures and seeds use it; application code has its devices' states from the devices."
                ))
                .next(format!(
                    "Build the value with `{state} {{ ... }}`, or move this into a test, fixture or seed"
                )),
            );
            self.walk(|walk| walk.member_values(record.member_list()));
            return Ty::Error;
        }
        let fields: Vec<FieldDef> = self
            .table
            .fields(&state)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        self.fields_given(
            record.member_list(),
            &state,
            &[],
            &fields,
            super::expr::Required::None,
            head_span.clone(),
            &[],
        );
        let named: Vec<String> = tree::members(record.member_list())
            .iter()
            .filter_map(|(name, _)| tree::name_text(name))
            .collect();
        let Some(filled) = self.filled(&state, &named, &written, &head_span) else {
            return Ty::Named(state);
        };
        let cluster = state_cluster(&state).expect("checked above");
        let filled = filled
            .into_iter()
            .map(|(field, fill)| {
                let default = cluster
                    .attribute(&field)
                    .and_then(|attribute| cluster.default_of(attribute));
                let fill = match default {
                    Some(default) => StateFill::Default(
                        self.table.field_type(&state, std::slice::from_ref(&field)),
                        default,
                    ),
                    None => StateFill::Filled(fill),
                };
                (field, fill)
            })
            .collect();
        self.facts.state_makes.insert(
            node_key(record.syntax()),
            StateMake {
                state: state.clone(),
                filled,
            },
        );
        Ty::Named(self.table.canonical(&state))
    }

    /// `make.Matter.Device { device_types: [...], clusters: [...],
    /// features: [...], label: ... }`: a device paired on a test's
    /// simulated fabric, with an endpoint for each device type holding the
    /// clusters and features it requires, and on the first the clusters
    /// and features given besides (area 11, "Matter in development and
    /// tests").
    pub(super) fn make_device(&mut self, record: &ast::RecordExpr) -> Ty {
        let written = format!("{MAKE}.{}", jadpo_std::matter::DEVICE);
        let head_span = record
            .expr()
            .map_or_else(|| self.span(record), |head| self.span(&head));
        let walked = |body: &mut Self| {
            body.walk(|walk| walk.member_values(record.member_list()));
            Ty::Error
        };
        if self.context != Context::Test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("`{written}` is used outside a test, fixture or seed"),
                )
                .at(head_span, "not in a test")
                .reason(format!(
                    "`{written}` pairs a simulated device on a test's fabric, so only tests, fixtures and seeds use it; a running app's devices pair from their codes."
                ))
                .next("Pair a device with `home.devices.pair(code)`, or move this into a test, fixture or seed"),
            );
            return walked(self);
        }
        let connection = crate::matter::matter_connections(self.db, self.project)
            .list
            .first()
            .map(|connection| connection.name.clone());
        let Some(connection) = connection else {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_CALLEE,
                    format!("`{written}` makes a device on the app's Matter connection, and it has none"),
                )
                .at(head_span, "no Matter connection")
                .reason("A test's devices join the simulated fabric of the app's Matter connection, the one with `driver: Driver.matter`.")
                .next("Add a connection with `driver: Driver.matter` to `application`"),
            );
            return walked(self);
        };
        let named = |name: &str| Ty::Named(name.to_string());
        let mut given: Vec<String> = Vec::new();
        let mut feature_clusters: Vec<String> = Vec::new();
        for (key, member) in tree::members(record.member_list()) {
            let Some(field) = tree::name_text(&key) else {
                continue;
            };
            let Some(value) = member.value() else {
                continue;
            };
            let expected = match field.as_str() {
                "device_types" => Some(Ty::List(Box::new(named("Matter.DeviceType")))),
                "clusters" => Some(Ty::List(Box::new(named("Matter.Cluster")))),
                "label" => Some(named(jadpo_std::matter::DEVICE_LABEL)),
                "features" => None,
                _ => {
                    let near = jadpo_diag::nearest(&field, DEVICE_FIELDS.iter().copied());
                    let mut problem = Diagnostic::new(
                        &rule::TYPE_UNKNOWN_FIELD,
                        format!("`{written}` has no field `{field}`"),
                    )
                    .at(self.span(&key), "not one of its fields")
                    .reason("`make.Matter.Device` is given its `device_types:`, and may be given `clusters:` and `features:` it has besides those its device types require, and a `label:`.");
                    problem = match near {
                        Some(near) => problem
                            .next(format!("Use `{near}` instead of `{field}`"))
                            .edit(self.span(&key), near),
                        None => problem.next(format!("Remove `{field}:`")),
                    };
                    self.out.push(problem);
                    self.walk(|walk| walk.expr(&value));
                    continue;
                }
            };
            given.push(field.clone());
            match expected {
                Some(ty) => self.check(&value, &ty),
                None => feature_clusters = self.device_features(&value),
            }
        }
        if !given.iter().any(|field| field == "device_types") {
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_MISSING_FIELD,
                    format!("`{written}` is missing `device_types:`"),
                )
                .at(head_span, "no device types")
                .reason("A simulated device is made from its device types, an endpoint for each, as `make.Matter.Device { device_types: [Matter.DeviceType.on_off_plug_in_unit] }`.")
                .next("Give it `device_types: [...]`"),
            );
        }
        self.facts
            .device_makes
            .insert(
                node_key(record.syntax()),
                DeviceMake {
                    connection,
                    feature_clusters,
                },
            );
        Ty::Named(self.table.canonical(jadpo_std::matter::DEVICE))
    }

    /// `features: [Matter.Thermostat.Feature.heating, ...]`: each a
    /// feature of a cluster Jadpo knows; the cluster of each, in order.
    fn device_features(&mut self, value: &Expr) -> Vec<String> {
        let mut clusters = Vec::new();
        let Expr::ListExpr(list) = value else {
            let span = self.span(value);
            self.infer(value);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_MISMATCH,
                    "`features:` isn't a list of clusters' features".to_string(),
                )
                .at(span, "not a list")
                .reason("`features:` lists the optional features a simulated device has, each a cluster's, written out as `[Matter.Thermostat.Feature.heating, Matter.PowerSource.Feature.battery]`.")
                .next("Write `features: [Matter.<Cluster>.Feature.<feature>]`"),
            );
            return clusters;
        };
        for item in list.exprs() {
            let ty = self.infer(&item);
            if ty.has_error() {
                continue;
            }
            let cluster = match &ty {
                Ty::Named(name) => {
                    let name = self.table.canonical(name);
                    name.strip_prefix("Matter.")
                        .and_then(|rest| rest.strip_suffix(".Feature"))
                        .and_then(jadpo_std_data::matter::cluster)
                }
                _ => None,
            };
            match cluster {
                Some(cluster) => clusters.push(cluster.name.to_string()),
                None => self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_MISMATCH,
                        format!("`features:` lists a `{ty}`, which isn't a cluster's feature"),
                    )
                    .at(self.span(&item), "not a feature")
                    .reason("Each of `features:` is the feature of a cluster Jadpo knows, as `Matter.Thermostat.Feature.heating`.")
                    .next("Name a feature as `Matter.<Cluster>.Feature.<feature>`"),
                ),
            }
        }
        clusters
    }

    /// What fills each field of `entity` a builder doesn't name in `given`;
    /// `None` when one can't be filled, which is reported.
    fn filled(
        &mut self,
        entity: &str,
        given: &[String],
        written: &str,
        span: &Span,
    ) -> Option<Vec<(String, Filled)>> {
        let filling = Filling {
            table: self.table,
            writes: self.writes,
        };
        let Unfillable {
            making,
            fields: unfillable,
        } = match filling.filled(entity, given, &mut vec![entity.to_string()]) {
            Ok(filled) => return Some(filled),
            Err(unfillable) => unfillable,
        };
        // The entity it gave up on, and the chain of records around it.
        let entity = making.last().map_or(entity, String::as_str);
        let listed: Vec<String> = unfillable
            .iter()
            .map(|(name, _)| format!("`{name}`"))
            .collect();
        let reasons: Vec<String> = unfillable
            .iter()
            .map(|(name, why)| format!("`{entity}.{name}` is {why}"))
            .collect();
        let outer = making.first().map_or(entity, String::as_str);
        let (message, next) = if outer == entity {
            (
                format!("`{written}` can't fill {}", crate::and_list(&listed)),
                format!("Give {} in `{written}`'s block", crate::and_list(&listed)),
            )
        } else {
            let via = making.get(1).map_or(entity, String::as_str);
            (
                format!(
                    "`{written}` can't make the `{entity}` it needs: it can't fill {}",
                    crate::and_list(&listed)
                ),
                format!(
                    "Make the `{via}` with `{MAKE}.{via} {{ ... }}`, giving what it can't fill, and give its `id` in `{written}`'s block"
                ),
            )
        };
        self.out.push(
            Diagnostic::new(&rule::TYPE_MISSING_FIELD, message)
                .at(span.clone(), "fields it can't fill")
                .reason(format!(
                    "A data builder fills each field it isn't given with a valid value, but no value can be made for every field: {}.",
                    reasons.join("; ")
                ))
                .next(next),
        );
        None
    }

    /// `assert emitted Event { ... }` (area 13): the fields given checked
    /// against the event's, any of them left out.
    pub(super) fn assert_emitted(&mut self, value: &Expr) {
        let Expr::RecordExpr(record) = value else {
            self.infer(value);
            self.emitted_form(self.span(value));
            return;
        };
        let head = match record.expr() {
            Some(Expr::NameRef(head)) => head,
            _ => {
                self.walk(|walk| walk.member_values(record.member_list()));
                self.emitted_form(self.span(record));
                return;
            }
        };
        if !self.resolved_by(|names, out| names.type_name(&head, Want::Type, out)) {
            self.walk(|walk| walk.member_values(record.member_list()));
            return;
        }
        let name = text(&head);
        let fields = match self.table.def(&name) {
            Some(Def::Fields {
                base: FieldsBase::Event,
                fields,
                ..
            }) => fields.clone(),
            _ => {
                self.walk(|walk| walk.member_values(record.member_list()));
                self.out.push(
                    Diagnostic::new(
                        &rule::EVENT_EMIT_INVALID,
                        format!("`assert emitted` is given `{name}`, which isn't an event"),
                    )
                    .at(self.span(&head), "not an event")
                    .reason("`assert emitted` checks that an event was emitted: it names a type with the `Event` base, declared in a domain's `events/` folder, with the fields to compare.")
                    .next("Name an event, `assert emitted <Event> { field: value }`"),
                );
                return;
            }
        };
        let head_span = self.span(&head);
        self.fields_given(
            record.member_list(),
            &name,
            &[],
            &fields,
            super::expr::Required::None,
            head_span,
            &[],
        );
        self.facts
            .types
            .insert(node_key(record.syntax()), Ty::Named(name.clone()));
        self.facts.emitted.insert(node_key(record.syntax()), name);
    }

    /// `assert emitted` written without an event's name and block.
    fn emitted_form(&mut self, span: Span) {
        self.out.push(
            Diagnostic::new(
                &rule::EVENT_EMIT_INVALID,
                "`assert emitted` is given something other than an event",
            )
            .at(span, "not an event")
            .reason("`assert emitted` names the event's type and the fields to compare, as an event is written: `assert emitted <Event> { field: value }`.")
            .next("Write `assert emitted <Event> { field: value }`"),
        );
    }
}
