//! Lowering a checked callable to its typed body (docs/compiler-runtime.md
//! §2.3): the callable's syntax walked in source order, each statement and
//! expression numbered as it is reached, with what the check decided about
//! it read from its facts. Nothing is decided here: a call reaches what the
//! check resolved it to, a literal has the type the check gave it, and a
//! name means what the check found it to mean, so the typed body, the
//! diagnostics and everything that reads the body agree.

use std::collections::BTreeMap;

use jadpo_graph::body::{
    self as typed, ArmBody, BinaryOp, Branch, BranchId, Callee, Literal, LocalId, Pattern, Refers,
    SiteId, Stmt as TypedStmt, UnaryOp,
};
use jadpo_graph::{Key, TypeRef};
use jadpo_std::RuleKey;
use jadpo_syntax::ast::{self, AstNode, BlockItem, Expr, Pat, Stmt};
use jadpo_syntax::{SyntaxKind, SyntaxNode};

use super::super::rules::Const;
use super::super::ty::{Prim, Ty};
use super::builders::{Filled, MakeFact, StateFill, StateMake};
use super::facts::{BuildFact, Facts, NodeKey, PatternFact, Reach, node_key};
use super::writes::{Breach, WriteFact};
use super::{Body, Fallible, LocalKind};
use crate::graph::paths::Resolver;
use crate::graph::{
    LineIndex, constant_key, declaration_key, field_key, library_function_key, type_ref,
    variant_key,
};
use crate::lookups::{FailureView, Lookup, NameView};
use crate::tree::{self, dotted};

/// The typed body of the callable `syntax`, from what checking it
/// decided.
pub(super) fn lower(
    checker: &Body<'_>,
    lookup: &Lookup<'_>,
    text: &str,
    syntax: &SyntaxNode,
) -> typed::Body {
    let mut lower = Lower {
        facts: &checker.facts,
        names: lookup,
        failures: lookup,
        resolver: Resolver {
            symbols: lookup,
            table: lookup,
        },
        lines: LineIndex::new(text),
        sites: Vec::new(),
        branches: Vec::new(),
        refers: Vec::new(),
        at: BTreeMap::new(),
        write_block: None,
        stored_arms: Vec::new(),
        template_locale: None,
    };
    let mut body = typed::Body::default();
    for (id, local) in checker.facts.locals.iter().enumerate() {
        body.locals.push(typed::Local {
            name: local.name.clone(),
            ty: type_ref(lookup, &local.ty),
            kind: local_kind(local.kind),
            start: local.span.start,
            end: local.span.end,
        });
        if local.kind == LocalKind::Param {
            body.params.push(LocalId(id as u32));
        }
    }
    if let Some(constant) = ast::ConstantDecl::cast(syntax.clone()) {
        if let Some(ty) = constant.ty() {
            lower.type_names(ty.syntax());
        }
        // A constant's body gives its value, as a `return` would.
        if let Some(value) = constant.value() {
            let id = lower.alloc();
            let value = lower.expr(&value);
            lower.fill(
                id,
                constant.syntax(),
                TypeRef::Builtin(Prim::Unit),
                typed::Node::Stmt(TypedStmt::Return { value: Some(value) }),
            );
            body.block = vec![SiteId(id as u32)];
        }
    } else if let Some(rule) = ast::RuleMember::cast(syntax.clone()) {
        // A rule's body gives its condition, as a `return` would (area 2,
        // "Rules across fields").
        if let Some(condition) = rule.condition() {
            let id = lower.alloc();
            let value = lower.expr(&condition);
            lower.fill(
                id,
                rule.syntax(),
                TypeRef::Builtin(Prim::Unit),
                typed::Node::Stmt(TypedStmt::Return { value: Some(value) }),
            );
            body.block = vec![SiteId(id as u32)];
        }
    } else if let Some(value) = ast::Expr::cast(syntax.clone()) {
        // A computed backfill's body gives its value, as a `return` would
        // (area 5, chunk 5.6b).
        let id = lower.alloc();
        let lowered = lower.expr(&value);
        lower.fill(
            id,
            value.syntax(),
            TypeRef::Builtin(Prim::Unit),
            typed::Node::Stmt(TypedStmt::Return {
                value: Some(lowered),
            }),
        );
        body.block = vec![SiteId(id as u32)];
    } else {
        let (params, result, fails, block) = parts(syntax);
        for param in params.iter().flat_map(ast::ParamList::params) {
            if let Some(name) = param.name() {
                lower.declared(&name);
            }
            if let Some(ty) = param.ty() {
                lower.type_names(ty.syntax());
            }
        }
        if let Some(ty) = result.and_then(|ret| ret.ty()) {
            lower.type_names(ty.syntax());
        }
        for ty in fails.iter().flat_map(ast::FailsClause::types) {
            lower.type_names(ty.syntax());
        }
        body.block = lower.block(block);
    }
    body.proofs = lower.proofs();
    body.sites = lower.sites.into_iter().flatten().collect();
    body.pauses = body.sites.iter().any(|site| site.pauses);
    body.branches = lower.branches;
    lower.refers.sort_by_key(|name| (name.start, name.end));
    lower.refers.dedup();
    body.names = lower.refers;
    body.failures = checker
        .flow
        .leaving
        .keys()
        .filter_map(|failure| declaration_key(lookup, failure))
        .collect();
    body.open = checker.flow.open;
    body
}

/// The name of the local a template's text is written into.
pub(crate) const TEMPLATE_OUT: &str = "written";

/// The typed body of an email's template (area 16, "Email"): a callable
/// taking the names it is given and returning the text it writes, built
/// up in one `var mut` from each piece of text, each value written out
/// and each `{{ if }}` and `{{ for }}`.
///
/// A document's template (area 16, "Documents"; chunk C6) is given the
/// document and the locale instead: it unpacks the document's fields into
/// the names the template reads, and hands what it writes to the document
/// layout's callable, when there is a layout, with the locale.
pub(super) fn lower_template(
    checker: &Body<'_>,
    lookup: &Lookup<'_>,
    text: &str,
    template: &ast::Template,
    host: &crate::emails::TemplateHost,
) -> typed::Body {
    let html = host.html;
    let mut lower = Lower {
        facts: &checker.facts,
        names: lookup,
        failures: lookup,
        resolver: Resolver {
            symbols: lookup,
            table: lookup,
        },
        lines: LineIndex::new(text),
        sites: Vec::new(),
        branches: Vec::new(),
        refers: Vec::new(),
        at: BTreeMap::new(),
        write_block: None,
        stored_arms: Vec::new(),
        template_locale: None,
    };
    let mut body = typed::Body::default();
    // A document's callable takes the document and the locale, the first
    // two; its fields, after them, are set from the document.
    let document = host.document.as_ref();
    let mut unpacked: Vec<LocalId> = Vec::new();
    for (id, local) in checker.facts.locals.iter().enumerate() {
        let field = document.is_some() && local.kind == LocalKind::Param && id > 1;
        body.locals.push(typed::Local {
            name: local.name.clone(),
            ty: type_ref(lookup, &local.ty),
            kind: if field {
                typed::LocalKind::Var
            } else {
                local_kind(local.kind)
            },
            start: local.span.start,
            end: local.span.end,
        });
        if field {
            unpacked.push(LocalId(id as u32));
        } else if local.kind == LocalKind::Param {
            body.params.push(LocalId(id as u32));
        }
    }
    let out = LocalId(body.locals.len() as u32);
    body.locals.push(typed::Local {
        name: TEMPLATE_OUT.to_string(),
        ty: TypeRef::Builtin(Prim::Text),
        kind: typed::LocalKind::VarMut,
        start: 0,
        end: 0,
    });
    let locale = checker
        .facts
        .locals
        .iter()
        .position(|local| local.name == "locale" && local.kind == LocalKind::Param)
        .map(|at| LocalId(at as u32));
    lower.template_locale = locale;
    let end = u32::from(template.syntax().text_range().end());
    let writing = Writing {
        out,
        locale,
        html,
        swaps: host.swaps.clone(),
    };
    let empty = lower.made(
        (0, 0),
        TypeRef::Builtin(Prim::Text),
        typed::Node::Expr(typed::Expr::Literal(Literal::Text(String::new()))),
    );
    let mut block = vec![lower.made(
        (0, 0),
        TypeRef::Builtin(Prim::Unit),
        typed::Node::Stmt(TypedStmt::Var {
            local: Some(out),
            value: Some(empty),
        }),
    )];
    // Each of a document's fields, read from the document it is given.
    if let Some(document) = document {
        let given = LocalId(0);
        let given_ty = body.locals[0].ty.clone();
        for local in &unpacked {
            let (name, ty) = {
                let local = &body.locals[local.0 as usize];
                (local.name.clone(), local.ty.clone())
            };
            let receiver = lower.made(
                (0, 0),
                given_ty.clone(),
                typed::Node::Expr(typed::Expr::Local(given)),
            );
            let field = crate::graph::field_key(lookup, &document.canonical, &[name]);
            let value = lower.made(
                (0, 0),
                ty,
                typed::Node::Expr(typed::Expr::Field { receiver, field }),
            );
            block.push(lower.made(
                (0, 0),
                TypeRef::Builtin(Prim::Unit),
                typed::Node::Stmt(TypedStmt::Var {
                    local: Some(*local),
                    value: Some(value),
                }),
            ));
        }
    }
    block.extend(lower.template_parts(template.template_body(), &writing));
    let mut written = lower.made(
        (end, end),
        TypeRef::Builtin(Prim::Text),
        typed::Node::Expr(typed::Expr::Local(out)),
    );
    // A document's HTML wrapped in the document layout, given the locale.
    if let Some(layout) = document.and_then(|document| document.layout.clone()) {
        let locale = locale.map(|locale| {
            let ty = body.locals[locale.0 as usize].ty.clone();
            lower.made(
                (end, end),
                ty,
                typed::Node::Expr(typed::Expr::Local(locale)),
            )
        });
        written = lower.made(
            (end, end),
            TypeRef::Builtin(Prim::Text),
            typed::Node::Expr(typed::Expr::Call {
                callee: Callee::Function(layout),
                args: vec![Some(written), locale],
                fallible: typed::Fallible::Never,
            }),
        );
    }
    block.push(lower.made(
        (end, end),
        TypeRef::Builtin(Prim::Unit),
        typed::Node::Stmt(TypedStmt::Return {
            value: Some(written),
        }),
    ));
    body.block = block;
    body.sites = lower.sites.into_iter().flatten().collect();
    body.pauses = false;
    body.branches = lower.branches;
    lower.refers.sort_by_key(|name| (name.start, name.end));
    lower.refers.dedup();
    body.names = lower.refers;
    body
}

/// What lowering a template writes with.
struct Writing {
    /// The local the text is written into.
    out: LocalId,
    /// The locale its translations and formatting write in.
    locale: Option<LocalId>,
    /// Whether values are escaped as HTML.
    html: bool,
    /// What is written in place of some of its own text.
    swaps: Vec<crate::emails::Swap>,
}

impl Writing {
    /// `text`, which starts at `start` in the template, as it is written.
    fn swapped(&self, text: &str, start: u32) -> String {
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for swap in &self.swaps {
            let at = |at: u32| at.checked_sub(start).map(|at| at as usize);
            let Some((from, to)) = at(swap.start).zip(at(swap.end)) else {
                continue;
            };
            let Some(before) = text.get(done..from).filter(|_| to <= text.len()) else {
                continue;
            };
            out.push_str(before);
            out.push_str(&swap.text);
            done = to;
        }
        out.push_str(text.get(done..).unwrap_or_default());
        out
    }
}

/// A callable's parameters, result, `fails` list and block.
fn parts(
    syntax: &SyntaxNode,
) -> (
    Option<ast::ParamList>,
    Option<ast::RetType>,
    Option<ast::FailsClause>,
    Option<ast::Block>,
) {
    if let Some(function) = ast::FunctionDecl::cast(syntax.clone()) {
        return (
            function.param_list(),
            function.ret_type(),
            function.fails_clause(),
            function.block(),
        );
    }
    if let Some(action) = ast::ActionDecl::cast(syntax.clone()) {
        return (
            action.param_list(),
            action.ret_type(),
            action.fails_clause(),
            action.block(),
        );
    }
    if let Some(fixture) = ast::FixtureDecl::cast(syntax.clone()) {
        return (
            fixture.param_list(),
            fixture.ret_type(),
            None,
            fixture.block(),
        );
    }
    if let Some(test) = ast::TestDecl::cast(syntax.clone()) {
        return (None, None, None, test.block());
    }
    if let Some(seed) = ast::SeedDecl::cast(syntax.clone()) {
        return (None, None, None, seed.block());
    }
    (None, None, None, None)
}

fn local_kind(kind: LocalKind) -> typed::LocalKind {
    match kind {
        LocalKind::Param => typed::LocalKind::Param,
        LocalKind::Var => typed::LocalKind::Var,
        LocalKind::VarMut => typed::LocalKind::VarMut,
        LocalKind::Item => typed::LocalKind::Item,
        LocalKind::Binding => typed::LocalKind::Binding,
        LocalKind::Inline => typed::LocalKind::Inline,
    }
}

fn literal(value: &Const) -> Option<Literal> {
    value.literal()
}

/// A literal's own type, when no position gave it one.
fn literal_type(value: &Const) -> Ty {
    match value {
        Const::Number { decimal: true, .. } => Ty::Prim(Prim::Decimal),
        Const::Number { .. } => Ty::Prim(Prim::Int),
        Const::Str(_) => Ty::Prim(Prim::Text),
        Const::Bool(_) => Ty::Prim(Prim::Bool),
        Const::Duration(_) => Ty::Prim(Prim::Duration),
        Const::Quantity(_) => value
            .quantity()
            .map_or(Ty::Error, |(unit, _)| Ty::Prim(Prim::Quantity(unit.kind))),
        Const::Percentage(_) => Ty::Prim(Prim::Percentage),
        Const::None => Ty::None,
        _ => Ty::Error,
    }
}

/// A node's range without the trivia beside it.
fn range(node: &SyntaxNode) -> (u32, u32) {
    let span = tree::node_span("", node);
    (span.start, span.end)
}

/// One arm of a construction an update by `id` works out from stored
/// fields, before the write knows the field it sets (area 6, "A one-step
/// update that refuses"; chunk Q2b).
struct StoredArm {
    stored: typed::StoredRule,
    failure: Key,
    fields: Vec<(Key, SiteId)>,
}

struct Lower<'a> {
    facts: &'a Facts,
    names: &'a dyn NameView,
    failures: &'a dyn FailureView,
    resolver: Resolver<'a>,
    lines: LineIndex,
    /// Each site once lowered; `None` while its children are.
    sites: Vec<Option<typed::Site>>,
    branches: Vec<Branch>,
    refers: Vec<typed::Name>,
    /// The site each expression became.
    at: BTreeMap<NodeKey, SiteId>,
    /// The block an `attempt` hands the write it is lowering.
    write_block: Option<ast::MemberList>,
    /// The arms of each construction over stored fields lowered since the
    /// update by `id` whose `set:` holds it asked (chunk Q2b).
    stored_arms: Vec<StoredArm>,
    /// In an email's template: the locale its translations and
    /// `text.format` write in, which they are given without `locale:`
    /// (area 16).
    template_locale: Option<LocalId>,
}

impl Lower<'_> {
    // --- names ------------------------------------------------------------

    fn refer(&mut self, node: &SyntaxNode, refers: Refers) {
        let (start, end) = range(node);
        self.refers.push(typed::Name { start, end, refers });
    }

    fn node(&mut self, node: &SyntaxNode, key: Option<Key>, uses: bool) {
        if let Some(key) = key {
            self.refer(node, Refers::Node { key, uses });
        }
    }

    /// The local a declared name brings in.
    fn declared(&mut self, name: &ast::Name) -> Option<LocalId> {
        let id = self.facts.declared.get(&node_key(name.syntax()))?;
        let id = LocalId(*id as u32);
        self.refer(name.syntax(), Refers::Local(id));
        Some(id)
    }

    /// The local a name reads.
    fn read(&mut self, name: &ast::NameRef) -> Option<LocalId> {
        let id = self.facts.reads.get(&node_key(name.syntax()))?;
        let id = LocalId(*id as u32);
        self.refer(name.syntax(), Refers::Local(id));
        Some(id)
    }

    /// A dotted name written as a type or a type's member: each name in it
    /// refers to what the names up to it mean, and the whole chain is a
    /// type the callable uses.
    fn path_names(&mut self, refs: &[ast::NameRef]) {
        let names: Vec<String> = refs.iter().filter_map(tree::name_ref_text).collect();
        if names.len() != refs.len() {
            return;
        }
        for (i, name) in refs.iter().enumerate() {
            let key = self.resolver.path(&names[..=i]);
            self.node(name.syntax(), key, i + 1 == refs.len());
        }
    }

    /// Every type a written type names: `List<Tag>`, `Note.id?`.
    fn type_names(&mut self, ty: &SyntaxNode) {
        for path in ty.descendants().filter_map(ast::Path::cast) {
            let refs: Vec<ast::NameRef> = path.name_refs().collect();
            self.path_names(&refs);
        }
    }

    /// The types, entities, fields and variants named inside something
    /// with no typed form yet (an entity write's block, area 6).
    fn scan(&mut self, node: &SyntaxNode) {
        for (named, key) in self.resolver.named(node) {
            // Each name of a dotted chain refers to what the names up to it
            // mean: `Verbosity` in `Verbosity.verbose` is the type.
            let refs: Vec<ast::NameRef> = match ast::Path::cast(named.clone()) {
                Some(path) => path.name_refs().collect(),
                None => Expr::cast(named.clone())
                    .and_then(|expr| dotted(&expr))
                    .map(|(first, rest)| std::iter::once(first).chain(rest).collect())
                    .unwrap_or_default(),
            };
            if refs.len() > 1 {
                self.path_names(&refs);
            } else {
                self.refer(&named, Refers::Node { key, uses: true });
            }
        }
        for name in node.descendants().filter_map(ast::NameRef::cast) {
            if self.facts.reads.contains_key(&node_key(name.syntax())) {
                self.read(&name);
            }
        }
    }

    fn type_key(&self, name: &str) -> Option<Key> {
        declaration_key(self.names, name)
    }

    fn ty(&self, ty: &Ty) -> TypeRef {
        type_ref(self.names, ty)
    }

    // --- sites ------------------------------------------------------------

    fn alloc(&mut self) -> usize {
        self.sites.push(None);
        self.sites.len() - 1
    }

    fn fill(&mut self, id: usize, node: &SyntaxNode, ty: TypeRef, site: typed::Node) {
        let (start, end) = range(node);
        let pauses = Self::pauses(&site);
        self.sites[id] = Some(typed::Site {
            start,
            end,
            line: self.lines.line(start),
            ty,
            node: site,
            pauses,
        });
    }

    /// Whether a site can pause (docs/compiler-runtime.md §2.5): an effect,
    /// or a call into the runtime's action boundary. Functions are pure
    /// (area 3), so calls to them, operations and constructions never do.
    fn pauses(site: &typed::Node) -> bool {
        match site {
            typed::Node::Stmt(TypedStmt::Emit { .. }) => true,
            typed::Node::Expr(typed::Expr::Call { callee, .. }) => matches!(
                callee,
                Callee::Action(_)
                    | Callee::Fixture(_)
                    | Callee::Query(_)
                    | Callee::Entity { .. }
                    | Callee::Session(_)
                    | Callee::Webhooks { .. }
                    | Callee::Batch(_)
                    | Callee::Files { .. }
                    | Callee::Matter { .. }
                    | Callee::MatterCall { .. }
                    | Callee::Provider { .. }
                    | Callee::PackageAction { .. }
                    | Callee::Pdf { .. }
                    | Callee::Generate { .. }
                    | Callee::Stream { .. }
                    | Callee::Embed { .. }
                    | Callee::GrantDisconnect { .. }
                    | Callee::FakeGrant { .. }
            ),
            // `create`, `update` and `delete` write a record, and a
            // route test's request goes through the HTTP boundary.
            typed::Node::Expr(
                typed::Expr::Write { .. }
                | typed::Expr::Request { .. }
                | typed::Expr::Download { .. }
                | typed::Expr::Upload { .. },
            ) => true,
            typed::Node::Expr(
                typed::Expr::Now | typed::Expr::SentEmails | typed::Expr::Made { .. },
            ) => true,
            _ => false,
        }
    }

    fn branch(&mut self, of: usize, node: &SyntaxNode) -> BranchId {
        let (start, end) = range(node);
        self.branches.push(Branch {
            of: SiteId(of as u32),
            start,
            end,
            line: self.lines.line(start),
        });
        BranchId(self.branches.len() as u32 - 1)
    }

    // --- templates (area 16) ---------------------------------------------

    /// The type of local `local`.
    fn local_type(&self, local: LocalId) -> TypeRef {
        self.facts
            .locals
            .get(local.0 as usize)
            .map_or(TypeRef::Builtin(Prim::Unit), |fact| self.ty(&fact.ty))
    }

    /// A document and its `locale:`, lowered in the order its template's
    /// callable takes them (area 16, "Documents").
    fn document_args(&mut self, arguments: &[ast::Arg]) -> Vec<Option<SiteId>> {
        let mut value = None;
        let mut locale = None;
        for arg in arguments {
            let Some(given) = arg.expr() else { continue };
            let lowered = Some(self.expr(&given));
            match arg.name().as_ref().and_then(tree::name_text).as_deref() {
                None => value = value.or(lowered),
                Some("locale") => locale = locale.or(lowered),
                Some(_) => {}
            }
        }
        vec![value, locale]
    }

    /// A site made by lowering rather than written: at `range`, of `ty`.
    fn made(&mut self, range: (u32, u32), ty: TypeRef, node: typed::Node) -> SiteId {
        let id = self.alloc();
        let pauses = Self::pauses(&node);
        self.sites[id] = Some(typed::Site {
            start: range.0,
            end: range.1,
            line: self.lines.line(range.0),
            ty,
            node,
            pauses,
        });
        SiteId(id as u32)
    }

    fn template_parts(
        &mut self,
        body: Option<ast::TemplateBody>,
        writing: &Writing,
    ) -> Vec<SiteId> {
        let mut out = Vec::new();
        for part in body.iter().flat_map(ast::TemplateBody::template_parts) {
            match part {
                ast::TemplatePart::TemplateLiteral(literal) => {
                    let Some(token) = literal.template_text_token() else {
                        continue;
                    };
                    let range = (
                        u32::from(token.text_range().start()),
                        u32::from(token.text_range().end()),
                    );
                    let piece = self.made(
                        range,
                        TypeRef::Builtin(Prim::Text),
                        typed::Node::Expr(typed::Expr::Literal(Literal::Text(
                            writing.swapped(token.text(), range.0),
                        ))),
                    );
                    out.push(self.written(piece, range, writing));
                }
                ast::TemplatePart::TemplateValue(value) => {
                    let Some(expr) = value.expr() else { continue };
                    let range = range(value.syntax());
                    let Some(piece) = self.template_piece(&expr, writing) else {
                        continue;
                    };
                    out.push(self.written(piece, range, writing));
                }
                ast::TemplatePart::TemplateIf(branch) => {
                    out.push(self.template_if(&branch, writing));
                }
                ast::TemplatePart::TemplateFor(each) => {
                    let at = range(each.syntax());
                    let tag = each.template_for_tag();
                    let list = tag
                        .as_ref()
                        .and_then(ast::TemplateForTag::expr)
                        .map(|list| self.expr(&list));
                    let item = tag
                        .as_ref()
                        .and_then(ast::TemplateForTag::name)
                        .and_then(|name| self.declared(&name));
                    let body = self.template_parts(each.template_body(), writing);
                    out.push(self.made(
                        at,
                        TypeRef::Builtin(Prim::Unit),
                        typed::Node::Stmt(TypedStmt::For { item, list, body }),
                    ));
                }
                ast::TemplatePart::TemplateInclude(include) => {
                    let range = range(include.syntax());
                    let Some(piece) = self.template_include(&include, writing) else {
                        continue;
                    };
                    out.push(self.written(piece, range, writing));
                }
            }
        }
        out
    }

    /// `{{ include name(...) }}` (chunk 7.3c): a call of the partial's
    /// template, given the including template's locale and then each of
    /// its fields, `none` for one left out; what it writes is written as
    /// it is, its own values escaped already.
    fn template_include(
        &mut self,
        include: &ast::TemplateInclude,
        writing: &Writing,
    ) -> Option<SiteId> {
        let Some(Expr::CallExpr(call)) = include.expr() else {
            return None;
        };
        let fact = self.facts.includes.get(&node_key(call.syntax()))?.clone();
        let at = range(call.syntax());
        let arguments: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let mut args = Vec::with_capacity(fact.args.len() + 1);
        args.push(writing.locale.map(|local| {
            let ty = self.local_type(local);
            self.made(at, ty, typed::Node::Expr(typed::Expr::Local(local)))
        }));
        for given in &fact.args {
            let value = given
                .and_then(|index| arguments.get(index))
                .and_then(ast::Arg::expr);
            args.push(Some(match value {
                Some(value) => self.expr(&value),
                None => self.made(
                    at,
                    TypeRef::Builtin(Prim::Unit),
                    typed::Node::Expr(typed::Expr::Literal(Literal::None)),
                ),
            }));
        }
        Some(self.made(
            at,
            TypeRef::Builtin(Prim::Text),
            typed::Node::Expr(typed::Expr::Call {
                callee: Callee::Function(fact.key),
                args,
                fallible: typed::Fallible::Never,
            }),
        ))
    }

    /// `{{ if (...) }} ... {{ else if (...) }} ... {{ else }} ... {{ /if }}`
    /// as one `if` chain.
    fn template_if(&mut self, branch: &ast::TemplateIf, writing: &Writing) -> SiteId {
        let id = self.alloc();
        let mut arms = Vec::new();
        let mut otherwise = None;
        for block in super::present::blocks(branch) {
            let condition = block.condition.as_ref().map(|asked| self.expr(asked));
            let conditional = condition.is_some()
                || ast::TemplateElse::cast(block.node.clone()).is_none_or(|other| {
                    other
                        .template_else_tag()
                        .is_some_and(|tag| tag.if_kw_token().is_some())
                });
            let at = self.branch(id, &block.node);
            let body = self.template_parts(block.body, writing);
            let then = self.present(&block.node, at, body);
            if !conditional {
                otherwise = Some((at, then));
                break;
            }
            arms.push(typed::IfArm {
                condition,
                then,
                branch: at,
            });
        }
        let (otherwise_branch, otherwise) = match otherwise {
            Some(found) => found,
            None => (self.branch(id, branch.syntax()), Vec::new()),
        };
        self.fill(
            id,
            branch.syntax(),
            TypeRef::Builtin(Prim::Unit),
            typed::Node::Stmt(TypedStmt::If {
                arms,
                otherwise,
                otherwise_branch,
            }),
        );
        SiteId(id as u32)
    }

    /// `body`, the statements of the block `node`, inside a `match` on each
    /// value it reads that its conditions say is there. `none` can't be
    /// reached, so both arms are the block's own branch.
    fn present(
        &mut self,
        node: &SyntaxNode,
        branch: BranchId,
        mut body: Vec<SiteId>,
    ) -> Vec<SiteId> {
        let held = self
            .facts
            .present
            .get(&node_key(node))
            .cloned()
            .unwrap_or_default();
        let unit = || TypeRef::Builtin(Prim::Unit);
        for (asked, local) in held.iter().rev() {
            let at = range(asked.syntax());
            let subject = self.expr(asked);
            let arm = |pattern, binding, body| typed::Arm {
                pattern,
                binding,
                body,
                branch,
            };
            let matched = typed::Expr::Match {
                subject: Some(subject),
                outcome: false,
                arms: vec![
                    arm(
                        Pattern::Some,
                        Some(LocalId(*local as u32)),
                        ArmBody::Block(body),
                    ),
                    arm(Pattern::None, None, ArmBody::Block(Vec::new())),
                ],
            };
            let value = Some(self.made(at, unit(), typed::Node::Expr(matched)));
            let stmt = typed::Node::Stmt(TypedStmt::Expr { value });
            body = vec![self.made(at, unit(), stmt)];
        }
        body
    }

    /// `written = written + piece`.
    fn written(&mut self, piece: SiteId, range: (u32, u32), writing: &Writing) -> SiteId {
        let text = TypeRef::Builtin(Prim::Text);
        let read = self.made(
            range,
            text.clone(),
            typed::Node::Expr(typed::Expr::Local(writing.out)),
        );
        let joined = self.made(
            range,
            text,
            typed::Node::Expr(typed::Expr::Binary {
                op: BinaryOp::Add,
                lhs: read,
                rhs: piece,
            }),
        );
        self.made(
            range,
            TypeRef::Builtin(Prim::Unit),
            typed::Node::Stmt(TypedStmt::Assign {
                local: Some(writing.out),
                value: Some(joined),
            }),
        )
    }

    /// The text `{{ value }}` writes: the value as the check decided to
    /// write it, escaped in HTML unless it is `Html`.
    fn template_piece(&mut self, expr: &Expr, writing: &Writing) -> Option<SiteId> {
        use super::template::TemplateWrite;
        let write = self
            .facts
            .template_writes
            .get(&node_key(expr.syntax()))?
            .clone();
        let at = range(expr.syntax());
        let text = TypeRef::Builtin(Prim::Text);
        let locale = |lower: &mut Self| {
            writing.locale.map(|local| {
                let ty = lower.local_type(local);
                lower.made(at, ty, typed::Node::Expr(typed::Expr::Local(local)))
            })
        };
        let piece = match write {
            TemplateWrite::Html => return Some(self.expr(expr)),
            TemplateWrite::Text => self.expr(expr),
            TemplateWrite::AppName(name) => {
                self.scan(expr.syntax());
                self.made(
                    at,
                    text.clone(),
                    typed::Node::Expr(typed::Expr::Literal(Literal::Text(name))),
                )
            }
            TemplateWrite::Number => {
                let value = self.expr(expr);
                let params = jadpo_std::Op::TextFormat.operation().params;
                let mut args: Vec<Option<SiteId>> = vec![None; params.len()];
                if let Some(place) = args.first_mut() {
                    *place = Some(value);
                }
                if let Some(place) = args.get_mut(1) {
                    *place = locale(self);
                }
                // `standard`, which the checker fills: no standard type.
                if let Some((place, _)) = args
                    .iter_mut()
                    .zip(params)
                    .find(|(_, param)| param.implicit)
                {
                    *place = Some(self.made(
                        at,
                        TypeRef::Builtin(Prim::Unit),
                        typed::Node::Expr(typed::Expr::Literal(Literal::None)),
                    ));
                }
                self.made(
                    at,
                    text.clone(),
                    typed::Node::Expr(typed::Expr::Call {
                        callee: Callee::Std(jadpo_std::Op::TextFormat),
                        args,
                        fallible: typed::Fallible::Never,
                    }),
                )
            }
            TemplateWrite::Enum(key) => {
                let value = self.expr(expr);
                let locale = locale(self);
                self.made(
                    at,
                    text.clone(),
                    typed::Node::Expr(typed::Expr::Call {
                        callee: Callee::Translation(key),
                        args: vec![locale, Some(value)],
                        fallible: typed::Fallible::Never,
                    }),
                )
            }
            TemplateWrite::Word(local) => {
                self.scan(expr.syntax());
                self.made(
                    at,
                    text.clone(),
                    typed::Node::Expr(typed::Expr::Local(LocalId(local as u32))),
                )
            }
            TemplateWrite::Plain => {
                let value = self.expr(expr);
                let params = jadpo_std::Op::TextFrom.operation().params;
                let mut args: Vec<Option<SiteId>> = vec![None; params.len()];
                if let Some(place) = args.first_mut() {
                    *place = Some(value);
                }
                self.made(
                    at,
                    text.clone(),
                    typed::Node::Expr(typed::Expr::Call {
                        callee: Callee::Std(jadpo_std::Op::TextFrom),
                        args,
                        fallible: typed::Fallible::Never,
                    }),
                )
            }
            TemplateWrite::Named(host, variants) => {
                let subject = self.expr(expr);
                let of = self.sites.len() - 1;
                let arms = variants
                    .into_iter()
                    .map(|(variant, sent)| {
                        let branch = self.branch(of, expr.syntax());
                        let sent = typed::Expr::Literal(Literal::Text(sent));
                        typed::Arm {
                            pattern: Pattern::Variant(variant_key(self.names, &host, &variant)),
                            binding: None,
                            body: ArmBody::Value(self.made(
                                at,
                                text.clone(),
                                typed::Node::Expr(sent),
                            )),
                            branch,
                        }
                    })
                    .collect();
                self.made(
                    at,
                    text.clone(),
                    typed::Node::Expr(typed::Expr::Match {
                        subject: Some(subject),
                        outcome: false,
                        arms,
                    }),
                )
            }
            TemplateWrite::Direction => {
                self.scan(expr.syntax());
                let of = locale(self);
                let shown = self.ty(&Ty::Named(jadpo_std::TextDirection::NAME.to_string()));
                let direction = self.made(
                    at,
                    shown,
                    typed::Node::Expr(typed::Expr::Call {
                        callee: Callee::Std(jadpo_std::Op::LocaleDirection),
                        args: vec![of],
                        fallible: typed::Fallible::Never,
                    }),
                );
                let locale = locale(self);
                self.made(
                    at,
                    text.clone(),
                    typed::Node::Expr(typed::Expr::Call {
                        callee: Callee::Translation(super::template::DIRECTION_WORDING.to_string()),
                        args: vec![locale, Some(direction)],
                        fallible: typed::Fallible::Never,
                    }),
                )
            }
        };
        if !writing.html {
            return Some(piece);
        }
        Some(self.made(
            at,
            text,
            typed::Node::Expr(typed::Expr::Call {
                callee: Callee::Escape,
                args: vec![Some(piece)],
                fallible: typed::Fallible::Never,
            }),
        ))
    }

    // --- statements -------------------------------------------------------

    fn block(&mut self, block: Option<ast::Block>) -> Vec<SiteId> {
        let mut out = Vec::new();
        for item in block.iter().flat_map(ast::Block::block_items) {
            match item {
                BlockItem::Stmt(stmt) => out.push(self.stmt(&stmt)),
                BlockItem::Member(member) => {
                    self.scan(member.syntax());
                    out.extend(self.fakes(&member));
                }
                BlockItem::Elision(_) => {}
            }
        }
        out
    }

    /// A test's `fakes:` (area 13; chunk 7.2d): each answer the check
    /// read, in order, a statement scripting it, which runs before the
    /// test's first statement.
    fn fakes(&mut self, member: &ast::Member) -> Vec<SiteId> {
        let mut out = Vec::new();
        for item in member
            .block()
            .iter()
            .flat_map(ast::MemberList::member_items)
        {
            let ast::MemberItem::Member(entry) = item else {
                continue;
            };
            // A store of files is told one thing, written bare (area 13,
            // "Files"); an operation's answers are a list.
            let answers: Vec<Expr> = match entry.value() {
                Some(Expr::ListExpr(list)) => list.exprs().collect(),
                Some(told @ Expr::NameRef(_)) => vec![told],
                _ => continue,
            };
            for answer in answers {
                if let Some((prompt, scripted)) =
                    self.facts.ai_fakes.get(&node_key(answer.syntax())).cloned()
                {
                    out.push(self.ai_fake(&answer, prompt, scripted));
                    continue;
                }
                let Some(fact) = self.facts.fakes.get(&node_key(answer.syntax())).cloned() else {
                    continue;
                };
                let stmt = self.alloc();
                let call = self.alloc();
                let args = if fact.answer == typed::FakeAnswer::Value {
                    vec![Some(self.expr(&answer))]
                } else {
                    Vec::new()
                };
                self.fill(
                    call,
                    answer.syntax(),
                    TypeRef::Builtin(Prim::Unit),
                    typed::Node::Expr(typed::Expr::Call {
                        callee: Callee::Fake {
                            connection: fact.connection,
                            operation: fact.operation,
                            answer: fact.answer,
                        },
                        args,
                        fallible: typed::Fallible::Never,
                    }),
                );
                self.fill(
                    stmt,
                    answer.syntax(),
                    TypeRef::Builtin(Prim::Unit),
                    typed::Node::Stmt(TypedStmt::Expr {
                        value: Some(SiteId(call as u32)),
                    }),
                );
                out.push(SiteId(stmt as u32));
            }
        }
        out
    }

    /// One answer a test's `fakes: { ai.<prompt>: }` scripts (area 21;
    /// chunk 5.5v3): a statement giving it to the `ai` fake, with its
    /// value, or `raw(...)`'s text, as the call's one argument.
    fn ai_fake(&mut self, answer: &Expr, prompt: String, scripted: typed::AiFakeAnswer) -> SiteId {
        let stmt = self.alloc();
        let call = self.alloc();
        let args = match (&scripted, answer) {
            (typed::AiFakeAnswer::Value, _) => vec![Some(self.expr(answer))],
            (typed::AiFakeAnswer::Raw | typed::AiFakeAnswer::Partial(_), Expr::CallExpr(raw)) => {
                let text = raw
                    .arg_list()
                    .iter()
                    .flat_map(ast::ArgList::args)
                    .next()
                    .and_then(|arg| arg.expr());
                vec![text.map(|text| self.expr(&text))]
            }
            _ => Vec::new(),
        };
        self.fill(
            call,
            answer.syntax(),
            TypeRef::Builtin(Prim::Unit),
            typed::Node::Expr(typed::Expr::Call {
                callee: Callee::AiFake {
                    prompt,
                    answer: scripted,
                },
                args,
                fallible: typed::Fallible::Never,
            }),
        );
        self.fill(
            stmt,
            answer.syntax(),
            TypeRef::Builtin(Prim::Unit),
            typed::Node::Stmt(TypedStmt::Expr {
                value: Some(SiteId(call as u32)),
            }),
        );
        SiteId(stmt as u32)
    }

    fn stmt(&mut self, stmt: &Stmt) -> SiteId {
        let id = self.alloc();
        let lowered = match stmt {
            Stmt::VarStmt(var) => {
                if let Some(ty) = var.ty() {
                    self.type_names(ty.syntax());
                }
                let value = var.expr().map(|value| self.expr(&value));
                let local = var.name().and_then(|name| self.declared(&name));
                TypedStmt::Var { local, value }
            }
            Stmt::AssignStmt(assign) => {
                let local = match assign.target() {
                    Some(Expr::NameRef(name)) => self.read(&name),
                    Some(other) => {
                        self.scan(other.syntax());
                        None
                    }
                    None => None,
                };
                let value = assign.value().map(|value| self.expr(&value));
                TypedStmt::Assign { local, value }
            }
            Stmt::ReturnStmt(ret) => TypedStmt::Return {
                value: ret.expr().map(|value| self.expr(&value)),
            },
            Stmt::IfStmt(branch) => self.if_stmt(id, branch),
            Stmt::ForStmt(each) => {
                let list = each.expr().map(|list| self.expr(&list));
                let item = each.name().and_then(|name| self.declared(&name));
                let body = self.block(each.block());
                TypedStmt::For { item, list, body }
            }
            Stmt::EmitStmt(emit) => TypedStmt::Emit {
                value: emit.expr().map(|value| self.expr(&value)),
            },
            Stmt::AssertStmt(assert) => {
                let value = match assert.expr() {
                    Some(value) if assert.sent_kw_token().is_some() => Some(self.sent(&value)),
                    Some(value) => Some(self.expr(&value)),
                    None => None,
                };
                let fails = assert.assert_fails().and_then(|fails| fails.ty());
                if let Some(ty) = &fails {
                    self.type_names(ty.syntax());
                }
                TypedStmt::Assert {
                    value,
                    fails: fails.map(|ty| {
                        let written = tree::written(ty.syntax());
                        self.type_key(&written)
                            .filter(|_| self.failures.is_declared_failure(&written))
                            .map_or(TypeRef::Written(written), TypeRef::Node)
                    }),
                }
            }
            Stmt::ExprStmt(expr) => TypedStmt::Expr {
                value: expr.expr().map(|value| self.expr(&value)),
            },
        };
        self.fill(
            id,
            stmt.syntax(),
            TypeRef::Builtin(Prim::Unit),
            typed::Node::Stmt(lowered),
        );
        SiteId(id as u32)
    }

    /// `assert sent Channel(key)`'s value, or `assert sent Channel(key) ==
    /// message`'s (area 12, "Channels in tests"; chunk WS2): one call,
    /// whether that was sent, its values the key and the message compared.
    fn sent(&mut self, value: &Expr) -> SiteId {
        let call = match value {
            Expr::CallExpr(call) => Some(call.clone()),
            Expr::BinExpr(bin) => match bin.lhs() {
                Some(Expr::CallExpr(call)) => Some(call),
                _ => None,
            },
            _ => None,
        };
        let fact = call
            .as_ref()
            .and_then(|call| self.facts.sent.get(&node_key(call.syntax())).cloned());
        let (Some(call), Some((channel, compared))) = (call, fact) else {
            return self.expr(value);
        };
        if let Some(Expr::NameRef(head)) = call.expr() {
            self.path_names(&[head]);
        }
        let mut args: Vec<Option<SiteId>> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .map(|arg| arg.expr().map(|key| self.expr(&key)))
            .collect();
        if compared.is_some()
            && let Expr::BinExpr(bin) = value
        {
            args.push(bin.rhs().map(|message| self.expr(&message)));
        }
        let id = self.alloc();
        self.at.insert(node_key(value.syntax()), SiteId(id as u32));
        let lowered = match self.type_key(&channel) {
            Some(channel) => typed::Expr::Call {
                callee: Callee::ChannelSent { channel },
                args,
                fallible: typed::Fallible::Never,
            },
            None => typed::Expr::Unchecked,
        };
        let ty = self.ty(&Ty::Prim(Prim::Bool));
        self.fill(id, value.syntax(), ty, typed::Node::Expr(lowered));
        SiteId(id as u32)
    }

    /// An `if` chain as one flat list: each condition with its block, then
    /// the `else`, without recursing however long the chain is.
    fn if_stmt(&mut self, id: usize, branch: &ast::IfStmt) -> TypedStmt {
        let mut arms = Vec::new();
        let first = (branch.condition(), branch.block(), branch.syntax().clone());
        let rest = branch
            .else_ifs()
            .map(|next| (next.condition(), next.block(), next.syntax().clone()));
        for (condition, block, node) in std::iter::once(first).chain(rest) {
            let condition = condition
                .and_then(|c| c.expr())
                .map(|condition| self.expr(&condition));
            let at = match &block {
                Some(block) => self.branch(id, block.syntax()),
                None => self.branch(id, &node),
            };
            let then = self.block(block);
            arms.push(typed::IfArm {
                condition,
                then,
                branch: at,
            });
        }
        let (otherwise_branch, otherwise) = match branch.else_branch() {
            Some(otherwise) => {
                let at = self.branch(id, otherwise.syntax());
                (at, self.block(otherwise.block()))
            }
            // The way past an `if` without `else` is a branch too.
            None => (self.branch(id, branch.syntax()), Vec::new()),
        };
        TypedStmt::If {
            arms,
            otherwise,
            otherwise_branch,
        }
    }

    // --- expressions ------------------------------------------------------

    fn type_of(&self, expr: &Expr) -> Ty {
        let key = node_key(expr.syntax());
        if let Some(ty) = self.facts.types.get(&key) {
            return ty.clone();
        }
        if let Some((host, path)) = self.facts.fields.get(&key) {
            return self.resolver.table.field_type(host, path);
        }
        match expr {
            Expr::Literal(_) | Expr::PrefixExpr(_) => literal_type(&Const::from_expr(expr)),
            _ => Ty::Error,
        }
    }

    fn expr(&mut self, expr: &Expr) -> SiteId {
        if let Expr::ParenExpr(paren) = expr
            && let Some(inner) = paren.expr()
        {
            return self.expr(&inner);
        }
        // `Stock(Product.stock - ordered) { min: OutOfStock }` in an update
        // by `id`: the construction, whose arms go to the write (chunk
        // Q2b).
        if let Expr::RecordExpr(record) = expr
            && let Some(refusing) = self.facts.refusing.get(&node_key(record.syntax()))
            && let Some(head @ Expr::CallExpr(_)) = record.expr()
        {
            let mapped = refusing.mapped.clone();
            let construction = self.expr(&head);
            self.stored_rule_arms(construction, record.member_list(), &mapped);
            return construction;
        }
        // What a template's condition says is there is read from the local
        // that holds it, still referring to what it is written as.
        if let Some(held) = self.facts.narrowed.get(&node_key(expr.syntax())) {
            self.scan(expr.syntax());
            let held = LocalId(*held as u32);
            let ty = self.local_type(held);
            let read = typed::Node::Expr(typed::Expr::Local(held));
            return self.made(range(expr.syntax()), ty, read);
        }
        let id = self.alloc();
        self.at.insert(node_key(expr.syntax()), SiteId(id as u32));
        let ty = self.type_of(expr);
        let lowered = self.expr_node(expr);
        let ty = self.ty(&ty);
        self.fill(id, expr.syntax(), ty, typed::Node::Expr(lowered));
        SiteId(id as u32)
    }

    /// Each construction a condition proves a rule of, with the
    /// comparisons that prove it, in source order.
    fn proofs(&self) -> Vec<typed::Proof> {
        let mut out: Vec<typed::Proof> = self
            .facts
            .proofs
            .iter()
            .filter_map(|(key, proved)| {
                let site = *self.at.get(key)?;
                let mut by: Vec<SiteId> = proved
                    .iter()
                    .flat_map(|(_, by)| by.iter())
                    .filter_map(|origin| self.at.get(&origin.key).copied())
                    .collect();
                by.sort_unstable();
                by.dedup();
                Some(typed::Proof { site, by })
            })
            .collect();
        out.sort_by_key(|proof| proof.site);
        out
    }

    fn expr_node(&mut self, expr: &Expr) -> typed::Expr {
        let key = node_key(expr.syntax());
        // A format is given to its operation as its text (area 10); the
        // names it is written with still refer to what they name.
        if let Some(format) = self.facts.formats.get(&key).cloned() {
            self.scan(expr.syntax());
            return typed::Expr::Literal(Literal::Text(format));
        }
        match expr {
            Expr::Literal(_) => self.literal(expr),
            Expr::PrefixExpr(prefix) => {
                let negative = prefix.op().map(|t| t.kind()) == Some(SyntaxKind::MINUS);
                if negative && matches!(prefix.expr(), Some(Expr::Literal(_))) {
                    return self.literal(expr);
                }
                match prefix.expr() {
                    Some(operand) => typed::Expr::Unary {
                        op: if negative {
                            UnaryOp::Negate
                        } else {
                            UnaryOp::Not
                        },
                        operand: self.expr(&operand),
                    },
                    None => typed::Expr::Unchecked,
                }
            }
            Expr::NameRef(name) => match self.read(name) {
                Some(local) => typed::Expr::Local(local),
                None if let Some(constant) = self.constant(expr) => constant,
                None => {
                    self.scan(expr.syntax());
                    typed::Expr::Unchecked
                }
            },
            // What a route test's socket heard (area 7; chunk WS2).
            Expr::FieldExpr(field) if self.facts.received.contains(&node_key(field.syntax())) => {
                typed::Expr::Call {
                    callee: Callee::SocketReceived,
                    args: vec![field.expr().map(|socket| self.expr(&socket))],
                    fallible: typed::Fallible::Never,
                }
            }
            Expr::FieldExpr(field) => self.field(expr, field),
            Expr::CallExpr(call) => self.call(call),
            Expr::RecordExpr(record) => self.record(record),
            Expr::ListExpr(list) => typed::Expr::List {
                items: list.exprs().map(|item| self.expr(&item)).collect(),
            },
            Expr::MapExpr(map) => typed::Expr::Map {
                entries: map
                    .entries()
                    .filter_map(|entry| Some((entry.key()?, entry.value()?)))
                    .map(|(key, value)| (self.expr(&key), self.expr(&value)))
                    .collect(),
            },
            Expr::BinExpr(binary) => {
                let op = binary
                    .op()
                    .and_then(|token| BinaryOp::from_token(token.text()));
                match (op, binary.lhs(), binary.rhs()) {
                    (Some(op), Some(lhs), Some(rhs)) => typed::Expr::Binary {
                        op,
                        lhs: self.expr(&lhs),
                        rhs: self.expr(&rhs),
                    },
                    _ => {
                        self.scan(expr.syntax());
                        typed::Expr::Unchecked
                    }
                }
            }
            Expr::MatchExpr(subject) => self.match_expr(subject),
            Expr::AttemptExpr(attempt) => {
                let write = matches!(attempt.expr(), Some(Expr::CallExpr(call))
                    if self.facts.writes.contains_key(&node_key(call.syntax())));
                if write {
                    // The block is the write's, lowered with it.
                    self.write_block = attempt.member_list();
                    let inner = attempt.expr().map(|inner| self.expr(&inner));
                    self.write_block = None;
                    return typed::Expr::Attempt {
                        inner,
                        arms: Vec::new(),
                    };
                }
                let inner = attempt.expr().map(|inner| self.expr(&inner));
                // An object literal's arms name the rules across its
                // fields, its only rules (area 2, "Rules across fields").
                let across = matches!(attempt.expr(), Some(Expr::RecordExpr(record))
                    if self.facts.builds.contains_key(&node_key(record.syntax())));
                // A provider's operation's arms name its package failures'
                // codes (area 11, chunk 7.2c), never the language's rules.
                let provider = matches!(attempt.expr(), Some(Expr::CallExpr(call))
                    if matches!(self.facts.reaches.get(&node_key(call.syntax())), Some(Reach::Provider { own: false, .. })));
                let across = across || provider;
                // The arms follow the call, so their sites do too.
                let mapped = self.facts.mapped.get(&key).cloned().unwrap_or_default();
                let mut arms = Vec::new();
                for (name, member) in tree::members(attempt.member_list()) {
                    let rule = tree::name_text(&name).unwrap_or_default();
                    let rule = (rule != "invalid").then_some(rule);
                    let failure = mapped
                        .iter()
                        .find(|(key, _)| *key == rule)
                        .map(|(_, failure)| failure.clone());
                    let failure_key = failure.as_deref().and_then(|f| self.type_key(f));
                    let fields = match (member.value(), &failure) {
                        (Some(Expr::RecordExpr(record)), Some(failure)) => {
                            if let Some(Expr::NameRef(name)) = record.expr() {
                                self.path_names(&[name]);
                            }
                            self.fields_given(record.member_list(), failure, &[])
                        }
                        (Some(value), _) => {
                            self.scan(value.syntax());
                            Vec::new()
                        }
                        (None, _) => Vec::new(),
                    };
                    // An arm keyed by no rule of the language names a rule
                    // across an object's parts, a standard object's that
                    // `text.parse` reads (chunk 5.5t2); one naming no rule
                    // at all is reported, and maps nothing.
                    let keyed = rule.as_deref().map(RuleKey::from_word);
                    let named = match keyed {
                        _ if across => rule.clone(),
                        Some(None) => rule.clone(),
                        _ => None,
                    };
                    let rule = match keyed {
                        _ if across => None,
                        Some(Some(key)) => Some(key),
                        _ => None,
                    };
                    // `json.read`'s first problem, for the failure's
                    // `problem: DecodeProblem` field (area 19).
                    let written = rule.map_or("invalid", |key| key.word());
                    let problem = match &failure {
                        Some(failure)
                            if self.facts.receives.contains(&(key, written.to_string())) =>
                        {
                            Some(field_key(
                                self.names,
                                failure,
                                &[jadpo_std::http::DECODE_PROBLEM_FIELD.to_string()],
                            ))
                        }
                        _ => None,
                    };
                    if let Some(failure) = failure_key {
                        arms.push(typed::RuleArm {
                            rule,
                            named,
                            failure,
                            fields,
                            problem,
                        });
                    }
                }
                typed::Expr::Attempt { inner, arms }
            }
            Expr::RejectExpr(reject) => self.reject(reject),
            Expr::PropagateExpr(_) => typed::Expr::Propagate {
                failure: self
                    .facts
                    .propagates
                    .get(&key)
                    .and_then(|failure| self.type_key(failure)),
            },
            Expr::LambdaExpr(lambda) => {
                let params = lambda
                    .names()
                    .filter_map(|name| self.declared(&name))
                    .collect();
                let body = lambda.expr().map(|body| self.expr(&body));
                typed::Expr::Inline { params, body }
            }
            Expr::ParenExpr(_)
            | Expr::OrderedExpr(_)
            | Expr::RoutePathExpr(_)
            | Expr::RouteRefExpr(_)
            | Expr::GenericExpr(_)
            | Expr::NullableExpr(_)
            | Expr::ElisionExpr(_)
            | Expr::HoleExpr(_) => {
                self.scan(expr.syntax());
                typed::Expr::Unchecked
            }
        }
    }

    fn literal(&mut self, expr: &Expr) -> typed::Expr {
        literal(&Const::from_expr(expr)).map_or(typed::Expr::Unchecked, typed::Expr::Literal)
    }

    /// A read of a constant (area 3), naming it, and its library.
    fn constant(&mut self, expr: &Expr) -> Option<typed::Expr> {
        let (library, name) = self.facts.constants.get(&node_key(expr.syntax()))?;
        let key = constant_key(self.names, library.as_deref(), name)?;
        if let Some((first, rest)) = dotted(expr) {
            // `deposits.cap_weeks` names its library first; a library's own
            // code reads `cap_weeks` bare, which names only the constant.
            if !rest.is_empty()
                && let Some(library) = library
                && let Some(lib) = self.names.library(library)
                && let Some(kind) = crate::graph::kind_of(&lib.kind)
            {
                let lib_key = self.names.registry().key(kind, library, None);
                self.node(first.syntax(), Some(lib_key), false);
            }
            let last = rest.last().unwrap_or(&first).clone();
            self.node(last.syntax(), Some(key.clone()), true);
        }
        Some(typed::Expr::Constant { constant: key })
    }

    /// `value.field`, a variant's data's field, or `Enum.variant`.
    fn field(&mut self, expr: &Expr, field: &ast::FieldExpr) -> typed::Expr {
        let key = node_key(expr.syntax());
        if let Some(constant) = self.constant(expr) {
            return constant;
        }
        // A scope a token is issued with, as the scope-token it reads
        // (chunk 10.13b).
        if let Some(token) = self.facts.scope_tokens.get(&key) {
            return typed::Expr::Literal(jadpo_graph::body::Literal::Text(token.clone()));
        }
        if let Some(name) = self.facts.flags.get(&key) {
            return typed::Expr::Flag {
                flag: self
                    .names
                    .registry()
                    .key(jadpo_graph::Kind::Flag, name, None),
                tenant: None,
            };
        }
        if let Some(name) = self.facts.settings.get(&key) {
            return typed::Expr::Config {
                field: self
                    .names
                    .registry()
                    .key(jadpo_graph::Kind::ConfigField, name, None),
            };
        }
        if self.facts.stored.contains(&key)
            && let Some((first, rest)) = dotted(expr)
        {
            let refs: Vec<ast::NameRef> = std::iter::once(first).chain(rest).collect();
            let names: Vec<String> = refs.iter().filter_map(tree::name_ref_text).collect();
            self.path_names(&refs);
            if let [entity, name] = names.as_slice() {
                return typed::Expr::Stored {
                    field: field_key(self.names, entity, std::slice::from_ref(name)),
                };
            }
        }
        // `Enum.all` (area 19): a list of every variant it lists.
        if let Some((host, listed)) = self.facts.all_variants.get(&key).cloned() {
            if let Some((first, rest)) = dotted(expr) {
                let refs: Vec<ast::NameRef> = std::iter::once(first).chain(rest).collect();
                self.path_names(&refs);
            }
            let ty = self.ty(&Ty::Named(host.clone()));
            let items = listed
                .iter()
                .map(|variant| {
                    let id = self.alloc();
                    let build = typed::Expr::Build {
                        callee: Callee::Variant(variant_key(self.names, &host, variant)),
                        fields: Vec::new(),
                        fallible: typed::Fallible::Never,
                    };
                    self.fill(id, expr.syntax(), ty.clone(), typed::Node::Expr(build));
                    SiteId(id as u32)
                })
                .collect();
            return typed::Expr::List { items };
        }
        if let Some((host, variant)) = self.facts.variants.get(&key).cloned() {
            if let Some((first, rest)) = dotted(expr) {
                let refs: Vec<ast::NameRef> = std::iter::once(first).chain(rest).collect();
                self.path_names(&refs);
            }
            return typed::Expr::Build {
                callee: Callee::Variant(variant_key(self.names, &host, &variant)),
                fields: Vec::new(),
                fallible: typed::Fallible::Never,
            };
        }
        if let Some((host, path)) = self.facts.fields.get(&key).cloned()
            && let Some(receiver) = field.expr()
        {
            let receiver = self.expr(&receiver);
            let field_key = field_key(self.names, &host, &path);
            if let Some(name) = field.name_ref() {
                self.node(name.syntax(), Some(field_key.clone()), false);
            }
            return typed::Expr::Field {
                receiver,
                field: field_key,
            };
        }
        self.scan(expr.syntax());
        if self.facts.effects.contains(&key) {
            return typed::Expr::Now;
        }
        if self.facts.sent_emails.contains(&key) {
            return typed::Expr::SentEmails;
        }
        // What a test's code asked a model with (area 21; chunk 5.5v3).
        if let Some(prompt) = self.facts.ai_requests.get(&key) {
            return typed::Expr::Call {
                callee: Callee::AiRequests {
                    prompt: prompt.clone(),
                },
                args: Vec::new(),
                fallible: typed::Fallible::Never,
            };
        }
        // What a test's code sent a provider (area 13).
        if let Some((connection, operation)) = self.facts.operation_requests.get(&key) {
            return typed::Expr::Call {
                callee: Callee::OperationRequests {
                    connection: connection.clone(),
                    operation: operation.clone(),
                },
                args: Vec::new(),
                fallible: typed::Fallible::Never,
            };
        }
        typed::Expr::Unchecked
    }

    fn call(&mut self, call: &ast::CallExpr) -> typed::Expr {
        let key = node_key(call.syntax());
        if let Some(fact) = self.facts.writes.get(&key) {
            let block = self.write_block.take().or_else(|| fact.block.clone());
            return self.write(fact, call.expr(), Some(call), block);
        }
        // A flag read for the tenant it names (area 16; chunk B17).
        if let Some(name) = self.facts.flags.get(&key).cloned() {
            let tenant = call
                .arg_list()
                .iter()
                .flat_map(ast::ArgList::args)
                .next()
                .and_then(|arg| arg.expr())
                .map(|value| self.expr(&value));
            return typed::Expr::Flag {
                flag: self
                    .names
                    .registry()
                    .key(jadpo_graph::Kind::Flag, &name, None),
                tenant,
            };
        }
        let reach = self
            .facts
            .reaches
            .get(&key)
            .cloned()
            .unwrap_or(Reach::Unknown);
        let callee = match &reach {
            Reach::Callable { kind, name, .. } => match self.type_key(name) {
                Some(key) => match kind {
                    jadpo_db::ItemKind::Function => Callee::Function(key),
                    jadpo_db::ItemKind::Query => Callee::Query(key),
                    jadpo_db::ItemKind::Fixture => Callee::Fixture(key),
                    _ => Callee::Action(key),
                },
                None => Callee::Unknown,
            },
            Reach::Library {
                library, function, ..
            } => Callee::LibraryFunction(library_function_key(
                self.names.registry(),
                &self.names.canonical(library),
                function,
            )),
            Reach::Std(op) => Callee::Std(*op),
            Reach::Construct(ty) => Callee::Construct(self.ty(ty)),
            Reach::Entity { entity, operation } => match self.type_key(entity) {
                Some(key) => Callee::Entity {
                    entity: key,
                    operation: operation.clone(),
                },
                None => Callee::Unknown,
            },
            Reach::Caller(kind) => Callee::Caller(*kind),
            Reach::Session(op) => Callee::Session(*op),
            Reach::Webhooks { entity, op } => match self.type_key(entity) {
                Some(key) => Callee::Webhooks {
                    entity: key,
                    op: *op,
                },
                None => Callee::Unknown,
            },
            Reach::Batch(op) => Callee::Batch(*op),
            Reach::Later(None) => Callee::Later {
                action: None,
                keyed: true,
            },
            Reach::Later(Some(action)) => match self.type_key(action) {
                Some(action) => Callee::Later {
                    action: Some(action),
                    keyed: self
                        .facts
                        .slots
                        .get(&key)
                        .is_some_and(|slots| slots.contains(&Some(1))),
                },
                None => Callee::Unknown,
            },
            Reach::Files(connection, op) => Callee::Files {
                connection: connection.clone(),
                op: *op,
            },
            Reach::Devices(connection, op) => Callee::Matter {
                connection: connection.clone(),
                op: *op,
            },
            Reach::Cluster(connection, call) => Callee::MatterCall {
                connection: connection.clone(),
                call: call.clone(),
            },
            Reach::Provider {
                connection,
                action: Some(action),
                ..
            } => match self.type_key(action) {
                Some(key) => Callee::PackageAction {
                    connection: connection.clone(),
                    action: key,
                },
                None => Callee::Unknown,
            },
            Reach::Provider {
                connection,
                operation,
                ..
            } => Callee::Provider {
                connection: connection.clone(),
                operation: operation.clone(),
            },
            Reach::GrantDisconnect(connection) => Callee::GrantDisconnect {
                connection: connection.clone(),
            },
            Reach::AdvanceClock => Callee::AdvanceClock,
            Reach::SocketSend => Callee::SocketSend,
            Reach::SocketClose => Callee::SocketClose,
            Reach::ChannelSend(channel) => match self.type_key(channel) {
                Some(channel) => Callee::ChannelSend { channel },
                None => Callee::Unknown,
            },
            Reach::Telemetry(recording) => Callee::Telemetry(recording.clone()),
            Reach::FixtureFile {
                store,
                path,
                file_type,
                name,
            } => Callee::FixtureFile {
                store: store.clone(),
                path: path.clone(),
                file_type: file_type.clone(),
                name: name.clone(),
            },
            Reach::Schedule {
                schedule,
                action: Some(action),
                ..
            } => Callee::Schedule {
                schedule: schedule.clone(),
                action: action.clone(),
            },
            Reach::Schedule { action: None, .. } => Callee::Unknown,
            Reach::Translation { key, .. } => Callee::Translation(key.clone()),
            Reach::Prompt(key) => Callee::Prompt(key.clone()),
            // A document rendered by its template's callable, which takes
            // the document and the locale (area 16, "Documents").
            Reach::Document(key) => Callee::Function(key.clone()),
            // A PDF made from the HTML the template's call gives (chunk
            // C6b): that call is its one argument.
            Reach::Pdf { connection, .. } => Callee::Pdf {
                connection: connection.clone(),
            },
            Reach::Generate {
                prompt,
                model,
                max_output,
                timeout_ms,
                attempts,
            } => Callee::Generate {
                prompt: prompt.clone(),
                model: model.clone(),
                max_output: *max_output,
                timeout_ms: *timeout_ms,
                attempts: *attempts,
            },
            Reach::Stream {
                prompt,
                model,
                max_output,
                timeout_ms,
            } => Callee::Stream {
                prompt: prompt.clone(),
                model: model.clone(),
                max_output: *max_output,
                timeout_ms: *timeout_ms,
            },
            Reach::Embed {
                model,
                timeout_ms,
                all,
                dimensions,
            } => Callee::Embed {
                model: model.clone(),
                timeout_ms: *timeout_ms,
                all: *all,
                dimensions: *dimensions,
            },
            Reach::Flag(_) | Reach::Unknown => Callee::Unknown,
        };
        if let Some(head) = call.expr() {
            self.callee_names(&head, &reach, &callee);
        }
        let arguments: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(ast::ArgList::args)
            .collect();
        let args = match (&reach, self.facts.slots.get(&key).cloned()) {
            (Reach::Translation { arity, .. }, Some(slots)) => {
                let mut args = vec![None; *arity];
                for (arg, slot) in arguments.iter().zip(slots) {
                    let lowered = arg.expr().map(|value| self.expr(&value));
                    if let Some(slot) = slot
                        && let Some(place) = args.get_mut(slot)
                    {
                        *place = lowered;
                    }
                }
                self.template_locale_in(&mut args, 0, call);
                args
            }
            // `batches.each`'s named arguments in their places: `from:`,
            // `each:`, `finished:`, `key:` (area 12).
            (Reach::Batch(op), Some(slots)) => {
                let mut args = vec![None; op.params().len()];
                for (arg, slot) in arguments.iter().zip(slots) {
                    // A file helper's `as:` is a type, which `each:`'s item
                    // is (chunk 6.4b): nothing to work out.
                    if matches!(op, jadpo_std::batch::BatchOp::Read(_)) && slot == Some(1) {
                        continue;
                    }
                    // Its `max_unpacked_size:` is a size, which lowers to
                    // the text it is written as, for the plan to read
                    // (chunk 6.4b3), as `items_at:`'s text does.
                    if matches!(op, jadpo_std::batch::BatchOp::Read(_))
                        && slot == Some(jadpo_std::batch::MAX_UNPACKED_SIZE)
                        && let Some(value) = arg.expr()
                    {
                        let size = self.connection_name(call, &tree::written(value.syntax()));
                        if let Some(place) = args.get_mut(jadpo_std::batch::MAX_UNPACKED_SIZE) {
                            *place = Some(size);
                        }
                        continue;
                    }
                    // A writer's store is a connection, which lowers to its
                    // name (chunk 6.4b2), as `text.format`'s `standard`
                    // does.
                    if matches!(op, jadpo_std::batch::BatchOp::Write(_))
                        && slot == Some(0)
                        && let Some(Expr::NameRef(name)) = arg.expr()
                    {
                        let store = self
                            .connection_name(call, &tree::name_ref_text(&name).unwrap_or_default());
                        if let Some(place) = args.get_mut(0) {
                            *place = Some(store);
                        }
                        continue;
                    }
                    let lowered = arg.expr().map(|value| self.expr(&value));
                    if let Some(slot) = slot
                        && let Some(place) = args.get_mut(slot)
                        && place.is_none()
                    {
                        *place = lowered;
                    }
                }
                args
            }
            // `later.run`'s delay and key, then the arguments of the call its
            // `run:` writes, which isn't made: they are saved with the run
            // (area 12, "Running an action later"; chunk SC1).
            (Reach::Later(Some(_)), Some(slots)) => {
                let (mut after, mut key, mut given) = (None, None, Vec::new());
                for (arg, slot) in arguments.iter().zip(slots) {
                    let Some(value) = arg.expr() else { continue };
                    match slot {
                        Some(0) => after = Some(self.expr(&value)),
                        Some(1) => key = Some(self.expr(&value)),
                        Some(_) => {
                            if let Expr::CallExpr(inner) = &value {
                                for arg in inner.arg_list().iter().flat_map(ast::ArgList::args) {
                                    given.push(arg.expr().map(|value| self.expr(&value)));
                                }
                            }
                        }
                        None => self.scan(value.syntax()),
                    }
                }
                let mut args = vec![after];
                args.extend(key.map(Some));
                args.extend(given);
                args
            }
            // `documents.html`'s document, then its `locale:` (area 16,
            // "Documents"): the two its template's callable takes.
            (Reach::Document(_), _) => self.document_args(&arguments),
            // A test socket's `.send`: the socket, then its message.
            (Reach::SocketSend, _) => {
                let socket = match call.expr() {
                    Some(Expr::FieldExpr(field)) => field.expr().map(|socket| self.expr(&socket)),
                    _ => None,
                };
                let message = arguments
                    .first()
                    .and_then(ast::Arg::expr)
                    .map(|message| self.expr(&message));
                vec![socket, message]
            }
            // A test socket's `.close()`: the socket alone.
            (Reach::SocketClose, _) => {
                let socket = match call.expr() {
                    Some(Expr::FieldExpr(field)) => field.expr().map(|socket| self.expr(&socket)),
                    _ => None,
                };
                vec![socket]
            }
            // `documents.pdf`'s one value is the HTML its template's call
            // gives, made here from the document and its `locale:` (chunk
            // C6b), so each executor renders it as `documents.html` does.
            (Reach::Pdf { key: document, .. }, _) => {
                let args = self.document_args(&arguments);
                let html = typed::Expr::Call {
                    callee: Callee::Function(document.clone()),
                    args,
                    fallible: typed::Fallible::Never,
                };
                let text = TypeRef::Builtin(Prim::Text);
                vec![Some(self.made(
                    range(call.syntax()),
                    text,
                    typed::Node::Expr(html),
                ))]
            }
            // `ai.generate`'s prompt, its one value; its options and `as:`
            // are written out, so they are part of the call (chunk 5.5v3).
            (Reach::Generate { .. } | Reach::Stream { .. } | Reach::Embed { .. }, _) => {
                let prompt = arguments
                    .iter()
                    .find(|arg| arg.name().is_none())
                    .and_then(ast::Arg::expr)
                    .map(|value| self.expr(&value));
                for arg in &arguments {
                    if arg.name().is_some()
                        && let Some(value) = arg.expr()
                    {
                        self.scan(value.syntax());
                    }
                }
                vec![prompt]
            }
            (Reach::Std(op), Some(slots)) => {
                let params = op.operation().params;
                let mut args = vec![None; params.len()];
                for (arg, slot) in arguments.iter().zip(slots) {
                    // `crypto.new_key`'s `as:` is a type, which its site's
                    // type says, so it lowers to the text it is written as:
                    // nothing to work out (area 19; chunk P9).
                    let lowered = if *op == jadpo_std::Op::CryptoNewKey {
                        arg.expr()
                            .map(|value| self.connection_name(call, &tree::written(value.syntax())))
                    } else {
                        arg.expr().map(|value| self.expr(&value))
                    };
                    if let Some(slot) = slot
                        && let Some(place) = args.get_mut(slot)
                    {
                        *place = lowered;
                    }
                }
                if let Some(at) = params.iter().position(|param| param.name == "locale") {
                    self.template_locale_in(&mut args, at, call);
                }
                // What the checker fills, never written (`list.sum`'s
                // `zero`, `text.format`'s `standard`).
                for (place, param) in args.iter_mut().zip(params) {
                    if param.implicit {
                        *place = Some(match op {
                            jadpo_std::Op::TextFormat => self.shown_standard(call),
                            jadpo_std::Op::AiDistance => self.metric(call),
                            _ => self.zero(call),
                        });
                    }
                }
                args
            }
            // A command to a record's endpoint takes the record last, whose
            // `id` its policy check reads (area 9, "Commands to a Matter
            // device"; chunk MT5).
            (Reach::Cluster(_, found), _) if found.subject.is_some() => {
                let mut args: Vec<Option<SiteId>> = arguments
                    .iter()
                    .map(|arg| arg.expr().map(|value| self.expr(&value)))
                    .collect();
                let record = self
                    .facts
                    .commanded
                    .get(&key)
                    .map(|record| self.expr(record));
                args.push(record);
                args
            }
            // A call through a grant: its own arguments in order, then
            // `on_behalf_of:`'s owner last, which the runtime reads the
            // grant by (area 11, "Calling with a grant"; chunk K12b).
            (Reach::Provider { own: false, .. } | Reach::GrantDisconnect(_), _)
                if self.facts.grant_calls.contains(&key) =>
            {
                self.grant_args(&arguments)
            }
            _ => arguments
                .iter()
                .map(|arg| arg.expr().map(|value| self.expr(&value)))
                .collect(),
        };
        let fallible = self.fallible(self.facts.fallible.get(&key));
        self.fake_granted(
            &reach,
            &key,
            call,
            typed::Expr::Call {
                callee,
                args,
                fallible,
            },
        )
    }

    /// The arguments of a call through a grant, its own in order and then
    /// `on_behalf_of:`'s owner. Kept out of [`Lower::call`], which every
    /// nested call runs through, so its frame stays as it was.
    #[inline(never)]
    fn grant_args(&mut self, arguments: &[ast::Arg]) -> Vec<Option<SiteId>> {
        let behalf = |arg: &ast::Arg| {
            arg.name()
                .and_then(|name| name.ident_token())
                .is_some_and(|token| token.text() == jadpo_std::http::ON_BEHALF_OF)
        };
        let mut args: Vec<Option<SiteId>> = arguments
            .iter()
            .filter(|arg| !behalf(arg))
            .map(|arg| arg.expr().map(|value| self.expr(&value)))
            .collect();
        args.push(
            arguments
                .iter()
                .find(|arg| behalf(arg))
                .and_then(ast::Arg::expr)
                .map(|value| self.expr(&value)),
        );
        args
    }

    /// `made`, a call; for a fixture a test's `grants:` names, wrapped in
    /// each fake grant made as the test's call of it gives its value back
    /// (area 13, "OAuth grants"; chunk K12b).
    #[inline(never)]
    fn fake_granted(
        &mut self,
        reach: &Reach,
        key: &NodeKey,
        call: &ast::CallExpr,
        made: typed::Expr,
    ) -> typed::Expr {
        let granted = match reach {
            Reach::Callable {
                kind: jadpo_db::ItemKind::Fixture,
                name,
                ..
            } => self.facts.fake_grants.get(name).cloned(),
            _ => None,
        };
        let Some(connections) = granted else {
            return made;
        };
        let ty = self
            .facts
            .types
            .get(key)
            .map_or(TypeRef::Builtin(Prim::Unit), |ty| self.ty(ty));
        let range = range(call.syntax());
        let mut made = made;
        for connection in connections {
            let inner = self.made(range, ty.clone(), typed::Node::Expr(made));
            made = typed::Expr::Call {
                callee: Callee::FakeGrant { connection },
                args: vec![Some(inner)],
                fallible: typed::Fallible::Never,
            };
        }
        made
    }

    /// In a template, a translation's or `text.format`'s locale left out
    /// at `at`: the template's own (area 16).
    fn template_locale_in(&mut self, args: &mut [Option<SiteId>], at: usize, call: &ast::CallExpr) {
        let Some(locale) = self.template_locale else {
            return;
        };
        if let Some(place) = args.get_mut(at)
            && place.is_none()
        {
            let range = range(call.syntax());
            let ty = self.local_type(locale);
            *place = Some(self.made(range, ty, typed::Node::Expr(typed::Expr::Local(locale))));
        }
    }

    /// `list.sum`'s `zero`, which the checker fills: `0` of the call's own
    /// type, its items' representation, so an empty list sums to the `Int`
    /// or the `Decimal` its type says (area 19).
    fn zero(&mut self, call: &ast::CallExpr) -> SiteId {
        let ty = self
            .facts
            .types
            .get(&node_key(call.syntax()))
            .cloned()
            .unwrap_or(Ty::Prim(Prim::Int));
        let decimal = ty == Ty::Prim(Prim::Decimal);
        let id = self.alloc();
        let zero = typed::Expr::Literal(Literal::Number {
            value: jadpo_std::Num {
                mantissa: 0,
                scale: 0,
            },
            decimal,
        });
        let ty = self.ty(&ty);
        self.fill(id, call.syntax(), ty, typed::Node::Expr(zero));
        SiteId(id as u32)
    }

    /// A writer's store, the connection's name as text (chunk 6.4b2).
    fn connection_name(&mut self, call: &ast::CallExpr, name: &str) -> SiteId {
        let id = self.alloc();
        let ty = self.ty(&Ty::Prim(Prim::Text));
        self.fill(
            id,
            call.syntax(),
            ty,
            typed::Node::Expr(typed::Expr::Literal(Literal::Text(name.to_string()))),
        );
        SiteId(id as u32)
    }

    /// `text.format`'s `standard`, which the checker fills: the name of
    /// the standard type held as text its value is, or `none` (area 19).
    fn shown_standard(&mut self, call: &ast::CallExpr) -> SiteId {
        let (literal, ty) = match self.facts.shown.get(&node_key(call.syntax())) {
            Some(name) => (Literal::Text((*name).to_string()), Ty::Prim(Prim::Text)),
            None => (Literal::None, Ty::None),
        };
        let id = self.alloc();
        let ty = self.ty(&ty);
        self.fill(
            id,
            call.syntax(),
            ty,
            typed::Node::Expr(typed::Expr::Literal(literal)),
        );
        SiteId(id as u32)
    }

    /// `ai.distance`'s `metric`, which the checker fills: how its vectors'
    /// type compares them, as `VectorDistance`'s variant name (area 21,
    /// chunk 5.5v1).
    fn metric(&mut self, call: &ast::CallExpr) -> SiteId {
        let name = self
            .facts
            .metric
            .get(&node_key(call.syntax()))
            .copied()
            .unwrap_or("cosine");
        let id = self.alloc();
        let ty = self.ty(&Ty::Prim(Prim::Text));
        self.fill(
            id,
            call.syntax(),
            ty,
            typed::Node::Expr(typed::Expr::Literal(Literal::Text(name.to_string()))),
        );
        SiteId(id as u32)
    }

    /// What each name in a callee refers to: the callable, its library or
    /// domain, or the type being constructed.
    fn callee_names(&mut self, head: &Expr, reach: &Reach, callee: &Callee) {
        let Some((first, rest)) = dotted(head) else {
            self.scan(head.syntax());
            return;
        };
        match reach {
            Reach::Construct(_) | Reach::Entity { .. } => {
                let refs: Vec<ast::NameRef> = std::iter::once(first).chain(rest).collect();
                self.path_names(&refs);
            }
            Reach::ChannelSend(_) => self.path_names(&[first]),
            Reach::Callable { .. } | Reach::Library { .. } => {
                let last = rest.last().cloned().unwrap_or_else(|| first.clone());
                if let Some(qualifier) = (!rest.is_empty()).then_some(&first)
                    && let Some(text) = tree::name_ref_text(qualifier)
                {
                    let qualifies = if self.names.library(&text).is_some() {
                        Some(
                            self.names
                                .registry()
                                .key(jadpo_graph::Kind::Library, &text, None),
                        )
                    } else if self.names.is_domain(&text) {
                        Some(
                            self.names
                                .registry()
                                .key(jadpo_graph::Kind::Domain, &text, None),
                        )
                    } else {
                        None
                    };
                    self.node(qualifier.syntax(), qualifies, false);
                }
                self.node(last.syntax(), callee.key().cloned(), false);
            }
            Reach::Std(_)
            | Reach::Session(_)
            | Reach::Webhooks { .. }
            | Reach::Batch(_)
            | Reach::Later(_)
            | Reach::Files(..)
            | Reach::Devices(..)
            | Reach::Cluster(..)
            | Reach::Provider { .. }
            | Reach::GrantDisconnect(_)
            | Reach::AdvanceClock
            | Reach::SocketSend
            | Reach::SocketClose
            | Reach::Telemetry(_)
            | Reach::FixtureFile { .. }
            | Reach::Translation { .. }
            | Reach::Prompt(_)
            | Reach::Document(_)
            | Reach::Pdf { .. }
            | Reach::Flag(_)
            | Reach::Generate { .. }
            | Reach::Stream { .. }
            | Reach::Embed { .. } => {}
            // The schedule's name names it; `run` is its run.
            Reach::Schedule { schedule, .. } => {
                self.node(first.syntax(), Some(schedule.clone()), false);
            }
            Reach::Caller(_) => {
                self.scan(head.syntax());
            }
            Reach::Unknown => {
                if self.facts.reads.contains_key(&node_key(first.syntax())) {
                    self.read(&first);
                } else {
                    self.scan(head.syntax());
                }
            }
        }
    }

    fn fallible(&self, fallible: Option<&Fallible>) -> typed::Fallible {
        match fallible {
            Some(Fallible::Never) => typed::Fallible::Never,
            Some(Fallible::Fails(names)) => {
                let keys: Vec<Key> = names
                    .iter()
                    .filter_map(|name| self.type_key(name))
                    .collect();
                if keys.len() == names.len() {
                    typed::Fallible::Fails(keys)
                } else {
                    typed::Fallible::Unknown
                }
            }
            // A rule that isn't one of the language's is a rule across an
            // object's parts, by name: a standard object's that
            // `text.parse` reads (area 19, chunk 5.5t2).
            Some(Fallible::Construction(rules)) => typed::Fallible::Construction {
                rules: rules
                    .iter()
                    .filter_map(|rule| RuleKey::from_word(rule))
                    .collect(),
                named: rules
                    .iter()
                    .filter(|rule| RuleKey::from_word(rule).is_none())
                    .cloned()
                    .collect(),
            },
            Some(Fallible::Unknown) | None => typed::Fallible::Unknown,
        }
    }

    /// `Type { ... }` or `Enum.variant { ... }`.
    fn record(&mut self, record: &ast::RecordExpr) -> typed::Expr {
        let key = node_key(record.syntax());
        if self.facts.downloads.contains(&key) {
            return self.download(record);
        }
        if self.facts.uploads.contains(&key) {
            return self.upload(record);
        }
        if let Some(fact) = self.facts.requests.get(&key).cloned() {
            return self.request(&fact, record);
        }
        if let Some(fact) = self.facts.writes.get(&key) {
            return self.write(fact, record.expr(), None, record.member_list());
        }
        if let Some(fact) = self.facts.makes.get(&key) {
            if let Some(head) = record.expr()
                && let Some((_, rest)) = dotted(&head)
            {
                self.path_names(&rest);
            }
            let set = self.fields_given(record.member_list(), &fact.entity, &[]);
            return self.builder(record.syntax(), fact, set);
        }
        if let Some(fact) = self.facts.device_makes.get(&key).cloned() {
            return self.device_builder(record, &fact);
        }
        if let Some(fact) = self.facts.state_makes.get(&key).cloned() {
            if let Some(head) = record.expr()
                && let Some((_, rest)) = dotted(&head)
            {
                self.path_names(&rest);
            }
            let set = self.fields_given(record.member_list(), &fact.state, &[]);
            return self.state_builder(record.syntax(), &fact, set);
        }
        if let Some(event) = self.facts.emitted.get(&key) {
            if let Some(Expr::NameRef(head)) = record.expr() {
                self.path_names(&[head]);
            }
            let fields = self.fields_given(record.member_list(), event, &[]);
            return match self.type_key(event) {
                Some(event) => typed::Expr::Emitted { event, fields },
                None => typed::Expr::Unchecked,
            };
        }
        if let Some(Expr::CallExpr(call)) = record.expr()
            && let Some(fact) = self.facts.writes.get(&node_key(call.syntax()))
        {
            return self.write(fact, call.expr(), Some(&call), record.member_list());
        }
        let Some(build) = self.facts.builds.get(&key).cloned() else {
            self.scan(record.syntax());
            return typed::Expr::Unchecked;
        };
        if let Some(head) = record.expr()
            && let Some((first, rest)) = dotted(&head)
        {
            let refs: Vec<ast::NameRef> = std::iter::once(first).chain(rest).collect();
            self.path_names(&refs);
        }
        let (callee, host, prefix) = match &build {
            BuildFact::Object(name) => (
                match self.type_key(name) {
                    Some(key) => Callee::Object(key),
                    // A standard object type (`InstantRange`, area 19) has
                    // no declaration in the project: the plan builds its
                    // shape from its data entry.
                    None if jadpo_std::standard_type(name).is_some_and(|entry| {
                        matches!(
                            entry.holds,
                            jadpo_std::standard::Holds::Object(_)
                                | jadpo_std::standard::Holds::Range
                                | jadpo_std::standard::Holds::Feature
                                | jadpo_std::standard::Holds::FeatureCollection
                        )
                    }) =>
                    {
                        Callee::Object(Key::new(jadpo_graph::Kind::Type, name))
                    }
                    // `FirstSignIn` or a sign-in event a test builds
                    // (chunk 7.3b4): its shape is its listed fields.
                    None if jadpo_std::http::test_built_fields(name).is_some() => {
                        Callee::Object(Key::new(jadpo_graph::Kind::Type, name))
                    }
                    // A `Page`, as a test scripts a provider's list
                    // operation's answer (chunk J2): its `items` and its
                    // `next` cursor.
                    None if name == super::expr::PAGE => {
                        Callee::Object(Key::new(jadpo_graph::Kind::Type, name))
                    }
                    None => Callee::Unknown,
                },
                name.clone(),
                Vec::new(),
            ),
            BuildFact::Variant(host, variant) => (
                Callee::Variant(variant_key(self.names, host, variant)),
                host.clone(),
                vec![variant.clone()],
            ),
        };
        let fields = self.fields_given(record.member_list(), &host, &prefix);
        // An object literal can break only the rules across its fields,
        // each by name (area 2, "Rules across fields").
        let fallible = match self.facts.constructions.get(&key) {
            Some(Fallible::Construction(named)) => typed::Fallible::Construction {
                rules: Vec::new(),
                named: named.clone(),
            },
            Some(verdict) => self.fallible(Some(verdict)),
            None => typed::Fallible::Never,
        };
        typed::Expr::Build {
            callee,
            fields,
            fallible,
        }
    }

    /// `make.Matter.Device { ... }` (chunk MT5): the connection's device
    /// call that pairs a simulated one, given its fields in
    /// [`super::builders::DEVICE_FIELDS`]'s order, `none` for each left
    /// out.
    fn device_builder(
        &mut self,
        record: &ast::RecordExpr,
        fact: &super::builders::DeviceMake,
    ) -> typed::Expr {
        if let Some(head) = record.expr()
            && let Some((_, rest)) = dotted(&head)
        {
            self.path_names(&rest);
        }
        let members = crate::tree::members(record.member_list());
        let at = range(record.syntax());
        let mut args = Vec::new();
        for field in super::builders::DEVICE_FIELDS {
            let value = members
                .iter()
                .find(|(key, _)| crate::tree::name_text(key).as_deref() == Some(field))
                .and_then(|(_, member)| member.value());
            args.push(Some(match value {
                Some(value) => self.expr(&value),
                None => self.made(
                    at,
                    TypeRef::Builtin(Prim::Unit),
                    typed::Node::Expr(typed::Expr::Literal(Literal::None)),
                ),
            }));
        }
        // Each feature's cluster, which its value doesn't carry.
        let items = fact
            .feature_clusters
            .iter()
            .map(|cluster| {
                self.made(
                    at,
                    TypeRef::Builtin(Prim::Text),
                    typed::Node::Expr(typed::Expr::Literal(Literal::Text(cluster.clone()))),
                )
            })
            .collect();
        args.push(Some(self.made(
            at,
            TypeRef::List(Box::new(TypeRef::Builtin(Prim::Text))),
            typed::Node::Expr(typed::Expr::List { items }),
        )));
        typed::Expr::Call {
            callee: Callee::Matter {
                connection: fact.connection.clone(),
                op: jadpo_std::matter::DevicesOp::Make,
            },
            args,
            fallible: typed::Fallible::Never,
        }
    }

    /// A route test's `request { link: }` (area 13): a file's link
    /// followed, and the `Range` it sends.
    fn download(&mut self, record: &ast::RecordExpr) -> typed::Expr {
        let members = crate::tree::members(record.member_list());
        let value = |name: &str| {
            members
                .iter()
                .find(|(key, _)| crate::tree::name_text(key).as_deref() == Some(name))
                .and_then(|(_, member)| member.value())
        };
        let Some(link) = value("link") else {
            return typed::Expr::Unchecked;
        };
        if let Some(method) = value("method") {
            self.scan(method.syntax());
        }
        typed::Expr::Download {
            link: self.expr(&link),
            range: value("range").map(|expr| self.expr(&expr)),
        }
    }

    /// A route test's `request { upload: }` (area 13): a file sent to a
    /// slot's address, and what it says of itself.
    fn upload(&mut self, record: &ast::RecordExpr) -> typed::Expr {
        let members = crate::tree::members(record.member_list());
        let value = |name: &str| {
            members
                .iter()
                .find(|(key, _)| crate::tree::name_text(key).as_deref() == Some(name))
                .and_then(|(_, member)| member.value())
        };
        let (Some(slot), Some(body)) = (value("upload"), value("body")) else {
            return typed::Expr::Unchecked;
        };
        if let Some(method) = value("method") {
            self.scan(method.syntax());
        }
        typed::Expr::Upload {
            slot: self.expr(&slot),
            body: self.expr(&body),
            content_type: value("content_type").map(|expr| self.expr(&expr)),
            content_encoding: value("content_encoding").map(|expr| self.expr(&expr)),
            file_name: value("file_name").map(|expr| self.expr(&expr)),
            part: value("part").map(|expr| self.expr(&expr)),
            dropped: value("dropped").map(|expr| self.expr(&expr)),
        }
    }

    /// A route test's request (area 13): its placeholders in the route's
    /// order, then its input.
    fn request(
        &mut self,
        fact: &super::request::RequestFact,
        record: &ast::RecordExpr,
    ) -> typed::Expr {
        let members = crate::tree::members(record.member_list());
        let value = |name: &str| {
            members
                .iter()
                .find(|(key, _)| crate::tree::name_text(key).as_deref() == Some(name))
                .map(|(_, member)| member.clone())
        };
        let given: Vec<(String, Expr)> = value("params")
            .map(|member| {
                crate::tree::members(member.block())
                    .into_iter()
                    .filter_map(|(name, param)| {
                        Some((crate::tree::name_text(&name)?, param.value()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut params = Vec::new();
        for name in &fact.params {
            if let Some((_, expr)) = given.iter().find(|(given, _)| given == name) {
                params.push(self.expr(expr));
            }
        }
        let input = value("input")
            .and_then(|member| member.value())
            .map(|expr| self.expr(&expr));
        let idempotency_key = value("idempotency_key")
            .and_then(|member| member.value())
            .map(|expr| self.expr(&expr));
        let caller = value("as")
            .and_then(|member| member.value())
            .map(|expr| self.expr(&expr));
        let sign_in = value("sign_in")
            .and_then(|member| member.value())
            .map(|expr| self.expr(&expr));
        let strength = value("strength")
            .and_then(|member| member.value())
            .map(|expr| self.expr(&expr));
        if let Some(method) = value("method").and_then(|member| member.value()) {
            self.scan(method.syntax());
        }
        // `scopes:`, the scope-tokens the checker read from it, sent as one
        // text as a `scope` claim holds them (chunk N2).
        let scopes = match (&fact.scopes, value("scopes")) {
            (Some(tokens), Some(member)) => {
                let range = member
                    .value()
                    .map_or_else(|| range(member.syntax()), |value| range(value.syntax()));
                if let Some(written) = member.value() {
                    self.scan(written.syntax());
                }
                Some(self.made(
                    range,
                    TypeRef::Builtin(Prim::Text),
                    typed::Node::Expr(typed::Expr::Literal(Literal::Text(tokens.clone()))),
                ))
            }
            _ => None,
        };
        typed::Expr::Request {
            route: fact.route.clone(),
            params,
            input,
            idempotency_key,
            caller,
            sign_in,
            strength,
            scopes,
        }
    }

    /// An entity's write (area 6): its record, then its block's sections
    /// in the order they are written.
    fn write(
        &mut self,
        fact: &WriteFact,
        head: Option<Expr>,
        call: Option<&ast::CallExpr>,
        block: Option<ast::MemberList>,
    ) -> typed::Expr {
        let Some(entity) = self.type_key(&fact.entity) else {
            if let Some(call) = call {
                self.scan(call.syntax());
            }
            return typed::Expr::Unchecked;
        };
        if let Some(head) = &head
            && let Some((first, rest)) = dotted(head)
        {
            let refs: Vec<ast::NameRef> = std::iter::once(first).chain(rest).collect();
            self.path_names(&refs);
        }
        let target = call
            .and_then(|call| call.arg_list())
            .and_then(|list| list.args().next())
            .and_then(|arg| arg.expr())
            .map(|value| self.expr(&value));
        let mut set = Vec::new();
        let mut patch = None;
        let mut patch_input: Option<String> = None;
        let mut when_supplied = Vec::new();
        let mut conflicts = Vec::new();
        let mut expected_version = None;
        // The arms of each construction over stored fields `set:` gives,
        // after the `conflict:` arms (area 6, "A one-step update that
        // refuses"; chunk Q2b).
        let mut refusing = Vec::new();
        for (name, member) in tree::members(block) {
            match tree::name_text(&name).as_deref() {
                Some("set") => {
                    let outer = std::mem::take(&mut self.stored_arms);
                    for (name, member) in tree::members(member.block()) {
                        let Some(text) = tree::name_text(&name) else {
                            continue;
                        };
                        let field =
                            field_key(self.names, &fact.entity, std::slice::from_ref(&text));
                        self.node(name.syntax(), Some(field.clone()), false);
                        if let Some(value) = member.value() {
                            set.push((field.clone(), self.expr(&value)));
                            for arm in std::mem::take(&mut self.stored_arms) {
                                refusing.push(typed::ConflictArm {
                                    rule: field.clone(),
                                    failure: arm.failure,
                                    fields: arm.fields,
                                    stored: Some(arm.stored),
                                });
                            }
                        }
                    }
                    self.stored_arms = outer;
                }
                Some("expected_version") => match member.value() {
                    Some(value) if fact.expected_version => {
                        expected_version = Some(self.expr(&value));
                    }
                    _ => self.scan(member.syntax()),
                },
                Some("patch") => {
                    if let Some(value) = member.value() {
                        if let Some(Ty::Named(input)) =
                            self.facts.types.get(&node_key(value.syntax()))
                        {
                            patch_input = Some(input.clone());
                        }
                        patch = Some(self.expr(&value));
                    }
                }
                Some("when_supplied") => {
                    for (supplied, fields) in tree::members(member.block()) {
                        let Some(supplied_name) = tree::name_text(&supplied) else {
                            continue;
                        };
                        let input_field = patch_input.as_ref().map(|input| {
                            field_key(self.names, input, std::slice::from_ref(&supplied_name))
                        });
                        self.node(supplied.syntax(), input_field.clone(), false);
                        let given = self.fields_given(fields.block(), &fact.entity, &[]);
                        if let Some(input_field) = input_field {
                            when_supplied.push((input_field, given));
                        }
                    }
                }
                Some("conflict") => {
                    let arms: Vec<ast::Member> = member
                        .block()
                        .into_iter()
                        .flat_map(|list| list.member_items())
                        .filter_map(|item| match item {
                            ast::MemberItem::Member(arm) => Some(arm),
                            _ => None,
                        })
                        .collect();
                    for arm in arms {
                        let Some((_, breach, failure)) = fact
                            .arms
                            .iter()
                            .find(|(written, _, _)| written.syntax() == arm.syntax())
                        else {
                            self.scan(arm.syntax());
                            continue;
                        };
                        let rule = match breach {
                            Breach::Unique {
                                entity: holder,
                                name,
                                field: true,
                            } => field_key(self.names, holder, std::slice::from_ref(name)),
                            Breach::Unique {
                                entity: holder,
                                name,
                                ..
                            } => {
                                let born = self.names.registry().born(
                                    jadpo_graph::Kind::Entity,
                                    holder,
                                    None,
                                );
                                self.names.registry().key(
                                    jadpo_graph::Kind::UniqueRule,
                                    &format!("{holder}.{name}"),
                                    Some((holder, &born)),
                                )
                            }
                            Breach::Reference {
                                entity: holder,
                                field,
                            } => {
                                let born = self.names.registry().born(
                                    jadpo_graph::Kind::Entity,
                                    holder,
                                    None,
                                );
                                self.names.registry().key(
                                    jadpo_graph::Kind::Reference,
                                    &format!("{holder}.{field}"),
                                    Some((holder, &born)),
                                )
                            }
                            Breach::Transition {
                                entity: holder,
                                name,
                            } => transition_key(self.names.registry(), holder, name),
                            Breach::Version {
                                entity: holder,
                                field,
                            } => field_key(self.names, holder, std::slice::from_ref(field)),
                            // A rule across the entity's fields (chunk Q14).
                            Breach::Rule {
                                entity: holder,
                                name,
                            } => crate::graph::rule_key(self.names, holder, name),
                            // A total's bound, keyed by its field (chunk
                            // Q17).
                            Breach::Total {
                                entity: holder,
                                field,
                            } => field_key(self.names, holder, std::slice::from_ref(field)),
                        };
                        if let Some(key) = arm.member_key() {
                            let names: Vec<ast::Name> = key.names().collect();
                            if let Some(first) = names.first() {
                                let holder = breach.holder().to_string();
                                let holder_key = self.type_key(&holder);
                                self.node(first.syntax(), holder_key, false);
                            }
                            if let Some(last) = names.get(1) {
                                self.node(last.syntax(), Some(rule.clone()), false);
                            }
                        }
                        let fields = match arm.value() {
                            Some(Expr::RecordExpr(record)) => {
                                if let Some(Expr::NameRef(name)) = record.expr() {
                                    self.path_names(&[name]);
                                }
                                self.fields_given(record.member_list(), failure, &[])
                            }
                            Some(Expr::NameRef(name)) => {
                                self.path_names(&[name]);
                                Vec::new()
                            }
                            Some(other) => {
                                self.scan(other.syntax());
                                Vec::new()
                            }
                            None => Vec::new(),
                        };
                        if let Some(failure) = self.type_key(failure) {
                            conflicts.push(typed::ConflictArm {
                                rule,
                                failure,
                                fields,
                                stored: None,
                            });
                        }
                    }
                }
                _ => self.scan(member.syntax()),
            }
        }
        conflicts.extend(refusing);
        let missing = fact
            .missing
            .iter()
            .filter_map(|(field, failure)| {
                Some((
                    field_key(self.names, &fact.entity, std::slice::from_ref(field)),
                    self.type_key(failure)?,
                ))
            })
            .collect();
        let transition = fact
            .transition
            .as_deref()
            .map(|name| transition_key(self.names.registry(), &fact.entity, name));
        typed::Expr::Write {
            entity,
            op: fact.op,
            transition,
            target,
            erase: fact.erase,
            by_id: fact.by_id,
            set,
            patch,
            when_supplied,
            expected_version,
            conflicts,
            missing,
            not_found: fact
                .not_found
                .as_deref()
                .and_then(|failure| self.type_key(failure)),
            fallible: self.fallible(Some(&fact.fallible)),
            attaches: fact.attaches,
        }
    }

    /// The arms after a construction over stored fields, `{ min:
    /// OutOfStock }`, each with the failure `mapped` names and its fields,
    /// kept for the update by `id` whose `set:` holds it (area 6, "A
    /// one-step update that refuses"; chunk Q2b).
    fn stored_rule_arms(
        &mut self,
        construction: SiteId,
        list: Option<ast::MemberList>,
        mapped: &[(Option<String>, String)],
    ) {
        for (name, member) in tree::members(list) {
            let word = tree::name_text(&name).unwrap_or_default();
            let key = (word != "invalid").then_some(word);
            let Some((_, failure)) = mapped.iter().find(|(rule, _)| *rule == key) else {
                self.scan(member.syntax());
                continue;
            };
            let failure = failure.clone();
            let fields = match member.value() {
                Some(Expr::RecordExpr(record)) => {
                    if let Some(Expr::NameRef(name)) = record.expr() {
                        self.path_names(&[name]);
                    }
                    self.fields_given(record.member_list(), &failure, &[])
                }
                Some(Expr::NameRef(name)) => {
                    self.path_names(&[name]);
                    Vec::new()
                }
                Some(other) => {
                    self.scan(other.syntax());
                    Vec::new()
                }
                None => Vec::new(),
            };
            let Some(failure) = self.type_key(&failure) else {
                continue;
            };
            let rule = key.as_deref().and_then(RuleKey::from_word);
            self.stored_arms.push(StoredArm {
                stored: typed::StoredRule { construction, rule },
                failure,
                fields,
            });
        }
    }

    /// `make.Matter.<Cluster>.State { ... }` (area 19, "Matter types"):
    /// the state built with the fields given, then a site at the builder's
    /// place for each it fills, the specification's default or, as a data
    /// builder fills a field, `none` or a value made.
    fn state_builder(
        &mut self,
        node: &SyntaxNode,
        fact: &StateMake,
        mut fields: Vec<(Key, SiteId)>,
    ) -> typed::Expr {
        use jadpo_std_data::matter::Written;
        let Some(state) = self.type_key(&fact.state) else {
            return typed::Expr::Unchecked;
        };
        let cluster = fact
            .state
            .strip_suffix(".State")
            .unwrap_or(&fact.state)
            .to_string();
        for (field, fill) in &fact.filled {
            let key = field_key(self.names, &fact.state, std::slice::from_ref(field));
            let (ty, expr) = match fill {
                StateFill::Default(ty, written) => {
                    let expr = match written {
                        Written::None => typed::Expr::Literal(Literal::None),
                        Written::Bool(value) => typed::Expr::Literal(Literal::Bool(*value)),
                        Written::Number(value) => typed::Expr::Literal(Literal::Number {
                            value: jadpo_std::Num::whole(*value),
                            decimal: false,
                        }),
                        // Written as source writes it, so it is read as a
                        // literal in the source is.
                        Written::Quantity(text) => literal(&Const::Quantity(text.clone()))
                            .map_or(typed::Expr::Unchecked, typed::Expr::Literal),
                        Written::Duration(text) => literal(&Const::Duration(text.clone()))
                            .map_or(typed::Expr::Unchecked, typed::Expr::Literal),
                        Written::Percentage(text) => literal(&Const::Percentage(text.clone()))
                            .map_or(typed::Expr::Unchecked, typed::Expr::Literal),
                        Written::Variant { of, variant } => typed::Expr::Build {
                            callee: Callee::Variant(variant_key(
                                self.names,
                                &format!("{cluster}.{of}"),
                                variant,
                            )),
                            fields: Vec::new(),
                            fallible: typed::Fallible::Never,
                        },
                        Written::Empty => typed::Expr::List { items: Vec::new() },
                    };
                    (ty.clone(), expr)
                }
                StateFill::Filled(Filled::Absent(ty)) => {
                    (ty.clone(), typed::Expr::Literal(Literal::None))
                }
                StateFill::Filled(Filled::Made { ty, distinct }) => (
                    ty.clone(),
                    typed::Expr::Made {
                        distinct: *distinct,
                    },
                ),
                // A state's attributes are values, never references.
                StateFill::Filled(Filled::Reference(_)) => continue,
            };
            let id = self.alloc();
            let ty = self.ty(&ty);
            self.fill(id, node, ty, typed::Node::Expr(expr));
            fields.push((key, SiteId(id as u32)));
        }
        typed::Expr::Build {
            callee: Callee::Object(state),
            fields,
            fallible: typed::Fallible::Never,
        }
    }

    /// A data builder's create (area 13, "Data builders"): `set`, the
    /// fields given, then a site for each field it fills, all at the
    /// builder's own place in the source: `none`, a value made, or the
    /// `id` of a record the referenced entity's builder makes.
    fn builder(
        &mut self,
        node: &SyntaxNode,
        fact: &MakeFact,
        mut set: Vec<(Key, SiteId)>,
    ) -> typed::Expr {
        let Some(entity) = self.type_key(&fact.entity) else {
            return typed::Expr::Unchecked;
        };
        for (field, filled) in &fact.filled {
            let key = field_key(self.names, &fact.entity, std::slice::from_ref(field));
            let site = match filled {
                Filled::Absent(ty) => {
                    let id = self.alloc();
                    let ty = self.ty(ty);
                    self.fill(
                        id,
                        node,
                        ty,
                        typed::Node::Expr(typed::Expr::Literal(Literal::None)),
                    );
                    id
                }
                Filled::Made { ty, distinct } => {
                    let id = self.alloc();
                    let ty = self.ty(ty);
                    let made = typed::Expr::Made {
                        distinct: *distinct,
                    };
                    self.fill(id, node, ty, typed::Node::Expr(made));
                    id
                }
                Filled::Reference(nested) => {
                    let inner = self.alloc();
                    let record = self.builder(node, nested, Vec::new());
                    let ty = self.ty(&Ty::Named(nested.entity.clone()));
                    self.fill(inner, node, ty, typed::Node::Expr(record));
                    let id = self.alloc();
                    let path = ["id".to_string()];
                    let ty = self.ty(&Ty::Field(nested.entity.clone(), path.to_vec()));
                    let read = typed::Expr::Field {
                        receiver: SiteId(inner as u32),
                        field: field_key(self.names, &nested.entity, &path),
                    };
                    self.fill(id, node, ty, typed::Node::Expr(read));
                    id
                }
            };
            set.push((key, SiteId(site as u32)));
        }
        let missing = fact
            .missing
            .iter()
            .filter_map(|(field, failure)| {
                Some((
                    field_key(self.names, &fact.entity, std::slice::from_ref(field)),
                    self.type_key(failure)?,
                ))
            })
            .collect();
        typed::Expr::Write {
            entity,
            op: jadpo_std::write::WriteOp::Create,
            transition: None,
            target: None,
            erase: false,
            by_id: false,
            set,
            patch: None,
            when_supplied: Vec::new(),
            expected_version: None,
            conflicts: Vec::new(),
            missing,
            not_found: None,
            // A failure inside a builder fails the test, as a fixture's
            // does (area 13).
            fallible: typed::Fallible::Never,
            attaches: fact.attaches,
        }
    }

    /// The fields given in a block, each as its field's key and value.
    fn fields_given(
        &mut self,
        list: Option<ast::MemberList>,
        host: &str,
        prefix: &[String],
    ) -> Vec<(Key, SiteId)> {
        let mut out = Vec::new();
        for (name, member) in tree::members(list) {
            let Some(text) = tree::name_text(&name) else {
                continue;
            };
            let mut path = prefix.to_vec();
            path.push(text);
            let field = field_key(self.names, host, &path);
            self.node(name.syntax(), Some(field.clone()), false);
            if let Some(value) = member.value() {
                out.push((field, self.expr(&value)));
            }
        }
        out
    }

    fn reject(&mut self, reject: &ast::RejectExpr) -> typed::Expr {
        let key = node_key(reject.syntax());
        let failure = self.facts.rejects.get(&key).cloned();
        let failure_key = failure.as_deref().and_then(|name| self.type_key(name));
        let fields = match (reject.expr(), &failure) {
            (Some(Expr::NameRef(name)), _) => {
                self.path_names(&[name]);
                Vec::new()
            }
            (Some(Expr::RecordExpr(record)), Some(failure)) => {
                if let Some(Expr::NameRef(name)) = record.expr() {
                    self.path_names(&[name]);
                }
                self.fields_given(record.member_list(), failure, &[])
            }
            (Some(other), _) => {
                self.scan(other.syntax());
                Vec::new()
            }
            (None, _) => Vec::new(),
        };
        typed::Expr::Reject {
            failure: failure_key,
            fields,
        }
    }

    fn match_expr(&mut self, subject: &ast::MatchExpr) -> typed::Expr {
        let key = node_key(subject.syntax());
        let at = self.sites.len() - 1;
        let lowered_subject = subject.expr().map(|value| self.expr(&value));
        let mut arms = Vec::new();
        for arm in subject
            .match_arm_list()
            .iter()
            .flat_map(ast::MatchArmList::match_arms)
        {
            let branch = self.branch(at, arm.syntax());
            let (pattern, binding) = match arm.pat() {
                Some(pat) => self.pattern(&pat),
                None => (Pattern::Unknown, None),
            };
            let body = match (arm.block(), arm.expr()) {
                (Some(block), _) => ArmBody::Block(self.block(Some(block))),
                (None, Some(value)) => ArmBody::Value(self.expr(&value)),
                (None, None) => ArmBody::Empty,
            };
            arms.push(typed::Arm {
                pattern,
                binding,
                body,
                branch,
            });
        }
        typed::Expr::Match {
            subject: lowered_subject,
            outcome: self.facts.outcomes.contains(&key),
            arms,
        }
    }

    fn pattern(&mut self, pat: &Pat) -> (Pattern, Option<LocalId>) {
        match pat {
            Pat::WildcardPat(_) => (Pattern::Wildcard, None),
            Pat::LiteralPat(written) => {
                let value = written.literal().map_or(Const::Other, |value| {
                    Const::from_literal(&value, written.minus_token().is_some())
                });
                let pattern = match value {
                    Const::Bool(true) => Pattern::True,
                    Const::Bool(false) => Pattern::False,
                    Const::None => Pattern::None,
                    other => literal(&other).map_or(Pattern::Unknown, Pattern::Literal),
                };
                (pattern, None)
            }
            Pat::CasePat(case) => {
                let refs: Vec<ast::NameRef> = case
                    .path()
                    .map(|path| path.name_refs().collect())
                    .unwrap_or_default();
                let pattern = match self.facts.patterns.get(&node_key(pat.syntax())).cloned() {
                    Some(PatternFact::Variant(host, variant)) => {
                        self.path_names(&refs);
                        Pattern::Variant(variant_key(self.names, &host, &variant))
                    }
                    Some(PatternFact::Some) => Pattern::Some,
                    Some(PatternFact::Success) => Pattern::Success,
                    Some(PatternFact::Failure(failure)) => {
                        self.path_names(&refs);
                        self.type_key(&failure)
                            .map_or(Pattern::Unknown, Pattern::Failure)
                    }
                    Some(PatternFact::Wildcard) => Pattern::Wildcard,
                    Some(PatternFact::Caller(kind)) => Pattern::Caller(kind),
                    Some(PatternFact::Unknown) | None => {
                        self.path_names(&refs);
                        Pattern::Unknown
                    }
                };
                let binding = case
                    .pat_binding()
                    .and_then(|binding| binding.name())
                    .and_then(|name| self.declared(&name));
                (pattern, binding)
            }
        }
    }
}

/// The key of `entity`'s transition `name`: `transition Loan.check_in`,
/// under the entity so a rename of the entity carries it.
pub(crate) fn transition_key(registry: &jadpo_graph::Registry, entity: &str, name: &str) -> Key {
    let born = registry.born(jadpo_graph::Kind::Entity, entity, None);
    registry.key(
        jadpo_graph::Kind::Transition,
        &format!("{entity}.{name}"),
        Some((entity, &born)),
    )
}
