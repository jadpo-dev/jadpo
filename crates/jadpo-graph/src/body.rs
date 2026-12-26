//! Typed bodies (docs/compiler-runtime.md §2.3 and §2.5): what each
//! function, action, fixture, test and seed does, checked and resolved, for
//! both executors to walk and for the graph's edges, the language server
//! and the review to read.
//!
//! A body is an arena of statements and expressions, its sites, numbered in
//! source order: a site's number is its index, the number the executors pass
//! to `Ctx::enter` and `Ctx::fault`, and the number its `site` node carries.
//! Every site has its source range, its line and its type: a literal's type
//! is the type it goes into. Calls name what they call by identity key, a
//! standard-library operation by the table's [`Op`], and constructions say
//! which rules they can break and the failure each rule maps to. Locals
//! are numbered too, parameters first. Branches (an `if`'s two ways, each
//! arm of a `match`) are numbered in source order for path numbers and
//! coverage (area 16). A construction an `if` condition proves records the
//! comparisons that prove it.
//!
//! Each site also says whether it can pause (docs/compiler-runtime.md
//! §2.5): an effect (a store read or write, `emit`, an integration call,
//! `clock.now`, a new identity) or a call to an action, query or fixture,
//! which the runtime enters through its action boundary. Functions never
//! pause (area 3), so an executor runs them synchronously and suspends only
//! at these sites; a body pauses when one of its sites does.

use jadpo_std::write::WriteOp;
use jadpo_std::{Op, RuleKey};

use crate::{Key, TypeRef};

/// A statement or expression: its number in its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SiteId(pub u32);

/// A parameter, variable, loop item, binding or inline parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

/// One way through an `if` or a `match`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BranchId(pub u32);

/// A callable's typed body.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Body {
    /// Parameters first, in order, then every other local in source order.
    pub locals: Vec<Local>,
    pub params: Vec<LocalId>,
    /// Every statement and expression, in source order.
    pub sites: Vec<Site>,
    /// The body's statements, in order.
    pub block: Vec<SiteId>,
    pub branches: Vec<Branch>,
    /// The failures that can leave it.
    pub failures: Vec<Key>,
    /// Whether something else may leave it that the checker can't name
    /// yet: an entity operation's failure (area 6), or a mistake already
    /// reported.
    pub open: bool,
    /// What each name written in it refers to, by byte range, in source
    /// order.
    pub names: Vec<Name>,
    /// Each construction whose rules an `if` condition proves, in source
    /// order (area 2, "Conditions as proof").
    pub proofs: Vec<Proof>,
    /// Whether any of its sites can pause.
    pub pauses: bool,
}

impl Body {
    pub fn site(&self, id: SiteId) -> &Site {
        &self.sites[id.0 as usize]
    }

    pub fn local(&self, id: LocalId) -> &Local {
        &self.locals[id.0 as usize]
    }

    /// What the name covering byte `offset` refers to.
    pub fn name_at(&self, offset: u32) -> Option<&Name> {
        self.names
            .iter()
            .find(|name| name.start <= offset && offset <= name.end)
    }

    /// The locals the inline function at `inline` reads but doesn't
    /// declare, the parameters and variables of the body around it (a
    /// file helper's write saves them with its run, chunk 6.4b2): each
    /// once, with the first site reading it, in the order the sites are
    /// numbered.
    pub fn outer_reads(&self, inline: SiteId) -> Vec<(LocalId, SiteId)> {
        let held = self.site(inline);
        let inside = |start: u32, end: u32| start >= held.start && end <= held.end;
        let mut out: Vec<(LocalId, SiteId)> = Vec::new();
        for (at, site) in self.sites.iter().enumerate() {
            let Node::Expr(Expr::Local(local)) = &site.node else {
                continue;
            };
            let declared = self.local(*local);
            if !inside(site.start, site.end)
                || inside(declared.start, declared.end)
                || out.iter().any(|(seen, _)| seen == local)
            {
                continue;
            }
            out.push((*local, SiteId(at as u32)));
        }
        out
    }

    /// Every entity write, in source order: its site, the entity and the
    /// operation (area 6).
    pub fn writes(&self) -> impl Iterator<Item = (SiteId, &Key, WriteOp)> + '_ {
        self.sites
            .iter()
            .enumerate()
            .filter_map(|(i, site)| match &site.node {
                Node::Expr(Expr::Write { entity, op, .. }) => Some((SiteId(i as u32), entity, *op)),
                _ => None,
            })
    }

    /// Every route a test sends a request through, in source order.
    pub fn requests(&self) -> impl Iterator<Item = &Key> + '_ {
        self.sites.iter().filter_map(|site| match &site.node {
            Node::Expr(Expr::Request { route, .. }) => Some(route),
            _ => None,
        })
    }

    /// Every callee, in source order, with the site that calls it.
    pub fn calls(&self) -> impl Iterator<Item = (SiteId, &Callee)> + '_ {
        self.sites
            .iter()
            .enumerate()
            .filter_map(|(i, site)| match &site.node {
                Node::Expr(Expr::Call { callee, .. } | Expr::Build { callee, .. }) => {
                    Some((SiteId(i as u32), callee))
                }
                _ => None,
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Local {
    pub name: String,
    pub ty: TypeRef,
    pub kind: LocalKind,
    /// Where its name is written.
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocalKind {
    Param,
    Var,
    VarMut,
    /// A `for` loop's item.
    Item,
    /// A name a `match` arm binds.
    Binding,
    /// An inline function's parameter.
    Inline,
}

impl LocalKind {
    /// What it is, in the reader's words.
    pub fn word(self) -> &'static str {
        match self {
            LocalKind::Param => "parameter",
            LocalKind::Var | LocalKind::VarMut => "variable",
            LocalKind::Item => "loop item",
            LocalKind::Binding => "binding",
            LocalKind::Inline => "inline parameter",
        }
    }
}

/// One statement or expression.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Site {
    pub start: u32,
    pub end: u32,
    /// The 1-based line it starts on.
    pub line: u32,
    /// An expression's type; `Unit` for a statement.
    pub ty: TypeRef,
    pub node: Node,
    /// Whether running it can pause: an effect, or a call to an action,
    /// query or fixture. Its own, not its children's.
    pub pauses: bool,
}

impl Site {
    /// Whether the runtime can name it in a frame, a failure or a fault:
    /// a call, a construction that can fail, `reject`, `propagate`, or
    /// arithmetic, which can overflow. These are the graph's `site` nodes,
    /// whose lines `jadpo incident` reads.
    pub fn is_fault_site(&self) -> bool {
        match &self.node {
            Node::Expr(Expr::Call { callee, .. }) => *callee != Callee::Unknown,
            Node::Expr(Expr::Build { fallible, .. }) => {
                matches!(fallible, Fallible::Construction { .. })
            }
            Node::Expr(
                Expr::Reject { .. }
                | Expr::Propagate { .. }
                | Expr::Write { .. }
                | Expr::Request { .. }
                | Expr::Download { .. }
                | Expr::Upload { .. },
            ) => true,
            Node::Expr(Expr::Binary { op, .. }) => op.can_fault(),
            Node::Expr(Expr::Unary { op, .. }) => *op == UnaryOp::Negate,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    Stmt(Stmt),
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stmt {
    Var {
        local: Option<LocalId>,
        value: Option<SiteId>,
    },
    /// `name = value`; `local` is `None` when the target isn't a `var mut`,
    /// which is reported.
    Assign {
        local: Option<LocalId>,
        value: Option<SiteId>,
    },
    Return {
        value: Option<SiteId>,
    },
    /// An `if`, its `else if`s and its `else`, as one flat list however
    /// long the chain.
    If {
        /// The `if` and each `else if`, in order.
        arms: Vec<IfArm>,
        /// The `else` block, empty without one.
        otherwise: Vec<SiteId>,
        /// The `else`, or the way past the chain when no condition holds.
        otherwise_branch: BranchId,
    },
    For {
        item: Option<LocalId>,
        list: Option<SiteId>,
        body: Vec<SiteId>,
    },
    Emit {
        value: Option<SiteId>,
    },
    Assert {
        value: Option<SiteId>,
        /// `assert call(...) fails Failure`: the failure it expects.
        fails: Option<TypeRef>,
    },
    Expr {
        value: Option<SiteId>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Expr {
    /// A literal; its site's type is the type it goes into.
    Literal(Literal),
    Local(LocalId),
    /// `value.field`, or a variant's data's field.
    Field {
        receiver: SiteId,
        field: Key,
    },
    /// A call, with its arguments in parameter order: a standard-library
    /// operation's named arguments in their parameters' places.
    Call {
        callee: Callee,
        args: Vec<Option<SiteId>>,
        fallible: Fallible,
    },
    /// An object or a variant built with its fields: `Note { ... }`,
    /// `Shade.tinted { ... }`, or a plain `Shade.plain`.
    Build {
        callee: Callee,
        fields: Vec<(Key, SiteId)>,
        fallible: Fallible,
    },
    List {
        items: Vec<SiteId>,
    },
    /// A map literal, `["rye": 450]`: each entry's key and value, in the
    /// order written (area 2, "A map literal").
    Map {
        entries: Vec<(SiteId, SiteId)>,
    },
    Binary {
        op: BinaryOp,
        lhs: SiteId,
        rhs: SiteId,
    },
    Unary {
        op: UnaryOp,
        operand: SiteId,
    },
    Match {
        subject: Option<SiteId>,
        /// A `match` on a call's outcome: `success(...)` and failure arms.
        outcome: bool,
        arms: Vec<Arm>,
    },
    /// `attempt call(...)`, passing its failures on, or a construction
    /// with the failure each rule it can break maps to.
    Attempt {
        inner: Option<SiteId>,
        /// A construction's arms, as written; empty for a call.
        arms: Vec<RuleArm>,
    },
    Reject {
        failure: Option<Key>,
        fields: Vec<(Key, SiteId)>,
    },
    /// An entity's write (area 6, "The operations every entity gets"):
    /// `create`, `update` or `delete`, with what its block says.
    Write {
        entity: Key,
        op: WriteOp,
        /// The lifecycle transition it runs (area 5): a transition's own
        /// operation, or a `delete` of an entity whose lifecycle has a
        /// `delete` transition, which changes the record rather than
        /// removing it.
        transition: Option<Key>,
        /// `update` and `delete`: the record loaded earlier, or its `id`.
        target: Option<SiteId>,
        /// A person's erasure, `User.erase(user_id)` (area 15; chunk P3):
        /// a `delete` by `id` of the person's record, which also deletes,
        /// anonymises or keeps every record of theirs as its reference
        /// says, in the same statement.
        erase: bool,
        /// Whether `target` is the record's `id`: an update by `id` may read
        /// the stored values (`Post.view_count + 1`), and the write fails
        /// with `not_found` when no record has it.
        by_id: bool,
        /// `set:`: each field with its value, as written.
        set: Vec<(Key, SiteId)>,
        /// `patch:`: the `Input` whose supplied fields it changes.
        patch: Option<SiteId>,
        /// `when_supplied:`: each field of the patch's input with the
        /// fields set when the request supplied it.
        when_supplied: Vec<(Key, Vec<(Key, SiteId)>)>,
        /// `expected_version:` (area 6, "A change made from an old copy";
        /// chunk Q16): the version the change was made from, which the
        /// stored one must still be for it to go ahead.
        expected_version: Option<SiteId>,
        /// `conflict:`: the failure each rule the write can break maps to.
        conflicts: Vec<ConflictArm>,
        /// The references whose value may name a record that isn't there,
        /// each with that entity's not-found failure.
        missing: Vec<(Key, Key)>,
        /// An `update` or `delete` by `id`: the entity's not-found failure.
        not_found: Option<Key>,
        fallible: Fallible,
        /// Whether it attaches an upload (area 16, "Uploading"): the store
        /// is asked before the statement, so it is an outside call too.
        attaches: bool,
    },
    /// `Post.view_count` in an update by `id`: the value stored when the
    /// write runs, which the database works out (area 6, "Counters").
    Stored {
        field: Key,
    },
    /// Passes the failure its arm handles on.
    Propagate {
        failure: Option<Key>,
    },
    /// `request { ... }` in a route test (area 13): a request through the
    /// route with key `route`, its placeholders in the route's order and
    /// its input, answered with a `Response` (`status`, `code`, `output`).
    Request {
        route: Key,
        params: Vec<SiteId>,
        input: Option<SiteId>,
        /// `idempotency_key:`: the `Idempotency-Key` it sends instead of a
        /// fresh one (area 13, "Idempotency keys in route tests").
        idempotency_key: Option<SiteId>,
        /// `as:`: the caller it signs in as (area 8).
        caller: Option<SiteId>,
        /// `sign_in:` and `strength:`: how `as:`'s user signed in, a
        /// `SignInMethod` and an `AuthenticationStrength` (area 13; chunk
        /// A10); by magic link with one factor when left out.
        sign_in: Option<SiteId>,
        strength: Option<SiteId>,
        /// `scopes:`: the scope-tokens `as:`'s user's external token
        /// carries, as one text joined by spaces (area 9, "Scopes"; chunk
        /// N2); when given, the user signs in with an external token.
        scopes: Option<SiteId>,
    },
    /// `request { link: ... }` in a route test (area 13): a file's signed
    /// link followed, with the `Range` it sends, answered with a `Response`
    /// (`status`, `code`, `body`).
    Download {
        link: SiteId,
        range: Option<SiteId>,
    },
    /// `request { upload: ... body: ... }` in a route test (area 13): a
    /// file, or a part of one when `part` says which, sent to a slot's
    /// address, with the type, encoding and name it says it has, its
    /// connection cut before its end when `dropped`, answered with a
    /// `Response` (`status`, `code`).
    Upload {
        slot: SiteId,
        body: SiteId,
        content_type: Option<SiteId>,
        content_encoding: Option<SiteId>,
        file_name: Option<SiteId>,
        part: Option<SiteId>,
        dropped: Option<SiteId>,
    },
    /// `item -> expression`, or `(key, value) -> expression`, given to a
    /// standard operation: its parameters in order.
    Inline {
        params: Vec<LocalId>,
        body: Option<SiteId>,
    },
    /// `config.<name>`: a setting's value, read when the application
    /// started (area 10).
    Config {
        field: Key,
    },
    /// `flags.<name>`: a feature flag's value, worked out for the caller
    /// once per operation (area 16, "Feature flags"); `flags.<name>(<id>)`
    /// on a flag decided by tenant, for the tenant `tenant` gives (chunk
    /// B17).
    Flag {
        flag: Key,
        tenant: Option<SiteId>,
    },
    /// A constant's value (area 3, Constants): `free_delivery_from` beside
    /// its declaration, `pricing.vat_rate` from a library. Its value was
    /// worked out and checked while compiling; an executor runs the
    /// constant's own body, which can't fail.
    Constant {
        constant: Key,
    },
    /// `clock.now`: the time the invocation's clock reads (area 10), an
    /// operation with effects the runtime runs for either executor
    /// (`jadpo_runtime::effects`, chunk 7.0b), never told by its source
    /// text.
    Now,
    /// A valid value for a field a data builder's `make.Entity { ... }`
    /// leaves out (area 13, "Data builders"): a value of the site's type
    /// keeping its rules, made at the invocation's clock as a fake's
    /// generated default is. `distinct` for a field a unique rule holds,
    /// so each value made differs from the last.
    Made {
        distinct: bool,
    },
    /// `assert emitted Event { ... }`, only as an `assert`'s value (area
    /// 13, "Events and query cost"): whether an event of type `event`
    /// whose fields `fields` name hold those values was emitted by a
    /// step that committed so far; fields it leaves out aren't compared.
    Emitted {
        event: Key,
        fields: Vec<(Key, SiteId)>,
    },
    /// `email.sent` in a test (area 16, "Email"; chunk 7.3c): every email
    /// the test has sent so far, rendered whole, as `SentEmail`s, which
    /// the runtime reads from the mail its host caught.
    SentEmails,
    /// Nothing to run: a mistake already reported, or something a later
    /// area builds.
    Unchecked,
}

/// A literal as written, shared with the queries' conditions, which the
/// SQL renderer reads: `jadpo-std`'s.
pub use jadpo_std::Literal;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    Or,
    And,
    Equal,
    NotEqual,
    In,
    Matches,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

impl BinaryOp {
    pub fn from_token(token: &str) -> Option<BinaryOp> {
        Some(match token {
            "or" => BinaryOp::Or,
            "and" => BinaryOp::And,
            "==" => BinaryOp::Equal,
            "!=" => BinaryOp::NotEqual,
            "in" => BinaryOp::In,
            "matches" => BinaryOp::Matches,
            "<" => BinaryOp::Less,
            "<=" => BinaryOp::LessEqual,
            ">" => BinaryOp::Greater,
            ">=" => BinaryOp::GreaterEqual,
            "+" => BinaryOp::Add,
            "-" => BinaryOp::Subtract,
            "*" => BinaryOp::Multiply,
            "/" => BinaryOp::Divide,
            "%" => BinaryOp::Remainder,
            _ => return None,
        })
    }

    /// Whether it can fault at runtime: arithmetic can overflow.
    pub fn can_fault(self) -> bool {
        matches!(
            self,
            BinaryOp::Add
                | BinaryOp::Subtract
                | BinaryOp::Multiply
                | BinaryOp::Divide
                | BinaryOp::Remainder
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Not,
    Negate,
}

/// What a call or a build reaches.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Callee {
    Function(Key),
    Action(Key),
    Query(Key),
    Fixture(Key),
    LibraryFunction(Key),
    Std(Op),
    /// `Type(value)`, `Owner.field(value)`: re-checks a value against the
    /// type's rules.
    Construct(TypeRef),
    /// `Type { ... }`.
    Object(Key),
    /// `Enum.variant`, with or without its data.
    Variant(Key),
    /// An entity's operation (areas 5 and 6).
    Entity {
        entity: Key,
        operation: String,
    },
    /// `Principal.user(record)` in a test, fixture or seed (area 8): a
    /// caller of this kind made from its entity's record.
    Caller(jadpo_std::http::PrincipalKind),
    /// `sessions.start(user_id)` or `sessions.end()` in an action (area 8).
    Session(jadpo_std::http::SessionOp),
    /// `Entity.register_webhook(id, url)`, `Entity.webhooks(id)` or
    /// `Entity.remove_webhook(webhook_id)` in an action (area 16,
    /// "Outgoing webhooks"; chunks C1b and C1c): an operation generated on
    /// the entity whose records register the addresses.
    Webhooks {
        entity: Key,
        op: jadpo_std::http::SessionOp,
    },
    /// `batches.each(...)`, `batches.status(run)` or `batches.cancel(run)`
    /// in an action (area 12, "Batches"): `each`'s arguments are its
    /// `from:` (the call of its query, whose arguments are saved with the
    /// run), `each:` and `finished:` (inline functions calling an action,
    /// whose values that don't read the item are saved with it) and
    /// `key:`, in that order; a file helper's read and write take their
    /// own (`jadpo_std::batch::BatchOp::params`), a write's store lowered
    /// to the connection's name as text (chunk 6.4b2).
    Batch(jadpo_std::batch::BatchOp),
    /// `store.put(bytes, type)` or `store.read(file)` in an action (area
    /// 16, "Files"; chunk 6.4b): an outside call through the `files`
    /// connection named.
    Files {
        connection: String,
        op: jadpo_std::files::FilesOp,
    },
    /// `home.devices.pair`, `get`, `list` or `remove` in an action (area
    /// 11, "Pairing Matter devices"; chunk MT3): an outside call on the
    /// Matter connection named.
    Matter {
        connection: String,
        op: jadpo_std::matter::DevicesOp,
    },
    /// `connection.<cluster>.<command>(endpoint, ...)`, `write_<attribute>`
    /// or `read` (area 11, "Commands, reads and writes"; chunk MT5): an
    /// outside call to one of a device's endpoints through the Matter
    /// connection named.
    MatterCall {
        connection: String,
        call: Box<jadpo_std::matter::ClusterCall>,
    },
    /// `connection.resource.operation(input)` in an action (area 11,
    /// "Calling"; chunk 7.2c): an outside call of a provider package's
    /// operation through the connection named, `bookings.create`. In a
    /// package's own action, `resource.operation(input)` (chunk 7.6), the
    /// connection is [`OWN_CONNECTION`]: the one the app called that
    /// action through.
    Provider {
        connection: String,
        operation: String,
    },
    /// `connection.action(input)` in an app's action (area 11, "What
    /// package code may do"; chunk 7.6): a provider package's action, run
    /// with its own operations going through the connection named.
    PackageAction {
        connection: String,
        action: Key,
    },
    /// `documents.pdf(document, locale:)` (area 16, "Documents"; chunk
    /// C6b): an outside call through the connection `documents:` names,
    /// which turns its one argument, the HTML the document's template
    /// gives, into a PDF's bytes.
    Pdf {
        connection: String,
    },
    /// One answer a test's `fakes:` scripts for a provider operation
    /// (area 13, "Fakes for integrations"; chunk 7.2d), given to the
    /// connection's fake before the test's first statement: a value of the
    /// operation's output type, its call's one argument, or what the
    /// answer names.
    Fake {
        connection: String,
        /// `pickups.create`.
        operation: String,
        answer: FakeAnswer,
    },
    /// `connection.disconnect(on_behalf_of: id)` in an action (area 11,
    /// "Disconnecting"; chunk K12b): the owner's grant on the connection
    /// named ended in the action's transaction, as the generated
    /// disconnection ends it, and revoked at the provider once it commits.
    /// Its one argument is the owner's `id`.
    GrantDisconnect {
        connection: String,
    },
    /// A test's `grants: { connection: [fixture] }` (area 13, "OAuth
    /// grants"; chunk K12b), made at each call of the fixture the test
    /// makes: the owner the fixture's value names given a fake grant on
    /// the connection named, its one argument the fixture's value, given
    /// back as it was.
    FakeGrant {
        connection: String,
    },
    /// `clock.advance(duration)` in a test (area 13, "Controlling time"):
    /// the test's clock moved on.
    AdvanceClock,
    /// `socket.send(message)` on a route test's socket (area 7, "Sockets
    /// in a route test"; chunk WS1): its two values the `TestSocket` and
    /// the message, answered as the socket's route answers a message.
    SocketSend,
    /// `socket.close()` on a route test's socket: its one value the
    /// `TestSocket`, closed as its client would close it, with 1000, its
    /// route's `closed:` run.
    SocketClose,
    /// `socket.received` on a route test's socket (area 7, "Sockets in a
    /// route test"; chunk WS2): its one value the `TestSocket`, giving
    /// every message of its channel it heard so far, in order.
    SocketReceived,
    /// `<Channel>.send(key, message)` (area 12, "Sending to a channel";
    /// chunk WS2), by the channel's type: its values the key, for a
    /// channel with one, then the message, sent once the action commits.
    ChannelSend {
        channel: Key,
    },
    /// `assert sent <Channel>(key)` in a test (area 12, "Channels in
    /// tests"): whether an action that committed so far sent to the
    /// channel at that key, its values the key, for a channel with one,
    /// then the message it is compared with, when it is.
    ChannelSent {
        channel: Key,
    },
    /// `later.run(after:, key:, run: <action>(...))` (area 12, "Running an
    /// action later"; chunk SC1), by the action it runs: its values the
    /// delay, the key when `keyed`, then the action's arguments, kept once
    /// the asking action commits. `later.cancel(key)` has no action, and its
    /// one value is the key.
    Later {
        action: Option<Key>,
        keyed: bool,
    },
    /// `schedule.run()` in a test (area 13, "Kinds of test"; chunk 6.2c):
    /// the schedule run once at the test's clock, its action called with
    /// nothing as the system with no tenant.
    Schedule {
        schedule: Key,
        action: Key,
    },
    /// `translations.<key>(locale:, ...)` (area 10): the key, whose message
    /// the runtime formats in the locale given.
    Translation(String),
    /// `prompts.render(prompt)` (area 21): the prompt's name, whose text
    /// the runtime fills from the value given.
    Prompt(String),
    /// `ai.generate(prompt, as: T)` in an action (area 21, "The `ai`
    /// capability"; chunk 5.5v3): an outside call through the connection
    /// `ai:` names, asking the model `model:` names to answer the prompt
    /// given as a `T`, the call's type. Its options are written out, so
    /// they are part of the call.
    Generate {
        /// The prompt's name, `answer_question`.
        prompt: String,
        /// The model's name in `ai: { models: }`.
        model: String,
        max_output: u32,
        timeout_ms: u64,
        attempts: u32,
    },
    /// `ai.stream(prompt)` in an action (area 21, "The `ai` capability";
    /// chunk 5.5v6): an outside call through the connection `ai:` names,
    /// asking the model `model:` names for the prompt's answer as text,
    /// piece by piece, as an `AiStream` a streaming route sends. Its
    /// options are written out; it asks once.
    Stream {
        /// The prompt's name, `answer_question`.
        prompt: String,
        /// The model's name in `ai: { models: }`.
        model: String,
        max_output: u32,
        timeout_ms: u64,
    },
    /// `ai.embed(text, as: V)` or `ai.embed_all(texts, as: V)` in an action
    /// (area 21, "The `ai` capability"; chunk 5.5v4): an outside call
    /// through the connection `ai:` names, asking the model `model:` names
    /// for each text's embedding, a `V`. Its options are written out.
    Embed {
        /// The model's name in `ai: { models: }`.
        model: String,
        timeout_ms: u64,
        /// `ai.embed_all`: a list of texts, a list of vectors back.
        all: bool,
        /// `V`'s `dimensions:`, how long each vector is.
        dimensions: u64,
    },
    /// One answer a test's `fakes: { ai.<prompt>: [...] }` scripts (area
    /// 21, "Tests"; chunk 5.5v3), given to the `ai` fake before the test's
    /// first statement. `ai.embed`'s own are scripted with the prompt
    /// `embed` (chunk 5.5v4).
    AiFake {
        /// The prompt's name.
        prompt: String,
        answer: AiFakeAnswer,
    },
    /// `ai.<prompt>.requests` in a test (area 21, "Tests"): the prompt
    /// values the code asked the model with, in order.
    AiRequests {
        prompt: String,
    },
    /// `connection.resource.operation.requests` in a test (area 13, "What
    /// the code sent"): the inputs the code sent the operation, in order.
    OperationRequests {
        connection: String,
        /// `bookings.create`.
        operation: String,
    },
    /// `fixture_file("customers.csv", store: imports)` in a test (area 13,
    /// "Files"): the file at `path` in the project, below the test's
    /// domain's `fixtures/files/`, kept in the test's store for the
    /// `files` connection `store` as a `File` of `FileType` variant
    /// `file_type`, named `name`, as written.
    FixtureFile {
        store: String,
        path: String,
        file_type: String,
        name: String,
    },
    /// What an email's HTML template writes out, escaped (area 16,
    /// "Email"): never written in source, but made for each `{{ value }}`
    /// that isn't `Html`.
    Escape,
    /// `telemetry.<metric>.add(value, label: ...)` and its kin, or
    /// `telemetry.note(name: value, ...)` (area 16, "Custom metrics";
    /// chunk O1): what it records, its arguments the value and then each
    /// label or attribute in the order the recording names them.
    Telemetry(jadpo_std::telemetry::Recording),
    /// Nothing that can be called: already reported.
    Unknown,
}

/// The connection a package action's own operation names
/// ([`Callee::Provider`]): none, since it goes through the one its action
/// was called through.
pub const OWN_CONNECTION: &str = "";

impl Callee {
    /// The project node it reaches, if one.
    pub fn key(&self) -> Option<&Key> {
        match self {
            Callee::Function(key)
            | Callee::Action(key)
            | Callee::Query(key)
            | Callee::Fixture(key)
            | Callee::LibraryFunction(key)
            | Callee::Object(key)
            | Callee::Variant(key) => Some(key),
            Callee::Entity { entity, .. } | Callee::Webhooks { entity, .. } => Some(entity),
            Callee::Schedule { schedule, .. } => Some(schedule),
            Callee::ChannelSend { channel } | Callee::ChannelSent { channel } => Some(channel),
            Callee::PackageAction { action, .. } => Some(action),
            Callee::Later { action, .. } => action.as_ref(),
            Callee::Std(_)
            | Callee::Construct(_)
            | Callee::Caller(_)
            | Callee::Session(_)
            | Callee::Batch(_)
            | Callee::Files { .. }
            | Callee::Matter { .. }
            | Callee::MatterCall { .. }
            | Callee::Provider { .. }
            | Callee::Pdf { .. }
            | Callee::Fake { .. }
            | Callee::GrantDisconnect { .. }
            | Callee::FakeGrant { .. }
            | Callee::AdvanceClock
            | Callee::SocketSend
            | Callee::SocketClose
            | Callee::SocketReceived
            | Callee::Translation(_)
            | Callee::Prompt(_)
            | Callee::Generate { .. }
            | Callee::Stream { .. }
            | Callee::Embed { .. }
            | Callee::AiFake { .. }
            | Callee::AiRequests { .. }
            | Callee::OperationRequests { .. }
            | Callee::FixtureFile { .. }
            | Callee::Escape
            | Callee::Telemetry(_)
            | Callee::Unknown => None,
        }
    }

    /// Whether it is another callable of the project, or a schedule a
    /// test runs: a `calls` edge.
    pub fn is_callable(&self) -> bool {
        matches!(
            self,
            Callee::Function(_)
                | Callee::Action(_)
                | Callee::Query(_)
                | Callee::Fixture(_)
                | Callee::LibraryFunction(_)
                | Callee::Schedule { .. }
                | Callee::PackageAction { .. }
        )
    }
}

/// What a test's `fakes:` scripts a provider operation to answer (area 13;
/// chunk 7.2d).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FakeAnswer {
    /// A value of the operation's output type: the call's one argument.
    Value,
    /// One of the operation's package failures, by its code.
    Failed(String),
    /// What the runtime raises in the provider's place.
    Condition(FakeCondition),
}

/// What a test's `fakes: { ai.<prompt>: [...] }` scripts one attempt of an
/// `ai.generate` call to answer (area 21, "Tests"; chunk 5.5v3).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AiFakeAnswer {
    /// A value of the call's `as:` type: the call's one argument.
    Value,
    /// `raw("...")`: text the model answers with, run through the real
    /// decoding and repair: the call's one argument.
    Raw,
    /// One of `ai.generate`'s five failures, by its word: `malformed` is an
    /// answer that doesn't decode, which the call repairs while its
    /// `attempts:` allow.
    Failed(String),
    /// `partial("...", <condition>)`: a stream that sends the text's
    /// pieces, then stops with the condition, by its word (chunk 5.5v6):
    /// the call's one argument is the text.
    Partial(String),
    /// `recorded("<name>")`: the answer the prompt's recording of that name
    /// keeps, its placeholders filled, run through the real decoding
    /// (chunk 5.5v4).
    Recorded(String),
}

/// The conditions a fake can answer with besides the operation's own
/// failures (area 11, "Tests and fakes").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FakeCondition {
    /// It surely did nothing: the provider couldn't be reached.
    Unavailable,
    /// The request went and no answer came back: it may have acted.
    Lost,
    /// Another runner holds its key (area 12): it did nothing yet.
    InUse,
    /// The connection's credential or settings were refused.
    Misconfigured,
}

impl FakeCondition {
    pub const ALL: [FakeCondition; 4] = [
        FakeCondition::Unavailable,
        FakeCondition::Lost,
        FakeCondition::InUse,
        FakeCondition::Misconfigured,
    ];

    /// As a script writes it.
    pub fn word(self) -> &'static str {
        match self {
            FakeCondition::Unavailable => "unavailable",
            FakeCondition::Lost => "lost",
            FakeCondition::InUse => "in_use",
            FakeCondition::Misconfigured => "misconfigured",
        }
    }

    /// The condition a script names, `lost`.
    pub fn named(word: &str) -> Option<FakeCondition> {
        FakeCondition::ALL
            .into_iter()
            .find(|condition| condition.word() == word)
    }
}

/// What a call or a construction can do besides give its result.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fallible {
    Never,
    /// It fails with these declared failures, as its `fails` list names
    /// them.
    Fails(Vec<Key>),
    /// A construction whose value is only known at runtime: it fails when
    /// the value breaks one of these rules, by key (`max`), with the
    /// failure its `attempt` maps that rule to.
    Construction {
        rules: Vec<RuleKey>,
        /// The rules across an object's fields it can break, by name (area
        /// 2, "Rules across fields").
        named: Vec<String>,
    },
    /// Not known yet (an entity's operations, area 6), or already reported.
    Unknown,
}

/// One arm of an `attempt` on a construction (area 2, "Construction
/// failures by rule"): the rule it maps, or every rule without an arm of
/// its own (`invalid:`), and the failure raised when that rule breaks.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RuleArm {
    /// The rule's key, such as `max`; `None` for `invalid:` and for a rule
    /// across an object's fields.
    pub rule: Option<RuleKey>,
    /// A rule across an object's fields, by name (area 2, "Rules across
    /// fields").
    pub named: Option<String>,
    pub failure: Key,
    /// The fields given to the failure, as `reject` gives them.
    pub fields: Vec<(Key, SiteId)>,
    /// The failure's `problem: DecodeProblem` field, which receives the
    /// first problem when the arm maps `json.read`'s `mismatch` (area 19,
    /// "Data formats").
    pub problem: Option<Key>,
}

impl RuleArm {
    /// The arm that maps the rule with key `rule`: its own, or `invalid:`.
    pub fn for_rule(arms: &[RuleArm], rule: RuleKey) -> Option<&RuleArm> {
        jadpo_std::arm_for(RuleArm::keys(arms), rule, None).and_then(|at| arms.get(at))
    }

    /// The arm that maps the rule across an object's fields called `name`:
    /// its own, or `invalid:`.
    pub fn for_named<'a>(arms: &'a [RuleArm], name: &str) -> Option<&'a RuleArm> {
        jadpo_std::arm_for(RuleArm::keys(arms), RuleKey::Named, Some(name))
            .and_then(|at| arms.get(at))
    }

    /// Each arm's rule and name, as [`jadpo_std::arm_for`] finds an arm by
    /// them, which compiled code does too.
    pub fn keys(arms: &[RuleArm]) -> impl Iterator<Item = (Option<RuleKey>, Option<&str>)> + Clone {
        arms.iter().map(|arm| (arm.rule, arm.named.as_deref()))
    }
}

/// One arm of a write's `conflict:` (area 6, "When a write is refused"):
/// the rule (a unique rule, a unique field, or a reference that refuses a
/// delete) and the failure the caller gets when the store refuses it.
/// An update by `id` lists here too each arm of a construction its `set:`
/// works out from stored fields, after the `conflict:` arms (area 6, "A
/// one-step update that refuses"; chunk Q2b): then `rule` is the field
/// it sets, and `stored` says which construction and rule.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConflictArm {
    pub rule: Key,
    pub failure: Key,
    /// The fields given to the failure, as `reject` gives them.
    pub fields: Vec<(Key, SiteId)>,
    pub stored: Option<StoredRule>,
}

/// A rule a construction over stored fields can break, which the update's
/// statement checks as it writes (area 6, "A one-step update that
/// refuses"; chunk Q2b): `min` of `Stock(Product.stock - ordered)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StoredRule {
    /// The construction's site, a [`Callee::Construct`] call.
    pub construction: SiteId,
    /// The rule it maps, `min`; `None` for `invalid:`, every rule the
    /// construction can break without an arm of its own.
    pub rule: Option<RuleKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Arm {
    pub pattern: Pattern,
    pub binding: Option<LocalId>,
    pub body: ArmBody,
    pub branch: BranchId,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pattern {
    Variant(Key),
    True,
    False,
    Some,
    None,
    Literal(Literal),
    Wildcard,
    /// `success(value)` on a call's outcome.
    Success,
    /// A failure the call can give.
    Failure(Key),
    /// A kind of caller, on a whole `Principal` (area 8): `user(member)`
    /// matches a caller signed in as a user, binding it.
    Caller(jadpo_std::http::PrincipalKind),
    /// Already reported.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArmBody {
    Value(SiteId),
    Block(Vec<SiteId>),
    Empty,
}

/// A construction an `if` condition proves at least one rule of (area 2,
/// "Conditions as proof"): the construction, and the comparisons whose
/// bounds prove it, in source order. A rule they prove takes no arm, and
/// a construction they prove entirely takes no `attempt` and runs no
/// check.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Proof {
    pub site: SiteId,
    pub by: Vec<SiteId>,
}

/// One condition of an `if` chain and the block it runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IfArm {
    pub condition: Option<SiteId>,
    pub then: Vec<SiteId>,
    pub branch: BranchId,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Branch {
    /// The `if` or `match` it is a way through.
    pub of: SiteId,
    pub start: u32,
    pub end: u32,
    pub line: u32,
}

/// What a name written in a body refers to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Name {
    pub start: u32,
    pub end: u32,
    pub refers: Refers,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Refers {
    Local(LocalId),
    /// A node: a type, field, variant, callable, library or domain. `uses`
    /// is whether the body names it as a type it uses, which the graph's
    /// `uses` edges list.
    Node {
        key: Key,
        uses: bool,
    },
}
