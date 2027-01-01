//! A Chrome on this machine, driven to replay what a browser reported (area
//! 17, "Replaying what the browser saw"; chunk PG17). It is headless, has a
//! throwaway profile and can reach nothing but this machine. Its DevTools
//! protocol is spoken over its own pipe, each message ended by a zero byte,
//! so it opens no port.

use std::io::{Read as _, Write as _};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The variable that names the browser to use.
pub const VARIABLE: &str = "CHROME";

const PLACES: [&str; 8] = [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/snap/bin/chromium",
];

/// How long one thing it is asked may take.
const PATIENCE: Duration = Duration::from_secs(20);

/// The browser there is on this machine: the one `CHROME` names, or else
/// one in a place it is installed.
pub fn installed() -> Option<PathBuf> {
    browser(std::env::var_os(VARIABLE).as_deref())
}

/// The browser `named`, what `CHROME` holds, or else one in a place it is
/// installed.
pub fn browser(named: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    match named.filter(|named| !named.is_empty()) {
        Some(named) => Some(PathBuf::from(named)).filter(|path| path.is_file()),
        None => PLACES.iter().map(PathBuf::from).find(|path| path.is_file()),
    }
}

/// One tab of a browser of its own, closed when it is dropped.
pub(super) struct Tab {
    child: Child,
    /// `None` once it is closing.
    to: Option<ChildStdin>,
    from: Receiver<Value>,
    session: Option<String>,
    count: u64,
    profile: PathBuf,
}

impl Tab {
    /// Opens one that can reach this machine alone, and of it only `only`
    /// when one is given.
    pub fn open(program: &std::path::Path, only: Option<SocketAddr>) -> Result<Tab, String> {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let profile =
            std::env::temp_dir().join(format!("jadpo-page-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&profile).map_err(|error| error.to_string())?;
        let reaches = match only {
            Some(only) => format!("MAP {only} {only} , MAP * ~NOTFOUND"),
            None => "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1".to_string(),
        };
        // It reads its messages from descriptor 3 and writes them to 4,
        // which the shell gives it as its own input and output.
        let child = Command::new("/bin/sh")
            .arg("-c")
            .arg("exec \"$0\" \"$@\" 3<&0 4>&1 </dev/null >/dev/null")
            .arg(program)
            .args([
                "--headless=new",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-extensions",
                "--disable-sync",
                "--use-mock-keychain",
                "--password-store=basic",
                "--no-proxy-server",
            ])
            .arg(format!("--host-resolver-rules={reaches}"))
            .arg(format!("--user-data-dir={}", profile.display()))
            // A container's root can't have Chrome's sandbox. What it opens
            // is this project's own page.
            .args(std::env::var_os("CI").map(|_| "--no-sandbox"))
            .arg("about:blank")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&profile);
                return Err(error.to_string());
            }
        };
        let to = child.stdin.take();
        let (tell, from) = channel();
        if let Some(mut out) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut held = Vec::new();
                let mut bytes = [0u8; 16 * 1024];
                while let Ok(count @ 1..) = out.read(&mut bytes) {
                    held.extend_from_slice(bytes.get(..count).unwrap_or_default());
                    while let Some(end) = held.iter().position(|byte| *byte == 0) {
                        let message: Vec<u8> = held.drain(..=end).collect();
                        let text = message.get(..end).unwrap_or_default();
                        if let Ok(message) = serde_json::from_slice(text)
                            && tell.send(message).is_err()
                        {
                            return;
                        }
                    }
                }
            });
        }
        let mut tab = Tab {
            child,
            to,
            from,
            session: None,
            count: 0,
            profile,
        };
        let made = tab.call("Target.createTarget", json!({ "url": "about:blank" }))?;
        let attach = json!({ "targetId": made["targetId"], "flatten": true });
        let attached = tab.call("Target.attachToTarget", attach)?;
        tab.session = attached["sessionId"].as_str().map(str::to_string);
        tab.call("Page.enable", json!({}))?;
        tab.call("Runtime.enable", json!({}))?;
        Ok(tab)
    }

    /// What it answers `method` with.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.count += 1;
        let id = self.count;
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = &self.session {
            message["sessionId"] = session.as_str().into();
        }
        let mut text = message.to_string().into_bytes();
        text.push(0);
        let to = self.to.as_mut().ok_or("the browser is closing")?;
        to.write_all(&text)
            .and_then(|()| to.flush())
            .map_err(|_| "the browser stopped".to_string())?;
        let end = Instant::now() + PATIENCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let got = self
                .from
                .recv_timeout(left)
                .map_err(|_| format!("the browser didn't answer `{method}`"))?;
            if got["id"].as_u64() != Some(id) {
                continue;
            }
            return match got["error"]["message"].as_str() {
                Some(error) => Err(format!("{method}: {error}")),
                None => Ok(got["result"].clone()),
            };
        }
    }

    /// What `code`, an expression, is on the page.
    pub fn see(&mut self, code: &str) -> Result<Value, String> {
        let asked = json!({
            "expression": code,
            "awaitPromise": true,
            "returnByValue": true,
            "userGesture": true,
        });
        let got = self.call("Runtime.evaluate", asked)?;
        match got.get("exceptionDetails") {
            Some(details) => Err(details["exception"]["description"]
                .as_str()
                .unwrap_or("the page's script failed")
                .to_string()),
            None => Ok(got["result"]["value"].clone()),
        }
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.session = None;
        let _ = self.call("Browser.close", json!({}));
        self.to = None;
        let end = Instant::now() + Duration::from_secs(3);
        while !matches!(self.child.try_wait(), Ok(Some(_))) {
            if Instant::now() > end {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
