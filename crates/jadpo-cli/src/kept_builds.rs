//! What other copies of Jadpo left in its cache (docs/compiler-runtime.md
//! §2.5, "Keeping rustc time down"). Each copy keeps about 2 GB of
//! compiled crates in `builds/<version>-<copy>/` and their source in
//! `runtime/<version>-<copy>/`, and one that is upgraded, moved or removed
//! never reads its own again. So a build that succeeds removes those no
//! build has used for [`KEPT_FOR`].
//!
//! `builds/<version>-<copy>.lock` says when its folder was last used, by its
//! own time, and is held shared for the length of a build, so a folder in
//! use is never removed. Nothing here fails a build.

use std::fs::{File, OpenOptions};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// How long a copy's folders stay after its last build.
const KEPT_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// Says that `key`'s folders in `cache` are in use, until what this returns
/// is dropped; it waits for a build that is removing them.
pub(crate) fn in_use(cache: &Path, key: &str) -> Option<File> {
    let builds = cache.join("builds");
    std::fs::create_dir_all(&builds).ok()?;
    let lock = opened(&builds, key)?;
    lock.lock_shared().ok()?;
    let _ = lock.set_modified(SystemTime::now());
    Some(lock)
}

/// Removes from `cache` the folders of every copy but `own` that no build
/// has used for [`KEPT_FOR`] at `now`.
pub(crate) fn clear(cache: &Path, own: &str, now: SystemTime) {
    let builds = cache.join("builds");
    for entry in std::fs::read_dir(&builds).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(key) = name.to_str().filter(|key| *key != own) else {
            continue;
        };
        let folder = entry.path();
        let old = || {
            last_used(&builds, key)
                .and_then(|used| now.duration_since(used).ok())
                .is_some_and(|unused| unused > KEPT_FOR)
        };
        if !folder.is_dir() || !old() {
            continue;
        }
        let Some(lock) = opened(&builds, key) else {
            continue;
        };
        // A build may have started since, so its age is read again.
        if lock.try_lock().is_err() || !old() {
            continue;
        }
        let _ = std::fs::remove_dir_all(cache.join("runtime").join(key));
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// `key`'s lock in `builds`, made when there is none. It stays when the
/// folder goes, so two builds never hold different files.
fn opened(builds: &Path, key: &str) -> Option<File> {
    let path = builds.join(format!("{key}.lock"));
    let made = !path.exists();
    let used = last_used(builds, key);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    if let (true, Some(used)) = (made, used) {
        let _ = lock.set_modified(used);
    }
    Some(lock)
}

/// When a build last used `key`'s folder: the newest of its lock's time and
/// those of the folders cargo writes in, which are all a Jadpo that kept no
/// lock left.
fn last_used(builds: &Path, key: &str) -> Option<SystemTime> {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|at| at.modified()).ok();
    let mut newest = modified(&builds.join(format!("{key}.lock")));
    let mut folders = vec![(builds.join(key), 0)];
    while let Some((folder, depth)) = folders.pop() {
        newest = newest.max(modified(&folder));
        // `targets/<host>-<locales>/<triple>/release/deps`, at the deepest.
        if depth < 5 {
            folders.extend(
                std::fs::read_dir(&folder)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                    .map(|entry| (entry.path(), depth + 1)),
            );
        }
    }
    newest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cache of one test's own, with each key's folders and no locks.
    fn cache(test: &str, keys: &[&str]) -> std::path::PathBuf {
        let cache =
            std::env::temp_dir().join(format!("jadpo-kept-builds-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache);
        for key in keys {
            let deps = cache
                .join("builds")
                .join(key)
                .join("targets/native/release/deps");
            std::fs::create_dir_all(deps).expect("the target");
            std::fs::create_dir_all(cache.join("runtime").join(key)).expect("the source");
        }
        cache
    }

    fn kept(cache: &Path, key: &str) -> bool {
        let there = cache.join("builds").join(key).is_dir();
        assert_eq!(there, cache.join("runtime").join(key).is_dir(), "{key}");
        there
    }

    #[test]
    fn copies_unused_for_two_weeks_go_and_the_running_ones_stays() {
        let cache = cache("unused", &["own", "used", "unlocked"]);
        drop(in_use(&cache, "own"));
        drop(in_use(&cache, "used"));
        let now = SystemTime::now();
        clear(&cache, "own", now + KEPT_FOR - Duration::from_secs(60));
        assert!(kept(&cache, "used") && kept(&cache, "unlocked"));
        clear(&cache, "own", now + KEPT_FOR + Duration::from_secs(60));
        assert!(kept(&cache, "own"));
        assert!(!kept(&cache, "used") && !kept(&cache, "unlocked"));
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn a_copy_that_is_building_stays_however_old() {
        let cache = cache("building", &["own", "building"]);
        let building = in_use(&cache, "building").expect("its lock");
        let later = SystemTime::now() + KEPT_FOR * 2;
        clear(&cache, "own", later);
        assert!(kept(&cache, "building"));
        drop(building);
        // A program another test is starting holds a copy of every open
        // file, this lock's too, until it has begun.
        let gone = (0..500).any(|_| {
            clear(&cache, "own", later);
            let gone = !kept(&cache, "building");
            if !gone {
                std::thread::sleep(Duration::from_millis(20));
            }
            gone
        });
        assert!(gone);
        let _ = std::fs::remove_dir_all(&cache);
    }
}
