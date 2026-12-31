//! The derived files `jadpo check` writes to `build/` (areas 14 and 18):
//! the manifest and the views of it that areas 1 to 4 can fill. Each is
//! canonical, so the same source always writes the same bytes, and a file
//! whose bytes would not change is left alone.
//!
//! Written for a project only, never for loose files, and also when the
//! check finds errors, so what an agent looks up is never stale (area 14,
//! "`check` writes derived files"); the manifest's `errors` says the graph may be incomplete.
//! The other views come with their areas: the schema, query and
//! permissions reports in `build/report/` (5, 6, 9) and the monitoring
//! rules (16). Since chunk 4.1 each API's OpenAPI document is written to
//! `build/openapi/<api>.json` once its routes read cleanly (area 7), and
//! since chunk 4.4 the permissions report to `build/report/permissions.md`
//! and `.json` once policy reads cleanly (area 9). Since chunk 7.1b each
//! of the app's own integrations' surfaces to
//! `build/providers/<name>/<version>/surface.jadpo_record` (area 11, "The
//! surface"): an installed package carries its own, committed. Since
//! chunk 7.1c the network report to `build/report/network.md` and `.json`
//! once the connections read cleanly (area 11), and since chunk 7.2e2
//! the provider report to `build/report/providers.md` and `.json`.

use std::path::Path;

use jadpo_diag::{Diagnostic, rule};
use jadpo_graph::manifest::{Stamp, manifest};
use jadpo_graph::{Graph, catalogue};

use crate::help::VERSION;

/// Each API's OpenAPI document, then the text its clients show for the
/// failures it answers with, one file for each supported locale
/// ([`crate::failure_text`]), all written to `build/openapi/`.
pub fn openapi(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = jadpo_check::routes::openapi::written(db, project)
        .iter()
        .map(|written| (written.api.clone(), written.text.clone()))
        .collect();
    // Only once the routes read cleanly, as the documents themselves are.
    if !files.is_empty() {
        files.extend(
            crate::failure_text::documents(db, project)
                .into_iter()
                .map(|(name, document)| (name, document.to_document())),
        );
    }
    files
}

/// The surface of each of the app's own integrations in
/// `shared/providers/`, by the path it is written to in `build/`.
pub fn surfaces(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Vec<(String, String)> {
    jadpo_check::surface::homes(db, project)
        .values()
        .filter(|home| !home.installed)
        .filter_map(|home| {
            let text = jadpo_check::surface::text(db, project, &home.folder, None)?;
            Some((
                format!(
                    "build/{}/{}/{}/{}",
                    jadpo_db::PROVIDERS,
                    home.name,
                    home.version,
                    jadpo_db::record::SURFACE_FILE
                ),
                text,
            ))
        })
        .collect()
}

/// The network report (area 11, question 9; chunk 7.1c), once the
/// connections read cleanly: `build/report/network.md` and its `.json`
/// twin, every host the app can reach by the connection that reaches it.
pub fn network(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Vec<(String, String)> {
    if !jadpo_check::connections::connection_problems(db, project).is_empty()
        || !jadpo_check::config::connection_problems(db, project).is_empty()
    {
        return Vec::new();
    }
    let report = jadpo_check::connections::report(db, project);
    vec![
        ("build/report/network.md".to_string(), report.markdown),
        (
            "build/report/network.json".to_string(),
            report.json.to_document(),
        ),
    ]
}

/// The monitoring rules (area 16, "Thresholds across requests"; chunk
/// B13), once the thresholds read cleanly: `build/monitoring/prometheus.yaml`
/// and `openslo.yaml`, each only while it has something to say. `None`
/// while the thresholds have problems, so the files already there are
/// left as they were.
pub fn monitoring(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
) -> Option<Vec<(String, String)>> {
    if !jadpo_check::thresholds::clean(db, project) {
        return None;
    }
    let thresholds = jadpo_check::thresholds::thresholds(db, project);
    let floors = jadpo_check::thresholds::project_floors(db, project);
    Some(
        jadpo_check::thresholds::rules(&thresholds.thresholds, &floors)
            .into_iter()
            .map(|(file, text)| (format!("{MONITORING}/{file}"), text))
            .collect(),
    )
}

/// Where the monitoring rules are written.
pub const MONITORING: &str = "build/monitoring";

/// Removes the monitoring rules `rules` no longer holds, so a tool never
/// applies a threshold that is gone.
pub fn remove_stale_monitoring(root: &Path, rules: &[(String, String)]) {
    for file in ["prometheus.yaml", "openslo.yaml"] {
        let path = format!("{MONITORING}/{file}");
        if !rules.iter().any(|(written, _)| *written == path) {
            let _ = std::fs::remove_file(root.join(&path));
        }
    }
}

/// The provider report (area 11, layers 4 and 5; chunk 7.2e2), once the
/// connections read cleanly and the app has an integration of its own:
/// `build/report/providers.md` and its `.json` twin, each call confirmed
/// or not and each imported type it reaches reviewed or not, for `jadpo
/// approval`.
pub fn providers(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Vec<(String, String)> {
    if !jadpo_check::connections::connection_problems(db, project).is_empty() {
        return Vec::new();
    }
    let Some((markdown, json)) = jadpo_check::review::report(db, project) else {
        return Vec::new();
    };
    vec![
        ("build/report/providers.md".to_string(), markdown),
        (
            "build/report/providers.json".to_string(),
            json.to_document(),
        ),
    ]
}

/// The personal-data report (area 15; chunk V5): `build/report/personal-data.md`
/// and its `.json` twin, each connection personal data leaves through and
/// the hosts it reaches.
pub fn personal_data(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Vec<(String, String)> {
    let report = jadpo_check::personal_data::report(db, project);
    vec![
        (PERSONAL_DATA_MD.to_string(), report.markdown),
        (PERSONAL_DATA_JSON.to_string(), report.json.to_document()),
    ]
}

/// Removes the personal-data report: a project with errors may hold calls
/// the walk can't see, so one left from before would say less than the
/// code does (chunk V5).
pub fn remove_personal_data(root: &Path) {
    for path in [PERSONAL_DATA_MD, PERSONAL_DATA_JSON] {
        let _ = std::fs::remove_file(root.join(path));
    }
}

const PERSONAL_DATA_MD: &str = "build/report/personal-data.md";
const PERSONAL_DATA_JSON: &str = "build/report/personal-data.json";

/// The tools' views of the graph (area 14, "The `build/` folder"):
/// `build/inventory/`, `build/audit/` and `build/compatibility/`, written
/// whether or not there are errors, as the manifest they are made from is.
pub fn views(graph: &Graph) -> Vec<(String, String)> {
    jadpo_graph::views::views(graph)
        .into_iter()
        .map(|(path, value)| (path, value.to_document()))
        .collect()
}

/// The error catalogue (area 14, "The `build/` folder"):
/// `build/diagnostics/errors.json`, every error the check found, each as
/// `jadpo check --json --full` gives it, so an agent reads the project's
/// errors without running the check again. Empty when there are none.
pub fn diagnostics(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    diagnostics: &[Diagnostic],
) -> (String, String) {
    let sources = jadpo_db::source_texts(db, project);
    let document = jadpo_term::Json::object([
        (
            "format",
            jadpo_term::Json::Int(jadpo_graph::manifest::FORMAT),
        ),
        ("errors", jadpo_term::Json::Int(diagnostics.len() as i64)),
        (
            "diagnostics",
            jadpo_term::Json::array(
                diagnostics
                    .iter()
                    .map(|diagnostic| jadpo_term::diagnostic_json(diagnostic, &sources)),
            ),
        ),
    ]);
    (DIAGNOSTICS.to_string(), document.to_document())
}

const DIAGNOSTICS: &str = "build/diagnostics/errors.json";

/// The schema and query reports (areas 5, 6 and 14; chunk T4):
/// `build/report/database.md` and `queries.md`, each with a `.json` twin,
/// for a project with no errors, since a query or a body that doesn't
/// check leaves the counts unknown. `plan` is the project's own, with or
/// without its backfills.
pub fn database_and_queries(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    graph: &Graph,
    plan: &jadpo_plan::Plan,
) -> Vec<(String, String)> {
    let database = jadpo_check::data::report::database(db, project);
    let queries = crate::query_report::report(db, project, graph, plan);
    vec![
        (DATABASE[0].to_string(), database.markdown.clone()),
        (DATABASE[1].to_string(), database.json.to_document()),
        (DATABASE[2].to_string(), queries.markdown),
        (DATABASE[3].to_string(), queries.json.to_document()),
    ]
}

/// Removes the schema and query reports a project with errors can't
/// write, so none left from before says less than the code does.
pub fn remove_database_and_queries(root: &Path) {
    for path in DATABASE {
        let _ = std::fs::remove_file(root.join(path));
    }
}

const DATABASE: [&str; 4] = [
    "build/report/database.md",
    "build/report/database.json",
    "build/report/queries.md",
    "build/report/queries.json",
];

/// What the manifest says of the check that wrote it (area 18): the
/// compiler, how many errors it found, the commit the project is at and
/// whether its tree was modified, and each deployable's target and build
/// id ([`crate::stamp`]; chunks 8.1o2 and 8.1o3), which a project with
/// errors has none of.
pub fn stamp(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    root: &Path,
    errors: usize,
) -> Stamp {
    stamp_at(db, project, root, errors, crate::stamp::Asked::of(root))
}

/// [`stamp`], with git already asked for the commit.
pub fn stamp_at(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    root: &Path,
    errors: usize,
    commit: crate::stamp::Asked,
) -> Stamp {
    let lock = std::fs::read(root.join(jadpo_db::LOCK)).unwrap_or_default();
    let deployables = crate::stamp::deployables(db, project, errors, VERSION, &lock);
    Stamp {
        compiler: VERSION.to_string(),
        errors,
        source: Some(commit.answer()),
        deployables,
    }
}

/// Writes every derived file; the paths written, relative to the root.
pub fn write(
    root: &Path,
    graph: &Graph,
    stamp: &Stamp,
    openapi: &[(String, String)],
    permissions: Option<&jadpo_check::policy::report::Report>,
    surfaces: &[(String, String)],
) -> Result<Vec<String>, Box<Diagnostic>> {
    let libraries = catalogue::libraries(graph);
    let failures = catalogue::failures(graph);
    let mut files = vec![
        (
            "build/manifest.json".to_string(),
            manifest(graph, stamp).to_document(),
        ),
        (
            "build/catalogue/libraries.md".to_string(),
            libraries.markdown,
        ),
        (
            "build/catalogue/libraries.json".to_string(),
            libraries.json.to_document(),
        ),
        ("build/catalogue/failures.md".to_string(), failures.markdown),
        (
            "build/catalogue/failures.json".to_string(),
            failures.json.to_document(),
        ),
    ];
    // One OpenAPI document per API (area 7), once its routes read cleanly.
    for (api, text) in openapi {
        files.push((format!("build/openapi/{api}.json"), text.clone()));
    }
    // Who may do what to every entity (area 9), once policy reads cleanly.
    if let Some(report) = permissions {
        files.push((
            "build/report/permissions.md".to_string(),
            report.markdown.clone(),
        ));
        files.push((
            "build/report/permissions.json".to_string(),
            report.json.to_document(),
        ));
    }
    // The app's own integrations' surfaces and the network report (area
    // 11).
    files.extend(surfaces.iter().cloned());
    let mut written = Vec::new();
    for (path, text) in files {
        put(root, &path, &text)?;
        written.push(path);
    }
    Ok(written)
}

/// Writes `text` to `path` under `root` through a temporary file, so a
/// reader never sees half of it, unless it already holds those bytes.
pub(crate) fn put(root: &Path, path: &str, text: &str) -> Result<(), Box<Diagnostic>> {
    let target = root.join(path);
    if std::fs::read(&target).is_ok_and(|bytes| bytes == text.as_bytes()) {
        return Ok(());
    }
    let failed = |error: std::io::Error| {
        Box::new(
            Diagnostic::new(
                &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                format!("`{path}` couldn't be written"),
            )
            .reason(format!("Writing it failed: {error}."))
            .next("Check that `build/` can be written, then run `jadpo check` again"),
        )
    };
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".partial");
    let temporary = target.with_file_name(name);
    std::fs::write(&temporary, text).map_err(failed)?;
    std::fs::rename(&temporary, &target).map_err(failed)
}
