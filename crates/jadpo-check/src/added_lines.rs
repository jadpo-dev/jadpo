//! Each line added to a ledger since the base commit, checked to be one
//! its command could write (area 18, "Checking a record"; chunk T6).
//!
//! A ledger's lines are each one self-contained entry, so a line written
//! by hand reads like any other: its shape alone can't tell it from one a
//! command wrote. The base commit can. Only lines the base's file doesn't
//! hold are judged, and only in a ledger that is otherwise as Jadpo writes
//! it, so a line the base already had is never blamed on this change.
//!
//! - **The identity registry.** A rename keeps the identity it renames: its
//!   line maps the born name, the key it had, to its name now. So a line
//!   added since the base names either something the base's build held by
//!   that key, or something born since. It is a hand edit when its born
//!   name is a name the base knew by another key (a second rename changes
//!   the first one's line), when it gives something the base held another
//!   born name, or when it names nothing the base had or the project has
//!   now. The base's build is what [`base_identities`] reads, built by the
//!   CLI as `jadpo approval` builds the before side.
//! - **The lock.** A release never changes once it is installed: a line for
//!   a registry or git release the base locked, the same version from the
//!   same source, with another digest is a hand edit, as an agent makes
//!   when it changes an installed package's file and copies the digest
//!   `package.digest_mismatch` gives into the lock. A package installed
//!   from a folder or linked is installed again from what the folder holds
//!   now, so its digest may move.
//!
//! The translation sources and the suggestion records hold hashes and a
//! person's reasons, which a build can't tell a command's from, so they are
//! judged by their shape alone.

use std::collections::BTreeSet;

use jadpo_db::record::Kind as RecordKind;
use jadpo_db::{BaseIdentity, Before, Db, Locked, Project, Source};
use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_graph::{Graph, Key, Kind, Node};

use crate::records::line_span;
use crate::rename::{identity_now, member};

/// Each line of `now` (from 0, CRLF read as LF) after the header that
/// `before` doesn't hold, the text of `before` being the ledger's file at
/// the base, when it had one.
pub fn added(before: Option<&str>, now: &str) -> Vec<(usize, String)> {
    let held: BTreeSet<String> = before
        .map(|text| {
            jadpo_db::record::normalise(text)
                .lines()
                .skip(2)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    jadpo_db::record::normalise(now)
        .lines()
        .enumerate()
        .skip(2)
        .filter(|(_, line)| !line.is_empty() && !held.contains(*line))
        .map(|(at, line)| (at, line.to_string()))
        .collect()
}

/// What the project's build knows of each thing the identity registry can
/// name: run on the base commit's build.
pub fn base_identities(db: &dyn Db, project: Project) -> Vec<BaseIdentity> {
    let graph = crate::graph::graph(db, project);
    let registry = crate::graph::registry(db, project);
    graph
        .nodes()
        .iter()
        .map(|node| BaseIdentity {
            key: node.key.as_str().to_string(),
            now: identity_now(graph, registry, node),
            names: names(node),
            parent: owner(graph, node).map(|owner| owner.key.as_str().to_string()),
            own: own(graph, node),
        })
        .collect()
}

/// The names a line can write `node` with: its name, and with its domain.
fn names(node: &Node) -> Vec<String> {
    let mut out = vec![node.name.clone()];
    if let Some(domain) = &node.domain {
        out.push(format!("{domain}.{}", node.name));
    }
    out
}

/// What a member or a library's function belongs to, which its line
/// follows.
fn owner<'a>(graph: &'a Graph, node: &Node) -> Option<&'a Node> {
    let owner = graph.get(node.parent.as_ref()?)?;
    (member(node.kind) || owner.kind == Kind::Library).then_some(owner)
}

/// A member's own name now, the part after what it belongs to.
fn own(graph: &Graph, node: &Node) -> String {
    match owner(graph, node) {
        Some(owner) => node
            .name
            .strip_prefix(&format!("{}.", owner.name))
            .unwrap_or_else(|| node.name.rsplit('.').next().unwrap_or(&node.name))
            .to_string(),
        None => node.name.clone(),
    }
}

/// `record.edited` for the first line added to the ledger at `path` since
/// the base that its command couldn't have written; `text` is the ledger,
/// already read as Jadpo writes it.
pub(crate) fn judge(
    db: &dyn Db,
    project: Project,
    path: &str,
    kind: &RecordKind,
    text: &str,
) -> Option<Diagnostic> {
    let Before::At(side) = project.before(db) else {
        return None;
    };
    let added = added(side.text(path), text);
    if added.is_empty() {
        return None;
    }
    let (line, why, next, decides) = match kind.word {
        "identities" => identities(db, project, side.identities.as_deref()?, &added)?,
        "lock" => lock(side.text(path), text, &added)?,
        _ => return None,
    };
    Some(
        Diagnostic::new(
            &rule::RECORD_EDITED,
            format!("`{path}` was edited by hand: {why}"),
        )
        .at(line_span(path, text, line), "not what Jadpo writes")
        .reason(format!(
            "Jadpo writes this record with {}, and a record is never edited by hand, so its diff always means what the source or a command changed. This line isn't at the base, and no command could have written it.",
            kind.update
        ))
        .next_for(next, decides),
    )
}

type Found = (usize, String, String, Decider);

/// The first registry line added since the base that no rename, domain
/// command or promotion writes.
fn identities(
    db: &dyn Db,
    project: Project,
    base: &[BaseIdentity],
    added: &[(usize, String)],
) -> Option<Found> {
    // A file that doesn't parse holds things the graph doesn't, so a line
    // naming one would read as naming nothing; its syntax error comes first.
    if project
        .files(db)
        .iter()
        .any(|file| !jadpo_db::parse(db, *file).errors().is_empty())
    {
        return None;
    }
    let graph = crate::graph::graph(db, project);
    let next = |at: usize| {
        format!(
            "Remove line {}, then rename with `jadpo rename <name> <new-name>`, which writes the line a rename needs",
            at + 1
        )
    };
    for (at, line) in added {
        let words: Vec<&str> = line.split(' ').collect();
        let [word, born, "->", _] = words.as_slice() else {
            continue;
        };
        let Some(kind) = Kind::from_word(word) else {
            continue;
        };
        let key = Key::new(kind, born);
        let of_kind = |identity: &&BaseIdentity| {
            identity.key.split(' ').next() == Some(*word) && identity.key != key.as_str()
        };
        // A rename of something the base held: its line keeps the key.
        if base.iter().any(|identity| identity.key == key.as_str()) {
            continue;
        }
        // A name the base knew by another key: a second rename changes the
        // first one's line, which names it by its born name.
        let called = if member(kind) {
            born.rsplit_once('.').and_then(|(host, own_name)| {
                base.iter().filter(of_kind).find(|identity| {
                    identity.own == own_name
                        && identity
                            .parent
                            .as_deref()
                            .and_then(|parent| parent.split_once(' '))
                            .is_some_and(|(_, parent)| parent == host)
                })
            })
        } else {
            base.iter().filter(of_kind).find(|identity| {
                identity.now == *born || identity.names.iter().any(|name| name == born)
            })
        };
        if let Some(identity) = called {
            let was = identity.key.split_once(' ').map_or("", |(_, name)| name);
            return Some((
                *at,
                format!(
                    "`{born}` is what `{was}` was called at the base, and a rename's line names it by the name it was born with"
                ),
                next(*at),
                Decider::Agent,
            ));
        }
        // Something born since the base: it must not be something the base
        // held, given another born name.
        let Some(node) = graph.get(&key) else {
            return Some((
                *at,
                format!("`{word} {born}` is nothing the base had or the project has now"),
                format!("Remove line {}, which names nothing", at + 1),
                Decider::Agent,
            ));
        };
        let host = owner(graph, node).map(|owner| owner.key.as_str().to_string());
        let held = if host.is_some() {
            let own_name = own(graph, node);
            base.iter()
                .filter(of_kind)
                .find(|identity| identity.parent == host && identity.own == own_name)
        } else {
            let qualified = names(node).pop().unwrap_or_default();
            base.iter()
                .filter(of_kind)
                .find(|identity| identity.names.last() == Some(&qualified))
        };
        if let Some(identity) = held {
            let was = identity.key.split_once(' ').map_or("", |(_, name)| name);
            return Some((
                *at,
                format!(
                    "`{}` was born `{was}` at the base, and this line says `{born}`",
                    node.name
                ),
                next(*at),
                Decider::Agent,
            ));
        }
    }
    None
}

/// The first lock line added since the base that locks a release the base
/// locked with another digest.
fn lock(before: Option<&str>, text: &str, added: &[(usize, String)]) -> Option<Found> {
    let before = jadpo_db::parse_lock(before?).ok()?;
    let now = jadpo_db::parse_lock(text).ok()?;
    for (at, line) in added {
        let Some(locked) = now.iter().find(|locked| locked.line() == *line) else {
            continue;
        };
        let Some((this, digest)) = release(locked) else {
            continue;
        };
        let changed = before.iter().any(|was| {
            was.package == locked.package
                && release(was)
                    .is_some_and(|(same, was_digest)| same == this && was_digest != digest)
        });
        if !changed {
            continue;
        }
        let version = match &locked.source {
            Source::Registry { version, .. } | Source::Git { version, .. } => version.as_str(),
            _ => "",
        };
        let folder = jadpo_db::package_folder(&locked.package);
        return Some((
            *at,
            format!(
                "`{}` {version} had another digest at the base, and a release never changes once it is installed",
                locked.package
            ),
            format!(
                "Put the package and its line back as installed, with `git restore {} {folder}/`; change the app's own code instead",
                jadpo_db::LOCK
            ),
            Decider::Human,
        ));
    }
    None
}

/// What identifies an installed release, and its digest: a registry
/// release by its name and version, a git one by its repository, version
/// and commit. A folder, another app or a link is installed again from
/// what it holds now.
fn release(locked: &Locked) -> Option<(String, &str)> {
    match &locked.source {
        Source::Registry {
            version,
            name,
            digest,
        } => Some((format!("registry {name} {version}"), digest)),
        Source::Git {
            version,
            repository,
            commit,
            digest,
            ..
        } => Some((format!("git {repository} {version} {commit}"), digest)),
        Source::Path { .. } | Source::App { .. } | Source::Link { .. } => None,
    }
}
