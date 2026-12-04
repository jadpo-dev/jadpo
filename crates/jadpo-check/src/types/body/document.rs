//! `documents.html(document, locale:)` (area 16, "Documents"; chunk C6):
//! a value of one of the application's documents rendered to its HTML in
//! the locale given, through the callable its template became, wrapped in
//! the document layout. It is pure, so a test renders a document and
//! reads what it gives.
//!
//! `documents.pdf(document, locale:)` (chunk C6b) renders the same HTML
//! and hands it to the connection `documents: { connection: }` names,
//! which turns it into a PDF's `Bytes`: an outside call, so an effect, and
//! one that can end in `timed_out`, which its `attempt` maps.

use jadpo_diag::{Diagnostic, rule};
use jadpo_syntax::ast::{self, Expr};

use super::super::ty::{Prim, Ty, TypeRef};
use super::facts::Reach;
use super::{Body, CallKind, Fallible, node_key};
use jadpo_syntax::ast::AstNode;

/// What `documents.pdf` can end in besides `unavailable`: a provider that
/// took longer than its `timeout:` on every attempt.
pub(crate) const PDF_CONDITIONS: [jadpo_std::RuleKey; 1] = [jadpo_std::RuleKey::TimedOut];

impl Body<'_> {
    pub(super) fn document_html(
        &mut self,
        call: &ast::CallExpr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        const REASON: &str = "`documents.html(document, locale:)` renders one value of a document's type, a `type X = Document { ... }`, to the HTML its template writes, in the locale given.";
        let result = Ty::Prim(Prim::Text);
        let pure = CallKind::Pure(written.to_string());
        match self.document_args(call, written, REASON) {
            Some(key) => (result, pure, Reach::Document(key)),
            None => (result, pure, Reach::Unknown),
        }
    }

    /// `documents.pdf(document, locale:)` (chunk C6b): the PDF's bytes,
    /// through the connection `documents:` names.
    pub(super) fn document_pdf(
        &mut self,
        call: &ast::CallExpr,
        callee: &Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        const REASON: &str = "`documents.pdf(document, locale:)` renders one value of a document's type, a `type X = Document { ... }`, to the HTML its template writes, in the locale given, and gives the PDF the connection `documents: { connection: }` names makes of it.";
        let result = Ty::Prim(Prim::Bytes);
        let effect = CallKind::Effect(written.to_string());
        let key = self.document_args(call, written, REASON);
        let span = self.span(callee);
        if self.context.is_pure() {
            let who = super::capital(self.context.with_a());
            self.out.push(
                Diagnostic::new(
                    &rule::EFFECT_FUNCTION_PERSISTENCE,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "renders a PDF")
                .reason(format!(
                    "{who} is pure, and `{written}` sends a document to an outside service to be made a PDF; only an action renders one."
                ))
                .next(format!("Call `{written}` in an action, and pass in what it gives")),
            );
            return (result, effect, Reach::Unknown);
        }
        if self.context == super::Context::Test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("A test can't call `{written}`"),
                )
                .at(span, "renders a PDF")
                .reason(format!(
                    "`{written}` is an outside call; a test reaches one through the application's actions, every render answered with the placeholder PDF, and reads a document's HTML with `documents.html` (Testing, \"Documents\")."
                ))
                .next("Call the action that renders the document, or `documents.html` to read its HTML"),
            );
            return (result, effect, Reach::Unknown);
        }
        let connection = crate::documents::connection(self.db, self.project);
        // A `connection:` that names the wrong one is reported where it is
        // written.
        if crate::documents::settings(self.db, self.project)
            .connection
            .is_none()
        {
            self.out.push(
                Diagnostic::new(
                    &rule::DOCUMENTS_SETTINGS_INVALID,
                    format!("`{written}` needs `documents: {{ connection: }}`"),
                )
                .at(span, "no connection makes PDFs")
                .reason("A PDF is made by an outside service: `documents: { connection: }` in `app.jadpo` names the connection to a package that provides `documents`, which turns the document's HTML into a PDF. `documents.html` renders the HTML without one.")
                .next("Add a connection to a package that provides `documents`, and name it with `documents: { connection: <name> }` in `app.jadpo`"),
            );
        }
        let (Some(key), Some(connection)) = (key, connection) else {
            return (result, effect, Reach::Unknown);
        };
        self.facts.constructions.insert(
            node_key(call.syntax()),
            Fallible::Construction(
                PDF_CONDITIONS
                    .iter()
                    .map(|condition| condition.word().to_string())
                    .collect(),
            ),
        );
        (result, effect, Reach::Pdf { key, connection })
    }

    /// A document and its `locale:`, each checked: the key of the
    /// document's template's callable, when the value is a document's.
    fn document_args(
        &mut self,
        call: &ast::CallExpr,
        written: &str,
        reason: &'static str,
    ) -> Option<jadpo_graph::Key> {
        let locale_ty = self.table.resolve_std(&TypeRef::Path(
            vec![jadpo_std::LOCALE.to_string()],
            Vec::new(),
        ));
        let args = Self::arguments(call);
        let mut value: Option<Expr> = None;
        let mut locale: Option<Expr> = None;
        let mut extra = 0;
        for arg in &args {
            let Some(given) = arg.expr() else { continue };
            match Self::arg_name(arg).as_deref() {
                None if value.is_none() => value = Some(given),
                Some("locale") if locale.is_none() => locale = Some(given),
                _ => {
                    extra += 1;
                    self.infer(&given);
                }
            }
        }
        if let Some(locale) = &locale {
            self.check(locale, &locale_ty);
        }
        let ty = value.as_ref().map(|value| self.infer(value));
        if value.is_none() || locale.is_none() || extra > 0 {
            let span = self.arg_list_span(call);
            let next = match (&value, &locale) {
                (None, _) => "Pass the document, built with its fields, then `locale:`",
                (_, None) => "Pass `locale:` as well, the locale to render it in",
                _ => "Remove the extra values",
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes a document and its `locale:`"),
                )
                .at(span, format!("{} given", args.len()))
                .reason(reason)
                .next(next),
            );
            return None;
        }
        let ty = ty.filter(|ty| !ty.has_error())?;
        if let Some(key) = crate::documents::document_key(self.db, self.project, &ty) {
            return Some(key);
        }
        let value = value?;
        let span = self.span(&value);
        self.out.push(
            Diagnostic::new(
                &rule::TYPE_MISMATCH,
                format!("`{ty}` can't be used where a document is required"),
            )
            .at(span, format!("this is `{ty}`"))
            .reason(reason)
            .next("Pass a value of a document's type, built with its fields"),
        );
        None
    }
}
