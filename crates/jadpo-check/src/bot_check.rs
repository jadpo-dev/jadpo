//! Bot protection (area 16, "Bot protection"; chunk C5).
//!
//! `application { bot_check: { connection: } }` names the connection to a
//! package that fills the `bot_check` capability, and
//! `pass_when_unreachable: true` lets requests through while its provider
//! can't be reached, which a person's acceptance allows
//! (`PolicyChange.bot_check_loosened`, [`crate::acceptances`]). A route asks
//! for the check with `bot_check: true` ([`crate::routes`]); Jadpo's own
//! magic-link and data requests are checked whenever a connection is named.
//!
//! The package maps the capability's one operation onto one of its own in
//! `provides/bot_check.jadpo`, as data ([`mappings`]):
//!
//! ```text
//! provide bot_check {
//!     check: {
//!         call: siteverify.verify
//!         input: {
//!             response: check.token
//!             remoteip: check.client_address
//!         }
//!         passed: response.success
//!         score: response.score
//!         threshold: settings.score_threshold
//!     }
//! }
//! ```
//!
//! An input's value is the widget's token (`check.token`), the address the
//! request counts as (`check.client_address`, which a field the provider
//! may go without takes, since the host may know none), a setting the
//! package declares (`settings.<name>`), or a value written there.
//! `passed:` names the answer's `Bool` verdict; a provider that scores
//! each request also names its `score:` and the `threshold:` it must
//! reach, a setting of the package's or a number written there, so each
//! connection sets its own threshold.

use std::collections::BTreeMap;

use jadpo_db::{Db, Folder, Ownership, Place, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Decl};

use crate::connections::Given;
use crate::data::ConnectionKind;
use crate::tree::{self, dotted, name_text, node_span};
use crate::types::{Const, Prim, Ty, TypeView, type_table};

/// What `bot_check:` holds.
pub const KEYS: [&str; 2] = ["connection", "pass_when_unreachable"];

/// What the mapping's `check:` holds.
pub const CHECK_KEYS: [&str; 5] = ["call", "input", "passed", "score", "threshold"];

/// A value the mapping gives the operation's input.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Mapped {
    /// `settings.<name>`: the package's setting, which each connection
    /// gives.
    Setting(String),
    Text(String),
    Int(i64),
    Bool(bool),
    Decimal(jadpo_std::Num),
    /// `check.token`.
    Token,
    /// `check.client_address`.
    ClientAddress,
}

/// A package's `provide bot_check`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mapping {
    /// `siteverify.verify`.
    pub operation: String,
    /// Each member of its input, by its spelling on the wire.
    pub input: Vec<(String, Mapped)>,
    /// Where the verdict is in its answer, by field names.
    pub passed: Vec<String>,
    /// Where the score is, and the threshold it must reach.
    pub score: Option<(Vec<String>, Mapped)>,
}

/// Every provider package's `provide bot_check`, by its folder, and the
/// problems with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mappings {
    pub of: BTreeMap<String, Mapping>,
    /// The folders whose mapping doesn't read.
    pub broken: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

/// A mapped value for the connection `bot_check:` names: a setting the
/// connection gives read from the app's setting of this name, or a value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Input {
    Config(String),
    Text(String),
    Int(i64),
    Bool(bool),
    Decimal(jadpo_std::Num),
    Token,
    ClientAddress,
}

/// `bot_check:` as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Whether `application { }` has `bot_check:` at all.
    pub written: bool,
    /// The connection it names, once that reads as one that fills
    /// `bot_check`.
    pub connection: Option<String>,
    pub pass_when_unreachable: bool,
    pub problems: Vec<Diagnostic>,
}

/// The bot check as the plan makes it: the connection, its package's
/// operation, each input resolved for the connection, and where the
/// verdict and the score are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub connection: String,
    pub operation: String,
    pub input: Vec<(String, Input)>,
    pub passed: Vec<String>,
    pub score: Option<(Vec<String>, Input)>,
    pub pass_when_unreachable: bool,
}

fn invalid(title: impl Into<String>, span: Span, label: &str) -> Diagnostic {
    Diagnostic::new(&rule::BOT_CHECK_SETTINGS_INVALID, title).at(span, label.to_string())
}

/// The connection `bot_check: { connection: }` names, as written, read
/// from the syntax alone, so the connections' own check can read it.
pub fn written_connection(db: &dyn Db, project: Project) -> Option<String> {
    crate::emails::application(db, project)
        .into_iter()
        .filter(|(_, key, _)| name_text(key).as_deref() == Some("bot_check"))
        .flat_map(|(_, _, member)| tree::members(member.block()))
        .find(|(key, _)| name_text(key).as_deref() == Some("connection"))
        .and_then(|(_, member)| member.value())
        .map(|value| tree::written(value.syntax()))
}

/// Whether `application { }` has `bot_check:`, whatever it holds: a route
/// asking for a check needs nothing more said where it is written.
pub fn written(db: &dyn Db, project: Project) -> bool {
    crate::emails::application(db, project)
        .iter()
        .any(|(_, key, _)| name_text(key).as_deref() == Some("bot_check"))
}

/// `application { bot_check: }`, read and checked.
#[salsa::tracked(returns(ref))]
pub fn settings(db: &dyn Db, project: Project) -> Settings {
    let mut out = Settings::default();
    let connections = crate::data::connections(db, project);
    for (path, key, member) in crate::emails::application(db, project) {
        if name_text(&key).as_deref() != Some("bot_check") {
            continue;
        }
        out.written = true;
        let Some(block) = member.block() else {
            out.problems.push(
                invalid("`bot_check:` holds no block", node_span(&path, member.syntax()), "not a block")
                    .reason("`bot_check: { connection: <name> }` names the connection to the package that checks a challenge widget's token, such as Cloudflare Turnstile's.")
                    .next("Write `bot_check: { connection: turnstile }`, naming a connection in `connections:`"),
            );
            continue;
        };
        let mut connection_written = false;
        for (setting, entry) in tree::members(Some(block)) {
            let name = name_text(&setting).unwrap_or_default();
            let span = entry.value().map_or_else(
                || node_span(&path, entry.syntax()),
                |value| node_span(&path, value.syntax()),
            );
            match name.as_str() {
                "connection" => {
                    connection_written = true;
                    let Some(value) = entry.value() else { continue };
                    let written = tree::written(value.syntax());
                    let fills = connections.kind(&written) == Some(ConnectionKind::Package)
                        && crate::connections::package_connections(db, project)
                            .connections
                            .iter()
                            .find(|known| known.name == written)
                            .is_some_and(|known| {
                                let mappings = mappings(db, project);
                                mappings.of.contains_key(&known.folder)
                                    || mappings.broken.contains(&known.folder)
                            });
                    if fills {
                        out.connection = Some(written);
                        continue;
                    }
                    let what = match connections.kind(&written) {
                        Some(ConnectionKind::Package) => format!(
                            "`{written}` is a connection to a package with no `provides/bot_check.jadpo`"
                        ),
                        Some(_) => format!("`{written}` is a connection that checks no tokens"),
                        None => format!("`{written}` is no connection"),
                    };
                    out.problems.push(
                        invalid(format!("`connection: {written}` checks no tokens"), span, "not a bot-check connection")
                            .reason(format!(
                                "`bot_check: {{ connection: }}` names a connection to a package that fills `bot_check`, mapping the check onto its own operation in its `provides/bot_check.jadpo`; {what}."
                            ))
                            .next("Name a connection to a package that provides `bot_check`, such as Cloudflare Turnstile's, declared in `connections:`"),
                    );
                }
                "pass_when_unreachable" => {
                    match entry.value().as_ref().map(Const::from_expr) {
                        Some(Const::Bool(flag)) => out.pass_when_unreachable = flag,
                        _ => out.problems.push(
                            invalid("`pass_when_unreachable:` isn't `true` or `false`", span, "not a flag")
                                .reason("`pass_when_unreachable: true` lets requests through without a check while the provider can't be reached, which a person accepts; left out, such a request is refused, so the check fails closed.")
                                .next("Write `pass_when_unreachable: true`, or remove it"),
                        ),
                    }
                }
                _ => {
                    let mut problem = invalid(
                        format!("`{name}` isn't a setting of `bot_check:`"),
                        node_span(&path, setting.syntax()),
                        "not a setting",
                    )
                    .reason("`bot_check:` holds `connection:`, the connection to the package that checks the token, and `pass_when_unreachable:`; anything the provider takes besides, such as a score's threshold, is the connection's own setting.");
                    problem = match nearest(&name, KEYS.iter().copied()) {
                        Some(near) => problem
                            .next(format!("Use `{near}` instead of `{name}`"))
                            .edit(node_span(&path, setting.syntax()), near),
                        None => problem.next(format!("Remove `{name}:`")),
                    };
                    out.problems.push(problem);
                }
            }
        }
        if !connection_written {
            out.problems.push(
                invalid("`bot_check:` has no `connection:`", node_span(&path, key.syntax()), "incomplete")
                    .reason("`bot_check:` names the connection to the package that checks a challenge widget's token.")
                    .next("Add `connection: <name>` to `bot_check:`, naming a connection in `connections:`"),
            );
        }
    }
    out
}

/// The bot check the plan makes, once `bot_check:` names a connection
/// whose package's mapping reads and every setting it maps is given.
#[salsa::tracked(returns(ref))]
pub fn model(db: &dyn Db, project: Project) -> Option<Model> {
    let settings = settings(db, project);
    let name = settings.connection.as_ref()?;
    let connection = crate::connections::package_connections(db, project)
        .connections
        .iter()
        .find(|known| &known.name == name)?;
    let mapping = mappings(db, project).of.get(&connection.folder)?;
    let resolve = |value: &Mapped| -> Option<Input> {
        Some(match value {
            Mapped::Setting(setting) => match connection
                .settings
                .iter()
                .find(|(given, _)| given == setting)
                .map(|(_, given)| given)?
            {
                Given::Setting(name) => Input::Config(name.clone()),
                Given::Text(text) => Input::Text(text.clone()),
                Given::Int(n) => Input::Int(*n),
                Given::Bool(flag) => Input::Bool(*flag),
                Given::Decimal(n) => Input::Decimal(*n),
                Given::Other => return None,
            },
            Mapped::Text(text) => Input::Text(text.clone()),
            Mapped::Int(n) => Input::Int(*n),
            Mapped::Bool(flag) => Input::Bool(*flag),
            Mapped::Decimal(n) => Input::Decimal(*n),
            Mapped::Token => Input::Token,
            Mapped::ClientAddress => Input::ClientAddress,
        })
    };
    let input = mapping
        .input
        .iter()
        .map(|(member, value)| Some((member.clone(), resolve(value)?)))
        .collect::<Option<Vec<_>>>()?;
    let score = match &mapping.score {
        Some((at, threshold)) => Some((at.clone(), resolve(threshold)?)),
        None => None,
    };
    Some(Model {
        connection: name.clone(),
        operation: mapping.operation.clone(),
        input,
        passed: mapping.passed.clone(),
        score,
        pass_when_unreachable: settings.pass_when_unreachable,
    })
}

// --- the package's mapping ---------------------------------------------------

/// Every provider package's `provides/bot_check.jadpo`, read and checked
/// against its operations and settings.
#[salsa::tracked(returns(ref))]
pub fn mappings(db: &dyn Db, project: Project) -> Mappings {
    let mut out = Mappings::default();
    for &file in project.files(db) {
        let location = jadpo_db::location(db, project, file);
        let (Ownership::Package(home), Place::Folder(Folder::Provides)) =
            (&location.ownership, &location.place)
        else {
            continue;
        };
        if location.stem != "bot_check" || location.test {
            continue;
        }
        let Some(source) = tree::source(db, file) else {
            continue;
        };
        let path = file.path(db).clone();
        let Some(decl) = source.decls().find_map(|decl| match decl {
            Decl::ProvideDecl(decl) => Some(decl),
            _ => None,
        }) else {
            continue;
        };
        if decl.name().and_then(|name| name_text(&name)).as_deref() != Some("bot_check") {
            continue;
        }
        let before = out.problems.len();
        let mut reader = Reader {
            db,
            project,
            path: &path,
            folder: &home.folder,
            settings: crate::connections::reach(db, project, home)
                .map(|reach| reach.settings.clone())
                .unwrap_or_default(),
            out: &mut out.problems,
        };
        let mapping = reader.mapping(&decl);
        match mapping {
            Some(mapping) if out.problems.len() == before => {
                out.of.insert(home.folder.clone(), mapping);
            }
            _ => out.broken.push(home.folder.clone()),
        }
    }
    out
}

struct Reader<'a> {
    db: &'a dyn Db,
    project: Project,
    path: &'a str,
    folder: &'a str,
    /// The settings its package declares, with their types.
    settings: Vec<(String, Prim)>,
    out: &'a mut Vec<Diagnostic>,
}

const MAPPING_REASON: &str = "`provide bot_check` maps the capability's one operation, `check:`, onto the package's own, as data: `call:` names the operation, `input:` gives its fields from the widget's token (`check.token`), the client's address (`check.client_address`), a setting the package declares (`settings.<name>`) or a value written there, and `passed:` names the `Bool` in its answer that says the token passed (`response.<field>`). A provider that scores each request names its `score:` too, and the `threshold:` it must reach.";

impl Reader<'_> {
    fn invalid(&mut self, span: Span, message: String, label: &str, next: String) {
        self.out.push(
            Diagnostic::new(&rule::PACKAGE_PROVIDER_INVALID, message)
                .at(span, label.to_string())
                .reason(MAPPING_REASON)
                .next(next),
        );
    }

    fn span(&self, node: &impl AstNode) -> Span {
        node_span(self.path, node.syntax())
    }

    fn mapping(&mut self, decl: &ast::ProvideDecl) -> Option<Mapping> {
        let head = decl
            .name()
            .map_or_else(|| self.span(decl), |name| self.span(&name));
        let mut check = None;
        for (key, member) in tree::members(decl.member_list()) {
            let written = name_text(&key).unwrap_or_default();
            if written == "check" {
                check = Some(member);
                continue;
            }
            self.invalid(
                self.span(&key),
                format!("`provide bot_check` has no operation `{written}:`"),
                "not `bot_check`'s operation",
                format!("Remove `{written}:`; `bot_check` has one operation, `check:`"),
            );
        }
        let Some(check) = check else {
            self.invalid(
                head,
                "`provide bot_check` doesn't map `check:`".to_string(),
                "the operation not mapped",
                "Map `check:` onto the package's operation that checks a token".to_string(),
            );
            return None;
        };
        let Some(block) = check.block() else {
            self.invalid(
                self.span(&check),
                "`check:` isn't a block".to_string(),
                "not a block",
                "Write `check: { call: <resource>.<operation>  input: { }  passed: response.<field> }`"
                    .to_string(),
            );
            return None;
        };
        let mut members = BTreeMap::new();
        for (key, inner) in tree::members(Some(block)) {
            let written = name_text(&key).unwrap_or_default();
            if !CHECK_KEYS.contains(&written.as_str()) {
                let next = match nearest(&written, CHECK_KEYS.iter().copied()) {
                    Some(near) => format!("Use `{near}:` instead of `{written}:`"),
                    None => format!("Remove `{written}:`"),
                };
                self.invalid(
                    self.span(&key),
                    format!("`check:` has no key `{written}:`"),
                    "not a mapping key",
                    next,
                );
                return None;
            }
            members.insert(written, inner);
        }
        let Some(call) = members.get("call") else {
            self.invalid(
                self.span(&check),
                "`check:` doesn't give `call:`".to_string(),
                "no `call:`",
                "Add `call: <resource>.<operation>`, one of the package's operations".to_string(),
            );
            return None;
        };
        let written = call
            .value()
            .map(|value| tree::written(value.syntax()))
            .unwrap_or_default();
        let operations = crate::providers::operations(self.db, self.project);
        let found = written
            .split_once('.')
            .and_then(|(resource, name)| operations.find(self.folder, resource, name))
            .cloned();
        let Some(operation) = found else {
            let known: Vec<String> = operations
                .of(self.folder)
                .map(crate::providers::Operation::full_name)
                .collect();
            let next = match nearest(&written, known.iter().map(String::as_str)) {
                Some(near) => format!("Call `{near}`"),
                None => {
                    "Call one of the package's operations, `<resource>.<operation>`".to_string()
                }
            };
            self.invalid(
                call.value()
                    .map_or_else(|| self.span(call), |value| self.span(&value)),
                format!("`{written}` isn't one of the package's operations"),
                "no such operation",
                next,
            );
            return None;
        };
        if operation.decode.is_some() {
            self.invalid(
                self.span(call),
                format!("`{written}`'s answer is read by the package's own `decode:`"),
                "read by a function",
                "Map an operation whose output is read by its types".to_string(),
            );
            return None;
        }
        let table = type_table(self.db, self.project);
        let fields = match &operation.input {
            Some((Ty::Named(name), _)) => table.fields(name).map(<[_]>::to_vec).unwrap_or_default(),
            _ => Vec::new(),
        };
        let given: Vec<(ast::Name, ast::Member)> = members
            .get("input")
            .map(|member| tree::members(member.block()))
            .unwrap_or_default();
        let mut input = Vec::new();
        let mut token = false;
        for (key, value) in &given {
            let name = name_text(key).unwrap_or_default();
            let Some(field) = fields.iter().find(|field| field.name == name) else {
                self.invalid(
                    self.span(key),
                    format!("`{written}`'s input has no field `{name}`"),
                    "not an input field",
                    format!("Map only the fields of `{written}`'s input"),
                );
                return None;
            };
            let mapped = self.value(value)?;
            let text = table.base_prim(&field.declared) == Some(Prim::Text)
                || matches!(&field.declared, Ty::Nullable(inner) if table.base_prim(inner) == Some(Prim::Text));
            match mapped {
                Mapped::Token | Mapped::ClientAddress if !text => {
                    self.invalid(
                        value
                            .value()
                            .map_or_else(|| self.span(value), |v| self.span(&v)),
                        format!("`{written}`'s input field `{name}` isn't text"),
                        "not text",
                        format!("Give `{name}` a value of its type, or map the token and the address to text fields"),
                    );
                    return None;
                }
                Mapped::ClientAddress
                    if !field.optional && !matches!(field.declared, Ty::Nullable(_)) =>
                {
                    self.invalid(
                        value
                            .value()
                            .map_or_else(|| self.span(value), |v| self.span(&v)),
                        format!("`{written}`'s input field `{name}` can't be left out"),
                        "the address may be unknown",
                        format!("Map `check.client_address` to a field the provider can go without, or leave `{name}` unmapped"),
                    );
                    return None;
                }
                Mapped::Token => token = true,
                _ => {}
            }
            input.push((field.wire_name.clone().unwrap_or(name), mapped));
        }
        for field in &fields {
            let given = given
                .iter()
                .any(|(key, _)| name_text(key).as_deref() == Some(field.name.as_str()));
            if !given && !matches!(field.declared, Ty::Nullable(_)) && !field.optional {
                self.invalid(
                    self.span(&check),
                    format!("`{written}`'s input field `{}` isn't mapped", field.name),
                    "a required field left out",
                    format!("Add `{}:` to `input:`", field.name),
                );
                return None;
            }
        }
        if !token {
            self.invalid(
                members
                    .get("input")
                    .map_or_else(|| self.span(&check), |member| self.span(member)),
                format!("`{written}` isn't given the token"),
                "no `check.token`",
                "Map the field the provider reads the widget's token from to `check.token`"
                    .to_string(),
            );
            return None;
        }
        let Some(passed) = members.get("passed") else {
            self.invalid(
                self.span(&check),
                "`check:` doesn't say where the verdict is".to_string(),
                "no `passed:`",
                "Add `passed: response.<field>`, the `Bool` that says the token passed".to_string(),
            );
            return None;
        };
        let passed_path = self.at(passed, &operation.output, table, &[Prim::Bool], "a `Bool`")?;
        let score = match (members.get("score"), members.get("threshold")) {
            (None, None) => None,
            (Some(score), Some(threshold)) => {
                let at = self.at(
                    score,
                    &operation.output,
                    table,
                    &[Prim::Decimal, Prim::Int],
                    "a number",
                )?;
                Some((at, self.threshold(threshold)?))
            }
            (Some(score), None) => {
                self.invalid(
                    self.span(score),
                    "`score:` has no `threshold:`".to_string(),
                    "no threshold",
                    "Add `threshold: settings.<name>`, a setting each connection gives, or a number"
                        .to_string(),
                );
                return None;
            }
            (None, Some(threshold)) => {
                self.invalid(
                    self.span(threshold),
                    "`threshold:` has no `score:`".to_string(),
                    "no score",
                    "Add `score: response.<field>`, or remove `threshold:`".to_string(),
                );
                return None;
            }
        };
        Some(Mapping {
            operation: written,
            input,
            passed: passed_path,
            score,
        })
    }

    /// An input's value: `check.token`, `check.client_address`,
    /// `settings.<name>`, or text, a number or a flag.
    fn value(&mut self, member: &ast::Member) -> Option<Mapped> {
        let value = member.value()?;
        if let Some((first, rest)) = dotted(&value) {
            let first = tree::name_ref_text(&first).unwrap_or_default();
            let rest: Vec<String> = rest.iter().filter_map(tree::name_ref_text).collect();
            match (first.as_str(), rest.as_slice()) {
                ("settings", [name]) if self.settings.iter().any(|(known, _)| known == name) => {
                    return Some(Mapped::Setting(name.clone()));
                }
                ("check", [name]) if name == "token" => return Some(Mapped::Token),
                ("check", [name]) if name == "client_address" => {
                    return Some(Mapped::ClientAddress);
                }
                _ => {
                    self.invalid(
                        self.span(&value),
                        format!(
                            "`{}` isn't a value a mapping can give",
                            tree::written(value.syntax())
                        ),
                        "not mapped data",
                        "Give `check.token`, `check.client_address`, `settings.<name>`, a setting the package declares, or a value".to_string(),
                    );
                    return None;
                }
            }
        }
        match Const::from_expr(&value) {
            Const::Str(text) => Some(Mapped::Text(text)),
            Const::Bool(flag) => Some(Mapped::Bool(flag)),
            Const::Number {
                value: number,
                decimal: false,
            } if number.scale == 0 => i64::try_from(number.mantissa).ok().map(Mapped::Int),
            Const::Number { value: number, .. } => Some(Mapped::Decimal(number)),
            _ => {
                self.invalid(
                    self.span(&value),
                    format!(
                        "`{}` isn't a value a mapping can give",
                        tree::written(value.syntax())
                    ),
                    "not mapped data",
                    "Give `check.token`, `check.client_address`, `settings.<name>`, or text, a number or `true`".to_string(),
                );
                None
            }
        }
    }

    /// `threshold:`: a number setting of the package's, or a number.
    fn threshold(&mut self, member: &ast::Member) -> Option<Mapped> {
        let value = member.value()?;
        if let Some((first, rest)) = dotted(&value) {
            let first = tree::name_ref_text(&first).unwrap_or_default();
            let rest: Vec<String> = rest.iter().filter_map(tree::name_ref_text).collect();
            if let ("settings", [name]) = (first.as_str(), rest.as_slice())
                && let Some((_, prim)) = self.settings.iter().find(|(known, _)| known == name)
                && matches!(prim, Prim::Decimal | Prim::Int)
            {
                return Some(Mapped::Setting(name.clone()));
            }
        } else if let Const::Number { value: number, .. } = Const::from_expr(&value) {
            return Some(Mapped::Decimal(number));
        }
        self.invalid(
            self.span(&value),
            format!(
                "`{}` isn't a threshold",
                tree::written(value.syntax())
            ),
            "not a number",
            "Give `settings.<name>`, a `Decimal` setting the package declares so each connection sets its own, or a number".to_string(),
        );
        None
    }

    /// `response.<field>...` in the operation's answer, of one of `prims`.
    fn at(
        &mut self,
        member: &ast::Member,
        output: &Ty,
        table: &dyn TypeView,
        prims: &[Prim],
        what: &str,
    ) -> Option<Vec<String>> {
        let value = member.value()?;
        let parts = dotted(&value).map(|(first, rest)| {
            std::iter::once(first)
                .chain(rest)
                .filter_map(|part| tree::name_ref_text(&part))
                .collect::<Vec<_>>()
        });
        let Some(parts) = parts.filter(|parts| {
            parts.first().map(String::as_str) == Some("response") && parts.len() > 1
        }) else {
            self.invalid(
                self.span(&value),
                format!(
                    "`{}` isn't a place in the answer",
                    tree::written(value.syntax())
                ),
                "not a place",
                "Write `response.<field>`".to_string(),
            );
            return None;
        };
        let mut at = output.clone();
        for name in &parts[1..] {
            let host = match &at {
                Ty::Named(host) => Some(host.clone()),
                Ty::Nullable(inner) => match inner.as_ref() {
                    Ty::Named(host) => Some(host.clone()),
                    _ => None,
                },
                _ => None,
            };
            let field = host.as_ref().and_then(|host| {
                table
                    .fields(host)
                    .and_then(|fields| fields.iter().find(|field| field.name == *name).cloned())
            });
            let Some(field) = field else {
                self.invalid(
                    self.span(&value),
                    format!("`{}` has no field `{name}`", tree::written(value.syntax())),
                    "no such field",
                    "Name a field of the operation's answer".to_string(),
                );
                return None;
            };
            at = field.declared.clone();
        }
        let inner = match &at {
            Ty::Nullable(inner) => inner.as_ref().clone(),
            other => other.clone(),
        };
        if table
            .base_prim(&inner)
            .is_some_and(|prim| prims.contains(&prim))
        {
            return Some(parts[1..].to_vec());
        }
        self.invalid(
            self.span(&value),
            format!("`{}` isn't {what}", tree::written(value.syntax())),
            "the wrong type",
            format!("Name {what} in the operation's answer"),
        );
        None
    }
}
