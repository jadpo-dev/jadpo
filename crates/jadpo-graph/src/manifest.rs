//! The manifest (area 18): the graph as canonical JSON, written by `jadpo
//! check` to `build/manifest.json`, and its schema, which `jadpo help
//! --json` prints.
//!
//! `format` changes only when a field is removed or changes meaning;
//! additions keep the number (area 18). The build stamp's part is written
//! since chunk 8.1o2: `source`, the commit and whether the tree was
//! modified, and `deployables`, each one's target and build id (areas 14
//! and 18). Fields a later area fills are not written until it does:
//! personal data (15) and thresholds (16). The control flow path numbers
//! decode against is in the manifest protocol's view of one build
//! ([`build_manifest`]; chunk E1).

use std::collections::BTreeMap;

use crate::json::Value;
use crate::{Detail, EdgeKind, Graph, Key, Kind, Node, NodeId, Rules, rule_pairs};

/// The manifest's format number: 2 since chunk 5.3d, when the key of a
/// function or type declared in a domain began to carry the domain, `type
/// billing.Address` (area 18, "Stable identity"). Manifests are never stored, so
/// nothing reads an older one.
pub const FORMAT: i64 = 2;

/// What a manifest says about the check that wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    /// The compiler's version.
    pub compiler: String,
    /// How many errors the check found: a graph from a project with
    /// errors leaves out what could not be resolved.
    pub errors: usize,
    /// The commit the source is at, and whether the tree holds changes it
    /// doesn't (area 18, "The manifest"; chunk 8.1o2); `None` writes no
    /// `source`.
    pub source: Option<Source>,
    /// Each deployable, in name order, with the target it is built for and
    /// its build id (area 18; chunk 8.1o2).
    pub deployables: Vec<DeployableStamp>,
}

/// Where the source a manifest was written from is (area 18).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// The commit `git` says the project is at; `None` when git doesn't
    /// track it.
    pub commit: Option<String>,
    /// Whether the tree holds changes the commit doesn't, `build/` and
    /// `.jadpo/` aside; always, without a commit.
    pub modified: bool,
}

/// One deployable as the manifest lists it (area 18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployableStamp {
    pub name: String,
    /// `native` or `wasm`: what `jadpo build` builds it for.
    pub target: String,
    /// Its build id, `b_` and twelve hex digits; `None` for a project
    /// with errors, which builds nothing (chunk 8.1o3).
    pub build: Option<String>,
    /// The stores of files on the server's own disk it reaches
    /// (`Driver.disk`), in name order, which keep it on one server, since
    /// a second wouldn't see their files (area 16, "The disk driver";
    /// chunk B2), and the Matter connection, whose fabric one server holds
    /// (area 11, "Where it runs"; chunk MT1); written as `one_server` when
    /// there are any.
    pub one_server: Vec<String>,
}

/// The manifest of `graph`.
pub fn manifest(graph: &Graph, stamp: &Stamp) -> Value {
    let mut out = Value::object();
    out.set("format", FORMAT);
    out.set("compiler", stamp.compiler.as_str());
    out.set("errors", stamp.errors);
    if let Some(source) = &stamp.source {
        let mut written = Value::object();
        written.set_some("commit", source.commit.as_deref());
        written.set("modified", source.modified);
        out.set("source", written);
    }
    if !stamp.deployables.is_empty() {
        let mut deployables = Value::object();
        for deployable in &stamp.deployables {
            let mut entry = Value::object();
            entry.set("target", deployable.target.as_str());
            entry.set_some("build", deployable.build.as_deref());
            if !deployable.one_server.is_empty() {
                entry.set(
                    "one_server",
                    Value::Array(
                        deployable
                            .one_server
                            .iter()
                            .map(|store| Value::from(store.as_str()))
                            .collect(),
                    ),
                );
            }
            deployables.set(&deployable.name, entry);
        }
        out.set("deployables", deployables);
    }
    out.set(
        "nodes",
        Value::Array(graph.ids().map(|id| node_json(graph, id)).collect()),
    );
    out
}

/// The manifest protocol's number (area 16, "The manifest protocol";
/// chunk O3), which changes as [`FORMAT`] does: only when a field is
/// removed or changes meaning.
pub const PROTOCOL: i64 = 1;

/// The control flow a build's request paths decode against (area 16,
/// "Path IDs" and "The manifest protocol"; chunk E1): its route table in
/// order, and each callable's flow by key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlFlow {
    pub routes: Vec<FlowRoute>,
    pub flows: BTreeMap<String, crate::flow::Flow>,
}

/// One route of a build's route table, as a path names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowRoute {
    /// Its key, `route POST /todos`.
    pub id: String,
    pub file: String,
    pub line: u32,
    /// The callable its action is, by key, when it runs one.
    pub runs: Option<String>,
}

/// A route table as the manifest protocol writes it.
pub fn routes_value(routes: &[FlowRoute]) -> Value {
    Value::Array(
        routes
            .iter()
            .map(|route| {
                let mut entry = Value::object();
                entry.set("id", route.id.as_str());
                entry.set("file", route.file.as_str());
                entry.set("line", route.line);
                entry.set_some("runs", route.runs.as_deref());
                entry
            })
            .collect(),
    )
}

/// A route table read back from [`routes_value`]'s JSON: `None` when it
/// isn't one.
pub fn routes_read(value: &Value) -> Option<Vec<FlowRoute>> {
    value
        .as_array()?
        .iter()
        .map(|route| {
            Some(FlowRoute {
                id: route.get("id")?.as_str()?.to_string(),
                file: route.get("file")?.as_str()?.to_string(),
                line: match route.get("line")? {
                    Value::Int(line) => u32::try_from(*line).ok()?,
                    _ => return None,
                },
                runs: route
                    .get("runs")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
        })
        .collect()
}

impl ControlFlow {
    /// As the manifest protocol writes the routes.
    fn routes_json(&self) -> Value {
        routes_value(&self.routes)
    }

    /// As a manifest holds it, routes and each callable's flow on a node
    /// of its own, so [`ControlFlow::read`] reads it back: what `jadpo
    /// approval` keeps of its before side (chunk E1c).
    pub fn to_value(&self) -> Value {
        let mut out = Value::object();
        out.set("routes", self.routes_json());
        out.set(
            "nodes",
            Value::Array(
                self.flows
                    .iter()
                    .map(|(id, flow)| {
                        let mut node = Value::object();
                        node.set("id", id.as_str());
                        node.set("flow", flow.json());
                        node
                    })
                    .collect(),
            ),
        );
        out
    }

    /// Reads the control flow back from a manifest the protocol wrote:
    /// `None` when its routes or a node's flow aren't the protocol's.
    pub fn read(manifest: &Value) -> Option<ControlFlow> {
        let routes = match manifest
            .get("routes")
            .filter(|routes| routes.as_array().is_some())
        {
            Some(routes) => routes_read(routes)?,
            None => Vec::new(),
        };
        let mut flows = BTreeMap::new();
        for node in manifest
            .get("nodes")
            .and_then(Value::as_array)
            .unwrap_or(&[])
        {
            let Some(flow) = node.get("flow") else {
                continue;
            };
            let id = node.get("id")?.as_str()?.to_string();
            flows.insert(id, crate::flow::Flow::read(flow)?);
        }
        Some(ControlFlow { routes, flows })
    }
}

impl crate::flow::Flows for ControlFlow {
    fn flow(&self, callable: &str) -> Option<&crate::flow::Flow> {
        self.flows.get(callable)
    }
}

/// One deployable's build, as the manifest protocol sends it.
#[derive(Clone, Copy, Debug)]
pub struct Build<'a> {
    pub deployable: &'a str,
    /// `native` or `wasm`.
    pub target: &'a str,
    pub build: &'a str,
    pub compiler: &'a str,
}

/// One role held across the whole application and what its holders may
/// see, as the manifest protocol sends it (area 16, "Who may read the
/// telemetry"; chunk O4): `desk.StaffRole.admin`, and the keys of the
/// actions, queries and routes it sees, sorted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub role: String,
    pub sees: Vec<String>,
}

/// The manifest a monitoring product decodes one build's telemetry
/// against (area 16, "The manifest protocol"): the build's stamp and each
/// node the deployable reaches that has a place in the source, in key
/// order, with its key (what `jadpo.identity` carries), kind, name, domain,
/// file and lines (what `jadpo.source` points into), and the control flow
/// `jadpo.path` decodes against: the route table in order, as `routes`,
/// and each callable's `flow` (chunk E1). Nothing else: no description,
/// digest or edge, so a product holds no more of the app than decoding
/// needs, and every part of it is decided by the build id. With `roles`,
/// the app's roles held across the whole application and what each sees
/// (chunk O4). Both are additions, so `protocol` stays 1.
pub fn build_manifest(
    graph: &Graph,
    build: &Build<'_>,
    reached: &std::collections::BTreeSet<Key>,
    roles: &[Role],
    flow: &ControlFlow,
) -> Value {
    let mut nodes: Vec<&Node> = reached
        .iter()
        .filter_map(|key| graph.get(key))
        .filter(|node| node.place.is_some())
        .collect();
    nodes.sort_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
    let mut out = Value::object();
    out.set("protocol", PROTOCOL);
    out.set("build", build.build);
    out.set("deployable", build.deployable);
    out.set("target", build.target);
    out.set("compiler", build.compiler);
    out.set_some("routes", flow.routes_json());
    out.set(
        "nodes",
        Value::Array(
            nodes
                .into_iter()
                .map(|node| {
                    let mut entry = Value::object();
                    entry.set("id", node.key.as_str());
                    entry.set("kind", node.kind.word());
                    entry.set("name", node.name.as_str());
                    entry.set_some("domain", node.domain.as_deref());
                    if let Some(place) = &node.place {
                        entry.set("file", place.file.as_str());
                        entry.set(
                            "lines",
                            vec![Value::from(place.lines.0), Value::from(place.lines.1)],
                        );
                    }
                    if let Some(callable) = flow.flows.get(node.key.as_str()) {
                        entry.set("flow", callable.json());
                    }
                    entry
                })
                .collect(),
        ),
    );
    if !roles.is_empty() {
        out.set(
            "roles",
            Value::Array(
                roles
                    .iter()
                    .map(|role| {
                        let mut entry = Value::object();
                        entry.set("role", role.role.as_str());
                        entry.set(
                            "sees",
                            Value::Array(
                                role.sees
                                    .iter()
                                    .map(|key| Value::from(key.as_str()))
                                    .collect(),
                            ),
                        );
                        entry
                    })
                    .collect(),
            ),
        );
    }
    out
}

/// One node as the manifest writes it.
pub fn node_json(graph: &Graph, id: NodeId) -> Value {
    let node = graph.node(id);
    let mut out = Value::object();
    out.set("id", node.key.as_str());
    out.set("kind", node.kind.word());
    out.set("name", node.name.as_str());
    if let Some(place) = &node.place {
        out.set("file", place.file.as_str());
        out.set(
            "lines",
            vec![Value::from(place.lines.0), Value::from(place.lines.1)],
        );
    }
    if let Some(digest) = &node.digest {
        out.set("digest", digest.short());
    }
    out.set_some("domain", node.domain.as_deref());
    out.set_some("parent", node.parent.as_ref().map(|key| key.as_str()));
    out.set_some("public", node.public);
    out.set_some("doc", node.doc.as_deref());
    detail_json(node, &|key| name_now(graph, key), &mut out);
    for (kind, targets) in graph.edges_from(id) {
        out.set(
            kind.word(),
            targets
                .into_iter()
                .map(|to| Value::from(graph.node(to).key.as_str()))
                .collect::<Vec<_>>(),
        );
    }
    out
}

/// The name a key's node has now, which differs from the key's born name
/// after a rename; the key's own name when it has no node.
pub fn name_now(graph: &Graph, key: &Key) -> String {
    graph
        .get(key)
        .map_or_else(|| key.written().to_string(), |node| node.name.clone())
}

fn rules_json(rules: &Rules) -> Value {
    Value::Object(
        rule_pairs(rules)
            .into_iter()
            .map(|(name, value)| (name.to_string(), Value::from(value.as_str())))
            .collect(),
    )
}

fn detail_json(node: &Node, name: &dyn Fn(&Key) -> String, out: &mut Value) {
    match &node.detail {
        Detail::None => {}
        Detail::Type {
            base,
            rules,
            failure,
        } => {
            out.set("base", base.render(name));
            out.set_some("rules", rules_json(rules));
            if let Some(failure) = failure {
                let mut entry = Value::object();
                entry.set("code", failure.code.as_str());
                entry.set_some("kind", failure.kind.as_deref());
                entry.set_some("status", failure.status);
                entry.set_some("message", failure.message.as_deref());
                out.set("failure", entry);
            }
        }
        Detail::Field {
            order,
            ty,
            optional,
            default,
            header,
            column,
            wire_name,
            coding,
            section,
            copied_from,
            replaces,
            rules,
        } => {
            out.set("order", i64::from(*order));
            out.set("type", ty.render(name));
            out.set_some("optional", *optional);
            out.set_some("default", default.as_ref().map(|d| d.render(name)));
            out.set_some("header", header.as_deref());
            out.set_some("column", column.as_deref());
            out.set_some("wireName", wire_name.as_deref());
            out.set_some(
                "wire",
                coding.as_ref().map(|coding| match coding {
                    crate::FieldCoding::Encoding { name, unit: None } => format!("Wire.{name}"),
                    crate::FieldCoding::Encoding {
                        name,
                        unit: Some(unit),
                    } => format!("Wire.{name} in {unit}"),
                    crate::FieldCoding::Functions { decode, encode, .. } => {
                        format!("decode {}, encode {}", name(decode), name(encode))
                    }
                    crate::FieldCoding::Parts { parts, .. } => format!(
                        "parts {}",
                        parts
                            .iter()
                            .map(|(part, spelling)| format!("{part} \"{spelling}\""))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                }),
            );
            out.set_some("section", section.map(|s| s.word()));
            out.set_some("copiedFrom", copied_from.as_ref().map(|key| key.as_str()));
            out.set_some("replaces", replaces.as_ref().map(|key| key.as_str()));
            out.set_some("rules", rules_json(rules));
        }
        Detail::Variant {
            order,
            payload,
            wire_name,
        } => {
            out.set("order", i64::from(*order));
            out.set_some("payload", *payload);
            out.set_some("wireName", wire_name.as_deref());
        }
        Detail::Rule { order, condition } => {
            out.set("order", i64::from(*order));
            out.set("condition", condition.as_str());
        }
        Detail::Callable {
            signature,
            isolation,
        } => {
            out.set_some("isolation", isolation.map(|level| level.word()));
            let mut entry = Value::object();
            entry.set(
                "params",
                signature
                    .params
                    .iter()
                    .map(|(param_name, ty)| {
                        let mut param = Value::object();
                        param.set("name", param_name.as_str());
                        param.set("type", ty.render(name));
                        param
                    })
                    .collect::<Vec<_>>(),
            );
            entry.set("result", signature.result.render(name));
            entry.set(
                "fails",
                signature
                    .fails
                    .iter()
                    .map(|failure| Value::from(failure.render(name)))
                    .collect::<Vec<_>>(),
            );
            out.set("signature", entry);
        }
        Detail::Constant { ty, value } => {
            out.set("type", ty.render(name));
            out.set("value", value.as_str());
        }
        Detail::Entity { store, table } | Detail::SystemTable { store, table } => {
            out.set("store", store.as_str());
            out.set("table", table.as_str());
        }
        Detail::Columns { fields, constraint } => {
            out.set("fields", fields.iter().map(Value::from).collect::<Vec<_>>());
            out.set("constraint", constraint.as_str());
        }
        Detail::Reference {
            target,
            on_delete,
            constraint,
        } => {
            out.set("target", target.as_str());
            // One to a person in another store has neither (area 15; chunk
            // P4c): only what erasure does.
            if !on_delete.is_empty() {
                out.set("onDelete", on_delete.as_str());
                out.set("constraint", constraint.as_str());
            }
        }
        Detail::Placement { store } => out.set("store", store.as_str()),
        Detail::Lifecycle { visible, purge } => {
            out.set_some("visible", visible.as_deref());
            out.set_some("purge", purge.as_deref());
        }
        Detail::Person { through, retained } => {
            out.set(
                "through",
                through.iter().map(Value::from).collect::<Vec<_>>(),
            );
            if !retained.is_empty() {
                out.set(
                    "retained",
                    retained.iter().map(Value::from).collect::<Vec<_>>(),
                );
            }
        }
        Detail::Retention { retention, clears } => {
            out.set("retention", retention.as_str());
            out.set_some("clears", *clears);
        }
        Detail::Audit { kept } => {
            out.set("kept", kept.as_str());
        }
        Detail::Cache { store, keep } => {
            out.set("store", store.as_str());
            out.set("keep", keep.as_str());
        }
        Detail::Route {
            api,
            status,
            input,
            output,
            deadline_ms,
        } => {
            out.set("api", api.as_str());
            out.set("status", *status);
            out.set_some("input", input.as_ref().map(|ty| ty.render(name)));
            out.set_some("output", output.as_ref().map(|ty| ty.render(name)));
            out.set("deadline", i64::from(*deadline_ms));
        }
        Detail::Api { prefix } => out.set("prefix", prefix.as_str()),
        Detail::Transition {
            when,
            guarded,
            sets,
        } => {
            out.set_some("when", when.as_deref());
            out.set_some("guarded", *guarded);
            out.set("sets", sets.iter().map(Value::from).collect::<Vec<_>>());
        }
        Detail::Grant { effect, who } => {
            out.set("effect", effect.as_str());
            out.set("who", who.iter().map(Value::from).collect::<Vec<_>>());
        }
        Detail::FieldRestriction {
            server_only,
            grants,
        } => {
            out.set_some("serverOnly", *server_only);
            if !*server_only {
                out.set(
                    "who",
                    Value::Object(
                        grants
                            .iter()
                            .map(|(effect, who)| {
                                (
                                    effect.clone(),
                                    Value::Array(who.iter().map(Value::from).collect()),
                                )
                            })
                            .collect(),
                    ),
                );
            }
        }
        Detail::Tenancy { tenant, via } => {
            out.set("tenant", tenant.as_str());
            out.set("via", via.as_str());
        }
        Detail::ActionException { who } => {
            out.set("who", who.iter().map(Value::from).collect::<Vec<_>>());
        }
        Detail::Prompt { version } => out.set("version", version.as_str()),
        Detail::Channel {
            key,
            message,
            wire_name,
            who,
        } => {
            out.set_some("key", key.as_ref().map(Key::as_str));
            out.set_some("message", message.as_ref().map(Key::as_str));
            out.set("wire_name", wire_name.as_str());
            if let Some(who) = who {
                out.set("who", who.iter().map(Value::from).collect::<Vec<_>>());
            }
        }
        Detail::Connection {
            capability,
            package,
            domains,
            credential,
        } => {
            out.set("capability", capability.as_str());
            out.set_some("package", package.as_deref());
            out.set_some(
                "domains",
                domains.iter().map(Value::from).collect::<Vec<_>>(),
            );
            out.set_some("credential", credential.as_deref());
        }
        Detail::Package {
            version,
            package_kind,
            installed,
        } => {
            out.set("version", version.as_str());
            out.set("packageKind", package_kind.as_str());
            out.set_some("installed", *installed);
        }
        Detail::Operation {
            method,
            path,
            input,
            output,
            changes,
            idempotent,
        } => {
            out.set("method", method.as_str());
            out.set("path", path.as_str());
            out.set_some("input", input.as_ref().map(|ty| ty.render(name)));
            out.set("output", output.render(name));
            out.set_some("changes", *changes);
            out.set_some("idempotent", *idempotent);
        }
        Detail::CapabilityMapping { capability } => out.set("capability", capability.as_str()),
        Detail::Host {
            address,
            setting,
            service,
            environment,
            reached_for,
        } => {
            out.set_some("address", address.as_deref());
            out.set_some("setting", setting.as_deref());
            out.set_some("service", service.as_deref());
            if let Some((setting, is)) = environment {
                let mut when = Value::object();
                when.set("setting", setting.as_str());
                when.set("is", is.as_str());
                out.set("environment", when);
            }
            out.set("reachedFor", reached_for.as_str());
        }
        Detail::LockEntry {
            version,
            source,
            location,
            tag,
            commit,
            digest,
            own_source,
        } => {
            out.set_some("version", version.as_deref());
            out.set("source", source.as_str());
            out.set_some("location", location.as_deref());
            out.set_some("tag", tag.as_deref());
            out.set_some("commit", commit.as_deref());
            out.set_some("packageDigest", digest.as_deref());
            out.set_some("ownSource", own_source.as_deref());
        }
        Detail::GeneratedRoute {
            api,
            generated,
            authentication,
        } => {
            out.set_some("api", api.as_deref());
            out.set("generated", generated.as_str());
            out.set("authentication", authentication.as_str());
        }
        Detail::Principal {
            entity,
            subject,
            active,
        } => {
            out.set("entity", entity.as_str());
            out.set("subject", subject.as_str());
            out.set_some("active", active.as_deref());
        }
        Detail::AuthenticationMethod { built, cookie } => {
            out.set("built", *built);
            out.set_some("cookie", cookie.as_deref());
        }
        Detail::SignInProvider {
            path,
            generates_routes,
        } => {
            out.set("path", path.as_str());
            out.set("generatesRoutes", *generates_routes);
        }
        Detail::ConfigField {
            ty,
            secret,
            variable,
            default,
        } => {
            out.set("type", ty.render(name));
            out.set_some("secret", *secret);
            out.set("variable", variable.as_str());
            out.set_some("default", default.as_deref());
        }
        Detail::Flag {
            ty,
            default,
            owner,
            expires,
        } => {
            out.set("type", ty.render(name));
            out.set("default", default.as_str());
            out.set("owner", owner.as_str());
            out.set("expires", expires.as_str());
        }
        Detail::Threshold {
            watches,
            per_request,
            across_requests,
            within,
        } => {
            out.set("watches", watches.as_str());
            for (field, limits) in [
                ("perRequest", per_request),
                ("acrossRequests", across_requests),
            ] {
                if limits.is_empty() {
                    continue;
                }
                let mut object = Value::object();
                for (limit, value) in limits {
                    object.set(limit, value.as_str());
                }
                out.set(field, object);
            }
            out.set_some("within", within.as_deref());
        }
        Detail::LocaleSet {
            default,
            supported,
            in_progress,
        } => {
            out.set("default", default.as_str());
            out.set(
                "supported",
                supported.iter().map(Value::from).collect::<Vec<_>>(),
            );
            out.set_some(
                "inProgress",
                in_progress.iter().map(Value::from).collect::<Vec<_>>(),
            );
        }
        Detail::RateLimit {
            requests,
            window_ms,
        } => {
            out.set("requests", *requests);
            out.set("window", *window_ms);
        }
        Detail::Schedule { every_ms } => {
            out.set("every", i64::try_from(*every_ms).unwrap_or(i64::MAX));
        }
        Detail::Subscriber {
            attempts,
            within_ms,
            tenant_field,
        } => {
            let mut retry = Value::object();
            retry.set("attempts", *attempts);
            retry.set("within", i64::try_from(*within_ms).unwrap_or(i64::MAX));
            out.set("retry", retry);
            out.set_some("tenantField", tenant_field.as_deref());
        }
    }
}

/// The fields a manifest node can have, with what each holds.
const NODE_FIELDS: &[(&str, &str)] = &[
    (
        "id",
        "The node's identity: its kind's word and its born name",
    ),
    ("kind", "What the node is"),
    (
        "name",
        "Its name now, as written; differs from the id only after a rename",
    ),
    ("file", "The project-relative file it is written in"),
    ("lines", "The first and last line it covers"),
    (
        "digest",
        "BLAKE3 of its tokens without whitespace, comments or positions",
    ),
    ("domain", "The domain that owns it"),
    ("parent", "The id of what it belongs to"),
    (
        "public",
        "Visible to other domains; a provider package's resource a connection calls",
    ),
    ("doc", "Its /// description"),
    ("base", "A type's base, or the type it refines"),
    ("rules", "Rules on a type or field, by name"),
    ("failure", "A failure's code, kind, status and message"),
    (
        "order",
        "A field's or variant's place among those beside it, from 0, as declared; copied fields sit at the line that copied them",
    ),
    ("type", "A field's or a setting's declared type"),
    ("optional", "An input field the sender may leave out"),
    (
        "default",
        "An input field's default, as written; a setting's, in a variable's spelling; a locale set's default locale",
    ),
    ("header", "The request header an input field is read from"),
    (
        "column",
        "The file column an input field is read from, or an output field written to, when not its name",
    ),
    (
        "wireName",
        "A provider package's field's or variant's spelling on the wire, when not its name",
    ),
    (
        "wire",
        "How a provider package's field is sent: its built-in encoding, or the package's functions that decode and encode it",
    ),
    ("section", "A failure field's block: client or internal"),
    ("copiedFrom", "The field an include or pick line copied"),
    ("replaces", "The copied field a written field replaces"),
    ("payload", "A variant that carries data"),
    (
        "signature",
        "A callable's parameters, result and fails list",
    ),
    (
        "isolation",
        "The level an action's or fixture's transaction runs at: read_committed when it loads no record, itself or through any action it calls, otherwise repeatable_read",
    ),
    (
        "store",
        "The connection an entity, its placement or a system table is in",
    ),
    (
        "table",
        "The table an entity's records or a system table's rows live in",
    ),
    ("fields", "A unique rule's or index's fields, in order"),
    (
        "constraint",
        "The name the database knows a unique rule, index or reference by",
    ),
    ("target", "The id of the entity a reference points at"),
    (
        "onDelete",
        "What deleting a referenced record does: restricted, cascade or cleared",
    ),
    (
        "visible",
        "A lifecycle's condition for the records reads see, as written",
    ),
    (
        "purge",
        "When a lifecycle deletes hidden records for good: after how long, since which field",
    ),
    (
        "through",
        "A person entity's references that its records belong to the person through, each `Entity.field`",
    ),
    (
        "retained",
        "The fields erasing a person keeps of their record, which is deleted when there are none",
    ),
    (
        "retention",
        "How long a retention keeps a field's value or an entity's records: after which `Duration` setting, since which field",
    ),
    (
        "clears",
        "Whether a retention clears a field's value, rather than deleting the record with what cascades from it",
    ),
    ("when", "When a lifecycle transition is allowed, as written"),
    (
        "guarded",
        "A transition whose `when:` can refuse a visible record, a conflict its callers map",
    ),
    ("sets", "The fields a lifecycle transition sets"),
    ("api", "The API a route or a generated route belongs to"),
    ("status", "A route's success status"),
    ("input", "A route's or an operation's input type"),
    ("output", "A route's or an operation's output type"),
    ("deadline", "A route's deadline, in milliseconds"),
    ("prefix", "The path an API's routes start with"),
    (
        "effect",
        "What a grant lets someone do to its entity's records: create, read, update or delete",
    ),
    (
        "who",
        "Who a grant or a listed action names, each as written: a user field, a role or Access",
    ),
    (
        "serverOnly",
        "A field no client may read or write (FieldAccess.server_only)",
    ),
    (
        "grants",
        "A field restriction's own lists, by the effect each narrows; an effect left out follows the record",
    ),
    (
        "tenant",
        "The id of the entity a tenancy's records belong to",
    ),
    (
        "via",
        "The reference a tenancy reaches its tenant through; id on the tenant itself",
    ),
    (
        "version",
        "A prompt's name and the first 8 hex characters of a SHA-256 over its two files, as every call's trace carries it; a package's version folder; a lock entry's version",
    ),
    (
        "capability",
        "What a connection's driver serves (package for a provider package), or the capability a mapping fills",
    ),
    (
        "package",
        "The provider package a connection names, with its version",
    ),
    ("domains", "The domains whose actions may call a connection"),
    (
        "credential",
        "The credential scheme a connection's package sends",
    ),
    ("packageKind", "A package's kind: library or provider"),
    (
        "installed",
        "A package installed in packages/, rather than the app's own",
    ),
    ("method", "The HTTP method an operation is sent with"),
    (
        "path",
        "An operation's path as written, placeholders in braces; where a sign-in way's routes go",
    ),
    ("changes", "An operation that changes something"),
    ("idempotent", "An operation that may be sent again"),
    ("address", "A host's address, as written"),
    ("setting", "The setting a host's address is read from"),
    ("service", "The image of the service Jadpo runs as a host"),
    (
        "environment",
        "The setting and value that choose a host: its setting and what it `is`",
    ),
    (
        "reachedFor",
        "What a host is reached for: a package, or a capability",
    ),
    (
        "source",
        "Where a locked package came from: registry, git, path or link",
    ),
    (
        "location",
        "A locked package's git repository, folder or registry name",
    ),
    ("tag", "A git package's tag"),
    ("commit", "A git package's tag's commit"),
    ("packageDigest", "A locked package's digest"),
    (
        "generated",
        "What generates a route the runtime answers: health, openapi, exchange, passkey, magic_link, privacy or webhook",
    ),
    (
        "authentication",
        "Who may call a generated route: none, caller, service, user or signature",
    ),
    ("entity", "The id of the entity a principal's records are"),
    ("subject", "The field that identifies a principal"),
    (
        "active",
        "When a principal's record counts as active, as written",
    ),
    ("built", "A sign-in method this compiler builds"),
    ("cookie", "A browser session's cookie"),
    (
        "generatesRoutes",
        "A sign-in way whose routes the runtime generates",
    ),
    ("secret", "A secret setting"),
    (
        "variable",
        "The environment variable a setting is read from",
    ),
    ("supported", "The locales a locale set supports, in order"),
    (
        "inProgress",
        "The supported locales whose translations are not finished",
    ),
    (
        "requests",
        "How many requests a rate limit lets through in its window",
    ),
    ("window", "A rate limit's window, in milliseconds"),
    ("every", "How often a schedule runs, in milliseconds"),
    (
        "retry",
        "How many times a subscriber's delivery is tried (`attempts`) and how long after its event it is given up (`within`, in milliseconds)",
    ),
    (
        "tenantField",
        "The event's field holding the tenant's id a subscriber is limited to",
    ),
];

/// The manifest's schema, for `jadpo help --json`.
pub fn schema() -> Value {
    let mut out = Value::object();
    out.set("file", "build/manifest.json");
    out.set("format", FORMAT);
    out.set(
        "top",
        Value::Object(BTreeMap::from([
            ("format".to_string(), Value::from("The format number")),
            (
                "compiler".to_string(),
                Value::from("The version of jadpo that wrote it"),
            ),
            (
                "errors".to_string(),
                Value::from("How many errors the check found"),
            ),
            (
                "source".to_string(),
                Value::from(
                    "The commit git says the project is at (`commit`, left out when git doesn't track it) and whether the tree holds changes it doesn't (`modified`)",
                ),
            ),
            (
                "deployables".to_string(),
                Value::from(
                    "Each deployable by name: the target `jadpo build` builds it for (`native` or `wasm`) and its build id (`build`)",
                ),
            ),
            (
                "nodes".to_string(),
                Value::from("Every node, sorted by id; each lists its edges by kind"),
            ),
        ])),
    );
    out.set(
        "nodeFields",
        Value::Object(
            NODE_FIELDS
                .iter()
                .map(|(name, meaning)| (name.to_string(), Value::from(*meaning)))
                .collect(),
        ),
    );
    out.set(
        "nodeKinds",
        Kind::ALL
            .iter()
            .map(|kind| {
                let mut entry = Value::object();
                entry.set("kind", kind.word());
                entry.set("group", kind.group().word());
                entry.set("status", kind.status().word());
                entry.set("area", kind.area());
                entry
            })
            .collect::<Vec<_>>(),
    );
    out.set(
        "edgeKinds",
        EdgeKind::ALL
            .iter()
            .map(|kind| {
                let mut entry = Value::object();
                entry.set("kind", kind.word());
                entry.set("status", kind.status().word());
                entry.set("meaning", kind.meaning());
                entry
            })
            .collect::<Vec<_>>(),
    );
    out
}
