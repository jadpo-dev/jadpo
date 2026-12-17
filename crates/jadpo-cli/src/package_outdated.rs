//! `jadpo package outdated` (area 18, "Which packages have a newer release";
//! area 14, "Commands for packages"; chunk K7): every package the app
//! installs, one line each, so a person or an agent can choose which to move
//! first. It reads what the registry says of each registry package and the
//! `v<version>` tags of each git package's repository, by name with `git
//! ls-remote`, and nothing else: it compiles nothing, runs no package code,
//! downloads no package and changes no file. A folder or a linked checkout
//! has nothing to ask, so it says `not checked`. A newer release is news, not
//! a fault, so it always passes, and a source it can't reach is said on that
//! package's line. Whether the app reaches an advisory is `jadpo package
//! audit`'s to say, since working it out checks the app.
//!
//! ```text
//!   package                installed  update                new major  source
//!   AmazonSqs.v2012_11_05  1.0.0      1.1.0                 2.0.0      git
//!   Postcodes.v1           1.0.0      not checked           –          folder
//!   Postcodes.v2           2.0.0      not checked           –          folder
//!   Resend.v1              1.0.0      1.1.0  1.2.0 waiting  2.0.0      registry
//!
//! Advisories
//!   ADV-3         Resend.v1, 1.0.0 to 1.0.0: Sends the reply-to header unescaped.
//!
//! ✓ 2 of 4 packages have a newer release  1 advisory · 2 not checked
//!
//! → jadpo package audit  says whether the app reaches each advisory
//! ```

use jadpo_db::{Locked, Source};
use jadpo_registry::names::{ScopedName, Version};
use jadpo_registry::protocol::{Advisory, Installed};
use jadpo_term::{Block, Cell, Fact, Json, Outcome, Row, Screen, Symbol, Table};

use crate::install;
use crate::package::{arguments, plural};
use crate::registry::{self, Asked, Client};
use crate::run::{Call, Reply};

/// What the line of one installed package says.
struct Line<'a> {
    locked: &'a Locked,
    /// `registry`, `git`, `folder` or `link`.
    kind: &'static str,
    /// The registry name, repository or folder it came from.
    from: String,
    installed: Option<String>,
    update: Option<String>,
    urgent: bool,
    /// The newest release of the same major still waiting, and the day
    /// `update` takes it from (the registry's only).
    waiting: Option<(String, String)>,
    later_major: Option<String>,
    /// The package that carries it on, once handed to another publisher,
    /// whose releases `update` takes.
    successor: Option<String>,
    advisories: Vec<Advisory>,
    /// Whether its source was asked; false for a folder, a link, or one
    /// out of reach.
    checked: bool,
    /// Why its source couldn't be read.
    unreachable: Option<String>,
}

impl Line<'_> {
    fn newer(&self) -> bool {
        self.update.is_some() || self.waiting.is_some() || self.later_major.is_some()
    }
}

pub(crate) fn outdated(call: &Call) -> Reply {
    if let Some(name) = call.arguments.get(1) {
        return Reply::failed(arguments(
            "`jadpo package outdated` takes no package".to_string(),
            "It lists every installed package; what moving one would do is its upgrade plan."
                .to_string(),
            format!("Run `jadpo package update {name} --plan`"),
        ));
    }
    let root = match install::root_of(call, "package outdated") {
        Ok(root) => root,
        Err(reply) => return reply,
    };
    let locked = match install::read_lock(&root) {
        Ok(lines) => lines,
        Err(reply) => return reply,
    };
    if locked.is_empty() {
        let screen = Screen::new().with(Block::summary(
            Outcome::Success,
            "no packages installed",
            Vec::<Fact>::new(),
        ));
        return Reply::screen(screen, data(&[]));
    }
    let client = Client::of(&call.environment);
    let now = registry::now_seconds();
    // Once the registry is out of reach, every registry line says so
    // without asking again.
    let mut registry_down: Option<String> = None;
    let mut lines: Vec<Line<'_>> = Vec::new();
    for line in &locked {
        let mut entry = Line {
            locked: line,
            kind: "folder",
            from: String::new(),
            installed: install::version_of(&line.source).map(str::to_string),
            update: None,
            urgent: false,
            waiting: None,
            later_major: None,
            successor: None,
            advisories: Vec::new(),
            checked: false,
            unreachable: None,
        };
        match &line.source {
            Source::Path { path, .. } => entry.from = path.clone(),
            // Another app's API moves with `update`, read afresh from the
            // app; `outdated` reads nothing but releases.
            Source::App { from, .. } => {
                entry.kind = "app";
                entry.from = from.clone();
            }
            Source::Link { path } => {
                entry.kind = "link";
                entry.from = path.clone();
            }
            Source::Registry { name, version, .. } => {
                entry.kind = "registry";
                entry.from = name.clone();
                match &registry_down {
                    Some(reason) => entry.unreachable = Some(reason.clone()),
                    None => match from_registry(&client, name, version, now) {
                        Ok(Some(outlook)) => {
                            entry.checked = true;
                            entry.successor = (outlook.name.to_string() != *name)
                                .then(|| outlook.name.to_string());
                            entry.update = outlook.update.map(|v| v.to_string());
                            entry.urgent = outlook.urgent;
                            entry.waiting = outlook
                                .waiting
                                .map(|(version, day)| (version.to_string(), day));
                            entry.later_major = outlook.later_major.map(|v| v.to_string());
                        }
                        Ok(None) => {}
                        Err((reason, down)) => {
                            if down {
                                registry_down = Some(reason.clone());
                            }
                            entry.unreachable = Some(reason);
                        }
                    },
                }
            }
            Source::Git {
                repository,
                version,
                ..
            } => {
                entry.kind = "git";
                entry.from = repository.clone();
                match tags(&install::repository_url(repository, &root)) {
                    Ok(tags) => {
                        entry.checked = true;
                        if let Ok(installed) = Version::parse(version) {
                            let newest = |keep: &dyn Fn(&Version) -> bool| {
                                tags.iter().filter(|v| keep(v)).max().map(|v| v.to_string())
                            };
                            entry.update = newest(&|v| {
                                !registry::later_major(v, &installed) && *v > installed
                            });
                            entry.later_major = newest(&|v| registry::later_major(v, &installed));
                        }
                    }
                    Err(reason) => entry.unreachable = Some(reason),
                }
            }
        }
        lines.push(entry);
    }
    attach_advisories(&client, &mut lines);
    report(&lines)
}

/// What the registry says of one package: `Ok(None)` for a lock line that
/// can't be read, and on failure why, with whether the registry itself is
/// out of reach.
fn from_registry(
    client: &Client,
    name: &str,
    version: &str,
    now: i64,
) -> Result<Option<registry::Outlook>, (String, bool)> {
    let (Ok(name), Ok(version)) = (ScopedName::parse(name), Version::parse(version)) else {
        return Ok(None);
    };
    registry::outlook(client, &name, &version, now)
        .map(Some)
        .map_err(|asked| match asked {
            Asked::Unreachable(diagnostic) => (
                diagnostic
                    .reason
                    .unwrap_or_else(|| "The registry couldn't be read.".to_string()),
                true,
            ),
            Asked::Failure(code, message) => (
                match message {
                    Some(message) => format!("The registry answered `{code}`: {message}"),
                    None => format!("The registry answered `{code}`."),
                },
                false,
            ),
        })
}

/// A repository's release versions, from its `v<version>` tags' names,
/// pre-releases left out; why not, when git can't read it.
fn tags(url: &str) -> Result<Vec<Version>, String> {
    let listed = install::run_git(None, &["ls-remote", "--tags", "--refs", url])
        .map_err(|said| format!("Git said: {said}."))?;
    Ok(listed
        .lines()
        .filter_map(|line| line.split('\t').nth(1))
        .filter_map(|reference| reference.strip_prefix("refs/tags/v"))
        .filter_map(|version| Version::parse(version).ok())
        .filter(|version| !registry::is_pre_release(version))
        .collect())
}

/// Each advisory against an installed registry package, or one carrying a
/// copy of what it is against, asked for in one request.
fn attach_advisories(client: &Client, lines: &mut [Line<'_>]) {
    let installed: Vec<Installed> = lines
        .iter()
        .filter(|line| line.kind == "registry" && line.checked)
        .filter_map(|line| {
            Some(Installed {
                package: ScopedName::parse(&line.from).ok()?,
                version: Version::parse(line.installed.as_deref()?).ok()?,
            })
        })
        .collect();
    if installed.is_empty() {
        return;
    }
    let Ok(advisories) = registry::advisories(client, installed) else {
        return;
    };
    for line in lines
        .iter_mut()
        .filter(|line| line.kind == "registry" && line.checked)
    {
        let Ok(name) = ScopedName::parse(&line.from) else {
            continue;
        };
        line.advisories = advisories
            .iter()
            .filter(|advisory| advisory.package == name || advisory.copies.contains(&name))
            .cloned()
            .collect();
    }
}

fn report(lines: &[Line<'_>]) -> Reply {
    let mut table = Table::new(["package", "installed", "update", "new major", "source"]).cut(2);
    let none = || Cell::state(Symbol::Skipped, "");
    for line in lines {
        let installed = line.installed.as_deref().map_or_else(none, Cell::text);
        let update = if line.unreachable.is_some() {
            Cell::muted("can't be reached")
        } else if !line.checked {
            Cell::muted("not checked")
        } else {
            let mut cell = line.update.as_deref().map_or_else(none, Cell::text);
            if line.urgent {
                cell = cell.then("urgent");
            } else if let Some((version, _)) = &line.waiting {
                cell = cell.then(format!("{version} waiting"));
            }
            cell
        };
        let source = if line.unreachable.is_some() {
            Cell::state(Symbol::Warning, line.kind)
        } else {
            match &line.successor {
                Some(next) => Cell::text(line.kind).then(format!("now {next}")),
                None => Cell::text(line.kind),
            }
        };
        table = table.row(vec![
            Cell::text(line.locked.package.clone()),
            installed,
            update,
            line.later_major.as_deref().map_or_else(none, Cell::text),
            source,
        ]);
    }
    let mut screen = Screen::new().with(Block::Table(table));

    let advisories: Vec<Row> = lines
        .iter()
        .flat_map(|line| {
            line.advisories.iter().map(move |advisory| {
                Row::new(
                    advisory.id.clone(),
                    format!(
                        "{}, {} to {}: {}",
                        line.locked.package, advisory.from, advisory.to, advisory.summary
                    ),
                )
            })
        })
        .collect();
    let advised = advisories.len();
    if advised > 0 {
        screen.push(Block::list("Advisories", advisories));
    }

    let newer = lines.iter().filter(|line| line.newer()).count();
    let unreachable = lines
        .iter()
        .filter(|line| line.unreachable.is_some())
        .count();
    let not_checked = lines
        .iter()
        .filter(|line| !line.checked && line.unreachable.is_none())
        .count();
    let checked = lines.iter().filter(|line| line.checked).count();
    let mut facts = Vec::new();
    if advised > 0 {
        facts.push(Fact::plain(plural(advised, "advisory", "advisories")));
    }
    if newer == 0 && checked > 0 {
        facts.push(Fact::plain(format!("{checked} checked")));
    }
    if not_checked > 0 {
        facts.push(Fact::plain(format!("{not_checked} not checked")));
    }
    if unreachable > 0 {
        facts.push(Fact::plain(format!("{unreachable} unreachable")));
    }
    let headline = if newer == 0 {
        "nothing newer".to_string()
    } else {
        format!(
            "{newer} of {} {} a newer release",
            plural(lines.len(), "package", "packages"),
            if newer == 1 { "has" } else { "have" }
        )
    };
    screen.push(Block::summary(Outcome::Success, headline, facts));
    if advised > 0 {
        screen.push(Block::hint(
            "jadpo package audit",
            "says whether the app reaches each advisory",
        ));
    } else if let Some(line) = lines.iter().find(|line| line.update.is_some()) {
        screen.push(Block::hint(
            format!(
                "jadpo package update {} --plan",
                install::folder_name(&line.locked.package)
            ),
            format!(
                "shows what taking {} would reach",
                line.update.as_deref().unwrap_or("")
            ),
        ));
    }
    Reply::screen(screen, data(lines))
}

fn data(lines: &[Line<'_>]) -> Json {
    let text = |value: &Option<String>| value.as_deref().map_or(Json::Null, Json::from);
    Json::object([
        (
            "packages",
            Json::array(lines.iter().map(|line| {
                Json::object([
                    ("package", Json::from(line.locked.package.as_str())),
                    ("source", Json::from(line.kind)),
                    ("from", Json::from(line.from.as_str())),
                    ("installed", text(&line.installed)),
                    ("update", text(&line.update)),
                    ("urgent", line.urgent.into()),
                    (
                        "waiting",
                        Json::array(line.waiting.iter().map(|(version, day)| {
                            Json::object([
                                ("version", Json::from(version.as_str())),
                                ("from", Json::from(day.as_str())),
                            ])
                        })),
                    ),
                    ("later_major", text(&line.later_major)),
                    ("successor", text(&line.successor)),
                    (
                        "advisories",
                        Json::array(line.advisories.iter().map(|advisory| {
                            Json::object([
                                ("id", Json::from(advisory.id.as_str())),
                                ("package", Json::from(advisory.package.to_string().as_str())),
                                ("from", Json::from(advisory.from.as_str())),
                                ("to", Json::from(advisory.to.as_str())),
                                ("summary", Json::from(advisory.summary.as_str())),
                                (
                                    "declarations",
                                    Json::array(
                                        advisory
                                            .declarations
                                            .iter()
                                            .map(|d| Json::from(d.as_str())),
                                    ),
                                ),
                            ])
                        })),
                    ),
                    ("checked", line.checked.into()),
                    ("unreachable", text(&line.unreachable)),
                ])
            })),
        ),
        (
            "newer",
            Json::from(lines.iter().filter(|line| line.newer()).count() as i64),
        ),
        (
            "not_checked",
            Json::from(
                lines
                    .iter()
                    .filter(|line| !line.checked && line.unreachable.is_none())
                    .count() as i64,
            ),
        ),
        (
            "unreachable",
            Json::from(
                lines
                    .iter()
                    .filter(|line| line.unreachable.is_some())
                    .count() as i64,
            ),
        ),
    ])
}
