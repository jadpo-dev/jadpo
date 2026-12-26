//! Area 7's tools for agents ("Actions as tools for agents"; chunk V9):
//! each `tools` declaration read into a [`ToolSet`], the actions and
//! queries an API serves as MCP tools, with the problems found on the
//! way; the declarations checked together ([`table_problems`]); and each
//! API's `tools/list` answer, derived from the actions as OpenAPI is from
//! routes ([`listing`]).
//!
//! A tool is its action: its name is the action's, its description the
//! action's doc comment and the failures it declares, and each parameter
//! one argument, but for a `Principal` parameter, which is the person the
//! agent acts for. Nothing is written for each tool.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use jadpo_db::{Db, File, ItemKind, Project, item_tree, location};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_graph::json::Value;
use jadpo_std::http::{PrincipalKind, RouteLimit, RouteRateLimit};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr, MemberItem};

use crate::lookups::{FailureView, Lookup, Name, NameView, SigView, file_at};
use crate::routes::limit::Written;
use crate::tree::{self, node_span};
use crate::types::TypeView;
use crate::types::{Def, FieldsBase, Ty};

/// What a `tools` declaration holds.
pub const ITEMS: [&str; 2] = ["actions", "api"];

/// Why a tool's parameters and result are what they are
/// (`tools.signature_invalid`).
const SENDABLE: &str = "An agent sends each of a tool's arguments as JSON and is sent its result: a parameter is an `Input` type, a scalar, an enum, an `X.id`, or a list or an optional one of those, as a route's input and placeholders are; a `Principal` or `Principal.user` parameter is the person the agent acts for. The result is an `Output`, a `List` or `Page` of one, or nothing, so only fields declared for clients are ever sent.";

/// One parameter of a tool's action.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ToolParam {
    pub name: String,
    pub ty: Ty,
    /// A `Principal` parameter: the person the agent acts for, the kind
    /// it selects when it selects one.
    pub caller: Option<Option<PrincipalKind>>,
}

/// One tool: an action or a query, as its declaration gives it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tool {
    /// The action's own name, which is the tool's.
    pub name: String,
    /// How the declaration names it: `add_todo`, or `menu.add_item`.
    pub written: String,
    pub query: bool,
    pub params: Vec<ToolParam>,
    /// What it returns; `None` for nothing.
    pub result: Option<Ty>,
    /// The failures it declares, as written.
    pub fails: Vec<String>,
    /// The action's `///` description.
    pub doc: Option<String>,
}

/// One `tools` declaration, without positions: the tools that read
/// without a problem.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ToolSet {
    pub name: String,
    pub path: String,
    pub domain: Option<String>,
    pub api: String,
    /// Its `///` description, which describes the server to an agent.
    pub doc: Option<String>,
    pub tools: Vec<Tool>,
}

/// One declaration read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolsRead {
    pub path: String,
    pub model: Option<Arc<ToolSet>>,
    /// Where each tool is named, by its name.
    pub spans: Vec<(String, Span)>,
    /// Where the declaration's name is.
    pub at: Span,
    pub problems: Vec<Diagnostic>,
}

/// The names of the project's `tools` declarations, in name order.
#[salsa::tracked(returns(ref))]
pub fn tools_names(db: &dyn Db, project: Project) -> Vec<String> {
    jadpo_db::symbols(db, project)
        .declarations
        .iter()
        .filter(|(_, found)| found.iter().any(|s| s.kind == ItemKind::Tools))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Whether the app serves tools: it declares a `tools` declaration.
pub fn serves_tools(db: &dyn Db, project: Project) -> bool {
    !tools_names(db, project).is_empty()
}

/// The declaration called `name`, read from the first file that declares
/// one.
#[salsa::tracked(returns(ref))]
pub fn tools_read<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> Option<ToolsRead> {
    let lookup = Lookup::new(db, project);
    let symbol = lookup
        .declared(name.text(db))
        .iter()
        .find(|s| s.kind == ItemKind::Tools)?
        .clone();
    let file = file_at(db, project, Name::new(db, symbol.path.clone()))?;
    let source = tree::source(db, file)?;
    let Some(Decl::ToolsDecl(decl)) = tree::decl_at(&source, symbol.index) else {
        return None;
    };
    let ownership = location(db, project, file).ownership.clone();
    let lookup = Lookup::within(db, project, &ownership);
    let mut reader = Reader {
        db,
        project,
        lookup: &lookup,
        path: &symbol.path,
        out: Vec::new(),
        spans: Vec::new(),
    };
    let at = decl
        .name()
        .map_or_else(|| reader.span(&decl), |name| reader.span(&name));
    let model = reader
        .set(&decl, ownership.scope().map(str::to_string))
        .map(Arc::new);
    Some(ToolsRead {
        path: symbol.path.clone(),
        model,
        spans: reader.spans,
        at,
        problems: reader.out,
    })
}

/// Every declaration's model, in name order.
#[salsa::tracked(returns(ref))]
pub fn tool_sets(db: &dyn Db, project: Project) -> Arc<Vec<Arc<ToolSet>>> {
    Arc::new(
        tools_names(db, project)
            .iter()
            .filter_map(|name| {
                tools_read(db, project, Name::new(db, name.clone()))
                    .as_ref()?
                    .model
                    .clone()
            })
            .collect(),
    )
}

/// The declarations an API serves, in name order.
pub fn served_by(db: &dyn Db, project: Project, api: &str) -> Vec<Arc<ToolSet>> {
    tool_sets(db, project)
        .iter()
        .filter(|set| set.api == api)
        .cloned()
        .collect()
}

/// The APIs that serve tools, in name order.
pub fn serving_apis(db: &dyn Db, project: Project) -> Vec<String> {
    let apis: BTreeSet<String> = tool_sets(db, project)
        .iter()
        .map(|set| set.api.clone())
        .collect();
    apis.into_iter().collect()
}

/// Area 7's tools problems in one file: those of the declarations it
/// holds, and once policy and the routes read cleanly, what each tool
/// reaches that it may never do.
#[salsa::tracked(returns(ref))]
pub fn tools_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let path = file.path(db);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &item_tree(db, file).items {
        if item.kind != ItemKind::Tools || !seen.insert(item.name.as_str()) {
            continue;
        }
        let Some(read) = tools_read(db, project, Name::new(db, item.name.clone())) else {
            continue;
        };
        if read.path != *path {
            continue;
        }
        out.extend(read.problems.iter().cloned());
        let Some(model) = &read.model else { continue };
        if !read.problems.is_empty()
            || !crate::policy::policy_clean(db, project)
            || !crate::routes::routes_clean(db, project)
        {
            continue;
        }
        // Policy applies to a tool's call as to a route's (area 9).
        let access = crate::policy::Policies::new(db, project);
        let lookup = Lookup::new(db, project);
        for tool in &model.tools {
            let Some(span) = read
                .spans
                .iter()
                .find(|(name, _)| *name == tool.name)
                .map(|(_, span)| span.clone())
            else {
                continue;
            };
            let run = crate::routes::Run {
                query: tool.query,
                name: tool.written.clone(),
                args: Vec::new(),
                generated: None,
            };
            crate::policy::reach::route_reach(
                db,
                project,
                (&access, &lookup),
                &model.api,
                (&format!("tool {}", tool.name), span),
                &run,
                false,
                &mut out,
            );
        }
    }
    out
}

/// The problems across declarations: a tool another declaration of its
/// API serves already, and an app serving tools that isn't an OAuth
/// provider.
#[salsa::tracked(returns(ref))]
pub fn table_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut served: BTreeMap<(String, String), (String, Span)> = BTreeMap::new();
    let mut first: Option<Span> = None;
    for name in tools_names(db, project) {
        let Some(read) = tools_read(db, project, Name::new(db, name.clone())) else {
            continue;
        };
        first.get_or_insert_with(|| read.at.clone());
        let Some(model) = &read.model else { continue };
        for tool in &model.tools {
            let Some((_, span)) = read.spans.iter().find(|(n, _)| *n == tool.name) else {
                continue;
            };
            let key = (model.api.clone(), tool.name.clone());
            match served.get(&key) {
                Some((other, other_span)) => out.push(
                    Diagnostic::new(
                        &rule::TOOLS_ACTION_INVALID,
                        format!(
                            "`{}` is a tool of API `{}` already, in `{other}`",
                            tool.name, model.api
                        ),
                    )
                    .at(span.clone(), "served twice")
                    .also(other_span.clone(), "served here first")
                    .reason("An agent calls a tool by its name, which is its action's, so an API serves each action once.")
                    .next(format!("Remove `{}` from one of the two", tool.name)),
                ),
                None => {
                    served.insert(key, (model.name.clone(), span.clone()));
                }
            }
        }
    }
    out.extend(guarded_problems(db, project));
    if let Some(at) = first
        && crate::identity::identity(db, project).oauth().is_none()
    {
        out.push(
            Diagnostic::new(
                &rule::TOOLS_PROVIDER_REQUIRED,
                "The app serves tools but doesn't act as an OAuth provider",
            )
            .at(at, "tools need an OAuth provider")
            .reason("An agent signs in to an app's MCP endpoint as an OAuth client the person allows, as MCP's authorization says, so the app acts as an OAuth provider, with its consent page and scopes.")
            .next("Add `oauth_provider:` to `authentication.jadpo`, with its `issuer:`, `consent:` page and `scopes:`"),
        );
    }
    out
}

/// A route that runs a tool's action and guards it with what an agent's
/// call can't give: a passkey's confirmation or a bot check.
struct Guard<'g> {
    group: &'g crate::routes::GroupModel,
    route: &'g crate::routes::RouteModel,
}

/// The routes that run `tool`'s action and confirm it with a passkey or
/// hold it to a bot check, in the routes' order.
fn guards<'g>(
    lookup: &Lookup<'_>,
    groups: &'g crate::routes::Groups,
    tool: &Tool,
) -> Vec<Guard<'g>> {
    let key = crate::graph::declaration_key(lookup, &tool.written);
    groups
        .routes()
        .filter(|(_, route)| route.confirm || route.bot_check)
        .filter(|(_, route)| {
            route.run.as_ref().is_some_and(|run| {
                run.generated.is_none()
                    && run.query == tool.query
                    && (run.name == tool.written
                        || key.is_some() && crate::graph::declaration_key(lookup, &run.name) == key)
            })
        })
        .map(|(group, route)| Guard { group, route })
        .collect()
}

/// Whether a route that runs `tool`'s action confirms it with a passkey,
/// and whether one holds it to a bot check (area 7, "Actions as tools for
/// agents"): what its tool's call is held to as well, so a call that
/// reaches it without either is refused.
pub fn guarded(db: &dyn Db, project: Project, tool: &Tool) -> (bool, bool) {
    let lookup = Lookup::new(db, project);
    let groups = crate::routes::groups(db, project);
    guards(&lookup, groups, tool)
        .iter()
        .fold((false, false), |(confirm, bot_check), guard| {
            (
                confirm || guard.route.confirm,
                bot_check || guard.route.bot_check,
            )
        })
}

/// `tools.action_confirmed`: a tool whose action a route confirms with a
/// passkey or holds to a bot check. An agent's call carries neither, so
/// serving it would let an access token alone do what the route keeps
/// for the person's own passkey (area 8, "Confirm one request with a
/// passkey").
fn guarded_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let lookup = Lookup::new(db, project);
    let groups = crate::routes::groups(db, project);
    let mut out = Vec::new();
    for name in tools_names(db, project) {
        let Some(read) = tools_read(db, project, Name::new(db, name.clone())) else {
            continue;
        };
        let Some(model) = &read.model else { continue };
        for tool in &model.tools {
            let Some((_, span)) = read.spans.iter().find(|(n, _)| *n == tool.name) else {
                continue;
            };
            let Some(guard) = guards(&lookup, groups, tool).into_iter().next() else {
                continue;
            };
            let label = guard.route.label();
            let (what, reason) = if guard.route.confirm {
                (
                    "confirms it with a passkey",
                    format!(
                        "`{label}` has the signed-in person confirm each request with one of their own passkeys, so a stolen session or token isn't enough to run `{}`. An agent's call carries only its access token, so as a tool it would run without that confirmation.",
                        tool.name
                    ),
                )
            } else {
                (
                    "holds it to a bot check",
                    format!(
                        "`{label}` runs `{}` only for a request carrying a challenge widget's token, and an agent's call carries only its access token, so as a tool it would run without that check.",
                        tool.name
                    ),
                )
            };
            let mut problem = Diagnostic::new(
                &rule::TOOLS_ACTION_CONFIRMED,
                format!("`{}` is a tool, and `{label}` {what}", tool.name),
            )
            .at(span.clone(), "served to agents without it");
            let group_name = Name::new(db, guard.group.name.clone());
            if let Some(run) = crate::routes::group_read(db, project, group_name)
                .as_ref()
                .and_then(|group| group.run_spans.iter().find(|(l, _)| *l == label))
            {
                problem = problem.also(
                    run.1.clone(),
                    if guard.route.confirm {
                        "runs it with `confirm: Confirmation.passkey`"
                    } else {
                        "runs it with `bot_check: true`"
                    },
                );
            }
            out.push(problem.reason(reason).next(format!(
                "Remove `{}` from `{}`, or drop the route's {}",
                tool.name,
                model.name,
                if guard.route.confirm {
                    "`confirm:`"
                } else {
                    "`bot_check:`"
                }
            )));
        }
    }
    out
}

/// What a tool counts its calls against (area 7, "Actions as tools for
/// agents"): the strictest limit a route running its action writes, the
/// fewest requests a minute; else its API's; else, with `None`, the
/// default limit. Counted for each pair of client and person, apart from
/// the person's own requests.
pub fn tool_limit(db: &dyn Db, project: Project, set: &ToolSet, tool: &Tool) -> Option<RouteLimit> {
    let groups = crate::routes::groups(db, project);
    let per_minute = |limit: &crate::routes::limit::Limit| {
        u128::from(limit.limit.requests) * 60_000 / u128::from(limit.limit.window_ms.max(1))
    };
    let strictest = groups
        .routes()
        .filter(|(_, route)| {
            route
                .run
                .as_ref()
                .is_some_and(|run| run.generated.is_none() && run.name == tool.written)
        })
        .filter_map(|(_, route)| route.rate_limit.and_then(Written::limit))
        .min_by_key(per_minute);
    let api = crate::routes::api_table(db, project)
        .get(&set.api)
        .and_then(|api| api.rate_limit)
        .and_then(Written::limit);
    let limit = strictest.or(api)?;
    Some(RouteLimit::Own(RouteRateLimit {
        limit: limit.limit,
        by: jadpo_std::RateLimitKey::Caller,
        counted: format!("tool {} {}", set.api, tool.name),
    }))
}

/// What each tool's argument is read as: its parameters but the caller,
/// each with its type and whether it may be left out.
pub fn arguments(tool: &Tool) -> Vec<(&str, &Ty, bool)> {
    tool.params
        .iter()
        .filter(|param| param.caller.is_none())
        .map(|param| {
            (
                param.name.as_str(),
                &param.ty,
                matches!(param.ty, Ty::Nullable(_)),
            )
        })
        .collect()
}

/// The `tools` array `tools/list` answers with for API `api`, as JSON:
/// each tool's name, description, input schema and, for a query, that it
/// only reads.
pub fn listing(db: &dyn Db, project: Project, api: &str) -> String {
    let lookup = Lookup::new(db, project);
    let graph = crate::graph::graph(db, project);
    let locales = crate::locales::locales(db, project).plan.clone();
    let mut tools = Vec::new();
    for set in served_by(db, project, api) {
        for tool in &set.tools {
            let mut entry = Value::object();
            entry.set("name", tool.name.as_str());
            entry.set("description", description(&lookup, tool));
            let params: Vec<(String, jadpo_graph::TypeRef, bool)> = arguments(tool)
                .into_iter()
                .map(|(name, ty, optional)| {
                    (
                        name.to_string(),
                        crate::graph::type_ref(&lookup, ty),
                        !optional,
                    )
                })
                .collect();
            entry.set(
                "inputSchema",
                crate::ai::object_schema(graph, locales.as_ref(), &params),
            );
            if tool.query {
                let mut annotations = Value::object();
                annotations.set("readOnlyHint", true);
                entry.set("annotations", annotations);
            }
            tools.push(entry);
        }
    }
    Value::Array(tools).to_text()
}

/// A tool's description: its action's doc comment, then the failures it
/// declares, each by its code and kind.
fn description(lookup: &Lookup<'_>, tool: &Tool) -> String {
    let mut out = tool
        .doc
        .clone()
        .unwrap_or_else(|| format!("Runs `{}`.", tool.name));
    let failures: Vec<String> = tool
        .fails
        .iter()
        .filter_map(|failure| {
            let info = lookup.failure_info(failure)?;
            Some(match &info.kind {
                Some(kind) => format!("`{}` ({kind})", info.code),
                None => format!("`{}`", info.code),
            })
        })
        .collect();
    if !failures.is_empty() {
        out.push_str(&format!(
            "\n\nIt can fail with {}.",
            crate::and_list(&failures)
        ));
    }
    out
}

struct Reader<'a> {
    db: &'a dyn Db,
    project: Project,
    lookup: &'a Lookup<'a>,
    path: &'a str,
    out: Vec<Diagnostic>,
    spans: Vec<(String, Span)>,
}

impl Reader<'_> {
    fn span(&self, node: &impl AstNode) -> Span {
        node_span(self.path, node.syntax())
    }

    fn set(&mut self, decl: &ast::ToolsDecl, domain: Option<String>) -> Option<ToolSet> {
        let name_node = decl.name()?;
        let name = tree::name_text(&name_node)?;
        let name_span = self.span(&name_node);
        let mut actions: Option<ast::Member> = None;
        let mut api: Option<ast::Member> = None;
        for item in decl
            .member_list()
            .iter()
            .flat_map(|list| list.member_items())
        {
            let (written, span) = match &item {
                MemberItem::Member(member) => {
                    let Some(key) = member.member_key() else {
                        continue;
                    };
                    let written = tree::written(key.syntax());
                    let slot = match written.as_str() {
                        "actions" => Some(&mut actions),
                        "api" => Some(&mut api),
                        _ => None,
                    };
                    match slot {
                        Some(Some(first)) => {
                            let first = first
                                .member_key()
                                .map_or_else(|| self.span(first), |k| self.span(&k));
                            self.out.push(
                                Diagnostic::new(
                                    &rule::TOOLS_ITEM_INVALID,
                                    format!("`{written}:` is given twice"),
                                )
                                .at(self.span(&key), "given again")
                                .also(first, "first given here")
                                .reason(format!(
                                    "A `tools` declaration has one `{written}:`, so there is never a question of which counts."
                                ))
                                .next(format!("Remove one `{written}:`")),
                            );
                            continue;
                        }
                        Some(slot) => {
                            *slot = Some(member.clone());
                            continue;
                        }
                        None => (written, self.span(&key)),
                    }
                }
                MemberItem::BareMember(bare) => (tree::written(bare.syntax()), self.span(bare)),
                MemberItem::Decl(decl) => (
                    tree::written(decl.syntax())
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_string(),
                    self.span(decl),
                ),
                MemberItem::RouteEntry(entry) => (
                    tree::written(entry.syntax())
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_string(),
                    self.span(entry),
                ),
                MemberItem::Elision(_) | MemberItem::RuleMember(_) => continue,
            };
            let mut problem = Diagnostic::new(
                &rule::TOOLS_ITEM_INVALID,
                format!("A `tools` declaration doesn't take `{written}`"),
            )
            .at(span, "not an item of `tools`")
            .reason("A `tools` declaration holds `actions:`, the actions and queries its API serves as tools, and `api:`, the API that serves them; each tool is described by its action, so nothing else is written.");
            problem = match nearest(&written, ITEMS.iter().copied()) {
                Some(near) => problem.next(format!("Write `{near}:` instead of `{written}`")),
                None => problem.next(format!("Remove `{written}`")),
            };
            self.out.push(problem);
        }

        let api = self.api(api.as_ref(), &name, &name_span)?;
        let Some(actions) = actions else {
            self.out.push(
                Diagnostic::new(
                    &rule::TOOLS_ITEM_INVALID,
                    format!("`{name}` doesn't list its actions"),
                )
                .at(name_span, "no `actions:`")
                .reason("A `tools` declaration lists the actions and queries its API serves as tools under `actions:`.")
                .next("Add `actions: [...]`, naming each action an agent may call"),
            );
            return None;
        };
        let listed = match actions.value() {
            Some(Expr::ListExpr(list)) if list.exprs().next().is_some() => {
                list.exprs().collect::<Vec<_>>()
            }
            value => {
                let span = value
                    .as_ref()
                    .map_or_else(|| self.span(&actions), |value| self.span(value));
                self.out.push(
                    Diagnostic::new(
                        &rule::TOOLS_ITEM_INVALID,
                        "`actions:` isn't a list of actions",
                    )
                    .at(span, "not a list of names")
                    .reason("`actions:` lists, by name, the actions and queries the API serves as tools, at least one: `actions: [<action>, <query>]`.")
                    .next("List each action by its name in `[...]`"),
                );
                return None;
            }
        };
        let mut tools = Vec::new();
        let mut ok = true;
        for expr in &listed {
            match self.tool(expr) {
                Some(tool) => {
                    let span = self.span(expr);
                    if let Some((_, first)) = self.spans.iter().find(|(n, _)| *n == tool.name) {
                        self.out.push(
                            Diagnostic::new(
                                &rule::TOOLS_ACTION_INVALID,
                                format!("`{}` is listed twice", tool.name),
                            )
                            .at(span, "listed again")
                            .also(first.clone(), "first listed here")
                            .reason("An agent calls a tool by its action's name, so each action is listed once.")
                            .next(format!("Remove one `{}`", tool.name)),
                        );
                        ok = false;
                        continue;
                    }
                    self.spans.push((tool.name.clone(), span));
                    tools.push(tool);
                }
                None => ok = false,
            }
        }
        if !ok {
            return None;
        }
        Some(ToolSet {
            name,
            path: self.path.to_string(),
            domain,
            api,
            doc: crate::graph::text::doc(decl.syntax()),
            tools,
        })
    }

    /// The API the declaration's tools are served by: `api:`'s, or the
    /// app's one API.
    fn api(&mut self, member: Option<&ast::Member>, name: &str, at: &Span) -> Option<String> {
        let apis = crate::routes::api_table(self.db, self.project);
        let declared: Vec<String> = apis.apis.iter().map(|a| a.name.clone()).collect();
        let listed = || {
            crate::and_list(
                &declared
                    .iter()
                    .map(|api| format!("`{api}`"))
                    .collect::<Vec<_>>(),
            )
        };
        let Some(member) = member else {
            return match declared.as_slice() {
                [only] => Some(only.clone()),
                _ => {
                    self.out.push(
                        Diagnostic::new(
                            &rule::TOOLS_API_INVALID,
                            format!("`{name}` doesn't say which API serves its tools"),
                        )
                        .at(at.clone(), "no `api:`")
                        .reason(format!(
                            "`app.jadpo` declares {}, and each serves its tools at its own `<prefix>/mcp`, so a `tools` declaration names its API when there is more than one.",
                            listed()
                        ))
                        .next("Add `api: <name>`, naming the API whose agents call these tools"),
                    );
                    None
                }
            };
        };
        let value = member.value();
        let written = match value.as_ref() {
            Some(Expr::NameRef(api)) => tree::name_ref_text(api),
            _ => None,
        };
        let span = value
            .as_ref()
            .map_or_else(|| self.span(member), |value| self.span(value));
        let Some(written) = written else {
            self.out.push(
                Diagnostic::new(&rule::TOOLS_API_INVALID, "`api:` names an API by its name")
                    .at(span, "not an API's name")
                    .reason("A `tools` declaration names the API that serves its tools as `app.jadpo` declares it under `apis:`, such as `api: agents`.")
                    .next("Write the API's name"),
            );
            return None;
        };
        if apis.get(&written).is_some() {
            return Some(written);
        }
        let near = nearest(&written, declared.iter().map(String::as_str));
        let mut problem = Diagnostic::new(
            &rule::TOOLS_API_INVALID,
            format!("`{name}` is served by API `{written}`, which isn't declared"),
        )
        .at(span.clone(), "not declared")
        .reason(format!("`app.jadpo` declares {}.", listed()));
        problem = match near {
            Some(near) => problem
                .next(format!("Use `{near}` instead of `{written}`"))
                .edit(span, near),
            None => problem.next(format!("Declare `{written}` under `apis:` in `app.jadpo`")),
        };
        self.out.push(problem);
        None
    }

    /// The tool `expr` names: an action or a query, as written.
    fn tool(&mut self, expr: &Expr) -> Option<Tool> {
        let span = self.span(expr);
        let written = match tree::dotted(expr) {
            Some((first, rest)) => std::iter::once(first)
                .chain(rest)
                .map(|name| tree::name_ref_text(&name))
                .collect::<Option<Vec<_>>>()
                .map(|names| names.join(".")),
            None => None,
        };
        let Some(written) = written else {
            self.out.push(
                Diagnostic::new(&rule::TOOLS_ITEM_INVALID, "`actions:` lists actions by name")
                    .at(span, "not a name")
                    .reason("`actions:` lists, by name, the actions and queries the API serves as tools: `actions: [<action>, <query>]`.")
                    .next("Write the action's name"),
            );
            return None;
        };
        let name = written.rsplit('.').next().unwrap_or(&written).to_string();
        let found = self.lookup.declared(&written).to_vec();
        let symbol = found
            .iter()
            .find(|s| matches!(s.kind, ItemKind::Action | ItemKind::Query))
            .cloned();
        let Some(symbol) = symbol else {
            let problem = match found.first() {
                Some(other) => Diagnostic::new(
                    &rule::TOOLS_ACTION_INVALID,
                    format!("`{written}` is {}", other.kind.with_a()),
                )
                .at(span, format!("{} here", other.kind.with_a()))
                .reason("A tool runs a named action, or a query, as a route does; a function is called from those.")
                .next(format!("Call `{written}` from an action, and list that")),
                None => {
                    let candidates: Vec<String> = self
                        .lookup
                        .all()
                        .declarations
                        .iter()
                        .filter(|(_, symbols)| {
                            symbols
                                .iter()
                                .any(|s| matches!(s.kind, ItemKind::Action | ItemKind::Query))
                        })
                        .map(|(name, _)| name.clone())
                        .collect();
                    let near = nearest(&written, candidates.iter().map(String::as_str));
                    let problem = Diagnostic::new(
                        &rule::TOOLS_ACTION_INVALID,
                        format!("`{written}` isn't an action or a query"),
                    )
                    .at(span.clone(), "not declared")
                    .reason("A `tools` declaration lists actions and queries the project declares.");
                    match near {
                        Some(near) => problem
                            .next(format!("Use `{near}` instead of `{written}`"))
                            .edit(span, near),
                        None => problem.next(format!("Declare `{written}`, or remove it")),
                    }
                }
            };
            self.out.push(problem);
            return None;
        };
        let sig = self.lookup.signature(&written)?.clone();
        let mut params = Vec::new();
        let mut ok = true;
        for (param, ty) in &sig.params {
            let caller = match ty {
                Ty::Opaque(opaque, args) if args.is_empty() => {
                    if opaque == crate::identity::PRINCIPAL {
                        Some(None)
                    } else if opaque == PrincipalKind::User.type_name() {
                        Some(Some(PrincipalKind::User))
                    } else if opaque == PrincipalKind::Service.type_name() {
                        self.out.push(
                            Diagnostic::new(
                                &rule::TOOLS_SIGNATURE_INVALID,
                                format!("`{name}` takes a service as `{param}`"),
                            )
                            .at(span.clone(), "takes a service")
                            .reason("An agent calls a tool for the person who signed it in, never as a service, so its action takes `Principal` or `Principal.user`.")
                            .next(format!("Take `{param}: Principal.user` in `{name}`, or don't list it")),
                        );
                        ok = false;
                        continue;
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if caller.is_none() && !self.sendable(ty) {
                self.out.push(
                    Diagnostic::new(
                        &rule::TOOLS_SIGNATURE_INVALID,
                        format!("An agent can't send `{name}`'s `{param}`, a `{ty}`"),
                    )
                    .at(span.clone(), format!("`{param}` can't be sent"))
                    .reason(SENDABLE)
                    .next(format!(
                        "Take `{param}` as an `Input` type with the fields an agent sends, or don't list `{name}`"
                    )),
                );
                ok = false;
                continue;
            }
            params.push(ToolParam {
                name: param.clone(),
                ty: ty.clone(),
                caller,
            });
        }
        let result = match &sig.result {
            Ty::Prim(crate::types::Prim::Unit) => None,
            other => Some(other.clone()),
        };
        if let Some(result) = &result
            && !self.returnable(result)
        {
            self.out.push(
                Diagnostic::new(
                    &rule::TOOLS_SIGNATURE_INVALID,
                    format!("An agent can't be sent what `{name}` returns, a `{result}`"),
                )
                .at(span.clone(), "returns what isn't an `Output`")
                .reason(SENDABLE)
                .next(format!(
                    "Return an `Output` with the fields an agent sees from `{name}`, or don't list it"
                )),
            );
            ok = false;
        }
        if !ok {
            return None;
        }
        Some(Tool {
            name,
            written,
            query: symbol.kind == ItemKind::Query,
            params,
            result,
            fails: sig.fails.clone(),
            doc: self.doc_of(&symbol),
        })
    }

    /// The `///` description of the declaration `symbol` is.
    fn doc_of(&self, symbol: &jadpo_db::Symbol) -> Option<String> {
        let file = file_at(
            self.db,
            self.project,
            Name::new(self.db, symbol.path.clone()),
        )?;
        let source = tree::source(self.db, file)?;
        let decl = tree::decl_at(&source, symbol.index)?;
        crate::graph::text::doc(decl.syntax())
    }

    /// Whether an agent can send a value of type `ty` as an argument.
    fn sendable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Nullable(inner) | Ty::List(inner) | Ty::Set(inner) => self.sendable(inner),
            Ty::Prim(prim) => !matches!(prim, crate::types::Prim::Unit),
            Ty::Field(..) => true,
            Ty::Named(name) => match self.lookup.def(name) {
                Some(Def::Fields { base, .. }) => *base == FieldsBase::Input,
                Some(Def::Scalar { .. } | Def::Enum { .. }) => true,
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether an agent can be sent a value of type `ty`.
    fn returnable(&self, ty: &Ty) -> bool {
        let element = match ty {
            Ty::List(inner) => inner.as_ref(),
            Ty::Opaque(name, args) if name == "Page" && args.len() == 1 => &args[0],
            other => other,
        };
        matches!(element, Ty::Named(name) if self.lookup.base(name) == Some(FieldsBase::Output))
    }
}
