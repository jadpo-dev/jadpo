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
//! Every value is written as a JSON string, which YAML reads as the same
//! string, so nothing a name holds changes what the file says.

/// One service, as the file runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service<'a> {
    pub connection: &'a str,
    pub image: &'a str,
    pub port: u16,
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
             \x20   restart: \"no\"\n",
            connection = quoted(service.connection),
            image = quoted(service.image),
            container = quoted(&format!("{network}-{}", service.connection)),
            qualified = quoted(qualified),
            port = quoted(&format!("127.0.0.1::{}", service.port)),
        ));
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
}
