//! What checking a body decides, recorded as it goes so the typed body is
//! built from the same decisions the diagnostics come from: each
//! expression's type, which local each name reads, what each call reaches,
//! which field or variant each dotted name is, and what each pattern
//! matches. Facts are keyed by syntax node: its range and kind.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::ItemKind;
use jadpo_diag::Span;
use jadpo_std::Op;
use jadpo_syntax::SyntaxNode;

use super::super::ty::Ty;
use super::known::Origin;
use super::{Fallible, LocalKind};

/// A syntax node, as a key: its range and its kind.
pub(crate) type NodeKey = (u32, u32, u16);

pub(crate) fn node_key(node: &SyntaxNode) -> NodeKey {
    let range = node.text_range();
    (range.start().into(), range.end().into(), node.kind() as u16)
}

/// A local: a parameter, variable, loop item, binding or inline parameter.
#[derive(Clone, Debug)]
pub(crate) struct LocalFact {
    pub name: String,
    pub ty: Ty,
    pub kind: LocalKind,
    pub span: Span,
}

/// What a call reaches, as the checker resolved it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// A function, action, query or fixture, with its `fails` list.
    Callable {
        kind: ItemKind,
        name: String,
        fails: Vec<String>,
    },
    Library {
        library: String,
        function: String,
        fails: Vec<String>,
    },
    Std(Op),
    /// `Type(value)` or `Owner.field(value)`: the type being built.
    Construct(Ty),
    /// An entity's operation (area 6).
    Entity {
        entity: String,
        operation: String,
    },
    /// `Principal.user(record)` (area 8).
    Caller(jadpo_std::http::PrincipalKind),
    /// `sessions.start(user_id)` or `sessions.end()` (area 8).
    Session(jadpo_std::http::SessionOp),
    /// `Entity.register_webhook(id, url)`, `Entity.webhooks(id)` or
    /// `Entity.remove_webhook(webhook_id)` on an entity whose `webhooks:`
    /// lists events (area 16; chunks C1b and C1c).
    Webhooks {
        entity: String,
        op: jadpo_std::http::SessionOp,
    },
    /// `batches.each(...)`, `batches.status(run)` or `batches.cancel(run)`
    /// (area 12).
    Batch(jadpo_std::batch::BatchOp),
    /// `later.run(...)`, by the canonical name of the action its `run:`
    /// calls once that checks, or `later.cancel(key)` with none (area 12,
    /// "Running an action later"; chunk SC1).
    Later(Option<String>),
    /// `store.put(bytes, type)` or `store.read(file)` through the `files`
    /// connection it names (area 16; chunk 6.4b).
    Files(String, jadpo_std::files::FilesOp),
    /// `home.devices.pair`, `get`, `list` or `remove` on the Matter
    /// connection it names (area 11; chunk MT3).
    Devices(String, jadpo_std::matter::DevicesOp),
    /// `home.<cluster>.<command>`, `write_<attribute>` or `read` on the
    /// Matter connection it names (area 11, "Commands, reads and writes";
    /// chunk MT5).
    Cluster(String, Box<jadpo_std::matter::ClusterCall>),
    /// `connection.resource.operation(input)` (area 11, "Calling"; chunk
    /// 7.2c): the connection, the operation (`bookings.create`) and the
    /// package failures it answers with.
    Provider {
        connection: String,
        operation: String,
        fails: Vec<String>,
        /// Whether the operation was found and checked: one reported
        /// where it is declared can fail with anything.
        checked: bool,
        /// Whether it may be sent again as it is, so its `attempt` may map
        /// `timed_out:` (area 11, "Calling"; chunk 7.2c2).
        safe: bool,
        /// A package's action calling its own operation (chunk 7.6), with
        /// no connection of its own: the one its action was called
        /// through. Its failures are the package's own, passed on as a
        /// library function's are.
        own: bool,
        /// The package action the app calls through the connection,
        /// `stripe.start_subscription(input)`, by the name the checker's
        /// tables know it by (chunk 7.6); `None` for an operation.
        action: Option<String>,
    },
    /// `connection.disconnect(on_behalf_of: id)` through a connection whose
    /// credential is an OAuth grant (area 11, "Disconnecting"; chunk
    /// K12b), by the connection's name.
    GrantDisconnect(String),
    /// `clock.advance(duration)` in a test (area 13).
    AdvanceClock,
    /// `socket.send(message)` on a route test's socket (area 7, "Sockets
    /// in a route test"; chunk WS1).
    SocketSend,
    /// `socket.close()` on a route test's socket, which runs its route's
    /// `closed:`.
    SocketClose,
    /// `<Channel>.send(key, message)` in an action (area 12, "Sending to a
    /// channel"; chunk WS2), by the channel's name in the type table.
    ChannelSend(String),
    /// `telemetry.<metric>.add(...)` and its kin, or `telemetry.note(...)`
    /// (area 16; chunk O1): what it records, its labels or attributes in
    /// the order their arguments are written.
    Telemetry(jadpo_std::telemetry::Recording),
    /// `fixture_file("<name>", store: <store>)` in a test (area 13,
    /// "Files"): the store, the file's path in the project, its
    /// `FileType` variant and its name as written.
    FixtureFile {
        store: String,
        path: String,
        file_type: String,
        name: String,
    },
    /// `schedule.run()` in a test (area 13, "Kinds of test"; chunk 6.2c):
    /// the schedule, the action it runs, unless it reads with problems,
    /// and that action's `fails` list.
    Schedule {
        schedule: jadpo_graph::Key,
        action: Option<jadpo_graph::Key>,
        fails: Vec<String>,
    },
    /// `translations.<key>(locale:, ...)` (area 10), with the number of
    /// arguments it takes: the locale and each placeholder.
    Translation {
        key: String,
        arity: usize,
    },
    /// `prompts.render(prompt)` (area 21): the prompt's name.
    Prompt(String),
    /// `documents.html(document, locale:)` (area 16, "Documents"; chunk
    /// C6): the key of the document's template's callable.
    Document(jadpo_graph::Key),
    /// `documents.pdf(document, locale:)` (area 16, "Documents"; chunk
    /// C6b): the key of the document's template's callable and the
    /// connection `documents:` names.
    Pdf {
        key: jadpo_graph::Key,
        connection: String,
    },
    /// `flags.<name>(<tenant id>)`, a flag decided by tenant read for the
    /// tenant named (area 16, "A flag for each tenant"; chunk B17): the
    /// flag's name.
    Flag(String),
    /// `ai.generate(prompt, as: T)` (area 21, "The `ai` capability"; chunk
    /// 5.5v3): the prompt's name, the model's in `ai: { models: }` and the
    /// call's options, written out. `T` is the call's type.
    Generate {
        prompt: String,
        model: String,
        max_output: u32,
        timeout_ms: u64,
        attempts: u32,
    },
    /// `ai.stream(prompt)` (area 21; chunk 5.5v6): the prompt's name, the
    /// model's and the call's options, written out. It gives an
    /// `AiStream`.
    Stream {
        prompt: String,
        model: String,
        max_output: u32,
        timeout_ms: u64,
    },
    /// `ai.embed(text, as: V)` or `ai.embed_all(texts, as: V)` (area 21;
    /// chunk 5.5v4): the model's name in `ai: { models: }` and the call's
    /// `timeout:`. `V`, or `List<V>`, is the call's type.
    Embed {
        model: String,
        timeout_ms: u64,
        all: bool,
        /// `V`'s `dimensions:`.
        dimensions: u64,
    },
    Unknown,
}

/// What a pattern matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PatternFact {
    /// `Enum.variant`.
    Variant(String, String),
    Some,
    Success,
    /// A failure arm of an outcome `match`.
    Failure(String),
    Wildcard,
    /// A kind of caller (area 8): `user(member)`.
    Caller(jadpo_std::http::PrincipalKind),
    Unknown,
}

/// What a block built with `{ ... }` is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BuildFact {
    Object(String),
    Variant(String, String),
}

/// What the arms of a construction an update by `id` works out from
/// stored fields decide (area 6, "A one-step update that refuses"; chunk
/// Q2b).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Refusing {
    /// The failure each arm names, by the rule's key; `None` for
    /// `invalid:`, which covers the rest.
    pub mapped: Vec<(Option<String>, String)>,
    /// The rules it can break that no arm maps.
    pub uncovered: Vec<String>,
    /// Whether an arm's key is already reported, misspelt or repeated, so
    /// what the arms cover is unclear.
    pub unsure: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// Each expression's type: a literal's is the type it goes into.
    pub types: BTreeMap<NodeKey, Ty>,
    /// The type each checked position required, for the editor's
    /// completion (area 14).
    pub expected: BTreeMap<NodeKey, Ty>,
    pub locals: Vec<LocalFact>,
    /// The local each declared name brings in.
    pub declared: BTreeMap<NodeKey, usize>,
    /// The local each name reads or assigns.
    pub reads: BTreeMap<NodeKey, usize>,
    /// What each call reaches.
    pub reaches: BTreeMap<NodeKey, Reach>,
    /// Each Matter cluster call to an endpoint read from a record, with the
    /// record as names (area 9, "Commands to a Matter device"): lowered with
    /// it as its last argument.
    pub commanded: BTreeMap<NodeKey, jadpo_syntax::ast::Expr>,
    /// Each call through a connection whose credential is an OAuth grant
    /// that names its owner with `on_behalf_of:` (area 11, "Calling with a
    /// grant"; chunk K12b): lowered with the owner as its last argument.
    pub grant_calls: BTreeSet<NodeKey>,
    /// A test's `grants:` (area 13, "OAuth grants"; chunk K12b): each
    /// fixture named, by the name the test calls it by, with the grant
    /// connections whose fake grant the owner its value names is given at
    /// each of the test's calls of it.
    pub fake_grants: BTreeMap<String, Vec<String>>,
    /// Each value of a key type going where a key may go: a `crypto` call's
    /// `key:`, or a key-type field (area 19, "A key is never a value").
    pub key_sinks: BTreeSet<NodeKey>,
    /// Each standard-library call's arguments: the parameter each fills.
    pub slots: BTreeMap<NodeKey, Vec<Option<usize>>>,
    /// Each field read, as its host and path: `Note` and `body`.
    pub fields: BTreeMap<NodeKey, (String, Vec<String>)>,
    /// Each plain variant written as a value: `Shade.plain`.
    pub variants: BTreeMap<NodeKey, (String, String)>,
    /// Each `Enum.all` (area 19, "Closed value sets are enums"): the enum and the variants it
    /// lists, in order, a closed list's retired ones left out.
    pub all_variants: BTreeMap<NodeKey, (String, Vec<String>)>,
    /// Each object or variant built with its fields.
    pub builds: BTreeMap<NodeKey, BuildFact>,
    /// Whether each construction can fail.
    pub constructions: BTreeMap<NodeKey, Fallible>,
    /// The rules of a construction only a condition around it proves
    /// (area 2, "Conditions as proof"), each with the comparisons that
    /// prove it.
    pub proofs: BTreeMap<NodeKey, Vec<(String, Vec<Origin>)>>,
    /// What each call can fail with.
    pub fallible: BTreeMap<NodeKey, Fallible>,
    /// Each operator on two amounts of money whose currencies are known
    /// only while running, so it can fail with `currency_mismatch` (area
    /// 19).
    pub fallible_ops: BTreeSet<NodeKey>,
    /// The failure each arm of an `attempt` on a construction names, by
    /// the rule's key; `None` for `invalid:`, which covers the rest.
    pub mapped: BTreeMap<NodeKey, Vec<(Option<String>, String)>>,
    /// The arms of an `attempt` on `json.read` whose failure receives the
    /// first problem in its `problem: DecodeProblem` field (area 19, "Data
    /// formats"), by the `attempt` and the arm's key as written.
    pub receives: BTreeSet<(NodeKey, String)>,
    /// The failure each `reject` raises.
    pub rejects: BTreeMap<NodeKey, String>,
    /// The failure each `propagate` passes on.
    pub propagates: BTreeMap<NodeKey, String>,
    /// What each case pattern matches.
    pub patterns: BTreeMap<NodeKey, PatternFact>,
    /// The `match`es on a call's outcome.
    pub outcomes: BTreeSet<NodeKey>,
    /// Each read of `clock.now`, an effect that can pause, lowered to
    /// [`jadpo_graph::body::Expr::Now`].
    pub effects: BTreeSet<NodeKey>,
    /// Each read of `email.sent` in a test (area 16; chunk 7.3c), lowered
    /// to [`jadpo_graph::body::Expr::SentEmails`].
    pub sent_emails: BTreeSet<NodeKey>,
    /// Each entity write (area 6): keyed by the record for a `create`, the
    /// call for an `update` or `delete`.
    pub writes: BTreeMap<NodeKey, super::writes::WriteFact>,
    /// Each data builder, `make.Entity { ... }`, by its record (area 13).
    pub makes: BTreeMap<NodeKey, super::builders::MakeFact>,
    /// Each `make.Matter.<Cluster>.State { ... }`, by its record (area 19,
    /// "Matter types"; chunk MT4).
    pub state_makes: BTreeMap<NodeKey, super::builders::StateMake>,
    /// Each `make.Matter.Device { ... }` in a test (chunk MT5).
    pub device_makes: BTreeMap<NodeKey, super::builders::DeviceMake>,
    /// Each `assert emitted Event { ... }`'s record, with the event's type
    /// (area 13).
    pub emitted: BTreeMap<NodeKey, String>,
    /// Each `assert sent Channel(key)`'s call, with the channel's name, and
    /// the message it is compared with, when it is (area 12, "Channels in
    /// tests"; chunk WS2).
    pub sent: BTreeMap<NodeKey, (String, Option<NodeKey>)>,
    /// Each `socket.received` read on a route test's socket (area 7,
    /// "Sockets in a route test"; chunk WS2).
    pub received: std::collections::BTreeSet<NodeKey>,
    /// Each stored field an update by `id` reads (`Post.view_count`).
    pub stored: BTreeSet<NodeKey>,
    /// Each construction an update by `id` works out from stored fields
    /// that maps the rules it can break, by its record:
    /// `Stock(Product.stock - ordered) { min: OutOfStock }` (area 6, "A
    /// one-step update that refuses"; chunk Q2b).
    pub refusing: BTreeMap<NodeKey, Refusing>,
    /// Each read of a setting (`config.mail_sender`), with the setting's
    /// name (area 10).
    pub settings: BTreeMap<NodeKey, String>,
    /// Each read of a feature flag (`flags.new_checkout`), with the flag's
    /// name (area 16).
    pub flags: BTreeMap<NodeKey, String>,
    /// Each `format:` argument, as the format's text (area 10), and each
    /// `as:` of `text.parse`, as the name of the standard type or
    /// representation it reads (area 19): an argument written out, given
    /// to its operation as text.
    pub formats: BTreeMap<NodeKey, String>,
    /// Each `text.parse` call, with the type it gives (area 19).
    pub parsed: BTreeMap<NodeKey, Ty>,
    /// Each `text.format` call whose value is a standard type held as
    /// text, with that type's name, which the call is given (area 19,
    /// chunk 5.5i).
    pub shown: BTreeMap<NodeKey, &'static str>,
    /// Each `ai.distance` call, with how its vectors' type compares them,
    /// as `VectorDistance`'s variant name, which the call is given (area
    /// 21, chunk 5.5v1).
    pub metric: BTreeMap<NodeKey, &'static str>,
    /// Each read of a constant (area 3): its library, if it is a
    /// library's, and its name as written.
    pub constants: BTreeMap<NodeKey, (Option<String>, String)>,
    /// Each `OAuthScope.<name>` a token is issued with (area 8, "API
    /// tokens"; chunk 10.13b): the scope-token it reads, which the call is
    /// given as text.
    pub scope_tokens: BTreeMap<NodeKey, String>,
    /// Each `request { ... }` in a route test (area 13).
    pub requests: BTreeMap<NodeKey, super::request::RequestFact>,
    /// Each `request { link: }` in a route test (area 13): a file's link
    /// followed, which names no route.
    pub downloads: std::collections::BTreeSet<NodeKey>,
    /// Each `request { upload: }` in a route test (area 13): a file sent
    /// to a slot's address, which names no route.
    pub uploads: std::collections::BTreeSet<NodeKey>,
    /// Each answer a test's `fakes:` scripts, by its expression (area 13;
    /// chunk 7.2d).
    pub fakes: BTreeMap<NodeKey, super::fakes::FakeFact>,
    /// Each answer a test's `fakes: { ai.<prompt>: }` scripts, by its
    /// expression (area 21; chunk 5.5v3): the prompt's name and the answer.
    pub ai_fakes: BTreeMap<NodeKey, (String, jadpo_graph::body::AiFakeAnswer)>,
    /// Each `ai.<prompt>.requests` a test reads, with the prompt's name.
    pub ai_requests: BTreeMap<NodeKey, String>,
    /// Each `connection.resource.operation.requests` a test reads (area
    /// 13): the connection and the operation, `bookings.create`.
    pub operation_requests: BTreeMap<NodeKey, (String, String)>,
    /// Each value an email template writes out, and how (area 16).
    pub template_writes: BTreeMap<NodeKey, super::template::TemplateWrite>,
    /// Each block of a template's `{{ if }}` that reads a value its
    /// conditions say is there: how the condition reads it, and the local
    /// that holds it.
    pub present: BTreeMap<NodeKey, Vec<(jadpo_syntax::ast::Expr, usize)>>,
    /// Each read of such a value, with that local.
    pub narrowed: BTreeMap<NodeKey, usize>,
    /// Each `{{ include ... }}` of a partial (area 16; chunk 7.3c), by its
    /// call: the key of the partial's template it runs, and the argument
    /// giving each of its fields after `locale`, in order.
    pub includes: BTreeMap<NodeKey, super::template::IncludeFact>,
}
