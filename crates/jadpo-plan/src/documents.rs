//! Documents as PDFs (area 16, "Documents"; chunk C6b): the connection
//! `documents: { connection: }` names and how its package's mapping makes
//! a PDF of a document's HTML, as [`DocumentsPlan`] holds it.

use jadpo_check::connections::Given as Setting;
use jadpo_check::documents_mapping::Mapped;
use jadpo_db::{Db, Project};
use jadpo_std::documents::{DocumentsPlan, PdfInput};

use crate::providers::Numbering;

/// The application's documents connection and its mapping, each setting
/// read through `setting`; `None` when it names none, or one whose
/// mapping or settings don't read, which `jadpo check` has refused.
pub(crate) fn plan(
    db: &dyn Db,
    project: Project,
    numbering: &Numbering,
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<DocumentsPlan> {
    let connection = jadpo_check::documents::connection(db, project)?;
    let mapping = jadpo_check::documents_mapping::mapping_of(db, project, &connection)?;
    let given = &jadpo_check::connections::package_connections(db, project)
        .connections
        .iter()
        .find(|known| known.name == connection)?
        .settings;
    Some(DocumentsPlan {
        called: numbering
            .number(&connection, &mapping.operation)
            .unwrap_or(u32::MAX),
        operation: mapping.operation.clone(),
        ty: mapping.ty.clone(),
        input: inputs(&mapping.input, given, setting)?,
        pdf: mapping.pdf.clone(),
        connection,
    })
}

/// A mapping's input values, each setting read from the app's setting the
/// connection gives it.
fn inputs(
    mapped: &[(String, Mapped)],
    given: &[(String, Setting)],
    setting: &dyn Fn(&str) -> Option<u32>,
) -> Option<Vec<(String, PdfInput)>> {
    mapped
        .iter()
        .map(|(name, value)| {
            let input = match value {
                Mapped::Text(text) => PdfInput::Text(text.clone()),
                Mapped::Int(n) => PdfInput::Int(*n),
                Mapped::Bool(flag) => PdfInput::Bool(*flag),
                Mapped::Html => PdfInput::Html,
                Mapped::HtmlBytes => PdfInput::HtmlBytes,
                Mapped::Object { ty, members } => PdfInput::Object {
                    ty: ty.clone(),
                    members: inputs(members, given, setting)?,
                },
                Mapped::Setting(package_setting) => {
                    match given
                        .iter()
                        .find(|(known, _)| known == package_setting)
                        .map(|(_, given)| given)?
                    {
                        Setting::Setting(config) => PdfInput::Setting(setting(config)?),
                        Setting::Text(text) => PdfInput::Text(text.clone()),
                        Setting::Int(n) => PdfInput::Int(*n),
                        Setting::Bool(flag) => PdfInput::Bool(*flag),
                        Setting::Decimal(_) | Setting::Other => return None,
                    }
                }
            };
            Some((name.clone(), input))
        })
        .collect()
}
