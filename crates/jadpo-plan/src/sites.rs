//! What each site of a body needs decoded before it runs: a literal's
//! constant, the number of the callable a call reaches, the shape and
//! slots a build fills, the failure a `reject` or an `attempt`'s arm
//! raises, and where a report hangs the site's value. Decoded once, for
//! both executors, so neither reads a type's chain or a field's key while a
//! body runs.

use jadpo_graph::body::{
    BinaryOp, Body, Callee, Expr, Fallible, LocalId, Node, Pattern, Site, SiteId, Stmt,
};
use jadpo_graph::{Key, TypeRef};

use crate::constant::Constant;
use crate::types::{FailureId, ShapeId, Types, ValidatorId};

/// A decoded literal, by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConstId(pub u32);

/// One site, decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SitePlan {
    /// Where a report hangs this site's value (area 13, "What a failed
    /// test reports"): an operator's first byte for arithmetic,
    /// comparisons and `and`/`or`, a field's name for a field read,
    /// otherwise the site's start.
    pub anchor: u32,
    pub decoded: Decoded,
}

/// What a site needs that isn't control flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decoded {
    /// Nothing beyond the typed body.
    Nothing,
    /// A literal; `None` when its type can't hold it, which the checker
    /// rules out.
    Constant(Option<ConstId>),
    /// A call to a function, action, fixture or library function, by the
    /// number the plan gives it; `None` when it has no body.
    Callable(Option<u32>),
    /// `Type(value)`: the type's rules, and whether a broken rule is a
    /// failure its `attempt` maps rather than something the checker proved
    /// can't happen. `set` for a named set type, which a list becomes by
    /// dropping its repeats, in the canonical order (area 2, "Named
    /// collection construction").
    Construct {
        validator: ValidatorId,
        fallible: bool,
        set: bool,
    },
    /// `Type { ... }` or `Enum.variant { ... }`.
    Build {
        shape: Option<ShapeId>,
        /// Each field given, in the order written.
        fields: Vec<Given>,
        fallible: bool,
        /// An object type's validator, when it has rules across its fields
        /// (area 2, "Rules across fields"), and whether one of them can
        /// break here, so the value is checked once it is built; one the
        /// checker proved is checked only under proof checks.
        across: Option<(ValidatorId, bool)>,
    },
    /// A list written where a list or a set goes, or `[]` where a map
    /// goes, which is an empty map (area 19, "Sets and maps").
    List {
        set: bool,
        map: bool,
        validator: ValidatorId,
    },
    /// A map literal written where a map goes (area 2, "A map literal"):
    /// its type's validator, which a named map's lengths are in.
    Map { validator: ValidatorId },
    /// `value.field`: the field's own name, as a value holds it.
    Field { name: String },
    /// `reject Failure { ... }`.
    Reject {
        failure: Option<FailureId>,
        /// Each field given, in the order written: its place in the
        /// failure's fields.
        slots: Vec<Option<u32>>,
    },
    /// An `attempt`'s arms, in the order written: the failure each
    /// raises, and where each of its given fields goes.
    Attempt { arms: Vec<Option<Raise>> },
    /// A value `match`'s patterns, arm by arm.
    Match { arms: Vec<ArmPattern> },
    /// `assert … fails Failure`: the failure's name now.
    AssertFails { expected: String },
    /// A value a data builder makes for a field it leaves out (area 13):
    /// the number of the field's type in the plan's JSON table, whose
    /// codec makes it, and whether each value made differs from the last.
    Made { json: u32, distinct: bool },
    /// `assert emitted Event { ... }` (area 13): the event type's identity
    /// key, as the outbox keeps it, its name now, and each field given's
    /// name as a value holds it, in the order written.
    Emitted {
        key: String,
        event: String,
        fields: Vec<String>,
    },
    /// A call to a query, by the number of its plan; `None` when it has
    /// none, which the checker rules out.
    Query(Option<u32>),
    /// `Entity.get(id)`, by the number of the entity's plan.
    Get(Option<u32>),
    /// An audited entity's `history(id)` or `history(id, after:)`, by the
    /// number of its plan (area 16; chunk B11).
    History(Option<u32>),
    /// A person's `export(id)`, by the number of its plan (area 15,
    /// "Export").
    Export(Option<u32>),
    /// `Entity.field_upload()` (area 16, "Uploading"), by the number of
    /// its plan.
    Upload(Option<u32>),
    /// `create`, `update` or `delete`: the number of the write's plan, and
    /// the failure each `conflict:` arm raises, with where each of its
    /// given fields goes.
    Write {
        plan: Option<u32>,
        arms: Vec<Option<Raise>>,
    },
    /// `config.<name>`: the number of the setting in the plan's settings;
    /// `None` when it has none, which the checker rules out.
    Config(Option<u32>),
    /// `flags.<name>`: the number of the flag in the plan's flags; `None`
    /// when it has none, which the checker rules out.
    Flag(Option<u32>),
    /// A `crypto` call's `key:` (area 19, chunk 10.3d): where the key
    /// comes from, decided here once so neither executor tells it by the
    /// site's node; `None` for anything but a key setting, or a field or a
    /// `var` that holds a key, which the checker rules out.
    Key(Option<KeySource>),
    /// `*` or `/` of an amount of money by a number: how the result is
    /// rounded to a whole minor unit, the amount's type's `rounding:`
    /// (area 19).
    Rounding(jadpo_std::Rounding),
    /// `json.read` or `json.write` (area 19, "Data formats"): the number
    /// of the type it reads or writes in the plan's JSON table
    /// ([`crate::Plan::json`]), whose codec is the wire's for that type.
    Json(u32),
    /// `prompts.render` (area 21): the prompt's place in the plan's
    /// prompts, and for each field its text writes, in the entry's order,
    /// the number of its type in the JSON table, whose codec writes a
    /// value's text.
    Prompt { entry: u32, fields: Vec<u32> },
    /// `batches.each` (area 12, chunk 6.4): its place in the plan's
    /// batches ([`crate::Plan::batches`]), and the sites the action works
    /// out as it starts the run, in the order the run saves them: each of
    /// `from:`'s query's arguments, then each value `each:` and
    /// `finished:` capture, then `key:`.
    Batch { number: u32, sites: Vec<u32> },
    /// A provider's operation (area 11, chunk 7.2c2): the fields of its
    /// output its code reads, the only ones decoded, and whether its
    /// `attempt` maps `timed_out:`.
    Provider(jadpo_std::provider::CallSite),
    /// A Matter cluster's command, write or read (area 11; chunk MT5):
    /// the call, and the statement that checks the caller may update the
    /// record its endpoint was read from.
    Matter(Box<jadpo_std::matter::MatterCall>),
    /// `ai.generate` (area 21, chunk 5.5v3): the prompt it renders, the
    /// type its answer is decoded into and that type's schema, and its
    /// options.
    Generate(Box<jadpo_std::ai::GenerateSite>),
    /// `ai.stream` (area 21, chunk 5.5v6): the prompt it renders and its
    /// options.
    Stream(Box<jadpo_std::ai::StreamSite>),
    /// `ai.embed` or `ai.embed_all` (area 21, chunk 5.5v4): the vector type
    /// each embedding is read as, its length, the model and the timeout.
    Embed(Box<jadpo_std::embed::EmbedSite>),
    /// `later.run` (area 12, "Running an action later"; chunk SC1): the
    /// event key its run is kept under, the JSON table's number of its
    /// key's type, when it has a key, and of each of its action's
    /// arguments' types, in order. `later.cancel` has no event, and its key
    /// is its one value.
    Later {
        event: Option<String>,
        key: Option<u32>,
        args: Vec<u32>,
    },
    /// Something a later area builds, as written up to its arguments or
    /// block: `query open_todos`, `Todo.update`.
    Written(String),
}

/// Where a `crypto` call's key comes from (area 19, chunk 10.3d). Either
/// way the executor passes one opaque key value, which the runtime turns
/// into the key ring the operation runs with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySource {
    /// `key: config.<name>`: the key setting's key, by the setting's
    /// number, as the program started with it.
    Setting(u32),
    /// `key: device.signing_key`: the key the field `name` of the value
    /// the site's receiver works out to holds, read as any field is. A
    /// record's key-type field holds one, kept sealed (area 19; chunk P9).
    Field { name: String },
    /// `key: made`: the key a `var` holds, read as any local is, which it
    /// has from `crypto.new_key` or a record's key-type field (chunk P9).
    Local,
}

/// A `batches.each` call as its site decodes it, before the plan numbers
/// the read and the store its run goes through (area 12, chunk 6.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BatchSite {
    /// `action catalogue.recount#1`.
    pub name: String,
    pub shape: String,
    /// The query `from:` calls, by its plan's number.
    pub query: Option<u32>,
    /// The actions `each:` and `finished:` call, by key.
    pub each: Option<(Key, jadpo_std::batch::BatchCall)>,
    pub finished: Option<(Key, jadpo_std::batch::BatchCall)>,
    pub captured: Vec<u32>,
    /// The type of each value in `captured`, then `key:`'s, which decide
    /// the run's tenant (chunk 6.4c).
    pub saved_types: Vec<TypeRef>,
    pub key_type: Option<TypeRef>,
    pub from_args: usize,
    pub key: Option<u32>,
    /// For a file helper's read (chunk 6.4b): its format and the JSON
    /// table's number of the row type, each row read as one.
    pub file: Option<(jadpo_std::batch::RowFormat, u32, TypeRef)>,
    /// For `batches.each` over a provider's list (chunk J2): the
    /// operation it asks for each page, and where its cursor goes.
    pub listed: Option<jadpo_std::batch::Listed>,
    /// For `json.read`'s file form, the members `items_at:` names; and for
    /// any read, `max_unpacked_size:`'s bytes (chunk 6.4b3).
    pub items_at: Vec<String>,
    pub max_unpacked: Option<u64>,
    /// For a read, the place in `captured` of `encoding:`'s value (chunk
    /// L2b).
    pub encoding: Option<u32>,
    /// For a file helper's write (chunk 6.4b2): what it writes, and where.
    pub write: Option<WriteSite>,
    /// The action or fixture starting it, by name.
    pub starter: String,
}

/// A file helper's write as its site decodes it (chunk 6.4b2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WriteSite {
    pub format: jadpo_std::batch::RowFormat,
    /// The `files` connection it writes to.
    pub store: String,
    /// The JSON table's number of the row type, and the type, whose
    /// fields' columns the plan reads.
    pub row: u32,
    pub row_ty: TypeRef,
    /// The places in `captured` of `name:` and `format:`.
    pub name: u32,
    pub csv_format: Option<u32>,
    pub each: jadpo_std::batch::BatchRow,
}

/// What the provider call at `call` needs besides its operation (area 11,
/// chunk 7.2c2): the fields of its answer its code reads, decoded lazily,
/// and whether its `attempt` maps `timed_out:`.
///
/// The fields read are known when the call's value, or its `attempt`'s, is
/// a variable's, and every read of that variable is a field of it
/// (`parcel.status`); any other use, returning it or passing it on, reads
/// it whole.
fn provider_site(types: &Types, body: &Body, call: SiteId) -> jadpo_std::provider::CallSite {
    let attempt = body
        .sites
        .iter()
        .enumerate()
        .find_map(|(at, site)| match &site.node {
            Node::Expr(Expr::Attempt {
                inner: Some(inner),
                arms,
            }) if *inner == call => Some((SiteId(at as u32), arms)),
            _ => None,
        });
    let timed_out = attempt.is_some_and(|(_, arms)| {
        arms.iter()
            .any(|arm| arm.named.as_deref() == Some("timed_out"))
    });
    let grant = attempt.is_some_and(|(_, arms)| {
        arms.iter().any(|arm| {
            matches!(
                arm.named.as_deref(),
                Some(jadpo_std::http::GRANT_MISSING | jadpo_std::http::GRANT_REVOKED_CONDITION)
            )
        })
    });
    let held = attempt.map_or(call, |(at, _)| at);
    let local = body.sites.iter().find_map(|site| match &site.node {
        Node::Stmt(jadpo_graph::body::Stmt::Var {
            local: Some(local),
            value: Some(value),
        }) if *value == held => Some(*local),
        _ => None,
    });
    let reads = local.and_then(|local| {
        let uses: Vec<u32> = body
            .sites
            .iter()
            .enumerate()
            .filter(
                |(_, site)| matches!(&site.node, Node::Expr(Expr::Local(used)) if *used == local),
            )
            .map(|(at, _)| at as u32)
            .collect();
        let mut fields: Vec<String> = Vec::new();
        for used in uses {
            let field = body.sites.iter().find_map(|site| match &site.node {
                Node::Expr(Expr::Field { receiver, field }) if receiver.0 == used => Some(field),
                _ => None,
            })?;
            let name = types.field_name(field).to_string();
            if !fields.contains(&name) {
                fields.push(name);
            }
        }
        Some(fields)
    });
    jadpo_std::provider::CallSite {
        reads,
        timed_out,
        grant,
        ..Default::default()
    }
}

/// The path from the inline parameter `item` to the value at `site`: the
/// item itself, or a field inside it, `row.sku` being `["sku"]`; `None`
/// for anything else.
/// The one field of `ty`, an operation's input, that holds a
/// `PageCursor`, by name (chunk J2): where a run walking a provider's list
/// puts the cursor the page before gave.
fn cursor_field(types: &Types, ty: &TypeRef) -> Option<String> {
    let TypeRef::Node(key) = ty else {
        return None;
    };
    let graph = types.graph();
    let id = graph.find(key)?;
    let cursors: Vec<String> = graph
        .fields(id)
        .into_iter()
        .filter_map(|field| {
            let node = graph.node(field);
            let jadpo_graph::Detail::Field { ty, .. } = &node.detail else {
                return None;
            };
            matches!(types.chain(ty), Some((jadpo_std::Builtin::PageCursor, _)))
                .then(|| types.field_name(&node.key).to_string())
        })
        .collect();
    match cursors.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

fn item_path(types: &Types, body: &Body, site: SiteId, item: LocalId) -> Option<Vec<String>> {
    match &body.site(site).node {
        Node::Expr(Expr::Local(local)) if *local == item => Some(Vec::new()),
        Node::Expr(Expr::Field { receiver, field }) => {
            let mut path = item_path(types, body, *receiver, item)?;
            path.push(types.field_name(field).to_string());
            Some(path)
        }
        _ => None,
    }
}

/// One field given to a build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    /// Its place in the shape; `None` for a field the shape hasn't, which
    /// the checker rules out.
    pub slot: Option<u32>,
    /// Its own name, for the rule a construction reports as broken.
    pub name: String,
    pub validator: ValidatorId,
}

/// The failure an `attempt`'s arm raises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raise {
    pub failure: FailureId,
    pub slots: Vec<Option<u32>>,
    /// The place among the failure's fields of its `problem:
    /// DecodeProblem`, which receives `json.read`'s first problem when the
    /// arm maps `mismatch` (area 19, "Data formats").
    pub problem: Option<u32>,
}

/// What a value `match` arm's pattern compares with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArmPattern {
    /// A pattern that needs nothing decoded.
    Other,
    /// `Enum.variant`, by the names a value holds.
    Variant { ty: String, name: String },
    /// A literal, decoded as the subject's type holds it.
    Literal(Option<ConstId>),
}

/// Decodes a body's sites, adding constants and type plans as it goes.
/// A prompt's place in the plan's prompts, and the type of each field its
/// text writes, in its entry's order (area 21).
pub(crate) type PromptFields = (u32, Vec<TypeRef>);

pub(crate) struct Decoder<'a> {
    pub types: &'a mut Types,
    pub constants: &'a mut Vec<Constant>,
    /// The number of the callable with each key.
    pub callable: &'a dyn Fn(&Key) -> Option<u32>,
    /// The number of each query's plan, by its key.
    pub query: &'a dyn Fn(&Key) -> Option<u32>,
    /// The number of each entity's plan, by its key.
    pub entity: &'a dyn Fn(&Key) -> Option<u32>,
    /// An audited entity's `history` plan's number, by the entity's key.
    pub history: &'a dyn Fn(&Key) -> Option<u32>,
    /// A person entity's `export` plan's number, by the entity's key.
    pub export: &'a dyn Fn(&Key) -> Option<u32>,
    pub upload: &'a dyn Fn(&Key, &str) -> Option<u32>,
    /// The number of the plan of the write at each site of this body.
    pub write: &'a dyn Fn(u32) -> Option<u32>,
    /// The number of each setting, by its key (area 10).
    pub setting: &'a dyn Fn(&Key) -> Option<u32>,
    /// The number of each flag, by its key (area 16).
    pub flag: &'a dyn Fn(&Key) -> Option<u32>,
    /// The types `json.read` reads and `json.write` writes, numbered as
    /// they are met (area 19, "Data formats").
    pub json: &'a mut Vec<TypeRef>,
    /// Each prompt's place in the plan's prompts, by its name, and the type
    /// of each field its text writes (area 21).
    pub prompt: &'a dyn Fn(&str) -> Option<PromptFields>,
    /// The JSON Schema a model is asked to answer a type in, and whether
    /// the type's JSON is an object (area 21, "Typed output"; chunk
    /// 5.5v3); `None` for one built on `Text`.
    pub schema: &'a dyn Fn(&TypeRef) -> Option<(String, bool)>,
    /// The callable whose body this is, and the program's `batches.each`
    /// calls so far, which its own are added to (area 12).
    pub starter: &'a Key,
    pub batches: &'a mut Vec<BatchSite>,
    /// The operation a provider call's site calls, by its connection's
    /// and its own name: by its number in the plan's provider operations,
    /// or its place among its package's (chunk 8.1d2).
    pub called: &'a dyn Fn(&str, &str) -> jadpo_std::provider::Called,
    /// The statement that checks the caller may update a record of the
    /// entity named, with the store it runs in, as this body's grants
    /// decide: the entity's own, or its action's line (area 9, "Commands
    /// to a Matter device"; chunk MT5).
    pub matter_gate: &'a dyn Fn(&str) -> Option<(String, jadpo_std::policy::Gated)>,
}

impl Decoder<'_> {
    fn constant(&mut self, constant: Option<Constant>) -> Option<ConstId> {
        let constant = constant?;
        let id = ConstId(self.constants.len() as u32);
        self.constants.push(constant);
        Some(id)
    }

    /// The number of `ty` in the JSON table, numbering it when it is new.
    fn json_type(&mut self, ty: TypeRef) -> Decoded {
        let at = match self.json.iter().position(|known| *known == ty) {
            Some(at) => at,
            None => {
                self.json.push(ty);
                self.json.len() - 1
            }
        };
        Decoded::Json(at as u32)
    }

    /// `batches.each(from:, each:, finished:, key:)`, or a file helper's
    /// read (`csv.read(file, as:, each:, finished:, key:)`, chunk 6.4b) or
    /// write (`csv.write(store, name:, format:, from:, each:, finished:,
    /// key:)`, chunk 6.4b2): what its run saves and calls, added to the
    /// program's batches.
    fn batch(
        &mut self,
        body: &Body,
        args: &[Option<SiteId>],
        op: jadpo_std::batch::BatchOp,
    ) -> Decoded {
        use jadpo_std::batch::{BatchArg, BatchCall, BatchOp};
        let read = match op {
            BatchOp::Read(format) => Some(format),
            _ => None,
        };
        let write = match op {
            BatchOp::Write(format) => Some(format),
            _ => None,
        };
        let (from_at, each_at, finished_at) = jadpo_check::types::run_places(op);
        let node = |site: Option<SiteId>| site.map(|site| (site, body.site(site)));
        let mut sites: Vec<u32> = Vec::new();
        let mut captured: Vec<u32> = Vec::new();
        let mut saved_types: Vec<TypeRef> = Vec::new();
        let mut shape = String::new();
        let mut query = None;
        let mut query_key: Option<Key> = None;
        if let Some((_, from)) = node(from_at.and_then(|at| args.get(at).copied().flatten()))
            && let Node::Expr(Expr::Call {
                callee: Callee::Query(key),
                args: given,
                ..
            }) = &from.node
        {
            query = (self.query)(key);
            query_key = Some(key.clone());
            shape.push_str(&format!("from {}(", key.as_str()));
            for arg in given.iter().flatten() {
                let ty = body.site(*arg).ty.clone();
                shape.push_str(&format!("{},", ty.canonical()));
                if let Decoded::Json(number) = self.json_type(ty.clone()) {
                    captured.push(number);
                    saved_types.push(ty);
                    sites.push(arg.0);
                }
            }
            shape.push(')');
        }
        // A provider's list operation, walked by `page.next` (chunk J2),
        // `batches.each`'s or a writer's (chunk J4): its input saved with
        // the run, and each page asked for with the cursor the page before
        // gave in the input's `PageCursor` field.
        let mut listed: Option<jadpo_std::batch::Listed> = None;
        if op.walks_from()
            && let Some((_, from)) = node(from_at.and_then(|at| args.get(at).copied().flatten()))
            && let Node::Expr(Expr::Call {
                callee:
                    Callee::Provider {
                        connection,
                        operation,
                    },
                args: given,
                ..
            }) = &from.node
        {
            query_key = None;
            shape.push_str(&format!("from {connection}.{operation}("));
            let mut cursor = Vec::new();
            for arg in given.iter().flatten() {
                let ty = body.site(*arg).ty.clone();
                shape.push_str(&format!("{},", ty.canonical()));
                cursor = cursor_field(self.types, &ty).into_iter().collect();
                if let Decoded::Json(number) = self.json_type(ty.clone()) {
                    captured.push(number);
                    saved_types.push(ty);
                    sites.push(arg.0);
                }
            }
            shape.push(')');
            // Its page's item type, `T` of `Page<T>`, which a calling
            // item's copy is kept in (chunk J6).
            let item = match &from.ty {
                TypeRef::Std(name, of) if name == "Page" && of.len() == 1 => {
                    of.first().and_then(|ty| match self.json_type(ty.clone()) {
                        Decoded::Json(number) => Some(number),
                        _ => None,
                    })
                }
                _ => None,
            };
            listed = Some(jadpo_std::batch::Listed {
                called: (self.called)(connection, operation),
                operation: format!("{connection}.{operation}"),
                cursor,
                item,
            });
        }
        // A file helper's file, saved with the run first.
        if let Some(format) = read
            && let Some((at, file)) = node(args.first().copied().flatten())
        {
            let ty = file.ty.clone();
            shape.push_str(&format!("{}.read {},", format.namespace(), ty.canonical()));
            if let Decoded::Json(number) = self.json_type(ty.clone()) {
                captured.push(number);
                saved_types.push(ty);
                sites.push(at.0);
            }
        }
        let from_args = captured.len();
        // A reader's `encoding:`, saved next, as a writer's `format:` is
        // (chunk L2b).
        let mut encoding = None;
        if read.is_some()
            && let Some((site, held)) =
                node(args.get(jadpo_std::batch::ENCODING).copied().flatten())
        {
            shape.push_str(&format!(" encoding {}", held.ty.canonical()));
            if let Decoded::Json(number) = self.json_type(held.ty.clone()) {
                encoding = Some(captured.len() as u32);
                captured.push(number);
                saved_types.push(held.ty.clone());
                sites.push(site.0);
            }
        }
        // A writer's store, and its `name:` and `format:`, saved next.
        let mut written_to: Option<(String, u32, Option<u32>)> = None;
        if let Some(format) = write {
            let store = match node(args.first().copied().flatten()) {
                Some((_, site)) => match &site.node {
                    Node::Expr(Expr::Literal(jadpo_std::Literal::Text(name))) => name.clone(),
                    _ => String::new(),
                },
                None => String::new(),
            };
            shape.push_str(&format!("{}.write {store}", format.namespace()));
            let mut places: Vec<Option<u32>> = Vec::new();
            for at in [1, 2] {
                let Some((site, held)) = node(args.get(at).copied().flatten()) else {
                    places.push(None);
                    continue;
                };
                shape.push_str(&format!(" {}", held.ty.canonical()));
                match self.json_type(held.ty.clone()) {
                    Decoded::Json(number) => {
                        places.push(Some(captured.len() as u32));
                        captured.push(number);
                        saved_types.push(held.ty.clone());
                        sites.push(site.0);
                    }
                    _ => places.push(None),
                }
            }
            if let Some(Some(name)) = places.first().copied() {
                written_to = Some((store, name, places.get(1).copied().flatten()));
            }
        }
        // Where `each:` and the rest sit: after a file helper's file and
        // `as:`, or a writer's store, `name:` and `format:`.
        let calls = each_at;
        let called = |at: Option<SiteId>,
                      word: &str,
                      this: &mut Decoder<'_>,
                      sites: &mut Vec<u32>,
                      captured: &mut Vec<u32>,
                      saved_types: &mut Vec<TypeRef>,
                      shape: &mut String|
         -> Option<(Key, BatchCall)> {
            let (_, inline) = node(at)?;
            let Node::Expr(Expr::Inline {
                params,
                body: inner,
            }) = &inline.node
            else {
                return None;
            };
            let item = *params.first()?;
            let (_, call) = node(*inner)?;
            let Node::Expr(Expr::Call {
                callee: Callee::Action(key),
                args: given,
                ..
            }) = &call.node
            else {
                return None;
            };
            let callable = (this.callable)(key)?;
            shape.push_str(&format!(" {word} {}(", key.as_str()));
            let mut out = Vec::new();
            for arg in given.iter().flatten() {
                if let Some(path) = item_path(this.types, body, *arg, item) {
                    let fields: String = path.iter().map(|field| format!(".{field}")).collect();
                    shape.push_str(&format!("item{fields},"));
                    out.push(BatchArg::Item(path));
                    continue;
                }
                let ty = body.site(*arg).ty.clone();
                shape.push_str(&format!("{},", ty.canonical()));
                let Decoded::Json(number) = this.json_type(ty.clone()) else {
                    return None;
                };
                out.push(BatchArg::Captured(captured.len() as u32));
                captured.push(number);
                saved_types.push(ty);
                sites.push(arg.0);
            }
            shape.push(')');
            Some((
                key.clone(),
                BatchCall {
                    callable,
                    args: out,
                    // Whether it makes outside calls is the project's,
                    // filled in as the plan is made.
                    calls: false,
                },
            ))
        };
        // `json.read`'s `items_at:` and any read's `max_unpacked_size:`,
        // both written out, the plan's rather than saved (chunk 6.4b3).
        // Where the list sits is part of the run's shape: a position in
        // one list means nothing in another.
        let written = |at: usize| match node(args.get(at).copied().flatten()) {
            Some((
                _,
                Site {
                    node: Node::Expr(Expr::Literal(jadpo_std::Literal::Text(text))),
                    ..
                },
            )) => Some(text.clone()),
            _ => None,
        };
        let (items_at, max_unpacked) = match read {
            Some(_) => (
                written(jadpo_std::batch::ITEMS_AT)
                    .map(|path| path.split('.').map(str::to_string).collect::<Vec<_>>())
                    .unwrap_or_default(),
                written(jadpo_std::batch::MAX_UNPACKED_SIZE)
                    .and_then(|size| jadpo_std::files::size(&size)),
            ),
            None => (Vec::new(), None),
        };
        if !items_at.is_empty() {
            shape.push_str(&format!(" items_at {}", items_at.join(".")));
        }
        // A file helper's row type: what `each:`'s item is.
        let row_read = read.and_then(|format| {
            let (_, inline) = node(args.get(calls).copied().flatten())?;
            let Node::Expr(Expr::Inline { params, .. }) = &inline.node else {
                return None;
            };
            let local = body.locals.get(params.first()?.0 as usize)?;
            let ty = local.ty.clone();
            shape.push_str(&format!(" as {}", ty.canonical()));
            match self.json_type(ty.clone()) {
                Decoded::Json(number) => Some((format, number, ty)),
                _ => None,
            }
        });
        // A writer's row: the inline function's body in this callable's
        // body, each local of it the body reads saved with the run.
        let row = match (write, node(args.get(each_at).copied().flatten())) {
            (
                Some(format),
                Some((
                    _,
                    Site {
                        node:
                            Node::Expr(Expr::Inline {
                                params,
                                body: Some(inner),
                            }),
                        ..
                    },
                )),
            ) => {
                let row_ty = body.site(*inner).ty.clone();
                shape.push_str(&format!(" each {}(", row_ty.canonical()));
                let mut locals = Vec::new();
                let mut whole = true;
                for (local, at) in
                    body.outer_reads(args.get(each_at).copied().flatten().unwrap_or(*inner))
                {
                    let ty = body.site(at).ty.clone();
                    shape.push_str(&format!("{},", ty.canonical()));
                    match self.json_type(ty.clone()) {
                        Decoded::Json(number) => {
                            locals.push((local.0, captured.len() as u32));
                            captured.push(number);
                            saved_types.push(ty);
                            sites.push(at.0);
                        }
                        _ => whole = false,
                    }
                }
                shape.push(')');
                let number = match self.json_type(row_ty.clone()) {
                    Decoded::Json(number) => Some(number),
                    _ => None,
                };
                match (number, params.first(), (self.callable)(self.starter), whole) {
                    (Some(number), Some(item), Some(callable), true) => Some((
                        format,
                        number,
                        row_ty,
                        jadpo_std::batch::BatchRow {
                            callable,
                            body: inner.0,
                            item: item.0,
                            locals,
                        },
                    )),
                    _ => None,
                }
            }
            _ => None,
        };
        let each = if write.is_some() {
            None
        } else {
            called(
                args.get(calls).copied().flatten(),
                "each",
                self,
                &mut sites,
                &mut captured,
                &mut saved_types,
                &mut shape,
            )
        };
        let finished = called(
            args.get(finished_at).copied().flatten(),
            "finished",
            self,
            &mut sites,
            &mut captured,
            &mut saved_types,
            &mut shape,
        );
        let key_type =
            node(args.get(finished_at + 1).copied().flatten()).map(|(_, site)| site.ty.clone());
        let key = match node(args.get(finished_at + 1).copied().flatten()) {
            Some((at, site)) => {
                shape.push_str(&format!(" key {}", site.ty.canonical()));
                sites.push(at.0);
                match self.json_type(site.ty.clone()) {
                    Decoded::Json(number) => Some(number),
                    _ => None,
                }
            }
            None => None,
        };
        // Named by what the call is, in identity keys that survive a
        // rename (chunk 6.8): the action starting it, the query `from:`
        // walks and the action `each:` runs, so adding or moving another
        // call leaves its name as it was. Only a second call of the same
        // three in one action is told apart by its place among them.
        let mut name = self.starter.as_str().to_string();
        if let Some(query) = query_key {
            name.push_str(&format!(" from {}", query.as_str()));
        }
        if let Some(listed) = &listed {
            name.push_str(&format!(" lists {}", listed.operation));
        }
        if let Some((format, _, row)) = &row_read {
            name.push_str(&format!(
                " reads {} {}",
                format.namespace(),
                row.canonical()
            ));
        }
        if let Some((action, _)) = &each {
            name.push_str(&format!(" each {}", action.as_str()));
        }
        if let Some((format, _, row_ty, _)) = &row {
            name.push_str(&format!(
                " writes {} {}",
                format.namespace(),
                row_ty.canonical()
            ));
        }
        let write = match (row, written_to) {
            (Some((format, row, row_ty, each)), Some((store, name, csv_format))) => {
                Some(WriteSite {
                    format,
                    store,
                    row,
                    row_ty,
                    name,
                    csv_format,
                    each,
                })
            }
            _ => None,
        };
        let alike = self
            .batches
            .iter()
            .filter(|batch| batch.name == name || batch.name.starts_with(&format!("{name} #")))
            .count();
        if alike > 0 {
            name.push_str(&format!(" #{}", alike + 1));
        }
        let number = self.batches.len() as u32;
        self.batches.push(BatchSite {
            name,
            shape,
            query,
            each,
            finished,
            captured,
            saved_types,
            key_type,
            from_args,
            key,
            file: row_read,
            listed,
            items_at,
            max_unpacked,
            encoding,
            write,
            starter: self.starter.name().to_string(),
        });
        Decoded::Batch { number, sites }
    }

    fn slots(
        &mut self,
        failure: Option<FailureId>,
        fields: &[(Key, jadpo_graph::body::SiteId)],
    ) -> Vec<Option<u32>> {
        let plan = failure.and_then(|id| self.types.failure(id));
        fields
            .iter()
            .map(|(key, _)| plan.and_then(|plan| plan.slot(key.as_str())))
            .collect()
    }

    /// Every site of `body` (in the file whose text is `text`), decoded.
    pub fn body(&mut self, body: &Body, text: &str) -> Vec<SitePlan> {
        let keys = key_sites(body);
        body.sites
            .iter()
            .enumerate()
            .map(|(index, site)| SitePlan {
                anchor: anchor(self.types, body, site, text),
                decoded: if keys.contains(&(index as u32)) {
                    Decoded::Key(self.key(site))
                } else {
                    self.site(body, index as u32, site, text)
                },
            })
            .collect()
    }

    /// Where the key a `crypto` call's `key:` is given comes from: a key
    /// setting, or a field whose type is a key type.
    fn key(&self, site: &Site) -> Option<KeySource> {
        match &site.node {
            Node::Expr(Expr::Config { field }) => (self.setting)(field).map(KeySource::Setting),
            Node::Expr(Expr::Field { field, .. })
                if self
                    .types
                    .chain(&site.ty)
                    .is_some_and(|(builtin, _)| builtin.is_key()) =>
            {
                Some(KeySource::Field {
                    name: self.types.field_name(field).to_string(),
                })
            }
            Node::Expr(Expr::Local(_))
                if self
                    .types
                    .chain(&site.ty)
                    .is_some_and(|(builtin, _)| builtin.is_key()) =>
            {
                Some(KeySource::Local)
            }
            _ => None,
        }
    }

    fn site(&mut self, body: &Body, index: u32, site: &Site, text: &str) -> Decoded {
        match &site.node {
            Node::Expr(Expr::Literal(literal)) => {
                let constant = self.types.literal(literal, &site.ty);
                Decoded::Constant(self.constant(constant))
            }
            Node::Expr(Expr::Call {
                callee,
                fallible,
                args,
            }) => match callee {
                Callee::Function(key)
                | Callee::Action(key)
                | Callee::Fixture(key)
                | Callee::LibraryFunction(key)
                | Callee::PackageAction { action: key, .. } => {
                    Decoded::Callable((self.callable)(key))
                }
                // A test's run of a schedule calls the action it runs (area
                // 13; chunk 6.2c).
                Callee::Schedule { action, .. } => Decoded::Callable((self.callable)(action)),
                Callee::Construct(ty) => Decoded::Construct {
                    validator: self.types.validator_id(ty),
                    fallible: matches!(fallible, Fallible::Construction { .. }),
                    set: self.types.is_set(ty),
                },
                // `text.parse` gives the type `as:` names, whose rules are
                // checked once the text is read (area 19).
                Callee::Std(jadpo_std::Op::TextParse) => Decoded::Construct {
                    validator: self.types.validator_id(&site.ty),
                    fallible: matches!(fallible, Fallible::Construction { .. }),
                    set: false,
                },
                // JSON in memory (area 19): the type read, which is the
                // call's, or the type of the value written.
                Callee::Std(jadpo_std::Op::JsonRead) => self.json_type(site.ty.clone()),
                // A token's own claims, read as the type `as:` names, the
                // call's (chunk 5.5r4).
                Callee::Std(jadpo_std::Op::CryptoVerifyJwt)
                    if args.get(4).copied().flatten().is_some() =>
                {
                    self.json_type(site.ty.clone())
                }
                Callee::Std(jadpo_std::Op::JsonWrite) => {
                    let written = args
                        .first()
                        .copied()
                        .flatten()
                        .and_then(|arg| body.sites.get(arg.0 as usize))
                        .map_or(TypeRef::None, |arg| arg.ty.clone());
                    self.json_type(written)
                }
                Callee::Prompt(key) => match (self.prompt)(key) {
                    Some((entry, fields)) => Decoded::Prompt {
                        entry,
                        fields: fields
                            .into_iter()
                            .map(|ty| match self.json_type(ty) {
                                Decoded::Json(number) => number,
                                _ => 0,
                            })
                            .collect(),
                    },
                    None => Decoded::Nothing,
                },
                Callee::Generate {
                    prompt,
                    model,
                    max_output,
                    timeout_ms,
                    attempts,
                } => match (self.prompt)(prompt) {
                    Some((entry, fields)) => {
                        let fields = fields
                            .into_iter()
                            .map(|ty| match self.json_type(ty) {
                                Decoded::Json(number) => number,
                                _ => 0,
                            })
                            .collect();
                        let answer = match self.json_type(site.ty.clone()) {
                            Decoded::Json(number) => number,
                            _ => 0,
                        };
                        let schema = (self.schema)(&site.ty);
                        Decoded::Generate(Box::new(jadpo_std::ai::GenerateSite {
                            prompt: prompt.clone(),
                            entry,
                            fields,
                            answer,
                            object: schema.as_ref().is_some_and(|(_, object)| *object),
                            schema: schema.map(|(schema, _)| schema),
                            model: model.clone(),
                            max_output: *max_output,
                            timeout_ms: *timeout_ms,
                            attempts: *attempts,
                        }))
                    }
                    None => Decoded::Nothing,
                },
                Callee::Stream {
                    prompt,
                    model,
                    max_output,
                    timeout_ms,
                } => match (self.prompt)(prompt) {
                    Some((entry, fields)) => Decoded::Stream(Box::new(jadpo_std::ai::StreamSite {
                        prompt: prompt.clone(),
                        entry,
                        fields: fields
                            .into_iter()
                            .map(|ty| match self.json_type(ty) {
                                Decoded::Json(number) => number,
                                _ => 0,
                            })
                            .collect(),
                        model: model.clone(),
                        max_output: *max_output,
                        timeout_ms: *timeout_ms,
                    })),
                    None => Decoded::Nothing,
                },
                // A model asked for embeddings (chunk 5.5v4): each read as
                // the vector type, the call's own or its list's item.
                Callee::Embed {
                    model,
                    timeout_ms,
                    all,
                    dimensions,
                } => {
                    let vector = match &site.ty {
                        TypeRef::List(item) if *all => (**item).clone(),
                        other => other.clone(),
                    };
                    match self.json_type(vector) {
                        Decoded::Json(number) => {
                            Decoded::Embed(Box::new(jadpo_std::embed::EmbedSite {
                                vector: number,
                                dimensions: *dimensions,
                                model: model.clone(),
                                timeout_ms: *timeout_ms,
                                all: *all,
                            }))
                        }
                        _ => Decoded::Nothing,
                    }
                }
                // A model's scripted answer, a value of its call's type,
                // written as the model would send it (chunk 5.5v3).
                Callee::AiFake {
                    answer: jadpo_graph::body::AiFakeAnswer::Value,
                    ..
                } => {
                    let written = args
                        .first()
                        .copied()
                        .flatten()
                        .and_then(|arg| body.sites.get(arg.0 as usize))
                        .map_or(TypeRef::None, |arg| arg.ty.clone());
                    self.json_type(written)
                }
                Callee::Query(key) => Decoded::Query((self.query)(key)),
                // A lookup runs as a query does (chunk 10.13b).
                Callee::Entity { entity, operation }
                    if jadpo_std::read::lookup_field(operation).is_some() =>
                {
                    let field = jadpo_std::read::lookup_field(operation).unwrap_or_default();
                    Decoded::Query((self.query)(&crate::queries::lookup_key(
                        self.types.name(entity),
                        field,
                    )))
                }
                // An invitation's redeem runs as a query does (chunk F3).
                Callee::Entity { entity, operation }
                    if operation == jadpo_check::policy::invitations::REDEEM =>
                {
                    Decoded::Query((self.query)(&crate::queries::redeem_key(
                        self.types.name(entity),
                    )))
                }
                Callee::Entity { entity, operation } if operation == "get" => {
                    Decoded::Get((self.entity)(entity))
                }
                Callee::Entity { entity, operation } if operation == jadpo_std::audit::HISTORY => {
                    Decoded::History((self.history)(entity))
                }
                Callee::Entity { entity, operation } if operation == "export" => {
                    Decoded::Export((self.export)(entity))
                }
                Callee::Entity { entity, operation }
                    if jadpo_std::files::upload_field(operation).is_some() =>
                {
                    Decoded::Upload((self.upload)(
                        entity,
                        jadpo_std::files::upload_field(operation).unwrap_or_default(),
                    ))
                }
                Callee::Entity { entity, operation } => {
                    Decoded::Written(format!("{}.{operation}", self.types.name(entity)))
                }
                Callee::Batch(op) if op.starts() => self.batch(body, args, *op),
                Callee::Later { action, keyed } => {
                    let mut number = |site: Option<SiteId>| {
                        site.and_then(|site| match self.json_type(body.site(site).ty.clone()) {
                            Decoded::Json(number) => Some(number),
                            _ => None,
                        })
                    };
                    match action {
                        Some(action) => Decoded::Later {
                            event: Some(jadpo_check::later::event(action)),
                            key: keyed
                                .then(|| number(args.get(1).copied().flatten()))
                                .flatten(),
                            args: args
                                .iter()
                                .skip(if *keyed { 2 } else { 1 })
                                .map(|site| number(*site).unwrap_or(u32::MAX))
                                .collect(),
                        },
                        None => Decoded::Later {
                            event: None,
                            key: number(args.first().copied().flatten()),
                            args: Vec::new(),
                        },
                    }
                }
                Callee::Provider {
                    connection,
                    operation,
                } => Decoded::Provider(jadpo_std::provider::CallSite {
                    called: (self.called)(connection, operation),
                    ..provider_site(self.types, body, SiteId(index))
                }),
                Callee::MatterCall { connection, call } => {
                    Decoded::Matter(Box::new(jadpo_std::matter::MatterCall {
                        connection: connection.clone(),
                        call: (**call).clone(),
                        gate: call
                            .subject
                            .as_deref()
                            .and_then(|entity| (self.matter_gate)(entity)),
                    }))
                }
                Callee::Std(_)
                | Callee::Object(_)
                | Callee::Variant(_)
                | Callee::Caller(_)
                | Callee::Session(_)
                | Callee::Webhooks { .. }
                | Callee::Batch(_)
                | Callee::Files { .. }
                | Callee::Matter { .. }
                | Callee::Pdf { .. }
                | Callee::Fake { .. }
                | Callee::GrantDisconnect { .. }
                | Callee::FakeGrant { .. }
                | Callee::AiFake { .. }
                | Callee::AiRequests { .. }
                | Callee::OperationRequests { .. }
                | Callee::FixtureFile { .. }
                | Callee::AdvanceClock
                | Callee::SocketSend
                | Callee::SocketClose
                | Callee::SocketReceived
                | Callee::ChannelSend { .. }
                | Callee::ChannelSent { .. }
                | Callee::Translation(_)
                | Callee::Escape
                | Callee::Telemetry(_)
                | Callee::Unknown => Decoded::Nothing,
            },
            Node::Expr(Expr::Build {
                callee: Callee::Object(key) | Callee::Variant(key),
                fields,
                fallible,
            }) => {
                // A standard object type (area 19) has no declaration: its
                // shape is its data entry's fields, found by name.
                let standard = self.types.standard_object_shape(key);
                let shape = standard.or_else(|| self.types.shape_id(key));
                let given = fields
                    .iter()
                    .map(|(field, _)| Given {
                        slot: shape.and_then(|id| self.types.shape(id)).and_then(|plan| {
                            if standard.is_some() {
                                plan.slot_named(self.types.field_name(field))
                            } else {
                                plan.slot(field.as_str())
                            }
                        }),
                        name: self.types.field_name(field).to_string(),
                        validator: self.types.validator_id(&TypeRef::Field(field.clone())),
                    })
                    .collect();
                // A standard object's rules across its parts are its data
                // entry's (area 19, chunk 5.5t2).
                let object = if standard.is_some() {
                    TypeRef::Std(key.name().to_string(), Vec::new())
                } else {
                    TypeRef::Node(key.clone())
                };
                let across = (key.kind() == Some(jadpo_graph::Kind::Type)
                    && !self.types.across(&object).is_empty())
                .then(|| {
                    let breaks = matches!(fallible, Fallible::Construction { named, .. } if !named.is_empty());
                    (self.types.validator_id(&object), breaks)
                });
                Decoded::Build {
                    shape,
                    fields: given,
                    fallible: matches!(fallible, Fallible::Construction { rules, .. } if !rules.is_empty()),
                    across,
                }
            }
            Node::Expr(Expr::Write { conflicts, .. }) => Decoded::Write {
                plan: (self.write)(index),
                arms: conflicts
                    .iter()
                    .map(|arm| {
                        let failure = self.types.failure_id(&arm.failure)?;
                        Some(Raise {
                            failure,
                            slots: self.slots(Some(failure), &arm.fields),
                            problem: None,
                        })
                    })
                    .collect(),
            },
            Node::Expr(Expr::List { .. }) => Decoded::List {
                set: self.types.is_set(&site.ty),
                map: self.types.is_map(&site.ty),
                validator: self.types.validator_id(&site.ty),
            },
            Node::Expr(Expr::Map { .. }) => Decoded::Map {
                validator: self.types.validator_id(&site.ty),
            },
            Node::Expr(Expr::Field { field, .. }) => Decoded::Field {
                name: self.types.field_name(field).to_string(),
            },
            Node::Expr(Expr::Reject {
                failure: Some(key),
                fields,
            }) => {
                let failure = self.types.failure_id(key);
                Decoded::Reject {
                    failure,
                    slots: self.slots(failure, fields),
                }
            }
            Node::Expr(Expr::Attempt { arms, .. }) => Decoded::Attempt {
                arms: arms
                    .iter()
                    .map(|arm| {
                        let failure = self.types.failure_id(&arm.failure)?;
                        let problem = arm.problem.as_ref().and_then(|field| {
                            self.types
                                .failure(failure)
                                .and_then(|plan| plan.slot(field.as_str()))
                        });
                        Some(Raise {
                            failure,
                            slots: self.slots(Some(failure), &arm.fields),
                            problem,
                        })
                    })
                    .collect(),
            },
            Node::Expr(Expr::Match {
                subject,
                outcome: false,
                arms,
            }) => {
                let ty = subject
                    .and_then(|subject| body.sites.get(subject.0 as usize))
                    .map_or(TypeRef::None, |subject| subject.ty.clone());
                Decoded::Match {
                    arms: arms
                        .iter()
                        .map(|arm| match &arm.pattern {
                            Pattern::Variant(key) => match self.types.shape_plan(key) {
                                Some(shape) => ArmPattern::Variant {
                                    ty: shape.ty,
                                    name: shape.variant.map(|v| v.name).unwrap_or_default(),
                                },
                                None => ArmPattern::Other,
                            },
                            Pattern::Literal(literal) => {
                                let constant = self.types.literal(literal, &ty);
                                ArmPattern::Literal(self.constant(constant))
                            }
                            _ => ArmPattern::Other,
                        })
                        .collect(),
                }
            }
            Node::Stmt(Stmt::Assert {
                fails: Some(TypeRef::Node(expected)),
                ..
            }) => Decoded::AssertFails {
                expected: self.types.name(expected).to_string(),
            },
            Node::Expr(Expr::Made { distinct }) => match self.json_type(site.ty.clone()) {
                Decoded::Json(json) => Decoded::Made {
                    json,
                    distinct: *distinct,
                },
                _ => Decoded::Nothing,
            },
            Node::Expr(Expr::Emitted { event, fields }) => Decoded::Emitted {
                key: event.as_str().to_string(),
                event: self.types.name(event).to_string(),
                fields: fields
                    .iter()
                    .map(|(field, _)| self.types.field_name(field).to_string())
                    .collect(),
            },
            Node::Expr(Expr::Config { field }) => Decoded::Config((self.setting)(field)),
            Node::Expr(Expr::Flag { flag, .. }) => Decoded::Flag((self.flag)(flag)),
            // An amount scaled by a number rounds by its type's `rounding:`,
            // `half_even` when it declares none (area 19).
            Node::Expr(Expr::Binary {
                op: BinaryOp::Multiply | BinaryOp::Divide,
                lhs,
                ..
            }) => {
                let rounding = body
                    .sites
                    .get(lhs.0 as usize)
                    .and_then(|lhs| self.types.chain(&lhs.ty))
                    .filter(|(builtin, _)| *builtin == jadpo_std::Builtin::Money)
                    .and_then(|(_, rules)| rules.iter().find_map(|rules| rules.rounding));
                match rounding {
                    Some(rounding) => Decoded::Rounding(rounding),
                    None => Decoded::Nothing,
                }
            }
            // A constant runs its own body, which gives its value.
            Node::Expr(Expr::Constant { constant }) => Decoded::Callable((self.callable)(constant)),
            Node::Expr(Expr::Unchecked) => Decoded::Written(written(site, text)),
            _ => Decoded::Nothing,
        }
    }
}

/// The sites of `body` given as a standard operation's key, its
/// parameter of a key type (area 19): each `crypto` call's `key:`.
fn key_sites(body: &Body) -> Vec<u32> {
    body.sites
        .iter()
        .filter_map(|site| match &site.node {
            Node::Expr(Expr::Call {
                callee: Callee::Std(op),
                args,
                ..
            }) => Some(
                op.operation()
                    .params
                    .iter()
                    .zip(args)
                    .filter_map(|(param, arg)| match param.kind {
                        jadpo_std::Kind::Builtin(builtin) if builtin.is_key() => {
                            arg.map(|arg| arg.0)
                        }
                        _ => None,
                    }),
            ),
            _ => None,
        })
        .flatten()
        .collect()
}

/// What a site is written as, up to its arguments or its block: what a
/// fault for something not built yet names (`Todo.update`).
fn written(site: &Site, text: &str) -> String {
    let source = text
        .get(site.start as usize..site.end as usize)
        .unwrap_or_default();
    let line = source.lines().next().unwrap_or_default();
    let end = line.find(['(', '{']).unwrap_or(line.len());
    line[..end].trim().to_string()
}

/// Where a site's value points in a report: an operator, a field's name,
/// or the site's start.
fn anchor(types: &Types, body: &Body, site: &Site, text: &str) -> u32 {
    match &site.node {
        Node::Expr(Expr::Binary { lhs, rhs, .. }) => {
            let (Some(lhs), Some(rhs)) = (
                body.sites.get(lhs.0 as usize),
                body.sites.get(rhs.0 as usize),
            ) else {
                return site.start;
            };
            text.get(lhs.end as usize..rhs.start as usize)
                .and_then(|between| between.find(|c: char| !c.is_whitespace()))
                .map_or(site.start, |offset| lhs.end + offset as u32)
        }
        Node::Expr(Expr::Field { field, .. }) => {
            let name = types.field_name(field);
            match text.get(site.start as usize..site.end as usize) {
                Some(written) if written.ends_with(name) => site.end - name.len() as u32,
                _ => site.start,
            }
        }
        _ => site.start,
    }
}
