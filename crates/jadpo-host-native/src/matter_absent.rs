//! The native host built without its `matter` feature: a deployable whose
//! plan doesn't keep the Matter connection (area 11, "Where it runs"),
//! which `jadpo build` builds without rs-matter. It holds no fabric, so
//! nothing below runs a controller; a plan that does keep the connection
//! stops the start, since only a host built with `matter` can run it.
//!
//! Each item has the signature of the one in `matter.rs` that a
//! deployable's start and its workers call, so they read the same either
//! way.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value;

/// A fabric, of which a host without Matter never holds one.
#[derive(Debug)]
pub enum MatterFabric {}

impl MatterFabric {
    /// The Matter connection's name.
    pub fn connection(&self) -> &str {
        match *self {}
    }

    /// Takes back what a border router announced, which it never is.
    pub fn stop_routing(&self) {
        match *self {}
    }

    /// The controller the runtime's workers call.
    pub fn controller(self: &Arc<MatterFabric>) -> Rc<dyn jadpo_runtime::fabric::Controller> {
        match **self {}
    }
}

/// `Ok(None)` when `plan` keeps no Matter connection; else the problem
/// that stops the start, naming the connection: this host was built
/// without the controller it needs.
pub fn fabric(
    plan: &jadpo_std::RuntimePlan,
    _values: &jadpo_runtime::config::ConfigValues,
    _now_unix: u64,
) -> Result<Option<Arc<MatterFabric>>, Value> {
    match jadpo_std::connections::matter(&plan.connections) {
        None => Ok(None),
        Some(connection) => Err(jadpo_runtime::deployable::problem(
            "matter_unbuilt",
            format!(
                "`{connection}` is a Matter connection, but this server was built without Matter's controller. Build it with `jadpo build`, which builds the controller into a deployable that reaches Matter."
            ),
        )),
    }
}

/// A server without Matter is given no permission for a border router.
#[derive(Debug)]
pub struct Permitted;

pub fn keep_permissions() -> std::io::Result<Permitted> {
    Ok(Permitted)
}

/// Never a border router, which only a Matter connection makes a server.
pub fn border_router<'a>(
    _plan: &jadpo_std::RuntimePlan,
    _fabric: Option<&'a Arc<MatterFabric>>,
    _permitted: Permitted,
) -> Result<Option<&'a str>, Vec<Value>> {
    Ok(None)
}

/// The folder `jadpo matter`'s sockets are in; a host without Matter opens
/// none there.
pub fn folder(_var: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    std::env::temp_dir().join("jadpo-matter")
}

/// The socket `jadpo matter` asks the app named `network` through.
pub fn socket(folder: &Path, network: &str) -> PathBuf {
    crate::control::socket(folder, network)
}

/// Never called: there is no fabric to answer of.
pub fn listen(_path: &Path, fabric: &Arc<MatterFabric>) -> Result<crate::control::Control, String> {
    match **fabric {}
}

/// The seconds since 1970 now, by the system clock.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_std::connections::{Connection, ConnectionDriver};
    use jadpo_std::matter;

    #[test]
    fn a_plan_keeping_matter_stops_a_host_built_without_it() {
        let values = jadpo_runtime::config::ConfigValues::default();
        let mut plan = jadpo_std::RuntimePlan::default();
        assert!(matches!(fabric(&plan, &values, now_unix()), Ok(None)));
        let matter = matter::MatterPlan {
            fabric: 0,
            label: "Willow Lane".to_string(),
            interface: None,
            test_devices: false,
            wifi: None,
            thread: None,
            device_json: None,
            events: matter::MatterEvents::default(),
            timeout_ms: matter::TIMEOUT_MS,
            rate_limit: (matter::RATE_COMMANDS, matter::RATE_WITHIN_MS),
            retention: None,
            min_interval_ms: matter::MIN_INTERVAL_MS,
            max_interval_ms: matter::MAX_INTERVAL_MS,
        };
        plan.connections.push(Connection::new(
            "home",
            ConnectionDriver::Matter(Box::new(matter)),
        ));
        let Err(problem) = fabric(&plan, &values, now_unix()) else {
            panic!("a plan keeping `home` started without Matter");
        };
        assert_eq!(problem["problem"], "matter_unbuilt", "{problem}");
        assert!(
            problem["message"]
                .as_str()
                .is_some_and(|message| message.starts_with("`home` is a Matter connection")),
            "{problem}"
        );
    }
}
