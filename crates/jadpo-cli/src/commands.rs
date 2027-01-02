//! The commands built so far. Each receives a [`Call`] and returns a
//! [`Reply`]; argument counts are checked from the table before it runs.

use jadpo_diag::{Diagnostic, rule};
use jadpo_term::Json;

use crate::completion;

pub use crate::acceptance::acceptance;
pub use crate::ai::ai;
pub use crate::analytics::analytics;
pub use crate::api::api;
pub use crate::approval::approval;
pub use crate::batches::batches;
pub use crate::build::build;
pub use crate::call::call;
pub use crate::calls::calls;
pub use crate::check::check;
pub use crate::ci::ci;
pub use crate::client_ts::client;
pub use crate::config::config;
pub use crate::console::console;
pub use crate::declines::declines;
pub use crate::deliveries::deliveries;
pub use crate::dev::dev;
pub use crate::domain::domain;
pub use crate::email::email;
pub use crate::experiments::experiments;
pub use crate::explain::explain;
pub use crate::files::files;
pub use crate::fix::fix;
pub use crate::flags::flags;
pub use crate::fmt::fmt;
use crate::help::{self, VERSION};
pub use crate::incident::incident;
pub use crate::inspect::{impact, inspect};
pub use crate::manifest::manifest;
pub use crate::matter::matter;
pub use crate::migrate::migrate;
pub use crate::new::new;
pub use crate::package::package;
pub use crate::pages::pages;
pub use crate::path::path;
pub use crate::privacy::privacy;
pub use crate::records::records;
pub use crate::rename::rename;
pub use crate::replay::replay;
pub use crate::review::review;
pub use crate::routes::routes;
use crate::run::{Call, Reply, Session, both, either, quoted, unknown_topic};
pub use crate::runs::runs;
pub use crate::schedules::schedules;
pub use crate::search::search;
pub use crate::seed::seed;
pub use crate::services::services;
pub use crate::sql::sql;
use crate::suggest::nearest;
pub use crate::suggestions::suggest;
use crate::table::{self, SHELLS};
pub use crate::telemetry::{logs, metrics, traces};
pub use crate::test::test;
pub use crate::thread::thread;
pub use crate::trace::trace;
pub use crate::translations::translations;
pub use crate::watching::watch;
pub use crate::why::why;

pub fn help(call: &Call) -> Reply {
    match call.arguments.as_slice() {
        [] => help::reference(),
        // `jadpo help topic <id>` reads a topic even where a command has
        // its name, as `schedules` and `files` do.
        [topic, id] if topic == "topic" => match help::find_topic(id) {
            Some(found) => help::topic(&found),
            None => Reply::failed(crate::run::unknown_docs_topic(id)),
        },
        [topic] if topic == "topic" => Reply::failed(crate::run::unknown_docs_topic("")),
        [word, ..] => match (table::find(word), jadpo_diag::find(word)) {
            (Some(command), _) => help::command(command),
            (None, Some(rule)) => help::rule(rule),
            (None, None) if word == "types" => crate::type_page::index_help(),
            // A Matter type, `Matter.Thermostat.State` (area 19).
            (None, None) if let Some(name) = crate::matter_page::find(word) => {
                crate::matter_page::help(&name)
            }
            (None, None) => match crate::type_page::find(word) {
                Some(name) => crate::type_page::type_help(name),
                None => match help::find_topic(word) {
                    Some(found) => help::topic(&found),
                    None => Reply::failed(unknown_topic(word)),
                },
            },
        },
    }
}

/// `jadpo lsp`: the binary serves the editor on standard input and output
/// once this returns.
pub fn lsp(call: &Call) -> Reply {
    Reply::Session(Session::Lsp(
        call.cwd
            .clone()
            .unwrap_or_else(|| std::path::PathBuf::from(".")),
    ))
}

pub fn version(_call: &Call) -> Reply {
    Reply::raw(
        format!("jadpo {VERSION}\n"),
        Json::object([("version", VERSION.into())]),
    )
}

pub fn completions(call: &Call) -> Reply {
    let names: Vec<String> = SHELLS.iter().map(|shell| shell.name.to_string()).collect();
    let Some(shell) = call.arguments.first() else {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_COMPLETIONS_ARGUMENTS,
                "`jadpo completions` needs a shell",
            )
            .reason(format!(
                "Each shell gets its own script: {}.",
                either(&names)
            ))
            .next("Add the shell, for example `jadpo completions zsh`"),
        );
    };
    match completion::script(shell) {
        Some(script) => Reply::raw(
            script,
            Json::object([("shell", shell.as_str().into()), ("script", script.into())]),
        ),
        None => {
            let diagnostic = Diagnostic::new(
                &rule::CLI_COMPLETIONS_ARGUMENTS,
                format!("`{shell}` isn't a shell jadpo completes"),
            );
            let reason = format!("Jadpo writes completion scripts for {}.", both(&names));
            Reply::failed(
                match nearest(shell, SHELLS.iter().map(|shell| shell.name)) {
                    Some(near) => diagnostic
                        .reason(format!("{reason} Did you mean `{near}`?"))
                        .next(format!("Use `{near}` instead of `{shell}`")),
                    None => diagnostic
                        .reason(reason)
                        .next(format!("Use {}", either(&quoted(&names)))),
                },
            )
        }
    }
}
