//! A WebSocket client as a device is (RFC 6455): it asks to upgrade with
//! the headers it is given, masks every frame it sends, and reads the
//! server's frames, for the tests of WebSocket routes (area 7,
//! "WebSockets"; chunk WS1).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// The key RFC 6455's section 1.3 opens with, and the accept it gives.
pub const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
pub const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

/// What the upgrade was answered with: its status line's code, its head's
/// headers, lowercased, and its body.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

/// An open socket, and the headers its 101 came with, lowercased.
pub struct Socket {
    stream: TcpStream,
    pub headers: Vec<(String, String)>,
}

/// A frame the server sent.
#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    Text(String),
    Pong(Vec<u8>),
    Close(u16, String),
}

/// Asks the server at `address` to upgrade `path` with `headers` as well as
/// the handshake's own, unless `headers` gives one: the socket once it
/// answered 101, or what it answered.
pub fn open(address: &str, path: &str, headers: &[(&str, &str)]) -> Result<Socket, Answer> {
    let mut stream = TcpStream::connect(address).expect("it accepts");
    stream
        .set_read_timeout(Some(Duration::from_secs(90)))
        .expect("a timeout");
    let mut request = format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n");
    for (name, value) in [
        ("upgrade", "websocket"),
        ("connection", "Upgrade"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", KEY),
    ] {
        if !headers
            .iter()
            .any(|(given, _)| given.eq_ignore_ascii_case(name))
        {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    for (name, value) in headers {
        if !value.is_empty() {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).expect("sent");
    // The head, a byte at a time, so nothing of the first frame is read.
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8; 1];
        if stream.read(&mut byte).expect("an answer") == 0 {
            break;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("an HTTP answer: {head}"));
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.to_string()))
        .collect();
    if status == 101 {
        return Ok(Socket { stream, headers });
    }
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, length)| length.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).expect("its body");
    Err(Answer {
        status,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// A frame as a client sends it, masked.
pub fn masked(first: u8, payload: &[u8]) -> Vec<u8> {
    let mask = [0x1f, 0x8b, 0x52, 0xc4];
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

impl Socket {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
    }

    /// Sends `bytes` as they are.
    pub fn raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).expect("sent");
    }

    /// Sends a text frame.
    pub fn text(&mut self, text: &str) {
        self.raw(&masked(0x81, text.as_bytes()));
    }

    /// Sends a WebSocket ping.
    pub fn ping(&mut self, payload: &[u8]) {
        self.raw(&masked(0x89, payload));
    }

    /// The server's next frame.
    pub fn next(&mut self) -> Frame {
        let mut head = [0u8; 2];
        self.stream.read_exact(&mut head).expect("a frame");
        assert_eq!(head[1] & 0x80, 0, "the server masks nothing");
        let length = match head[1] & 0x7F {
            126 => {
                let mut two = [0u8; 2];
                self.stream.read_exact(&mut two).expect("its length");
                usize::from(u16::from_be_bytes(two))
            }
            127 => {
                let mut eight = [0u8; 8];
                self.stream.read_exact(&mut eight).expect("its length");
                usize::try_from(u64::from_be_bytes(eight)).expect("a length")
            }
            short => usize::from(short),
        };
        let mut payload = vec![0u8; length];
        self.stream.read_exact(&mut payload).expect("its payload");
        match head[0] & 0x0F {
            0x1 => Frame::Text(String::from_utf8(payload).expect("UTF-8")),
            0xA => Frame::Pong(payload),
            0x8 => Frame::Close(
                u16::from_be_bytes([payload[0], payload[1]]),
                String::from_utf8_lossy(&payload[2..]).into_owned(),
            ),
            other => panic!("an opcode the server never sends: {other}"),
        }
    }

    /// The next frame, a text one, as JSON.
    pub fn reply(&mut self) -> serde_json::Value {
        match self.next() {
            Frame::Text(text) => serde_json::from_str(&text).expect("JSON"),
            other => panic!("a text frame, not {other:?}"),
        }
    }

    /// `text` sent, and the frame that came back, as JSON.
    pub fn ask(&mut self, text: &str) -> serde_json::Value {
        self.text(text);
        self.reply()
    }
}
