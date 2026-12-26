//! One way to run the CLI in process: a test names the environment it
//! needs and runs `jadpo` against a folder.
//!
//! `Jadpo::default().dated().test_database().run(cwd, &["check"])` runs
//! with a bare environment, the clock fixed by `SOURCE_DATE_EPOCH` and the
//! test database passed through when one is set.

use std::fmt::Display;
use std::path::Path;

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

/// The `SOURCE_DATE_EPOCH` most tests fix the clock at, in seconds.
pub const EPOCH: &str = "1792504800";

/// The environment a test runs `jadpo` in, and what is done to its output.
#[derive(Clone, Debug, Default)]
pub struct Jadpo {
    env: Environment,
    without_run_time: bool,
}

impl Jadpo {
    /// Starts from `env` instead of an empty environment.
    pub fn with(env: Environment) -> Jadpo {
        Jadpo {
            env,
            without_run_time: false,
        }
    }

    pub fn var(mut self, key: &str, value: &str) -> Jadpo {
        self.env = self.env.with_var(key, value);
        self
    }

    pub fn vars(self, vars: &[(&str, &str)]) -> Jadpo {
        vars.iter()
            .fold(self, |jadpo, (key, value)| jadpo.var(key, value))
    }

    /// The clock fixed at [`EPOCH`].
    pub fn dated(self) -> Jadpo {
        self.var("SOURCE_DATE_EPOCH", EPOCH)
    }

    /// The clock fixed at `seconds` since the epoch.
    pub fn dated_at(self, seconds: impl Display) -> Jadpo {
        self.var("SOURCE_DATE_EPOCH", &seconds.to_string())
    }

    /// `name` passed through from the test process when it is set there.
    pub fn forwarding(self, name: &str) -> Jadpo {
        match std::env::var(name) {
            Ok(value) => self.var(name, &value),
            Err(_) => self,
        }
    }

    /// The test database passed through when `JADPO_TEST_DATABASE_URL` is
    /// set, as CI sets it.
    pub fn test_database(self) -> Jadpo {
        self.forwarding("JADPO_TEST_DATABASE_URL")
    }

    /// Standard output without the run's duration
    /// ([`super::without_run_time`]), for snapshots.
    pub fn without_run_time(mut self) -> Jadpo {
        self.without_run_time = true;
        self
    }

    /// Runs `jadpo args` in `cwd`.
    pub fn run(&self, cwd: impl AsRef<Path>, args: &[&str]) -> Output {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let mut output = run(&args, &self.env.clone().with_cwd(cwd));
        if self.without_run_time {
            output.stdout = super::without_run_time(&output.stdout);
        }
        output
    }

    /// Runs `jadpo args` in `cwd` and fails the test unless it exits 0.
    pub fn succeeds(&self, cwd: impl AsRef<Path>, args: &[&str]) -> Output {
        let output = self.run(cwd, args);
        assert_eq!(
            output.code, 0,
            "{args:?}: {}{}",
            output.stdout, output.stderr
        );
        output
    }
}
