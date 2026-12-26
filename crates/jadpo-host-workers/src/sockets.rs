//! WebSockets on Workers (area 7, "Where it runs"; chunk WS3;
//! docs/compiler-runtime.md §2.6, "WebSockets on Workers"): what a Worker
//! holds each socket in, a SQLite-backed Durable Object, and Jadpo's own
//! bindings to Cloudflare's WebSocket hibernation API.
//!
//! One object holds the sockets of each channel's key, named for it
//! ([`jadpo_runtime::socket::object_name`]), and a socket that hears no
//! channel has an object of its own. The Worker checks an upgrade as any
//! request and, once the runtime lets it open, hands it to that object
//! ([`hand_over`]) with the socket as the runtime keeps it, which the
//! object keeps with the socket through hibernation, at most
//! [`ATTACHMENT_LIMIT`] bytes, with when its client was last heard from
//! and when its caller was last checked ([`Held`]). A channel's message is
//! handed to its key's object once its action commits, in `waitUntil`
//! ([`deliver`]). What the object does with each event is
//! [`crate::deployable::sockets`]'s; when its alarm next rings is
//! [`next_alarm`]'s, and what it finds due then is [`due`]'s.

use std::cell::RefCell;
use std::collections::HashMap;

use jadpo_runtime::LocalFuture;
use jadpo_runtime::channel::Sent;
use jadpo_std::http::{SOCKET_CHECK_MS, SOCKET_SILENCE_MS};
use js_sys::{Array, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

/// The binding a Worker serving a `WEBSOCKET` route reaches its sockets'
/// Durable Objects through, as `jadpo build` writes it in the Wrangler
/// file.
pub const BINDING: &str = "JADPO_SOCKETS";

/// The Durable Object class the Worker's shim exports, SQLite-backed.
pub const CLASS: &str = "JadpoSockets";

/// The header an upgrade is handed to its object with: the socket as the
/// runtime keeps it, as JSON in base64. Only the Worker reaches the
/// object, through its binding, so only the Worker sets it.
pub(crate) const KEPT_HEADER: &str = "x-jadpo-socket";

/// What an object is asked to open a socket at, and to send a channel's
/// messages at: addresses of the object's own, which no client reaches.
pub(crate) const OPEN_PATH: &str = "/open";
pub(crate) const SEND_PATH: &str = "/send";
const OBJECT_ORIGIN: &str = "https://sockets.jadpo.internal";

/// The most Cloudflare keeps with one socket through hibernation, its
/// serialised attachment: 16,384 bytes (Durable Objects' WebSocket
/// documentation, checked 2026-12-25).
pub const ATTACHMENT_LIMIT: usize = 16_384;

/// The ping Cloudflare answers itself without waking the object, as
/// `jadpo client ts` sends it: its auto-response matches the text exactly,
/// so any other spelling wakes the object, which answers it as natively.
pub const PING: &str = "{\"type\":\"ping\"}";

#[wasm_bindgen]
extern "C" {
    /// A Durable Object namespace binding, `env.JADPO_SOCKETS`.
    #[derive(Debug, Clone)]
    pub(crate) type Namespace;

    #[wasm_bindgen(method, catch, js_name = idFromName)]
    fn id_from_name(this: &Namespace, name: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn get(this: &Namespace, id: &JsValue) -> Result<Stub, JsValue>;

    /// The object an id names.
    #[derive(Debug, Clone)]
    type Stub;

    #[wasm_bindgen(method, catch)]
    fn fetch(this: &Stub, request: &web_sys::Request) -> Result<Promise, JsValue>;

    /// An object's own state, the `ctx` its handlers are given.
    #[derive(Debug, Clone)]
    pub(crate) type State;

    /// Accepts `socket` for hibernation: Cloudflare holds it while the
    /// object sleeps, waking it for its events. Throws past 32,768.
    #[wasm_bindgen(method, catch, js_name = acceptWebSocket)]
    pub(crate) fn accept_web_socket(this: &State, socket: &HeldSocket) -> Result<(), JsValue>;

    /// Every socket it holds, one that is closing among them.
    #[wasm_bindgen(method, catch, js_name = getWebSockets)]
    pub(crate) fn get_web_sockets(this: &State) -> Result<Array, JsValue>;

    #[wasm_bindgen(method, catch, js_name = setWebSocketAutoResponse)]
    pub(crate) fn set_web_socket_auto_response(
        this: &State,
        pair: &AutoResponse,
    ) -> Result<(), JsValue>;

    /// When `socket` was last answered by the auto-response, a `Date`, or
    /// `null`.
    #[wasm_bindgen(method, catch, js_name = getWebSocketAutoResponseTimestamp)]
    pub(crate) fn auto_response_timestamp(
        this: &State,
        socket: &HeldSocket,
    ) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, getter)]
    pub(crate) fn storage(this: &State) -> Storage;

    /// An object's storage, whose alarm it is woken by.
    #[derive(Debug, Clone)]
    pub(crate) type Storage;

    #[wasm_bindgen(method, catch, js_name = getAlarm)]
    pub(crate) fn get_alarm(this: &Storage) -> Result<Promise, JsValue>;

    #[wasm_bindgen(method, catch, js_name = setAlarm)]
    pub(crate) fn set_alarm(this: &Storage, at: f64) -> Result<Promise, JsValue>;

    /// A socket an object holds.
    #[derive(Debug, Clone)]
    pub(crate) type HeldSocket;

    #[wasm_bindgen(method, catch)]
    pub(crate) fn send(this: &HeldSocket, text: &str) -> Result<(), JsValue>;

    #[wasm_bindgen(method, catch)]
    pub(crate) fn close(this: &HeldSocket, code: u16, reason: &str) -> Result<(), JsValue>;

    #[wasm_bindgen(method, catch, js_name = serializeAttachment)]
    pub(crate) fn serialize_attachment(this: &HeldSocket, value: &JsValue) -> Result<(), JsValue>;

    #[wasm_bindgen(method, catch, js_name = deserializeAttachment)]
    pub(crate) fn deserialize_attachment(this: &HeldSocket) -> Result<JsValue, JsValue>;

    /// `new WebSocketPair()`: its client's end, `0`, and its server's, `1`.
    #[derive(Debug, Clone)]
    pub(crate) type WebSocketPair;

    #[wasm_bindgen(constructor, catch)]
    pub(crate) fn new() -> Result<WebSocketPair, JsValue>;

    /// `new WebSocketRequestResponsePair(request, response)`.
    #[derive(Debug, Clone)]
    pub(crate) type AutoResponse;

    #[wasm_bindgen(constructor, catch, js_class = "WebSocketRequestResponsePair")]
    pub(crate) fn new(request: &str, response: &str) -> Result<AutoResponse, JsValue>;
}

impl WebSocketPair {
    /// Its two ends: the client's and the server's.
    pub(crate) fn ends(&self) -> Option<(JsValue, HeldSocket)> {
        let client = Reflect::get(self, &JsValue::from(0)).ok()?;
        let server = Reflect::get(self, &JsValue::from(1)).ok()?;
        Some((client, server.unchecked_into()))
    }
}

/// The sockets' binding `env` gives, when it gives one: a Worker serving a
/// `WEBSOCKET` route.
pub(crate) fn namespace(env: &JsValue) -> Option<Namespace> {
    let binding = Reflect::get(env, &JsValue::from_str(BINDING)).ok()?;
    binding
        .is_object()
        .then(|| binding.unchecked_into::<Namespace>())
}

/// The object named `name` asked for `path` with `headers` and `body`: a
/// promise of its response.
fn ask(
    namespace: &Namespace,
    name: &str,
    (method, path): (&str, &str),
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Result<Promise, JsValue> {
    let id = namespace.id_from_name(name)?;
    let stub = namespace.get(&id)?;
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    let sent = web_sys::Headers::new()?;
    for (header, value) in headers {
        sent.append(header, value)?;
    }
    init.set_headers(&sent);
    if let Some(body) = body {
        init.set_body(&JsValue::from_str(body));
    }
    let request =
        web_sys::Request::new_with_str_and_init(&format!("{OBJECT_ORIGIN}{path}"), &init)?;
    stub.fetch(&request)
}

/// Hands the socket the runtime let open, as kept (`kept`), to the object
/// named `name`: the object's answer, its 101 holding the client's end,
/// which the Worker answers the upgrade with.
pub(crate) async fn hand_over(
    namespace: &Namespace,
    name: &str,
    kept: &str,
) -> Result<JsValue, JsValue> {
    let encoded = jadpo_value::encoding::to_base64(kept.as_bytes());
    let asked = ask(
        namespace,
        name,
        ("GET", OPEN_PATH),
        &[("upgrade", "websocket"), (KEPT_HEADER, &encoded)],
        None,
    )?;
    JsFuture::from(asked).await
}

/// Hands each message of `sent`, committed, to the object holding its
/// channel's key, those to one object in one request, in the order they
/// were sent: the promises that settle once each object has taken them, a
/// refusal among them, for `waitUntil`.
pub(crate) fn deliver(namespace: &Namespace, sent: &[Sent]) -> Vec<Promise> {
    let mut objects: Vec<(String, Vec<&str>)> = Vec::new();
    for message in sent {
        let name = jadpo_runtime::socket::channel_object(&message.channel, &message.to);
        match objects.iter_mut().find(|(held, _)| *held == name) {
            Some((_, frames)) => frames.push(&message.frame),
            None => objects.push((name, vec![&message.frame])),
        }
    }
    objects
        .into_iter()
        .filter_map(|(name, frames)| {
            let body = serde_json::Value::from(frames).to_string();
            let asked = ask(namespace, &name, ("POST", SEND_PATH), &[], Some(&body)).ok()?;
            // Settling either way, so a refusal is no unhandled rejection:
            // a message is sent at most once, never again.
            Some(wasm_bindgen_futures::future_to_promise(async move {
                let _ = JsFuture::from(asked).await;
                Ok(JsValue::UNDEFINED)
            }))
        })
        .collect()
}

/// What a socket's object keeps with it through hibernation: the socket as
/// the runtime kept it, when its client was last heard from and when its
/// caller was last checked, in milliseconds since 1970, and whether it has
/// ended, its `closed:` run or running, so nothing runs it again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    pub(crate) socket: serde_json::Value,
    pub(crate) heard: i64,
    pub(crate) checked: i64,
    pub(crate) ended: bool,
}

impl Held {
    /// As the text the attachment holds.
    pub(crate) fn text(&self) -> String {
        serde_json::json!({
            "socket": self.socket,
            "heard": self.heard,
            "checked": self.checked,
            "ended": self.ended,
        })
        .to_string()
    }

    /// Read back from [`Held::text`].
    pub(crate) fn read(text: &str) -> Option<Held> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        Some(Held {
            socket: value.get("socket")?.clone(),
            heard: value.get("heard")?.as_i64()?,
            checked: value.get("checked")?.as_i64()?,
            ended: value.get("ended")?.as_bool()?,
        })
    }

    /// Kept with `socket`: `false` when Cloudflare refused it.
    pub(crate) fn keep(&self, socket: &HeldSocket) -> bool {
        socket
            .serialize_attachment(&JsValue::from_str(&self.text()))
            .is_ok()
    }

    /// What `socket` holds; `None` for one that holds nothing Jadpo kept.
    pub(crate) fn of(socket: &HeldSocket) -> Option<Held> {
        Held::read(&socket.deserialize_attachment().ok()?.as_string()?)
    }
}

/// Whether `text`, kept with a socket, fits what Cloudflare keeps with
/// one: counted as V8 writes a string, a byte a character while each is
/// Latin-1 and two otherwise, with room for its framing.
pub(crate) fn fits(text: &str) -> bool {
    let latin = text.chars().all(|c| u32::from(c) <= 0xFF);
    let bytes = if latin {
        text.chars().count()
    } else {
        text.encode_utf16().count() * 2
    };
    bytes + 64 <= ATTACHMENT_LIMIT
}

/// What an object's alarm finds due for a socket last heard from at
/// `heard` and checked at `checked`, at `now`, all in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// 90 seconds of silence: closed with 1000 `idle`.
    Idle,
    /// A minute since its caller was looked up: looked up again.
    Check,
    Nothing,
}

/// What is due at `now` for a socket heard from at `heard` and checked at
/// `checked` (area 7, "Keeping it open" and "Staying signed in").
pub(crate) fn due(heard: i64, checked: i64, now: i64) -> Due {
    if now.saturating_sub(heard) >= SOCKET_SILENCE_MS as i64 {
        Due::Idle
    } else if now.saturating_sub(checked) >= SOCKET_CHECK_MS as i64 {
        Due::Check
    } else {
        Due::Nothing
    }
}

/// When an object holding sockets each heard from and checked at the
/// times `held` gives next has something due: the soonest of each one's
/// silence running out and its next check; `None` with none.
pub(crate) fn next_alarm(held: impl IntoIterator<Item = (i64, i64)>) -> Option<i64> {
    held.into_iter()
        .map(|(heard, checked)| {
            heard
                .saturating_add(SOCKET_SILENCE_MS as i64)
                .min(checked.saturating_add(SOCKET_CHECK_MS as i64))
        })
        .min()
}

thread_local! {
    /// Each socket's work, in the order its events came: a promise that
    /// settles once the last of it has run, by the socket's id, with the
    /// turn it was taken at. Messages from one socket run one at a time
    /// (area 7, "The messages"), though Cloudflare hands an object the
    /// next event while the last waits on the network.
    static TURNS: RefCell<HashMap<String, (u64, Promise)>> = RefCell::new(HashMap::new());
    static TURN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Runs `work` for socket `id` once the work its earlier events started
/// has run: a promise that settles once it has.
pub(crate) fn in_turn(id: &str, work: LocalFuture<'static, ()>) -> Promise {
    let turn = TURN.with(|turn| {
        let next = turn.get().wrapping_add(1);
        turn.set(next);
        next
    });
    let before = TURNS.with(|turns| turns.borrow().get(id).map(|(_, promise)| promise.clone()));
    let key = id.to_string();
    let promise = wasm_bindgen_futures::future_to_promise(async move {
        if let Some(before) = before {
            let _ = JsFuture::from(before).await;
        }
        work.await;
        // The last of the socket's work forgets its turns.
        TURNS.with(|turns| {
            let mut turns = turns.borrow_mut();
            if turns.get(&key).is_some_and(|(taken, _)| *taken == turn) {
                turns.remove(&key);
            }
        });
        Ok(JsValue::UNDEFINED)
    });
    TURNS.with(|turns| {
        turns
            .borrow_mut()
            .insert(id.to_string(), (turn, promise.clone()))
    });
    promise
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A socket is closed for 90 seconds of silence, and looked up again a
    /// minute after its last lookup.
    #[test]
    fn silence_closes_and_a_minute_checks() {
        let at = 1_798_000_000_000;
        assert_eq!(due(at, at, at + 59_999), Due::Nothing);
        assert_eq!(due(at, at, at + 60_000), Due::Check);
        assert_eq!(due(at + 50_000, at, at + 60_000), Due::Check);
        assert_eq!(due(at, at + 60_000, at + 89_999), Due::Nothing);
        assert_eq!(due(at, at + 60_000, at + 90_000), Due::Idle);
        // Silence comes first.
        assert_eq!(due(at, at, at + 200_000), Due::Idle);
    }

    /// The alarm rings at the soonest of each socket's silence running out
    /// and its next lookup.
    #[test]
    fn the_alarm_rings_for_the_soonest() {
        let at = 1_798_000_000_000;
        assert_eq!(next_alarm([]), None);
        assert_eq!(next_alarm([(at, at)]), Some(at + 60_000));
        // Heard from long ago, checked lately: its silence ends first.
        assert_eq!(next_alarm([(at, at + 50_000)]), Some(at + 90_000));
        assert_eq!(
            next_alarm([(at + 10_000, at + 10_000), (at, at + 5_000)]),
            Some(at + 65_000)
        );
    }

    /// What is kept with a socket reads back, and one past what Cloudflare
    /// keeps is told apart.
    #[test]
    fn what_a_socket_holds_reads_back_and_its_size_is_known() {
        let held = Held {
            socket: serde_json::json!({"id": "s-1"}),
            heard: 5,
            checked: 6,
            ended: false,
        };
        assert_eq!(Held::read(&held.text()), Some(held));
        assert_eq!(Held::read("{}"), None);
        assert!(fits(&"a".repeat(16_000)));
        assert!(!fits(&"a".repeat(16_384)));
        assert!(fits(&"é".repeat(16_000)));
        assert!(!fits(&"☃".repeat(8_200)));
    }
}
