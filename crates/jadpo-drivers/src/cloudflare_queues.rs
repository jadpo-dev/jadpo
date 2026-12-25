//! Publishing to Cloudflare Queues (area 12, "Publishing events outward";
//! area 11, "The Cloudflare Queues driver"; chunk J5): the `publishing`
//! capability for a connection with `driver: Driver.cloudflare_queues`
//! that `publishing:` names, which sends each event a delivery hands it to
//! its queue through the Worker's producer binding, over what the Workers
//! host gives ([`QueueSend`]).
//!
//! - **What it sends.** One message a delivery, the event's body as a
//!   webhook's ([`jadpo_std::publishing::body`]) with the delivering
//!   work's `traceparent` as a member after the payload
//!   ([`jadpo_std::publishing::queue_message`]), since a message carries
//!   no headers; sent as JSON, so a Worker consuming the queue is handed
//!   the object. Its `id` is the event's own, the same on every attempt,
//!   so a consumer that keeps ids keeps it once.
//! - **What its answer says.** `send()` settling means Cloudflare wrote the
//!   message, so the delivery is done. A Worker without the binding is
//!   `misconfigured`, since the Wrangler file `jadpo build` wrote names it;
//!   a send Cloudflare refuses (over the queue's throughput, its backlog
//!   full) and one that doesn't settle within
//!   [`jadpo_std::publishing::TIMEOUT_MS`] are tried again after the
//!   delivery's backoff, as a webhook's `5xx` is, and count towards the
//!   connection's circuit breaker.

use std::rc::Rc;

use jadpo_runtime::LocalFuture;
use jadpo_runtime::capability::{Answer, Call, Capability};
use jadpo_runtime::publishing::Published;

/// Why a message wasn't sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueError {
    /// The Worker has no producer binding of that name.
    NoBinding,
    /// `send()` threw or was rejected: what it said, never the message.
    Refused(String),
    /// `send()` didn't settle in time.
    TimedOut,
}

/// What sends a message to a queue: on Workers, a producer binding's
/// `send(body, { contentType: "json" })`.
pub trait QueueSend {
    /// Sends `message`, JSON text, through binding `binding`, waiting at
    /// most `timeout_ms` for it to settle.
    fn send<'a>(
        &'a self,
        binding: &'a str,
        message: &'a str,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(), QueueError>>;
}

/// A connection's producer: the binding it sends through, and the host's
/// bindings.
pub struct Producer {
    queues: Rc<dyn QueueSend>,
    binding: String,
}

impl std::fmt::Debug for Producer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Producer")
            .field("binding", &self.binding)
            .finish_non_exhaustive()
    }
}

impl Producer {
    /// The producer sending through `binding`.
    pub fn new(queues: Rc<dyn QueueSend>, binding: &str) -> Producer {
        Producer {
            queues,
            binding: binding.to_string(),
        }
    }
}

impl Capability for Producer {
    fn call<'a>(&'a self, call: &'a Call) -> LocalFuture<'a, Answer> {
        Box::pin(async move {
            let published = match (call.operation.as_str(), Published::from_value(&call.input)) {
                (jadpo_std::publishing::PUBLISH, Some(published)) => published,
                _ => return Answer::Misconfigured,
            };
            let message = jadpo_std::publishing::queue_message(
                &published.body,
                published.traceparent.as_deref(),
            );
            match self
                .queues
                .send(&self.binding, &message, jadpo_std::publishing::TIMEOUT_MS)
                .await
            {
                Ok(()) => Answer::Value(jadpo_value::Value::Unit),
                Err(QueueError::NoBinding) => Answer::Misconfigured,
                Err(QueueError::Refused(_)) => Answer::Unavailable,
                Err(QueueError::TimedOut) => Answer::TimedOut,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    struct Scripted {
        answers: RefCell<Vec<Result<(), QueueError>>>,
        sent: RefCell<Vec<(String, String)>>,
    }

    impl QueueSend for Scripted {
        fn send<'a>(
            &'a self,
            binding: &'a str,
            message: &'a str,
            _timeout_ms: u64,
        ) -> LocalFuture<'a, Result<(), QueueError>> {
            self.sent
                .borrow_mut()
                .push((binding.to_string(), message.to_string()));
            let next = self.answers.borrow_mut().remove(0);
            Box::pin(async move { next })
        }
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    fn published() -> Published {
        Published {
            id: "0b9c".into(),
            type_name: "parcel.packed".into(),
            body: jadpo_std::publishing::body("0b9c", "parcel.packed", "{\"label\":\"a\"}"),
            traceparent: Some("00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01".into()),
            expires_at: None,
        }
    }

    #[test]
    fn each_event_is_one_message_with_its_trace_through_the_binding() {
        let queues = Rc::new(Scripted::default());
        queues.answers.borrow_mut().push(Ok(()));
        let producer = Producer::new(Rc::clone(&queues) as Rc<dyn QueueSend>, "PARTNER_QUEUE");
        let answer = block_on(producer.call(&published().call("partner_queue")));
        assert!(
            matches!(answer, Answer::Value(jadpo_value::Value::Unit)),
            "{answer:?}"
        );
        let sent = queues.sent.borrow();
        let [(binding, message)] = sent.as_slice() else {
            panic!("one message: {sent:?}");
        };
        assert_eq!(binding, "PARTNER_QUEUE");
        let message: serde_json::Value = serde_json::from_str(message).expect("JSON");
        assert_eq!(
            message,
            serde_json::json!({
                "id": "0b9c",
                "type": "parcel.packed",
                "data": {"label": "a"},
                "traceparent": "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
            })
        );
    }

    #[test]
    fn a_missing_binding_is_misconfigured_and_a_refusal_is_tried_again() {
        for (error, expected) in [
            (QueueError::NoBinding, "Misconfigured"),
            (
                QueueError::Refused("Too Many Requests".into()),
                "Unavailable",
            ),
            (QueueError::TimedOut, "TimedOut"),
        ] {
            let queues = Rc::new(Scripted::default());
            queues.answers.borrow_mut().push(Err(error));
            let producer = Producer::new(queues as Rc<dyn QueueSend>, "PARTNER_QUEUE");
            let answer = block_on(producer.call(&published().call("partner_queue")));
            assert_eq!(format!("{answer:?}"), expected);
        }
    }

    #[test]
    fn anything_but_a_published_event_is_misconfigured() {
        let queues = Rc::new(Scripted::default());
        let producer = Producer::new(Rc::clone(&queues) as Rc<dyn QueueSend>, "PARTNER_QUEUE");
        let call = Call::new(
            "partner_queue",
            jadpo_std::publishing::PUBLISH,
            jadpo_value::Value::Unit,
            jadpo_runtime::capability::Repeat::Keyed,
        );
        assert!(matches!(
            block_on(producer.call(&call)),
            Answer::Misconfigured
        ));
        assert!(queues.sent.borrow().is_empty());
    }
}
