//! The language server (`jadpo lsp`, area 14 "Editor support"): the
//! compiler's own view for any editor, over the Language Server Protocol
//! on standard input and output.
//!
//! It gives the diagnostics `jadpo check` gives, from the same queries on
//! one database kept for the server's life, so an edit recomputes only
//! what it changes; hover with a declaration's signature or definition,
//! its `///` description, the failures a callable can produce and who
//! calls or uses it; and go to definition. Everything is read from the
//! graph the manifest is written from, so the editor and the build never
//! disagree. Code actions: "Make this a setting" on a constant runs the
//! code `jadpo config move` runs (chunk 5.3f), and "Decline with a reason"
//! on a declinable finding and "Remove decline" on a `decline` line run the
//! code `jadpo declines` runs (chunk 5.4b); "Swap for the standard ..." on
//! `type.standard_clash` and `type.standard_exists` runs the code `jadpo
//! fix` runs (chunk 5.5a2). Completion (chunk 5.5a3) offers what
//! `jadpo_check::completion` reads from the same tables and the checked
//! body at the cursor. Find references resolves every candidate name as go
//! to definition does (`jadpo_check::graph::references`); formatting is
//! `jadpo fmt`'s (`jadpo_check::formatting`); every error whose next step
//! carries edits is a quick fix, promotion made as `jadpo fmt --layout`
//! makes it; and a query's hover shows the SQL `jadpo sql` prints.
//! Records (area 18) are served too: their errors as the editor edits
//! them, an outline of their entries, a fold for each and a link on each
//! file a fact names ([`records`]). Rename
//! runs the code `jadpo rename` runs (`jadpo_check::rename`, chunk D8b), so
//! a renamed entity field keeps its column through the same identity line.
//! The project is checked on a thread of its own while the server goes on
//! answering, and an edit stops a check it puts out of date
//! ([`serve`]).

mod checking;
mod completion;
mod convert;
mod declines;
mod fixes;
mod hover;
mod make_setting;
mod quick_fixes;
mod records;
mod rename;
mod serve;
mod server;
mod sql;

use std::panic::AssertUnwindSafe;
use std::path::Path;

use lsp_server::Connection;

pub use convert::Encoding;
pub use declines::{DECLINE, REMOVE as REMOVE_DECLINE};
pub use fixes::SWAP;
pub use make_setting::TITLE as MAKE_SETTING;
pub use serve::serve;
pub use server::Server;

/// Serves the editor on standard input and output.
pub fn stdio(cwd: &Path) -> Result<(), String> {
    let (connection, threads) = Connection::stdio();
    let served = std::panic::catch_unwind(AssertUnwindSafe(|| serve(&connection, cwd)));
    drop(connection);
    match served {
        Ok(served) => {
            served?;
            threads.join().map_err(|error| error.to_string())
        }
        Err(panic) => {
            // The thread that writes holds standard output until it has
            // written every answer; the one that reads would wait for the
            // editor.
            drop(std::io::stdout().lock());
            std::panic::resume_unwind(panic)
        }
    }
}
