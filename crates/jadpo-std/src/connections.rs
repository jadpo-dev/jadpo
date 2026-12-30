//! The connections table (area 11, "Connecting in `app.jadpo`"; chunk
//! 8.1d): every connection `application { connections: }` declares, once,
//! in name order, each with its driver, the settings that driver is built
//! from and the targets it runs on. A connection's number is its place
//! here: a provider operation's plan names its connection by it, and the
//! credentials a program starts with are kept by it.
//!
//! The parts of the plan that use a connection keep what is their own:
//! `ai:` how it fills `ai` (an [`crate::ai::AiPlan`]), `receiving:` how a
//! queue's messages become events (a [`crate::receiving::QueuePlan`]),
//! `email:` which connection sends the mail; each names its connection,
//! and the table is where its driver is. `jadpo-drivers`' factory builds
//! each connection's driver from it, and `jadpo check` will refuse a
//! deployable whose target a connection's driver doesn't run on (area 11,
//! question 24; roadmap 8.1o2).

use serde::Serialize;

use crate::ai::AiUrl;
use crate::email::SmtpHost;
use crate::provider::{Address, ConnectionPlan};
use crate::receiving::CloudflareQueue;

/// What a deployable runs on (area 14): it decides which drivers it can
/// build, the source of a request's client address an application that
/// declares none takes, and which sources are accepted at all (area 10,
/// "Client addresses").
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Target {
    /// A native process, or `jadpo dev`: the connection's own address
    /// unless the application says otherwise.
    Native,
    /// Cloudflare Workers: there is no connection address, and only
    /// `CF-Connecting-IP` is accepted.
    Workers,
}

impl Target {
    /// How a report names it: `native`, `workers`.
    pub fn name(self) -> &'static str {
        match self {
            Target::Native => "native",
            Target::Workers => "workers",
        }
    }
}

/// Every target, in order.
pub const EVERY_TARGET: [Target; 2] = [Target::Native, Target::Workers];

/// One connection in `connections:`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Connection {
    /// Its name in `connections:`, `couriers`.
    pub name: String,
    /// Its driver and the settings it is built from.
    pub driver: ConnectionDriver,
    /// The targets its driver runs on (area 11, "Targets"), in order.
    pub targets: Vec<Target>,
}

impl Connection {
    /// `name` with `driver`, running on the targets that driver runs on.
    pub fn new(name: impl Into<String>, driver: ConnectionDriver) -> Connection {
        let targets = driver.targets();
        Connection {
            name: name.into(),
            driver,
            targets,
        }
    }

    /// Whether its driver runs on `target`.
    pub fn runs_on(&self, target: Target) -> bool {
        self.targets.contains(&target)
    }
}

/// The name of the Worker's D1 binding a `Driver.d1` connection is reached
/// through (area 14, "The Wrangler file"; chunk Q20): its name in capitals,
/// `MAIN` for `main`.
pub fn d1_binding(connection: &str) -> String {
    connection.to_ascii_uppercase()
}

/// A connection's driver (area 11, "Capabilities"): a built-in one,
/// `driver: Driver.x`, or the package driver, `package: X.vN`, each with
/// the settings it is built from, settings by their numbers in the plan's
/// settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum ConnectionDriver {
    /// `Driver.postgres`, a store (area 5): its address, the `url:`
    /// setting numbered here; `None` for one that names none, as the
    /// `main` a project with no database connection is given, which only
    /// development and tests give a database. `tls` is how it is secured
    /// (area 5, "PostgreSQL over TLS"; chunk 8.1n).
    Postgres { url: Option<u32>, tls: DatabaseTls },
    /// `Driver.d1`, a store on Cloudflare's D1, SQLite (area 5, "Actions
    /// on D1"; chunk Q20): the Worker's D1 binding named after the
    /// connection ([`d1_binding`]), and the store's tables as the driver
    /// reads them. It takes no setting.
    D1 { tables: crate::sqlite::Tables },
    /// `Driver.redis`, a cache and a store rate limits are counted in
    /// (area 16): its `url:` setting.
    Redis { url: Option<u32> },
    /// `Driver.memory`, a cache kept in each server's own memory (area 16,
    /// "`Driver.memory`"; chunk Q9): native only, since a Worker keeps no
    /// memory between requests.
    Memory,
    /// `Driver.disk`, a store of files on the server's own disk (area 16,
    /// "The disk driver"): the folder `path:` names, and the free space,
    /// in millionths of the disk, below which a put answers
    /// `storage_full` (`free_space_floor:`, 5% when it gives none).
    Disk { path: Option<String>, floor: u32 },
    /// `Driver.s3`, a store of files on any S3-compatible service (area
    /// 16, "The S3 driver").
    S3(Box<S3Bucket>),
    /// `Driver.smtp`, the `email` capability's built-in driver (area 16,
    /// "Email"; chunk 7.3).
    Smtp(SmtpServer),
    /// `Driver.openai_compatible { url: }`, which fills `ai` for a server
    /// that speaks OpenAI's API (area 21; chunk 5.5v3): the address its
    /// API is under.
    OpenAiCompatible { url: AiUrl },
    /// `Driver.cloudflare_queues`, a queue whose batches Cloudflare pushes
    /// to the app's consumer on Workers (area 11, "Queues"; chunk 7.7c2).
    CloudflareQueues(CloudflareQueue),
    /// `Driver.cloudflare_queues` naming a queue the app publishes to
    /// (area 12, "Publishing events outward"; chunk J5): the Worker's
    /// producer binding that sends to it.
    CloudflareQueueProducer(crate::publishing::QueueProducer),
    /// `Driver.cloudflare_rate_limits`, Cloudflare's rate-limiting binding,
    /// a store `rate_limits:` counts route rate limits in on Workers (area
    /// 16, "Rate limits"; chunk 8.2m2): the first of the namespaces its
    /// bindings are numbered from, `namespace:`.
    CloudflareRateLimits { namespace: u32 },
    /// A provider package (area 11, "Calling"): the package driver, JSON
    /// over HTTP, and how each call through it is made.
    Package(Box<ConnectionPlan>),
    /// `Driver.webhook`, the `publishing` capability's driver (area 12,
    /// "Where events travel"): the address each chosen event is posted to
    /// and the secret it is signed with.
    Webhook(crate::publishing::WebhookTarget),
    /// `Driver.kafka`, a topic read through a consumer group and published
    /// to (area 11, "The Kafka driver"; chunk L2g): native only, since a
    /// Worker's isolate can't stay in a group between invocations.
    Kafka(Box<crate::kafka::KafkaPlan>),
    /// `Driver.matter`, the fabric of Matter devices the app controls
    /// (area 11, "Matter devices"; chunk MT1): native only, since a Worker
    /// can't reach the devices' network or keep a session with one.
    Matter(Box<crate::matter::MatterPlan>),
    /// `Driver.websocket`, a socket the app holds open to a device or
    /// another server, received as a queue and published to (area 11, "The
    /// WebSocket driver"; chunk WS4): native only, since a Worker's isolate
    /// can't hold a socket between invocations or reach a private network.
    WebSocket(Box<crate::websocket::WebSocketPlan>),
    /// `Driver.mqtt`, an MQTT broker whose topic filters are received as
    /// queues and whose topics events are published to (area 11, "The
    /// MQTT driver"; chunk WS5): native only, since a Worker's isolate
    /// can't hold a session between invocations.
    Mqtt(Box<crate::mqtt::MqttPlan>),
}

impl ConnectionDriver {
    /// The targets it runs on (area 11, "Targets"): a package that calls
    /// an HTTP API, and every network driver, everywhere; the disk and a
    /// service Jadpo runs beside the deployable (`runs:`) only natively;
    /// Cloudflare's queues and rate-limiting binding only on Workers.
    pub fn targets(&self) -> Vec<Target> {
        match self {
            ConnectionDriver::Disk { .. }
            | ConnectionDriver::Memory
            | ConnectionDriver::Kafka(_)
            | ConnectionDriver::WebSocket(_)
            | ConnectionDriver::Mqtt(_)
            | ConnectionDriver::Matter(_) => vec![Target::Native],
            ConnectionDriver::CloudflareQueues(_)
            | ConnectionDriver::CloudflareQueueProducer(_)
            | ConnectionDriver::CloudflareRateLimits { .. } => vec![Target::Workers],
            // A Worker's binding in a deployable, which `jadpo check`
            // refuses natively; natively, `jadpo dev` and tests run it on
            // workerd's local D1, which their hosts give (chunk Q20).
            ConnectionDriver::D1 { .. } => EVERY_TARGET.to_vec(),
            ConnectionDriver::Package(plan)
                if matches!(plan.address, Address::Service | Address::Unknown) =>
            {
                vec![Target::Native]
            }
            ConnectionDriver::Postgres { .. }
            | ConnectionDriver::Redis { .. }
            | ConnectionDriver::S3(_)
            | ConnectionDriver::Smtp(_)
            | ConnectionDriver::OpenAiCompatible { .. }
            | ConnectionDriver::Webhook(_)
            | ConnectionDriver::Package(_) => EVERY_TARGET.to_vec(),
        }
    }

    /// How `app.jadpo` names it: `Driver.smtp`, or `package` for the
    /// package driver.
    pub fn name(&self) -> &'static str {
        match self {
            ConnectionDriver::Postgres { .. } => "Driver.postgres",
            ConnectionDriver::D1 { .. } => "Driver.d1",
            ConnectionDriver::Redis { .. } => "Driver.redis",
            ConnectionDriver::Memory => "Driver.memory",
            ConnectionDriver::Disk { .. } => "Driver.disk",
            ConnectionDriver::S3(_) => "Driver.s3",
            ConnectionDriver::Smtp(_) => "Driver.smtp",
            ConnectionDriver::OpenAiCompatible { .. } => "Driver.openai_compatible",
            ConnectionDriver::CloudflareQueues(_)
            | ConnectionDriver::CloudflareQueueProducer(_) => "Driver.cloudflare_queues",
            ConnectionDriver::CloudflareRateLimits { .. } => "Driver.cloudflare_rate_limits",
            ConnectionDriver::Webhook(_) => "Driver.webhook",
            ConnectionDriver::Kafka(_) => "Driver.kafka",
            ConnectionDriver::Matter(_) => "Driver.matter",
            ConnectionDriver::WebSocket(_) => "Driver.websocket",
            ConnectionDriver::Mqtt(_) => "Driver.mqtt",
            ConnectionDriver::Package(_) => "package",
        }
    }

    /// The settings it is built from, by number: what a host reads before
    /// it builds the driver.
    pub fn settings(&self) -> Vec<u32> {
        match self {
            ConnectionDriver::Postgres { url, tls } => {
                let authority = match tls {
                    DatabaseTls::Authority(at) => Some(*at),
                    DatabaseTls::Roots | DatabaseTls::Off => None,
                };
                [*url, authority].into_iter().flatten().collect()
            }
            ConnectionDriver::Redis { url } => url.iter().copied().collect(),
            ConnectionDriver::S3(bucket) => [
                bucket.host.setting(),
                bucket.region.setting(),
                bucket.bucket.setting(),
                Some(bucket.key_id),
                Some(bucket.secret),
            ]
            .into_iter()
            .flatten()
            .collect(),
            ConnectionDriver::Smtp(server) => {
                let host = match server.host {
                    SmtpHost::Setting(at) => Some(at),
                    SmtpHost::Written(_) => None,
                };
                [host, server.username, server.password]
                    .into_iter()
                    .flatten()
                    .collect()
            }
            ConnectionDriver::OpenAiCompatible { url } => match url {
                AiUrl::Setting(at) => vec![*at],
                AiUrl::Written(_) => Vec::new(),
            },
            ConnectionDriver::Webhook(target) => target
                .url
                .setting()
                .into_iter()
                .chain([target.secret])
                .collect(),
            ConnectionDriver::Kafka(plan) => plan.settings(),
            ConnectionDriver::Matter(plan) => plan.settings(),
            ConnectionDriver::WebSocket(plan) => plan.settings(),
            ConnectionDriver::Mqtt(plan) => plan.settings(),
            ConnectionDriver::Disk { .. }
            | ConnectionDriver::D1 { .. }
            | ConnectionDriver::Memory
            | ConnectionDriver::CloudflareQueues(_)
            | ConnectionDriver::CloudflareQueueProducer(_)
            | ConnectionDriver::CloudflareRateLimits { .. } => Vec::new(),
            ConnectionDriver::Package(plan) => {
                let credential = plan
                    .credential
                    .map(|credential| credential.source.settings())
                    .unwrap_or_default();
                plan.address_settings()
                    .into_iter()
                    .chain(credential)
                    .collect()
            }
        }
    }
}

/// How a connection with `driver: Driver.postgres` is secured (area 5,
/// "PostgreSQL over TLS"; chunk 8.1n).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum DatabaseTls {
    /// TLS, the server's certificate checked against the host's roots
    /// (Mozilla's, compiled in), but to this machine, which is reached
    /// without it: what a connection gets unless it says otherwise.
    #[default]
    Roots,
    /// TLS everywhere but a Unix socket, the server's certificate checked
    /// against only the authority in the `Certificate` setting (area 19)
    /// numbered here: `authority: config.<name>`.
    Authority(u32),
    /// No TLS anywhere: `tls: false`, which the network report lists.
    Off,
}

/// One of a connection's settings that is either written out or read
/// from a setting, by its number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Said {
    Written(String),
    Setting(u32),
}

impl Said {
    /// The setting it reads, when it reads one.
    pub fn setting(&self) -> Option<u32> {
        match self {
            Said::Setting(at) => Some(*at),
            Said::Written(_) => None,
        }
    }
}

/// The bucket a connection with `driver: Driver.s3` keeps its files in
/// (area 16, "The S3 driver"): the service's address, its region and the
/// bucket's name, each written or read from a setting, and the key id and
/// secret access key of `credential: { key_id: secret: }` by their
/// settings' numbers, the secret one never read by code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct S3Bucket {
    pub host: Said,
    pub region: Said,
    pub bucket: Said,
    pub key_id: u32,
    pub secret: u32,
}

/// The server a connection with `driver: Driver.smtp` reaches (area 11's
/// settings, chosen in chunk 7.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SmtpServer {
    /// The server's name: `host:`.
    pub host: SmtpHost,
    /// `port:`, [`crate::email::SMTP_PORT`] when it gives none.
    pub port: u16,
    /// `credential: { username: password: }`, by their settings' numbers.
    pub username: Option<u32>,
    pub password: Option<u32>,
}

/// The connection called `name` in `table`, with its number.
pub fn named<'a>(table: &'a [Connection], name: &str) -> Option<(u32, &'a Connection)> {
    let at = table
        .iter()
        .position(|connection| connection.name == name)?;
    Some((u32::try_from(at).ok()?, table.get(at)?))
}

/// How a call through the provider connection numbered `at` is made:
/// `None` when it isn't a package's.
pub fn package(table: &[Connection], at: u32) -> Option<&ConnectionPlan> {
    match &table.get(at as usize)?.driver {
        ConnectionDriver::Package(plan) => Some(plan),
        _ => None,
    }
}

/// The provider package connections in `table`, each with its number.
pub fn packages(table: &[Connection]) -> impl Iterator<Item = (u32, &str, &ConnectionPlan)> {
    table
        .iter()
        .enumerate()
        .filter_map(|(at, connection)| match &connection.driver {
            ConnectionDriver::Package(plan) => Some((
                u32::try_from(at).ok()?,
                connection.name.as_str(),
                plan.as_ref(),
            )),
            _ => None,
        })
}

/// The connections in `table` that may publish events outward (area 12,
/// "Where events travel"): every `Driver.webhook`, `Driver.kafka`,
/// `Driver.websocket` and `Driver.mqtt` connection, and every queue on
/// Cloudflare Queues the app publishes to (chunk J5), by name.
pub fn publishers(table: &[Connection]) -> impl Iterator<Item = &str> {
    table
        .iter()
        .filter(|connection| {
            matches!(
                connection.driver,
                ConnectionDriver::Webhook(_)
                    | ConnectionDriver::Kafka(_)
                    | ConnectionDriver::WebSocket(_)
                    | ConnectionDriver::Mqtt(_)
                    | ConnectionDriver::CloudflareQueueProducer(_)
            )
        })
        .map(|connection| connection.name.as_str())
}

/// The `Driver.websocket` connections in `table`, by name: each a socket
/// one server of a deployable holds open (chunk WS4).
pub fn sockets(table: &[Connection]) -> impl Iterator<Item = &str> {
    table
        .iter()
        .filter(|connection| matches!(connection.driver, ConnectionDriver::WebSocket(_)))
        .map(|connection| connection.name.as_str())
}

/// The `Driver.mqtt` connections in `table`, by name: each a broker
/// whose session one server of a deployable holds (chunk WS5).
pub fn brokers(table: &[Connection]) -> impl Iterator<Item = &str> {
    table
        .iter()
        .filter(|connection| matches!(connection.driver, ConnectionDriver::Mqtt(_)))
        .map(|connection| connection.name.as_str())
}

/// The queues on Cloudflare Queues the app publishes to (chunk J5): each
/// a producer in a Worker's Wrangler file.
pub fn queue_producers(
    table: &[Connection],
) -> impl Iterator<Item = &crate::publishing::QueueProducer> {
    table
        .iter()
        .filter_map(|connection| match &connection.driver {
            ConnectionDriver::CloudflareQueueProducer(producer) => Some(producer),
            _ => None,
        })
}

/// The Matter connection in `table`, by name, and its plan (area 11,
/// "Matter devices"; chunk MT1): an app has at most one.
pub fn matter_plan(table: &[Connection]) -> Option<(&str, &crate::matter::MatterPlan)> {
    table
        .iter()
        .find_map(|connection| match &connection.driver {
            ConnectionDriver::Matter(plan) => Some((connection.name.as_str(), plan.as_ref())),
            _ => None,
        })
}

/// The Matter connection in `table`, by name.
pub fn matter(table: &[Connection]) -> Option<&str> {
    matter_plan(table).map(|(name, _)| name)
}

/// Whether the Matter connection in `table` names a Thread radio of
/// Jadpo's own (`thread: { radio: }`, chunk MT12), which a server needs
/// OpenThread built in for.
pub fn radio(table: &[Connection]) -> bool {
    matter_plan(table)
        .and_then(|(_, plan)| plan.thread.as_ref())
        .is_some_and(|thread| thread.radio.is_some())
}

/// The Matter connection in `table`, by name, where it makes Jadpo its
/// Thread network's border router (`thread: { border_router: true }`,
/// chunk MT16).
pub fn border_router(table: &[Connection]) -> Option<&str> {
    let (name, plan) = matter_plan(table)?;
    let thread = plan.thread.as_ref()?;
    thread.border_router.then_some(name)
}

/// The Redis connections in `table`, by name: what a test's host and
/// `jadpo dev` keep an entity in Redis in memory for (area 5, "Entities in
/// Redis"; chunk Q10).
pub fn redis(table: &[Connection]) -> impl Iterator<Item = &str> {
    table
        .iter()
        .filter(|connection| matches!(connection.driver, ConnectionDriver::Redis { .. }))
        .map(|connection| connection.name.as_str())
}

/// The stores of files in `table` (area 16): every `Driver.disk`
/// connection, with the folder its `path:` names and its free-space floor,
/// in millionths of the disk, and every `Driver.s3` connection, with
/// neither.
pub fn files(table: &[Connection]) -> impl Iterator<Item = (&str, Option<&str>, u32)> {
    table
        .iter()
        .filter_map(|connection| match &connection.driver {
            ConnectionDriver::Disk { path, floor } => {
                Some((connection.name.as_str(), path.as_deref(), *floor))
            }
            ConnectionDriver::S3(_) => Some((connection.name.as_str(), None, 0)),
            _ => None,
        })
}

/// The `Driver.smtp` connections in `table`, with their servers.
pub fn smtp(table: &[Connection]) -> impl Iterator<Item = (&str, &SmtpServer)> {
    table
        .iter()
        .filter_map(|connection| match &connection.driver {
            ConnectionDriver::Smtp(server) => Some((connection.name.as_str(), server)),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(address: Address) -> ConnectionDriver {
        ConnectionDriver::Package(Box::new(ConnectionPlan {
            package: "AcmeCouriers.v1".into(),
            address,
            credential: None,
            credential_header: None,
            credential_field: None,
            request_id_header: None,
            trace_context: false,
            headers: Vec::new(),
            protocol: crate::provider::Protocol::JsonHttp,
            aws: None,
            timeout_ms: 10_000,
            retry: crate::provider::RetryPlan::default(),
            idempotency: None,
            error_code: None,
            sandbox: Vec::new(),
            host_fills: Vec::new(),
            max_concurrent: None,
            service: None,
        }))
    }

    /// Each driver says where it runs (area 11, "Targets"): the disk and
    /// a service Jadpo runs only natively, Cloudflare's queues only on
    /// Workers, everything over the network everywhere.
    #[test]
    fn each_driver_lists_the_targets_it_runs_on() {
        let disk = Connection::new(
            "uploads",
            ConnectionDriver::Disk {
                path: None,
                floor: crate::files::DEFAULT_FREE_SPACE_FLOOR,
            },
        );
        assert_eq!(disk.targets, [Target::Native]);
        let queue = Connection::new(
            "warehouse",
            ConnectionDriver::CloudflareQueues(CloudflareQueue {
                queue: "warehouse-events".into(),
                dead_letter_queue: "warehouse-events-dead".into(),
            }),
        );
        assert!(queue.runs_on(Target::Workers) && !queue.runs_on(Target::Native));
        let producer = Connection::new(
            "partner_queue",
            ConnectionDriver::CloudflareQueueProducer(crate::publishing::QueueProducer {
                queue: "parcel-events".into(),
                binding: crate::publishing::producer_binding("partner_queue"),
            }),
        );
        assert!(producer.runs_on(Target::Workers) && !producer.runs_on(Target::Native));
        assert_eq!(producer.driver.name(), "Driver.cloudflare_queues");
        let limits = Connection::new(
            "limits",
            ConnectionDriver::CloudflareRateLimits { namespace: 1001 },
        );
        assert_eq!(limits.targets, [Target::Workers]);
        assert!(limits.driver.settings().is_empty());
        let api = Connection::new("couriers", package(Address::Setting(0)));
        assert_eq!(api.targets, EVERY_TARGET);
        let service = Connection::new("pdfs", package(Address::Service));
        assert_eq!(service.targets, [Target::Native]);
        let mail = Connection::new(
            "mail",
            ConnectionDriver::Smtp(SmtpServer {
                host: SmtpHost::Setting(2),
                port: 587,
                username: Some(3),
                password: Some(4),
            }),
        );
        assert_eq!(mail.targets, EVERY_TARGET);
        assert_eq!(mail.driver.settings(), [2, 3, 4]);
    }

    /// A package connection is built from its address's setting and its
    /// credential's source: its secret, and an AWS key's id beside it
    /// (chunk 10.3f).
    #[test]
    fn a_package_connection_reads_its_credentials_source() {
        use crate::provider::{CredentialPlan, CredentialScheme, CredentialSource};
        let with = |scheme, key_id| {
            let ConnectionDriver::Package(mut plan) = package(Address::Setting(0)) else {
                unreachable!("a package connection");
            };
            plan.credential = Some(CredentialPlan {
                scheme,
                source: CredentialSource::Setting { secret: 2, key_id },
            });
            ConnectionDriver::Package(plan)
        };
        assert_eq!(with(CredentialScheme::Bearer, None).settings(), [0, 2]);
        assert_eq!(
            with(CredentialScheme::AwsSigV4, Some(5)).settings(),
            [0, 2, 5]
        );
        assert_eq!(package(Address::Setting(0)).settings(), [0]);
    }

    #[test]
    fn a_connection_is_found_by_its_name_and_its_number() {
        let table = vec![
            Connection::new("couriers", package(Address::Setting(0))),
            Connection::new(
                "main",
                ConnectionDriver::Postgres {
                    url: Some(1),
                    tls: DatabaseTls::Authority(4),
                },
            ),
            Connection::new(
                "uploads",
                ConnectionDriver::Disk {
                    path: None,
                    floor: crate::files::DEFAULT_FREE_SPACE_FLOOR,
                },
            ),
        ];
        assert_eq!(named(&table, "main").map(|(at, _)| at), Some(1));
        // A database is built from its address and the authority it
        // checks its server against (chunk 8.1n).
        assert_eq!(table[1].driver.settings(), [1, 4]);
        assert!(super::package(&table, 0).is_some() && super::package(&table, 1).is_none());
        assert_eq!(packages(&table).map(|(at, ..)| at).collect::<Vec<_>>(), [0]);
        assert_eq!(
            files(&table).collect::<Vec<_>>(),
            [("uploads", None, crate::files::DEFAULT_FREE_SPACE_FLOOR)]
        );
    }
}
