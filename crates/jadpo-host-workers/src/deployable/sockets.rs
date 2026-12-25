//! A Worker's sockets' Durable Object (area 7, "Where it runs"; chunk WS3;
//! docs/compiler-runtime.md §2.6, "WebSockets on Workers"): the object that
//! holds each channel's key's sockets with Cloudflare's WebSocket
//! hibernation, so a quiet socket costs no running time, and what it does
//! with each of its events, on a host of its own as an invocation is
//! served, through the runtime's `Serving`, as natively.
//!
//! - [`hand_over`]: the Worker, once the runtime let a socket open, hands
//!   it to the object for its channel's key, by name, as the runtime keeps
//!   it, and answers the upgrade with the object's 101.
//! - [`fetch`]: the object accepts the socket for hibernation, keeps it
//!   with it, runs its `opened:` before any message and answers 101 with
//!   the client's end; or sends a channel's messages, committed, to each
//!   socket it holds.
//! - [`message`]: each text frame read as natively, answered through the
//!   runtime as a request of its own, one at a time in the order they came
//!   ([`crate::sockets::in_turn`]); `{"type":"ping"}` is Cloudflare's to
//!   answer without waking the object.
//! - [`close`] and [`error`]: the socket's `closed:`, once whatever it was
//!   running has finished.
//! - [`alarm`]: the minute's checks and the silence closing: each socket
//!   heard from nothing for 90 seconds closed with 1000, and each a minute
//!   past its caller's last lookup looked up again, its `closed:` run for
//!   either; then the alarm set for the next that is due.
//!
//! Cloudflare holds what an object sends, so on Workers no socket is
//! closed with 1013 for reading slowly, and it answers a WebSocket ping
//! itself without telling the object, so there only a message or
//! `{"type": "ping"}` keeps a socket from its silence.

use std::rc::Rc;

use jadpo_runtime::Host;
use jadpo_runtime::http::{self, Response};
use jadpo_runtime::serve::Serving;
use jadpo_runtime::socket::{self, Asked, Close, Ended, Opened, Sent, Socketed};
use jadpo_std::http::SOCKET_FRAME_LIMIT;
use js_sys::{Array, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

use super::{Deployable, Isolate, drivers, isolate, ready, serving, target, write};
use crate::WorkersHost;
use crate::sockets::{
    AutoResponse, Due, Held, HeldSocket, KEPT_HEADER, OPEN_PATH, PING, SEND_PATH, State,
    WebSocketPair, due, fits, in_turn, namespace, next_alarm,
};

/// Hands the socket the runtime let open on `host`, `opened`, to the
/// object for its channel's key: the object's answer, its 101 holding the
/// client's end, or the response the upgrade is refused with when it
/// can't be, 503 `unavailable`.
pub(super) async fn hand_over(
    host: &WorkersHost,
    opened: &Opened,
) -> Result<JsValue, Box<Response>> {
    let (Some(namespace), Some(kept)) = (namespace(host.env()), socket::keep(opened)) else {
        return Err(Box::new(http::unavailable(host)));
    };
    let name = socket::object_name(opened);
    crate::sockets::hand_over(&namespace, &name, &kept.to_string())
        .await
        .map_err(|_| Box::new(http::unavailable(host)))
}

/// One event of a sockets' object, on a host of its own: the isolate it
/// runs in, once it has started and its stores are current.
struct Event {
    host: Rc<WorkersHost>,
    isolate: Option<Rc<Isolate>>,
    state: State,
}

impl Event {
    /// The event given the Worker's `env` and the object's `state`.
    async fn new(deployable: &Deployable, env: JsValue, state: JsValue) -> Event {
        let host = WorkersHost::new(env, state.clone());
        let started = isolate(deployable, &host);
        let Some(isolate) = started else {
            return Event {
                host: Rc::new(host),
                isolate: None,
                state: state.unchecked_into(),
            };
        };
        let host = host
            .with_drivers_built_by(drivers(&isolate.program))
            .with_rate_limits(isolate.rate_limits.clone())
            .with_log(isolate.log)
            .with_telemetry(isolate.telemetry.clone());
        let current = ready(deployable, &host, &isolate).await;
        Event {
            host: Rc::new(host),
            isolate: current.then_some(isolate),
            state: state.unchecked_into(),
        }
    }

    /// The program served on its host, once its isolate is ready.
    fn serving(&self) -> Option<Serving> {
        let isolate = self.isolate.as_ref()?;
        Some(serving(isolate, Rc::clone(&self.host)))
    }

    fn now(&self) -> i64 {
        self.host.now_ms().unwrap_or(0)
    }
}

/// The sockets' object's `fetch` for `deployable`: a promise of its answer
/// to `request`, the Worker's, which only the Worker reaches.
pub fn fetch(deployable: &Deployable, request: JsValue, env: JsValue, state: JsValue) -> JsValue {
    let deployable = *deployable;
    future_to_promise(async move {
        let answered = fetched(&deployable, request, env, state).await;
        match answered {
            Fetched::Runtime(response) => write(*response).await,
            Fetched::Socket(answer) => Ok(answer),
        }
    })
    .into()
}

/// What the object answers the Worker.
enum Fetched {
    Runtime(Box<Response>),
    Socket(JsValue),
}

async fn fetched(
    deployable: &Deployable,
    request: JsValue,
    env: JsValue,
    state: JsValue,
) -> Fetched {
    let event = Event::new(deployable, env, state).await;
    let Ok(request) = request.dyn_into::<web_sys::Request>() else {
        return Fetched::Runtime(Box::new(http::unreadable(event.host.as_ref())));
    };
    let (path, _) = target(&request.url());
    match path.as_str() {
        OPEN_PATH => open(&event, &request).await,
        SEND_PATH => {
            send(&event, &request).await;
            let init = web_sys::ResponseInit::new();
            init.set_status(204);
            Fetched::Socket(
                web_sys::Response::new_with_opt_str_and_init(None, &init)
                    .map_or(JsValue::UNDEFINED, JsValue::from),
            )
        }
        _ => Fetched::Runtime(Box::new(http::unreadable(event.host.as_ref()))),
    }
}

/// The socket `request` hands over, accepted for hibernation and kept with
/// what it holds, its `opened:` run before any message: 101 with the
/// client's end. A socket whose kept form doesn't fit what Cloudflare
/// keeps with one, its upgrade's headers too long, is refused 400
/// `invalid_request`; past the sockets an object holds, 503 `unavailable`
/// with `Retry-After`.
async fn open(event: &Event, request: &web_sys::Request) -> Fetched {
    let host = event.host.as_ref();
    let kept = request
        .headers()
        .get(KEPT_HEADER)
        .ok()
        .flatten()
        .and_then(|encoded| jadpo_value::encoding::from_base64(&encoded))
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    let Some((kept, opened)) = kept.and_then(|kept| Some((kept.clone(), socket::kept(&kept)?)))
    else {
        return Fetched::Runtime(Box::new(http::unreadable(host)));
    };
    let Some(serving) = event.serving() else {
        return Fetched::Runtime(Box::new(http::unavailable(host)));
    };
    let now = event.now();
    let held = Held {
        socket: kept,
        heard: now,
        checked: now,
        ended: false,
    };
    if !fits(&held.text()) {
        return Fetched::Runtime(Box::new(http::unreadable(host)));
    }
    let Some((client, server)) = WebSocketPair::new().ok().and_then(|pair| pair.ends()) else {
        return Fetched::Runtime(Box::new(http::unavailable(host)));
    };
    if event.state.accept_web_socket(&server).is_err() {
        return Fetched::Runtime(Box::new(http::sockets_full(host)));
    }
    if let Ok(pair) = AutoResponse::new(PING, socket::PONG) {
        let _ = event.state.set_web_socket_auto_response(&pair);
    }
    if !held.keep(&server) {
        let _ = server.close(Close::FAULT.code, Close::FAULT.reason);
        return Fetched::Socket(switching(&client));
    }
    // No message is read until `opened:` has committed, nor a channel's
    // message sent: they wait their turn behind it.
    let opening = OnSocket {
        host: Rc::clone(&event.host),
        serving: Rc::new(serving),
        socket: server,
        opened,
    };
    let id = opening.opened.id.clone();
    let _ = JsFuture::from(in_turn(
        &id,
        Box::pin(async move { opening.open(held).await }),
    ))
    .await;
    schedule(&event.state, now + jadpo_std::http::SOCKET_CHECK_MS as i64).await;
    Fetched::Socket(switching(&client))
}

/// 101 holding `client`, the socket's client's end.
fn switching(client: &JsValue) -> JsValue {
    let init = web_sys::ResponseInit::new();
    init.set_status(101);
    let _ = Reflect::set(init.as_ref(), &JsValue::from_str("webSocket"), client);
    web_sys::Response::new_with_opt_str_and_init(None, &init)
        .map_or(JsValue::UNDEFINED, JsValue::from)
}

/// The channel's messages `request` holds, a JSON list of frames in the
/// order they were sent, sent to each socket the object holds, each in
/// its turn, so a socket still running its `opened:` or a message hears
/// them once it has.
async fn send(event: &Event, request: &web_sys::Request) {
    let Some(body) = request.text().ok().map(JsFuture::from) else {
        return;
    };
    let Some(frames) = body
        .await
        .ok()
        .and_then(|body| body.as_string())
        .and_then(|body| serde_json::from_str::<Vec<String>>(&body).ok())
    else {
        return;
    };
    let frames = Rc::new(frames);
    let mut turns = Vec::new();
    for held in held_sockets(&event.state) {
        let Some(id) = held_id(&held) else {
            continue;
        };
        let frames = Rc::clone(&frames);
        turns.push(in_turn(
            &id,
            Box::pin(async move {
                if Held::of(&held).is_some_and(|kept| !kept.ended) {
                    for frame in frames.iter() {
                        let _ = held.send(frame);
                    }
                }
            }),
        ));
    }
    all(turns).await;
}

/// The sockets' object's `webSocketMessage` for `deployable`: `message`,
/// from `socket`, answered in its turn.
pub fn message(
    deployable: &Deployable,
    socket: JsValue,
    message: JsValue,
    env: JsValue,
    state: JsValue,
) -> JsValue {
    let deployable = *deployable;
    let socket: HeldSocket = socket.unchecked_into();
    let Some(id) = held_id(&socket) else {
        let _ = socket.close(Close::FAULT.code, Close::FAULT.reason);
        return JsValue::UNDEFINED;
    };
    in_turn(
        &id,
        Box::pin(async move {
            let Some(on) = OnSocket::of(&deployable, socket, env, state).await else {
                return;
            };
            on.answer(message).await;
        }),
    )
    .into()
}

/// The sockets' object's `webSocketClose` for `deployable`: the client
/// closed `socket` with `code` and `reason`, 1005 for none and 1006 for a
/// connection that dropped, and its `closed:` runs once what it was
/// running has finished. Cloudflare answers the client's close itself.
pub fn close(
    deployable: &Deployable,
    socket: JsValue,
    code: u16,
    reason: String,
    env: JsValue,
    state: JsValue,
) -> JsValue {
    ended(deployable, socket, Ended { code, reason }, env, state)
}

/// The sockets' object's `webSocketError` for `deployable`: `socket`'s
/// connection failed, which ends it as a connection that dropped.
pub fn error(deployable: &Deployable, socket: JsValue, env: JsValue, state: JsValue) -> JsValue {
    ended(deployable, socket, Ended::dropped(), env, state)
}

/// `socket` ended by its client, as `how` says: its `closed:` in its turn,
/// unless Jadpo ended it first.
fn ended(
    deployable: &Deployable,
    socket: JsValue,
    how: Ended,
    env: JsValue,
    state: JsValue,
) -> JsValue {
    let deployable = *deployable;
    let socket: HeldSocket = socket.unchecked_into();
    let Some(id) = held_id(&socket) else {
        return JsValue::UNDEFINED;
    };
    in_turn(
        &id,
        Box::pin(async move {
            let Some(on) = OnSocket::of(&deployable, socket, env, state).await else {
                return;
            };
            let Some(mut held) = Held::of(&on.socket).filter(|held| !held.ended) else {
                return;
            };
            held.ended = true;
            let _ = held.keep(&on.socket);
            on.closed(how).await;
        }),
    )
    .into()
}

/// The sockets' object's `alarm` for `deployable`: each socket it holds
/// closed for silence or checked as is due, in its turn, then the alarm
/// set for the next that is due; a minute from now while its isolate
/// can't serve.
pub fn alarm(deployable: &Deployable, env: JsValue, state: JsValue) -> JsValue {
    let deployable = *deployable;
    future_to_promise(async move {
        let event = Event::new(&deployable, env, state).await;
        let now = event.now();
        let Some(serving) = event.serving() else {
            if !held_sockets(&event.state).is_empty() {
                schedule(&event.state, now + jadpo_std::http::SOCKET_CHECK_MS as i64).await;
            }
            return Ok(JsValue::UNDEFINED);
        };
        let serving = Rc::new(serving);
        let mut turns = Vec::new();
        for held in held_sockets(&event.state) {
            let Some(id) = held_id(&held) else {
                continue;
            };
            let Some(opened) = Held::of(&held).and_then(|kept| socket::kept(&kept.socket)) else {
                continue;
            };
            let on = OnSocket {
                host: Rc::clone(&event.host),
                serving: Rc::clone(&serving),
                socket: held,
                opened,
            };
            let auto = heard_by_cloudflare(&event.state, &on.socket);
            turns.push(in_turn(
                &id,
                Box::pin(async move { on.checked(now, auto).await }),
            ));
        }
        all(turns).await;
        let next = next_alarm(held_sockets(&event.state).iter().filter_map(|held| {
            let kept = Held::of(held).filter(|kept| !kept.ended)?;
            let auto = heard_by_cloudflare(&event.state, held).unwrap_or(kept.heard);
            Some((kept.heard.max(auto), kept.checked))
        }));
        if let Some(next) = next {
            set_alarm(&event.state, next).await;
        }
        Ok(JsValue::UNDEFINED)
    })
    .into()
}

/// A socket the object holds, with what its events run through.
struct OnSocket {
    host: Rc<WorkersHost>,
    serving: Rc<Serving>,
    socket: HeldSocket,
    opened: Opened,
}

impl OnSocket {
    /// `socket`, as it was kept, for an event given `env` and `state`;
    /// `None`, the socket closed with 1011, when what it holds can't be
    /// read or its isolate can't serve.
    async fn of(
        deployable: &Deployable,
        socket: HeldSocket,
        env: JsValue,
        state: JsValue,
    ) -> Option<OnSocket> {
        let event = Event::new(deployable, env, state).await;
        let opened = Held::of(&socket).and_then(|held| socket::kept(&held.socket));
        let (Some(serving), Some(opened)) = (event.serving(), opened) else {
            let _ = socket.close(Close::FAULT.code, Close::FAULT.reason);
            return None;
        };
        Some(OnSocket {
            host: Rc::clone(&event.host),
            serving: Rc::new(serving),
            socket,
            opened,
        })
    }

    /// Runs its `opened:`, which closes it with 1011 when it fails, `held`
    /// marked ended then and its `closed:` run.
    async fn open(self, held: Held) {
        if !self.opened.on_open {
            return;
        }
        let request = socket::hook_request(&self.opened, None);
        let caller = self.opened.caller.0.clone().map(|caller| *caller);
        let response = self.serving.hook(&request, caller).await;
        if let Some(Socketed::Closes(close)) = response.socket.as_deref() {
            self.end(held, *close).await;
        }
    }

    /// The client's frame `message`, answered as natively: a binary frame
    /// closes with 1003, one past 64 KiB with 1009 and one that isn't a
    /// message with 1007; a ping is answered; a message runs as a request
    /// of its own and is answered with its reply or its failure, or closes
    /// the socket when its caller is no longer let in.
    async fn answer(self, message: JsValue) {
        let Some(mut held) = Held::of(&self.socket).filter(|held| !held.ended) else {
            return;
        };
        let Some(text) = message.as_string() else {
            return self.end(held, Close::BINARY).await;
        };
        if text.len() > SOCKET_FRAME_LIMIT {
            return self.end(held, Close::TOO_LARGE).await;
        }
        let sent = match socket::read(text.as_bytes()) {
            Err(close) => return self.end(held, close).await,
            Ok(Asked::Ping) => {
                held.heard = self.now();
                Sent::Frame(socket::PONG.to_string())
            }
            Ok(Asked::Message { id, data }) => {
                let request = socket::request(&self.opened, id.as_deref(), &data);
                let response = self.serving.handle(&request).await;
                // The message's lookup was this minute's check.
                held.heard = self.now();
                held.checked = held.heard;
                socket::reply(id.as_deref(), &response)
            }
        };
        match sent {
            Sent::Frame(frame) => {
                let _ = self.socket.send(&frame);
                let _ = held.keep(&self.socket);
            }
            Sent::Close(close) => self.end(held, close).await,
        }
    }

    /// What the alarm at `now` finds due: closed for 90 seconds of
    /// silence, counting the last ping Cloudflare answered, at `auto`, or
    /// its caller looked up again a minute after the last lookup.
    async fn checked(self, now: i64, auto: Option<i64>) {
        let Some(mut held) = Held::of(&self.socket).filter(|held| !held.ended) else {
            return;
        };
        held.heard = held.heard.max(auto.unwrap_or(held.heard));
        match due(held.heard, held.checked, now) {
            Due::Idle => self.end(held, Close::IDLE).await,
            Due::Check => match self.serving.check(&self.opened.request).await {
                Some(close) => self.end(held, close).await,
                None => {
                    held.checked = now;
                    let _ = held.keep(&self.socket);
                }
            },
            Due::Nothing => {
                let _ = held.keep(&self.socket);
            }
        }
    }

    /// Ends the socket with `close`: marked ended, so nothing runs its
    /// `closed:` again, closed, and its `closed:` run.
    async fn end(self, mut held: Held, close: Close) {
        held.ended = true;
        let _ = held.keep(&self.socket);
        let _ = self.socket.close(close.code, close.reason);
        self.closed(Ended::from(close)).await;
    }

    /// Its `closed:`, given how it ended, run as the caller its upgrade
    /// signed in. Best effort, as natively: one that fails is logged as a
    /// request is, and isn't run again.
    async fn closed(&self, how: Ended) {
        if !self.opened.on_close {
            return;
        }
        let request = socket::hook_request(&self.opened, Some(&how));
        let caller = self.opened.caller.0.clone().map(|caller| *caller);
        let _ = self.serving.hook(&request, caller).await;
    }

    fn now(&self) -> i64 {
        self.host.now_ms().unwrap_or(0)
    }
}

/// Every socket `state` holds.
fn held_sockets(state: &State) -> Vec<HeldSocket> {
    state
        .get_web_sockets()
        .map(|sockets| {
            sockets
                .iter()
                .map(|socket| socket.unchecked_into::<HeldSocket>())
                .collect()
        })
        .unwrap_or_default()
}

/// The id of the socket `socket` holds, by which its turns are taken.
fn held_id(socket: &HeldSocket) -> Option<String> {
    let held = Held::of(socket)?;
    Some(held.socket.get("id")?.as_str()?.to_string())
}

/// When Cloudflare last answered `socket`'s ping itself, in milliseconds
/// since 1970.
fn heard_by_cloudflare(state: &State, socket: &HeldSocket) -> Option<i64> {
    let at = state.auto_response_timestamp(socket).ok()?;
    let at = at.dyn_into::<js_sys::Date>().ok()?.get_time();
    // A whole number of milliseconds, well inside an `i64`.
    (at.is_finite() && at >= 0.0).then_some(at as i64)
}

/// Sets the object's alarm for `at`, unless it is set sooner already.
async fn schedule(state: &State, at: i64) {
    let storage = state.storage();
    let set = match storage.get_alarm() {
        Ok(promise) => JsFuture::from(promise)
            .await
            .ok()
            .and_then(|at| at.as_f64()),
        Err(_) => None,
    };
    if set.is_none_or(|set| set > at as f64) {
        set_alarm(state, at).await;
    }
}

/// Sets the object's alarm for `at`.
async fn set_alarm(state: &State, at: i64) {
    if let Ok(promise) = state.storage().set_alarm(at as f64) {
        let _ = JsFuture::from(promise).await;
    }
}

/// Waits for each of `turns`.
async fn all(turns: Vec<Promise>) {
    let turns: Array = turns.into_iter().collect();
    let _ = JsFuture::from(Promise::all_settled(&turns)).await;
}
