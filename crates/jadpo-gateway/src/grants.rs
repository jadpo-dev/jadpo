//! What the gateway lets through: for each service, named by its
//! container, the hosts its connection's `outbound:` grants.

use std::collections::{BTreeMap, BTreeSet};

/// The hosts granted to each service, by its container's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants {
    services: BTreeMap<String, BTreeSet<String>>,
}

impl Grants {
    /// The grants the gateway's arguments give: each `<container>=<host>`
    /// with further hosts after commas, as Jadpo writes them.
    pub fn parse(args: &[String]) -> Result<Grants, String> {
        let mut services: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for arg in args {
            let Some((container, hosts)) = arg.split_once('=') else {
                return Err(format!(
                    "`{arg}` isn't `<container>=<host>[,<host>...]`: each argument names a service's container and the hosts it is granted"
                ));
            };
            if !container_name(container) {
                return Err(format!("`{container}` isn't a container's name"));
            }
            let granted = services.entry(container.to_string()).or_default();
            for host in hosts.split(',') {
                if !host_name(host) {
                    return Err(format!(
                        "`{host}` isn't a host's name: lower-case DNS labels joined by dots, with no scheme, port, path or wildcard"
                    ));
                }
                granted.insert(host.to_string());
            }
        }
        if services.is_empty() {
            return Err(
                "no service is granted any host: name each as `<container>=<host>`".to_string(),
            );
        }
        Ok(Grants { services })
    }

    /// Whether any service is granted `host`.
    pub fn any(&self, host: &str) -> bool {
        self.services.values().any(|hosts| hosts.contains(host))
    }

    /// The containers of the services granted `host`.
    pub fn granted(&self, host: &str) -> impl Iterator<Item = &str> {
        self.services
            .iter()
            .filter(move |(_, hosts)| hosts.contains(host))
            .map(|(container, _)| container.as_str())
    }

    /// Every host granted to any service, once each.
    pub fn hosts(&self) -> BTreeSet<&str> {
        self.services
            .values()
            .flat_map(|hosts| hosts.iter().map(String::as_str))
            .collect()
    }

    /// How many services are granted hosts.
    pub fn services(&self) -> usize {
        self.services.len()
    }
}

/// Whether `host` is a host's name alone, as `outbound:` grants one:
/// lower-case DNS labels joined by dots, at least two of them, the last
/// not all digits, so no address passes for a name. The same rule as
/// `jadpo_std::services::host_name`, which this crate, having no
/// dependencies, can't call.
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

/// Whether `name` is a container's name as the engine takes one.
fn container_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphanumeric())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        && name.len() <= 255
}

/// A name as a request carries it, ready to compare with a grant:
/// lower-case, without a final dot.
pub fn plain(name: &str) -> String {
    name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_string()).collect()
    }

    #[test]
    fn each_service_is_granted_its_own_hosts() {
        let grants = Grants::parse(&args(&[
            "jadpo-desk-1a2b3c4d-pdfs=fonts.example.com,cdn.example.com",
            "jadpo-desk-1a2b3c4d-scans=updates.example.org",
        ]))
        .expect("grants");
        assert_eq!(grants.services(), 2);
        assert!(grants.any("cdn.example.com"));
        assert!(!grants.any("example.com"));
        assert_eq!(
            grants.granted("updates.example.org").collect::<Vec<_>>(),
            ["jadpo-desk-1a2b3c4d-scans"]
        );
        assert_eq!(
            grants.hosts().into_iter().collect::<Vec<_>>(),
            [
                "cdn.example.com",
                "fonts.example.com",
                "updates.example.org"
            ]
        );
    }

    #[test]
    fn a_grant_is_a_host_name_alone() {
        for wrong in [
            "jadpo-desk-pdfs",
            "jadpo-desk-pdfs=",
            "jadpo-desk-pdfs=*.example.com",
            "jadpo-desk-pdfs=example.com:443",
            "jadpo-desk-pdfs=Example.com",
            "jadpo-desk-pdfs=localhost",
            "jadpo-desk-pdfs=93.184.215.14",
            "/pdfs=example.com",
        ] {
            assert!(Grants::parse(&args(&[wrong])).is_err(), "{wrong}");
        }
        assert!(Grants::parse(&[]).is_err());
    }

    #[test]
    fn a_requested_name_is_compared_lower_case_without_its_final_dot() {
        assert_eq!(plain("Fonts.Example.COM."), "fonts.example.com");
    }
}
