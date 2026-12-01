//! Personal-data labels on what a package sends (area 15, "What a package
//! sends"; chunk K8): every field of a type a provider package's operation
//! sends, however deep, says whether it can hold personal data, with a
//! category, a standard type that is personal data, or `personal: none`.
//! A field with none of them is `package.personal_unlabelled`, in a package
//! the app can change: its own integration, and the scratch app `jadpo
//! package check` copies a package into, so it publishes unchanged. An
//! installed package's fields are its publisher's: one published before
//! labels keeps working, its unlabelled fields counted as ones that may
//! hold personal data.

use std::collections::BTreeMap;

use jadpo_db::{Db, File, Project};
use jadpo_diag::{Diagnostic, rule};
use jadpo_syntax::ast::{AstNode, Decl};

use crate::ai_personal::{self, Label};
use crate::lookups::Lookup;
use crate::tree::{self, name_text, node_span};

/// Each unlabelled field an operation of a package the app can change
/// sends, by its host as the tables know it and its name, with the first
/// operation that sends it and the package's folder.
#[salsa::tracked(returns(ref))]
pub fn unlabelled(db: &dyn Db, project: Project) -> BTreeMap<(String, String), (String, String)> {
    let homes = crate::surface::homes(db, project);
    let lookup = Lookup::new(db, project);
    let marks = ai_personal::marks(db, project);
    let mut out = BTreeMap::new();
    for operation in &crate::providers::operations(db, project).list {
        if homes
            .get(&operation.folder)
            .is_none_or(|home| home.installed)
        {
            continue;
        }
        let Some((input, _)) = &operation.input else {
            continue;
        };
        for sent in ai_personal::sent_fields(&lookup, marks, input) {
            if sent.label == Label::Unlabelled {
                out.entry((sent.host, sent.field))
                    .or_insert_with(|| (operation.full_name(), operation.folder.clone()));
            }
        }
    }
    out
}

/// `package.personal_unlabelled` on each field declared in `file` that an
/// operation sends with no label.
#[salsa::tracked(returns(ref))]
pub fn unlabelled_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let location = jadpo_db::location(db, project, file);
    let Some(home) = location.ownership.package() else {
        return Vec::new();
    };
    if home.installed || file.path(db).ends_with(".test.jadpo") {
        return Vec::new();
    }
    let missing = unlabelled(db, project);
    if missing.is_empty() {
        return Vec::new();
    }
    let Some(source) = tree::source(db, file) else {
        return Vec::new();
    };
    let path = file.path(db);
    let mut out = Vec::new();
    for decl in source.decls() {
        let Decl::TypeDecl(decl) = decl else {
            continue;
        };
        let Some(name) = decl.name().as_ref().and_then(name_text) else {
            continue;
        };
        let host = format!("{}.{name}", home.through);
        for (key, _) in tree::members(decl.member_list()) {
            let Some(field) = name_text(&key) else {
                continue;
            };
            let Some((operation, folder)) = missing.get(&(host.clone(), field.clone())) else {
                continue;
            };
            let hosts = crate::personal_data::package_hosts(db, project, folder);
            out.push(problem(
                node_span(path, key.syntax()),
                &name,
                &field,
                operation,
                &hosts,
            ));
        }
    }
    out
}

fn problem(
    span: jadpo_diag::Span,
    host: &str,
    field: &str,
    operation: &str,
    hosts: &[String],
) -> Diagnostic {
    let to = match hosts.first() {
        Some(first) => format!(" to {first}"),
        None => String::new(),
    };
    Diagnostic::new(
        &rule::PACKAGE_PERSONAL_UNLABELLED,
        format!("`{host}.{field}` has no personal-data label"),
    )
    .at(span, format!("sent by `{operation}` with no label"))
    .reason(format!(
        "Every field a provider package sends says whether it can hold personal data, so an app sees where its people's data goes before it calls the package. `{field}` is sent by `{operation}`{to}, and says none of the three: a category, `personal: PersonalData.<category>`, when it holds personal data or may, as free text holds whatever an app puts in it; a standard type that is personal data, such as `Email`, which needs no label; or `personal: none` when it never does."
    ))
    .next(format!(
        "Check what the provider does with `{field}`, then label it `personal: PersonalData.<category>`, or `personal: none` if it can never hold personal data"
    ))
}
