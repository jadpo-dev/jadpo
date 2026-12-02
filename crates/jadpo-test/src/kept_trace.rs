//! The trace `--keep-failed` keeps (area 13, "Keeping a failed test's
//! database: `--keep-failed`"; area 17, "The request timeline in `jadpo
//! dev`"; chunk E0): a failed test's timeline, the same document `jadpo
//! dev` keeps for a request, in `build/test/traces/<id>.json`, which its
//! report names and `jadpo trace <id>` reads. Its id is `t-` and eight hex
//! digits. The newest [`KEPT`] stay.
//!
//! A test run compiled, natively or inside workerd, keeps its trace the
//! same way, saying how it ran, and so does a run crashed at a step
//! boundary, with the crash it was made with (chunk E5).

use std::path::{Path, PathBuf};

use crate::outcome::{CrashPoint, TestFailure};
use crate::{Rerun, Test};

/// How a kept trace's test ran (chunk E5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Executed {
    /// By the interpreter, as `jadpo test` runs every test.
    #[default]
    Interpreted,
    /// Natively compiled, as the differential run runs it.
    Compiled,
    /// Compiled for WebAssembly, inside workerd.
    Workerd,
}

impl Executed {
    /// As the trace document says it: `interpreted`, `compiled` or
    /// `workerd`.
    pub fn word(self) -> &'static str {
        match self {
            Executed::Interpreted => "interpreted",
            Executed::Compiled => "compiled",
            Executed::Workerd => "workerd",
        }
    }
}

/// Where failed tests' traces are kept, relative to the project.
pub const FOLDER: &str = "build/test/traces";

/// How many are kept.
pub const KEPT: usize = 500;

/// `failure`, with its trace kept and named, when the run keeps failed
/// tests' traces and the test kept a timeline.
pub(crate) fn keep(
    rerun: &Rerun,
    test: &Test,
    failure: Option<Box<TestFailure>>,
    timeline: Option<Box<serde_json::Value>>,
) -> Option<Box<TestFailure>> {
    let mut failure = failure?;
    if rerun.keep_trace
        && let Some(document) = timeline
    {
        let location = format!("{}:{}", failure.location.path, failure.location.line);
        failure.trace = kept(
            &rerun.project,
            &Kept {
                name: &test.name,
                location: &location,
                ran: rerun.ran,
                crash: failure.crash.as_ref(),
            },
            *document,
        );
    }
    Some(failure)
}

/// Whose trace is kept: the test's name, where it failed, how it ran and
/// the crash its run was made with.
pub(crate) struct Kept<'k> {
    pub name: &'k str,
    pub location: &'k str,
    pub ran: Executed,
    pub crash: Option<&'k CrashPoint>,
}

/// Writes `document` as the trace of the test `test` names in the project
/// at `project`: its id.
pub(crate) fn kept(
    project: &Path,
    test: &Kept<'_>,
    mut document: serde_json::Value,
) -> Option<String> {
    let id = format!("t-{}", hex(&random()));
    if let Some(object) = document.as_object_mut() {
        let mut said = serde_json::json!({
            "name": test.name,
            "location": test.location,
            "ran": test.ran.word(),
        });
        if let Some(crash) = test.crash {
            said["crash"] = serde_json::json!({
                "action": crash.step.action,
                "step": crash.step.position,
                "operation": crash.step.operation,
                "boundary": crash.boundary.word(),
            });
        }
        object.insert("test".to_string(), said);
        object.insert("traceId".to_string(), serde_json::json!(id));
    }
    let folder = project.join(FOLDER);
    std::fs::create_dir_all(&folder).ok()?;
    std::fs::write(folder.join(format!("{id}.json")), format!("{document}\n")).ok()?;
    if let Ok(entries) = std::fs::read_dir(&folder) {
        let mut kept: Vec<(std::time::SystemTime, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
            .collect();
        if kept.len() > KEPT {
            kept.sort();
            for (_, path) in &kept[..kept.len() - KEPT] {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    Some(id)
}

/// The crash a kept trace's test, `test` (its document's `test`), was
/// made with, as a failed test's report says it: `before step 1 of
/// `subscribe`, `pay.customers.create`, went out; then it ran again`.
pub fn crash_said(test: &serde_json::Value) -> Option<String> {
    let crash = test.get("crash")?;
    let boundary = jadpo_runtime::crashes::Boundary::ALL
        .into_iter()
        .find(|boundary| crash["boundary"].as_str() == Some(boundary.word()))?;
    let point = CrashPoint {
        step: jadpo_runtime::crashes::Reached {
            action: crash["action"].as_str()?.to_string(),
            position: u32::try_from(crash["step"].as_u64()?).ok()?,
            operation: crash["operation"].as_str()?.to_string(),
        },
        boundary,
    };
    Some(point.text())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Four bytes no other kept trace is likely to have: the clock's
/// nanoseconds, the process and a count, mixed.
fn random() -> [u8; 4] {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64);
    let mut state = nanos
        ^ u64::from(std::process::id()).rotate_left(32)
        ^ COUNT
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^= state >> 31;
    let bytes = state.to_le_bytes();
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}
