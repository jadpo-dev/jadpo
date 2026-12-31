//! Health (area 7, "Health"): the runtime answers `GET /health/live` and
//! `GET /health/ready` itself, outside every API, its OpenAPI document and
//! its record, and outside the rate limits, so a load balancer's probes are
//! never refused.
//!
//! - `/health/live` answers 200 while the process runs.
//! - `/health/ready` asks each store the application's entities live in to
//!   run `SELECT 1`, all within two seconds, and answers 200 when every one
//!   did, 503 otherwise; integrations are reported as unchecked, by name,
//!   but for a device's socket, `connected` or `reconnecting` (chunk WS4),
//!   and the Matter connection, with where this server stands with its
//!   fabric and how many devices answer; a standby is not ready (chunk
//!   MT1). A worker reuses its last answer for a
//!   second ([`Readiness`]), so probes, which no rate limit counts, cost
//!   each store at most one statement a second on each worker. A start
//!   that has just asked a store about its migrations counts as that
//!   check ([`Readiness::started`]).
//!
//! Both answer `HEAD` as `GET` and `OPTIONS` with `Allow`; another method
//! is 405.

use std::cell::RefCell;

use jadpo_std::http::{READY_WITHIN_MS, RouteTable};

use jadpo_value::json::write_string;

use super::{METHOD_NOT_ALLOWED, Request, Response, runtime_failure};
use crate::race::race;
use crate::{Ctx, Host};

/// What a store said within the time it had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Store {
    Ready,
    Unavailable,
}

/// How long a worker reuses its last readiness check.
pub(crate) const READY_REUSED_MS: u64 = 1_000;

/// One worker's last readiness check: when it was made, on the host's
/// monotonic clock, and its answer; and when its start began to ask the
/// stores that answered it.
#[derive(Debug, Default)]
pub(crate) struct Readiness {
    last: RefCell<Option<(u64, Response)>>,
    started: RefCell<Option<(u64, Vec<&'static str>)>>,
}

impl Readiness {
    /// The worker's start asked each of `stores` something from `at` on, and
    /// each answered, so a check within a second of `at` needn't ask again
    /// (chunk 9.4d).
    pub(crate) fn started(&self, at: u64, stores: Vec<&'static str>) {
        *self.started.borrow_mut() = Some((at, stores));
    }

    /// When the start asked `stores`, if it asked every one under a second
    /// before `now`.
    fn asked(&self, stores: &[String], now: u64) -> Option<u64> {
        let started = self.started.borrow();
        let (at, answered) = started.as_ref()?;
        (now.saturating_sub(*at) < READY_REUSED_MS
            && stores
                .iter()
                .all(|store| answered.contains(&store.as_str())))
        .then_some(*at)
    }
}

/// The health check at `/health/ready` when `ready`, else at
/// `/health/live`, answered; `/health/ready` from `ready_cache` when it
/// checked within the last second.
pub async fn answer(
    table: &RouteTable,
    ctx: &Ctx<'_>,
    request: &Request,
    request_id: &str,
    ready: bool,
    ready_cache: Option<&Readiness>,
) -> Response {
    match request.method.as_str() {
        "GET" | "HEAD" if ready => reused(table, ctx.host(), ready_cache).await,
        "GET" | "HEAD" => json(200, "{\"status\":\"live\"}".to_string()),
        "OPTIONS" => Response {
            status: 204,
            headers: vec![("allow".to_string(), ALLOW.to_string())],
            ..Response::default()
        },
        _ => {
            let mut response = runtime_failure(METHOD_NOT_ALLOWED, request_id, None);
            response
                .headers
                .push(("allow".to_string(), ALLOW.to_string()));
            response
        }
    }
}

const ALLOW: &str = "GET, HEAD, OPTIONS";

fn json(status: u16, body: String) -> Response {
    Response {
        status,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), "no-store".to_string()),
        ],
        body: body.into_bytes(),
        ..Response::default()
    }
}

/// The readiness answer, from `cache` when it is under a second old on the
/// host's monotonic clock, otherwise checked again and kept there, as old as
/// what the stores said. A host with no such clock, as a test's, checks
/// every time.
async fn reused(table: &RouteTable, host: &dyn Host, cache: Option<&Readiness>) -> Response {
    let now = host.monotonic_ms();
    if let (Some(cache), Some(now)) = (cache, now)
        && let Some((at, answer)) = &*cache.last.borrow()
        && now.saturating_sub(*at) < READY_REUSED_MS
    {
        return answer.clone();
    }
    let asked = cache
        .zip(now)
        .and_then(|(cache, now)| cache.asked(&table.stores, now));
    let answer = readiness(table, host, asked.is_some()).await;
    if let (Some(cache), Some(now)) = (cache, now) {
        *cache.last.borrow_mut() = Some((asked.unwrap_or(now), answer.clone()));
    }
    answer
}

/// `{"status":"ready","stores":{"main":"ready"},"integrations":{}}`, 200
/// when every store answered within two seconds, 503 with `not_ready`
/// otherwise. No store is asked when all of them have just `answered`.
async fn readiness(table: &RouteTable, host: &dyn Host, answered: bool) -> Response {
    let found: RefCell<Vec<Store>> = RefCell::new(Vec::new());
    let checks = async {
        for store in &table.stores {
            let said = if answered {
                Store::Ready
            } else {
                check(host, store).await
            };
            found.borrow_mut().push(said);
        }
    };
    let _ = race(checks, host.sleep(u64::from(READY_WITHIN_MS))).await;
    let found = found.into_inner();
    let mut ready = true;
    let mut stores = String::from("{");
    for (at, store) in table.stores.iter().enumerate() {
        let said = found.get(at).copied().unwrap_or(Store::Unavailable);
        ready &= said == Store::Ready;
        if at > 0 {
            stores.push(',');
        }
        write_string(store, &mut stores);
        stores.push_str(match said {
            Store::Ready => ":\"ready\"",
            Store::Unavailable => ":\"unavailable\"",
        });
    }
    stores.push('}');
    let mut integrations = String::from("{");
    for (at, integration) in table.integrations.iter().enumerate() {
        if at > 0 {
            integrations.push(',');
        }
        write_string(integration, &mut integrations);
        // A device's socket says whether it is open, and never fails the
        // check, since a device that is off isn't the server's fault
        // (area 11, "The WebSocket driver"; chunk WS4).
        // The Matter connection says where this server stands with the
        // fabric and how many devices answer; a standby isn't ready, since
        // it serves nothing (area 11, "Where it runs"; chunk MT1).
        if let Some(controller) = host.matter(integration) {
            integrations.push(':');
            integrations.push_str(&crate::fabric::health(controller.as_ref()));
            ready &= controller.standing() != jadpo_std::matter::Standing::Standby;
            continue;
        }
        // An MQTT broker's session says the same (chunk WS5).
        let state = host
            .socket(integration)
            .map(|socket| socket.state())
            .or_else(|| host.broker(integration).map(|broker| broker.state()));
        match state {
            Some(state) => {
                integrations.push_str(":\"");
                integrations.push_str(state);
                integrations.push('"');
            }
            None => integrations.push_str(":\"unchecked\""),
        }
    }
    integrations.push('}');
    let status = if ready { "ready" } else { "not_ready" };
    json(
        if ready { 200 } else { 503 },
        format!("{{\"status\":\"{status}\",\"stores\":{stores},\"integrations\":{integrations}}}"),
    )
}

/// Whether store `name` runs `SELECT 1`, one statement of its own.
async fn check(host: &dyn Host, name: &str) -> Store {
    let Some(database) = host.database(name) else {
        return Store::Unavailable;
    };
    match database.query_once("SELECT 1", &[]).await {
        Ok(_) => Store::Ready,
        Err(_) => Store::Unavailable,
    }
}
