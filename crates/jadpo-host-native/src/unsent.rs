//! What a native program keeps on disk while its collector can't be
//! reached (area 16, "When the collector can't be reached"; chunk O6).
//!
//! The payloads are kept in one folder for each deployable and
//! destination, `<deployable>-<digest>`, the digest over the deployable,
//! the endpoint and the headers it sends, so two apps on one machine never
//! send each other's payloads, nor send them with another credential. It
//! is below the folder [`FOLDER_VARIABLE`] names, or `jadpo-telemetry` in
//! the system's temporary folder. Each payload is one file, its body as
//! it would be sent and its signal as its extension, written whole and
//! then renamed into place, readable by the app's user only; never a
//! header. Every worker of the process shares the folder, and so does any
//! other process of the same deployable sending to the same place: each
//! change is made holding `.lock`, and one sender at a time takes the
//! oldest, holding `.sending`. A process that starts finds what one before
//! it left.
//!
//! The folder is refused, and the program keeps its payloads in memory,
//! when it can't be made or other users can write to it.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use jadpo_runtime::telemetry::Signal;
use jadpo_runtime::telemetry::unsent::{Claim, Dropped, Kept, Unsent};

/// The variable naming the folder the buffers are kept below.
pub const FOLDER_VARIABLE: &str = "JADPO_TELEMETRY_BUFFER";

/// The most a deployable keeps on disk for one destination: a day of a
/// quiet server's telemetry, or an hour of a busy one's.
pub const DISK_BOUND: u64 = 64 << 20;

/// What a process knows of the folder between listings.
#[derive(Default)]
struct Known {
    /// Payloads and their bytes, as last counted.
    count: usize,
    bytes: u64,
    dropped: Dropped,
}

/// The payloads kept in one folder: see the module.
pub struct OnDisk {
    folder: PathBuf,
    bound: u64,
    known: Mutex<Known>,
    next: AtomicU64,
    taking: Arc<AtomicBool>,
}

impl std::fmt::Debug for OnDisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnDisk")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

/// The folder a deployable named `deployable` keeps what it couldn't send
/// to `endpoint` with `headers` in, below `base`, or the system's
/// temporary folder's `jadpo-telemetry` when `base` is `None`.
pub fn folder(
    base: Option<&str>,
    deployable: &str,
    endpoint: &str,
    headers: &[(String, String)],
) -> PathBuf {
    let base = match base {
        Some(base) if !base.is_empty() => PathBuf::from(base),
        _ => std::env::temp_dir().join("jadpo-telemetry"),
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(deployable.as_bytes());
    hasher.update(&[0]);
    hasher.update(endpoint.as_bytes());
    for (name, value) in headers {
        hasher.update(&[0]);
        hasher.update(name.as_bytes());
        hasher.update(&[0]);
        hasher.update(value.as_bytes());
    }
    let digest = hasher.finalize().to_hex();
    let safe: String = deployable
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    base.join(format!("{safe}-{}", &digest.as_str()[..12]))
}

/// A folder and every folder above it that is missing, each made the
/// app's user's alone.
fn private_folders(path: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Whether `name` is a kept payload's: no dot first, a signal after its
/// last.
fn signal_of(name: &str) -> Option<Signal> {
    if name.starts_with('.') || name.contains('/') || name.contains('\\') {
        return None;
    }
    let (_, extension) = name.rsplit_once('.')?;
    Signal::ALL
        .into_iter()
        .find(|signal| signal.word() == extension)
}

/// The kept payloads' names, sizes and signals, oldest first.
fn listed(folder: &Path) -> Vec<(String, u64, Signal)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut out: Vec<(String, u64, Signal)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            let signal = signal_of(&name)?;
            let meta = entry.metadata().ok()?;
            meta.is_file().then_some((name, meta.len(), signal))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

impl OnDisk {
    /// The payloads kept in `folder`, at most `bound` bytes of them: the
    /// folder made, the app's user's alone, when it is missing, and
    /// refused, with why, when it can't be made or other users can write
    /// to it.
    pub fn at(folder: &Path, bound: u64) -> Result<OnDisk, String> {
        let shown = folder.display();
        private_folders(folder)
            .map_err(|error| format!("its folder `{shown}` couldn't be made: {error}"))?;
        let meta = fs::symlink_metadata(folder)
            .map_err(|error| format!("its folder `{shown}` couldn't be read: {error}"))?;
        if !meta.is_dir() {
            return Err(format!("`{shown}` isn't a folder"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o022 != 0 {
                return Err(format!(
                    "its folder `{shown}` can be written by other users, who could plant payloads it sends; make it the app's user's alone (`chmod 700`)"
                ));
            }
        }
        let disk = OnDisk {
            folder: folder.to_path_buf(),
            bound,
            known: Mutex::default(),
            next: AtomicU64::new(0),
            taking: Arc::default(),
        };
        let lock = disk
            .locked()
            .map_err(|error| format!("its folder `{shown}` couldn't be locked: {error}"))?;
        disk.recount(&listed(folder));
        drop(lock);
        Ok(disk)
    }

    /// The folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The folder's `.lock`, held: no other process changes the folder
    /// until it is dropped.
    fn locked(&self) -> std::io::Result<File> {
        let file = private_file(&self.folder.join(".lock"))?;
        file.lock()?;
        Ok(file)
    }

    fn recount(&self, listed: &[(String, u64, Signal)]) {
        let mut known = self.known();
        known.count = listed.len();
        known.bytes = listed.iter().map(|(_, size, _)| size).sum();
    }

    /// A name that sorts after every one kept before it: the time, the
    /// process and a count.
    fn name(&self, signal: Signal) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        let next = self.next.fetch_add(1, Ordering::SeqCst);
        format!(
            "{now:015}-{:010}-{next:010}.{}",
            std::process::id(),
            signal.word()
        )
    }
}

/// `path`, opened to write, made the app's user's alone when it is
/// missing.
fn private_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// `body` written to `part`, then renamed to `path`, so a reader never
/// finds half a payload.
fn written_whole(part: &Path, path: &Path, body: &[u8]) -> std::io::Result<()> {
    let mut file = private_file(part)?;
    file.write_all(body)?;
    file.sync_data()?;
    fs::rename(part, path)
}

/// Let go of the folder's `.sending` when dropped, and of the process's
/// own turn.
struct Taking {
    _sending: File,
    taking: Arc<AtomicBool>,
}

impl Drop for Taking {
    fn drop(&mut self) {
        self.taking.store(false, Ordering::SeqCst);
    }
}

impl Unsent for OnDisk {
    fn keep(&self, signal: Signal, body: Vec<u8>) {
        let size = body.len() as u64;
        if size > self.bound {
            self.known().dropped.count(signal);
            return;
        }
        let Ok(lock) = self.locked() else {
            self.known().dropped.count(signal);
            return;
        };
        let name = self.name(signal);
        let part = self.folder.join(format!(".{name}.part"));
        let written = written_whole(&part, &self.folder.join(&name), &body);
        if written.is_err() {
            let _ = fs::remove_file(&part);
            self.known().dropped.count(signal);
            return;
        }
        let over = {
            let mut known = self.known();
            known.count += 1;
            known.bytes += size;
            known.bytes > self.bound
        };
        if over {
            // Counted again from the folder, another process's among it,
            // and the oldest dropped until what is kept fits.
            let listed = listed(&self.folder);
            let mut bytes: u64 = listed.iter().map(|(_, size, _)| size).sum();
            let mut dropped = Dropped::default();
            let mut kept = Vec::with_capacity(listed.len());
            for (oldest, size, signal) in listed {
                if bytes > self.bound && fs::remove_file(self.folder.join(&oldest)).is_ok() {
                    bytes -= size;
                    dropped.count(signal);
                } else {
                    kept.push((oldest, size, signal));
                }
            }
            self.recount(&kept);
            let mut known = self.known();
            for (signal, count) in dropped.each() {
                for _ in 0..count {
                    known.dropped.count(signal);
                }
            }
        }
        drop(lock);
    }

    fn oldest(&self, most: usize) -> Vec<Kept> {
        let Ok(lock) = self.locked() else {
            return Vec::new();
        };
        let listed = listed(&self.folder);
        self.recount(&listed);
        drop(lock);
        listed
            .into_iter()
            .take(most)
            .filter_map(|(id, _, signal)| {
                let body = fs::read(self.folder.join(&id)).ok()?;
                Some(Kept { id, signal, body })
            })
            .collect()
    }

    fn remove(&self, id: &str) {
        if signal_of(id).is_none() {
            return;
        }
        let Ok(lock) = self.locked() else {
            return;
        };
        let path = self.folder.join(id);
        if let Ok(meta) = fs::metadata(&path)
            && fs::remove_file(&path).is_ok()
        {
            let mut known = self.known();
            known.count = known.count.saturating_sub(1);
            known.bytes = known.bytes.saturating_sub(meta.len());
        }
        drop(lock);
    }

    fn waiting(&self) -> usize {
        self.known().count
    }

    fn dropped(&self) -> Dropped {
        self.known().dropped
    }

    fn reported(&self, reported: Dropped) {
        let mut known = self.known();
        known.dropped = known.dropped.less(reported);
    }

    fn claim(&self) -> Option<Claim> {
        self.taking
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        let taking = Taking {
            _sending: match private_file(&self.folder.join(".sending")) {
                Ok(file) if file.try_lock().is_ok() => file,
                _ => {
                    self.taking.store(false, Ordering::SeqCst);
                    return None;
                }
            },
            taking: Arc::clone(&self.taking),
        };
        Some(Box::new(taking))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jadpo-unsent-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn payloads_are_kept_oldest_first_and_found_again_by_the_next_process() {
        let dir = fresh("kept");
        let disk = OnDisk::at(&dir, DISK_BOUND).expect("made");
        disk.keep(Signal::Traces, b"{\"one\":1}".to_vec());
        disk.keep(Signal::Logs, b"{\"two\":2}".to_vec());
        assert_eq!(disk.waiting(), 2);
        let kept = disk.oldest(10);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].signal, Signal::Traces);
        assert_eq!(kept[0].body, b"{\"one\":1}");
        assert_eq!(kept[1].signal, Signal::Logs);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let folder = fs::metadata(&dir).expect("the folder");
            assert_eq!(folder.permissions().mode() & 0o777, 0o700);
            let file = fs::metadata(dir.join(&kept[0].id)).expect("the file");
            assert_eq!(file.permissions().mode() & 0o777, 0o600);
        }
        // A process started later finds them.
        let again = OnDisk::at(&dir, DISK_BOUND).expect("opened");
        assert_eq!(again.waiting(), 2);
        again.remove(&kept[0].id);
        assert_eq!(again.oldest(10).len(), 1);
        // A name that isn't a kept payload's is never removed.
        again.remove("../.lock");
        again.remove(".lock");
        assert!(dir.join(".lock").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn past_its_bound_the_oldest_are_dropped_and_counted() {
        let dir = fresh("bound");
        let disk = OnDisk::at(&dir, 25).expect("made");
        for n in 0..5 {
            disk.keep(Signal::Metrics, format!("{{\"n\":{n}}}").into_bytes());
        }
        // Each is 7 bytes: three fit in 25.
        assert_eq!(disk.waiting(), 3);
        assert_eq!(disk.dropped().metrics, 2);
        let kept = disk.oldest(10);
        assert_eq!(kept[0].body, b"{\"n\":2}");
        disk.keep(Signal::Traces, vec![b'x'; 26]);
        assert_eq!(disk.dropped().traces, 1, "larger than the whole bound");
        disk.reported(Dropped {
            metrics: 2,
            ..Dropped::default()
        });
        assert_eq!(disk.dropped().metrics, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_sender_at_a_time_takes_the_oldest() {
        let dir = fresh("claim");
        let disk = OnDisk::at(&dir, DISK_BOUND).expect("made");
        let claim = disk.claim().expect("free");
        assert!(disk.claim().is_none());
        // Another process's view of the same folder.
        let other = OnDisk::at(&dir, DISK_BOUND).expect("opened");
        assert!(other.claim().is_none(), "held by the first");
        drop(claim);
        assert!(other.claim().is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_other_users_can_write_to_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fresh("shared");
        fs::create_dir_all(&dir).expect("made");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).expect("opened up");
        let refused = OnDisk::at(&dir, DISK_BOUND).expect_err("refused");
        assert!(refused.contains("other users"), "{refused}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_destination_has_a_folder_of_its_own() {
        let headers = |key: &str| vec![("x-key".to_string(), key.to_string())];
        let one = folder(Some("/b"), "app", "https://a.example", &headers("1"));
        assert!(one.starts_with("/b"));
        assert!(
            one.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("app-")
        );
        assert_ne!(
            one,
            folder(Some("/b"), "app", "https://a.example", &headers("2"))
        );
        assert_ne!(
            one,
            folder(Some("/b"), "app", "https://b.example", &headers("1"))
        );
        assert_ne!(
            one,
            folder(Some("/b"), "api", "https://a.example", &headers("1"))
        );
        assert_eq!(
            one,
            folder(Some("/b"), "app", "https://a.example", &headers("1"))
        );
        // The key itself is never in the name.
        let secret = ["s", "e", "c", "r", "e", "t"].concat();
        let named = folder(None, "app", "https://a.example", &headers(&secret));
        assert!(!named.to_string_lossy().contains(&secret));
    }
}
