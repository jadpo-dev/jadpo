//! Policy compiled into the plan's statements (area 9, "When policy says
//! no"; area 6: policy is part of each query's `WHERE`): every read,
//! update and delete reaches only the records its grants let the caller
//! in to, and a create writes its row only when the new record's grants
//! hold, in the same statement, so a membership removed a moment earlier
//! can't slip through. The runtime binds who is calling
//! ([`jadpo_std::policy::CallerPart`]).
//!
//! The grants are the entity's own, or for a write an action listed under
//! root `policy { actions: }` makes in its own body, that line's. Tenancy
//! limits every grant to the tenants where the caller has a membership: a
//! tenant's own record being created belongs to nobody yet, a new
//! membership in the tenant the same action created makes its member the
//! first, and a record moved to another tenant needs the caller's
//! membership there too.
//!
//! `Access.system` (chunk 6.1a) lets in the system, the caller of a
//! schedule's run and a subscriber's delivery (area 12), and nothing else
//! does: a user's field, a role and `Access.authenticated` test a caller
//! the system never is. It holds no membership, so on a tenant's records a
//! grant naming it adds the tenant it is limited to, the one a
//! subscriber's event came from, or every tenant for a schedule's run.
//!
//! A grant holding only while the record says so (`when:`) is its
//! condition beside the grant; another record's grant is an `EXISTS` of
//! that record with its own grants inside, through a reference or a link
//! entity's records, and no second test of the tenant (chunk F6). A new
//! link record needs the caller's `update` on the record it links.

use jadpo_check::data::EntityModel;
use jadpo_check::policy::{Effect, Grant, Hop, LineGate};
use jadpo_check::types::Ty;
use jadpo_sql::policy::{Membership, Who, any_of, qualified};
use jadpo_std::http::PrincipalKind;
use jadpo_std::policy::{CallerPart, Callers, Gate};
use jadpo_std::read::Source;

use crate::queries::{Planner, Statement, field};

/// A statement that can bind who is calling, as well as a condition's
/// values.
pub(crate) trait CallerBind: jadpo_sql::Bind {
    /// `$n` for part `part` of the caller.
    fn caller(&mut self, part: CallerPart) -> String;
}

impl CallerBind for Statement {
    fn caller(&mut self, part: CallerPart) -> String {
        self.param(Source::Caller(part), part.ty())
    }
}

/// Where the record a grant is tested on is.
pub(crate) enum Row<'r> {
    /// The row of the table the statement reaches.
    Table,
    /// A record being created: each field's value as SQL, by field name,
    /// whether it is a membership that founds its tenant, given the `id`
    /// of the tenant record the same action created, and whether it joins
    /// its tenant, given the tenant and role of an invitation the same
    /// action redeemed (area 9; chunk F3).
    New {
        values: &'r [(String, String)],
        founds: bool,
        joins: bool,
        /// Each column's value as SQL, by column name: what a grant's
        /// `when:` is tested on (chunk F6).
        columns: &'r [(String, String)],
    },
}

/// The part of the caller a grant compares a field with.
pub(crate) fn caller_part(kind: PrincipalKind) -> CallerPart {
    match kind {
        PrincipalKind::User => CallerPart::User,
        PrincipalKind::Service => CallerPart::Service,
    }
}

impl Planner<'_> {
    /// The grants deciding `effect` on `entity`'s records for the
    /// statement being planned: the entity's own, or for a write in the
    /// body of an action listed under `actions:`, that line's.
    pub(crate) fn grants(&self, entity: &EntityModel, effect: Effect) -> Vec<Grant> {
        if matches!(effect, Effect::Create | Effect::Update | Effect::Delete)
            && let Some(line) = self
                .action
                .as_deref()
                .and_then(|action| self.access.root.action(action))
        {
            return line.on(entity, &self.access.memberships);
        }
        self.access
            .entity(&entity.name)
            .map(|policy| policy.grants(effect).to_vec())
            .unwrap_or_default()
    }

    /// The record's field `name` as SQL: its column, qualified, or the new
    /// record's value.
    fn value_of(&self, entity: &EntityModel, name: &str, row: &Row<'_>) -> Option<String> {
        match row {
            Row::Table => Some(qualified(&entity.table, &field(entity, name)?.column)),
            Row::New { values, .. } => values
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value.clone()),
        }
    }

    /// The caller's current membership in `membership`, as an `EXISTS`
    /// under `alias`.
    fn held(
        &self,
        bind: &mut dyn CallerBind,
        membership: &jadpo_check::policy::Membership,
        alias: &str,
        scope: Option<String>,
        roles: Option<Vec<String>>,
    ) -> Option<Membership> {
        let model = self.model.entity(&membership.entity)?;
        let visible = match model.lifecycle.as_ref().and_then(|l| l.visible.as_ref()) {
            Some(visible) => Some(jadpo_sql::condition(bind, model, visible, false)?),
            None => None,
        };
        let scope = match (&membership.scope, scope) {
            (Some(column), Some(value)) => Some((field(model, column)?.column.clone(), value)),
            _ => None,
        };
        // Each role as its column holds it, bound as the storage codec
        // makes it, or written where the statement takes no parameters
        // (chunk 5.5w3b).
        let role_field = field(model, &membership.role)?;
        let Ty::Named(ty) = role_field.ty.strip_nullable() else {
            return None;
        };
        let column = role_field.column();
        let stored = |bind: &mut dyn CallerBind, variant: &str| {
            let value = jadpo_sql::Value::Variant {
                ty: ty.clone(),
                variant: variant.to_string(),
            };
            jadpo_sql::value(bind, &value, &column)
        };
        // A membership whose roles need a way in counts each only when the
        // caller's sign-in meets it (chunk A10), in a grant and, for any
        // role, in its tenant, so a role that doesn't count is no
        // membership for the request at all.
        let counts = if membership.restricted() {
            let wanted: Vec<String> = match &roles {
                Some(roles) => roles.clone(),
                None => membership
                    .requires
                    .iter()
                    .flatten()
                    .map(|(role, _)| role.clone())
                    .collect(),
            };
            let mut counted = Vec::with_capacity(wanted.len());
            for role in &wanted {
                let value = stored(bind, role)?;
                let needs = membership
                    .requirement(role)
                    .map(|requirement| self.requirement(bind, requirement));
                counted.push((value, needs));
            }
            Some(Box::new(jadpo_sql::policy::Counts {
                column: role_field.column.clone(),
                roles: counted,
            }))
        } else {
            None
        };
        let roles = match roles {
            Some(roles) if counts.is_none() => {
                let mut bound = Vec::with_capacity(roles.len());
                for variant in roles {
                    bound.push(stored(bind, &variant)?);
                }
                Some((role_field.column.clone(), bound))
            }
            _ => None,
        };
        Some(Membership {
            table: model.table.clone(),
            alias: alias.to_string(),
            member: field(model, &membership.member)?.column.clone(),
            caller: bind.caller(CallerPart::User),
            scope,
            roles,
            visible,
            counts,
        })
    }

    /// Whether the caller's sign-in meets `requirement` (chunk A10): its
    /// way in one of those listed, by name, and a second factor when it
    /// asks for one.
    fn requirement(
        &self,
        bind: &mut dyn CallerBind,
        requirement: &jadpo_check::policy::requires::Requirement,
    ) -> String {
        let ways: Option<(String, Vec<String>)> = requirement.sign_in.as_ref().map(|ways| {
            let caller = bind.caller(CallerPart::SignInMethod);
            let listed = ways
                .iter()
                .filter_map(|way| bind.stored(jadpo_std::SqlValue::Text(way.clone())))
                .collect();
            (caller, listed)
        });
        let multi_factor = requirement
            .multi_factor
            .then(|| bind.caller(CallerPart::MultiFactor));
        jadpo_sql::policy::requirement(
            ways.as_ref()
                .map(|(caller, listed)| (caller.as_str(), listed.as_slice())),
            multi_factor.as_deref(),
        )
    }

    /// The condition `grants` add for a statement doing `effect` whose
    /// record is `row`: any of them, the tenancy, and the scope a narrowed
    /// token needs for `effect` ([`Planner::scoped`]).
    pub(crate) fn granted(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        effect: Effect,
        grants: &[Grant],
        row: &Row<'_>,
    ) -> Option<String> {
        let condition = self.any_grant(bind, entity, grants, row)?;
        // The system another record's grant lets in is limited to its
        // tenant as one the record's own grants name is (chunk F6).
        let system = self.access.reaching(grants).contains(&Grant::System);
        let condition = self.in_tenant(bind, entity, condition, row, system)?;
        Some(match self.scoped(bind, entity, effect) {
            None => condition,
            Some(scope) if condition == jadpo_sql::policy::ANYONE => scope,
            Some(scope) => jadpo_sql::policy::all_of(&[condition, scope]),
        })
    }

    /// What a narrowed token needs to do `effect` to `entity`'s records
    /// (area 9, "Scopes"; chunk N2), whatever grants decide it: the scope
    /// its `scopes:` names for `effect`, else nothing lets one in. `None`
    /// when no way in narrows, so the statement is as it always was. A
    /// caller that isn't narrowed binds `NULL` and passes; scopes only
    /// ever take away.
    fn scoped(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        effect: Effect,
    ) -> Option<String> {
        if !self.access.narrows {
            return None;
        }
        let held = bind.caller(CallerPart::Scopes);
        let token = self
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.scope(effect))
            .and_then(|token| bind.stored(jadpo_std::SqlValue::Text(token.to_string())));
        Some(jadpo_sql::policy::scope_held(&held, token.as_deref()))
    }

    /// The scope-tokens of `entity`'s `effects`, any one of which lets a
    /// narrowed token through a gate (chunk N2).
    fn scopes_of(&self, entity: &EntityModel, effects: &[Effect]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for effect in effects {
            if let Some(token) = self
                .access
                .entity(&entity.name)
                .and_then(|policy| policy.scope(*effect))
                && !out.iter().any(|held| held == token)
            {
                out.push(token.to_string());
            }
        }
        out
    }

    /// Whether the caller passes any of `grants` on `row`, without the
    /// tenancy: what a field's own `policy:` adds beside its record's.
    pub(crate) fn any_grant(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        grants: &[Grant],
        row: &Row<'_>,
    ) -> Option<String> {
        let mut whos: Vec<Who> = Vec::new();
        // A membership's roles, gathered by the membership and the
        // reference they apply through, so each is one `EXISTS`.
        let mut roles: Vec<(String, Option<String>, Vec<String>)> = Vec::new();
        // Anyone at all: nothing else in the list adds a thing.
        let public = grants.contains(&Grant::Public);
        if public {
            whos.push(Who::Anyone);
        }
        for grant in grants.iter().filter(|_| !public) {
            match grant {
                Grant::Caller { field: name, kind } => {
                    let value = self.value_of(entity, name, row)?;
                    let caller = bind.caller(caller_part(*kind));
                    whos.push(Who::Equals { value, caller });
                }
                Grant::Role {
                    membership,
                    role,
                    via,
                } => match roles
                    .iter_mut()
                    .find(|(m, v, _)| m == membership && v == via)
                {
                    Some((_, _, listed)) => listed.push(role.clone()),
                    None => roles.push((membership.clone(), via.clone(), vec![role.clone()])),
                },
                Grant::Signed => whos.push(Who::Condition(bind.caller(CallerPart::Signed))),
                Grant::Public => whos.push(Who::Anyone),
                // Schedules and subscribers (area 12), which no request is.
                Grant::System => whos.push(Who::Condition(bind.caller(CallerPart::System))),
                Grant::When {
                    grant, condition, ..
                } => {
                    let who = self.any_grant(bind, entity, std::slice::from_ref(&**grant), row)?;
                    whos.push(Who::Condition(
                        self.when(bind, entity, condition, &who, row)?,
                    ));
                }
                Grant::Through {
                    entity: far,
                    effect,
                    hop,
                } => whos.push(Who::Condition(
                    self.through(bind, entity, far, *effect, hop, row)?,
                )),
            }
        }
        for (at, (membership, via, listed)) in roles.into_iter().enumerate() {
            let held = self.access.membership(&membership)?;
            let scope = match &via {
                Some(via) => Some(self.value_of(entity, via, row)?),
                None => None,
            };
            let alias = format!("jadpo_m{at}");
            whos.push(Who::Member(self.held(
                bind,
                held,
                &alias,
                scope,
                Some(listed),
            )?));
        }
        Some(any_of(&whos))
    }

    /// `who`, only while the record's own fields meet `condition` (chunk
    /// F6): of the row a statement reaches, or a new record's values.
    fn when(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        condition: &jadpo_sql::Condition,
        who: &str,
        row: &Row<'_>,
    ) -> Option<String> {
        if who == "FALSE" {
            return Some(who.to_string());
        }
        let test = jadpo_sql::condition(bind, entity, condition, false)?;
        match row {
            Row::Table => Some(jadpo_sql::policy::when(&test, who)),
            Row::New { columns, .. } => {
                // The new record's columns the condition tests, each one
                // its value: a column it leaves out would be read from
                // whatever table is around the statement instead.
                let mut tested = std::collections::BTreeSet::new();
                condition.fields(&mut tested);
                let mut row: Vec<(String, String)> = Vec::new();
                for name in tested {
                    let at = field(entity, &name)?;
                    let mut names: Vec<String> =
                        at.columns().into_iter().map(|(column, _)| column).collect();
                    if names.is_empty() {
                        names.push(at.column.clone());
                    }
                    for column in names {
                        let (_, value) = columns.iter().find(|(c, _)| *c == column)?;
                        row.push((column, value.clone()));
                    }
                }
                let test = jadpo_sql::policy::of_new(&row, &test);
                Some(jadpo_sql::policy::when(&test, who))
            }
        }
    }

    /// Whoever may do `effect` to the record of `far` that `hop` reaches
    /// from `entity`'s record `row` (chunk F6): an `EXISTS` of it, its
    /// `visible:` and grants inside, and a link entity's records around
    /// it. The far record's tenant is the record's, which every reference
    /// inside the tenant keeps, so it isn't tested again.
    fn through(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        far: &str,
        effect: Effect,
        hop: &Hop,
        row: &Row<'_>,
    ) -> Option<String> {
        let far_model = self.model.entity(far)?;
        let far_grants = self
            .access
            .entity(far)
            .map(|policy| policy.grants(effect).to_vec())
            .unwrap_or_default();
        let mut tests = self.access(bind, far_model, crate::queries::Reach::Read)?;
        tests.push(self.any_grant(bind, far_model, &far_grants, &Row::Table)?);
        let id = &field(far_model, "id")?.column;
        match hop {
            Hop::Reference(via) => {
                let value = self.value_of(entity, via, row)?;
                Some(jadpo_sql::policy::record_where(
                    &far_model.table,
                    id,
                    &value,
                    &tests,
                ))
            }
            Hop::Link {
                entity: link,
                this,
                far: far_ref,
            } => {
                let link_model = self.model.entity(link)?;
                let theirs = jadpo_sql::policy::qualified(
                    &link_model.table,
                    &field(link_model, far_ref)?.column,
                );
                let record = jadpo_sql::policy::record_where(&far_model.table, id, &theirs, &tests);
                let mut around = self.access(bind, link_model, crate::queries::Reach::Read)?;
                around.push(record);
                let value = self.value_of(entity, "id", row)?;
                Some(jadpo_sql::policy::record_where(
                    &link_model.table,
                    &field(link_model, this)?.column,
                    &value,
                    &around,
                ))
            }
        }
    }

    /// What creating a record of the link entity `entity` adds (chunk
    /// F6): for each record whose grants go through it, that the caller
    /// may `update` the one the new record links, `new` giving its fields'
    /// values. Nothing for any other entity.
    pub(crate) fn links_updated(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        new: &[(String, String)],
    ) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for (linked, reference) in self.access.links(&entity.name) {
            let model = self.model.entity(&linked)?;
            let grants = self
                .access
                .entity(&linked)
                .map(|policy| policy.grants(Effect::Update).to_vec())
                .unwrap_or_default();
            let mut tests = self.access(bind, model, crate::queries::Reach::Read)?;
            tests.push(self.any_grant(bind, model, &grants, &Row::Table)?);
            let value = new
                .iter()
                .find(|(name, _)| *name == reference)
                .map(|(_, value)| value.clone())?;
            out.push(jadpo_sql::policy::record_where(
                &model.table,
                &field(model, "id")?.column,
                &value,
                &tests,
            ));
        }
        Some(out)
    }

    /// `condition`, limited to the tenants where the caller has a
    /// membership when `entity`'s records belong to one; when the grants
    /// name `Access.system` (`system`), the system's tenant too, which
    /// it holds no membership in.
    fn in_tenant(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        mut condition: String,
        row: &Row<'_>,
        system: bool,
    ) -> Option<String> {
        let anyone = condition == jadpo_sql::policy::ANYONE;
        if let Some(tenancy) = self
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.tenancy.as_ref())
        {
            let creating_tenant = matches!(row, Row::New { .. }) && tenancy.via == "id";
            if !creating_tenant {
                let at = self.value_of(entity, &tenancy.via, row)?;
                let mut tenants: Vec<Who> = Vec::new();
                for (i, name) in self.access.root.tenant_memberships.iter().enumerate() {
                    let held = self.access.membership(name)?;
                    let alias = format!("jadpo_t{i}");
                    tenants.push(Who::Member(self.held(
                        bind,
                        held,
                        &alias,
                        Some(at.clone()),
                        None,
                    )?));
                }
                // A new membership, in the action that created its tenant,
                // makes its member the first while nobody belongs to the
                // tenant yet (founding it); anywhere else, only someone who
                // belongs to the tenant already may add one, so nobody
                // seats themselves in a tenant whose members have all left.
                if let Row::New { founds: true, .. } = row
                    && let Some(held) = self.access.membership(&entity.name)
                    && held.scope.as_deref() == Some(tenancy.via.as_str())
                {
                    let member = self.value_of(entity, &held.member, row)?;
                    let caller = bind.caller(CallerPart::User);
                    let mut founding = vec![jadpo_sql::policy::names_caller(&member, &caller)];
                    founding.extend(self.nobody_in(&at)?);
                    tenants.push(Who::Condition(jadpo_sql::policy::grouped(&founding)));
                }
                // A new membership whose tenant and role an invitation the
                // same action redeemed gave makes its member, the caller,
                // one of the tenant's: the redeemed invitation proves its
                // tenant (area 9, "Joining by an invitation"; chunk F3).
                if let Row::New { joins: true, .. } = row
                    && let Some(held) = self.access.membership(&entity.name)
                    && held.scope.as_deref() == Some(tenancy.via.as_str())
                {
                    let member = self.value_of(entity, &held.member, row)?;
                    let caller = bind.caller(CallerPart::User);
                    tenants.push(Who::Condition(jadpo_sql::policy::names_caller(
                        &member, &caller,
                    )));
                }
                if system {
                    let system = bind.caller(CallerPart::System);
                    let tenant = bind.caller(CallerPart::SystemTenant);
                    let mut within = jadpo_sql::policy::system_in_tenant(&system, &tenant, &at);
                    // The system founds no tenant's first membership: it
                    // adds one only where someone belongs already.
                    if let Row::New { .. } = row
                        && self.access.membership(&entity.name).is_some()
                    {
                        let held = self.somebody_in(&at)?;
                        within = jadpo_sql::policy::grouped(&[within, held]);
                    }
                    tenants.push(Who::Condition(within));
                }
                let tenants = any_of(&tenants);
                condition = if anyone {
                    tenants
                } else {
                    jadpo_sql::policy::all_of(&[condition, tenants])
                };
            }
        }
        Some(condition)
    }

    /// That no membership of any kind is held in the tenant `at` (SQL),
    /// hidden ones included, since a tenant that has had members isn't
    /// being founded: one `NOT EXISTS` per membership held in the tenant.
    fn nobody_in(&self, at: &str) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for (i, name) in self.access.root.tenant_memberships.iter().enumerate() {
            let held = self.access.membership(name)?;
            let model = self.model.entity(&held.entity)?;
            let scope = &field(model, held.scope.as_deref()?)?.column;
            out.push(jadpo_sql::policy::unheld(
                &model.table,
                &format!("jadpo_f{i}"),
                scope,
                at,
            ));
        }
        Some(out)
    }

    /// That some membership is held in the tenant `at` (SQL), hidden ones
    /// included: `EXISTS` per membership held in the tenant, any of them.
    fn somebody_in(&self, at: &str) -> Option<String> {
        let mut out = Vec::new();
        for (i, name) in self.access.root.tenant_memberships.iter().enumerate() {
            let held = self.access.membership(name)?;
            let model = self.model.entity(&held.entity)?;
            let scope = &field(model, held.scope.as_deref()?)?.column;
            out.push(Who::Condition(jadpo_sql::policy::held_in(
                &model.table,
                &format!("jadpo_s{i}"),
                scope,
                at,
            )));
        }
        Some(any_of(&out))
    }

    /// The condition a write moving a record of `entity` to another tenant
    /// adds (area 9, "Moving a record to another tenant"): in its new
    /// tenant, the caller passes the entity's own `create:` over the
    /// record as moved, as a create there would, and belongs to it; the
    /// listed line's grants are checked on the record as it was.
    /// `changed` gives each field the write sets, as SQL; the rest keep
    /// their columns. So nobody moves a membership of their own into a
    /// tenant to hold its role there, or a record into a tenant where
    /// they couldn't create it. `None` for an entity that belongs to no
    /// tenant, or is the tenant.
    pub(crate) fn moved_to(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        changed: &[(String, String)],
    ) -> Option<Option<String>> {
        let moves = self
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.tenancy.as_ref())
            .is_some_and(|tenancy| tenancy.via != "id");
        if !moves {
            return Some(None);
        }
        let values: Vec<(String, String)> = entity
            .fields
            .iter()
            .map(|at| {
                let value = match changed.iter().rev().find(|(name, _)| *name == at.name) {
                    Some((_, value)) => value.clone(),
                    None => qualified(&entity.table, &at.column),
                };
                (at.name.clone(), value)
            })
            .collect();
        // Each column as moved: a field the write changes has its value
        // when it is one column; one kept in several, changed, gives none,
        // so a `when:` testing it can't be planned rather than reading the
        // record as it was (chunk F6).
        let mut columns: Vec<(String, String)> = Vec::new();
        for at in &entity.fields {
            let mut names: Vec<String> = at.columns().into_iter().map(|(c, _)| c).collect();
            if names.is_empty() {
                names.push(at.column.clone());
            }
            match changed.iter().rev().find(|(name, _)| *name == at.name) {
                Some((_, value)) if names.len() == 1 => {
                    columns.push((names.remove(0), value.clone()));
                }
                Some(_) => {}
                None => {
                    for column in names {
                        let value = qualified(&entity.table, &column);
                        columns.push((column, value));
                    }
                }
            }
        }
        let grants = self
            .access
            .entity(&entity.name)
            .map(|policy| policy.grants(Effect::Create).to_vec())
            .unwrap_or_default();
        let row = Row::New {
            values: &values,
            founds: false,
            joins: false,
            columns: &columns,
        };
        Some(Some(self.granted(
            bind,
            entity,
            Effect::Create,
            &grants,
            &row,
        )?))
    }

    /// What keeps the references a write sets inside the tenant (area 9,
    /// "References stay inside the tenant"), checked with or without
    /// policy, since it is what the data is rather than who asks: for each
    /// reference in `changed` from one of the tenant's records to another,
    /// that the record it points at belongs to the new record's tenant.
    /// `new` gives a field's value once written, as SQL. A write that
    /// moves a record to another tenant (only an action listed under
    /// `actions:` may) checks every reference it keeps, and that no
    /// record of the old tenant refers to it.
    pub(crate) fn kept_in_tenant(
        &self,
        entity: &EntityModel,
        changed: &[String],
        new: &dyn Fn(&str) -> Option<String>,
        creating: bool,
    ) -> Option<Vec<String>> {
        let Some(own) = self
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.tenancy.as_ref())
        else {
            return Some(Vec::new());
        };
        let moved = !creating && own.via != "id" && changed.contains(&own.via);
        let mut out = Vec::new();
        let mut tenancy = None;
        for at in &entity.fields {
            let Some(reference) = &at.reference else {
                continue;
            };
            if at.name == own.via || !(moved || changed.contains(&at.name)) {
                continue;
            }
            let Some((_, theirs)) = self.access.kept_in_tenant(&entity.name, &reference.target)
            else {
                continue;
            };
            let target = self.model.entity(&reference.target)?;
            // One to a person in another store is no foreign key, and no
            // statement can look there (area 15; chunk P4c).
            if target.store != entity.store {
                continue;
            }
            if tenancy.is_none() {
                tenancy = Some(new(&own.via)?);
            }
            out.push(jadpo_sql::policy::outside_tenant(
                &target.table,
                &format!("jadpo_r{}", out.len()),
                &field(target, "id")?.column,
                &new(&at.name)?,
                &field(target, &theirs.via)?.column,
                tenancy.as_deref()?,
            ));
        }
        if moved {
            let tenancy = new(&own.via)?;
            let id = qualified(&entity.table, &field(entity, "id")?.column);
            for child in &self.model.entities {
                let Some((theirs, _)) = self.access.kept_in_tenant(&child.name, &entity.name)
                else {
                    continue;
                };
                if child.store != entity.store {
                    continue;
                }
                for at in &child.fields {
                    if at.reference.as_ref().map(|r| r.target.as_str()) != Some(&entity.name) {
                        continue;
                    }
                    out.push(jadpo_sql::policy::outside_tenant(
                        &child.table,
                        &format!("jadpo_r{}", out.len()),
                        &at.column,
                        &id,
                        &field(child, &theirs.via)?.column,
                        &tenancy,
                    ));
                }
            }
        }
        Some(out)
    }

    /// The condition a field's own `policy:` adds to a write changing it
    /// (area 9, "Field restrictions"), when it narrows the record's grants
    /// for `effect`: who may change the field, over `row`.
    pub(crate) fn field_policy(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        field: &str,
        effect: Effect,
        row: &Row<'_>,
    ) -> Option<Option<String>> {
        let Some(grants) = self
            .access
            .entity(&entity.name)
            .and_then(|policy| policy.field_grants(field, effect))
        else {
            return Some(None);
        };
        Some(Some(self.any_grant(bind, entity, grants, row)?))
    }

    /// The condition policy adds to a statement doing `effect` to
    /// `entity`'s records, whose record is `row`.
    pub(crate) fn policy(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        effect: Effect,
        row: &Row<'_>,
    ) -> Option<String> {
        let grants = self.grants(entity, effect);
        self.granted(bind, entity, effect, &grants, row)
    }

    /// The condition policy adds to a statement doing every one of
    /// `effects` at once, as a transition bringing back a record a delete
    /// may have hidden needs both `update` and `delete` (area 9,
    /// "Transitions and deletes"): each effect's condition, all holding.
    pub(crate) fn policy_all(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        effects: &[Effect],
        row: &Row<'_>,
    ) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        for effect in effects {
            let condition = self.policy(bind, entity, *effect, row)?;
            if condition != jadpo_sql::policy::ANYONE && !parts.contains(&condition) {
                parts.push(condition);
            }
        }
        Some(jadpo_sql::policy::every_condition(&parts))
    }

    /// What the plan checks as an action starts, from who its line under
    /// `actions:` lets call it (area 9, "Actions"): nothing for anyone at
    /// all or when the statements its own body writes decide, anyone
    /// signed in, a role held across the whole application, or nobody;
    /// and the system when the line names `Access.system` (`system`).
    /// A gate it can't plan refuses every request rather than none.
    ///
    /// Where a way in narrows (chunk N2), a gate asks a narrowed token for
    /// one of `scopes` too, or with `Some` of none refuses it; and anyone
    /// at all is a gate of its own, for that alone.
    pub(crate) fn gate(
        &self,
        gate: &LineGate,
        system: bool,
        scopes: Option<Vec<String>>,
    ) -> Option<Gate> {
        let scopes = scopes.filter(|_| self.access.narrows);
        let callers = match gate {
            LineGate::Statements => return None,
            LineGate::Anyone if scopes.is_none() => return None,
            LineGate::Anyone => Callers::Anyone,
            LineGate::Signed => Callers::Signed,
            LineGate::Nobody => Callers::Nobody,
            LineGate::Roles(roles) => self.roles_gate(roles).unwrap_or(Callers::Nobody),
        };
        Some(Gate {
            callers,
            system,
            scopes,
        })
    }

    /// Who may ask for a slot for a field of `entity`, whose `create` and
    /// `update` grants are `grants`, with no record to test them on; a
    /// narrowed token needs the scope of one of the two.
    fn slot_gate(&self, entity: &EntityModel, grants: &[Grant]) -> Option<Gate> {
        // With no record, a `when:` or another record's grant can't be
        // tested: who it could ever let in asks (chunk F6).
        let grants = &self.access.reaching(grants)[..];
        let scopes = Some(self.scopes_of(entity, &[Effect::Create, Effect::Update]));
        if grants.contains(&Grant::Public) {
            return self.gate(&LineGate::Anyone, false, scopes);
        }
        let system = grants.contains(&Grant::System);
        let signed = grants.iter().any(|grant| {
            matches!(
                grant,
                Grant::Signed | Grant::Caller { .. } | Grant::Role { via: Some(_), .. }
            )
        });
        let roles: Vec<(String, String)> = grants
            .iter()
            .filter_map(|grant| match grant {
                Grant::Role {
                    membership,
                    role,
                    via: None,
                } => Some((membership.clone(), role.clone())),
                _ => None,
            })
            .collect();
        let line = if signed {
            LineGate::Signed
        } else if !roles.is_empty() {
            LineGate::Roles(roles)
        } else {
            LineGate::Nobody
        };
        self.gate(&line, system, scopes)
    }

    /// Who may run the query called `name`, when root `policy { actions:
    /// }` lists it (area 9, "Listing a query"): anyone signed in, or a
    /// role held across the whole application, checked as it starts.
    pub(crate) fn query_gate(&self, name: &str) -> Option<Gate> {
        let gate = self
            .access
            .root
            .query_gate(name, &self.access.memberships)?;
        // Its records are still filtered by their entity's `read:`, whose
        // statements ask a narrowed token for the read scope.
        self.gate(&gate, false, None)
    }

    /// A caller holding one of `roles`, each held across the whole
    /// application, as a `SELECT 1` of their membership.
    fn roles_gate(&self, roles: &[(String, String)]) -> Option<Callers> {
        let mut statement = Statement::default();
        let mut whos = Vec::new();
        let mut store = None;
        for (at, (membership, role)) in roles.iter().enumerate() {
            let held = self.access.membership(membership)?;
            store = Some(self.model.entity(&held.entity)?.store.clone()?);
            let alias = format!("jadpo_m{at}");
            whos.push(Who::Member(self.held(
                &mut statement,
                held,
                &alias,
                None,
                Some(vec![role.clone()]),
            )?));
        }
        Some(Callers::Roles {
            store: store?,
            sql: jadpo_sql::policy::gate(&whos),
            params: statement.into_params(),
        })
    }

    /// The condition limiting a credential statement to holders whose
    /// record `effect` lets the caller in to (area 9, question 8): its
    /// holder (`"principal_id"`, or a parameter) among them.
    pub(crate) fn holders(
        &self,
        bind: &mut dyn CallerBind,
        entity: &EntityModel,
        effect: Effect,
        holder: &str,
    ) -> Option<String> {
        let mut conditions = self.access(bind, entity, crate::queries::Reach::Read)?;
        conditions.push(self.policy(bind, entity, effect, &Row::Table)?);
        Some(jadpo_sql::policy::held_by(
            holder,
            &entity.table,
            &conditions,
        ))
    }

    /// A credential statement limited by its holder's grants: `statement`
    /// written with them, its own parameters the first `own`.
    pub(crate) fn gated(
        &self,
        entity: &EntityModel,
        effect: Effect,
        own: usize,
        holder: &str,
        statement: impl Fn(&str) -> String,
    ) -> Option<jadpo_std::policy::Gated> {
        let mut bind = After {
            own,
            params: Vec::new(),
        };
        let held = self.holders(&mut bind, entity, effect, holder)?;
        Some(jadpo_std::policy::Gated {
            sql: statement(&held),
            extra: bind.params,
        })
    }
}

/// Binds a credential statement's parameters after its own `own`.
struct After {
    own: usize,
    params: Vec<jadpo_std::read::Param>,
}

impl After {
    fn param(&mut self, source: Source, ty: jadpo_std::read::SqlType) -> String {
        let param = jadpo_std::read::Param { source, ty };
        let at = match self.params.iter().position(|p| *p == param) {
            Some(at) => at,
            None => {
                self.params.push(param);
                self.params.len() - 1
            }
        };
        jadpo_sql::placeholder(self.own + at)
    }
}

impl jadpo_sql::Bind for After {
    fn bind(&mut self, value: &jadpo_sql::Value, ty: jadpo_std::read::SqlType) -> Option<String> {
        matches!(value, jadpo_sql::Value::Now).then(|| self.param(Source::Now, ty))
    }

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
}

impl CallerBind for After {
    fn caller(&mut self, part: CallerPart) -> String {
        self.param(Source::Caller(part), part.ty())
    }
}

/// Each `Entity.field_upload()` the program calls (area 16, "Uploading"),
/// numbered in the order given: the field's settings and who may ask for
/// one. A grant that tests a record's fields (a user field, a role held in
/// the record) can't be told with no record, so it asks only that the
/// caller is signed in; the write that attaches the file is held to the
/// grant in full.
pub(crate) fn uploads(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut crate::types::Types,
    json: &std::cell::RefCell<Vec<jadpo_graph::TypeRef>>,
    wanted: &std::collections::BTreeSet<(jadpo_graph::Key, String)>,
) -> Vec<((jadpo_graph::Key, String), jadpo_std::files::UploadPlan)> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let planner = Planner {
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
        .filter_map(|(entity, field)| {
            let held = model.entity(entity.name())?;
            let file = held
                .fields
                .iter()
                .find(|candidate| candidate.name == *field)?
                .file
                .as_ref()?;
            let mut grants = planner.grants(held, Effect::Create);
            for grant in planner.grants(held, Effect::Update) {
                if !grants.contains(&grant) {
                    grants.push(grant);
                }
            }
            let plan = jadpo_std::files::UploadPlan {
                field: format!("{}.{field}", held.name),
                store: file.store.clone(),
                max_size: file.max_size,
                types: file.types.clone(),
                gate: planner.slot_gate(held, &grants),
            };
            Some(((entity.clone(), field.clone()), plan))
        })
        .collect()
}

/// What an action that looks a person up by email is checked against as
/// it starts, when its line names roles held in a record (area 15,
/// "Looking up one person by email"; chunk 10.13b): each role in the
/// record whose `id` its parameter gives, or across the application, as
/// [`jadpo_check::policy::lookups::lookup_check`] reads them. `None` for
/// any other action, whose line, if it has one, is checked as it starts
/// already or by the statements it writes.
pub(crate) fn lookup_gate(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut crate::types::Types,
    json: &std::cell::RefCell<Vec<jadpo_graph::TypeRef>>,
    action: &str,
    params: &[jadpo_graph::TypeRef],
) -> Option<Gate> {
    use jadpo_check::policy::lookups::{LookupCheck, lookup_check};
    let LookupCheck::Scoped(roles) = lookup_check(db, project, action, params) else {
        return None;
    };
    let model = jadpo_check::data::data_model(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let planner = Planner {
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
    let mut statement = Statement::default();
    let mut whos = Vec::new();
    let mut store = None;
    for (at, role) in roles.iter().enumerate() {
        let held = planner.access.membership(&role.membership)?;
        store = Some(planner.model.entity(&held.entity)?.store.clone()?);
        let scope = role.param.map(|index| {
            statement.param(
                Source::Arg {
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                    path: Vec::new(),
                },
                jadpo_std::read::SqlType::Uuid,
            )
        });
        let alias = format!("jadpo_m{at}");
        whos.push(Who::Member(planner.held(
            &mut statement,
            held,
            &alias,
            scope,
            Some(vec![role.role.clone()]),
        )?));
    }
    let system = access
        .root
        .action(action)
        .is_some_and(|line| line.who.contains(&jadpo_check::policy::ActionWho::System));
    Some(Gate {
        callers: Callers::Roles {
            store: store?,
            sql: jadpo_sql::policy::gate(&whos),
            params: statement.into_params(),
        },
        system,
        // No entity's `scopes:` names a listed action, so a narrowed token
        // can't call one that is checked as it starts.
        scopes: access.narrows.then(Vec::new),
    })
}

/// Whether the caller holds a membership in the tenant whose `id` is the
/// statement's argument 0, in any membership held in the tenant (area 16,
/// "A flag for each tenant"; chunk B17): what `GET <prefix>/flags?tenant=`
/// asks before it answers a tenant's flags. Any role counts, as a
/// membership counts for the tenant's records, and a role that needs a
/// way in the caller didn't sign in with is no membership (chunk A10).
/// `None` without a tenant or a membership held in it.
pub(crate) fn tenant_member(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut crate::types::Types,
    json: &std::cell::RefCell<Vec<jadpo_graph::TypeRef>>,
) -> Option<jadpo_std::flags::TenantMember> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let planner = Planner {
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
    let mut statement = Statement::default();
    let mut whos = Vec::new();
    let mut store = None;
    let tenant = statement.param(
        Source::Arg {
            index: 0,
            path: Vec::new(),
        },
        jadpo_std::read::SqlType::Uuid,
    );
    for (at, entity) in access.root.tenant_memberships.iter().enumerate() {
        let held = planner.access.membership(entity)?;
        store = Some(planner.model.entity(&held.entity)?.store.clone()?);
        let alias = format!("jadpo_m{at}");
        whos.push(Who::Member(planner.held(
            &mut statement,
            held,
            &alias,
            Some(tenant.clone()),
            None,
        )?));
    }
    Some(jadpo_std::flags::TenantMember {
        store: store?,
        sql: jadpo_sql::policy::gate(&whos),
        params: statement.into_params(),
    })
}

/// Who may call each action listed under root `policy { actions: }` that
/// `keeps` keeps as it starts, by action name, where its line says without
/// a record.
pub(crate) fn gates(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut crate::types::Types,
    json: &std::cell::RefCell<Vec<jadpo_graph::TypeRef>>,
    keeps: &dyn Fn(&str) -> bool,
) -> std::collections::HashMap<String, Gate> {
    let model = jadpo_check::data::data_model(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let access = jadpo_check::policy::access(db, project);
    let planner = Planner {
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
    access
        .root
        .actions
        .iter()
        .filter(|line| keeps(&line.action))
        .filter_map(|line| {
            let gate = jadpo_check::policy::reach::line_gate(db, project, &line.action)
                .unwrap_or(LineGate::Nobody);
            let system = line.who.contains(&jadpo_check::policy::ActionWho::System);
            // No entity's `scopes:` names a listed action, so a narrowed
            // token can't call one that is checked as it starts.
            Some((
                line.action.clone(),
                planner.gate(&gate, system, Some(Vec::new()))?,
            ))
        })
        .collect()
}

/// What each action in `found` that looks a person up is checked against
/// as it starts, when its line names roles held in a record and `gates`
/// hold none for it (chunk 10.13b), by the action's name.
pub(crate) fn lookup_gates(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut crate::types::Types,
    json: &std::cell::RefCell<Vec<jadpo_graph::TypeRef>>,
    found: &[crate::declared::Found],
    gates: &std::collections::HashMap<String, Gate>,
) -> std::collections::HashMap<String, Gate> {
    use jadpo_graph::Kind;
    let mut lookup_gates: std::collections::HashMap<String, Gate> =
        std::collections::HashMap::new();
    for (key, kind, _, body) in found {
        let looks_up = *kind == Kind::Action
            && body.calls().any(|(_, callee)| {
                matches!(callee, jadpo_graph::body::Callee::Entity { operation, .. }
                    if jadpo_std::read::lookup_field(operation).is_some())
            });
        if !looks_up || gates.contains_key(key.name()) {
            continue;
        }
        let params: Vec<jadpo_graph::TypeRef> = body
            .params
            .iter()
            .map(|param| body.local(*param).ty.clone())
            .collect();
        if let Some(gate) = lookup_gate(db, project, types, json, key.name(), &params) {
            lookup_gates.insert(key.name().to_string(), gate);
        }
    }
    lookup_gates
}

/// The statement that says whether the caller may update a record of an
/// entity a Matter command's endpoint was read from, for each action in
/// `found` that sends one (area 9, "Commands to a Matter device"; chunk
/// MT5), by the action's name and the entity's: the entity's `update:`
/// grants, or the action's line under `actions:`, which replaces them as
/// it does for the action's own writes. Each holds the record's `id` as
/// its first parameter, with the store the entity lives in.
pub(crate) fn matter_gates(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    types: &mut crate::types::Types,
    json: &std::cell::RefCell<Vec<jadpo_graph::TypeRef>>,
    found: &[crate::declared::Found],
) -> std::collections::HashMap<(String, String), (String, jadpo_std::policy::Gated)> {
    use jadpo_graph::Kind;
    let mut out = std::collections::HashMap::new();
    let model = jadpo_check::data::data_model(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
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
    let holder = jadpo_sql::identity::grant_owner();
    for (key, kind, _, body) in found {
        if *kind != Kind::Action {
            continue;
        }
        let subjects: Vec<String> = body
            .calls()
            .filter_map(|(_, callee)| match callee {
                jadpo_graph::body::Callee::MatterCall { call, .. } if call.changes() => {
                    call.subject.clone()
                }
                _ => None,
            })
            .collect();
        if subjects.is_empty() {
            continue;
        }
        planner.action = Some(key.name().to_string());
        for subject in subjects {
            let Some(entity) = model.entity(&subject) else {
                continue;
            };
            let Some(store) = entity.store.clone() else {
                continue;
            };
            if let Some(gated) = planner.gated(
                entity,
                Effect::Update,
                1,
                &holder,
                jadpo_sql::identity::may_update,
            ) {
                out.insert((key.name().to_string(), subject), (store, gated));
            }
        }
    }
    out
}
