//! workerd, Cloudflare's own Workers runtime, for the tests that run a
//! Worker (docs/compiler-runtime.md §2.6, "The Workers host"; chunks 8.2a
//! and 8.2e): the release pinned in `tools/fixtures/workers/package-lock.json`,
//! installed there by `npm ci --ignore-scripts` (the platform's package
//! carries the binary), never globally, and found by every test that needs
//! it through [`workerd`]. The Workers host's own tests include this file
//! by its path, so there is one installer.
//!
//! Tests in several processes and threads ask at once (the gate runs the
//! `compiled` and `wasm32` groups side by side), and `npm ci` empties
//! `node_modules` before it fills it, so the check and the install are
//! made under one lock across processes, `tools/fixtures/workers/.install.lock`:
//! the first to find the pinned release missing installs it, and every
//! other waits and then finds it. An install that leaves no binary is
//! tried again, since npm skips a platform package it couldn't fetch, an
//! optional dependency, without a word; then it says what npm said.
//!
//! Wrangler is pinned beside it (chunk 8.2k), installed by the same `npm
//! ci`, so a test checks a Wrangler file `jadpo build` writes with
//! Wrangler's own `deploy --dry-run` ([`wrangler`]), kept off the network
//! by `tools/fixtures/workers/offline.mjs`.
//!
//! [`serve`] starts workerd on ports the system picks, and says which.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How many times `npm ci` is run before the install is given up.
const ATTEMPTS: usize = 3;

/// `tools/fixtures/workers/`, from the crate this file is compiled into.
fn tools() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/fixtures/workers")
}

/// workerd's binary: the one `JADPO_WORKERD` names, else the pinned
/// release in `tools/fixtures/workers/`, installed there first when it isn't, by
/// one process at a time.
pub fn workerd() -> Result<PathBuf, String> {
    if let Ok(path) = std::env::var("JADPO_WORKERD") {
        return Ok(PathBuf::from(path));
    }
    install()
}

/// The pinned workerd's binary, with Wrangler beside it, installed into
/// `tools/fixtures/workers/` first when either isn't, by one process at a time.
fn install() -> Result<PathBuf, String> {
    let tools = tools();
    let wrangler = pinned(&tools, "wrangler")?;
    let pinned = pinned(&tools, "workerd")?;
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(tools.join(".install.lock"))
        .map_err(|error| {
            format!("tools/fixtures/workers/.install.lock can't be opened: {error}")
        })?;
    // Held until this returns: released when `lock` is dropped.
    lock.lock().map_err(|error| {
        format!("tools/fixtures/workers/.install.lock can't be locked: {error}")
    })?;
    if let Some(found) = installed(&tools, &pinned, &wrangler) {
        return Ok(found);
    }
    let mut said = String::new();
    for _ in 0..ATTEMPTS {
        let output = Command::new("npm")
            .args(["ci", "--ignore-scripts", "--no-audit", "--no-fund"])
            .current_dir(&tools)
            .output()
            .map_err(|error| {
                format!(
                    "npm didn't run: workerd is installed with Node's npm into tools/fixtures/workers/: {error}"
                )
            })?;
        if let Some(found) = installed(&tools, &pinned, &wrangler) {
            return Ok(found);
        }
        said = format!(
            "{}\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Err(format!(
        "`npm ci` in tools/fixtures/workers/ gave no workerd {pinned} for this platform in {ATTEMPTS} tries; the last ended {said}"
    ))
}

/// The address a configuration gives a socket [`serve`] waits for.
pub const ANY_PORT: &str = "127.0.0.1:0";

/// Where [`serve`] keeps what workerd logs, beside its configuration.
const LOG: &str = "workerd.log";

/// How long workerd is given to listen.
const STARTS_WITHIN: Duration = Duration::from_secs(60);

/// Serves the `config.capnp` in `folder` with `args`, once workerd listens
/// on each of `sockets`: the process, and each socket's port in turn. What
/// workerd logs is read with [`logged`].
///
/// Each socket's address is [`ANY_PORT`]: workerd takes a free port and
/// says which (`--control-fd`). A port picked here and let go could be
/// another program's by the time workerd bound it, and a connection to it
/// would be that program's.
pub fn serve(folder: &Path, args: &[&str], sockets: &[&str]) -> Result<(Child, Vec<u16>), String> {
    let path = folder.join(LOG);
    let log = fs::File::create(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut child = Command::new(workerd()?)
        .args(["serve", "config.capnp", "--control-fd=1"])
        .args(args)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(|error| error.to_string())?)
        .stderr(log)
        .spawn()
        .map_err(|error| format!("workerd didn't start: {error}"))?;
    let until = Instant::now() + STARTS_WITHIN;
    let why = loop {
        // Read after the process is asked, so what an ended one said is
        // all there.
        let ended = child.try_wait();
        let said = String::from_utf8_lossy(&fs::read(&path).unwrap_or_default()).into_owned();
        match ended {
            Ok(Some(status)) => break format!("workerd ended ({status}):\n{said}"),
            Err(error) => break format!("workerd can't be waited for: {error}"),
            Ok(None) => {}
        }
        let ports: Option<Vec<u16>> = sockets.iter().map(|name| port(&said, name)).collect();
        if let Some(ports) = ports {
            return Ok((child, ports));
        }
        if Instant::now() > until {
            break format!("workerd didn't listen within a minute:\n{said}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(why)
}

/// What the workerd [`serve`] started in `folder` has logged, but for the
/// lines saying where it listens, which are [`serve`]'s own.
pub fn logged(folder: &Path) -> String {
    let said = fs::read(folder.join(LOG)).unwrap_or_default();
    String::from_utf8_lossy(&said)
        .split_inclusive('\n')
        .filter(|line| listening(line).is_none())
        .collect()
}

/// The port workerd has `said` its socket `name` listens on, from a whole
/// line.
fn port(said: &str, name: &str) -> Option<u16> {
    said.split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
        .filter_map(listening)
        .find(|(socket, _)| socket == name)
        .map(|(_, port)| port)
}

/// The socket and port in a line saying where workerd listens:
/// `{"event":"listen","socket":"http","port":52939}`.
fn listening(line: &str) -> Option<(String, u16)> {
    let line: serde_json::Value = serde_json::from_str(line).ok()?;
    if line.get("event")?.as_str()? != "listen" {
        return None;
    }
    let port = u16::try_from(line.get("port")?.as_u64()?).ok()?;
    Some((line.get("socket")?.as_str()?.to_string(), port))
}

/// Wrangler's command line, `node_modules/wrangler/bin/wrangler.js` in
/// `tools/fixtures/workers/`, at the release `tools/fixtures/workers/package.json` pins,
/// installed with workerd when it isn't yet; and the module that keeps it
/// off the network, `tools/fixtures/workers/offline.mjs`, for Node's `--import`.
// The Workers host's tests, which include this file by its path, check no
// Wrangler file.
#[allow(dead_code)]
pub fn wrangler() -> Result<(PathBuf, PathBuf), String> {
    install()?;
    let tools = tools();
    Ok((
        tools.join("node_modules/wrangler/bin/wrangler.js"),
        tools.join("offline.mjs"),
    ))
}

/// The release of `package` `tools/fixtures/workers/package.json` pins.
fn pinned(tools: &Path, package: &str) -> Result<String, String> {
    let manifest = fs::read_to_string(tools.join("package.json"))
        .map_err(|error| format!("tools/fixtures/workers/package.json can't be read: {error}"))?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest)
        .map_err(|error| format!("tools/fixtures/workers/package.json isn't JSON: {error}"))?;
    manifest
        .get("dependencies")
        .and_then(|dependencies| dependencies.get(package))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("tools/fixtures/workers/package.json names no {package} release"))
}

/// The version of the package installed in `folder`, from its
/// `package.json`.
fn version(folder: &Path) -> Option<String> {
    fs::read_to_string(folder.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|package| {
            package
                .get("version")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
}

/// The binary of the platform's own workerd package at release `pinned`,
/// rather than npm's wrapper, which would run it as a child of its own
/// that stopping the wrapper doesn't stop, once Wrangler is installed at
/// release `wrangler` beside it.
fn installed(tools: &Path, pinned: &str, wrangler: &str) -> Option<PathBuf> {
    if version(&tools.join("node_modules/wrangler")).as_deref() != Some(wrangler) {
        return None;
    }
    fs::read_dir(tools.join("node_modules/@cloudflare"))
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("workerd-"))
        .filter(|entry| version(&entry.path()).as_deref() == Some(pinned))
        .map(|entry| entry.path().join("bin/workerd"))
        .find(|binary| binary.is_file())
}
