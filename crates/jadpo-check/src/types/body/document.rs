//! `documents.html(document, locale:)` (area 16, "Documents"; chunk C6):
//! a value of one of the application's documents rendered to its HTML in
//! the locale given, through the callable its template became, wrapped in
//! the document layout. It is pure, so a test renders a document and
//! reads what it gives.

use jadpo_diag::{Diagnostic, rule};
use jadpo_syntax::ast::{self, Expr};

use super::super::ty::{Prim, Ty, TypeRef};
use super::facts::Reach;
use super::{Body, CallKind};

impl Body<'_> {
    pub(super) fn document_html(
        &mut self,
        call: &ast::CallExpr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        const REASON: &str = "`documents.html(document, locale:)` renders one value of a document's type, a `type X = Document { ... }`, to the HTML its template writes, in the locale given.";
        let result = Ty::Prim(Prim::Text);
        let pure = CallKind::Pure(written.to_string());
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
                .reason(REASON)
                .next(next),
            );
            return (result, pure, Reach::Unknown);
        }
        let Some(ty) = ty.filter(|ty| !ty.has_error()) else {
            return (result, pure, Reach::Unknown);
        };
        if let Some(key) = crate::documents::document_key(self.db, self.project, &ty) {
            return (result, pure, Reach::Document(key));
        }
        let Some(value) = value else {
            return (result, pure, Reach::Unknown);
        };
        let span = self.span(&value);
        self.out.push(
            Diagnostic::new(
                &rule::TYPE_MISMATCH,
                format!("`{ty}` can't be used where a document is required"),
            )
            .at(span, format!("this is `{ty}`"))
            .reason(REASON)
            .next("Pass a value of a document's type, built with its fields"),
        );
        (result, pure, Reach::Unknown)
    }
}
