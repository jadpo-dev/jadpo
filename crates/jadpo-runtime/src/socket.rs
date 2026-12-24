//! WebSocket routes (area 7, "WebSockets"; chunk WS1; docs/compiler-
//! runtime.md §2.6, "Sockets"): what a socket's upgrade, its messages and
//! its replies are, apart from the bytes a host reads and writes.
//!
//! A host hands the runtime a `GET` asking to upgrade as any request,
//! saying with [`Socket`] whether it can hold another socket. The runtime
//! checks it as it checks any request (signed in, its `Origin` for a
//! cookie, counted against the caller's rate limit) and answers 101 with
//! [`Opened`]: the route and the request each message is sent as, the
//! upgrade's own. Each text frame the client sends is read by [`read`];
//! a message is answered as a request of its own ([`request`]), through
//! everything a request goes through, its credential looked up again, and
//! its response sent back as a frame by [`reply`]. A host checks the
//! caller once a minute as well ([`crate::serve::Serving::check`]).
//!
//! The framing itself (RFC 6455's frames, masks, pings and closes) is the
//! host's, since it is the platform's: the native server reads and writes
//! frames itself, and Workers hands the runtime each message (chunk WS3).

use crate::http::{Request, Response};

/// What a request is to sockets: set by a host or by the runtime, never
/// read from the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Socket {
    /// The host holds no sockets: an upgrade it hands over answers 503.
    #[default]
    Unheld,
    /// The host can hold one more socket.
    Room,
    /// The host holds as many sockets as it can (natively,
    /// [`jadpo_std::http::SOCKET_SERVER_LIMIT`]): an upgrade answers 503
    /// with `Retry-After`.
    Full,
    /// A message on an open socket, made by [`request`] from its frame.
    Message,
}

/// A socket the runtime let open: its route, by number in the route
/// table, and the request each of its messages is sent as, the upgrade's
/// own without what only the upgrade is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub route: u32,
    pub request: Request,
}

/// What a response tells its host about a socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Socketed {
    /// The upgrade was let through: the host switches protocols.
    Opened(Opened),
    /// A message's caller is no longer signed in, or no longer let in:
    /// the host closes the socket.
    Closes(Close),
}

/// A close a socket is ended with: one of the standard codes, and a reason
/// that is Jadpo's own code (area 7, "Closing").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Close {
    pub code: u16,
    pub reason: &'static str,
}

impl Close {
    /// Nothing came for 90 seconds.
    pub const IDLE: Close = Close {
        code: 1000,
        reason: "idle",
    };
    /// The server is stopping.
    pub const GOING_AWAY: Close = Close {
        code: 1001,
        reason: "going_away",
    };
    /// A frame broke RFC 6455: unmasked, with reserved bits or an unknown
    /// opcode, a control frame split or over 125 bytes.
    pub const PROTOCOL: Close = Close {
        code: 1002,
        reason: "protocol_error",
    };
    /// The client sent a binary frame.
    pub const BINARY: Close = Close {
        code: 1003,
        reason: "binary_unsupported",
    };
    /// A frame wasn't UTF-8, or wasn't a JSON object holding `data` with
    /// an `id` that can name a message.
    pub const INVALID: Close = Close {
        code: 1007,
        reason: "invalid_message",
    };
    /// The caller's credential lapsed.
    pub const NOT_SIGNED_IN: Close = Close {
        code: 1008,
        reason: "not_signed_in",
    };
    /// The caller is signed in, but no longer let in.
    pub const NOT_PERMITTED: Close = Close {
        code: 1008,
        reason: "not_permitted",
    };
    /// A frame was over 64 KiB.
    pub const TOO_LARGE: Close = Close {
        code: 1009,
        reason: "message_too_large",
    };
    /// The server failed.
    pub const FAULT: Close = Close {
        code: 1011,
        reason: "internal_fault",
    };
    /// The client read too slowly: more than 1 MiB waited for it.
    pub const TOO_SLOW: Close = Close {
        code: 1013,
        reason: "too_slow",
    };

    /// The close a sign-in refusal with `status` and `code` ends a socket
    /// with; `None` for one that says nothing of the caller, a store that
    /// can't be reached or a fault, which a message is answered with and
    /// the minute's check leaves for the next.
    pub fn for_refusal(status: u16, code: &str) -> Option<Close> {
        match (status, code) {
            (500..=599, _) => None,
            (_, "not_permitted") => Some(Close::NOT_PERMITTED),
            _ => Some(Close::NOT_SIGNED_IN),
        }
    }
}

/// The GUID RFC 6455 appends to the client's key (section 1.3).
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// What a `GET` to a socket's path asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Handshake {
    /// It doesn't ask to upgrade: 426 `upgrade_required`.
    Plain,
    /// It asks for another version of the protocol than 13: 426 with
    /// `Sec-WebSocket-Version: 13` (RFC 6455, section 4.4).
    Version,
    /// It asks to upgrade without a key that is 16 bytes in base64, or
    /// without `Connection: Upgrade`: 400.
    Unreadable,
    /// It asks rightly: `Sec-WebSocket-Accept` for its key.
    Accept(String),
}

/// Whether `value`, a header's comma-separated list, holds `token`,
/// compared without case.
fn lists(value: Option<&str>, token: &str) -> bool {
    value.is_some_and(|value| {
        value
            .split(',')
            .any(|item| item.trim().eq_ignore_ascii_case(token))
    })
}

/// What `request` asks of a socket's path (RFC 6455, section 4.2.1). A
/// `HEAD` never upgrades.
pub fn handshake(request: &Request) -> Handshake {
    if request.method != "GET" || !lists(request.header("upgrade"), "websocket") {
        return Handshake::Plain;
    }
    if request.header("sec-websocket-version").map(str::trim) != Some("13") {
        return Handshake::Version;
    }
    if !lists(request.header("connection"), "upgrade") {
        return Handshake::Unreadable;
    }
    let Some(key) = request.header("sec-websocket-key").map(str::trim) else {
        return Handshake::Unreadable;
    };
    match jadpo_value::encoding::from_base64(key) {
        Some(bytes) if bytes.len() == 16 => Handshake::Accept(accept(key)),
        _ => Handshake::Unreadable,
    }
}

/// `Sec-WebSocket-Accept` for the client's `key`: the SHA-1 of the key
/// and RFC 6455's GUID, in base64.
pub fn accept(key: &str) -> String {
    let digest = jadpo_value::hash::sha1(format!("{key}{GUID}").as_bytes());
    jadpo_value::encoding::to_base64(&digest)
}

/// The headers an upgrade answers 101 with, for its key's `accept`. No
/// subprotocol is chosen, since none is read: a credential never comes
/// in `Sec-WebSocket-Protocol`.
pub fn switching(accept: String) -> Vec<(String, String)> {
    vec![
        ("upgrade".to_string(), "websocket".to_string()),
        ("connection".to_string(), "Upgrade".to_string()),
        ("sec-websocket-accept".to_string(), accept),
    ]
}

/// The headers of the upgrade that are the upgrade's alone, which no
/// message is sent with: the handshake's, the body's, and those that make
/// a request conditional, keyed or checked for a bot, which a message
/// says itself or never says.
const UPGRADE_ONLY: [&str; 9] = [
    "upgrade",
    "connection",
    "content-length",
    "content-type",
    "transfer-encoding",
    "idempotency-key",
    "if-match",
    "if-unmodified-since",
    "x-bot-check",
];

/// Route `route`'s socket, opened by `upgrade`: the request each message
/// is sent as, without its body, its query or what only the upgrade says.
pub fn opened(route: u32, upgrade: &Request) -> Opened {
    let headers = upgrade
        .headers
        .iter()
        .filter(|(name, _)| {
            let name = name.to_ascii_lowercase();
            !UPGRADE_ONLY.contains(&name.as_str()) && !name.starts_with("sec-websocket-")
        })
        .cloned()
        .collect();
    Opened {
        route,
        request: Request {
            method: "GET".to_string(),
            path: upgrade.path.clone(),
            query: None,
            headers,
            body: Vec::new(),
            address: upgrade.address.clone(),
            too_large: false,
            stream: None,
            socket: Socket::Message,
        },
    }
}

/// What a client's text frame asks for (area 7, "The messages").
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// `{"type": "ping"}`, answered [`PONG`].
    Ping,
    /// A message: its `id`, when it gives one, and its `data` as written.
    Message { id: Option<String>, data: String },
}

/// The answer to `{"type": "ping"}`.
pub const PONG: &str = "{\"type\":\"pong\"}";

/// The frame `text`, read: `{"type": "ping"}`, or `{"id": "…", "data":
/// …}` with `id` 1 to 255 printable ASCII characters and optional. Any
/// other frame, one that isn't UTF-8 or JSON among them, or with a member
/// of its own besides those, is closed with 1007. `data` is passed on as
/// written, for the route to read as a request's body.
pub fn read(text: &[u8]) -> Result<Asked, Close> {
    let doc = jadpo_value::json::Doc::parse(text).ok_or(Close::INVALID)?;
    let members = doc.root().members().ok_or(Close::INVALID)?;
    let text = std::str::from_utf8(text).map_err(|_| Close::INVALID)?;
    if let Some(kind) = members.get("type", false) {
        let ping = kind.text().is_some_and(|kind| kind == "ping");
        return match (ping, members.unknown(&["type"]).is_empty()) {
            (true, true) => Ok(Asked::Ping),
            _ => Err(Close::INVALID),
        };
    }
    if !members.unknown(&["id", "data"]).is_empty() {
        return Err(Close::INVALID);
    }
    let id = match members.get("id", false) {
        None => None,
        Some(id) => {
            let id = id.text().ok_or(Close::INVALID)?;
            let valid = !id.is_empty()
                && id.len() <= jadpo_std::http::IDEMPOTENCY_KEY_MAX
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() || byte == b' ');
            if !valid {
                return Err(Close::INVALID);
            }
            Some(id.into_owned())
        }
    };
    let data = member_text(text, "data").ok_or(Close::INVALID)?;
    Ok(Asked::Message {
        id,
        data: data.to_string(),
    })
}

/// The request message `data`, with `id` when it gives one, is answered
/// as on `opened`'s socket: the upgrade's path and headers, the message's
/// `id` its `Idempotency-Key` (area 7, "Repeats") and its `data` the body.
pub fn request(opened: &Opened, id: Option<&str>, data: &str) -> Request {
    let mut request = opened.request.clone();
    request
        .headers
        .push(("content-type".to_string(), "application/json".to_string()));
    if let Some(id) = id {
        request
            .headers
            .push(("idempotency-key".to_string(), id.to_string()));
    }
    request.body = data.as_bytes().to_vec();
    request.socket = Socket::Message;
    request
}

/// What a message's response is sent back as.
#[derive(Debug, PartialEq, Eq)]
pub enum Sent {
    /// A frame: its reply or its failure.
    Frame(String),
    /// The socket is closed with this.
    Close(Close),
}

/// What message `id`'s `response` is sent back as: a success its reply,
/// `data` its body, none for `Unit`; any other answer its failure, `error`
/// the envelope's; a caller no longer signed in, or no longer let in, a
/// close.
pub fn reply(id: Option<&str>, response: &Response) -> Sent {
    if let Some(Socketed::Closes(close)) = response.socket.as_deref() {
        return Sent::Close(*close);
    }
    let mut out = String::from("{\"type\":");
    let success = (200..300).contains(&response.status);
    out.push_str(if success { "\"reply\"" } else { "\"failure\"" });
    if let Some(id) = id {
        out.push_str(",\"id\":");
        out.push_str(&serde_json::Value::from(id).to_string());
    }
    let body = std::str::from_utf8(&response.body).unwrap_or("");
    if success {
        if !body.trim().is_empty() {
            out.push_str(",\"data\":");
            out.push_str(body.trim());
        }
    } else {
        let error = member_text(body, "error").unwrap_or("{}");
        out.push_str(",\"error\":");
        out.push_str(error);
    }
    out.push('}');
    Sent::Frame(out)
}

/// The text of top-level member `name` of the JSON object `text`, as
/// written; `None` when it has none. `text` has been read as JSON.
fn member_text<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let bytes = text.as_bytes();
    let mut at = space(bytes, 0);
    if bytes.get(at) != Some(&b'{') {
        return None;
    }
    at = space(bytes, at + 1);
    while bytes.get(at) == Some(&b'"') {
        let key_end = string_end(bytes, at)?;
        let key = text.get(at..key_end)?;
        at = space(bytes, key_end);
        if bytes.get(at) != Some(&b':') {
            return None;
        }
        let start = space(bytes, at + 1);
        let end = value_end(bytes, start)?;
        let named = match key.contains('\\') {
            true => serde_json::from_str::<String>(key).ok()? == name,
            false => key.get(1..key.len() - 1) == Some(name),
        };
        if named {
            return text.get(start..end);
        }
        at = space(bytes, end);
        if bytes.get(at) == Some(&b',') {
            at = space(bytes, at + 1);
        }
    }
    None
}

fn space(bytes: &[u8], mut at: usize) -> usize {
    while bytes
        .get(at)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
    {
        at += 1;
    }
    at
}

/// The place after the string starting at `at`, its closing quote's.
fn string_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut at = at + 1;
    loop {
        match bytes.get(at)? {
            b'\\' => at += 2,
            b'"' => return Some(at + 1),
            _ => at += 1,
        }
    }
}

/// The place after the value starting at `at`.
fn value_end(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes.get(at)? {
        b'"' => string_end(bytes, at),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut at = at;
            loop {
                match bytes.get(at)? {
                    b'"' => {
                        at = string_end(bytes, at)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(at + 1);
                        }
                    }
                    _ => {}
                }
                at += 1;
            }
        }
        _ => {
            let mut end = at;
            while bytes.get(end).is_some_and(|byte| {
                !matches!(byte, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
            }) {
                end += 1;
            }
            Some(end)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asking(headers: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".to_string(),
            path: "/lamps/1/live".to_string(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            ..Request::default()
        }
    }

    const ASKS: [(&str, &str); 4] = [
        ("Upgrade", "websocket"),
        ("Connection", "keep-alive, Upgrade"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];

    #[test]
    fn the_accept_key_is_rfc_6455_s_example() {
        // RFC 6455, section 1.3.
        assert_eq!(
            accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert_eq!(
            handshake(&asking(&ASKS)),
            Handshake::Accept("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=".to_string())
        );
    }

    #[test]
    fn a_get_that_doesnt_ask_to_upgrade_is_plain() {
        assert_eq!(handshake(&asking(&[])), Handshake::Plain);
        let mut head = asking(&ASKS);
        head.method = "HEAD".to_string();
        assert_eq!(handshake(&head), Handshake::Plain);
    }

    #[test]
    fn another_version_or_a_bad_key_is_refused() {
        let mut version = ASKS;
        version[2] = ("Sec-WebSocket-Version", "8");
        assert_eq!(handshake(&asking(&version)), Handshake::Version);
        let mut key = ASKS;
        key[3] = ("Sec-WebSocket-Key", "c2hvcnQ=");
        assert_eq!(handshake(&asking(&key)), Handshake::Unreadable);
        let mut connection = ASKS;
        connection[1] = ("Connection", "keep-alive");
        assert_eq!(handshake(&asking(&connection)), Handshake::Unreadable);
    }

    #[test]
    fn a_message_keeps_the_upgrade_s_credential_and_nothing_of_the_handshake() {
        let mut upgrade = asking(&ASKS);
        upgrade.headers.extend([
            (
                "Authorization".to_string(),
                "Bearer jadpo_key_x".to_string(),
            ),
            (
                "Sec-WebSocket-Protocol".to_string(),
                "token.abc".to_string(),
            ),
            ("Idempotency-Key".to_string(), "upgrade".to_string()),
        ]);
        upgrade.query = Some("token=abc".to_string());
        let opened = opened(4, &upgrade);
        let sent = request(&opened, Some("r-1"), "{\"on\":true}");
        let names: Vec<&str> = sent.headers.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Authorization", "content-type", "idempotency-key"]);
        assert_eq!(sent.header("idempotency-key"), Some("r-1"));
        assert_eq!(sent.query, None);
        assert_eq!(sent.body, b"{\"on\":true}");
        assert_eq!(sent.socket, Socket::Message);
    }

    #[test]
    fn a_frame_is_a_ping_or_a_message() {
        assert_eq!(read(br#"{"type": "ping"}"#), Ok(Asked::Ping));
        assert_eq!(
            read(br#"{"id": "r-1", "data": {"on": true, "at": [1, {"x": "}"}]}}"#),
            Ok(Asked::Message {
                id: Some("r-1".to_string()),
                data: r#"{"on": true, "at": [1, {"x": "}"}]}"#.to_string(),
            })
        );
        assert_eq!(
            read(br#"{"data":12.50}"#),
            Ok(Asked::Message {
                id: None,
                data: "12.50".to_string(),
            })
        );
        assert_eq!(
            read(br#"{"\u0064ata": {}}"#),
            Ok(Asked::Message {
                id: None,
                data: "{}".to_string(),
            })
        );
    }

    #[test]
    fn any_other_frame_is_invalid() {
        for frame in [
            &b"not json"[..],
            b"[1]",
            b"{}",
            br#"{"id": "r-1"}"#,
            br#"{"type": "pong"}"#,
            br#"{"type": "ping", "id": "r-1"}"#,
            br#"{"id": "r-1", "data": {}, "token": "x"}"#,
            br#"{"id": 1, "data": {}}"#,
            br#"{"id": "", "data": {}}"#,
            "{\"id\": \"caf\u{e9}\", \"data\": {}}".as_bytes(),
            b"{\"data\": {}} \xff",
        ] {
            assert_eq!(read(frame), Err(Close::INVALID), "{frame:?}");
        }
        let long = format!(r#"{{"id": "{}", "data": {{}}}}"#, "a".repeat(256));
        assert_eq!(read(long.as_bytes()), Err(Close::INVALID));
    }

    #[test]
    fn a_reply_carries_its_data_and_a_failure_its_envelope() {
        let replied = Response {
            status: 200,
            body: b"{\"on\":true}".to_vec(),
            ..Response::default()
        };
        assert_eq!(
            reply(Some("r-1"), &replied),
            Sent::Frame(r#"{"type":"reply","id":"r-1","data":{"on":true}}"#.to_string())
        );
        let unit = Response {
            status: 204,
            ..Response::default()
        };
        assert_eq!(
            reply(None, &unit),
            Sent::Frame(r#"{"type":"reply"}"#.to_string())
        );
        let failed = Response {
            status: 422,
            body: br#"{"error":{"code":"invalid_input","message":"Request input is invalid.","request_id":"q"}}"#
                .to_vec(),
            ..Response::default()
        };
        assert_eq!(
            reply(Some("r\"2"), &failed),
            Sent::Frame(
                r#"{"type":"failure","id":"r\"2","error":{"code":"invalid_input","message":"Request input is invalid.","request_id":"q"}}"#
                    .to_string()
            )
        );
        let closed = Response {
            status: 401,
            socket: Some(Box::new(Socketed::Closes(Close::NOT_SIGNED_IN))),
            ..Response::default()
        };
        assert_eq!(
            reply(Some("r-3"), &closed),
            Sent::Close(Close::NOT_SIGNED_IN)
        );
    }

    #[test]
    fn a_refusal_closes_unless_it_says_nothing_of_the_caller() {
        assert_eq!(
            Close::for_refusal(401, "invalid_credentials"),
            Some(Close::NOT_SIGNED_IN)
        );
        assert_eq!(
            Close::for_refusal(403, "service_disabled"),
            Some(Close::NOT_SIGNED_IN)
        );
        assert_eq!(
            Close::for_refusal(403, "not_permitted"),
            Some(Close::NOT_PERMITTED)
        );
        assert_eq!(Close::for_refusal(503, "authentication_unavailable"), None);
        assert_eq!(Close::for_refusal(500, "internal_fault"), None);
    }
}
