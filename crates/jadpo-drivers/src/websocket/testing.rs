//! An in-process WebSocket server on a port of this machine, for the
//! driver's tests and the runtime's (chunk WS4): it accepts one socket at
//! a time on threads of its own, checks each upgrade as RFC 6455 says a
//! server does (a client's frames must be masked), answers pings, and
//! keeps what the client sent; a test sends it frames, closes the socket
//! or refuses the upgrade, and reads what it kept.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// What the server has seen and is asked to do.
#[derive(Debug, Default)]
pub struct State {
    /// How many sockets were upgraded.
    pub connections: usize,
    /// Each upgrade's headers, names in lower case, in order.
    pub upgrades: Vec<Vec<(String, String)>>,
    /// Each text frame the client sent, in order.
    pub received: Vec<String>,
    /// How many pings the client sent, and pongs.
    pub pings: usize,
    pub pongs: usize,
    /// The close codes the client sent.
    pub closes: Vec<u16>,
    /// The frames to write to the open socket, whole.
    outgoing: VecDeque<Vec<u8>>,
    /// Whether to drop the open socket at once.
    drop_now: bool,
    /// The status each upgrade is refused with, while set.
    refuse: Option<u16>,
    /// The subprotocol it agrees to, when asked for it.
    protocol: Option<String>,
    /// Whether it answers the client's pings.
    silent: bool,
}

/// The server.
#[derive(Debug, Clone)]
pub struct Server {
    port: u16,
    state: Arc<Mutex<State>>,
}

impl Server {
    /// Listens on a free port of this machine.
    pub fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("address").port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let state = Arc::clone(&shared);
                thread::spawn(move || serve(stream, &state));
            }
        });
        Server { port, state }
    }

    /// Its address, `ws://127.0.0.1:<port>/events`.
    pub fn address(&self) -> String {
        format!("ws://127.0.0.1:{}/events", self.port)
    }

    /// Reads its state.
    pub fn with<T>(&self, read: impl FnOnce(&mut State) -> T) -> T {
        read(&mut self.state.lock().expect("state"))
    }

    /// Sends the open socket `text` as one text frame.
    pub fn send_text(&self, text: &str) {
        self.send_raw(frame(0x1, text.as_bytes()));
    }

    /// Sends the open socket `bytes` as one binary frame.
    pub fn send_binary(&self, bytes: &[u8]) {
        self.send_raw(frame(0x2, bytes));
    }

    /// Writes `bytes` to the open socket as they are.
    pub fn send_raw(&self, bytes: Vec<u8>) {
        self.with(|state| state.outgoing.push_back(bytes));
    }

    /// Drops the open socket with no closing handshake.
    pub fn drop_socket(&self) {
        self.with(|state| state.drop_now = true);
    }

    /// Refuses each upgrade with `status` from now, or none.
    pub fn refuse(&self, status: Option<u16>) {
        self.with(|state| state.refuse = status);
    }

    /// Agrees to the subprotocol `protocol` when a client asks for it.
    pub fn agree_to(&self, protocol: &str) {
        self.with(|state| state.protocol = Some(protocol.to_string()));
    }

    /// Stops answering pings, so the client hears nothing.
    pub fn go_silent(&self) {
        self.with(|state| state.silent = true);
    }
}

/// A server's frame, unmasked.
pub fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | opcode];
    match payload.len() {
        length if length < 126 => out.push(length as u8),
        length if length <= usize::from(u16::MAX) => {
            out.push(126);
            out.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            out.push(127);
            out.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

fn serve(mut stream: TcpStream, state: &Arc<Mutex<State>>) {
    let mut read = Vec::new();
    let end = loop {
        if let Some(end) = read.windows(4).position(|four| four == b"\r\n\r\n") {
            break end + 4;
        }
        let mut chunk = [0u8; 1024];
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(got) => read.extend_from_slice(&chunk[..got]),
        }
    };
    let head = String::from_utf8_lossy(&read[..end]).to_string();
    let mut buffer = read[end..].to_vec();
    let headers: Vec<(String, String)> = head
        .split("\r\n")
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let header = |name: &str| {
        headers
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.clone())
    };
    let (refuse, agreed) = {
        let mut state = state.lock().expect("state");
        state.upgrades.push(headers.clone());
        let agreed = match (header("sec-websocket-protocol"), &state.protocol) {
            (Some(asked), Some(protocol)) if &asked == protocol => Some(asked),
            _ => None,
        };
        (state.refuse, agreed)
    };
    if let Some(status) = refuse {
        let _ = stream.write_all(
            format!("HTTP/1.1 {status} Refused\r\ncontent-length: 0\r\n\r\n").as_bytes(),
        );
        return;
    }
    let Some(key) = header("sec-websocket-key") else {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\n\r\n");
        return;
    };
    let mut answer = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n",
        jadpo_runtime::socket::accept(&key)
    );
    if let Some(protocol) = agreed {
        answer.push_str(&format!("Sec-WebSocket-Protocol: {protocol}\r\n"));
    }
    answer.push_str("\r\n");
    // Counted before the 101 goes out, so a client that has heard the
    // socket open always sees it counted.
    {
        let mut state = state.lock().expect("state");
        state.connections += 1;
        state.outgoing.clear();
        state.drop_now = false;
    }
    if stream.write_all(answer.as_bytes()).is_err() {
        return;
    }
    stream
        .set_read_timeout(Some(Duration::from_millis(10)))
        .expect("timeout");
    loop {
        let (outgoing, drop_now, silent) = {
            let mut state = state.lock().expect("state");
            let outgoing: Vec<Vec<u8>> = state.outgoing.drain(..).collect();
            let drop_now = std::mem::take(&mut state.drop_now);
            (outgoing, drop_now, state.silent)
        };
        if drop_now {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            return;
        }
        for bytes in outgoing {
            if stream.write_all(&bytes).is_err() {
                return;
            }
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(got) => buffer.extend_from_slice(&chunk[..got]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        while let Some((opcode, payload, used)) = client_frame(&buffer) {
            buffer.drain(..used);
            let mut state = state.lock().expect("state");
            match opcode {
                0x1 => state
                    .received
                    .push(String::from_utf8_lossy(&payload).to_string()),
                0x8 => {
                    if payload.len() >= 2 {
                        state
                            .closes
                            .push(u16::from_be_bytes([payload[0], payload[1]]));
                    }
                    drop(state);
                    let _ = stream.write_all(&frame(0x8, &payload));
                    return;
                }
                0x9 => {
                    state.pings += 1;
                    if !silent {
                        drop(state);
                        let _ = stream.write_all(&frame(0xA, &payload));
                    }
                }
                0xA => state.pongs += 1,
                _ => {}
            }
        }
    }
}

/// A client's whole frame at the start of `buffer`: its opcode, its
/// payload unmasked and the bytes it took. A frame that isn't masked ends
/// the test.
fn client_frame(buffer: &[u8]) -> Option<(u8, Vec<u8>, usize)> {
    let first = *buffer.first()?;
    let second = *buffer.get(1)?;
    assert!(second & 0x80 != 0, "a client's frame is masked");
    let (length, at) = match second & 0x7F {
        126 => (
            usize::from(u16::from_be_bytes([*buffer.get(2)?, *buffer.get(3)?])),
            4,
        ),
        127 => {
            let bytes: [u8; 8] = buffer.get(2..10)?.try_into().ok()?;
            (u64::from_be_bytes(bytes) as usize, 10)
        }
        short => (usize::from(short), 2),
    };
    let mask: [u8; 4] = buffer.get(at..at + 4)?.try_into().ok()?;
    let payload = buffer.get(at + 4..at + 4 + length)?;
    let unmasked = payload
        .iter()
        .zip(mask.iter().cycle())
        .map(|(byte, mask)| byte ^ mask)
        .collect();
    Some((first & 0x0F, unmasked, at + 4 + length))
}
