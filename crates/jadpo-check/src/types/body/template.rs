//! Email templates (area 16, "Email"; chunk 7.3): an email's `.html` and
//! `.txt` and the shared layout, checked by the body checker as a
//! callable is, so a template's expressions are Jadpo's own, typed the
//! same way, and lowered to a typed body both executors run.
//!
//! A template's callable takes its email's fields, `to` and `locale`
//! first, or the layout's `content`, `subject` and `locale`, and gives
//! the text it writes: each piece of text as it is, each `{{ value }}`
//! written out (escaped in HTML unless it is `Html`, a number in its
//! locale's way, an enum in its wording), `{{ if }}` and `{{ for }}` as
//! their statements. Templates are strict: they read their fields,
//! translate and format, and nothing else ([`Body::template_outside`]);
//! what they write out is text, a number or an enum with wording.

use std::collections::BTreeSet;

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::body::{self as typed, BinaryOp, Callee, Expr as TypedExpr, Node};
use jadpo_graph::{Key, Kind};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::facts::{LocalFact, node_key};
use super::{Body, Checked, Context, Local, LocalKind};
use crate::emails::TemplateHost;
use crate::lookups::{Lookup, Name};
use crate::tree;
use crate::types::{Def, Prim, Ty, VariantDef};

/// How a value a template writes out is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TemplateWrite {
    /// Text, escaped in an HTML template.
    Text,
    /// An `Html` value, made safe by its construction, written as it is.
    Html,
    /// A number, written in the template's locale's way (`text.format`).
    Number,
    /// An enum's value in its wording, by its translation's key.
    Enum(String),
    /// `{{ app.display_name }}`: the application's `display_name:`.
    AppName(String),
    /// `{{ locale.direction }}`: the locale's text direction in Jadpo's
    /// wording, `ltr` or `rtl`.
    Direction,
    /// `{{ words.help }}` in a component's template: the text it is given
    /// for the word.
    Word(usize),
    /// A value in an attribute nobody is read, as `text.from` writes it.
    Plain,
    /// A plain enum's value by its own name, as its API sends it: the enum,
    /// and each variant with that name.
    Named(String, Vec<(String, String)>),
}

/// A partial a template includes (chunk 7.3c): the callable its template
/// of the including kind became, and for each of its fields after
/// `locale`, in order, the argument that gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IncludeFact {
    pub(crate) key: Key,
    pub(crate) args: Vec<Option<usize>>,
}

/// The name of the document a document's template's callable is given,
/// which no template can write.
pub(crate) const DOCUMENT_PARAM: &str = "<document>";

/// The translation key of Jadpo's wording of `TextDirection`.
pub(crate) const DIRECTION_WORDING: &str = "jadpo.text_direction";

/// The checked template at `path`: its problems and its typed body, the
/// callable its email's delivery renders it with.
#[salsa::tracked(returns(ref))]
pub fn template_body<'db>(db: &'db dyn Db, project: Project, path: Name<'db>) -> Checked {
    let path = path.text(db);
    let Some(host) = crate::emails::template_host(db, project, path) else {
        return Checked::default();
    };
    let Some(text) = project
        .records(db)
        .iter()
        .find(|record| &record.path == path)
        .and_then(|record| record.text.as_ref().ok())
    else {
        return Checked::default();
    };
    let parse = jadpo_syntax::parse_template(text);
    let syntax_problems: Vec<Diagnostic> = parse
        .errors()
        .iter()
        .map(|error| error.to_diagnostic(path))
        .collect();
    if !syntax_problems.is_empty() {
        return Checked {
            problems: syntax_problems,
            ..Checked::default()
        };
    }
    let Some(template) = ast::Template::cast(parse.syntax()) else {
        return Checked::default();
    };
    let lookup = Lookup::within(db, project, &host.ownership);
    let mut checker = Body::new(db, project, path, &host.ownership, &lookup);
    checker.context = Context::Template;
    checker.word = "template";
    checker.flow.name = host.label.clone();
    checker.links = host.plain.is_some();
    checker.template(&host, &template);
    let body = super::lower::lower_template(&checker, &lookup, text, &template, &host);
    let mut problems = std::mem::take(&mut checker.out);
    // What the template does besides reading, translating and formatting
    // is the one mistake in it.
    if problems.is_empty() {
        problems = checker.template_outside(&body, &host);
    }
    problems.append(&mut checker.resolved);
    Checked {
        problems,
        key: Some(Key::new(Kind::Function, &host.label)),
        body: std::sync::Arc::new(body),
        ..Checked::default()
    }
}

/// The fields of `SentEmail`, what `email.sent` lists (chunk 7.3c), when
/// `ty` is one.
pub(crate) fn sent_email_fields(ty: &Ty) -> Option<Vec<(&'static str, Ty)>> {
    let Ty::Opaque(name, args) = ty.strip_nullable() else {
        return None;
    };
    if name != jadpo_std::email::SENT_EMAIL || !args.is_empty() {
        return None;
    }
    let text = || Ty::Prim(Prim::Text);
    Some(
        jadpo_std::email::SENT_EMAIL_FIELDS
            .iter()
            .map(|field| {
                let ty = match *field {
                    "to" | "from" => Ty::Prim(Prim::Email),
                    "html" | "text" => text().nullable(),
                    "links" | "attachments" => Ty::List(Box::new(text())),
                    "sign_in_token" => Ty::Prim(Prim::SignInToken).nullable(),
                    "sign_in_code" => Ty::Prim(Prim::SignInCode).nullable(),
                    "privacy_token" => Ty::Prim(Prim::SignInToken).nullable(),
                    "unsubscribe_token" => text().nullable(),
                    _ => text(),
                };
                (*field, ty)
            })
            .collect(),
    )
}

/// The names a template's body reads, among the ones it is given.
pub fn template_reads(body: &typed::Body) -> BTreeSet<String> {
    body.sites
        .iter()
        .filter_map(|site| match &site.node {
            Node::Expr(TypedExpr::Local(local)) => {
                let local = body.local(*local);
                (local.kind == typed::LocalKind::Param).then(|| local.name.clone())
            }
            _ => None,
        })
        .collect()
}

impl Body<'_> {
    /// `email.sent` (chunk 7.3c): every email a test has sent so far, read
    /// only in a test.
    pub(super) fn sent_emails(&mut self, span: Span, expr: &Expr) -> Ty {
        if !self.test {
            self.out.push(
                Diagnostic::new(&rule::EMAIL_SENT_CONTEXT, "`email.sent` is read outside a test")
                    .at(span, "not in a test")
                    .reason("`email.sent` lists the emails a test sent, which `jadpo test` catches in place of sending them; outside a test an email goes out once its action commits, and nothing keeps it to read.")
                    .next("Read `email.sent` in a test, after the action that sends the email"),
            );
            return Ty::Error;
        }
        self.facts.sent_emails.insert(node_key(expr.syntax()));
        Ty::List(Box::new(Ty::Opaque(
            jadpo_std::email::SENT_EMAIL.to_string(),
            Vec::new(),
        )))
    }

    /// Checks a template against what it is written for.
    pub(super) fn template(&mut self, host: &TemplateHost, template: &ast::Template) {
        self.scopes.push(Vec::new());
        // A document's template's callable is given the document, whose
        // fields it unpacks into the names its template reads; the
        // template never names it (area 16, "Documents").
        if let Some(document) = &host.document {
            self.facts.locals.push(LocalFact {
                name: DOCUMENT_PARAM.to_string(),
                ty: Ty::Named(document.canonical.clone()),
                kind: LocalKind::Param,
                span: Span::new(self.path, 0, 0),
            });
        }
        for (name, ty, span) in &host.names {
            let id = self.facts.locals.len();
            self.facts.locals.push(LocalFact {
                name: name.clone(),
                ty: ty.clone(),
                kind: LocalKind::Param,
                span: span.clone(),
            });
            if let Some(scope) = self.scopes.last_mut() {
                scope.push(Local {
                    id,
                    name: name.clone(),
                    ty: ty.clone(),
                    kind: LocalKind::Param,
                    span: span.clone(),
                    binding: None,
                    used: true,
                });
            }
        }
        self.template_parts(template.template_body(), host);
        self.pop_scope();
        if !self.unknown_name {
            let unused = std::mem::take(&mut self.unused);
            for local in unused {
                self.unused_variable(&local);
            }
        }
    }

    fn template_parts(&mut self, body: Option<ast::TemplateBody>, host: &TemplateHost) {
        for part in body.iter().flat_map(ast::TemplateBody::template_parts) {
            match part {
                ast::TemplatePart::TemplateLiteral(_) => {}
                ast::TemplatePart::TemplateValue(value) => {
                    if let Some(expr) = value.expr() {
                        self.template_value(&expr, host);
                    }
                }
                ast::TemplatePart::TemplateIf(branch) => {
                    for block in super::present::blocks(&branch) {
                        if let Some(condition) = &block.condition {
                            self.condition(condition);
                        }
                        self.scopes.push(Vec::new());
                        self.inside(&block, |body| body.template_parts(block.body.clone(), host));
                        self.pop_scope();
                    }
                }
                ast::TemplatePart::TemplateFor(each) => {
                    let tag = each.template_for_tag();
                    let item = match tag.as_ref().and_then(ast::TemplateForTag::expr) {
                        Some(expr) => self.loop_item(&expr),
                        None => Ty::Error,
                    };
                    self.scopes.push(Vec::new());
                    self.declare(
                        tag.as_ref().and_then(ast::TemplateForTag::name),
                        item,
                        LocalKind::Item,
                        None,
                        "variable",
                    );
                    self.loops += 1;
                    self.template_parts(each.template_body(), host);
                    self.loops -= 1;
                    self.pop_scope();
                }
                ast::TemplatePart::TemplateInclude(include) => self.include(&include, host),
            }
        }
    }

    /// `{{ include name(field: value, ...) }}` (chunk 7.3c): a partial
    /// this template may reach, with its template of this one's kind, given
    /// each of its fields once by name; its `locale` goes with it.
    fn include(&mut self, include: &ast::TemplateInclude, host: &TemplateHost) {
        // The template's own reader says a component includes nothing.
        if host.plain.is_some() {
            return;
        }
        const REASON: &str = "A partial is a `type Name = EmailPartial { ... }` in `shared/emails/` or the domain's own `emails/`, its `.html` and `.txt` beside it; a template includes it as `{{ include name(field: value, ...) }}`, giving each of its fields once by name, and its locale goes with it.";
        let invalid = |message: String, span: Span, label: &str, next: String| {
            Diagnostic::new(&rule::EMAIL_PARTIAL_INVALID, message)
                .at(span, label.to_string())
                .reason(REASON)
                .next(next)
        };
        let Some(Expr::CallExpr(call)) = include.expr() else {
            let span = self.span(include);
            self.out.push(invalid(
                "`{{ include }}` names no partial".to_string(),
                span,
                "not a partial's call",
                "Write `{{ include button(label: ..., url: ...) }}`, naming a partial and giving its fields".to_string(),
            ));
            return;
        };
        let called = match call.expr() {
            Some(Expr::NameRef(name)) => tree::name_ref_text(&name),
            _ => None,
        };
        let Some(called) = called else {
            let span = self.span(&call);
            self.out.push(invalid(
                "`{{ include }}` names no partial".to_string(),
                span,
                "not a partial's name",
                "Name the partial as written in snake case, `{{ include button(...) }}`"
                    .to_string(),
            ));
            self.args_only(&call);
            return;
        };
        let callee_span = call
            .expr()
            .map_or_else(|| self.span(&call), |callee| self.span(&callee));
        let analysis = crate::emails::analysis(self.db, self.project);
        let Some(partial) = analysis.partial_called(&called).cloned() else {
            let near = jadpo_diag::nearest(
                &called,
                analysis
                    .partials
                    .iter()
                    .map(|partial| partial.called.as_str()),
            );
            let type_name = crate::case::to_camel(&called);
            let next = match near {
                Some(near) => format!(
                    "Include `{near}`, or declare `type {type_name} = EmailPartial {{ ... }}` in `shared/emails/` or this domain's `emails/`"
                ),
                None => format!(
                    "Declare `type {type_name} = EmailPartial {{ ... }}` in `shared/emails/` or this domain's `emails/`"
                ),
            };
            self.out.push(invalid(
                format!("`{called}` isn't a partial"),
                callee_span,
                "no such partial",
                next,
            ));
            self.args_only(&call);
            return;
        };
        // A domain's partial is its own emails'; a shared one everyone's.
        if let jadpo_db::Ownership::Domain(domain) = &partial.ownership
            && host.ownership.domain() != Some(domain.as_str())
        {
            self.out.push(invalid(
                format!("`{called}` is domain `{domain}`'s partial"),
                callee_span,
                "another domain's",
                format!(
                    "Move `{}` to `shared/emails/` so every domain's emails can include it, or give this domain a partial of its own",
                    partial.type_name
                ),
            ));
            self.args_only(&call);
            return;
        }
        let template = if host.html {
            &partial.html
        } else {
            &partial.text
        };
        if template.is_none() {
            let (kind, stem) = (
                if host.html { "html" } else { "txt" },
                partial.path.trim_end_matches(".jadpo").to_string(),
            );
            self.out.push(invalid(
                format!("`{called}` has no `.{kind}` template"),
                callee_span,
                "nothing to include here",
                format!("Create `{stem}.{kind}` beside `{}`", partial.path),
            ));
            self.args_only(&call);
            return;
        }
        // Its own fields, after the `locale` that goes with it.
        let fields: Vec<(String, Ty)> = partial
            .fields
            .iter()
            .skip(crate::types::PARTIAL_FIELDS.len())
            .map(|(name, ty, _)| (name.clone(), ty.clone()))
            .collect();
        let args = Self::arguments(&call);
        let mut given: Vec<Option<usize>> = vec![None; fields.len()];
        let mut ok = true;
        for (index, arg) in args.iter().enumerate() {
            let Some(value) = arg.expr() else { continue };
            let Some(name) = Self::arg_name(arg) else {
                ok = false;
                let span = self.span(&value);
                self.out.push(invalid(
                    format!("`{called}` is given a value without its field's name"),
                    span,
                    "no field named",
                    format!(
                        "Give each field by name: `{called}({})`",
                        fields
                            .iter()
                            .map(|(name, _)| format!("{name}: ..."))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
                self.infer(&value);
                continue;
            };
            let name_span = arg
                .name()
                .map_or_else(|| self.span(&value), |n| self.span(&n));
            if crate::types::PARTIAL_FIELDS
                .iter()
                .any(|(own, _)| *own == name)
            {
                ok = false;
                self.out.push(invalid(
                    format!("`{called}` is given `{name}:`, which goes with it"),
                    name_span,
                    "given already",
                    format!("Remove `{name}:`; a partial is written in the locale of the template that includes it"),
                ));
                self.infer(&value);
                continue;
            }
            let Some(slot) = fields.iter().position(|(field, _)| *field == name) else {
                ok = false;
                let next = match jadpo_diag::nearest(&name, fields.iter().map(|(f, _)| f.as_str()))
                {
                    Some(near) => format!("Give `{near}:` instead of `{name}:`"),
                    None => format!("Remove `{name}:`"),
                };
                self.out.push(invalid(
                    format!("`{called}` has no field `{name}`"),
                    name_span,
                    "not one of its fields",
                    next,
                ));
                self.infer(&value);
                continue;
            };
            if given[slot].is_some() {
                ok = false;
                self.out.push(invalid(
                    format!("`{called}` is given `{name}:` twice"),
                    name_span,
                    "given already",
                    format!("Remove the second `{name}:`"),
                ));
                self.infer(&value);
                continue;
            }
            given[slot] = Some(index);
            let ty = fields[slot].1.clone();
            self.check(&value, &ty);
        }
        if ok {
            let missing: Vec<&str> = fields
                .iter()
                .zip(&given)
                .filter(|((_, ty), given)| given.is_none() && !self.table.is_nullable(ty))
                .map(|((name, _), _)| name.as_str())
                .collect();
            if let Some(first) = missing.first() {
                let span = self.span(&call);
                let listed: Vec<String> = missing.iter().map(|name| format!("`{name}:`")).collect();
                self.out.push(invalid(
                    format!("`{called}` is given no `{first}:`"),
                    span,
                    "a field left out",
                    format!("Give {}", crate::and_list(&listed)),
                ));
            }
        }
        self.facts.includes.insert(
            node_key(call.syntax()),
            IncludeFact {
                key: partial.key(host.html),
                args: given,
            },
        );
    }

    /// `{{ value }}`: what it is, and whether it can be written out.
    fn template_value(&mut self, expr: &Expr, host: &TemplateHost) {
        if let Some(write) = self.template_special(expr) {
            self.facts
                .template_writes
                .insert(node_key(expr.syntax()), write);
            return;
        }
        let before = self.out.len();
        let ty = self.infer(expr);
        if self.out.len() > before || ty.has_error() {
            return;
        }
        let own = |(object, path): &(String, Vec<String>)| {
            object == jadpo_std::files::FILE_LINK && path.as_slice() == ["url"]
        };
        let held_to = host.links.get(&self.span(expr).start);
        let share = held_to.filter(|name| name.starts_with("data-"));
        if let Some(attribute) = share {
            let number = !self.table.is_nullable(&ty)
                && matches!(
                    self.table.representation(&ty),
                    Some(Prim::Int | Prim::Decimal)
                );
            if !number {
                let at = self.span(expr);
                self.out.push(
                    Diagnostic::new(
                        &rule::TEMPLATE_VALUE_INVALID,
                        format!("`{attribute}` is a number, and this isn't"),
                    )
                    .at(at, format!("this is `{ty}`"))
                    .reason("`data-share` is how much there is, and `data-of` how much there could be. `app.css` is given the share as `--share`, from 0 to 1.")
                    .next("Write a field that is an `Int` or a `Decimal`, and never `none`"),
                );
                return;
            }
        }
        if let Some(attribute) = held_to.filter(|_| share.is_none())
            && !self
                .facts
                .fields
                .get(&node_key(expr.syntax()))
                .is_some_and(own)
        {
            let at = self.span(expr);
            self.out
                .push(crate::journeys::components::template::could_lead_anywhere(
                    attribute, at,
                ));
            return;
        }
        let plain = host
            .plain
            .as_ref()
            .is_some_and(|plain| plain.contains(&self.span(expr).start));
        let write = match plain {
            true => self.plainly(&ty),
            false => self.writable(&ty, host),
        };
        match write {
            Ok(write) => {
                self.facts
                    .template_writes
                    .insert(node_key(expr.syntax()), write);
            }
            Err((label, next)) => {
                let written = tree::written(expr.syntax());
                let next = match self.table.is_nullable(&ty) {
                    true => super::present::ask(&written),
                    false => next,
                };
                self.out.push(
                    Diagnostic::new(
                        &rule::TEMPLATE_VALUE_INVALID,
                        format!("`{{{{ {written} }}}}` can't be written out"),
                    )
                    .at(self.span(expr), label)
                    .reason(format!(
                        "A template writes out text (`Text`, `PresentationText`, or a type built on one), a number (`Int` or `Decimal`), or an enum whose values have wording{}; `{written}` is `{ty}`.",
                        match (plain, host.html && host.plain.is_none()) {
                            (true, _) => ", and in an attribute anything with one plain form, such as an id, a date, an enum's value, `true` or `false`",
                            (false, true) => ", and `Html` as it is",
                            (false, false) => "",
                        }
                    ))
                    .next(next),
                );
            }
        }
    }

    /// `{{ app.display_name }}` and `{{ locale.direction }}`, which a
    /// template reads beside its fields (area 16, "Level 3: branding").
    fn template_special(&mut self, expr: &Expr) -> Option<TemplateWrite> {
        let Expr::FieldExpr(field) = expr else {
            return None;
        };
        let Some(Expr::NameRef(receiver)) = field.expr() else {
            return None;
        };
        let head = tree::name_ref_text(&receiver)?;
        let member = field
            .name_ref()
            .and_then(|name| tree::name_ref_text(&name))?;
        if head == "words"
            && let Some(local) = self.find(&crate::journeys::components::word_param(&member))
        {
            return Some(TemplateWrite::Word(local.id));
        }
        if head == "jadpo"
            && let Some(local) =
                self.find(&crate::journeys::components::parts::piece_param(&member))
        {
            return Some(TemplateWrite::Word(local.id));
        }
        match (head.as_str(), member.as_str()) {
            ("app", "display_name") if !self.is_local("app") => {
                let settings = crate::emails::settings(self.db, self.project);
                let Some(name) = settings.display_name.clone() else {
                    self.out.push(
                        Diagnostic::new(
                            &rule::EMAIL_SETTINGS_INVALID,
                            "`app.display_name` is written, but the application has no `display_name:`",
                        )
                        .at(self.span(expr), "no name to write")
                        .reason("`{{ app.display_name }}` writes `application { display_name: }`, the application's name as its readers see it, which `app.jadpo` doesn't give.")
                        .next("Add `display_name: \"<the application's name>\"` to `application { }` in `app.jadpo`"),
                    );
                    return Some(TemplateWrite::Text);
                };
                Some(TemplateWrite::AppName(name))
            }
            ("locale", "direction") => {
                let local = self.find("locale")?;
                if local.ty.to_string() != jadpo_std::LOCALE {
                    return None;
                }
                let id = local.id;
                self.facts.reads.insert(node_key(receiver.syntax()), id);
                Some(TemplateWrite::Direction)
            }
            _ => None,
        }
    }

    /// How a value in an attribute nobody is read is written: as a program
    /// reads it back, so an id stays an id and `1000` has no comma.
    fn plainly(&self, ty: &Ty) -> Result<TemplateWrite, (String, String)> {
        if !self.table.is_nullable(ty) {
            if let Some(Prim::Text | Prim::PresentationText) = self.table.representation(ty) {
                return Ok(TemplateWrite::Text);
            }
            if self.has_plain_text(ty) {
                return Ok(TemplateWrite::Plain);
            }
            if let Ty::Named(name) = self.table.structure(ty)
                && let Some(Def::Enum { variants }) = self.table.def(&name)
                && variants.iter().all(|variant| variant.fields.is_none())
            {
                let sent = |variant: &VariantDef| {
                    let sent = variant.wire_name.as_ref().unwrap_or(&variant.name);
                    (variant.name.clone(), sent.clone())
                };
                let named = variants.iter().map(sent).collect();
                return Ok(TemplateWrite::Named(name, named));
            }
        }
        Err((
            format!("this is `{ty}`"),
            "Write one of its fields, or compare it in `{{ if (...) }} ... {{ /if }}`; the script has all of it in `data`".to_string(),
        ))
    }

    /// How a value of type `ty` is written out, or the label and next step
    /// saying why it can't be.
    fn writable(&self, ty: &Ty, host: &TemplateHost) -> Result<TemplateWrite, (String, String)> {
        let html = host.html;
        let noun = host.noun();
        if self.table.is_nullable(ty) {
            return Err((
                "may be `none`".to_string(),
                format!(
                    "Give the {noun} a field that is never `none`, or write the value inside `{{{{ if (...) }}}}` on a field saying it is there"
                ),
            ));
        }
        let is_html = match ty {
            Ty::Named(name) => {
                name == "Html"
                    || self
                        .table
                        .parent(ty)
                        .is_some_and(|parent| parent.to_string() == "Html")
            }
            _ => false,
        };
        if is_html {
            return if host.plain.is_some() {
                Err((
                    "HTML someone else wrote".to_string(),
                    "Give the component `Text`, and write the elements around it here".to_string(),
                ))
            } else if html {
                Ok(TemplateWrite::Html)
            } else {
                Err((
                    "HTML in a text template".to_string(),
                    "Write `Html` in the `.html` template, and give the `.txt` one a `Text` field"
                        .to_string(),
                ))
            };
        }
        match self.table.representation(ty) {
            Some(Prim::Text | Prim::PresentationText) => return Ok(TemplateWrite::Text),
            Some(Prim::Int | Prim::Decimal) => return Ok(TemplateWrite::Number),
            _ => {}
        }
        // `Dye.shade`, picked into a type, is the enum it was declared as.
        let declared = self.table.structure(ty);
        if let Ty::Named(name) = &declared
            && let Some(Def::Enum { .. }) = self.table.def(name)
        {
            return match self.enum_wording(name) {
                Some(key) => Ok(TemplateWrite::Enum(key)),
                None => Err((
                    format!("`{name}` has no wording"),
                    format!("Word `{name}`'s values in its domain's language files"),
                )),
            };
        }
        let shown = ty.to_string();
        let next = if self.table.representation(ty) == Some(Prim::Bool) {
            "Use it as a condition: `{{ if (...) }} ... {{ /if }}`".to_string()
        } else if matches!(declared, Ty::List(_) | Ty::Set(_)) {
            "Walk it with `{{ for item in ... }} ... {{ /for }}`, writing each item".to_string()
        } else if let Ty::Named(name) = &declared
            && let Some(Def::Fields { .. }) = self.table.def(name)
        {
            format!("Write `{name}`'s fields one by one, `{{{{ value.field }}}}`")
        } else if self.has_format(ty) {
            format!("Format it with `text.format(...)`, which writes it in the {noun}'s locale")
        } else if self.links
            && matches!(&declared, Ty::Opaque(name, _) if name == jadpo_std::files::FILE)
        {
            "Write its link, `url`, in an `<img>`'s `src` or an `<a>`'s `href`".to_string()
        } else {
            format!("Give the {noun} text that says it, as a field")
        };
        Err((format!("this is `{shown}`"), next))
    }

    /// The key an enum's wording is called by: `shipping.tone`, or
    /// Jadpo's for `TextDirection`.
    fn enum_wording(&self, name: &str) -> Option<String> {
        if name == "TextDirection" {
            return Some(DIRECTION_WORDING.to_string());
        }
        for scope in crate::translations::scopes(self.db, self.project) {
            let subjects = crate::translations::subjects(
                self.db,
                self.project,
                Name::new(self.db, scope.clone()),
            );
            if let Some(subject) = subjects.list.iter().find(|subject| {
                subject.kind == crate::translations::Kind::Enum
                    && subject.type_name == name
                    && !subject.broken
            }) {
                return Some(format!("{scope}.{}", subject.key));
            }
        }
        None
    }

    /// What a template's typed body does besides reading its names,
    /// translating and formatting: `template.not_allowed` at each.
    pub(super) fn template_outside(
        &self,
        body: &typed::Body,
        host: &TemplateHost,
    ) -> Vec<Diagnostic> {
        let (noun, made) = (host.noun(), host.made());
        let arithmetic = format!(
            "Work the value out where the {noun} is {made}, and give it to the {noun} as a field"
        );
        let call = format!(
            "Call only `translations.<domain>.<message>(...)` and `text.format(...)`; work anything else out where the {noun} is {made}, and give it to the {noun} as a field"
        );
        let read = format!(
            "Read the {noun}'s fields, translate and format; work anything else out where the {noun} is {made}, and give it to the {noun} as a field"
        );
        let reason = format!(
            "Templates are strict: they read their {noun}'s fields, call translations and `text.format`, compare values in `{{{{ if }}}}` and walk lists with `{{{{ for }}}}`, so what {} says is decided where it is {made}, and a reviewer reads its words in one place.",
            match noun {
                "email" => "an email",
                "component" => "a component",
                _ => "a document",
            }
        );
        let mut out = Vec::new();
        let mut seen: Vec<(u32, u32)> = Vec::new();
        for site in &body.sites {
            let Node::Expr(expr) = &site.node else {
                continue;
            };
            let what = match expr {
                TypedExpr::Literal(_) | TypedExpr::Local(_) | TypedExpr::Field { .. } => None,
                // Several a value may be: `stage in [Stage.out, Stage.back]`.
                TypedExpr::Unary { .. } | TypedExpr::List { .. } => None,
                TypedExpr::Binary { op, lhs, .. } => match op {
                    BinaryOp::Or
                    | BinaryOp::And
                    | BinaryOp::Equal
                    | BinaryOp::NotEqual
                    | BinaryOp::In
                    | BinaryOp::Less
                    | BinaryOp::LessEqual
                    | BinaryOp::Greater
                    | BinaryOp::GreaterEqual => None,
                    // The template's own text joined: what lowering writes.
                    BinaryOp::Add if writes_out(body, *lhs) => None,
                    _ => Some(("arithmetic", arithmetic.as_str())),
                },
                TypedExpr::Call { callee, .. } => match callee {
                    Callee::Translation(_) | Callee::Escape => None,
                    // `{{ include ... }}`: a partial's template (chunk 7.3c).
                    Callee::Function(key)
                        if key.name().starts_with(crate::emails::PARTIAL_LABEL) =>
                    {
                        None
                    }
                    // A document's HTML handed to the document layout
                    // (chunk C6), which lowering writes.
                    Callee::Function(key) if *key == crate::documents::layout_key() => None,
                    Callee::Std(jadpo_std::Op::TextFormat | jadpo_std::Op::LocaleDirection) => None,
                    // A component's value in an attribute, as lowering
                    // writes it.
                    Callee::Std(jadpo_std::Op::TextFrom) if host.plain.is_some() => None,
                    Callee::Variant(_) => None,
                    _ => Some(("a call", call.as_str())),
                },
                // A plain variant, which a value is compared with.
                TypedExpr::Build {
                    callee: Callee::Variant(_),
                    fields,
                    ..
                } if fields.is_empty() => None,
                // A variant's own name, as lowering writes it.
                TypedExpr::Match {
                    subject: Some(subject),
                    ..
                } if (body.site(*subject).start, body.site(*subject).end)
                    == (site.start, site.end) =>
                {
                    None
                }
                // What `{{ if (... != none) }}` holds, as lowering writes it.
                TypedExpr::Match { arms, .. }
                    if arms.iter().filter_map(|arm| arm.binding).any(|held| {
                        self.facts
                            .narrowed
                            .values()
                            .any(|id| *id == held.0 as usize)
                    }) =>
                {
                    None
                }
                _ => Some(("not a read", read.as_str())),
            };
            let Some((label, next)) = what else { continue };
            // The innermost site is reported once, not each around it.
            if seen
                .iter()
                .any(|(start, end)| *start <= site.start && site.end <= *end)
            {
                continue;
            }
            seen.push((site.start, site.end));
            out.push(
                Diagnostic::new(
                    &rule::TEMPLATE_NOT_ALLOWED,
                    "A template only reads its fields, translates and formats",
                )
                .at(Span::new(self.path, site.start, site.end), label)
                .reason(reason.clone())
                .next(next),
            );
        }
        out
    }
}

/// Whether `site` reads the local a template's text is written into.
fn writes_out(body: &typed::Body, site: typed::SiteId) -> bool {
    matches!(&body.site(site).node, Node::Expr(TypedExpr::Local(local))
        if body.local(*local).name == super::lower::TEMPLATE_OUT
            && body.local(*local).kind == typed::LocalKind::VarMut)
}
