//! What leaves the app through each connection (area 15, "The personal-data
//! report"; area 11, "What a release shows"; chunk V5): the walk for what
//! reaches a model ([`super::models`]), which already follows a value
//! through variables, calls, events and text built from it, keeps each
//! holder of personal data at each place a value goes out.
//!
//! Those places, an [`Exit`] each, are every outside call a body can make
//! and the emails and replies Jadpo sends for it:
//!
//! - **A provider's operation**, `pay.customers.create(input)`, with what
//!   its input's type holds, a package's own marks among them.
//! - **A package's action**, `pay.start(input)`. Everything it is passed
//!   counts as leaving, whatever the action does with it, since a package
//!   action exists to call its API and nothing can check an installed
//!   one's use of a value more closely than that; what its own operations
//!   send is added under their names.
//! - **A file store's `put`**, and the file a writer's rows go into.
//! - **A model**, through the connection `ai:` names: each prompt built
//!   and each text embedded, whichever call then takes it.
//! - **An email**, through the connection `email:` names: each one
//!   emitted, and the address a magic link goes to.
//! - **A webhook's reply**, its failures' client fields too, which go back
//!   to the connection it came from.
//!
//! The rule is that nothing is reported as not reaching a connection when
//! it does. So what decided a value leaves with it ([`Left`]'s last part),
//! a parameter is followed to what every caller passes and counts for what
//! its own type holds, an event's part to what every `emit` put there and
//! to the event's own marks, a value
//! whose type says it is a marked field counts as that field however it
//! got there ([`Src::Declared`]), a provider's answer may hold whatever
//! its call was sent ([`Src::Answered`]), and a library function's result
//! whatever it was given. A cycle of calls is the summaries' fixpoint,
//! which only grows.
//!
//! The walk runs only for a body that type-checked: `jadpo check` writes
//! the report only when the whole project has no errors, since a body with
//! errors may have calls the walk can't see.
//!
//! Stores and caches aren't exits: what each keeps is the report's next
//! part (chunk P8), and a store's own connection is reached only by the
//! runtime.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Db, Project};
use jadpo_graph::body::{Body, Callee, Expr, Node, OWN_CONNECTION, SiteId};
use jadpo_graph::{Key, Kind, TypeRef};
use jadpo_std::files::FilesOp;
use jadpo_std::http::PrincipalKind;

use super::models::{Held, event_part, holders};
use super::{Flow, Prov, Src, Summary, Walk, failed, model_payloads, model_summary, shallow};
use crate::ai_personal::{self, Holder, Holding};
use crate::data::Entities;
use crate::lookups::{Lookup, Name, NameView, file_at};
use crate::policy::proof::Prover;
use crate::types::{
    Callable, FieldsBase, Ty, TypeView, body_facts, callables_of, resolve, typed_body,
};

/// How a value leaves through a connection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Through {
    /// A provider's operation, `customers.create`.
    Operation(String),
    /// A package's action, `start_subscription`.
    Action(String),
    /// A file put in a store, or a file a writer's rows go into.
    File,
    /// A prompt sent to a model, by its type's name.
    Prompt(String),
    /// A text sent for an embedding.
    Embedding,
    /// A document's HTML sent to be made a PDF (area 16, "Documents";
    /// chunk C6b).
    Document,
    /// An email, by its type's name.
    Email(String),
    /// A webhook's reply, by the action that answers it.
    Reply(String),
    /// An event published outward, by its type's name (area 12, "Where
    /// events travel").
    Published(String),
    /// A failure's internal field, by its identity key: never listed, only
    /// followed for its log event ([`FAILURE_CONTEXT`]).
    Failure(String),
}

impl Through {
    /// In a few words: `customers.create`, `prompt SummariseNotes`.
    pub fn named(&self) -> String {
        match self {
            Through::Operation(name) | Through::Action(name) => name.clone(),
            Through::File => "a file".to_string(),
            Through::Prompt(name) => format!("prompt {name}"),
            Through::Embedding => "an embedding".to_string(),
            Through::Document => "a document's PDF".to_string(),
            Through::Email(name) => format!("email {name}"),
            Through::Reply(name) => format!("reply {name}"),
            Through::Published(name) => format!("published {name}"),
            Through::Failure(field) => format!("failure field {field}"),
        }
    }

    /// Its kind, in the report's JSON twin.
    pub fn kind(&self) -> &'static str {
        match self {
            Through::Operation(_) => "operation",
            Through::Action(_) => "action",
            Through::File => "file",
            Through::Prompt(_) => "prompt",
            Through::Embedding => "embedding",
            Through::Document => "document",
            Through::Email(_) => "email",
            Through::Reply(_) => "reply",
            Through::Published(_) => "published",
            Through::Failure(_) => "failure",
        }
    }
}

/// Not a way out of the app: the connection of an [`Exit`] standing for a
/// failure's internal field, whose log event hashes what holds personal
/// data ([`failure_fields_holding`]).
pub(super) const FAILURE_CONTEXT: &str = "#failure-context";

/// One way out of the app.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Exit {
    /// [`OWN_CONNECTION`] for a package's own operation, until a call
    /// names the connection.
    pub connection: String,
    pub through: Through,
}

impl Exit {
    /// This exit, gone through `connection` when it is a package's own.
    fn on(&self, connection: &str) -> Exit {
        Exit {
            connection: if self.connection == OWN_CONNECTION {
                connection.to_string()
            } else {
                self.connection.clone()
            },
            through: self.through.clone(),
        }
    }
}

/// A field a package labels `personal: none`, and the operation that sends
/// it (area 15, "What a package sends"; chunk K8).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Unmarked {
    /// The type it is a field of, as the tables know it:
    /// `Tidepay.ChargeRequest`.
    pub host: String,
    pub field: String,
    /// `charges.create`.
    pub operation: String,
}

/// How a holder of personal data is in what leaves: only as what decided
/// it, rather than in it, and only as what a provider's answer may hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct How {
    pub decided: bool,
    pub answered: bool,
}

impl How {
    /// Whether a row saying this says at least what one saying `other`
    /// does, so the other adds nothing.
    pub fn covers(self, other: How) -> bool {
        self != other && self.decided <= other.decided && self.answered <= other.answered
    }
}

/// A holder of personal data leaving by an exit, and how it is in what
/// leaves.
pub type Left = (Exit, Holder, How);

/// `left` without the rows another row of the same exit and holder covers.
pub fn strongest(left: &BTreeSet<Left>) -> impl Iterator<Item = &Left> {
    left.iter().filter(|(exit, holder, how)| {
        !left
            .iter()
            .any(|(other, same, stronger)| other == exit && same == holder && stronger.covers(*how))
    })
}

impl Walk<'_> {
    /// `prov` is the value of failure field `field`, an internal one.
    pub(super) fn failure_context(&mut self, flow: &Flow<'_>, field: &Key, prov: &Prov) {
        let exit = Exit {
            connection: FAILURE_CONTEXT.to_string(),
            through: Through::Failure(field.as_str().to_string()),
        };
        self.sends(flow, &exit, prov, &[]);
    }

    /// `prov` leaves by `exit`, with what `declared` holds: each holder of
    /// personal data in it, or that decided it, and each parameter's part
    /// for the callers to follow.
    fn sends(&mut self, flow: &Flow<'_>, exit: &Exit, prov: &Prov, declared: &[Ty]) {
        self.sends_as(flow, exit, prov, declared, false);
    }

    /// [`Self::sends`], of a value that is all `answered` when a provider's
    /// answer made it.
    fn sends_as(
        &mut self,
        flow: &Flow<'_>,
        exit: &Exit,
        prov: &Prov,
        declared: &[Ty],
        answered: bool,
    ) {
        if !(self.personal && self.report) {
            return;
        }
        let mut params = Vec::new();
        let mut held = holders(flow, prov, |at, path| params.push((at, path, answered)));
        let mut answers = Held(BTreeMap::new());
        for src in prov.flat() {
            hold_for_exits(flow, src, false, &mut held, &mut answers, &mut params);
        }
        for (at, path, answered) in params {
            self.left_params.insert((exit.clone(), at, path, answered));
        }
        let marks = ai_personal::marks(flow.db, flow.project);
        for ty in declared {
            let mut found = BTreeMap::new();
            ai_personal::deep(&flow.lookup, marks, ty, &mut found, &mut BTreeSet::new());
            for (holder, holding) in found {
                held.hold(holder, &holding, false);
            }
        }
        // A standard type a marked field is of goes with the field, however
        // either of them got there.
        let mut all = Held(held.0.clone());
        for (holder, (holding, decided)) in &answers.0 {
            all.hold(holder.clone(), holding, *decided);
        }
        all.fold_types();
        let rows = [(held, answered), (answers, true)];
        for (holders, answered) in rows {
            for (holder, (holding, decided)) in holders.0 {
                if !holding.categories.is_empty() && all.0.contains_key(&holder) {
                    self.left
                        .insert((exit.clone(), holder, How { decided, answered }));
                }
            }
        }
    }

    /// A call of a provider's `operation` with `args`, each holding
    /// `provs`: each part given to a field its package labels `personal:
    /// none` holds no personal data (`data.personal_into_unmarked`), and a
    /// parameter's part there is checked where the body is called.
    fn given_to_unmarked(
        &mut self,
        flow: &Flow<'_>,
        operation: &str,
        args: &[Option<SiteId>],
        provs: &[Prov],
    ) {
        if !self.report {
            return;
        }
        let marks = ai_personal::marks(flow.db, flow.project);
        for (at, arg) in args.iter().enumerate() {
            let Some(arg) = arg else {
                continue;
            };
            let Some(ty) = ty_of(self.value_type(*arg)) else {
                continue;
            };
            for sent in ai_personal::sent_fields(&flow.lookup, marks, &ty) {
                if sent.label != ai_personal::Label::None {
                    continue;
                }
                let span = self.span(self.part_site(*arg, &sent.path));
                let prov = provs.get(at).map(|p| p.at(&sent.path)).unwrap_or_default();
                let into = Unmarked {
                    host: sent.host,
                    field: sent.field,
                    operation: operation.to_string(),
                };
                self.given_unmarked(flow, &span, &prov, &into, None);
            }
        }
    }

    /// Where the part `path` of the value at `site` is written, when it is
    /// built there field by field; `site` itself otherwise.
    fn part_site(&self, mut site: SiteId, path: &[String]) -> SiteId {
        for name in path {
            let Node::Expr(Expr::Build { fields, .. }) = &self.body.site(site).node else {
                break;
            };
            match fields
                .iter()
                .find(|(key, _)| super::field_name(key) == *name)
            {
                Some((_, at)) => site = *at,
                None => break,
            }
        }
        site
    }

    /// A call of `callee`, which gives the parts `unmarked` names of what
    /// it is passed to a field labelled `personal: none`.
    pub(super) fn passed_unmarked(
        &mut self,
        flow: &Flow<'_>,
        callee: &str,
        unmarked: &BTreeSet<(usize, Vec<String>, Unmarked)>,
        args: &[Option<SiteId>],
        provs: &[Prov],
    ) {
        if !self.report {
            return;
        }
        for (at, path, into) in unmarked {
            let Some(Some(arg)) = args.get(*at) else {
                continue;
            };
            let prov = provs.get(*at).map(|p| p.at(path)).unwrap_or_default();
            let span = self.span(*arg);
            self.given_unmarked(flow, &span, &prov, into, Some(callee));
        }
    }

    /// `prov`, given at `at`, goes into `into`: each holder of personal
    /// data in it is refused, what only decided it isn't, since it isn't
    /// sent there. A parameter's part counts for what its type says it is
    /// here, and is otherwise checked where the body is called.
    fn given_unmarked(
        &mut self,
        flow: &Flow<'_>,
        at: &jadpo_diag::Span,
        prov: &Prov,
        into: &Unmarked,
        via: Option<&str>,
    ) {
        let marks = ai_personal::marks(flow.db, flow.project);
        let mut given = Prov::default();
        let mut params = Vec::new();
        let mut found: BTreeMap<Holder, Holding> = BTreeMap::new();
        for src in prov.flat() {
            match shallow(src.clone()) {
                Src::Decided(_) => {}
                Src::Param(param, path) => params.push((param, path)),
                Src::Declared { host, field } => {
                    if let Some(holding) =
                        ai_personal::field_holding(&flow.lookup, marks, &host, &field)
                    {
                        found
                            .entry(Holder::Field { host, field })
                            .or_insert(holding);
                    }
                }
                _ => given.add(src),
            }
        }
        let mut held = holders(flow, &given, |_, _| {});
        held.fold_types();
        for (holder, (holding, decided)) in held.0 {
            if !decided {
                found.entry(holder).or_insert(holding);
            }
        }
        for (param, path) in params {
            let declared = self
                .body
                .params
                .get(param)
                .and_then(|local| ty_of(&self.body.local(*local).ty))
                .map(|ty| part_of(flow, ty, &path));
            let mut typed = BTreeMap::new();
            if let Some(ty) = &declared {
                ai_personal::deep(&flow.lookup, marks, ty, &mut typed, &mut BTreeSet::new());
            }
            typed.retain(|_, holding: &mut Holding| !holding.categories.is_empty());
            if typed.is_empty() {
                self.unmarked.insert((param, path, into.clone()));
            }
            for (holder, holding) in typed {
                found.entry(holder).or_insert(holding);
            }
        }
        for (holder, holding) in found {
            if holding.categories.is_empty() {
                continue;
            }
            let key = format!("{}.{} {}", into.host, into.field, holder.key());
            if !self.exposed.insert((at.start, at.end, key)) {
                continue;
            }
            let hosts = unmarked_hosts(flow, &into.host);
            let problem = into_unmarked_problem(
                &holder,
                &holding,
                into,
                &hosts,
                via.map(|callee| (self.name.as_str(), callee)),
                at,
            );
            self.exposures.push(problem);
        }
    }

    /// A value at `site` whose type is a marked field's counts as that
    /// field, wherever it came from.
    pub(super) fn typed_as_field(&mut self, flow: &Flow<'_>, site: SiteId, prov: &mut Prov) {
        let mut ty = self.value_type(site);
        while let TypeRef::Nullable(inner) | TypeRef::List(inner) | TypeRef::Set(inner) = ty {
            ty = inner;
        }
        let TypeRef::Field(key) = ty else {
            return;
        };
        let Some((host, field)) = key.name().rsplit_once('.') else {
            return;
        };
        self.read_marked(flow, host, field, prov);
    }

    /// `host`'s field `field` is read into `out`: when it is personal data
    /// it counts as that field wherever the value goes out.
    pub(super) fn read_marked(&mut self, flow: &Flow<'_>, host: &str, field: &str, out: &mut Prov) {
        let marks = ai_personal::marks(flow.db, flow.project);
        let (host, field) = field_origin(flow, host, field);
        if marks
            .mark(&host, &field)
            .is_some_and(|mark| mark.category.is_some())
        {
            out.add(Src::Declared { host, field });
        }
    }

    /// The outside call of `callee` with `args`, each holding `provs`:
    /// what it sends, and what decided that it runs.
    pub(super) fn called_out(
        &mut self,
        flow: &Flow<'_>,
        callee: &Callee,
        args: &[Option<SiteId>],
        provs: &[Prov],
    ) {
        if !self.report {
            return;
        }
        let mut all = Prov::default();
        for prov in provs {
            all.union(prov);
        }
        let all = self.with_pc(all);
        let declared = || -> Vec<Ty> {
            args.iter()
                .flatten()
                .filter_map(|at| ty_of(self.value_type(*at)))
                .collect()
        };
        match callee {
            Callee::Provider {
                connection,
                operation,
            } => {
                let declared = declared();
                self.sends(
                    flow,
                    &Exit {
                        connection: connection.clone(),
                        through: Through::Operation(operation.clone()),
                    },
                    &all,
                    &declared,
                );
                self.given_to_unmarked(flow, operation, args, provs);
            }
            Callee::PackageAction { connection, action } => {
                let declared = declared();
                let name = action.name().rsplit('.').next().unwrap_or_default();
                self.sends(
                    flow,
                    &Exit {
                        connection: connection.clone(),
                        through: Through::Action(name.to_string()),
                    },
                    &all,
                    &declared,
                );
                // What its own operations send, under their names.
                let summary = flow.summary(action);
                for (exit, holder, how) in &summary.left {
                    self.left
                        .insert((exit.on(connection), holder.clone(), *how));
                }
                for (exit, at, path, answered) in &summary.left_params {
                    let prov = provs.get(*at).map(|p| p.at(path)).unwrap_or_default();
                    let prov = self.with_pc(prov);
                    self.sends_as(flow, &exit.on(connection), &prov, &[], *answered);
                }
                self.passed_unmarked(flow, action.name(), &summary.unmarked, args, provs);
            }
            Callee::Files {
                connection,
                op: FilesOp::Put,
            } => {
                let declared = declared();
                self.sends(
                    flow,
                    &Exit {
                        connection: connection.clone(),
                        through: Through::File,
                    },
                    &all,
                    &declared,
                );
            }
            // A document's HTML, sent to be made a PDF (chunk C6b).
            Callee::Pdf { connection } => {
                self.sends(
                    flow,
                    &Exit {
                        connection: connection.clone(),
                        through: Through::Document,
                    },
                    &all,
                    &[],
                );
            }
            Callee::Embed { .. } => {
                if let Some(connection) = &crate::ai::settings(flow.db, flow.project).connection {
                    self.sends(
                        flow,
                        &Exit {
                            connection: connection.clone(),
                            through: Through::Embedding,
                        },
                        &all,
                        &[],
                    );
                }
            }
            _ => {}
        }
    }

    /// A prompt `shown` built with `prov` in a placeholder of type
    /// `declared`: it goes to the model `ai:` names.
    pub(super) fn prompted_out(
        &mut self,
        flow: &Flow<'_>,
        shown: &str,
        prov: &Prov,
        declared: Option<&Ty>,
    ) {
        if let Some(connection) = &crate::ai::settings(flow.db, flow.project).connection {
            let declared: Vec<Ty> = declared.cloned().into_iter().collect();
            self.sends(
                flow,
                &Exit {
                    connection: connection.clone(),
                    through: Through::Prompt(shown.to_string()),
                },
                prov,
                &declared,
            );
        }
    }

    /// An `emit` of `event` holding `prov`: an email goes out through the
    /// connection `email:` names.
    pub(super) fn emailed(&mut self, flow: &Flow<'_>, event: &Key, prov: &Prov) {
        if flow.lookup.base(event.name()) != Some(FieldsBase::EmailMessage) {
            return;
        }
        // Bulk mail goes out through `bulk:`'s connection (chunk L2e).
        if let Some(connection) = &crate::emails::connection_of(flow.db, flow.project, event) {
            let prov = self.with_pc(prov.clone());
            let name = event.name().rsplit('.').next().unwrap_or_default();
            self.sends(
                flow,
                &Exit {
                    connection: connection.clone(),
                    through: Through::Email(name.to_string()),
                },
                &prov,
                &[Ty::Named(event.name().to_string())],
            );
        }
    }

    /// An `emit` of `event` holding `prov`: a published event goes out
    /// through each connection `publishing:` lists it for (area 12, "Where
    /// events travel").
    pub(super) fn published(&mut self, flow: &Flow<'_>, event: &Key, prov: &Prov) {
        let publishing = crate::published::publishing(flow.db, flow.project);
        let mut connections: Vec<String> = publishing
            .of_event(event.as_str())
            .map(|(connection, _)| connection.to_string())
            .collect();
        // An event the addresses customers register receive leaves
        // through the runtime-owned exception (area 16; chunk C1b), which
        // can't be asked to erase either.
        if crate::outgoing::webhooks(flow.db, flow.project)
            .of_event(event.as_str())
            .next()
            .is_some()
        {
            connections.push(jadpo_std::outgoing::CONNECTION.to_string());
        }
        if connections.is_empty() {
            return;
        }
        let prov = self.with_pc(prov.clone());
        let name = event.name().rsplit('.').next().unwrap_or_default();
        for connection in connections {
            self.sends(
                flow,
                &Exit {
                    connection,
                    through: Through::Published(name.to_string()),
                },
                &prov,
                &[Ty::Named(event.name().to_string())],
            );
        }
    }

    /// A file holding `rows`, written to the store `connection`.
    pub(super) fn filed(&mut self, flow: &Flow<'_>, connection: &str, rows: &Prov) {
        self.sends(
            flow,
            &Exit {
                connection: connection.to_string(),
                through: Through::File,
            },
            rows,
            &[],
        );
    }

    /// A reply action's failure holding `prov` in a client field: it goes
    /// back where the webhook came from, as its reply does.
    pub(super) fn held_in_reply(&mut self, flow: &Flow<'_>, prov: &Prov) {
        if !self.reply {
            return;
        }
        let bare = self.name.rsplit('.').next().unwrap_or_default().to_string();
        for route in &crate::webhooks::webhooks(flow.db, flow.project).routes {
            if route
                .replies
                .iter()
                .any(|(_, action)| action.name() == self.name)
            {
                self.sends(
                    flow,
                    &Exit {
                        connection: route.connection.clone(),
                        through: Through::Reply(bare.clone()),
                    },
                    prov,
                    &[],
                );
            }
        }
    }

    /// A call of something with `summary`, passed `provs`: what it sends,
    /// in this body's terms.
    pub(super) fn passed_out(&mut self, flow: &Flow<'_>, summary: &Summary, provs: &[Prov]) {
        if !self.report {
            return;
        }
        // What decided that the call runs decides what it sends.
        let decided = self.with_pc(Prov::default());
        for (exit, holder, how) in &summary.left {
            self.left.insert((exit.clone(), holder.clone(), *how));
            self.sends(flow, exit, &decided, &[]);
        }
        for (exit, at, path, answered) in &summary.left_params {
            let prov = provs.get(*at).map(|p| p.at(path)).unwrap_or_default();
            let prov = self.with_pc(prov);
            self.sends_as(flow, exit, &prov, &[], *answered);
        }
    }
}

/// How far a field's type is followed to the field it is one of.
const DEPTH: usize = 8;

/// The field `host`'s `field` is a copy of: itself when it has a mark of its
/// own or a type of its own, or the one its type names, as an output picking
/// `User.notes` does.
pub(super) fn field_origin(flow: &Flow<'_>, host: &str, field: &str) -> (String, String) {
    let marks = ai_personal::marks(flow.db, flow.project);
    let mut at = (host.to_string(), field.to_string());
    for _ in 0..DEPTH {
        if marks.mark(&at.0, &at.1).is_some() {
            break;
        }
        let Some(def) = flow.lookup.field(&at.0, std::slice::from_ref(&at.1)) else {
            break;
        };
        let mut ty = &def.declared;
        while let Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) = ty {
            ty = inner;
        }
        match ty {
            Ty::Field(next, path) => match path.as_slice() {
                [only] => at = (next.clone(), only.clone()),
                _ => break,
            },
            _ => break,
        }
    }
    at
}

/// What `src` holds that only what leaves through a connection counts: a
/// marked field the value's type says it is, and what a provider's answer
/// may hold ([`Src::Declared`], [`Src::Answered`]).
fn hold_for_exits(
    flow: &Flow<'_>,
    src: Src,
    decided: bool,
    held: &mut Held,
    answers: &mut Held,
    params: &mut Vec<(usize, Vec<String>, bool)>,
) {
    match shallow(src) {
        Src::Decided(inner) => hold_for_exits(flow, *inner, true, held, answers, params),
        Src::Declared { host, field } => {
            let marks = ai_personal::marks(flow.db, flow.project);
            if let Some(holding) = ai_personal::field_holding(&flow.lookup, marks, &host, &field) {
                held.hold(Holder::Field { host, field }, &holding, decided);
            }
        }
        Src::Answered(inner) => {
            let answered = holders(flow, &Prov::of((*inner).clone()), |at, path| {
                params.push((at, path, true));
            });
            for (holder, (holding, only_decided)) in answered.0 {
                answers.hold(holder, &holding, decided || only_decided);
            }
            // What an answer may hold stays an answer's, however it is held.
            let mut declared = Held(BTreeMap::new());
            let mut inner_params = Vec::new();
            hold_for_exits(
                flow,
                *inner,
                decided,
                &mut declared,
                answers,
                &mut inner_params,
            );
            for (holder, (holding, only_decided)) in declared.0 {
                answers.hold(holder, &holding, only_decided);
            }
            params.extend(
                inner_params
                    .into_iter()
                    .map(|(at, path, _)| (at, path, true)),
            );
        }
        _ => {}
    }
}

/// What each part of a parameter of `callable` that leaves says it holds:
/// its declared type's marks and standard types. So a parameter that comes
/// from a request, whose caller the walk never sees, counts for what it is
/// typed as, however it was passed on.
fn parameters_out(
    flow: &Flow<'_>,
    callable: Callable<'_>,
    summary: &Summary,
    out: &mut BTreeSet<Left>,
) {
    if summary.left_params.is_empty() {
        return;
    }
    let body = &typed_body(flow.db, flow.project, callable).body;
    let marks = ai_personal::marks(flow.db, flow.project);
    for (exit, at, path, answered) in &summary.left_params {
        let Some(param) = body.params.get(*at) else {
            continue;
        };
        let Some(ty) = ty_of(&body.local(*param).ty) else {
            continue;
        };
        let ty = part_of(flow, ty, path);
        let mut found = BTreeMap::new();
        ai_personal::deep(&flow.lookup, marks, &ty, &mut found, &mut BTreeSet::new());
        for (holder, holding) in found {
            if !holding.categories.is_empty() {
                let how = How {
                    decided: false,
                    answered: *answered,
                };
                out.insert((exit.clone(), holder, how));
            }
        }
    }
}

/// The type of the part `path` of a value of `ty`; `ty` itself when it can't
/// be told, which holds everything the part does.
fn part_of(flow: &Flow<'_>, ty: Ty, path: &[String]) -> Ty {
    if path.is_empty() {
        return ty;
    }
    let mut host = &ty;
    while let Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) = host {
        host = inner;
    }
    let found = match host {
        Ty::Named(host) => flow
            .lookup
            .field(host, path)
            .map(|def| def.declared.clone()),
        _ => None,
    };
    found.unwrap_or(ty)
}

/// `ty` as the type tables write it, for [`ai_personal::deep`].
fn ty_of(ty: &TypeRef) -> Option<Ty> {
    Some(match ty {
        TypeRef::List(inner) => Ty::List(Box::new(ty_of(inner)?)),
        TypeRef::Set(inner) => Ty::Set(Box::new(ty_of(inner)?)),
        TypeRef::Nullable(inner) => Ty::Nullable(Box::new(ty_of(inner)?)),
        TypeRef::Map(key, value) => Ty::Map(Box::new(ty_of(key)?), Box::new(ty_of(value)?)),
        TypeRef::Std(name, args) => Ty::Opaque(
            name.clone(),
            args.iter().map(ty_of).collect::<Option<Vec<Ty>>>()?,
        ),
        TypeRef::Node(key) => Ty::Named(key.name().to_string()),
        TypeRef::Field(key) => {
            let (host, field) = key.name().rsplit_once('.')?;
            Ty::Field(host.to_string(), vec![field.to_string()])
        }
        _ => return None,
    })
}

/// The callable a package's own action or function `key` names, by the
/// name the tables know it by, `AcmePay.start`.
pub(super) fn package_callable<'db>(
    db: &'db dyn Db,
    project: Project,
    key: &Key,
) -> Option<Callable<'db>> {
    let lookup = Lookup::new(db, project);
    let own = key.name().rsplit('.').next()?;
    lookup
        .facts(own)
        .declarations
        .iter()
        .filter(|symbol| {
            symbol.ownership.package().is_some()
                && symbol.library.is_none()
                && symbol.canonical == key.name()
        })
        .filter_map(|symbol| {
            let file = file_at(db, project, Name::new(db, symbol.path.clone()))?;
            Some(Callable::new(db, file, symbol.index, None))
        })
        .rfind(|callable| body_facts(db, project, *callable).key.as_ref() == Some(key))
}

pub(super) fn flow_of<'a>(db: &'a dyn Db, project: Project) -> Flow<'a> {
    Flow {
        db,
        project,
        prover: Prover::new(db, project),
        lookup: Lookup::new(db, project),
        entities: Entities::new(db, project),
        personal: true,
    }
}

/// Everything that leaves the app through its connections.
#[salsa::tracked(returns(ref))]
pub fn left(db: &dyn Db, project: Project) -> BTreeSet<Left> {
    walked(db, project)
        .iter()
        .filter(|(exit, _, _)| exit.connection != FAILURE_CONTEXT)
        .cloned()
        .collect()
}

/// Each failure's internal field, by its identity key, whose value holds
/// personal data (area 15, "Marked fields in logs"): a marked field or a
/// standard type that is personal data, followed as it is to a
/// connection. A field holding only what decided it holds none of it.
#[salsa::tracked(returns(ref))]
pub fn failure_fields_holding(db: &dyn Db, project: Project) -> BTreeSet<String> {
    walked(db, project)
        .iter()
        .filter_map(|(exit, _, how)| match &exit.through {
            Through::Failure(field) if !how.decided => Some(field.clone()),
            _ => None,
        })
        .collect()
}

/// Everything the walk followed out of the app, and each failure's
/// internal field that holds personal data ([`FAILURE_CONTEXT`]).
#[salsa::tracked(returns(ref))]
fn walked(db: &dyn Db, project: Project) -> BTreeSet<Left> {
    let flow = flow_of(db, project);
    let mut out = BTreeSet::new();
    // Every action and function of the app's, each with what it calls. A
    // package's are read where the app calls them, or under its
    // subscribers below.
    for &file in project.files(db) {
        if file.path(db).ends_with(".test.jadpo")
            || jadpo_db::location(db, project, file)
                .ownership
                .package()
                .is_some()
        {
            continue;
        }
        for callable in callables_of(db, file) {
            let Some(key) =
                body_facts(db, project, callable).key_of(&[Kind::Action, Kind::Function])
            else {
                continue;
            };
            if resolve(db, project, key) != Some(callable) {
                continue;
            }
            let summary = model_summary(db, project, callable);
            out.extend(summary.left.iter().cloned());
            parameters_out(&flow, callable, summary, &mut out);
        }
    }
    let connections = &crate::connections::package_connections(db, project).connections;
    let payloads = model_payloads(db, project);
    let body = Body::default();
    // What each subscriber passes from its event, and each of a package's
    // own subscribers, which hears the webhooks of each connection to it.
    for model in crate::events::subscribers(db, project).iter() {
        let summary = flow.summary(&model.run);
        let payload = payloads.get(&model.event).cloned().unwrap_or_default();
        let mut walk = Walk::blank(&body, model.path.clone(), model.name.clone());
        walk.report = true;
        walk.personal = true;
        for (exit, at, path, answered) in &summary.left_params {
            let Some(arg) = model.args.get(*at) else {
                continue;
            };
            let mut full = arg.clone();
            full.extend(path.iter().cloned());
            let part = event_part(&flow, &payload, model.event.name(), &full);
            walk.sends_as(&flow, exit, &part, &[], *answered);
        }
        let mut sent = walk.left;
        sent.extend(summary.left.iter().cloned());
        for (exit, holder, how) in sent {
            if exit.connection != OWN_CONNECTION {
                out.insert((exit, holder, how));
                continue;
            }
            for connection in connections
                .iter()
                .filter(|connection| Some(&connection.folder) == model.package.as_ref())
            {
                out.insert((exit.on(&connection.name), holder.clone(), how));
            }
        }
    }
    // A webhook's reply goes back where it came from.
    for route in &crate::webhooks::webhooks(db, project).routes {
        for (event, action) in &route.replies {
            let summary = flow.summary(action);
            let payload = payloads.get(event).cloned().unwrap_or_default();
            let provs = [event_part(&flow, &payload, event.name(), &[])];
            let mut walk = Walk::blank(&body, String::new(), action.name().to_string());
            walk.report = true;
            walk.personal = true;
            let name = action.name().rsplit('.').next().unwrap_or_default();
            let exit = Exit {
                connection: route.connection.clone(),
                through: Through::Reply(name.to_string()),
            };
            let mut shown = summary.returns.substitute(&provs);
            for src in super::decide(&failed(summary, &provs)) {
                shown.add(src);
            }
            walk.sends(&flow, &exit, &shown, &[]);
            out.extend(walk.left);
        }
    }
    // The address a magic link goes to.
    let identity = crate::identity::identity(db, project);
    if let (Some(link), Some(user)) = (&identity.magic_link, identity.variant(PrincipalKind::User))
    {
        let holder = Holder::Field {
            host: user.entity.clone(),
            field: link.address.clone(),
        };
        let marks = ai_personal::marks(db, project);
        let marked = ai_personal::field_holding(&flow.lookup, marks, &user.entity, &link.address)
            .is_some_and(|holding: Holding| !holding.categories.is_empty());
        match &link.send {
            // Its own action sends it, given the address in its request.
            Some(_) => {
                let (action, _) = crate::identity::sign_in_send_action(db, project);
                if let (Some(action), true) = (action, marked) {
                    let key = flow.lookup.registry().key(Kind::Action, action, None);
                    let summary = flow.summary(&key);
                    let mut request = Prov::default();
                    request
                        .fields
                        .entry("address".to_string())
                        .or_default()
                        .add(Src::Marked {
                            host: user.entity.clone(),
                            field: link.address.clone(),
                        });
                    let mut walk = Walk::blank(&body, String::new(), key.name().to_string());
                    walk.report = true;
                    walk.personal = true;
                    walk.passed_out(&flow, summary, &[request]);
                    out.extend(walk.left);
                }
            }
            None => {
                if let (true, Some(connection)) =
                    (marked, &crate::emails::settings(db, project).connection)
                {
                    out.insert((
                        Exit {
                            connection: connection.clone(),
                            through: Through::Email("MagicLinkEmail".to_string()),
                        },
                        holder,
                        How::default(),
                    ));
                }
            }
        }
    }
    out
}

/// What the package in `folder` sends through its own operations, whoever
/// calls it: each operation's input as its type declares it, what the
/// package's actions and subscribers send, each marked field of its own
/// types and each standard type that is personal data, as `jadpo package
/// check` shows it (area 11, "What a release shows"). An app's own fields
/// reach it from outside, so the app's report lists those.
#[salsa::tracked(returns(ref))]
pub fn package_left<'db>(db: &'db dyn Db, project: Project, folder: Name<'db>) -> BTreeSet<Left> {
    let folder = folder.text(db);
    let flow = flow_of(db, project);
    let marks = ai_personal::marks(db, project);
    let mut out = BTreeSet::new();
    let prefix = format!("{folder}/");
    for &file in project.files(db) {
        if !file.path(db).starts_with(&prefix) || file.path(db).ends_with(".test.jadpo") {
            continue;
        }
        for callable in callables_of(db, file) {
            let Some(key) =
                body_facts(db, project, callable).key_of(&[Kind::Action, Kind::Function])
            else {
                continue;
            };
            if super::callable_of(db, project, key, true) != Some(callable) {
                continue;
            }
            let summary = model_summary(db, project, callable);
            out.extend(summary.left.iter().cloned());
            parameters_out(&flow, callable, summary, &mut out);
        }
    }
    let payloads = model_payloads(db, project);
    let body = Body::default();
    for model in crate::events::subscribers(db, project)
        .iter()
        .filter(|model| model.package.as_deref() == Some(folder.as_str()))
    {
        let summary = flow.summary(&model.run);
        let payload = payloads.get(&model.event).cloned().unwrap_or_default();
        let mut walk = Walk::blank(&body, model.path.clone(), model.name.clone());
        walk.report = true;
        walk.personal = true;
        for (exit, at, path, answered) in &summary.left_params {
            let Some(arg) = model.args.get(*at) else {
                continue;
            };
            let mut full = arg.clone();
            full.extend(path.iter().cloned());
            let part = event_part(&flow, &payload, model.event.name(), &full);
            walk.sends_as(&flow, exit, &part, &[], *answered);
        }
        out.extend(walk.left);
    }
    for operation in crate::providers::operations(db, project).of(folder) {
        let Some((input, _)) = &operation.input else {
            continue;
        };
        let mut found = BTreeMap::new();
        ai_personal::deep(&flow.lookup, marks, input, &mut found, &mut BTreeSet::new());
        for (holder, holding) in found {
            if !holding.categories.is_empty() {
                out.insert((
                    Exit {
                        connection: OWN_CONNECTION.to_string(),
                        through: Through::Operation(operation.full_name()),
                    },
                    holder,
                    How::default(),
                ));
            }
        }
    }
    out.retain(|(exit, _, _)| exit.connection != FAILURE_CONTEXT);
    out
}

/// The hosts the package declaring `host`, a type as the tables know it
/// (`Tidepay.ChargeRequest`), sends to.
fn unmarked_hosts(flow: &Flow<'_>, host: &str) -> Vec<String> {
    let Some((through, _)) = host.rsplit_once('.') else {
        return Vec::new();
    };
    crate::surface::homes(flow.db, flow.project)
        .values()
        .find(|home| home.through == through)
        .map(|home| crate::personal_data::package_hosts(flow.db, flow.project, &home.folder))
        .unwrap_or_default()
}

/// `data.personal_into_unmarked`: `holder` is given to `into`, a field
/// its package labels `personal: none`, here or in `via`'s callee.
fn into_unmarked_problem(
    holder: &Holder,
    holding: &Holding,
    into: &Unmarked,
    hosts: &[String],
    via: Option<(&str, &str)>,
    at: &jadpo_diag::Span,
) -> jadpo_diag::Diagnostic {
    let (package, host) = into.host.rsplit_once('.').unwrap_or(("", &into.host));
    let package = package.split('.').next().unwrap_or(package);
    let field = &into.field;
    let to = match hosts.first() {
        Some(first) => format!(" to {first}"),
        None => String::new(),
    };
    let categories = crate::and_list(
        &holding
            .categories
            .keys()
            .map(|category| format!("`{}.{category}`", jadpo_std::ai::PERSONAL_DATA_ENUM))
            .collect::<Vec<_>>(),
    );
    let passed = match via {
        Some((_, callee)) => format!(
            " It is passed to `{}`, which gives it to the field.",
            callee.rsplit('.').next().unwrap_or(callee)
        ),
        None => String::new(),
    };
    let mut problem = jadpo_diag::Diagnostic::new(
        &jadpo_diag::rule::DATA_PERSONAL_INTO_UNMARKED,
        format!(
            "{} is sent into `{host}.{field}`, which `{package}` labels `personal: none`",
            capitalised(&holder.named())
        ),
    )
    .at(
        at.clone(),
        format!("personal data into `{field}`, sent to {}", hosts.first().map_or("its provider", String::as_str)),
    )
    .reason(format!(
        "`{package}`'s `{}` sends `{field}`{to}, and the package labels it `personal: none`: the provider treats what it holds as never being personal data, so it may keep, log or show it without the care personal data needs, and erasing someone may not reach it. {} is personal data, {categories}.{passed}",
        into.operation,
        capitalised(&holder.named()),
    ));
    problem = problem.next(format!(
        "Send something that isn't personal data in `{field}`, or send the value through a field the package labels with a category"
    ));
    problem
}

/// `text` with its first letter upper case: `` an `Email` `` starts a
/// sentence as `` An `Email` ``.
fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
