//! Services run by Jadpo (area 11, "Running a service in a container" and
//! "Services"; chunk K11): what a package's `runs:` says, read the same
//! way by `jadpo check`, the plan and the engine client.
//!
//! A service's image is pinned by its digest, `<name>[:<tag>]@sha256:<64
//! hex digits>`, so the package's own digest pins exactly what runs. The
//! hosts it asks for, and a connection grants, are host names alone: no
//! scheme, port, path or wildcard.

/// The service a provider package's `runs:` declares, as a connection to
/// it runs it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ServicePlan {
    /// `image:`, pinned by digest, as written.
    pub image: String,
    /// `port:`, the port it listens on inside its container.
    pub port: u16,
    /// The hosts the connection's `outbound:` grants it, of those its
    /// package asks for.
    #[serde(default)]
    pub outbound: Vec<String>,
}

/// An image reference pinned by digest, in its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedImage {
    /// The repository, with its registry when one is written:
    /// `gotenberg/gotenberg`, `ghcr.io/acme/pdf`.
    pub repository: String,
    /// The tag written beside the digest, `8`, which the digest overrides.
    pub tag: Option<String>,
    /// `sha256:` and 64 lower-case hex digits.
    pub digest: String,
}

/// `image` read as an image pinned by digest; `None` when it isn't one.
pub fn pinned(image: &str) -> Option<PinnedImage> {
    let (name, digest) = image.split_once('@')?;
    let hex = digest.strip_prefix("sha256:")?;
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    // A tag follows the last `:` after the last `/`; a `:` before it is a
    // registry's port.
    let last = name.rfind('/').map_or(0, |at| at + 1);
    let (repository, tag) = match name[last..].rfind(':') {
        Some(at) => (&name[..last + at], Some(name[last + at + 1..].to_string())),
        None => (name, None),
    };
    let fits = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'.' | b'_' | b'-' | b':')
            })
    };
    if !repository.split('/').all(fits) || tag.as_deref().is_some_and(|tag| tag.is_empty()) {
        return None;
    }
    if tag.as_deref().is_some_and(|tag| {
        !tag.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    }) {
        return None;
    }
    Some(PinnedImage {
        repository: repository.to_string(),
        tag,
        digest: digest.to_string(),
    })
}

/// Whether `host` is a host's name alone, as `asks:` and `outbound:` write
/// one: lower-case DNS labels joined by dots, at least two of them, with
/// no scheme, port, path or wildcard, and the last not all digits, so an
/// address isn't taken for a name.
pub fn host_name(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels
            .last()
            .is_some_and(|last| !last.bytes().all(|b| b.is_ascii_digit()))
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b";

    #[test]
    fn an_image_is_pinned_only_by_a_whole_sha256_digest() {
        let image = pinned(&format!("gotenberg/gotenberg:8@{DIGEST}")).expect("pinned");
        assert_eq!(image.repository, "gotenberg/gotenberg");
        assert_eq!(image.tag.as_deref(), Some("8"));
        assert_eq!(image.digest, DIGEST);
        let registry = pinned(&format!("localhost:5000/acme/pdf@{DIGEST}")).expect("pinned");
        assert_eq!(registry.repository, "localhost:5000/acme/pdf");
        assert_eq!(registry.tag, None);
        for unpinned in [
            "gotenberg/gotenberg:8",
            "gotenberg/gotenberg:8@sha256:abc",
            "Gotenberg/gotenberg@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b",
            "gotenberg@sha512:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b",
            "@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b",
        ] {
            assert_eq!(pinned(unpinned), None, "{unpinned}");
        }
    }

    #[test]
    fn a_host_is_a_name_alone() {
        assert!(host_name("fonts.googleapis.com"));
        for not in [
            "localhost",
            "https://fonts.googleapis.com",
            "fonts.googleapis.com:443",
            "*.googleapis.com",
            "fonts.googleapis.com/css",
            "Fonts.googleapis.com",
            "93.184.215.14",
        ] {
            assert!(!host_name(not), "{not}");
        }
    }
}
