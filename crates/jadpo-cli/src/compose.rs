//! The Compose file `jadpo build` writes beside a native deployable that
//! runs services (area 11, "Services"; area 14, "What `jadpo build`
//! writes"; chunk K11b): `build/target/<deployable>/compose.yaml`, each
//! service exactly as the deployable starts it itself, so an operator who
//! runs containers with Compose starts the same ones, and the deployable
//! finds them running and uses them.
//!
//! Each service is its image pinned by digest, on the deployable's own
//! network, a bridge with no address translation out, its port published
//! on the loopback address at a port the engine picks, never privileged,
//! with no new privileges and none of the machine's disk. It isn't
//! restarted by Compose: the deployable supervises its services.
//!
//! When a service is granted hosts, the egress gateway and its way out are
//! in the file too (chunk K11c), as the deployable starts them: the image
//! `JADPO_GATEWAY_IMAGE` names, else this release's, their commands and
//! the network with a way out. The one thing Compose can't say is a
//! service's DNS, which the deployable points at the gateway by address:
//! a service Compose starts finds its granted names through the gateway's
//! names on the app's network, and other names go unanswered rather than
//! refused.
//!
//! Every value is written as a JSON string, which YAML reads as the same
//! string, so nothing a name holds changes what the file says.

use std::collections::BTreeMap;

use jadpo_host_native::services::{GATEWAY_RELEASED, GatewaySpec};

/// One service, as the file runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service<'a> {
    pub connection: &'a str,
    pub image: &'a str,
    pub port: u16,
    /// The hosts its connection's `outbound:` grants it.
    pub outbound: &'a [String],
}

/// The file's name beside the binary.
pub const FILE: &str = "compose.yaml";

/// The Compose file for deployable `deployable`, whose services are named
/// from `qualified` (`<app>-<deployable>`).
pub fn compose(deployable: &str, qualified: &str, services: &[Service<'_>]) -> String {
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    let network = format!("jadpo-{qualified}");
    let mut out = format!(
        "# Written by `jadpo build` for `{deployable}`: the services it runs beside\n\
         # it, as it starts them itself. Build again rather than edit it.\n\
         name: {}\n\
         services:\n",
        quoted(&network)
    );
    for service in services {
        out.push_str(&format!(
            "  {connection}:\n\
             \x20   image: {image}\n\
             \x20   container_name: {container}\n\
             \x20   labels:\n\
             \x20     dev.jadpo.deployable: {qualified}\n\
             \x20     dev.jadpo.connection: {connection}\n\
             \x20   networks:\n\
             \x20     app:\n\
             \x20       aliases: [{connection}]\n\
             \x20   ports:\n\
             \x20     - {port}\n\
             \x20   privileged: false\n\
             \x20   security_opt: [\"no-new-privileges:true\"]\n\
             \x20   cap_drop: [\"NET_RAW\"]\n\
             \x20   restart: \"no\"\n",
            connection = quoted(service.connection),
            image = quoted(service.image),
            container = quoted(&format!("{network}-{}", service.connection)),
            qualified = quoted(qualified),
            port = quoted(&format!("127.0.0.1::{}", service.port)),
        ));
    }
    let gateway = GatewaySpec {
        image: format!("${{JADPO_GATEWAY_IMAGE:-{GATEWAY_RELEASED}}}"),
        network: network.clone(),
        labels: BTreeMap::new(),
        grants: services
            .iter()
            .filter(|service| !service.outbound.is_empty())
            .map(|service| {
                (
                    format!("{network}-{}", service.connection),
                    service.outbound.to_vec(),
                )
            })
            .collect(),
    };
    let listed = |items: &[String]| {
        items
            .iter()
            .map(|item| quoted(item))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !gateway.grants.is_empty() {
        for (key, container, command, networks, sysctls) in [
            (
                "jadpo-way-out",
                gateway.way_out(),
                gateway.way_out_command(),
                "\x20     egress: {}\n".to_string(),
                "\x20     net.ipv4.ip_forward: \"0\"\n",
            ),
            (
                "jadpo-gateway",
                gateway.gateway(),
                gateway.gateway_command(),
                format!(
                    "\x20     egress: {{}}\n\
                     \x20     app:\n\
                     \x20       aliases: [{}]\n",
                    listed(&gateway.hosts())
                ),
                "\x20     net.ipv4.ip_forward: \"0\"\n\
                 \x20     net.ipv4.ip_unprivileged_port_start: \"0\"\n",
            ),
        ] {
            out.push_str(&format!(
                "  {key}:\n\
                 \x20   image: {image}\n\
                 \x20   container_name: {container}\n\
                 \x20   command: [{command}]\n\
                 \x20   labels:\n\
                 \x20     dev.jadpo.deployable: {qualified}\n\
                 \x20   networks:\n\
                 {networks}\
                 \x20   cap_drop: [\"ALL\"]\n\
                 \x20   read_only: true\n\
                 \x20   sysctls:\n\
                 {sysctls}\
                 \x20   privileged: false\n\
                 \x20   security_opt: [\"no-new-privileges:true\"]\n\
                 \x20   restart: \"no\"\n",
                key = quoted(key),
                image = quoted(&gateway.image),
                container = quoted(&container),
                command = listed(&command),
                qualified = quoted(qualified),
            ));
        }
    }
    out.push_str(&format!(
        "networks:\n\
         \x20 app:\n\
         \x20   name: {}\n\
         \x20   driver: bridge\n\
         \x20   driver_opts:\n\
         \x20     com.docker.network.bridge.enable_ip_masquerade: \"false\"\n\
         \x20   labels:\n\
         \x20     dev.jadpo.deployable: {}\n",
        quoted(&network),
        quoted(qualified)
    ));
    if !gateway.grants.is_empty() {
        out.push_str(&format!(
            "\x20 egress:\n\
             \x20   name: {}\n\
             \x20   driver: bridge\n\
             \x20   labels:\n\
             \x20     dev.jadpo.deployable: {}\n",
            quoted(&gateway.egress()),
            quoted(qualified)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_service_is_written_as_the_deployable_starts_it() {
        let image =
            "acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b";
        let written = compose(
            "app",
            "print-desk-app",
            &[Service {
                connection: "pdfs",
                image,
                port: 3000,
                outbound: &[],
            }],
        );
        assert_eq!(
            written,
            format!(
                "# Written by `jadpo build` for `app`: the services it runs beside\n\
                 # it, as it starts them itself. Build again rather than edit it.\n\
                 name: \"jadpo-print-desk-app\"\n\
                 services:\n\
                 \x20 \"pdfs\":\n\
                 \x20   image: \"{image}\"\n\
                 \x20   container_name: \"jadpo-print-desk-app-pdfs\"\n\
                 \x20   labels:\n\
                 \x20     dev.jadpo.deployable: \"print-desk-app\"\n\
                 \x20     dev.jadpo.connection: \"pdfs\"\n\
                 \x20   networks:\n\
                 \x20     app:\n\
                 \x20       aliases: [\"pdfs\"]\n\
                 \x20   ports:\n\
                 \x20     - \"127.0.0.1::3000\"\n\
                 \x20   privileged: false\n\
                 \x20   security_opt: [\"no-new-privileges:true\"]\n\
                 \x20   cap_drop: [\"NET_RAW\"]\n\
                 \x20   restart: \"no\"\n\
                 networks:\n\
                 \x20 app:\n\
                 \x20   name: \"jadpo-print-desk-app\"\n\
                 \x20   driver: bridge\n\
                 \x20   driver_opts:\n\
                 \x20     com.docker.network.bridge.enable_ip_masquerade: \"false\"\n\
                 \x20   labels:\n\
                 \x20     dev.jadpo.deployable: \"print-desk-app\"\n"
            )
        );
    }

    #[test]
    fn the_gateway_is_written_when_a_service_is_granted_hosts() {
        let image =
            "acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b";
        let granted = ["fonts.example.com".to_string()];
        let written = compose(
            "app",
            "print-desk-app",
            &[Service {
                connection: "pdfs",
                image,
                port: 3000,
                outbound: &granted,
            }],
        );
        let gateway = format!("${{JADPO_GATEWAY_IMAGE:-{GATEWAY_RELEASED}}}");
        let start = written.find("  \"jadpo-way-out\":").expect("the way out");
        let end = written.find("networks:\n  app:").expect("the networks");
        assert_eq!(
            &written[start..end],
            format!(
                "  \"jadpo-way-out\":\n\
                 \x20   image: \"{gateway}\"\n\
                 \x20   container_name: \"jadpo-print-desk-app--way-out\"\n\
                 \x20   command: [\"--from\", \"jadpo-print-desk-app--gateway\", \"jadpo-print-desk-app-pdfs=fonts.example.com\"]\n\
                 \x20   labels:\n\
                 \x20     dev.jadpo.deployable: \"print-desk-app\"\n\
                 \x20   networks:\n\
                 \x20     egress: {{}}\n\
                 \x20   cap_drop: [\"ALL\"]\n\
                 \x20   read_only: true\n\
                 \x20   sysctls:\n\
                 \x20     net.ipv4.ip_forward: \"0\"\n\
                 \x20   privileged: false\n\
                 \x20   security_opt: [\"no-new-privileges:true\"]\n\
                 \x20   restart: \"no\"\n\
                 \x20 \"jadpo-gateway\":\n\
                 \x20   image: \"{gateway}\"\n\
                 \x20   container_name: \"jadpo-print-desk-app--gateway\"\n\
                 \x20   command: [\"--through\", \"jadpo-print-desk-app--way-out\", \"jadpo-print-desk-app-pdfs=fonts.example.com\"]\n\
                 \x20   labels:\n\
                 \x20     dev.jadpo.deployable: \"print-desk-app\"\n\
                 \x20   networks:\n\
                 \x20     egress: {{}}\n\
                 \x20     app:\n\
                 \x20       aliases: [\"fonts.example.com\"]\n\
                 \x20   cap_drop: [\"ALL\"]\n\
                 \x20   read_only: true\n\
                 \x20   sysctls:\n\
                 \x20     net.ipv4.ip_forward: \"0\"\n\
                 \x20     net.ipv4.ip_unprivileged_port_start: \"0\"\n\
                 \x20   privileged: false\n\
                 \x20   security_opt: [\"no-new-privileges:true\"]\n\
                 \x20   restart: \"no\"\n"
            )
        );
        assert!(written.ends_with(
            "\x20 egress:\n\
             \x20   name: \"jadpo-print-desk-app--egress\"\n\
             \x20   driver: bridge\n\
             \x20   labels:\n\
             \x20     dev.jadpo.deployable: \"print-desk-app\"\n"
        ));
    }
}
