//! Entities searched in an engine (area 16, "An engine instead of
//! PostgreSQL"; chunk C4): `search: { store: products_index }` names a
//! connection whose package provides `search`.
//!
//! Each such entity's records are kept in the engine as documents: the
//! record's `id`, each field `fields:` lists by its name, and, when it
//! belongs to a tenant, its tenancy reference, so a search names its
//! tenant as an equality filter. The engine is one resource of the
//! connection, as a bucket or a queue is (area 11), so one connection
//! keeps one entity's records. A record's `id` is a `Uuid`, which every
//! engine takes as a document's id.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};

use crate::data::queries::{Compare, Condition, Value};
use crate::lookups::{Name, NameView};
use crate::types::Ty;

/// One entity whose search is an engine's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EngineModel {
    /// The entity's name.
    pub entity: String,
    /// The connection to the engine's package.
    pub connection: String,
    /// The package's folder, whose `provide search` is the mapping.
    pub folder: String,
    /// The fields kept in each document, by name, in `fields:` order.
    pub fields: Vec<String>,
    /// Its tenancy reference, by name, when it belongs to a tenant.
    pub tenancy: Option<String>,
}

impl EngineModel {
    /// Whether a document holds field `name`: a field `fields:` lists, or
    /// the tenancy reference.
    pub fn holds(&self, name: &str) -> bool {
        self.fields.iter().any(|field| field == name) || self.tenancy.as_deref() == Some(name)
    }
}

/// Every entity searched in an engine, in entity name order, and the
/// problems with what they name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchEngines {
    pub of: Vec<EngineModel>,
    pub problems: Vec<Diagnostic>,
}

impl SearchEngines {
    /// The engine entity `name` is searched in, when it is.
    pub fn of_entity(&self, name: &str) -> Option<&EngineModel> {
        self.of.iter().find(|engine| engine.entity == name)
    }
}

const REASON: &str = "`store:` names the connection in `app.jadpo` of an engine that keeps the entity's words in place of PostgreSQL: a connection to a package that provides `search` with `provides/search.jadpo`. One connection is one index, so it keeps one entity's records.";

/// Every entity's `search: { store: }`, checked against the application's
/// connections and their packages.
#[salsa::tracked(returns(ref))]
pub fn engines(db: &dyn Db, project: Project) -> SearchEngines {
    let mut out = SearchEngines::default();
    let model = crate::data::data_model(db, project);
    let connections = &crate::connections::package_connections(db, project).connections;
    let mappings = crate::search_mapping::mappings(db, project);
    let mut entities: Vec<&crate::data::EntityModel> = model.entities.iter().collect();
    entities.sort_by(|a, b| a.name.cmp(&b.name));
    for entity in entities {
        let Some(search) = &entity.search else {
            continue;
        };
        let Some(store) = &search.store else {
            continue;
        };
        let span = crate::data::entity_read(db, project, Name::new(db, entity.name.clone()))
            .as_ref()
            .and_then(|read| read.spans.search_store.clone())
            .unwrap_or_else(|| Span::new(&entity.path, 0, 0));
        let invalid = |title: String, label: &str, next: String| {
            Diagnostic::new(&rule::SEARCH_SETTINGS_INVALID, title)
                .at(span.clone(), label.to_string())
                .reason(REASON)
                .next(next)
        };
        let Some(connection) = connections.iter().find(|known| &known.name == store) else {
            let names: Vec<&str> = connections
                .iter()
                .map(|known| known.name.as_str())
                .collect();
            let next = match nearest(store, names.iter().copied()) {
                Some(near) => format!("Use `store: {near}`"),
                None => format!(
                    "Add a connection `{store}` to `app.jadpo`, to a package that provides `search`, or leave `store:` out to search on PostgreSQL"
                ),
            };
            out.problems.push(invalid(
                format!(
                    "`{}`'s search names `{store}`, which is no connection to a package",
                    entity.name
                ),
                "not a package's connection",
                next,
            ));
            continue;
        };
        if mappings.broken.contains(&connection.folder) {
            // Its mapping's own problems say what is wrong.
            continue;
        }
        if !mappings.of.contains_key(&connection.folder) {
            out.problems.push(invalid(
                format!(
                    "`{}` doesn't provide `search`, so `{}`'s words can't be kept in it",
                    connection.package, entity.name
                ),
                "its package doesn't provide `search`",
                "Name a connection whose package has `provides/search.jadpo`, or leave `store:` out to search on PostgreSQL".to_string(),
            ));
            continue;
        }
        if let Some(first) = out.of.iter().find(|engine| &engine.connection == store) {
            out.problems.push(invalid(
                format!(
                    "`{}`'s search names `{store}`, which keeps `{}`'s records already",
                    entity.name, first.entity
                ),
                "one index, two entities",
                format!(
                    "Add a connection of its own for `{}`'s records, its own index, and name it here",
                    entity.name
                ),
            ));
            continue;
        }
        let uuid = entity
            .fields
            .iter()
            .find(|field| field.name == "id")
            .is_some_and(|field| matches!(&field.ty, Ty::Prim(crate::types::Prim::Uuid)));
        if !uuid {
            out.problems.push(invalid(
                format!(
                    "`{}`'s `id` isn't a `Uuid`, so an engine can't keep its records",
                    entity.name
                ),
                "its `id` isn't a `Uuid`",
                format!(
                    "Make `{}`'s `id` a `Uuid`, or leave `store:` out to search on PostgreSQL",
                    entity.name
                ),
            ));
            continue;
        }
        let tenancy = crate::policy::entity_policy(db, project, Name::new(db, entity.name.clone()))
            .as_ref()
            .and_then(|policy| policy.tenancy.clone())
            .map(|tenancy| tenancy.via)
            .filter(|via| via != "id");
        out.of.push(EngineModel {
            entity: entity.name.clone(),
            connection: store.clone(),
            folder: connection.folder.clone(),
            fields: search.fields.clone(),
            tenancy,
        });
    }
    // Only equality filters on what a document holds reach an engine, and
    // its records come best first.
    let queries = crate::data::queries::query_models(db, project);
    for query in &queries.queries {
        let Some(engine) = out.of_entity(&query.entity).cloned() else {
            continue;
        };
        if crate::data::queries::searches(&query.filter).is_empty() {
            continue;
        }
        let span = query_span(db, project, &query.name, &query.path);
        let mut refused = Vec::new();
        for line in &query.filter {
            refused.extend(unfiltered(line, &engine));
        }
        if let Some(why) = refused.first() {
            out.problems.push(
                Diagnostic::new(
                    &rule::QUERY_CONDITION_UNSUPPORTED,
                    format!(
                        "`{}` searches `{}` in an engine, which can't {why}",
                        query.name, query.entity
                    ),
                )
                .at(span, "searched in an engine")
                .reason(format!(
                    "`{}`'s words are kept in `{}`, an engine, which finds records by words and takes only equality filters on what it holds: {}. The records it finds are then read through the query, with its policy. PostgreSQL's search can filter any way.",
                    query.entity,
                    engine.connection,
                    held_list(&engine)
                ))
                .next(format!(
                    "Keep only `matches` and `==` on those fields in `where:`, or leave `store:` out of `{}`'s search to search on PostgreSQL",
                    query.entity
                )),
            );
            continue;
        }
        if query.order.iter().any(|field| !field.added) {
            out.problems.push(
                Diagnostic::new(
                    &rule::QUERY_CONDITION_UNSUPPORTED,
                    format!(
                        "`{}` searches `{}` in an engine and orders its records",
                        query.name, query.entity
                    ),
                )
                .at(span, "searched in an engine")
                .reason(format!(
                    "`{}`'s words are kept in `{}`, an engine, whose search gives its records best first; it can't order them by a field.",
                    query.entity, engine.connection
                ))
                .next(format!(
                    "Leave `order:` out, or leave `store:` out of `{}`'s search to search on PostgreSQL",
                    query.entity
                )),
            );
        }
    }
    out
}

/// Why `line` of a query searching in `engine` can't reach the engine,
/// each thing it tests that isn't an equality on what a document holds.
fn unfiltered(line: &Condition, engine: &EngineModel) -> Vec<String> {
    match line {
        Condition::Matches(_) => Vec::new(),
        Condition::And(parts) => parts
            .iter()
            .flat_map(|part| unfiltered(part, engine))
            .collect(),
        Condition::Present { condition, .. } => unfiltered(condition, engine),
        Condition::Compare {
            field,
            op: Compare::Equal,
            value,
        } if engine.holds(field) => match value {
            Value::Param { .. } | Value::Literal(jadpo_std::Literal::Text(_)) => Vec::new(),
            _ => vec![format!(
                "test `{field}` against anything but a parameter or text"
            )],
        },
        Condition::Compare { field, .. } if engine.holds(field) => {
            vec![format!("compare `{field}` other than by `==`")]
        }
        Condition::Compare { field, .. }
        | Condition::IsNone { field, .. }
        | Condition::In { field, .. } => vec![format!("filter by `{field}`")],
        Condition::Or(_) => vec!["filter by `or`".to_string()],
        Condition::Not(_) => vec!["filter by `not`".to_string()],
        Condition::Call { call, .. } => vec![format!("filter by an operation on `{}`", call.field)],
        Condition::Related(_) => vec!["filter by a related record".to_string()],
    }
}

/// What an engine's documents hold besides their words, as a sentence
/// lists them.
fn held_list(engine: &EngineModel) -> String {
    let mut held: Vec<String> = engine
        .fields
        .iter()
        .map(|field| format!("`{field}`"))
        .collect();
    if let Some(tenancy) = &engine.tenancy {
        held.push(format!("`{tenancy}`"));
    }
    crate::and_list(&held)
}

/// Where the query called `name`, in `path`, is declared: its name.
fn query_span(db: &dyn Db, project: Project, name: &str, path: &str) -> Span {
    let fallback = Span::new(path, 0, 0);
    let lookup = crate::lookups::Lookup::new(db, project);
    let Some(symbol) = lookup
        .declared(name)
        .iter()
        .find(|symbol| symbol.kind == jadpo_db::ItemKind::Query)
    else {
        return fallback;
    };
    let Some(file) = crate::lookups::file_at(db, project, Name::new(db, symbol.path.clone()))
    else {
        return fallback;
    };
    let Some(source) = crate::tree::source(db, file) else {
        return fallback;
    };
    match crate::tree::decl_at(&source, symbol.index) {
        Some(jadpo_syntax::ast::Decl::QueryDecl(decl)) => decl.name().map_or(fallback, |name| {
            crate::tree::node_span(&symbol.path, jadpo_syntax::ast::AstNode::syntax(&name))
        }),
        _ => fallback,
    }
}
