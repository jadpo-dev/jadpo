//! The offline half of making the Matter trust store, a release step
//! (area 11, "The trust store"; chunk MT2): `tools/release/
//! matter_trust_store.py` reads the CSA's ledger and runs this on what it
//! read, which checks every certificate, signature and revocation list
//! and writes the half of the store that passed.
//!
//! ```text
//! cargo run -p jadpo-matter --example trust_store -- \
//!     production READ.json OUT.json [--previous STORE.json] [--other STORE.json]
//! ```
//!
//! `--previous` is the half the last release carried, whose revocations
//! are kept for a list that can't be read now; `--other` is the other
//! half, read beside the new one so a test key in the production half
//! fails here, not when a server starts.

use std::process::ExitCode;

use jadpo_matter::ledger::{Half, LedgerRead, make};
use jadpo_matter::trust_store::{StoreFile, TrustStore};

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("trust_store: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let mut positional = Vec::new();
    let mut previous = None;
    let mut other = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--previous" => previous = Some(args.next().ok_or("--previous takes a file")?),
            "--other" => other = Some(args.next().ok_or("--other takes a file")?),
            _ => positional.push(arg),
        }
    }
    let [half, read, out] = positional.as_slice() else {
        return Err("usage: trust_store production|test READ.json OUT.json [--previous STORE.json] [--other STORE.json]".to_string());
    };
    let half = match half.as_str() {
        "production" => Half::Production,
        "test" => Half::Test,
        other => return Err(format!("`{other}` is no half: production or test")),
    };
    let text = |path: &str| {
        std::fs::read_to_string(path).map_err(|error| format!("can't read {path}: {error}"))
    };
    let read: LedgerRead =
        serde_json::from_str(&text(read)?).map_err(|error| format!("{read}: {error}"))?;
    let previous: Option<StoreFile> = match previous {
        Some(path) => {
            Some(serde_json::from_str(&text(&path)?).map_err(|error| format!("{path}: {error}"))?)
        }
        None => None,
    };
    let made = make(&read, half, previous.as_ref()).map_err(|error| error.to_string())?;
    let written =
        serde_json::to_string_pretty(&made.file).map_err(|error| error.to_string())? + "\n";
    if let Some(path) = other {
        let other = text(&path)?;
        let (production, test) = match half {
            Half::Production => (written.as_str(), other.as_str()),
            Half::Test => (other.as_str(), written.as_str()),
        };
        TrustStore::read(production, test).map_err(|error| error.to_string())?;
    }
    std::fs::write(out, &written).map_err(|error| format!("can't write {out}: {error}"))?;
    let file = &made.file;
    let serials: usize = file.revoked.iter().map(|entry| entry.serials.len()).sum();
    println!(
        "{} authorities, {} certification keys, {serials} revoked certificates under {} issuers",
        file.authorities.len(),
        file.certification_keys.len(),
        file.revoked.len(),
    );
    for left in &made.left_out {
        println!("left out: {left}");
    }
    for unread in &file.unread {
        println!(
            "unread: 0x{:04X} {} ({}): {}",
            unread.vendor_id, unread.label, unread.url, unread.why
        );
    }
    Ok(())
}
