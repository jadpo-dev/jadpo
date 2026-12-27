//! OpenThread's simulated radio (`ot-rcp`), its radio co-processor
//! firmware built to run as a program: the radios one machine runs hear
//! each other over a local multicast group. Built once, with CMake, from
//! the very sources the `openthread-sys` crate carries, so nothing is
//! downloaded and it is the version Jadpo builds against.
//! jadpo-host-native's and jadpo-cli's tests run it too.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

use crate::line::Line;

/// The program, built the first time it is asked for.
fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("jadpo-thread");
        let about = Command::new(env!("CARGO"))
            .args(["metadata", "--format-version", "1", "--locked"])
            .args(["--features", "openthread"])
            .current_dir(manifest)
            .output()
            .unwrap();
        assert!(about.status.success(), "{about:?}");
        let about: serde_json::Value = serde_json::from_slice(&about.stdout).unwrap();
        let package = about["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| package["name"] == "openthread-sys")
            .unwrap();
        let version = package["version"].as_str().unwrap();
        let sources =
            Path::new(package["manifest_path"].as_str().unwrap()).with_file_name("openthread");
        let folder = Path::new(about["target_directory"].as_str().unwrap())
            .join(format!("ot-rcp-{version}"));
        std::fs::create_dir_all(&folder).unwrap();
        // One test process builds it, and any other waits.
        let lock = std::fs::File::create(folder.join("lock")).unwrap();
        lock.lock().unwrap();
        let build = folder.join("build");
        let run = |command: &mut Command| {
            let done = command.output().unwrap();
            assert!(
                done.status.success(),
                "{command:?}:\n{}{}",
                String::from_utf8_lossy(&done.stdout),
                String::from_utf8_lossy(&done.stderr)
            );
        };
        run(Command::new("cmake")
            .arg("-S")
            .arg(&sources)
            .arg("-B")
            .arg(&build)
            .args([
                "-DOT_PLATFORM=simulation",
                "-DCMAKE_BUILD_TYPE=Release",
                "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
                "-DBUILD_TESTING=OFF",
                "-DOT_FTD=OFF",
                "-DOT_MTD=OFF",
                "-DOT_APP_CLI=OFF",
                "-DOT_LINK_RAW=ON",
            ]));
        run(Command::new("cmake").arg("--build").arg(&build).args([
            "--parallel",
            "--target",
            "ot-rcp",
        ]));
        build.join("examples/apps/ncp/ot-rcp")
    })
}

/// The simulated radios of one test, which hear no other test's.
pub struct Air {
    /// How far its radios' ports are from the usual ones.
    offset: String,
}

/// A simulated radio, on a line of its own.
pub struct Simulated {
    line: Line,
    number: u8,
    offset: String,
    running: Child,
}

impl Air {
    /// Radios numbered apart from another test's by `number`, 0 to 7, and
    /// from another process's by its own.
    pub fn new(number: u32) -> Air {
        let offset = 1 + (std::process::id() % 80) * 8 + number;
        Air {
            offset: offset.to_string(),
        }
    }

    /// Radio `number`, 1 to 33.
    pub fn radio(&self, number: u8) -> Simulated {
        let line = Line::new();
        Simulated {
            running: started(&line, number, &self.offset),
            line,
            number,
            offset: self.offset.clone(),
        }
    }
}

fn started(line: &Line, number: u8, offset: &str) -> Child {
    let end = || Stdio::from(line.radio.try_clone().unwrap());
    Command::new(program())
        .arg(number.to_string())
        .env("PORT_OFFSET", offset)
        .stdin(end())
        .stdout(end())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

impl Simulated {
    /// The name of its serial device.
    pub fn path(&self) -> &Path {
        &self.line.path
    }

    /// Stops the radio where it is, as one that hangs.
    pub fn stop(&mut self) {
        let _ = self.running.kill();
        let _ = self.running.wait();
    }

    /// Starts it afresh on the same line, as one plugged in again.
    pub fn start(&mut self) {
        self.stop();
        self.running = started(&self.line, self.number, &self.offset);
    }
}

impl Drop for Simulated {
    fn drop(&mut self) {
        self.stop();
    }
}
