//! Cloudflare Queues' producer bindings (area 12, "Publishing events
//! outward"; chunk J5): what a connection with `driver:
//! Driver.cloudflare_queues` that `publishing:` names sends through. Each
//! is a binding of the Worker's own, which `jadpo build` writes into the
//! Wrangler file under `queues: { producers }`, and `send(body, {
//! contentType: "json" })` on it settles once Cloudflare has written the
//! message.

use jadpo_drivers::cloudflare_queues::{QueueError, QueueSend};
use jadpo_runtime::LocalFuture;
use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::{js, timer};

/// The Worker's producer bindings, read from its `env`.
pub(crate) struct WorkersQueues {
    pub(crate) env: JsValue,
}

impl QueueSend for WorkersQueues {
    fn send<'a>(
        &'a self,
        binding: &'a str,
        message: &'a str,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(), QueueError>> {
        Box::pin(async move {
            let queue = Reflect::get(&self.env, &JsValue::from_str(binding))
                .ok()
                .filter(JsValue::is_object)
                .ok_or(QueueError::NoBinding)?;
            let send = Reflect::get(&queue, &JsValue::from_str("send"))
                .ok()
                .and_then(|send| send.dyn_into::<Function>().ok())
                .ok_or(QueueError::NoBinding)?;
            // Sent as JSON, so a consumer is handed the object.
            let body = js_sys::JSON::parse(message)
                .map_err(|error| QueueError::Refused(js::said(&error)))?;
            let options = Object::new();
            Reflect::set(
                &options,
                &JsValue::from_str("contentType"),
                &JsValue::from_str("json"),
            )
            .map_err(|error| QueueError::Refused(js::said(&error)))?;
            let sent = send
                .call2(&queue, &body, &options)
                .map_err(|error| QueueError::Refused(js::said(&error)))?;
            timer::within(timeout_ms, JsFuture::from(Promise::resolve(&sent)))
                .await
                .ok_or(QueueError::TimedOut)?
                .map(|_| ())
                .map_err(|error| QueueError::Refused(js::said(&error)))
        })
    }
}
