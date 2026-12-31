//! A native server's total of database connections, and each worker's part
//! of it (chunk 9.8).
//!
//! PostgreSQL gives a whole server 100 connections by default and keeps
//! three of them for superusers, so a server that opened ten a core would
//! have some refused from ten cores up. The total is over every PostgreSQL
//! store the app has, since two may be on one server. From it come first
//! the connections kept outside any transaction, one a worker for each
//! store it listens on and one for each lock the first worker holds, and
//! what is left is divided between the workers, the first of them having
//! what doesn't divide.

use jadpo_drivers::postgres::{MAX_OPEN, Share};
use jadpo_runtime::Plan;
use jadpo_runtime::http::address::Target;
use jadpo_runtime::serve::Standing;
use jadpo_std::connections::ConnectionDriver;

/// The variable that sets the total.
pub const VARIABLE: &str = "JADPO_DATABASE_CONNECTIONS";

/// The total when nothing sets it: what PostgreSQL's 100 leave once 3 are
/// kept for superusers and 17 for migrations, tools and people.
pub const DEFAULT_TOTAL: usize = 80;

/// The most a server's workers open between them at the same moment, each
/// always at least one. The system PostgreSQL runs on queues new
/// connections until it accepts them, at most 128 of them on macOS and on
/// Linux before 5.4. macOS resets those past that, and Linux drops them, so
/// that they are asked for again a second later (chunk 9.9). Half of 128
/// lets two servers start together.
pub const OPENING: usize = 64;

/// The most the variable may ask for. A server answers at most 1,024 HTTP
/// connections at once ([`crate::http`]), so more would stand idle.
pub const MOST: usize = 1_000;

/// The total `value`, the variable's, sets: `None` when it is unset or
/// empty.
pub fn total(value: Option<String>) -> Result<Option<usize>, String> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    match value.parse::<usize>() {
        Ok(total) if (1..=MOST).contains(&total) => Ok(Some(total)),
        _ => Err(format!(
            "`{VARIABLE}` isn't a number of connections: it is a whole number from 1 to {MOST}."
        )),
    }
}

/// What an app's workers need of the total.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// Its PostgreSQL stores.
    pub stores: usize,
    /// The most connections one piece of its work has open at once, at
    /// least one for each store ([`jadpo_runtime::serve::at_once`]): the
    /// fewest a worker can run it with.
    pub at_once: usize,
    /// The connections it keeps open outside any transaction.
    pub standing: Standing,
}

impl Needs {
    /// What `plan` needs to be served.
    pub fn of(plan: Plan<'_>) -> Needs {
        let stores = plan
            .connections
            .iter()
            .filter(|connection| {
                matches!(connection.driver, ConnectionDriver::Postgres { .. })
                    && connection.runs_on(Target::Native)
            })
            .count();
        Needs {
            stores,
            // An app with no PostgreSQL store asks nothing of the total.
            at_once: match stores {
                0 => 0,
                _ => jadpo_runtime::serve::at_once(plan),
            },
            standing: jadpo_runtime::serve::standing(plan),
        }
    }

    /// The same app's, where nothing listens or holds a lock: a start's
    /// checks and a `tick`.
    pub fn off_duty(self) -> Needs {
        Needs {
            standing: Standing::default(),
            ..self
        }
    }
}

/// How a server's total is divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shares {
    /// The most connections it opens.
    pub total: usize,
    /// Its workers: one a core, or fewer when the total can't give each
    /// what one action may need.
    pub workers: usize,
    /// Whether the variable set the total.
    given: bool,
    needs: Needs,
}

impl Shares {
    /// Divides `given`, or [`DEFAULT_TOTAL`], between a worker for each of
    /// `cores`, or as many as it is enough for. An error when it isn't
    /// enough for one.
    pub fn new(given: Option<usize>, cores: usize, needs: Needs) -> Result<Shares, String> {
        let total = given.unwrap_or(DEFAULT_TOTAL);
        let each = needs.at_once + needs.standing.each_worker;
        let first = needs.standing.first_worker;
        let enough = total.saturating_sub(first).checked_div(each);
        if enough == Some(0) {
            return Err(format!(
                "{total} database connections aren't enough for this app, which needs at least {}: one for each PostgreSQL database it uses, more where signing in or a call takes one beside its action's, one for each it hears channel messages from, and one for each device connection and Matter fabric it holds. Set `{VARIABLE}` to that or more.",
                each + first
            ));
        }
        Ok(Shares {
            total,
            workers: enough.map_or(cores, |enough| cores.min(enough)).max(1),
            given: given.is_some(),
            needs,
        })
    }

    /// Whether the app has a PostgreSQL store at all.
    pub fn any(&self) -> bool {
        self.needs.stores > 0
    }

    /// How many connections worker `index`'s transactions may have open.
    pub fn limit(&self, index: usize) -> usize {
        let standing =
            self.workers * self.needs.standing.each_worker + self.needs.standing.first_worker;
        let left = self.total.saturating_sub(standing);
        let even = left.checked_div(self.workers).unwrap_or(left);
        even + usize::from(index < left.checked_rem(self.workers).unwrap_or(0))
    }

    /// The most of them one store begins transactions on: ten, as where
    /// there is no total, unless an operator set one, which would say
    /// nothing if ten still held.
    pub fn each(&self, index: usize) -> usize {
        let limit = self.limit(index);
        if self.given {
            limit
        } else {
            limit.min(MAX_OPEN)
        }
    }

    /// How many connections each worker opens at the same moment.
    fn opening(&self) -> usize {
        OPENING.checked_div(self.workers).unwrap_or(OPENING).max(1)
    }

    /// Worker `index`'s share, for its stores to draw on.
    pub fn share(&self, index: usize) -> Share {
        let standing = self.needs.standing;
        let first = if index == 0 { standing.first_worker } else { 0 };
        Share::new(
            self.limit(index),
            self.each(index),
            self.needs.at_once,
            standing.each_worker + first,
        )
        .opening_at_once(self.opening())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needs(stores: usize, each_worker: usize, first_worker: usize) -> Needs {
        Needs {
            stores,
            at_once: stores,
            standing: Standing {
                each_worker,
                first_worker,
            },
        }
    }

    #[test]
    fn a_total_is_a_whole_number_from_1_to_1000_and_unset_when_empty() {
        assert_eq!(total(None), Ok(None));
        assert_eq!(total(Some(String::new())), Ok(None));
        assert_eq!(total(Some("1".into())), Ok(Some(1)));
        assert_eq!(total(Some("1000".into())), Ok(Some(1_000)));
        for wrong in [
            "0",
            "-1",
            "1001",
            "ten",
            "12.5",
            " 12",
            "8e1",
            "99999999999999999999999",
        ] {
            let refused = total(Some(wrong.into())).expect_err(wrong);
            assert!(refused.contains(VARIABLE), "{refused}");
            // What was given may be anything, so it isn't repeated.
            assert!(!refused.contains(&format!("`{wrong}`")), "{refused}");
        }
    }

    /// The workers' shares and what is kept outside them come to the total,
    /// whatever divides it.
    #[test]
    fn shares_never_come_to_more_than_the_total() {
        for given in [None, Some(1), Some(7), Some(80), Some(97), Some(1_000)] {
            for cores in [1, 2, 8, 9, 12, 64, 200] {
                for needs in [needs(1, 0, 0), needs(1, 1, 0), needs(3, 1, 4)] {
                    let Ok(shares) = Shares::new(given, cores, needs) else {
                        continue;
                    };
                    let open: usize = (0..shares.workers).map(|at| shares.limit(at)).sum();
                    let standing =
                        shares.workers * needs.standing.each_worker + needs.standing.first_worker;
                    assert_eq!(open + standing, shares.total, "{shares:?}");
                    assert!(shares.workers <= cores);
                    for at in 0..shares.workers {
                        assert!(shares.limit(at) >= needs.stores, "{shares:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn eight_workers_of_one_store_keep_ten_each_and_twelve_share_eighty() {
        let each = |cores| {
            let shares = Shares::new(None, cores, needs(1, 0, 0)).expect("enough");
            (0..shares.workers)
                .map(|at| shares.each(at))
                .collect::<Vec<_>>()
        };
        assert_eq!(each(2), [10, 10]);
        assert_eq!(each(8), [10; 8]);
        assert_eq!(each(12), [7, 7, 7, 7, 7, 7, 7, 7, 6, 6, 6, 6]);
        // A total that is set is all there to use.
        let shares = Shares::new(Some(60), 2, needs(1, 0, 0)).expect("enough");
        assert_eq!((shares.each(0), shares.each(1)), (30, 30));
    }

    #[test]
    fn the_workers_open_no_more_than_64_between_them_at_the_same_moment() {
        let opening = |given, cores| {
            let shares = Shares::new(given, cores, needs(1, 0, 0)).expect("enough");
            shares.opening()
        };
        assert_eq!(opening(None, 1), 64);
        assert_eq!(opening(None, 8), 8);
        assert_eq!(opening(Some(200), 12), 5);
        assert_eq!(opening(Some(1_000), 200), 1);
    }

    /// What area 14's table says an app has with nothing set, in each of a
    /// server's workers ("How a server shares its connections").
    #[test]
    fn an_app_with_more_to_open_has_fewer_in_each_worker() {
        let limits = |cores, needs| {
            let shares = Shares::new(None, cores, needs).expect("enough");
            assert_eq!(shares.workers, cores);
            (shares.limit(0), shares.limit(cores - 1), shares.each(0))
        };
        assert_eq!(limits(8, needs(1, 0, 0)), (10, 10, 10));
        assert_eq!(limits(8, needs(2, 0, 0)), (10, 10, 10));
        assert_eq!(limits(8, needs(1, 1, 0)), (9, 9, 9));
        assert_eq!(limits(8, needs(2, 1, 0)), (9, 9, 9));
        assert_eq!(limits(8, needs(1, 0, 4)), (10, 9, 10));
        assert_eq!(limits(4, needs(2, 0, 0)), (20, 20, 10));
        assert_eq!(limits(4, needs(2, 1, 0)), (19, 19, 10));
        assert_eq!(limits(4, needs(1, 0, 4)), (19, 19, 10));
    }

    #[test]
    fn a_total_below_the_cores_starts_fewer_workers_and_one_below_the_app_none() {
        let shares = Shares::new(Some(4), 12, needs(1, 0, 0)).expect("enough");
        assert_eq!((shares.workers, shares.limit(3)), (4, 1));
        // Two stores and a listener each, and two locks: 3 a worker.
        let shares = Shares::new(Some(9), 12, needs(2, 1, 2)).expect("enough");
        assert_eq!(shares.workers, 2);
        let refused = Shares::new(Some(4), 12, needs(2, 1, 2)).expect_err("too few");
        assert!(refused.contains("at least 5"), "{refused}");
        // An app with no database needs none.
        let shares = Shares::new(Some(1), 12, needs(0, 0, 0)).expect("enough");
        assert_eq!(shares.workers, 12);
    }
    /// The total is for PostgreSQL connections, so an app with no such
    /// store has a worker for every core, however many there are or low the
    /// total is: read from its plan, as a server reads it.
    #[test]
    fn an_app_with_no_postgresql_store_has_a_worker_for_every_core() {
        let needs = Needs::of(Plan::NONE);
        assert_eq!(needs, Needs::default());
        for given in [None, Some(1)] {
            let shares = Shares::new(given, 200, needs).expect("enough");
            assert_eq!(shares.workers, 200);
            assert!(!shares.any());
        }
        // One store is held to it.
        let store = [jadpo_std::connections::Connection::new(
            "main",
            ConnectionDriver::Postgres {
                url: None,
                tls: jadpo_std::connections::DatabaseTls::Roots,
            },
        )];
        let needs = Needs::of(Plan {
            connections: &store,
            ..Plan::NONE
        });
        assert_eq!((needs.stores, needs.at_once), (1, 1));
        let shares = Shares::new(None, 200, needs).expect("enough");
        assert_eq!(shares.workers, DEFAULT_TOTAL);
    }
}
