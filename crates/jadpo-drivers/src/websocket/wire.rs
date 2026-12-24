//! WebSocket frames (RFC 6455 §5), as a client writes them, every one
//! masked, and reads a server's, none masked: text and binary messages,
//! a message in fragments joined, and the control frames (close, ping and
//! pong), which are never fragmented and carry at most 125 bytes. A
//! message is at most [`jadpo_std::websocket::FRAME_LIMIT`], as a
//! WebSocket route's is.

/// The opcodes (§5.2).
pub const CONTINUATION: u8 = 0x0;
pub const TEXT: u8 = 0x1;
pub const BINARY: u8 = 0x2;
pub const CLOSE: u8 = 0x8;
pub const PING: u8 = 0x9;
pub const PONG: u8 = 0xA;

/// The close codes this driver sends (§7.4.1): a normal closing, and a
/// message too big to take.
pub const NORMAL: u16 = 1000;
pub const TOO_BIG: u16 = 1009;

/// One frame, read whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub fin: bool,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

/// Why what the server sent isn't a frame this driver takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Broken {
    /// Longer than [`jadpo_std::websocket::FRAME_LIMIT`].
    TooBig,
    /// Not a frame RFC 6455 allows a server to send: why.
    Invalid(&'static str),
}

/// `payload` as one frame of `opcode`, masked with `mask`.
pub fn frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | opcode);
    let length = payload.len();
    if length < 126 {
        out.push(0x80 | length as u8);
    } else if let Ok(short) = u16::try_from(length) {
        out.push(0x80 | 126);
        out.extend_from_slice(&short.to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(length as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    out.extend(
        payload
            .iter()
            .zip(mask.iter().cycle())
            .map(|(byte, mask)| byte ^ mask),
    );
    out
}

/// A close frame with `code`, masked with `mask`.
pub fn close(code: u16, mask: [u8; 4]) -> Vec<u8> {
    frame(CLOSE, &code.to_be_bytes(), mask)
}

/// The first whole frame at the start of `buffer`, and how many bytes it
/// took; `Ok(None)` while more is to come. A server's frames are never
/// masked (§5.1).
pub fn read(buffer: &[u8]) -> Result<Option<(Frame, usize)>, Broken> {
    let [first, second, ..] = buffer else {
        return Ok(None);
    };
    if first & 0x70 != 0 {
        return Err(Broken::Invalid("a reserved bit is set"));
    }
    if second & 0x80 != 0 {
        return Err(Broken::Invalid("a server's frame is masked"));
    }
    let fin = first & 0x80 != 0;
    let opcode = first & 0x0F;
    if !matches!(opcode, CONTINUATION | TEXT | BINARY | CLOSE | PING | PONG) {
        return Err(Broken::Invalid("an unknown opcode"));
    }
    let (length, at): (u64, usize) = match second & 0x7F {
        126 => match buffer
            .get(2..4)
            .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
        {
            Some(bytes) => (u64::from(u16::from_be_bytes(bytes)), 4),
            None => return Ok(None),
        },
        127 => match buffer
            .get(2..10)
            .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
        {
            Some(bytes) => (u64::from_be_bytes(bytes), 10),
            None => return Ok(None),
        },
        short => (u64::from(short), 2),
    };
    if opcode >= CLOSE && (!fin || length > 125) {
        return Err(Broken::Invalid("a control frame fragmented or too long"));
    }
    if length > jadpo_std::websocket::FRAME_LIMIT as u64 {
        return Err(Broken::TooBig);
    }
    let end = at.saturating_add(usize::try_from(length).unwrap_or(usize::MAX));
    let Some(payload) = buffer.get(at..end) else {
        return Ok(None);
    };
    Ok(Some((
        Frame {
            fin,
            opcode,
            payload: payload.to_vec(),
        },
        end,
    )))
}

/// What a server's message is, its fragments joined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    /// The server closed, with its code when it gave one.
    Close(Option<u16>),
}

/// Joins a message's fragments as they come: what a data frame begun and
/// not yet finished holds.
#[derive(Debug, Default)]
pub struct Joining {
    opcode: Option<u8>,
    payload: Vec<u8>,
}

impl Joining {
    /// The message `frame` finishes, if it finishes one.
    pub fn take(&mut self, frame: Frame) -> Result<Option<Message>, Broken> {
        match frame.opcode {
            CLOSE => {
                let code = frame
                    .payload
                    .get(..2)
                    .and_then(|code| <[u8; 2]>::try_from(code).ok())
                    .map(u16::from_be_bytes);
                return Ok(Some(Message::Close(code)));
            }
            PING => return Ok(Some(Message::Ping(frame.payload))),
            PONG => return Ok(Some(Message::Pong)),
            CONTINUATION if self.opcode.is_none() => {
                return Err(Broken::Invalid("a continuation with nothing begun"));
            }
            TEXT | BINARY if self.opcode.is_some() => {
                return Err(Broken::Invalid("a message begun inside another"));
            }
            TEXT | BINARY => self.opcode = Some(frame.opcode),
            _ => {}
        }
        if self.payload.len() + frame.payload.len() > jadpo_std::websocket::FRAME_LIMIT {
            return Err(Broken::TooBig);
        }
        self.payload.extend_from_slice(&frame.payload);
        if !frame.fin {
            return Ok(None);
        }
        let payload = std::mem::take(&mut self.payload);
        Ok(Some(match self.opcode.take() {
            Some(TEXT) => match String::from_utf8(payload) {
                Ok(text) => Message::Text(text),
                // Text that isn't UTF-8 is parked as any unreadable frame.
                Err(error) => Message::Binary(error.into_bytes()),
            },
            _ => Message::Binary(payload),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server's frame, unmasked.
    fn server(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![if fin { 0x80 } else { 0 } | opcode];
        if payload.len() < 126 {
            out.push(payload.len() as u8);
        } else {
            out.push(126);
            out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn a_clients_frame_is_masked() {
        let written = frame(TEXT, b"Hello", [0x37, 0xfa, 0x21, 0x3d]);
        // RFC 6455 §5.7's masked "Hello".
        assert_eq!(
            written,
            [
                0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58
            ]
        );
    }

    #[test]
    fn a_frame_is_read_once_it_is_whole() {
        let bytes = server(true, TEXT, b"Hello");
        assert_eq!(read(&bytes[..4]), Ok(None));
        let (frame, used) = read(&bytes).expect("reads").expect("whole");
        assert_eq!(
            (frame.opcode, frame.payload.as_slice(), used),
            (TEXT, &b"Hello"[..], 7)
        );
    }

    #[test]
    fn fragments_are_joined_and_control_frames_come_between() {
        let mut joining = Joining::default();
        let first = read(&server(false, TEXT, b"Hel")).unwrap().unwrap().0;
        let ping = read(&server(true, PING, b"x")).unwrap().unwrap().0;
        let last = read(&server(true, CONTINUATION, b"lo")).unwrap().unwrap().0;
        assert_eq!(joining.take(first), Ok(None));
        assert_eq!(joining.take(ping), Ok(Some(Message::Ping(b"x".to_vec()))));
        assert_eq!(joining.take(last), Ok(Some(Message::Text("Hello".into()))));
    }

    #[test]
    fn a_frame_over_64_kib_is_too_big_and_a_masked_one_invalid() {
        let mut big = vec![0x81, 127];
        big.extend_from_slice(&(70_000u64).to_be_bytes());
        assert_eq!(read(&big), Err(Broken::TooBig));
        assert!(matches!(read(&[0x81, 0x80]), Err(Broken::Invalid(_))));
    }
}
