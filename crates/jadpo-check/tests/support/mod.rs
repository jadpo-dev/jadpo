//! Projects built in memory for the checker's tests.

#![allow(dead_code)]

pub mod claims;

use jadpo_db::{Database, File, Layout, Project, Record};

/// A project of `files`, in the order given. A project with entities
/// gets the migration that creates their tables, as `jadpo migrate new`
/// would write it, so tests of other rules aren't told the migrations are
/// out of date; and each domain with events gets its event record, and the
/// project its access and network records, as `jadpo records update` would
/// write them.
/// The built-in `Matter` package's files, waiting as the loader holds them
/// until the app names `Matter.` (area 19, "Matter types").
fn matter(db: &Database) -> Vec<File> {
    jadpo_std_data::matter::model::SOURCES
        .iter()
        .map(|(path, text)| {
            File::new(
                db,
                format!("{}/{path}", jadpo_db::MATTER_ROOT),
                (*text).to_string(),
            )
        })
        .collect()
}

/// The start of a PNG `width` by `height` pixels, as its record holds it.
pub fn png(width: u32, height: u32) -> String {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 2, 0, 0, 0]);
    jadpo_db::picture_text(&bytes)
}

pub fn project(db: &Database, layout: Layout, files: &[(&str, &str)]) -> Project {
    // An email's and a document's templates, and a component's script and
    // template, are read as records, as the loader reads them.
    let template = |path: &str| {
        layout == Layout::Project
            && (jadpo_db::is_template(path)
                || jadpo_db::is_component_file(path)
                || jadpo_db::is_picture(path)
                || path == jadpo_db::APP_CSS)
    };
    let templates: Vec<Record> = files
        .iter()
        .filter(|(path, _)| template(path))
        .map(|(path, text)| Record {
            path: path.to_string(),
            text: Ok(text.to_string()),
        })
        .collect();
    let make = |db: &Database, mut records: Vec<Record>| {
        let inputs: Vec<File> = files
            .iter()
            .filter(|(path, _)| !template(path))
            .map(|(path, text)| File::new(db, path.to_string(), text.to_string()))
            .collect();
        records.extend(templates.iter().cloned());
        // The built-in `Matter` package's files the app names are
        // compiled, as the loader moves them in.
        let waiting = matter(db);
        let probe = Project::builder(
            inputs.clone(),
            Vec::new(),
            layout,
            Default::default(),
            Vec::new(),
        )
        .lazy(waiting.clone())
        .new(db);
        let reached = jadpo_db::lazy::reached(db, probe);
        let mut inputs = inputs;
        inputs.extend(
            waiting
                .into_iter()
                .filter(|file| reached.contains(file.path(db))),
        );
        Project::new(db, inputs, Vec::new(), layout, Default::default(), records)
    };
    let scratch = Database::default();
    let scratched = make(&scratch, Vec::new());
    let mut records = migration(&scratch, scratched);
    records.extend(event_records(&scratch, scratched));
    records.extend(root_records(&scratch, scratched));
    make(db, records)
}

/// `access.jadpo_record` and `network.jadpo_record`, as `jadpo records
/// update` writes them (chunk A8).
pub fn root_records(db: &Database, project: Project) -> Vec<Record> {
    if project.layout(db) != Layout::Project {
        return Vec::new();
    }
    let access = jadpo_check::acceptances::access::record_text(db, project);
    let network = jadpo_check::acceptances::network::record_text(db, project);
    [
        (jadpo_check::acceptances::access::PATH, access),
        (jadpo_check::acceptances::network::PATH, network),
    ]
    .into_iter()
    .filter_map(|(path, text)| {
        Some(Record {
            path: path.to_string(),
            text: Ok(text.clone()?.clone()?),
        })
    })
    .collect()
}

/// Each domain's event record, as `jadpo records update` writes it
/// (chunk 6.1c).
fn event_records(db: &Database, project: Project) -> Vec<Record> {
    if project.layout(db) != Layout::Project {
        return Vec::new();
    }
    jadpo_check::events::record::record_texts(db, project)
        .iter()
        .map(|(domain, text)| Record {
            path: jadpo_check::events::record::path(domain),
            text: Ok(text.clone()),
        })
        .collect()
}

fn migration(db: &Database, project: Project) -> Vec<Record> {
    if project.layout(db) != Layout::Project {
        return Vec::new();
    }
    let schema = (**jadpo_check::data::schema(db, project)).clone();
    if schema.stores.is_empty() {
        return Vec::new();
    }
    let name = "20260101T0000_initial";
    let sql = jadpo_graph::migration::migration_sql(&Default::default(), &schema, &|_| None)
        .map(|sql| sql.to_document(name))
        .unwrap_or_default();
    vec![
        Record {
            path: format!("database/migrations/{name}/postgres.sql"),
            text: Ok(sql),
        },
        Record {
            path: format!("database/migrations/{name}/snapshot.json"),
            text: Ok(schema.to_document()),
        },
    ]
}

/// A project of `files` with the generated records at `records`, as they
/// would be read from disk.
pub fn project_with_records(
    db: &Database,
    layout: Layout,
    files: &[(&str, &str)],
    records: &[(&str, &str)],
) -> Project {
    let inputs: Vec<File> = files
        .iter()
        .map(|(path, text)| File::new(db, path.to_string(), text.to_string()))
        .collect();
    let records = records
        .iter()
        .map(|(path, text)| Record {
            path: path.to_string(),
            text: Ok(text.to_string()),
        })
        .collect();
    Project::new(db, inputs, Vec::new(), layout, Default::default(), records)
}

/// [`project_with_records`] with the migration that creates its stores'
/// tables, as `jadpo migrate new` would write it: for a project whose
/// only table is a system table, the counts `ai: { limits: }` keeps
/// (chunk 5.5v5).
pub fn project_with_migrated_records(
    db: &Database,
    layout: Layout,
    files: &[(&str, &str)],
    records: &[(&str, &str)],
) -> Project {
    let scratch = Database::default();
    let scratched = project_with_records(&scratch, layout, files, records);
    let mut migrated = migration(&scratch, scratched);
    migrated.extend(root_records(&scratch, scratched));
    let mut all: Vec<(&str, &str)> = records.to_vec();
    for record in &migrated {
        all.push((
            record.path.as_str(),
            record.text.as_deref().unwrap_or_default(),
        ));
    }
    project_with_records(db, layout, files, &all)
}

/// A project of `files`, created in the order given and listed in path
/// order, as `jadpo_db::load` lists them: only the order the inputs were
/// made in differs.
pub fn project_in_path_order(db: &Database, layout: Layout, files: &[(&str, &str)]) -> Project {
    // An email's and a document's templates, and a component's script and
    // template, are read as records, as the loader reads them.
    let template = |path: &str| {
        layout == Layout::Project
            && (jadpo_db::is_template(path)
                || jadpo_db::is_component_file(path)
                || path == jadpo_db::APP_CSS)
    };
    let mut inputs: Vec<File> = files
        .iter()
        .filter(|(path, _)| !template(path))
        .map(|(path, text)| File::new(db, path.to_string(), text.to_string()))
        .collect();
    inputs.sort_by(|a, b| a.path(db).cmp(b.path(db)));
    let records: Vec<Record> = files
        .iter()
        .filter(|(path, _)| template(path))
        .map(|(path, text)| Record {
            path: path.to_string(),
            text: Ok(text.to_string()),
        })
        .collect();
    Project::new(db, inputs, Vec::new(), layout, Default::default(), records)
}

/// Each problem as `path rule: message`, but `data.personal_unread`: these
/// fixtures are parts of an app, each about something else, so what marks a
/// field needn't also read it. [`every_problem`] keeps it.
pub fn problems(layout: Layout, files: &[(&str, &str)]) -> Vec<String> {
    every_problem(layout, files)
        .into_iter()
        .filter(|problem| !problem.contains(" data.personal_unread: "))
        .collect()
}

/// Each problem as `path rule: message`.
pub fn every_problem(layout: Layout, files: &[(&str, &str)]) -> Vec<String> {
    let db = Database::default();
    let project = project(&db, layout, files);
    jadpo_check::check(&db, project)
        .iter()
        .map(|d| {
            let path = d
                .primary
                .as_ref()
                .map_or("", |label| label.span.path.as_str());
            format!("{path} {}: {}", d.rule.id, d.message)
        })
        .collect()
}

/// The rules of each problem, in order.
pub fn rules(layout: Layout, files: &[(&str, &str)]) -> Vec<String> {
    let db = Database::default();
    let project = project(&db, layout, files);
    jadpo_check::check(&db, project)
        .iter()
        .map(|d| d.rule.id.to_string())
        .filter(|rule| rule != "data.personal_unread")
        .collect()
}

pub const APP: (&str, &str) = ("app.jadpo", "application {}\n");

/// `fields`, a type's field lines, each a field of its own without a block
/// given `personal: <label>` (area 15, "What a package sends"): what a
/// provider package's operation sends carries a label.
pub fn labelled(fields: &str, label: &str) -> String {
    fields
        .lines()
        .map(|line| {
            let field = line.starts_with("    ")
                && !line.starts_with("     ")
                && line.contains(": ")
                && !line.ends_with('{')
                && !line.trim_start().starts_with("decline ");
            if field {
                format!("{line} {{\n        personal: {label}\n    }}\n")
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}
