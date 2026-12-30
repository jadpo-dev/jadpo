//! The subscriber table (area 12; chunk 6.1b): plain data the plan
//! decides and the runtime runs, so both executors deliver an event to
//! the same subscribers in the same way.

/// Every subscriber, and where an action that writes no store keeps the
/// events it emits.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EventsPlan {
    /// In key order.
    pub subscribers: Vec<SubscriberPlan>,
    /// `application { events: { store: } }`.
    pub store: Option<String>,
    /// Every email and how it is sent (area 16; chunk 7.3): each has a
    /// subscriber whose target is [`Target::Email`].
    pub emails: crate::email::EmailsPlan,
    /// Where each store of files keeps its record of which files are held
    /// (area 16, "Deleting and erasing"; chunk B3): each has a subscriber
    /// whose target is [`Target::Files`].
    pub files: crate::files::FilesPlan,
    /// Each person entity's erasure in every store it reaches, and where
    /// the log is kept (area 15; chunk P4c): each store has a subscriber
    /// whose target is [`Target::ErasureIn`], and the log one whose target
    /// is [`Target::ErasureLog`].
    pub erasure: crate::erasure::ErasurePlan,
    /// What a data request's steps need (area 15, "Data requests"): its
    /// subscriber's target is [`Target::PrivacySteps`].
    pub privacy: Option<crate::privacy::PrivacySteps>,
    /// The entities whose records register addresses for outgoing
    /// webhooks (area 16; chunks C1b and C1c), in name order: each event
    /// an entity's `webhooks:` lists has a subscriber whose target is
    /// [`Target::Webhooks`] naming it.
    pub webhooks: Vec<crate::outgoing::WebhooksPlan>,
    /// Each entity whose words an engine keeps (area 16, "An engine
    /// instead of PostgreSQL"; chunk C4): each has a subscriber whose
    /// target is [`Target::Search`].
    #[serde(default)]
    pub search: crate::search::EnginesPlan,
    /// Every channel, and the socket routes that hear one (area 12,
    /// "Channels"; chunk WS2).
    #[serde(default)]
    pub channels: crate::channel::ChannelsPlan,
    /// Each action a `later.run` runs (area 12, "Running an action later";
    /// chunk SC1): each has a subscriber hearing its [`LaterPlan::event`].
    #[serde(default)]
    pub later: Vec<LaterPlan>,
}

/// What a later run's identity key starts with: `later home.end_boost`, its
/// event's and its subscriber's (chunk SC1).
pub const LATER_PREFIX: &str = "later ";

/// An action a `later.run` runs (area 12, "Running an action later"; chunk
/// SC1): the event key its runs are kept under, and each of its
/// parameters' names with the number of its type in the JSON table, which
/// the arguments saved with a run are read with.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct LaterPlan {
    pub event: String,
    pub params: Vec<(String, u32)>,
}

impl EventsPlan {
    /// The subscribers of the event type whose identity key is `event`.
    pub fn subscribers_of<'a>(
        &'a self,
        event: &'a str,
    ) -> impl Iterator<Item = &'a SubscriberPlan> {
        self.subscribers
            .iter()
            .filter(move |subscriber| subscriber.event == event)
    }

    /// The subscribers given an event of type `event` that came in on
    /// `connection`'s webhook, or, with `None`, one an action emitted
    /// (chunk 7.6b): a package's own subscribers hear only their own
    /// connection's webhooks.
    pub fn hearing<'a>(
        &'a self,
        event: &'a str,
        connection: Option<&'a str>,
    ) -> impl Iterator<Item = &'a SubscriberPlan> {
        self.subscribers_of(event)
            .filter(move |subscriber| subscriber.hears(connection))
    }

    /// The connections to packages events are published through (chunk
    /// J5b), each once: a test's host and `jadpo dev` catch each event in
    /// their place, as for every other publishing connection.
    pub fn package_publishers(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for subscriber in &self.subscribers {
            if let Target::Publish {
                connection,
                package: Some(_),
                ..
            } = &subscriber.target
                && !out.contains(&connection.as_str())
            {
                out.push(connection);
            }
        }
        out
    }

    /// The subscriber whose identity key is `key`.
    pub fn subscriber(&self, key: &str) -> Option<&SubscriberPlan> {
        self.subscribers
            .iter()
            .find(|subscriber| subscriber.key == key)
    }
}

/// One subscriber (area 12, "Subscribers").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SubscriberPlan {
    /// Its identity key, which each delivery record names: `subscriber
    /// planning.update_statistics`.
    pub key: String,
    /// As a log names it.
    pub name: String,
    /// The identity key of the event type it listens for.
    pub event: String,
    /// What a delivery hands the event to.
    pub target: Target,
    /// How many times a delivery is tried (area 12, `retry:`).
    pub attempts: u32,
    /// How long after its event was emitted a delivery is given up.
    pub within_ms: u64,
    /// The tenant a delivery is limited to.
    pub tenant: TenantFrom,
    /// The store its action writes, where its handled record commits with
    /// its writes (area 12, "Outbox placement"), or, writing
    /// none, the one its events are kept in, where its handled record
    /// commits with them (chunk 6.6a); `None` when it does neither, as a
    /// capability's delivery, whose record alone says it was sent.
    pub store: Option<String>,
    /// The connections to providers its action calls, itself or through
    /// an action it calls (area 11): a delivery is held while one of
    /// their circuit breakers is open (area 12, question 18; chunk 7.2b).
    /// In name order.
    pub connections: Vec<String>,
    /// For a package's own subscriber (area 11, "What package code may
    /// do"; chunk 7.6b), the connection whose webhooks it listens to,
    /// which its package's action calls its API through: it is given only
    /// the events that came in on that connection, and a package
    /// connected twice has one for each. `None` for the app's own.
    pub through: Option<String>,
    /// Where it is written, for logs.
    pub file: String,
    pub line: u32,
}

impl SubscriberPlan {
    /// Whether it is given an event that came in on `connection`'s
    /// webhook, or, with `None`, one an action emitted: a package's own
    /// subscriber only the first, from its own connection.
    pub fn hears(&self, connection: Option<&str>) -> bool {
        match &self.through {
            Some(through) => Some(through.as_str()) == connection,
            None => true,
        }
    }

    /// The connections a delivery to it calls out through: its action's,
    /// or the capability's it hands the event to.
    pub fn calls_through(&self) -> Vec<String> {
        match &self.target {
            Target::Capability { connection, .. }
            | Target::Email { connection }
            | Target::Publish { connection, .. }
            | Target::Files { connection }
            | Target::Search { connection, .. } => {
                vec![connection.clone()]
            }
            Target::Action { .. } => self.connections.clone(),
            Target::ErasureLog(crate::erasure::ErasureLog::Files { connection }) => {
                vec![connection.clone()]
            }
            Target::ErasureAt { connection } => vec![connection.clone()],
            Target::PrivacySteps { exports } => exports.iter().cloned().collect(),
            // Each customer's addresses are their own: one that can't be
            // reached holds no other's deliveries behind a breaker.
            Target::ErasureLog(crate::erasure::ErasureLog::Database { .. })
            | Target::ErasureIn { .. }
            | Target::Webhooks { .. }
            | Target::Elsewhere => Vec::new(),
        }
    }

    /// The same subscriber as a deployable that doesn't run it lists it
    /// (roadmap chunk 8.1o3): what an emitter needs, its key, its name,
    /// the event it hears and the connection whose webhooks it hears,
    /// and nothing a delivery runs.
    pub fn elsewhere(&self) -> SubscriberPlan {
        SubscriberPlan {
            key: self.key.clone(),
            name: self.name.clone(),
            event: self.event.clone(),
            target: Target::Elsewhere,
            attempts: 0,
            within_ms: 0,
            tenant: TenantFrom::Nowhere,
            store: None,
            connections: Vec::new(),
            through: self.through.clone(),
            file: String::new(),
            line: 0,
        }
    }
}

/// What a delivery hands its event to (area 12; chunk 7.0c): a
/// subscriber's action, or a capability's operation, as sending an email
/// is emitting it (area 16, "Email").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Target {
    /// The action it runs, by callable number, each argument a path read
    /// from the event: empty for the event itself.
    Action {
        callable: u32,
        args: Vec<Vec<String>>,
    },
    /// An operation of the capability its connection fills, given the
    /// event whole: a test capability's (chunk 7.0c).
    Capability {
        /// The connection the host gives a driver for (area 11).
        connection: String,
        operation: String,
        repeat: Repeat,
    },
    /// An email, rendered whole and handed to `send` of the connection
    /// `application { email: }` names (area 16, "Email"; chunk 7.3): its
    /// plan is [`crate::email::EmailsPlan::email`] of the subscriber's
    /// event. Sent with no key, as SMTP and the mail APIs take none.
    Email { connection: String },
    /// An event published outward through `connection`, which
    /// `application { publishing: }` chooses it for (area 12, "Publishing
    /// events outward"): its delivery hands the event to the connection
    /// under its `type_name`, with its id, which every attempt sends
    /// again: posted, signed, to a `Driver.webhook` connection's address,
    /// sent to a queue on Cloudflare Queues, or through a package's
    /// mapped operation (chunk J5b).
    Publish {
        connection: String,
        type_name: String,
        /// How its package publishes it, when `connection` is a
        /// package's that provides `publishing` (chunk J5b).
        #[serde(default)]
        package: Option<crate::publishing::PackagePublish>,
        /// Whether `connection` reaches another app of the installation
        /// `telemetry: { trusted_apps: }` names, so the event goes with
        /// `traceparent` for its delivery's span (area 16; chunk O9). Any
        /// other destination is sent no trace context.
        #[serde(default)]
        trace_context: bool,
        /// How long, from when it was emitted, the event stays worth
        /// sending, in milliseconds: a WebSocket publishing entry's
        /// `expires_after:` (area 11, "The WebSocket driver"; chunk WS4). A
        /// delivery not sent by then fails as `expired`.
        #[serde(default)]
        expires_ms: Option<u64>,
    },
    /// An event posted to every address the record it names registered
    /// (area 16, "Outgoing webhooks"; chunk C1b): the record's `id` is the
    /// event's field `holder`, and each address is sent the event under
    /// `type_name`, signed with its own secret, through the runtime-owned
    /// [`crate::outgoing::CONNECTION`].
    Webhooks {
        /// The entity whose records' addresses receive it.
        entity: String,
        type_name: String,
        holder: String,
    },
    /// A file's bytes deleted from the store of files `connection` once
    /// no record holds it (area 16, "Deleting and erasing"; chunk B3):
    /// the event is [`crate::files::FILE_RELEASED`], and its delivery
    /// sends the capability's [`crate::files::DELETE`] for its key, which
    /// a repeat sends again safely, then records the bytes gone.
    Files { connection: String },
    /// A record whose words the engine `connection` keeps, kept there as
    /// it now is or taken out once it is gone (area 16, "An engine instead
    /// of PostgreSQL"; chunk C4): the event is
    /// [`crate::search::CHANGED`], and its delivery reads the record and
    /// sends the mapping's upsert or remove, which a repeat sends again
    /// safely.
    Search { entity: String, connection: String },
    /// A person's erasure applied in `store`, which isn't their own, after
    /// the main commit (area 15, "What erasure reaches"; chunk P4c): the
    /// event is [`crate::erasure::PERSON_ERASED`], and its delivery runs
    /// [`crate::erasure::PersonPlan::elsewhere`]'s statement, which a
    /// repeat runs again and finds nothing to do.
    ErasureIn { store: String },
    /// A person's entry in the erasure log, after the main commit (area
    /// 15, "What erasure doesn't rewrite"; chunk P4c): the event is
    /// [`crate::erasure::PERSON_ERASED`], and a repeat keeps the entry as
    /// it is.
    ErasureLog(crate::erasure::ErasureLog),
    /// A person's erasure asked of the provider `connection` reaches, after
    /// the main commit (area 15, "Erasure at providers"): the event is
    /// [`crate::erasure::PERSON_ERASED`], its key in the outbox row's
    /// payload, and its delivery calls
    /// [`crate::erasure::ProviderErasure`]'s operation, retried until the
    /// provider confirms.
    ErasureAt { connection: String },
    /// One step of a data request (area 15, "Data requests"): the event is
    /// [`crate::privacy::STEP_EVENT`], due when the step is, and a repeat
    /// finds the request has moved on and does nothing. `exports` is the
    /// store of files its exports are kept in.
    PrivacySteps { exports: Option<String> },
    /// Delivered by another deployable, one that runs the app's
    /// subscribers (area 14, "Declared deployables"; roadmap chunk
    /// 8.1o3): a deployable that doesn't run them still lists each, so an
    /// event it emits is left in the outbox for each subscriber that hears
    /// it, but holds nothing a delivery runs.
    Elsewhere,
}

/// Whether an outside call may be sent again (area 11, "Idempotency";
/// area 12, "Delivery: at least once, safe to repeat"; chunk 7.0c).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Repeat {
    /// It changes nothing, or its package marks it safe to repeat.
    Safe,
    /// It changes something under an idempotency key its provider keeps:
    /// sent again under the same key, it acts once.
    Keyed,
    /// It changes something with no key (Postmark's, SES's sends): sent
    /// twice, it may act twice, so one whose outcome is unknown is parked
    /// for an operator, never sent again blindly (area 16).
    Unkeyed,
}

/// Where a delivery's tenant comes from (area 9, "Background work").
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum TenantFrom {
    /// The application has no tenant: nothing limits the system.
    Untenanted,
    /// The event's field holding the tenant's id.
    Field(String),
    /// The event names no tenant: its subscribers reach no tenant's
    /// records.
    Nowhere,
}
