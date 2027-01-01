//! axe-core, which knows the rules of WCAG a machine can check, for `jadpo
//! pages check` (area 22, "Checking your own pages"; chunk PG19).
//!
//! It is MPL-2.0, so no `jadpo` carries it: it is fetched from npm the first
//! time a check needs it, used only when the archive is the one named here,
//! and kept in Jadpo's cache folder (`~/.cache/jadpo/tools/`, as
//! [`crate::package_cache::home`] finds it). `AXE` names a copy to use
//! instead.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use jadpo_diag::{Diagnostic, rule};
use jadpo_term::Environment;
use sha2::Digest as _;

/// The variable that names a copy to use.
pub(crate) const VARIABLE: &str = "AXE";
/// The release, and the archive npm has of it: `jadpo-cli`'s
/// tests/page_quality/check.mjs names the same one.
pub(crate) const VERSION: &str = "4.14.1";
const SHA512: &str =
    "FHfa+lmNjQZfJz1q8wKqIDwC6DExcHt/pkjNQb09a3NPjCKg2rhu5qb2S4r76ASyFNNtuFooJpZe37OgudVGtQ==";
/// The most an archive, or the script in it, may be.
const MOST: usize = 16 * 1024 * 1024;

/// axe-core's script, and whether it was fetched just now.
pub(crate) struct Axe {
    pub script: String,
    pub fetched: bool,
}

fn unavailable(message: String, reason: String, next: &str) -> Diagnostic {
    Diagnostic::new(&rule::PAGES_AXE_UNAVAILABLE, message)
        .reason(reason)
        .next(next)
}

/// The copy to check with: the one `AXE` names, the one kept, or npm's.
pub(crate) fn axe(env: &Environment) -> Result<Axe, Box<Diagnostic>> {
    if let Some(named) = env.var(VARIABLE).filter(|named| !named.is_empty()) {
        let script = std::fs::read_to_string(named).map_err(|error| {
            Box::new(unavailable(
                "The copy of axe-core `AXE` names can't be read".to_string(),
                format!("Reading `{named}` failed: {error}."),
                "Set `AXE` to axe-core's `axe.min.js`, or unset it so that Jadpo fetches its own",
            ))
        })?;
        return Ok(Axe {
            script,
            fetched: false,
        });
    }
    let kept = crate::package_cache::home(env).map(|home| {
        home.join("jadpo")
            .join("tools")
            .join(format!("axe-core-{VERSION}.min.js"))
    });
    if let Some(script) = kept
        .as_ref()
        .and_then(|kept| std::fs::read_to_string(kept).ok())
    {
        return Ok(Axe {
            script,
            fetched: false,
        });
    }
    let url = format!("https://registry.npmjs.org/axe-core/-/axe-core-{VERSION}.tgz");
    crate::run::say("Fetching axe-core");
    let script = fetched(&url).map_err(|error| {
        Box::new(unavailable(
            "axe-core couldn't be fetched".to_string(),
            format!(
                "`jadpo pages check` checks accessibility with axe-core {VERSION}, which it fetches once and keeps. Fetching {url} failed: {error}"
            ),
            "Connect to the internet and run it again, or name a copy of `axe.min.js` with the variable `AXE`",
        ))
    })?;
    // One that can't be kept is fetched again the next time.
    if let Some(kept) = kept {
        let _ = keep(&kept, &script);
    }
    Ok(Axe {
        script,
        fetched: true,
    })
}

fn fetched(url: &str) -> Result<String, String> {
    unpacked(&crate::download::get_all(url, MOST)?)
}

/// The script in `archive`, when it is the archive named here.
fn unpacked(archive: &[u8]) -> Result<String, String> {
    let got = jadpo_value::encoding::to_base64(&sha2::Sha512::digest(archive));
    if got != SHA512 {
        return Err(format!(
            "what came has the SHA-512 {got}, not {SHA512}, so it wasn't used."
        ));
    }
    let mut tar = Vec::new();
    crate::toolchain::Gunzip::new(archive)
        .take(MOST as u64)
        .read_to_end(&mut tar)
        .map_err(|error| format!("{error}."))?;
    let script = file_in(&tar, "package/axe.min.js").ok_or("the archive holds no axe.min.js.")?;
    String::from_utf8(script.to_vec()).map_err(|_| "its script isn't text.".to_string())
}

/// The file `name` of the `tar` archive in `bytes`.
fn file_in<'a>(bytes: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let text = |from: &[u8]| {
        let end = from.iter().position(|b| *b == 0).unwrap_or(from.len());
        String::from_utf8_lossy(&from[..end]).trim().to_string()
    };
    let mut at = 0;
    loop {
        let head = bytes.get(at..at + 512)?;
        let size = usize::from_str_radix(&text(&head[124..136]), 8).unwrap_or(0);
        if text(&head[..100]) == name {
            return bytes.get(at + 512..(at + 512).checked_add(size)?);
        }
        at = at.checked_add(512 + size.div_ceil(512) * 512)?;
    }
}

/// Puts a whole file in place, since two checks may fetch it at once.
fn keep(kept: &Path, script: &str) -> std::io::Result<()> {
    if let Some(folder) = kept.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part: PathBuf = kept.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, script)?;
    std::fs::rename(&part, kept).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_that_isnt_the_one_named_is_never_used() {
        let refused = unpacked(b"something else").expect_err("another archive");
        assert!(refused.contains("SHA-512"), "{refused}");
    }

    #[test]
    fn jadpos_own_pages_are_checked_with_the_same_release() {
        let check = include_str!("../tests/page_quality/check.mjs");
        assert!(check.contains(&format!("'{VERSION}'")));
        assert!(check.contains(SHA512));
    }

    #[test]
    fn a_file_is_found_after_another() {
        let entry = |name: &str, held: &[u8]| {
            let mut out = vec![0u8; 512];
            out[..name.len()].copy_from_slice(name.as_bytes());
            out[124..135].copy_from_slice(format!("{:011o}", held.len()).as_bytes());
            out.extend_from_slice(held);
            out.resize(512 + held.len().div_ceil(512) * 512, 0);
            out
        };
        let tar = [entry("package/a", &[1; 600]), entry("package/b", b"held")].concat();
        assert_eq!(file_in(&tar, "package/b"), Some(&b"held"[..]));
        assert_eq!(file_in(&tar, "package/c"), None);
    }
}
