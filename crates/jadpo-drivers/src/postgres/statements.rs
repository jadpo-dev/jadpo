//! Which statements a connection has the server keep prepared.
//!
//! A statement is sent unnamed, parsed each time, until it is used again on
//! the same connection. It is then prepared beside that second use, in the
//! same round trip, and run by name from the third. Each connection keeps
//! the [`MOST`] statements it used last.
//!
//! A named statement lives in one server session, so it is only for a
//! connection known to be one. Hyperdrive, PgBouncer, Supavisor and other
//! poolers lend a server's session a transaction at a time, and can't be told
//! apart by address. They can by their cancel key: a server gives its
//! process's number in `BackendKeyData`, and a pooler must make up one of its
//! own, since the session behind it changes. PgBouncer's and PgCat's are
//! random. Supavisor's counts up from 1, which a process's number could
//! meet, so the server's process must also be no older than the connection,
//! as only one started for it is ([`Server::is`]). A connection not proven so
//! names nothing.
//!
//! PostgreSQL may settle on one plan for all of a named statement's
//! parameters. Jadpo's statements hold conditions that apply only when a
//! parameter is given: one plan for those absent, chosen after five runs,
//! reads a whole table where a plan for the values uses an index. A proven
//! connection therefore has `plan_cache_mode` set to plan for the values
//! each time, before it names anything.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most statements a connection remembers, prepared or used once. The
/// server holds 8 to 16 kB for each small read prepared, so about 1 MB for
/// a connection, of which a worker thread opens up to
/// [`MAX_OPEN`](super::driver::MAX_OPEN).
pub(super) const MOST: usize = 64;

/// Asks the server which process serves this session and how many seconds
/// ago it started.
pub(super) const WHICH_SERVER: &str = "SELECT pid, extract(epoch FROM clock_timestamp() - backend_start)::float8 FROM pg_catalog.pg_stat_get_activity(pg_catalog.pg_backend_pid())";

/// Has the server plan a named statement for its values each time, as it
/// plans an unnamed one.
pub(super) const PLAN_FOR_VALUES: &str = "SET plan_cache_mode = force_custom_plan";

/// The server a connection was told it reached, and when it was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Server {
    pub(super) process: i32,
    pub(super) opened: Instant,
}

impl Server {
    /// Whether the process that answered, started `age` seconds before, is
    /// the one that was started for this connection.
    pub(super) fn is(self, process: i32, age: f64, now: Instant) -> bool {
        let open = now.saturating_duration_since(self.opened);
        self.process == process
            && Duration::try_from_secs_f64(age).is_ok_and(|running| running <= open)
    }
}

/// How far a connection is towards naming statements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Naming {
    /// It names none: a pooler, or perhaps one.
    Never,
    /// Its server hasn't yet been asked whether it is this one.
    Unproven(Server),
    /// It has a session of its own, whose plans aren't yet set.
    Proven,
    /// It names what it uses again.
    Named,
}

/// How to send a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Way<S> {
    Unnamed,
    /// Unnamed, preparing it for the next time beside it.
    Preparing,
    Named(S),
}

#[derive(Debug)]
enum State<S> {
    Once,
    /// Sent to be prepared and not yet answered.
    Preparing,
    Ready(S),
}

#[derive(Debug)]
struct Known<S> {
    /// Its parameters' types, by number.
    types: Vec<u32>,
    used: u64,
    state: State<S>,
}

/// The statements a connection used last.
#[derive(Debug)]
pub(super) struct Statements<S> {
    known: HashMap<Box<str>, Known<S>>,
    uses: u64,
}

impl<S> Default for Statements<S> {
    fn default() -> Statements<S> {
        Statements {
            known: HashMap::new(),
            uses: 0,
        }
    }
}

impl<S: Clone> Statements<S> {
    /// How to send `sql` with parameters of `types`, now that it is used.
    pub(super) fn used(&mut self, sql: &str, types: &[u32]) -> Way<S> {
        self.uses += 1;
        if let Some(known) = self.known.get_mut(sql) {
            known.used = self.uses;
            if known.types != types {
                known.types = types.to_vec();
                known.state = State::Once;
                return Way::Unnamed;
            }
            return match &known.state {
                State::Once => {
                    known.state = State::Preparing;
                    Way::Preparing
                }
                State::Preparing => Way::Unnamed,
                State::Ready(statement) => Way::Named(statement.clone()),
            };
        }
        if self.known.len() >= MOST {
            let last = self.known.iter().min_by_key(|(_, known)| known.used);
            if let Some(sql) = last.map(|(sql, _)| sql.clone()) {
                self.known.remove(&sql);
            }
        }
        self.known.insert(
            sql.into(),
            Known {
                types: types.to_vec(),
                used: self.uses,
                state: State::Once,
            },
        );
        Way::Unnamed
    }

    /// Keeps `sql` as `statement`, now the server has prepared it.
    pub(super) fn prepared(&mut self, sql: &str, statement: S) {
        if let Some(known) = self.known.get_mut(sql) {
            known.state = State::Ready(statement);
        }
    }

    pub(super) fn forget(&mut self, sql: &str) {
        self.known.remove(sql);
    }

    pub(super) fn clear(&mut self) {
        self.known.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statement_is_prepared_when_it_is_used_again() {
        let mut statements = Statements::default();
        assert_eq!(statements.used("a", &[20]), Way::Unnamed);
        assert_eq!(statements.used("a", &[20]), Way::Preparing);
        // Beside itself in one group, before the server has answered.
        assert_eq!(statements.used("a", &[20]), Way::Unnamed);
        statements.prepared("a", 1);
        assert_eq!(statements.used("a", &[20]), Way::Named(1));
        // The same text with a parameter of another type is another.
        assert_eq!(statements.used("a", &[25]), Way::Unnamed);
        assert_eq!(statements.used("a", &[25]), Way::Preparing);
        statements.forget("a");
        assert_eq!(statements.used("a", &[25]), Way::Unnamed);
    }

    #[test]
    fn the_least_recently_used_statement_makes_room() {
        let mut statements = Statements::default();
        let name = |n: usize| format!("statement {n}");
        for n in 0..MOST {
            statements.used(&name(n), &[]);
            statements.used(&name(n), &[]);
            statements.prepared(&name(n), n);
        }
        assert_eq!(statements.used(&name(0), &[]), Way::Named(0));
        assert_eq!(statements.used("one more", &[]), Way::Unnamed);
        assert_eq!(statements.known.len(), MOST);
        assert_eq!(statements.used(&name(0), &[]), Way::Named(0));
        assert_eq!(statements.used(&name(1), &[]), Way::Unnamed);
    }

    #[test]
    fn a_server_is_proven_by_its_process_and_its_age() {
        let opened = Instant::now();
        let now = opened + Duration::from_millis(5);
        let server = Server {
            process: 4_321,
            opened,
        };
        assert!(server.is(4_321, 0.004, now));
        assert!(!server.is(4_322, 0.004, now), "another process");
        // A pooler's made-up number that a server's process happens to
        // have: that process was there before this connection.
        assert!(!server.is(4_321, 60.0, now), "an older process");
        assert!(!server.is(4_321, -0.001, now), "a clock that went back");
        assert!(!server.is(4_321, f64::NAN, now));
    }
}
