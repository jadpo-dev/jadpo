//! The schedule table (area 12, "Schedules"; chunk 6.2): plain data the
//! plan decides and the runtime runs on each tick, so both executors run
//! a schedule, take its lease and sweep the runtime's own tables in the
//! same way.

/// Every schedule, where their state and leases are kept, and the stores
/// the tick sweeps.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SchedulesPlan {
    /// In key order.
    pub schedules: Vec<SchedulePlan>,
    /// The store each schedule's state row, lease and run records are in
    /// (`jadpo_schedules`, `jadpo_schedule_runs`): `schedules: { store: }`,
    /// or the only database (area 12, "Outbox placement").
    /// `None` when this deployable executes no schedules.
    pub store: Option<String>,
    /// Every store holding the runtime's own tables (the outbox, delivery
    /// records and idempotency keys), which the tick sweeps, by name.
    pub stores: Vec<String>,
    /// Whole-application stores holding schedule run history, independent
    /// of the schedules this deployable executes. An hourly cleanup owner
    /// must cover them even when `store` is `None` after pruning.
    pub cleanup_schedules: Vec<String>,
    /// Whole-application stores holding batch runs, problems and cancels,
    /// independent of the batch bodies this deployable reaches.
    pub cleanup_batches: Vec<String>,
    /// The store browser sessions and API tokens are kept in
    /// (`jadpo_sessions`), beside the principal's users, whose ended ones
    /// the tick deletes (area 8; chunk 6.10); `None` when nothing signs one
    /// in.
    pub sessions: Option<String>,
    /// The store service keys are kept in (`jadpo_service_keys`), beside
    /// the principal's services, whose expired ones the tick deletes;
    /// `None` when no service key is declared.
    pub keys: Option<String>,
    /// The store the ids of events received from outside are kept in
    /// (`jadpo_received_events`), whose old ones the tick deletes (area 11,
    /// "Receiving from outside"; chunk 7.7); `None` when nothing is
    /// received.
    pub received: Option<String>,
    /// The stores the records of actions with several changing calls are
    /// kept in (`jadpo_step_records`), whose answers the tick drops and
    /// whose abandoned records it deletes after 30 days (area 12; chunk
    /// 7.5c).
    pub steps: Vec<String>,
    /// The store queue messages are parked in for an operator
    /// (`jadpo_parked_messages`), whose dismissed ones the tick deletes,
    /// beside the queues' events (chunk 7.7c); `None` when the app
    /// receives no queue, and the tick receives each queue's messages.
    pub parked: Option<String>,
    /// The store the counts of what `ai` calls used are kept in
    /// (`jadpo_ai_usage`), whose old days the tick deletes (area 21,
    /// "Budgets"; chunk 5.5v5); `None` when the app asks no model.
    pub ai_usage: Option<String>,
    /// The store the prompts and answers `ai: { keep_content: }` keeps are
    /// in (`jadpo_ai_content`), with how long each is kept, after which
    /// the tick deletes it (area 21, "Prompts and answers in logs"; chunk
    /// K6); `None` when nothing is kept.
    pub ai_content: Option<(String, u64)>,
    /// What ticks a native deployable, `schedules: { trigger: }` (area 12,
    /// question 16; chunk 8.2g): the server's own timer, or another
    /// scheduler running its `tick` command. `jadpo dev` ticks on its
    /// timer and a Worker on its cron whichever it is.
    pub trigger: crate::ScheduleTrigger,
    /// Whether nothing the tick does has to be done within a minute: no
    /// delivery to sweep or retry, no batch run to pick up again, no poll
    /// and no grant to revoke where the deployable runs them, so the tick
    /// need only come as often as its schedules fall due, and at least
    /// once an hour for the cleanup ([`SchedulesPlan::tick_every_ms`];
    /// area 12, "The tick"; jadpo-dev/jadpo#768). False, as a plan written
    /// by hand leaves it, keeps the minute's tick.
    #[serde(default)]
    pub unhurried: bool,
}

/// A minute, in milliseconds: how often an app with work that can't wait
/// ticks at least.
pub const MINUTE_MS: u64 = 60_000;

/// An hour, in milliseconds: how often an app ticks at least, its cleanup
/// running at most once an hour.
pub const HOUR_MS: u64 = 3_600_000;

/// How often at least a host ticks while its app receives a queue.
pub const QUEUE_TICK_MS: u64 = 10_000;

impl SchedulesPlan {
    /// The schedule whose identity key is `key`.
    pub fn schedule(&self, key: &str) -> Option<&SchedulePlan> {
        self.schedules.iter().find(|schedule| schedule.key == key)
    }

    /// Whether a tick has anything to do: a store to keep schedules'
    /// state in, sweep or delete from. Every step of the tick works in
    /// one, so a program with none is never ticked on Workers, whose cron
    /// trigger would run it for nothing (chunk 8.2f).
    pub fn ticks(&self) -> bool {
        self.store.is_some()
            || !self.stores.is_empty()
            || !self.cleanup_schedules.is_empty()
            || !self.cleanup_batches.is_empty()
            || self.sessions.is_some()
            || self.keys.is_some()
            || self.received.is_some()
            || !self.steps.is_empty()
            || self.parked.is_some()
            || self.ai_usage.is_some()
    }

    /// The shortest `every:`, in milliseconds: how often a host's own
    /// timer has to tick for every schedule to run when it is due.
    pub fn shortest_every(&self) -> Option<u64> {
        self.schedules
            .iter()
            .map(|schedule| schedule.every_ms)
            .min()
    }

    /// How often the app ticks, in milliseconds, which every host follows:
    /// a native server's timer, `jadpo dev`'s, and the cron `jadpo build`
    /// writes for a Worker (area 12, "The tick"; jadpo-dev/jadpo#768).
    ///
    /// - Receiving a queue, every 10 seconds, or as often as the shortest
    ///   `every:` when that is shorter, but at most once a second.
    /// - With work that can't wait ([`SchedulesPlan::unhurried`] false),
    ///   every minute, or as often as the shortest `every:` when that is
    ///   shorter, but at most once a second.
    /// - Otherwise as often as every schedule falls due: the longest
    ///   whole number of minutes that divides an hour and every `every:`,
    ///   so each tick lands on the UTC grid a schedule's runs fall on
    ///   once its first tick did; an hour with no schedule, for the
    ///   cleanup; and as often as the shortest `every:` when that is under
    ///   a minute, at most once a second.
    pub fn tick_every_ms(&self) -> u64 {
        let shortest = self.shortest_every();
        if self.parked.is_some() {
            return shortest.map_or(QUEUE_TICK_MS, |every| every.clamp(1_000, QUEUE_TICK_MS));
        }
        if !self.unhurried {
            return shortest.map_or(MINUTE_MS, |every| every.clamp(1_000, MINUTE_MS));
        }
        match shortest {
            None => HOUR_MS,
            Some(every) if every < MINUTE_MS => every.max(1_000),
            Some(_) => {
                let common = self
                    .schedules
                    .iter()
                    .fold(HOUR_MS, |common, schedule| gcd(common, schedule.every_ms));
                if common % MINUTE_MS == 0 {
                    common
                } else {
                    MINUTE_MS
                }
            }
        }
    }
}

/// One schedule (area 12, "Schedules").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SchedulePlan {
    /// Its identity key, which its state row and run records name:
    /// `schedule planning.overdue_reminders`.
    pub key: String,
    /// As a log names it.
    pub name: String,
    /// `every:`, in milliseconds.
    pub every_ms: u64,
    /// What it runs.
    pub run: ScheduleRun,
    /// Where it is written, for logs.
    pub file: String,
    pub line: u32,
}

/// What a schedule runs.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ScheduleRun {
    /// An action, by callable number, with no arguments.
    Action(u32),
    /// The built-in purge of the entity of this name (area 5,
    /// "Lifecycle"; chunk 6.2c), the plan's `purge` of it.
    Purge(String),
    /// The built-in re-seal of every sealed field (area 15, "Rotating the
    /// key"; chunk P9), the plan's `reseals`.
    Reseal,
}

/// The greatest common divisor of `a` and `b`.
fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
