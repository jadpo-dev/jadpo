//! The driver factory (chunk 8.1d): one place that builds each
//! connection's driver, from the plan's connections table
//! ([`jadpo_std::connections`]) and what the program started with
//! ([`Started`]: the settings each driver is built from, secrets
//! included), over what the host supplies ([`Supplies`]): the transport
//! sockets and TLS come through, HTTP, and a disk.
//!
//! - `Driver.postgres`: [`crate::postgres::Postgres`] at its `url:`'s
//!   address, over the transport; nothing connects until a transaction
//!   begins.
//! - A package and `Driver.openai_compatible`: one package driver
//!   ([`crate::package::JsonHttp`]) over the host's HTTP, shared by every
//!   such connection, since the runtime makes each request from the plan.
//! - `Driver.smtp`: [`crate::smtp::Smtp`] for its server, over the
//!   transport.
//! - `Driver.disk`: what the host's disk gives for its `path:`.
//! - `Driver.webhook`: [`crate::webhook::Webhook`] for its address and
//!   secret, over the host's HTTP and clock.
//! - `Driver.cloudflare_queues`: nothing to build for a queue the app
//!   receives, since Cloudflare pushes its batches to the Workers host's
//!   consumer, which calls no driver; for one it publishes to,
//!   [`crate::cloudflare_queues::Producer`] over the Worker's producer
//!   binding, which the Workers host gives (chunk J5).
//! - `Driver.cloudflare_rate_limits`: nothing to build, since the Workers
//!   host counts rate limits in the Worker's bindings itself (chunk 8.2m2).
//! - `Driver.redis`: [`crate::redis::Redis`] at its `url:`'s address, over
//!   the transport, which a host counts rate limits in
//!   ([`Drivers::counting_store`]; chunk Q8) and keeps caches in
//!   ([`Drivers::cache`]; chunk Q9); nothing connects until it is first
//!   asked.
//! - `Driver.kafka`: [`crate::kafka::Kafka`] for its brokers, topic and
//!   group, over the transport, natively (chunk L2g): the `publishing`
//!   capability's driver, and the consumer a host reads its topic through
//!   ([`Drivers::consumer`]); nothing connects until it is first asked.
//! - `Driver.websocket`: [`crate::websocket::WebSocket`] for its address,
//!   over the transport, natively (chunk WS4): the `publishing`
//!   capability's driver, and the socket a host holds open
//!   ([`Drivers::socket`]), whose state every worker of a server shares
//!   ([`Supplies::with_sockets`]); nothing connects until the holder first
//!   asks what the device says.
//! - `Driver.mqtt`: [`crate::mqtt::Mqtt`] for its broker, over the
//!   transport, natively (chunk WS5): the `publishing` capability's
//!   driver, and the session a host holds ([`Drivers::broker`]), whose
//!   state every worker of a server shares ([`Supplies::with_brokers`]);
//!   nothing connects until the holder first asks what the broker says.
//! - `Driver.memory`: this process's memory for the connection, a cache
//!   every worker of a server shares
//!   ([`jadpo_runtime::caches::MemoryCache::process`]; chunk Q9).
//!
//! A connection whose driver doesn't run on the host's target, or that the
//! host or the program's settings can't build, is kept as [`Unbuilt`] with
//! why, for whoever starts the program to report; asking for its driver
//! then finds none, which the runtime answers `misconfigured`. `jadpo dev`
//! and `jadpo test` put their fakes in front of what it builds
//! (`capability::Faked`), so nothing they reach leaves the machine.

use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use jadpo_runtime::Started;
use jadpo_runtime::capability::Capability;
use jadpo_runtime::ratelimit::CountingStore;
use jadpo_std::connections::{Connection, ConnectionDriver, Target};

use crate::Transport;

/// A host's disk, which keeps a store of files (area 16, "The disk
/// driver"): natively the server's own, under each connection's `path:`
/// or `jadpo dev`'s folder.
pub trait Disk {
    /// The driver of store of files `connection`, kept under `path` with
    /// `floor` millionths of the disk kept free; why not, never a secret,
    /// when this disk can't keep it there.
    fn store(
        &self,
        connection: &str,
        path: Option<&str>,
        floor: u32,
    ) -> Result<Rc<dyn Capability>, String>;
}

/// What a host supplies the drivers it builds: the target it runs on, the
/// transport sockets and TLS come through, HTTP for the package driver,
/// and a disk. A part it leaves out leaves every driver over it unbuilt.
#[derive(Clone)]
pub struct Supplies {
    pub target: Target,
    pub transport: Option<Rc<dyn Transport>>,
    /// The most connections one piece of the program's work has open at
    /// once, in all its PostgreSQL stores (`jadpo_runtime::serve::at_once`;
    /// chunk 9.8a); `None` where nobody said, for work that has one.
    #[cfg(feature = "postgres")]
    pub at_once: Option<usize>,
    /// What every PostgreSQL store draws its connections from: a native
    /// worker's part of its server's total (chunk 9.8). Without it each has
    /// its own.
    #[cfg(feature = "postgres")]
    pub share: Option<crate::postgres::Share>,
    #[cfg(feature = "package")]
    pub fetch: Option<Rc<dyn crate::package::Fetch>>,
    pub disk: Option<Rc<dyn Disk>>,
    /// HTTP under the runtime's own guard, HTTPS only to public addresses
    /// with no redirect followed: what the addresses customers register
    /// for outgoing webhooks are reached through (area 16; chunk C1b).
    /// Only a deployable's host gives it; `jadpo dev` and a test log or
    /// catch those events instead.
    #[cfg(feature = "package")]
    pub outward: Option<Rc<dyn crate::package::Fetch>>,
    /// What a request signed for now reads the time from (the S3 driver).
    #[cfg(feature = "package")]
    pub clock: Option<crate::s3::Clock>,
    /// The Worker's producer bindings, which a queue the app publishes to
    /// is sent to through (chunk J5): only the Workers host gives them.
    #[cfg(feature = "package")]
    pub queues: Option<Rc<dyn crate::cloudflare_queues::QueueSend>>,
    /// Each `Driver.d1` connection's database (chunk Q20): the Worker's
    /// binding on Workers, workerd's local D1 in development and tests.
    #[cfg(feature = "d1")]
    pub d1: Option<Rc<dyn D1Databases>>,
    /// Whether each WebSocket connection's socket is open, which every
    /// worker of a server shares (chunk WS4); each build's own without it.
    #[cfg(feature = "websocket")]
    pub sockets: Option<std::sync::Arc<crate::websocket::SocketStates>>,
    /// Whether each MQTT connection's session is open, which every worker
    /// of a server shares (chunk WS5); each build's own without it.
    #[cfg(feature = "mqtt")]
    pub brokers: Option<std::sync::Arc<crate::mqtt::BrokerStates>>,
}

/// How a host reaches each `Driver.d1` connection's database (chunk Q20).
#[cfg(feature = "d1")]
pub trait D1Databases {
    /// The database of connection `connection`, if the host has one.
    fn database(&self, connection: &str) -> Option<Rc<dyn crate::d1::Client>>;
}

impl fmt::Debug for Supplies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("Supplies");
        out.field("target", &self.target)
            .field("transport", &self.transport.is_some());
        #[cfg(feature = "package")]
        out.field("fetch", &self.fetch.is_some())
            .field("outward", &self.outward.is_some());
        out.field("disk", &self.disk.is_some());
        #[cfg(feature = "package")]
        out.field("clock", &self.clock.is_some())
            .field("queues", &self.queues.is_some());
        #[cfg(feature = "d1")]
        out.field("d1", &self.d1.is_some());
        out.finish()
    }
}

impl Supplies {
    /// Nothing on `target`: every driver unbuilt until a part is given.
    pub fn on(target: Target) -> Supplies {
        Supplies {
            target,
            transport: None,
            #[cfg(feature = "postgres")]
            at_once: None,
            #[cfg(feature = "postgres")]
            share: None,
            #[cfg(feature = "package")]
            fetch: None,
            #[cfg(feature = "package")]
            outward: None,
            disk: None,
            #[cfg(feature = "package")]
            clock: None,
            #[cfg(feature = "package")]
            queues: None,
            #[cfg(feature = "d1")]
            d1: None,
            #[cfg(feature = "websocket")]
            sockets: None,
            #[cfg(feature = "mqtt")]
            brokers: None,
        }
    }

    /// `brokers`, the state of each MQTT connection's session, shared by
    /// every worker of a server (chunk WS5).
    #[cfg(feature = "mqtt")]
    pub fn with_brokers(mut self, brokers: std::sync::Arc<crate::mqtt::BrokerStates>) -> Supplies {
        self.brokers = Some(brokers);
        self
    }

    /// `sockets`, the state of each WebSocket connection's socket, shared
    /// by every worker of a server (chunk WS4).
    #[cfg(feature = "websocket")]
    pub fn with_sockets(
        mut self,
        sockets: std::sync::Arc<crate::websocket::SocketStates>,
    ) -> Supplies {
        self.sockets = Some(sockets);
        self
    }

    /// `d1`, how each D1 connection's database is reached (chunk Q20).
    #[cfg(feature = "d1")]
    pub fn with_d1(mut self, d1: Rc<dyn D1Databases>) -> Supplies {
        self.d1 = Some(d1);
        self
    }

    /// `share`, what its PostgreSQL stores draw their connections from.
    #[cfg(feature = "postgres")]
    pub fn with_share(mut self, share: crate::postgres::Share) -> Supplies {
        self.share = Some(share);
        self
    }

    pub fn with_transport(mut self, transport: Rc<dyn Transport>) -> Supplies {
        self.transport = Some(transport);
        self
    }

    #[cfg(feature = "package")]
    pub fn with_fetch(mut self, fetch: Rc<dyn crate::package::Fetch>) -> Supplies {
        self.fetch = Some(fetch);
        self
    }

    /// `outward`, HTTP under the runtime's own guard.
    #[cfg(feature = "package")]
    pub fn with_outward(mut self, outward: Rc<dyn crate::package::Fetch>) -> Supplies {
        self.outward = Some(outward);
        self
    }

    pub fn with_disk(mut self, disk: Rc<dyn Disk>) -> Supplies {
        self.disk = Some(disk);
        self
    }

    /// `queues`, the Worker's producer bindings (chunk J5).
    #[cfg(feature = "package")]
    pub fn with_queues(mut self, queues: Rc<dyn crate::cloudflare_queues::QueueSend>) -> Supplies {
        self.queues = Some(queues);
        self
    }

    /// The most connections one piece of the program's work has open at
    /// once.
    #[cfg(feature = "postgres")]
    pub fn for_work(mut self, at_once: usize) -> Supplies {
        self.at_once = Some(at_once);
        self
    }

    /// `clock`, milliseconds since 1970, for signing requests.
    #[cfg(feature = "package")]
    pub fn with_clock(mut self, clock: crate::s3::Clock) -> Supplies {
        self.clock = Some(clock);
        self
    }
}

/// Why a connection's driver wasn't built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its driver doesn't run on the host's target (area 11, "Targets").
    NotOnTarget(Target),
    /// The host supplies nothing it is built over: a transport, HTTP or a
    /// disk.
    NotSupplied(&'static str),
    /// This build of the runtime carries no such driver.
    NotInThisBuild,
    /// A setting it is built from has no value: the setting's number, or
    /// `None` for a connection that names none.
    Unset(Option<u32>),
    /// Its settings don't make a driver: why not, never their values.
    Invalid(String),
}

/// A connection whose driver wasn't built, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unbuilt {
    pub connection: String,
    pub driver: &'static str,
    pub why: Why,
}

impl fmt::Display for Unbuilt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unbuilt {
            connection, driver, ..
        } = self;
        match &self.why {
            Why::NotOnTarget(target) => write!(
                f,
                "`{connection}`'s {driver} doesn't run on {}",
                target.name()
            ),
            Why::NotSupplied(what) => write!(
                f,
                "`{connection}`'s {driver} needs {what}, which this host doesn't give"
            ),
            Why::NotInThisBuild => {
                write!(f, "`{connection}`'s {driver} isn't in this build of Jadpo")
            }
            Why::Unset(_) => write!(
                f,
                "`{connection}`'s {driver} reads a setting that has no value"
            ),
            Why::Invalid(why) => write!(f, "`{connection}`'s {driver} can't be built: {why}"),
        }
    }
}

/// As a deployable reports it, on either host (chunk 8.4c).
impl jadpo_runtime::deployable::NotBuilt for Unbuilt {
    fn connection(&self) -> &str {
        &self.connection
    }

    fn driver(&self) -> &str {
        self.driver
    }

    fn unaddressed(&self) -> bool {
        matches!(self.why, Why::Unset(None))
    }
}

/// Every connection's driver a host built ([`Drivers::build`]), by the
/// connection's name, and those it couldn't, with why.
#[derive(Default)]
pub struct Drivers {
    #[cfg(feature = "postgres")]
    databases: BTreeMap<String, crate::postgres::Postgres>,
    /// Each `Driver.d1` connection's store (chunk Q20).
    #[cfg(feature = "d1")]
    d1: BTreeMap<String, crate::d1::D1>,
    #[cfg(feature = "redis")]
    redis: BTreeMap<String, Rc<crate::redis::Redis>>,
    /// Each `Driver.memory` connection's cache, this process's memory
    /// (chunk Q9).
    memory: BTreeMap<String, jadpo_runtime::caches::MemoryCache>,
    /// Each `Driver.kafka` connection that reads its topic as a group's
    /// member (chunk L2g).
    #[cfg(feature = "kafka")]
    kafka: BTreeMap<String, Rc<crate::kafka::Kafka>>,
    /// Each `Driver.websocket` connection's socket (chunk WS4).
    #[cfg(feature = "websocket")]
    sockets: BTreeMap<String, Rc<crate::websocket::WebSocket>>,
    /// Each `Driver.mqtt` connection's session (chunk WS5).
    #[cfg(feature = "mqtt")]
    brokers: BTreeMap<String, Rc<crate::mqtt::Mqtt>>,
    capabilities: BTreeMap<String, Rc<dyn Capability>>,
    unbuilt: Vec<Unbuilt>,
    /// What its stores were told the most connections one piece of work
    /// has open is ([`Supplies::for_work`]).
    at_once: Option<usize>,
}

impl fmt::Debug for Drivers {
    /// The connections' names, never a setting.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("Drivers");
        #[cfg(feature = "postgres")]
        out.field("databases", &self.databases.keys().collect::<Vec<_>>());
        #[cfg(feature = "d1")]
        out.field("d1", &self.d1.keys().collect::<Vec<_>>());
        #[cfg(feature = "redis")]
        out.field("redis", &self.redis.keys().collect::<Vec<_>>());
        out.field("memory", &self.memory.keys().collect::<Vec<_>>());
        #[cfg(feature = "kafka")]
        out.field("kafka", &self.kafka.keys().collect::<Vec<_>>());
        out.field(
            "capabilities",
            &self.capabilities.keys().collect::<Vec<_>>(),
        )
        .field("unbuilt", &self.unbuilt)
        .finish()
    }
}

/// What building one connection's driver gave.
enum Built {
    #[cfg(feature = "postgres")]
    Database(crate::postgres::Postgres),
    #[cfg(feature = "d1")]
    D1(crate::d1::D1),
    #[cfg(feature = "redis")]
    Redis(crate::redis::Redis),
    /// A cache in this process's memory, `Driver.memory` (chunk Q9).
    Memory(jadpo_runtime::caches::MemoryCache),
    Capability(Rc<dyn Capability>),
    /// A Kafka connection: publishing's driver, and a consumer when it
    /// names a group.
    #[cfg(feature = "kafka")]
    Kafka(Rc<crate::kafka::Kafka>),
    /// A WebSocket connection: publishing's driver, and the socket a host
    /// holds.
    #[cfg(feature = "websocket")]
    WebSocket(Rc<crate::websocket::WebSocket>),
    /// An MQTT connection: publishing's driver, and the session a host
    /// holds.
    #[cfg(feature = "mqtt")]
    Mqtt(Rc<crate::mqtt::Mqtt>),
    /// A driver nothing calls: a queue Cloudflare pushes.
    Nothing,
}

impl Drivers {
    /// Each driver of `connections`, the plan's connections table, from
    /// the settings `started` holds, over what `supplies` gives.
    pub fn build(connections: &[Connection], started: &Started, supplies: &Supplies) -> Drivers {
        let mut out = Drivers {
            #[cfg(feature = "postgres")]
            at_once: supplies
                .share
                .as_ref()
                .map(crate::postgres::Share::at_once)
                .or(supplies.at_once),
            ..Drivers::default()
        };
        // One package driver for every connection the runtime makes HTTP
        // requests through.
        #[cfg(feature = "package")]
        let http: Option<Rc<dyn Capability>> = supplies.fetch.as_ref().map(|fetch| {
            Rc::new(crate::package::JsonHttp::new(Rc::clone(fetch))) as Rc<dyn Capability>
        });
        #[cfg(not(feature = "package"))]
        let http: Option<Rc<dyn Capability>> = None;
        // The runtime-owned exception for the addresses customers register
        // (area 16; chunk C1b), over the guarded HTTP alone.
        #[cfg(feature = "package")]
        if let Some(outward) = &supplies.outward {
            out.capabilities.insert(
                jadpo_std::outgoing::CONNECTION.to_string(),
                Rc::new(crate::webhook::Outgoing::new(Rc::clone(outward))),
            );
        }
        for connection in connections {
            let built = if connection.runs_on(supplies.target) {
                build_one(connection, started, supplies, http.as_ref())
            } else {
                Err(Why::NotOnTarget(supplies.target))
            };
            match built {
                #[cfg(feature = "postgres")]
                Ok(Built::Database(database)) => {
                    out.databases.insert(connection.name.clone(), database);
                }
                #[cfg(feature = "d1")]
                Ok(Built::D1(database)) => {
                    out.d1.insert(connection.name.clone(), database);
                }
                #[cfg(feature = "redis")]
                Ok(Built::Redis(store)) => {
                    out.redis.insert(connection.name.clone(), Rc::new(store));
                }
                Ok(Built::Memory(cache)) => {
                    out.memory.insert(connection.name.clone(), cache);
                }
                Ok(Built::Capability(driver)) => {
                    out.capabilities.insert(connection.name.clone(), driver);
                }
                #[cfg(feature = "kafka")]
                Ok(Built::Kafka(driver)) => {
                    out.capabilities.insert(
                        connection.name.clone(),
                        Rc::clone(&driver) as Rc<dyn Capability>,
                    );
                    if driver.consumes() {
                        out.kafka.insert(connection.name.clone(), driver);
                    }
                }
                #[cfg(feature = "websocket")]
                Ok(Built::WebSocket(driver)) => {
                    out.capabilities.insert(
                        connection.name.clone(),
                        Rc::clone(&driver) as Rc<dyn Capability>,
                    );
                    out.sockets.insert(connection.name.clone(), driver);
                }
                #[cfg(feature = "mqtt")]
                Ok(Built::Mqtt(driver)) => {
                    out.capabilities.insert(
                        connection.name.clone(),
                        Rc::clone(&driver) as Rc<dyn Capability>,
                    );
                    out.brokers.insert(connection.name.clone(), driver);
                }
                Ok(Built::Nothing) => {}
                Err(why) => out.unbuilt.push(Unbuilt {
                    connection: connection.name.clone(),
                    driver: connection.driver.name(),
                    why,
                }),
            }
        }
        out
    }

    /// The driver of capability connection `connection`.
    pub fn capability(&self, connection: &str) -> Option<&dyn Capability> {
        self.capabilities.get(connection).map(Rc::as_ref)
    }

    /// The store `connection`, a PostgreSQL database.
    #[cfg(feature = "postgres")]
    pub fn database(&self, connection: &str) -> Option<&crate::postgres::Postgres> {
        self.databases.get(connection)
    }

    /// The store `connection`, a database: PostgreSQL, or D1 (chunk Q20).
    pub fn store(&self, connection: &str) -> Option<&dyn jadpo_runtime::Database> {
        #[cfg(feature = "postgres")]
        if let Some(database) = self.databases.get(connection) {
            return Some(database);
        }
        #[cfg(feature = "d1")]
        if let Some(database) = self.d1.get(connection) {
            return Some(database);
        }
        let _ = connection;
        None
    }

    /// The store `connection`, a Redis connection, that rate limits are
    /// counted in; none without the `redis` feature.
    pub fn counting_store(&self, connection: &str) -> Option<&dyn CountingStore> {
        #[cfg(feature = "redis")]
        return self
            .redis
            .get(connection)
            .map(|store| store.as_ref() as &dyn CountingStore);
        #[cfg(not(feature = "redis"))]
        {
            let _ = connection;
            None
        }
    }

    /// The Redis connection `connection`.
    #[cfg(feature = "redis")]
    pub fn redis(&self, connection: &str) -> Option<&crate::redis::Redis> {
        self.redis.get(connection).map(Rc::as_ref)
    }

    /// `store` as the Redis connection `connection`, in place of what the
    /// factory built for it: a test's.
    #[cfg(feature = "redis")]
    pub fn with_redis(mut self, connection: &str, store: crate::redis::Redis) -> Drivers {
        self.unbuilt
            .retain(|unbuilt| unbuilt.connection != connection);
        self.redis.insert(connection.to_string(), Rc::new(store));
        self
    }

    /// The cache `connection` names (area 5, "Caches"; chunk Q9): a Redis
    /// connection's driver, or this process's memory for `Driver.memory`.
    pub fn cache(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::caches::Cache>> {
        if let Some(cache) = self.memory.get(connection) {
            return Some(Rc::new(cache.clone()));
        }
        #[cfg(feature = "redis")]
        return self
            .redis
            .get(connection)
            .map(|store| Rc::clone(store) as Rc<dyn jadpo_runtime::caches::Cache>);
        #[cfg(not(feature = "redis"))]
        None
    }

    /// The Redis connection `connection` an entity's records are kept in
    /// (area 5, "Entities in Redis"; chunk Q10); none without the `redis`
    /// feature.
    pub fn records(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::redis::Records>> {
        #[cfg(feature = "redis")]
        return self
            .redis
            .get(connection)
            .map(|store| Rc::clone(store) as Rc<dyn jadpo_runtime::redis::Records>);
        #[cfg(not(feature = "redis"))]
        {
            let _ = connection;
            None
        }
    }

    /// The consumer of Kafka connection `connection`, a member of its
    /// group (chunk L2g); none without the `kafka` feature or a `group:`.
    pub fn consumer(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::receiving::Consumer>> {
        #[cfg(feature = "kafka")]
        return self
            .kafka
            .get(connection)
            .map(|driver| Rc::clone(driver) as Rc<dyn jadpo_runtime::receiving::Consumer>);
        #[cfg(not(feature = "kafka"))]
        {
            let _ = connection;
            None
        }
    }

    /// The socket of WebSocket connection `connection` (chunk WS4); none
    /// without the `websocket` feature.
    pub fn socket(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::sockets::Socket>> {
        #[cfg(feature = "websocket")]
        return self
            .sockets
            .get(connection)
            .map(|driver| Rc::clone(driver) as Rc<dyn jadpo_runtime::sockets::Socket>);
        #[cfg(not(feature = "websocket"))]
        {
            let _ = connection;
            None
        }
    }

    /// The session of MQTT connection `connection` (chunk WS5); none
    /// without the `mqtt` feature.
    pub fn broker(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::brokers::Broker>> {
        #[cfg(feature = "mqtt")]
        return self
            .brokers
            .get(connection)
            .map(|driver| Rc::clone(driver) as Rc<dyn jadpo_runtime::brokers::Broker>);
        #[cfg(not(feature = "mqtt"))]
        {
            let _ = connection;
            None
        }
    }

    /// The connections whose drivers weren't built, and why.
    pub fn unbuilt(&self) -> &[Unbuilt] {
        &self.unbuilt
    }

    /// The most connections one piece of the program's work has open at
    /// once, as its stores were told: one where nobody said.
    pub fn at_once(&self) -> usize {
        self.at_once.unwrap_or(1)
    }

    /// Only the drivers of the connections `keep` names: what a tool that
    /// calls through one connection gives its host.
    pub fn keeping(mut self, keep: impl Fn(&str) -> bool) -> Drivers {
        #[cfg(feature = "postgres")]
        self.databases.retain(|name, _| keep(name));
        #[cfg(feature = "d1")]
        self.d1.retain(|name, _| keep(name));
        #[cfg(feature = "redis")]
        self.redis.retain(|name, _| keep(name));
        self.memory.retain(|name, _| keep(name));
        #[cfg(feature = "kafka")]
        self.kafka.retain(|name, _| keep(name));
        self.capabilities.retain(|name, _| keep(name));
        self.unbuilt.retain(|unbuilt| keep(&unbuilt.connection));
        self
    }
}

/// `connection`'s driver, `http` the package driver every HTTP connection
/// shares.
fn build_one(
    connection: &Connection,
    started: &Started,
    supplies: &Supplies,
    http: Option<&Rc<dyn Capability>>,
) -> Result<Built, Why> {
    let text = |at: u32| started.driver_setting(at).ok_or(Why::Unset(Some(at)));
    match &connection.driver {
        ConnectionDriver::Postgres { url, tls } => {
            let url = text(url.ok_or(Why::Unset(None))?)?;
            let authority = match tls {
                jadpo_std::connections::DatabaseTls::Authority(at) => Some(text(*at)?),
                _ => None,
            };
            postgres(url, *tls, authority, supplies)
        }
        ConnectionDriver::D1 { tables } => d1(&connection.name, tables, supplies),
        ConnectionDriver::Redis { url } => redis(text(url.ok_or(Why::Unset(None))?)?, supplies),
        ConnectionDriver::Memory => Ok(Built::Memory(jadpo_runtime::caches::MemoryCache::process(
            &connection.name,
        ))),
        ConnectionDriver::Disk { path, floor } => {
            let disk = supplies.disk.as_ref().ok_or(Why::NotSupplied("a disk"))?;
            disk.store(&connection.name, path.as_deref(), *floor)
                .map(Built::Capability)
                .map_err(Why::Invalid)
        }
        ConnectionDriver::S3(_) if !jadpo_std::parts::FILES => Err(Why::NotInThisBuild),
        ConnectionDriver::S3(bucket) => s3_store(bucket, started, supplies),
        ConnectionDriver::Smtp(server) => {
            let host = match &server.host {
                jadpo_std::email::SmtpHost::Setting(at) => text(*at)?.to_string(),
                jadpo_std::email::SmtpHost::Written(host) => host.clone(),
            };
            let username = server.username.map(text).transpose()?;
            let password = server.password.map(text).transpose()?;
            smtp(host, server.port, username.zip(password), supplies)
        }
        ConnectionDriver::OpenAiCompatible { .. } | ConnectionDriver::Package(_) => http
            .map(|http| Built::Capability(Rc::clone(http)))
            .ok_or(if cfg!(feature = "package") {
                Why::NotSupplied("HTTP")
            } else {
                Why::NotInThisBuild
            }),
        ConnectionDriver::CloudflareQueues(_) | ConnectionDriver::CloudflareRateLimits { .. } => {
            Ok(Built::Nothing)
        }
        ConnectionDriver::CloudflareQueueProducer(producer) => queue_producer(producer, supplies),
        ConnectionDriver::Webhook(target) => webhook(target, started, supplies),
        ConnectionDriver::Kafka(plan) => kafka(plan, started, supplies),
        // The fabric is held by the native host's controller, which reads
        // its setting itself (chunk MT1): no driver here.
        ConnectionDriver::Matter(_) => Ok(Built::Nothing),
        ConnectionDriver::WebSocket(plan) => websocket(&connection.name, plan, started, supplies),
        ConnectionDriver::Mqtt(plan) => mqtt(&connection.name, plan, started, supplies),
    }
}

/// The Kafka driver for a connection's brokers, topic and group, over the
/// transport (chunk L2g).
#[cfg(feature = "kafka")]
fn kafka(
    plan: &jadpo_std::kafka::KafkaPlan,
    started: &Started,
    supplies: &Supplies,
) -> Result<Built, Why> {
    use crate::kafka::{Credential, Security, Settings};
    use jadpo_std::connections::{DatabaseTls, Said};
    let transport = supplies
        .transport
        .as_ref()
        .ok_or(Why::NotSupplied("a transport"))?;
    let text = |at: u32| started.driver_setting(at).ok_or(Why::Unset(Some(at)));
    let said = |value: &Said| -> Result<String, Why> {
        match value {
            Said::Written(text) => Ok(text.clone()),
            Said::Setting(at) => text(*at).map(str::to_string),
        }
    };
    let credential = match &plan.credential {
        Some(credential) => Some(Credential {
            mechanism: credential.mechanism,
            username: said(&credential.username)?,
            password: text(credential.password)?.to_string(),
        }),
        None => None,
    };
    let security = match plan.tls {
        DatabaseTls::Roots => Security::Roots,
        DatabaseTls::Off => Security::Plain,
        DatabaseTls::Authority(at) => Security::Authorities(
            jadpo_std::database_tls::certificates(text(at)?)
                .map_err(|why| Why::Invalid(format!("its `authority:` {why}")))?,
        ),
    };
    let group = plan.group.as_ref().map(said).transpose()?;
    let settings = Settings::new(
        &said(&plan.brokers)?,
        &said(&plan.topic)?,
        group.as_deref(),
        credential,
        security,
    )
    .map_err(Why::Invalid)?;
    Ok(Built::Kafka(Rc::new(crate::kafka::Kafka::new(
        settings,
        Rc::clone(transport),
    ))))
}

#[cfg(not(feature = "kafka"))]
fn kafka(_: &jadpo_std::kafka::KafkaPlan, _: &Started, _: &Supplies) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// The WebSocket driver for connection `connection`'s socket, over the
/// transport (chunk WS4).
#[cfg(feature = "websocket")]
fn websocket(
    connection: &str,
    plan: &jadpo_std::websocket::WebSocketPlan,
    started: &Started,
    supplies: &Supplies,
) -> Result<Built, Why> {
    use crate::websocket::{Credential, Security, Settings, WebSocket};
    use jadpo_std::connections::{DatabaseTls, Said};
    use jadpo_std::websocket::WebSocketCredential;
    let transport = supplies
        .transport
        .as_ref()
        .ok_or(Why::NotSupplied("a transport"))?;
    let text = |at: u32| started.driver_setting(at).ok_or(Why::Unset(Some(at)));
    let said = |value: &Said| -> Result<String, Why> {
        match value {
            Said::Written(text) => Ok(text.clone()),
            Said::Setting(at) => text(*at).map(str::to_string),
        }
    };
    let credential = match &plan.credential {
        Some(WebSocketCredential::Bearer(at)) => Some(Credential::Bearer(text(*at)?.to_string())),
        Some(WebSocketCredential::Basic { username, password }) => Some(Credential::Basic {
            username: said(username)?,
            password: text(*password)?.to_string(),
        }),
        None => None,
    };
    let security = match plan.tls {
        DatabaseTls::Roots => Security::Roots,
        DatabaseTls::Off => Security::Plain,
        DatabaseTls::Authority(at) => Security::Authorities(
            jadpo_std::database_tls::certificates(text(at)?)
                .map_err(|why| Why::Invalid(format!("its `authority:` {why}")))?,
        ),
    };
    let protocol = plan.protocol.as_ref().map(said).transpose()?;
    let settings = Settings::new(
        &said(&plan.address)?,
        plan.private_network,
        security,
        credential,
        protocol,
    )
    .map_err(Why::Invalid)?;
    let states = supplies.sockets.clone().unwrap_or_default();
    Ok(Built::WebSocket(Rc::new(WebSocket::new(
        connection,
        settings,
        Rc::clone(transport),
        states,
    ))))
}

#[cfg(not(feature = "websocket"))]
fn websocket(
    _: &str,
    _: &jadpo_std::websocket::WebSocketPlan,
    _: &Started,
    _: &Supplies,
) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// The MQTT driver for connection `connection`'s session, over the
/// transport (chunk WS5).
#[cfg(feature = "mqtt")]
fn mqtt(
    connection: &str,
    plan: &jadpo_std::mqtt::MqttPlan,
    started: &Started,
    supplies: &Supplies,
) -> Result<Built, Why> {
    use crate::mqtt::{Mqtt, Security, Settings};
    use jadpo_std::connections::{DatabaseTls, Said};
    let transport = supplies
        .transport
        .as_ref()
        .ok_or(Why::NotSupplied("a transport"))?;
    let text = |at: u32| started.driver_setting(at).ok_or(Why::Unset(Some(at)));
    let said = |value: &Said| -> Result<String, Why> {
        match value {
            Said::Written(text) => Ok(text.clone()),
            Said::Setting(at) => text(*at).map(str::to_string),
        }
    };
    let credential = match &plan.credential {
        Some(credential) => Some((
            said(&credential.username)?,
            text(credential.password)?.to_string(),
        )),
        None => None,
    };
    let security = match plan.tls {
        DatabaseTls::Roots => Security::Roots,
        DatabaseTls::Off => Security::Plain,
        DatabaseTls::Authority(at) => Security::Authorities(
            jadpo_std::database_tls::certificates(text(at)?)
                .map_err(|why| Why::Invalid(format!("its `authority:` {why}")))?,
        ),
    };
    let settings = Settings::new(
        &said(&plan.address)?,
        plan.private_network,
        security,
        &said(&plan.client_id)?,
        credential,
        plan.version,
        plan.publishing.clone(),
    )
    .map_err(Why::Invalid)?;
    let states = supplies.brokers.clone().unwrap_or_default();
    Ok(Built::Mqtt(Rc::new(Mqtt::new(
        connection,
        settings,
        Rc::clone(transport),
        states,
    ))))
}

#[cfg(not(feature = "mqtt"))]
fn mqtt(_: &str, _: &jadpo_std::mqtt::MqttPlan, _: &Started, _: &Supplies) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// The D1 store `connection` (chunk Q20), over the database the host
/// gives it.
#[cfg(feature = "d1")]
fn d1(
    connection: &str,
    tables: &jadpo_std::sqlite::Tables,
    supplies: &Supplies,
) -> Result<Built, Why> {
    let databases = supplies.d1.as_ref().ok_or(Why::NotSupplied("D1"))?;
    let client = databases
        .database(connection)
        .ok_or(Why::NotSupplied("its D1 database"))?;
    Ok(Built::D1(crate::d1::D1::new(client, tables.clone())))
}

#[cfg(not(feature = "d1"))]
fn d1(_: &str, _: &jadpo_std::sqlite::Tables, _: &Supplies) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// The producer for a queue the app publishes to, over the Worker's
/// producer bindings (chunk J5).
#[cfg(feature = "package")]
fn queue_producer(
    producer: &jadpo_std::publishing::QueueProducer,
    supplies: &Supplies,
) -> Result<Built, Why> {
    let queues = supplies
        .queues
        .clone()
        .ok_or(Why::NotSupplied("a Worker's queue bindings"))?;
    Ok(Built::Capability(Rc::new(
        crate::cloudflare_queues::Producer::new(queues, &producer.binding),
    )))
}

/// Without the `publishing` drivers in this build there is no producer.
#[cfg(not(feature = "package"))]
fn queue_producer(
    _producer: &jadpo_std::publishing::QueueProducer,
    _supplies: &Supplies,
) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// The webhook driver for a connection's address, over the host's HTTP
/// and clock (area 12, "Where events travel").
#[cfg(feature = "package")]
fn webhook(
    target: &jadpo_std::publishing::WebhookTarget,
    started: &Started,
    supplies: &Supplies,
) -> Result<Built, Why> {
    let fetch = supplies.fetch.clone().ok_or(Why::NotSupplied("HTTP"))?;
    let clock = supplies.clock.clone().ok_or(Why::NotSupplied("a clock"))?;
    let text = |at: u32| started.driver_setting(at).ok_or(Why::Unset(Some(at)));
    let url = match &target.url {
        jadpo_std::connections::Said::Written(url) => url.clone(),
        jadpo_std::connections::Said::Setting(at) => text(*at)?.to_string(),
    };
    let secret = text(target.secret)?;
    crate::webhook::Webhook::new(fetch, clock, &url, secret)
        .map(|hook| Built::Capability(Rc::new(hook)))
        .map_err(Why::Invalid)
}

/// Without HTTP in this build there is no webhook driver.
#[cfg(not(feature = "package"))]
fn webhook(
    _target: &jadpo_std::publishing::WebhookTarget,
    _started: &Started,
    _supplies: &Supplies,
) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// The S3 driver for a connection's bucket, over the host's HTTP.
#[cfg(feature = "package")]
fn s3_store(
    bucket: &jadpo_std::connections::S3Bucket,
    started: &Started,
    supplies: &Supplies,
) -> Result<Built, Why> {
    let fetch = supplies.fetch.clone().ok_or(Why::NotSupplied("HTTP"))?;
    let clock = supplies.clock.clone().ok_or(Why::NotSupplied("a clock"))?;
    let text = |at: u32| started.driver_setting(at).ok_or(Why::Unset(Some(at)));
    let said = |value: &jadpo_std::connections::Said| -> Result<String, Why> {
        match value {
            jadpo_std::connections::Said::Written(text) => Ok(text.clone()),
            jadpo_std::connections::Said::Setting(at) => text(*at).map(str::to_string),
        }
    };
    let host = said(&bucket.host)?;
    let region = said(&bucket.region)?;
    let name = said(&bucket.bucket)?;
    let key_id = text(bucket.key_id)?;
    let secret = text(bucket.secret)?;
    crate::s3::S3Store::new(fetch, clock, (&host, &region, &name), (key_id, secret))
        .map(|store| Built::Capability(Rc::new(store)))
        .map_err(Why::Invalid)
}

/// Without HTTP in this build there is no S3 driver.
#[cfg(not(feature = "package"))]
fn s3_store(
    _bucket: &jadpo_std::connections::S3Bucket,
    _started: &Started,
    _supplies: &Supplies,
) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// A PostgreSQL store at `url`, secured as its connection says (area 5,
/// "PostgreSQL over TLS"; chunk 8.1n): `authority` is the text of the
/// `Certificate` setting `tls` names.
#[cfg(feature = "postgres")]
fn postgres(
    url: &str,
    tls: jadpo_std::connections::DatabaseTls,
    authority: Option<&str>,
    supplies: &Supplies,
) -> Result<Built, Why> {
    use crate::postgres::Security;
    use jadpo_std::connections::DatabaseTls;
    let transport = supplies
        .transport
        .as_ref()
        .ok_or(Why::NotSupplied("a transport"))?;
    let security = match (tls, authority) {
        (DatabaseTls::Roots, _) => Security::Roots,
        (DatabaseTls::Off, _) => Security::Plain,
        (DatabaseTls::Authority(_), authority) => Security::Authorities(
            jadpo_std::database_tls::certificates(authority.unwrap_or_default())
                .map_err(|why| Why::Invalid(format!("its `authority:` {why}")))?,
        ),
    };
    let transport = Rc::clone(transport);
    match (&supplies.share, supplies.at_once) {
        (Some(share), _) => {
            crate::postgres::Postgres::sharing(url, transport, security, share.clone())
        }
        (None, Some(at_once)) => crate::postgres::Postgres::secured(url, transport, security)
            .map(|store| store.for_work(at_once)),
        (None, None) => crate::postgres::Postgres::secured(url, transport, security),
    }
    .map(Built::Database)
    // The driver's message names what is wrong, never the address.
    .map_err(|error| {
        Why::Invalid(match error {
            jadpo_runtime::StoreError::Fault(why) => why,
            _ => "its `url:` isn't a PostgreSQL address".into(),
        })
    })
}

#[cfg(not(feature = "postgres"))]
fn postgres(
    _: &str,
    _: jadpo_std::connections::DatabaseTls,
    _: Option<&str>,
    _: &Supplies,
) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

/// A Redis store at `url` (chunk Q8), over the transport.
#[cfg(feature = "redis")]
fn redis(url: &str, supplies: &Supplies) -> Result<Built, Why> {
    let transport = supplies
        .transport
        .as_ref()
        .ok_or(Why::NotSupplied("a transport"))?;
    crate::redis::Redis::new(url, Rc::clone(transport))
        .map(Built::Redis)
        .map_err(Why::Invalid)
}

#[cfg(not(feature = "redis"))]
fn redis(_: &str, _: &Supplies) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

#[cfg(feature = "smtp")]
fn smtp(
    host: String,
    port: u16,
    signing_in: Option<(&str, &str)>,
    supplies: &Supplies,
) -> Result<Built, Why> {
    let transport = supplies
        .transport
        .as_ref()
        .ok_or(Why::NotSupplied("a transport"))?;
    if host.trim().is_empty() {
        return Err(Why::Invalid("its `host:` is empty".into()));
    }
    let server = crate::smtp::Server::new(host, port);
    let server = match signing_in {
        Some((username, password)) => server.signing_in(username, password),
        None => server,
    };
    Ok(Built::Capability(Rc::new(crate::smtp::Smtp::new(
        Rc::clone(transport),
        server,
    ))))
}

#[cfg(not(feature = "smtp"))]
fn smtp(_: String, _: u16, _: Option<(&str, &str)>, _: &Supplies) -> Result<Built, Why> {
    Err(Why::NotInThisBuild)
}

#[cfg(all(test, feature = "postgres", feature = "package", feature = "smtp"))]
mod tests {
    use std::cell::RefCell;
    use std::future::Future;

    use jadpo_runtime::LocalFuture;
    use jadpo_runtime::capability::{Answer, Call};
    use jadpo_std::connections::{DatabaseTls, SmtpServer};
    use jadpo_std::email::SmtpHost;
    use jadpo_std::receiving::CloudflareQueue;
    use jadpo_value::Value;

    use super::*;
    use crate::{Endpoint, Stream};

    /// A host where nothing listens, keeping where each driver tried to
    /// connect: nothing leaves the test.
    #[derive(Default)]
    struct Nowhere(RefCell<Vec<Endpoint>>);

    impl Transport for Nowhere {
        fn connect(
            &self,
            endpoint: &Endpoint,
        ) -> LocalFuture<'_, std::io::Result<Box<dyn Stream>>> {
            self.0.borrow_mut().push(endpoint.clone());
            Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused)) })
        }

        fn spawn(&self, _: LocalFuture<'static, ()>) {}

        fn sleep(&self, _: u64) -> LocalFuture<'_, ()> {
            Box::pin(std::future::pending())
        }
    }

    /// HTTP that never sends.
    struct NoHttp;

    impl crate::package::Fetch for NoHttp {
        fn fetch<'a>(
            &'a self,
            _: &'a jadpo_runtime::provider::Request,
        ) -> LocalFuture<'a, Result<jadpo_runtime::provider::Response, crate::package::FetchError>>
        {
            Box::pin(async { Err(crate::package::FetchError::NotSent("no HTTP".into())) })
        }
    }

    /// Hands every store of files to one driver.
    struct OneDisk;

    impl Disk for OneDisk {
        fn store(&self, _: &str, _: Option<&str>, _: u32) -> Result<Rc<dyn Capability>, String> {
            Ok(Rc::new(crate::package::JsonHttp::new(NoHttp)))
        }
    }

    fn table() -> Vec<Connection> {
        vec![
            Connection::new(
                "assets",
                ConnectionDriver::Disk {
                    path: None,
                    floor: jadpo_std::files::DEFAULT_FREE_SPACE_FLOOR,
                },
            ),
            Connection::new(
                "local_model",
                ConnectionDriver::OpenAiCompatible {
                    url: jadpo_std::ai::AiUrl::Written("http://localhost:11434/v1".into()),
                },
            ),
            Connection::new(
                "mail",
                ConnectionDriver::Smtp(SmtpServer {
                    host: SmtpHost::Written("mail.example.test".into()),
                    port: 2525,
                    username: None,
                    password: None,
                }),
            ),
            Connection::new(
                "main",
                ConnectionDriver::Postgres {
                    url: None,
                    tls: DatabaseTls::Roots,
                },
            ),
            Connection::new(
                "reports",
                ConnectionDriver::Postgres {
                    url: Some(3),
                    tls: DatabaseTls::Authority(5),
                },
            ),
            Connection::new(
                "warehouse",
                ConnectionDriver::CloudflareQueues(CloudflareQueue {
                    queue: "warehouse-events".into(),
                    dead_letter_queue: "warehouse-events-dead".into(),
                }),
            ),
        ]
    }

    fn now<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        match future
            .as_mut()
            .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
        {
            std::task::Poll::Ready(answer) => answer,
            std::task::Poll::Pending => panic!("answered at once"),
        }
    }

    fn message() -> Value {
        Value::record(
            "EmailMessage",
            vec![
                (Rc::from("from"), Value::text("orders@grocer.test")),
                (Rc::from("to"), Value::text("ana@example.test")),
                (Rc::from("subject"), Value::text("Your tide table for May")),
                (Rc::from("html"), Value::None),
                (Rc::from("text"), Value::text("Hi")),
                (Rc::from("attachments"), Value::List(Vec::new().into())),
            ],
        )
    }

    /// The SMTP driver is built for the server its connection names and
    /// reaches it over the host's transport; a store with no address and
    /// one whose setting has no value are kept unbuilt, as is a queue on a
    /// target it doesn't run on, while nothing is built for a disk the
    /// host doesn't give.
    #[test]
    fn each_connection_gets_its_driver_or_why_not() {
        let nowhere = Rc::new(Nowhere::default());
        let supplies = Supplies::on(Target::Native)
            .with_transport(Rc::clone(&nowhere) as Rc<dyn Transport>)
            .with_fetch(Rc::new(NoHttp));
        let drivers = Drivers::build(&table(), &Started::default(), &supplies);
        let mail = drivers.capability("mail").expect("the SMTP driver");
        let call = Call::new(
            "mail",
            jadpo_std::email::SEND,
            message(),
            jadpo_std::subscriber::Repeat::Unkeyed,
        );
        assert_eq!(now(mail.call(&call)), Answer::Unavailable);
        assert_eq!(
            nowhere.0.borrow().as_slice(),
            [Endpoint::Tcp {
                host: "mail.example.test".into(),
                port: 2525
            }]
        );
        assert!(drivers.capability("local_model").is_some());
        assert!(drivers.capability("warehouse").is_none());
        let why: Vec<(&str, &Why)> = drivers
            .unbuilt()
            .iter()
            .map(|unbuilt| (unbuilt.connection.as_str(), &unbuilt.why))
            .collect();
        assert_eq!(
            why,
            [
                ("assets", &Why::NotSupplied("a disk")),
                ("main", &Why::Unset(None)),
                ("reports", &Why::Unset(Some(3))),
                ("warehouse", &Why::NotOnTarget(Target::Native)),
            ]
        );
        assert_eq!(
            drivers.unbuilt()[3].to_string(),
            "`warehouse`'s Driver.cloudflare_queues doesn't run on native"
        );
    }

    /// On Workers the disk doesn't run and the queue needs no driver; a
    /// host that gives no transport or HTTP builds nothing over them.
    #[test]
    fn what_a_host_doesnt_give_leaves_its_drivers_unbuilt() {
        let drivers = Drivers::build(
            &table(),
            &Started::default(),
            &Supplies::on(Target::Workers).with_disk(Rc::new(OneDisk)),
        );
        let why: Vec<(&str, &Why)> = drivers
            .unbuilt()
            .iter()
            .map(|unbuilt| (unbuilt.connection.as_str(), &unbuilt.why))
            .collect();
        assert_eq!(
            why,
            [
                ("assets", &Why::NotOnTarget(Target::Workers)),
                ("local_model", &Why::NotSupplied("HTTP")),
                ("mail", &Why::NotSupplied("a transport")),
                ("main", &Why::Unset(None)),
                ("reports", &Why::Unset(Some(3))),
            ]
        );
        let native = Drivers::build(
            &table(),
            &Started::default(),
            &Supplies::on(Target::Native).with_disk(Rc::new(OneDisk)),
        );
        assert!(native.capability("assets").is_some());
        let kept = native.keeping(|name| name == "assets");
        assert!(kept.unbuilt().is_empty() && kept.capability("assets").is_some());
    }

    /// A queue the app publishes to is a producer over the Worker's
    /// bindings (chunk J5): unbuilt natively, and on a host that gives no
    /// bindings.
    #[test]
    fn a_queue_the_app_publishes_to_is_a_producer_on_workers() {
        struct Bindings;
        impl crate::cloudflare_queues::QueueSend for Bindings {
            fn send<'a>(
                &'a self,
                _binding: &'a str,
                _message: &'a str,
                _timeout_ms: u64,
            ) -> jadpo_runtime::LocalFuture<'a, Result<(), crate::cloudflare_queues::QueueError>>
            {
                Box::pin(async { Ok(()) })
            }
        }
        let table = [Connection::new(
            "outbound",
            ConnectionDriver::CloudflareQueueProducer(jadpo_std::publishing::QueueProducer {
                queue: "outbound-events".into(),
                binding: "OUTBOUND".into(),
            }),
        )];
        let workers = Drivers::build(
            &table,
            &Started::default(),
            &Supplies::on(Target::Workers).with_queues(Rc::new(Bindings)),
        );
        assert!(workers.capability("outbound").is_some());
        assert!(workers.unbuilt().is_empty());
        let bare = Drivers::build(&table, &Started::default(), &Supplies::on(Target::Workers));
        assert_eq!(
            bare.unbuilt()[0].why,
            Why::NotSupplied("a Worker's queue bindings")
        );
        let native = Drivers::build(&table, &Started::default(), &Supplies::on(Target::Native));
        assert_eq!(native.unbuilt()[0].why, Why::NotOnTarget(Target::Native));
    }
}
