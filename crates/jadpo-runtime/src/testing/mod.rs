//! What `jadpo test` runs on: fakes, recordings, crash points, the outcome-
//! and-effect record, test steps and one run of one test; and what `jadpo pages check`
//! looks at an app's pages with.

#[cfg(feature = "testing")]
pub mod crashes;
#[cfg(feature = "testing")]
pub mod fakes;
#[cfg(feature = "testing")]
pub mod looking;
#[cfg(feature = "testing")]
pub mod prompt_recordings;
#[cfg(feature = "testing")]
pub mod record;
#[cfg(feature = "testing")]
pub mod recorded;
#[cfg(feature = "testing")]
pub mod test_authenticator;
#[cfg(feature = "testing")]
pub mod test_run;
#[cfg(feature = "testing")]
pub mod test_steps;
