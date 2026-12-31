//! WebSockets held natively (area 7, "WebSockets"; chunk WS1;
//! docs/compiler-runtime.md §2.6, "Sockets"): RFC 6455's frames read and
//! written on the connection hyper hands over once the runtime answers an
//! upgrade 101, each message answered through the handler as a request of
//! its own, one at a time, in the order they came.
//!
//! A frame's size is read from its head before any of its payload is held,
//! so a frame, or a message in pieces, past 64 KiB closes the socket with
//! 1009 without being read. A socket the client says nothing on for 90
//! seconds closes with 1000; once a minute one that sends nothing has its
//! caller looked up again ([`Handler::check`](crate::http::Handler::check));
//! what waits to be written past 1 MiB closes it with 1013, as does a
//! channel's message it may have missed; the server
//! holds at most [`jadpo_std::http::SOCKET_SERVER_LIMIT`] sockets; and as
//! it stops, each socket lets its running message finish and closes with
//! 1001 within the drain.

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use jadpo_runtime::LocalFuture;
use jadpo_runtime::http::Request;
use jadpo_runtime::socket::{Asked, Close, Ended, Opened, Sent, Socketed};
use jadpo_std::http::{
    SOCKET_CHECK_MS, SOCKET_FRAME_LIMIT, SOCKET_QUEUE_LIMIT, SOCKET_SERVER_LIMIT, SOCKET_SILENCE_MS,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::http::Handler;
use crate::tracked::Tracked;

/// The sockets a server holds, across its workers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sockets(Arc<AtomicUsize>);

impl Sockets {
    /// A place for one more socket, held until it is dropped; `None` when
    /// the server holds as many as it can.
    pub(crate) fn reserve(&self) -> Option<Held> {
        let held = Held(Arc::clone(&self.0));
        let before = self.0.fetch_add(1, Ordering::SeqCst);
        (before < SOCKET_SERVER_LIMIT).then_some(held)
    }

    /// How many it holds.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// One socket's place under [`SOCKET_SERVER_LIMIT`], given back as it is
/// dropped.
#[derive(Debug)]
pub(crate) struct Held(Arc<AtomicUsize>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A frame's opcodes (RFC 6455, section 5.2).
const CONTINUATION: u8 = 0x0;
const TEXT: u8 = 0x1;
const BINARY: u8 = 0x2;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xA;

/// The most a control frame carries.
const CONTROL_LIMIT: usize = 125;

/// A frame read from the client.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Frame {
    /// A whole text message, its pieces put together.
    Text(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    /// The client closes, with its code when it gave one, and its reason.
    Close(Option<u16>, String),
}

/// The client's frames, read from the bytes as they come: a message in
/// pieces is held until its last, and a frame's payload only once its head
/// has said it fits.
#[derive(Debug, Default)]
pub(crate) struct Reader {
    bytes: Vec<u8>,
    /// The text message whose pieces are coming.
    message: Option<Vec<u8>>,
}

impl Reader {
    /// Room for what the next read brings.
    fn room(&mut self) -> &mut Vec<u8> {
        &mut self.bytes
    }

    /// The next whole frame read, `None` until its bytes have all come, or
    /// the close a frame breaks the rules with.
    pub(crate) fn next(&mut self) -> Result<Option<Frame>, Close> {
        loop {
            let Some(&[first, second]) = self.bytes.get(..2) else {
                return Ok(None);
            };
            let fin = first & 0x80 != 0;
            let opcode = first & 0x0F;
            // No extension was agreed, so no reserved bit may be set; a
            // client masks every frame it sends (section 5.1).
            if first & 0x70 != 0 || second & 0x80 == 0 {
                return Err(Close::PROTOCOL);
            }
            let (length, head) = match second & 0x7F {
                126 => match self.bytes.get(2..4) {
                    Some(&[high, low]) => (u64::from(u16::from_be_bytes([high, low])), 4),
                    _ => return Ok(None),
                },
                127 => match self.bytes.get(2..10) {
                    Some(eight) => {
                        let mut length = [0u8; 8];
                        length.copy_from_slice(eight);
                        (u64::from_be_bytes(length), 10)
                    }
                    None => return Ok(None),
                },
                short => (u64::from(short), 2),
            };
            let control = opcode >= CLOSE;
            match opcode {
                CONTINUATION | TEXT | CLOSE | PING | PONG => {}
                BINARY => return Err(Close::BINARY),
                _ => return Err(Close::PROTOCOL),
            }
            if control && (!fin || length > CONTROL_LIMIT as u64) {
                return Err(Close::PROTOCOL);
            }
            if opcode == TEXT && self.message.is_some()
                || opcode == CONTINUATION && self.message.is_none()
            {
                return Err(Close::PROTOCOL);
            }
            // The limit is a message's, its pieces' together, and it is
            // known from the head alone.
            let before = if control {
                0
            } else {
                self.message.as_ref().map_or(0, Vec::len) as u64
            };
            if !control && before.saturating_add(length) > SOCKET_FRAME_LIMIT as u64 {
                return Err(Close::TOO_LARGE);
            }
            let length = usize::try_from(length).map_err(|_| Close::TOO_LARGE)?;
            let start = head + 4;
            let (Some(mask), Some(payload)) = (
                self.bytes.get(head..start),
                self.bytes.get(start..start + length),
            ) else {
                return Ok(None);
            };
            let payload: Vec<u8> = payload
                .iter()
                .zip(mask.iter().cycle())
                .map(|(byte, key)| byte ^ key)
                .collect();
            self.bytes.drain(..start + length);
            match opcode {
                PING => return Ok(Some(Frame::Ping(payload))),
                PONG => return Ok(Some(Frame::Pong)),
                CLOSE => {
                    return match payload.as_slice() {
                        [] => Ok(Some(Frame::Close(None, String::new()))),
                        [high, low, reason @ ..] => Ok(Some(Frame::Close(
                            Some(u16::from_be_bytes([*high, *low])),
                            String::from_utf8_lossy(reason).into_owned(),
                        ))),
                        [_] => Err(Close::PROTOCOL),
                    };
                }
                _ => {}
            }
            let mut message = self.message.take().unwrap_or_default();
            message.extend_from_slice(&payload);
            if fin {
                return Ok(Some(Frame::Text(message)));
            }
            self.message = Some(message);
        }
    }
}

/// A frame from the server, which masks nothing (section 5.1).
pub(crate) fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | opcode);
    match payload.len() {
        short @ 0..=125 => out.push(short as u8),
        medium @ 126..=0xFFFF => {
            out.push(126);
            out.extend_from_slice(&(medium as u16).to_be_bytes());
        }
        long => {
            out.push(127);
            out.extend_from_slice(&(long as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

/// A text frame holding `text`.
pub(crate) fn text(text: &str) -> Vec<u8> {
    frame(TEXT, text.as_bytes())
}

/// The close frame for `close`: its code, then its reason.
pub(crate) fn closing(close: Close) -> Vec<u8> {
    let mut payload = close.code.to_be_bytes().to_vec();
    payload.extend_from_slice(close.reason.as_bytes());
    frame(CLOSE, &payload)
}

/// What is waiting to be written to the client, and how much of it.
#[derive(Debug, Default)]
struct Outgoing {
    frames: VecDeque<Vec<u8>>,
    /// How much of the first frame has been written.
    written: usize,
    queued: usize,
}

impl Outgoing {
    /// `bytes` queued to be written; `false` once more than
    /// [`SOCKET_QUEUE_LIMIT`] waits, the client reading too slowly.
    fn push(&mut self, bytes: Vec<u8>) -> bool {
        self.queued += bytes.len();
        self.frames.push_back(bytes);
        self.queued <= SOCKET_QUEUE_LIMIT
    }

    /// Writes what it can without waiting: an error once the connection
    /// can't be written to.
    fn flush<W: AsyncWrite + Unpin>(&mut self, io: &mut W, cx: &mut Context<'_>) -> io::Result<()> {
        while let Some(first) = self.frames.front() {
            let rest = first.get(self.written..).unwrap_or_default();
            match Pin::new(&mut *io).poll_write(cx, rest) {
                Poll::Ready(Ok(0)) => return Err(io::ErrorKind::WriteZero.into()),
                Poll::Ready(Ok(wrote)) => {
                    self.written += wrote;
                    self.queued = self.queued.saturating_sub(wrote);
                    if self.written == first.len() {
                        self.frames.pop_front();
                        self.written = 0;
                    }
                }
                Poll::Ready(Err(error)) => return Err(error),
                Poll::Pending => return Ok(()),
            }
        }
        match Pin::new(&mut *io).poll_flush(cx) {
            Poll::Ready(Err(error)) => Err(error),
            _ => Ok(()),
        }
    }

    fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

/// What woke a socket waiting for its client.
enum Woke {
    /// The client sent this many bytes; none, it went away.
    Read(usize),
    /// The client has said nothing for 90 seconds.
    Silent,
    /// A minute since its caller was last looked up.
    Check,
    /// The server is stopping.
    Stopping,
    /// The connection can't be written to.
    Broken,
    /// More of its channel's messages wait than the queue holds.
    TooSlow,
    /// A message sent to its channel may have been missed.
    Missed,
}

/// How long the client has to answer the server's close before the
/// connection is dropped.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

/// How long a socket waits: for its client to say something before it
/// closes, and between looking its caller up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timers {
    pub(crate) silence: Duration,
    pub(crate) check: Duration,
}

impl Default for Timers {
    /// 90 seconds' silence, and a check once a minute (area 7, "Keeping
    /// it open" and "Staying signed in").
    fn default() -> Timers {
        Timers {
            silence: Duration::from_millis(SOCKET_SILENCE_MS),
            check: Duration::from_millis(SOCKET_CHECK_MS),
        }
    }
}

/// Holds the socket `opened` on `io`, sending what is `heard` of its
/// channel, until one side closes it, answering each message through
/// `handler`; it closes with 1001 once `connections`,
/// the worker's, are told to stop, a running message finished first. Its
/// route's `opened:` runs before any message is read, and its `closed:`
/// once it has ended, whatever ended it (area 7, "WebSockets").
pub(crate) async fn hold<IO: AsyncRead + AsyncWrite + Unpin>(
    mut io: IO,
    handler: Rc<dyn Handler>,
    (opened, heard): (Opened, Option<crate::channels::Heard>),
    connections: Rc<Tracked>,
    (timers, _held): (Timers, Held),
) {
    let mut out = Outgoing::default();
    // No message is read until `opened:` has committed; one that fails
    // closes the socket with 1011, which still ends with its `closed:`.
    let mut opening = Opening::Open;
    if opened.on_open {
        let request = jadpo_runtime::socket::hook_request(&opened, None);
        let caller = opened.caller.0.clone().map(|caller| *caller);
        let mut answering = handler.hook(request, caller);
        let mut broken = false;
        let response = std::future::poll_fn(|cx| {
            if !broken && out.flush(&mut io, cx).is_err() {
                broken = true;
            }
            answering.as_mut().poll(cx)
        })
        .await;
        drop(answering);
        for work in handler.take_deferred() {
            tokio::task::spawn_local(work);
        }
        if broken {
            opening = Opening::Ended(Ended::dropped());
        } else if let Some(Socketed::Closes(close)) = response.socket.as_deref() {
            out.push(closing(*close));
            finish(&mut io, &mut out).await;
            opening = Opening::Ended(Ended::from(*close));
        }
    }
    let ended = match opening {
        Opening::Open => {
            let holding = Holding {
                handler: &handler,
                opened: &opened,
                connections: &connections,
                heard,
            };
            held(&mut io, holding, timers, out).await
        }
        Opening::Ended(ended) => ended,
    };
    // Best effort: a crash, or a drain that runs out of time, ends the
    // socket without it. One that fails is logged as a request is, and
    // isn't run again.
    if opened.on_close {
        let request = jadpo_runtime::socket::hook_request(&opened, Some(&ended));
        let _ = handler
            .hook(request, opened.caller.0.clone().map(|caller| *caller))
            .await;
        for work in handler.take_deferred() {
            tokio::task::spawn_local(work);
        }
    }
}

/// Whether a socket's `opened:` let it take messages, or how it ended.
enum Opening {
    Open,
    Ended(Ended),
}

/// What a socket is held with: the handler answering its messages, how
/// it opened, its worker's connections and what it hears of its channel.
struct Holding<'h> {
    handler: &'h Rc<dyn Handler>,
    opened: &'h Opened,
    connections: &'h Rc<Tracked>,
    heard: Option<crate::channels::Heard>,
}

/// The socket held on `io` until it ends, `out` what waits to be written
/// to it.
async fn held<IO: AsyncRead + AsyncWrite + Unpin>(
    mut io: &mut IO,
    holding: Holding<'_>,
    timers: Timers,
    mut out: Outgoing,
) -> Ended {
    let Holding {
        handler,
        opened,
        connections,
        heard: mut hearing,
    } = holding;
    let Timers {
        silence,
        check: every,
    } = timers;
    let mut reader = Reader::default();
    let mut stopping: LocalFuture<'static, ()> = connections.stopping();
    let mut heard = tokio::time::Instant::now();
    let mut checked = tokio::time::Instant::now();
    let close = loop {
        // Every whole frame read so far, in order.
        let read = match reader.next() {
            Ok(read) => read,
            Err(close) => break Ok(close),
        };
        // Stopping, no message starts: the socket closes.
        if connections.stopped() {
            break Ok(Close::GOING_AWAY);
        }
        if let Some(read) = read {
            heard = tokio::time::Instant::now();
            match read {
                Frame::Ping(payload) => {
                    if !out.push(frame(PONG, &payload)) {
                        break Ok(Close::TOO_SLOW);
                    }
                }
                Frame::Pong => {}
                // The client closes: its close is answered, and nothing
                // more is sent.
                // A close with no code is 1005 to the app, as the standard
                // says, and answered with 1000.
                Frame::Close(code, reason) => {
                    out.frames.clear();
                    out.written = 0;
                    out.push(frame(CLOSE, &code.unwrap_or(1000).to_be_bytes()));
                    break Err(Ended {
                        code: code.unwrap_or(1005),
                        reason,
                    });
                }
                Frame::Text(message) => {
                    let asked = match jadpo_runtime::socket::read(&message) {
                        Ok(asked) => asked,
                        Err(close) => break Ok(close),
                    };
                    let sent = match asked {
                        Asked::Ping => Sent::Frame(jadpo_runtime::socket::PONG.to_string()),
                        Asked::Message { id, data } => {
                            let request =
                                jadpo_runtime::socket::request(opened, id.as_deref(), &data);
                            let response = answered(handler, request, &mut io, &mut out).await;
                            // The message's lookup was this minute's check.
                            checked = tokio::time::Instant::now();
                            heard = checked;
                            match response {
                                Some(response) => {
                                    jadpo_runtime::socket::reply(id.as_deref(), &response)
                                }
                                None => return Ended::dropped(),
                            }
                        }
                    };
                    match sent {
                        Sent::Frame(reply) => {
                            if !out.push(text(&reply)) {
                                break Ok(Close::TOO_SLOW);
                            }
                        }
                        Sent::Close(close) => break Ok(close),
                    }
                }
            }
            continue;
        }
        let mut silent = std::pin::pin!(tokio::time::sleep_until(heard + silence));
        let mut due = std::pin::pin!(tokio::time::sleep_until(checked + every));
        let woke = std::future::poll_fn(|cx| {
            // A channel's messages, queued as they come: past what the
            // queue holds, the client reads too slowly (area 7, "When the
            // client reads slowly").
            if let Some(hearing) = hearing.as_mut() {
                while let Poll::Ready(sent) = hearing.poll_frame(cx) {
                    let Some(sent) = sent else {
                        return Poll::Ready(Woke::Missed);
                    };
                    if !out.push(text(&sent)) {
                        return Poll::Ready(Woke::TooSlow);
                    }
                }
            }
            if out.flush(&mut *io, cx).is_err() {
                return Poll::Ready(Woke::Broken);
            }
            if stopping.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Woke::Stopping);
            }
            if silent.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Woke::Silent);
            }
            if due.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Woke::Check);
            }
            let room = reader.room();
            let at = room.len();
            room.resize(at + 8 * 1024, 0);
            let mut buffer = ReadBuf::new(room.get_mut(at..).unwrap_or_default());
            let read = Pin::new(&mut *io).poll_read(cx, &mut buffer);
            let got = buffer.filled().len();
            room.truncate(at + got);
            match read {
                Poll::Ready(Ok(())) => Poll::Ready(Woke::Read(got)),
                Poll::Ready(Err(_)) => Poll::Ready(Woke::Read(0)),
                Poll::Pending => Poll::Pending,
            }
        })
        .await;
        match woke {
            Woke::Read(0) | Woke::Broken => return Ended::dropped(),
            Woke::Read(_) => {}
            Woke::Silent => break Ok(Close::IDLE),
            Woke::TooSlow => break Ok(Close::TOO_SLOW),
            Woke::Missed => break Ok(Close::MESSAGES_MISSED),
            Woke::Stopping => break Ok(Close::GOING_AWAY),
            Woke::Check => {
                if let Some(close) = handler.check(&opened.request).await {
                    break Ok(close);
                }
                checked = tokio::time::Instant::now();
            }
        }
    };
    let ended = match close {
        Ok(close) => {
            // A client that reads too slowly gets its close and nothing it
            // was still owed.
            if close == Close::TOO_SLOW {
                out.frames.clear();
                out.written = 0;
                out.queued = 0;
            }
            out.push(closing(close));
            Ended::from(close)
        }
        Err(ended) => ended,
    };
    finish(io, &mut out).await;
    ended
}

/// Message `request` answered through `handler`, what waits to be written
/// still written meanwhile; `None` once the connection can't be.
async fn answered<IO: AsyncWrite + Unpin>(
    handler: &Rc<dyn Handler>,
    request: Request,
    io: &mut IO,
    out: &mut Outgoing,
) -> Option<jadpo_runtime::http::Response> {
    let mut answering = handler.handle(request);
    let mut broken = false;
    let response = std::future::poll_fn(|cx| {
        if !broken && out.flush(io, cx).is_err() {
            broken = true;
        }
        answering.as_mut().poll(cx)
    })
    .await;
    // What the message left for after its answer runs as for a request.
    for work in handler.take_deferred() {
        tokio::task::spawn_local(work);
    }
    (!broken).then_some(response)
}

/// Writes what is left, the close among it, and gives the client
/// [`CLOSE_GRACE`] to read it and answer before the connection drops.
async fn finish<IO: AsyncRead + AsyncWrite + Unpin>(io: &mut IO, out: &mut Outgoing) {
    let flushing = std::future::poll_fn(|cx| {
        if out.flush(io, cx).is_err() || out.is_empty() {
            return Poll::Ready(());
        }
        Poll::Pending
    });
    let _ = tokio::time::timeout(CLOSE_GRACE, flushing).await;
    // The client's close, or its going: whatever else it sends is let go.
    let answer = std::future::poll_fn(|cx| {
        let mut room = [0u8; 1024];
        let mut buffer = ReadBuf::new(&mut room);
        match Pin::new(&mut *io).poll_read(cx, &mut buffer) {
            Poll::Ready(Ok(())) if !buffer.filled().is_empty() => {
                cx.waker().wake_by_ref();
                Poll::Pending
            }
            Poll::Ready(_) => Poll::Ready(()),
            Poll::Pending => Poll::Pending,
        }
    });
    let _ = tokio::time::timeout(CLOSE_GRACE, answer).await;
    let _ = std::future::poll_fn(|cx| Pin::new(&mut *io).poll_shutdown(cx)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame as a client sends it: masked.
    pub(crate) fn masked(first: u8, payload: &[u8]) -> Vec<u8> {
        let mask = [0x37, 0xfa, 0x21, 0x3d];
        let mut out = vec![first];
        match payload.len() {
            short @ 0..=125 => out.push(0x80 | short as u8),
            medium @ 126..=0xFFFF => {
                out.push(0x80 | 126);
                out.extend_from_slice(&(medium as u16).to_be_bytes());
            }
            long => {
                out.push(0x80 | 127);
                out.extend_from_slice(&(long as u64).to_be_bytes());
            }
        }
        out.extend_from_slice(&mask);
        out.extend(
            payload
                .iter()
                .enumerate()
                .map(|(at, byte)| byte ^ mask[at % 4]),
        );
        out
    }

    fn read(bytes: &[u8]) -> Result<Option<Frame>, Close> {
        let mut reader = Reader::default();
        reader.room().extend_from_slice(bytes);
        reader.next()
    }

    #[test]
    fn a_masked_text_frame_is_read_and_a_short_one_waits() {
        let sent = masked(0x81, b"Hello");
        assert_eq!(read(&sent), Ok(Some(Frame::Text(b"Hello".to_vec()))));
        assert_eq!(read(&sent[..sent.len() - 1]), Ok(None));
        assert_eq!(read(&sent[..1]), Ok(None));
    }

    #[test]
    fn a_message_in_pieces_is_put_together_with_a_ping_between() {
        let mut bytes = masked(0x01, b"Hel");
        bytes.extend(masked(0x89, b"p"));
        bytes.extend(masked(0x80, b"lo"));
        let mut reader = Reader::default();
        reader.room().extend_from_slice(&bytes);
        assert_eq!(reader.next(), Ok(Some(Frame::Ping(b"p".to_vec()))));
        assert_eq!(reader.next(), Ok(Some(Frame::Text(b"Hello".to_vec()))));
        assert_eq!(reader.next(), Ok(None));
    }

    #[test]
    fn a_frame_past_64_kib_closes_from_its_head_alone() {
        // Only the head: none of the payload has come.
        let mut head = vec![0x81, 0x80 | 127];
        head.extend_from_slice(&(SOCKET_FRAME_LIMIT as u64 + 1).to_be_bytes());
        assert_eq!(read(&head), Err(Close::TOO_LARGE));
        let mut huge = vec![0x81, 0x80 | 127];
        huge.extend_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(read(&huge), Err(Close::TOO_LARGE));
        // At the limit it is read.
        let limit = masked(0x81, &vec![b' '; SOCKET_FRAME_LIMIT]);
        assert!(matches!(read(&limit), Ok(Some(Frame::Text(_)))));
        // Pieces count together.
        let mut pieces = Reader::default();
        pieces
            .room()
            .extend(masked(0x01, &vec![b' '; SOCKET_FRAME_LIMIT - 10]));
        let mut second = vec![0x80, 0x80 | 126];
        second.extend_from_slice(&20u16.to_be_bytes());
        pieces.room().extend(second);
        assert_eq!(pieces.next(), Err(Close::TOO_LARGE));
    }

    #[test]
    fn binary_unmasked_reserved_and_unknown_frames_close() {
        assert_eq!(read(&masked(0x82, b"x")), Err(Close::BINARY));
        assert_eq!(read(&[0x81, 0x01, b'x']), Err(Close::PROTOCOL));
        assert_eq!(read(&masked(0xC1, b"x")), Err(Close::PROTOCOL));
        assert_eq!(read(&masked(0x83, b"x")), Err(Close::PROTOCOL));
        assert_eq!(read(&masked(0x80, b"x")), Err(Close::PROTOCOL));
        assert_eq!(read(&masked(0x09, b"x")), Err(Close::PROTOCOL));
        assert_eq!(read(&masked(0x89, &[0; 126])), Err(Close::PROTOCOL));
        let mut twice = masked(0x01, b"a");
        twice.extend(masked(0x81, b"b"));
        let mut reader = Reader::default();
        reader.room().extend(twice);
        assert_eq!(reader.next(), Err(Close::PROTOCOL));
    }

    #[test]
    fn a_close_carries_its_code() {
        assert_eq!(
            read(&masked(0x88, &[])),
            Ok(Some(Frame::Close(None, String::new())))
        );
        assert_eq!(
            read(&masked(0x88, &[0x03, 0xE8, b'b', b'y', b'e'])),
            Ok(Some(Frame::Close(Some(1000), "bye".to_string())))
        );
        assert_eq!(read(&masked(0x88, &[0x03])), Err(Close::PROTOCOL));
    }

    #[test]
    fn the_server_s_frames_are_unmasked() {
        assert_eq!(text("hi"), vec![0x81, 2, b'h', b'i']);
        assert_eq!(&frame(TEXT, &[0; 200])[..4], &[0x81, 126, 0, 200]);
        assert_eq!(&frame(TEXT, &[0; 70_000])[..2], &[0x81, 127]);
        assert_eq!(
            closing(Close::NOT_SIGNED_IN),
            [&[0x88, 15, 0x03, 0xF0][..], b"not_signed_in"].concat()
        );
    }

    #[test]
    fn a_server_holds_at_most_its_limit_of_sockets() {
        let sockets = Sockets::default();
        sockets.0.store(SOCKET_SERVER_LIMIT - 1, Ordering::SeqCst);
        let last = sockets.reserve().expect("room for one more");
        assert!(sockets.reserve().is_none());
        drop(last);
        assert_eq!(sockets.held(), SOCKET_SERVER_LIMIT - 1);
        assert!(sockets.reserve().is_some());
    }

    #[test]
    fn more_than_a_mebibyte_waiting_is_too_slow() {
        let mut out = Outgoing::default();
        assert!(out.push(vec![0; SOCKET_QUEUE_LIMIT]));
        assert!(!out.push(vec![0; 1]));
    }

    /// Answers each message with its own data; one whose data is
    /// `"revoked"` as a caller signed out is answered; checks the caller
    /// as `signed_in` says. Writes in `log` each message, and the
    /// socket's `opened:` and `closed:`, which fails as `fails` says.
    struct Echoing {
        signed_in: Rc<std::cell::Cell<bool>>,
        checks: Rc<std::cell::Cell<usize>>,
        log: Rc<std::cell::RefCell<Vec<String>>>,
        fails: bool,
    }

    impl Handler for Echoing {
        fn hook(
            &self,
            request: Request,
            caller: Option<jadpo_runtime::Caller>,
        ) -> LocalFuture<'_, jadpo_runtime::http::Response> {
            Box::pin(async move {
                assert!(caller.is_none());
                let (id, close) = jadpo_runtime::socket::hook_values(&request);
                assert_eq!(
                    id,
                    jadpo_value::Value::uuid("0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e")
                );
                let said = match close {
                    jadpo_value::Value::Record(close) => format!(
                        "closed {} {}",
                        close.get("code").unwrap(),
                        close.get("reason").unwrap()
                    ),
                    _ => "opened".to_string(),
                };
                let opening = said == "opened";
                self.log.borrow_mut().push(said);
                if opening && self.fails {
                    return jadpo_runtime::http::Response {
                        status: 500,
                        socket: Some(Box::new(Socketed::Closes(Close::OPEN_FAILED))),
                        ..jadpo_runtime::http::Response::default()
                    };
                }
                jadpo_runtime::http::Response {
                    status: 204,
                    ..jadpo_runtime::http::Response::default()
                }
            })
        }

        fn handle(&self, request: Request) -> LocalFuture<'_, jadpo_runtime::http::Response> {
            Box::pin(async move {
                self.log.borrow_mut().push(format!(
                    "message {}",
                    String::from_utf8_lossy(&request.body)
                ));
                if request.body == b"\"slow\"" {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                if request.body == b"\"revoked\"" {
                    return jadpo_runtime::http::Response {
                        status: 401,
                        socket: Some(Box::new(Socketed::Closes(Close::NOT_SIGNED_IN))),
                        ..jadpo_runtime::http::Response::default()
                    };
                }
                jadpo_runtime::http::Response {
                    status: 200,
                    body: request.body.clone(),
                    ..jadpo_runtime::http::Response::default()
                }
            })
        }

        fn check(&self, _request: &Request) -> LocalFuture<'_, Option<Close>> {
            self.checks.set(self.checks.get() + 1);
            let signed_in = self.signed_in.get();
            Box::pin(async move { (!signed_in).then_some(Close::NOT_SIGNED_IN) })
        }
    }

    /// A client's end of a socket: frames written masked, the server's
    /// read.
    struct Client(std::net::TcpStream);

    impl Client {
        fn send(&mut self, first: u8, payload: &[u8]) {
            use std::io::Write;
            self.0.write_all(&masked(first, payload)).unwrap();
        }

        fn text(&mut self, text: &str) {
            self.send(0x81, text.as_bytes());
        }

        /// The server's next frame: its opcode and payload.
        fn next(&mut self) -> (u8, Vec<u8>) {
            use std::io::Read;
            let mut head = [0u8; 2];
            self.0.read_exact(&mut head).unwrap();
            assert_eq!(head[1] & 0x80, 0, "the server masks nothing");
            let length = match head[1] & 0x7F {
                126 => {
                    let mut two = [0u8; 2];
                    self.0.read_exact(&mut two).unwrap();
                    usize::from(u16::from_be_bytes(two))
                }
                127 => {
                    let mut eight = [0u8; 8];
                    self.0.read_exact(&mut eight).unwrap();
                    usize::try_from(u64::from_be_bytes(eight)).unwrap()
                }
                short => usize::from(short),
            };
            let mut payload = vec![0u8; length];
            self.0.read_exact(&mut payload).unwrap();
            (head[0] & 0x0F, payload)
        }

        fn reply(&mut self) -> String {
            let (opcode, payload) = self.next();
            assert_eq!(opcode, TEXT, "{payload:?}");
            String::from_utf8(payload).unwrap()
        }

        fn closed(&mut self) -> (u16, String) {
            let (opcode, payload) = self.next();
            assert_eq!(opcode, CLOSE, "{}", String::from_utf8_lossy(&payload));
            let code = u16::from_be_bytes([payload[0], payload[1]]);
            (code, String::from_utf8(payload[2..].to_vec()).unwrap())
        }
    }

    /// A socket held with `timers` on a connection of its own, its
    /// handler signed in as `signed_in` says, and the client's end, which
    /// `client` drives on a thread of its own; `stop` tells the worker's
    /// connections to stop once the client says so. What the handler was
    /// asked to check, once the socket ends.
    fn held(
        timers: Timers,
        signed_in: bool,
        client: impl FnOnce(Client, std::sync::mpsc::Sender<()>) + Send + 'static,
    ) -> usize {
        holding(timers, (signed_in, None), client).0
    }

    /// A socket whose route has an `opened:`, which fails as `fails`
    /// says, and a `closed:`, held as [`held`] holds one: what its
    /// handler was asked, in order.
    fn hooked(
        fails: bool,
        client: impl FnOnce(Client, std::sync::mpsc::Sender<()>) + Send + 'static,
    ) -> Vec<String> {
        holding(MINUTES, (true, Some(fails)), client).1
    }

    fn holding(
        timers: Timers,
        (signed_in, hooks): (bool, Option<bool>),
        client: impl FnOnce(Client, std::sync::mpsc::Sender<()>) + Send + 'static,
    ) -> (usize, Vec<String>) {
        let runtime = crate::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (stop, stopping) = std::sync::mpsc::channel();
            let driving = std::thread::spawn(move || {
                let stream = std::net::TcpStream::connect(address).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                client(Client(stream), stop);
            });
            let (stream, _) = listener.accept().await.unwrap();
            let checks = Rc::new(std::cell::Cell::new(0));
            let log = Rc::default();
            let handler: Rc<dyn Handler> = Rc::new(Echoing {
                signed_in: Rc::new(std::cell::Cell::new(signed_in)),
                checks: Rc::clone(&checks),
                log: Rc::clone(&log),
                fails: hooks == Some(true),
            });
            let connections = Rc::new(Tracked::default());
            let stopper = Rc::clone(&connections);
            tokio::task::spawn_local(async move {
                loop {
                    if stopping.try_recv().is_ok() {
                        stopper.stop(Duration::from_secs(10)).await;
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            });
            let opened = Opened {
                route: 0,
                request: Request::default(),
                on_open: hooks.is_some(),
                on_close: hooks.is_some(),
                id: "0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1d2e".to_string(),
                caller: jadpo_runtime::socket::Kept::default(),
                hears: None,
            };
            let place = Sockets::default().reserve().unwrap();
            hold(
                stream,
                handler,
                (opened, None),
                connections,
                (timers, place),
            )
            .await;
            tokio::task::spawn_blocking(move || driving.join().unwrap())
                .await
                .unwrap();
            (checks.get(), log.take())
        })
    }

    const MINUTES: Timers = Timers {
        silence: Duration::from_secs(90),
        check: Duration::from_secs(60),
    };

    #[test]
    fn a_socket_answers_its_messages_in_order_its_pings_and_closes_for_a_lapsed_caller() {
        held(MINUTES, true, |mut client, _| {
            client.text(r#"{"type": "ping"}"#);
            assert_eq!(client.reply(), r#"{"type":"pong"}"#);
            client.send(0x89, b"are you there");
            assert_eq!(client.next(), (PONG, b"are you there".to_vec()));
            // Two at once: the slow one is answered first.
            client.text(r#"{"id": "a", "data": "slow"}"#);
            client.text(r#"{"id": "b", "data": [1]}"#);
            assert_eq!(client.reply(), r#"{"type":"reply","id":"a","data":"slow"}"#);
            assert_eq!(client.reply(), r#"{"type":"reply","id":"b","data":[1]}"#);
            client.text(r#"{"data": "revoked"}"#);
            assert_eq!(client.closed(), (1008, "not_signed_in".to_string()));
        });
    }

    #[test]
    fn a_socket_closes_on_a_frame_it_cant_take() {
        let cases: [(&[u8], u16, &str); 5] = [
            (&masked(0x82, b"\x01"), 1003, "binary_unsupported"),
            (b"\x81\x01x", 1002, "protocol_error"),
            (
                &masked(0x81, b"{\"id\": 1, \"data\": {}}"),
                1007,
                "invalid_message",
            ),
            (&masked(0x81, b"\xff\xfe"), 1007, "invalid_message"),
            // Only the head of a frame past 64 KiB.
            (
                &[0x81, 0xFF, 0, 0, 0, 0, 0, 1, 0, 1],
                1009,
                "message_too_large",
            ),
        ];
        for (sent, code, reason) in cases {
            let sent = sent.to_vec();
            held(MINUTES, true, move |mut client, _| {
                use std::io::Write;
                client.0.write_all(&sent).unwrap();
                assert_eq!(client.closed(), (code, reason.to_string()));
            });
        }
    }

    #[test]
    fn a_quiet_socket_is_checked_and_closed_once_its_caller_lapses_or_it_says_nothing() {
        let quick = Timers {
            silence: Duration::from_millis(600),
            check: Duration::from_millis(100),
        };
        let checks = held(quick, false, |mut client, _| {
            assert_eq!(client.closed(), (1008, "not_signed_in".to_string()));
        });
        assert_eq!(checks, 1);
        // Signed in, it is checked again and again, and closes once it
        // has said nothing for its silence.
        let checks = held(quick, true, |mut client, _| {
            assert_eq!(client.closed(), (1000, "idle".to_string()));
        });
        assert!(checks >= 4, "{checks}");
        // A ping keeps it open.
        held(quick, true, |mut client, _| {
            for _ in 0..4 {
                std::thread::sleep(Duration::from_millis(300));
                client.send(0x89, b"");
                assert_eq!(client.next(), (PONG, Vec::new()));
            }
            assert_eq!(client.closed(), (1000, "idle".to_string()));
        });
    }

    #[test]
    fn a_stopping_server_lets_the_running_message_finish_then_closes_with_1001() {
        held(MINUTES, true, |mut client, stop| {
            client.text(r#"{"id": "a", "data": "slow"}"#);
            std::thread::sleep(Duration::from_millis(50));
            stop.send(()).unwrap();
            assert_eq!(client.reply(), r#"{"type":"reply","id":"a","data":"slow"}"#);
            assert_eq!(client.closed(), (1001, "going_away".to_string()));
        });
    }

    #[test]
    fn opened_runs_before_any_message_and_closed_after_the_last_with_the_client_s_close() {
        let log = hooked(false, |mut client, _| {
            client.text(r#"{"id": "a", "data": "slow"}"#);
            assert_eq!(client.reply(), r#"{"type":"reply","id":"a","data":"slow"}"#);
            client.send(0x88, &[0x03, 0xE8, b'b', b'y', b'e']);
            assert_eq!(client.next(), (CLOSE, 1000u16.to_be_bytes().to_vec()));
        });
        assert_eq!(log, ["opened", "message \"slow\"", "closed 1000 \"bye\""]);
    }

    #[test]
    fn an_opened_that_fails_closes_with_1011_and_its_closed_still_runs() {
        let log = hooked(true, |mut client, _| {
            assert_eq!(client.closed(), (1011, "open_failed".to_string()));
        });
        assert_eq!(log, ["opened", "closed 1011 \"open_failed\""]);
    }

    #[test]
    fn closed_runs_for_a_dropped_connection_a_lapsed_caller_and_a_stop() {
        let log = hooked(false, |mut client, _| {
            client.text(r#"{"data": [1]}"#);
            assert_eq!(client.reply(), r#"{"type":"reply","data":[1]}"#);
            drop(client);
        });
        assert_eq!(log, ["opened", "message [1]", "closed 1006 \"\""]);
        let log = hooked(false, |mut client, _| {
            client.text(r#"{"data": "revoked"}"#);
            assert_eq!(client.closed(), (1008, "not_signed_in".to_string()));
        });
        assert_eq!(log.last().unwrap(), "closed 1008 \"not_signed_in\"");
        let log = hooked(false, |mut client, stop| {
            client.text(r#"{"id": "a", "data": "slow"}"#);
            std::thread::sleep(Duration::from_millis(50));
            stop.send(()).unwrap();
            assert_eq!(client.reply(), r#"{"type":"reply","id":"a","data":"slow"}"#);
            assert_eq!(client.closed(), (1001, "going_away".to_string()));
        });
        assert_eq!(log.last().unwrap(), "closed 1001 \"going_away\"");
    }

    #[test]
    fn a_client_that_closes_is_answered_with_its_close() {
        held(MINUTES, true, |mut client, _| {
            client.send(0x88, &1000u16.to_be_bytes());
            assert_eq!(client.next(), (CLOSE, 1000u16.to_be_bytes().to_vec()));
        });
    }
}
