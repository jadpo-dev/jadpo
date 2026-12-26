//! MQTT's packets, as the driver writes and reads them (MQTT 5.0 and
//! 3.1.1; chunk WS5): a fixed header, its type and flags then the
//! remaining length as a variable byte integer, and each packet's own
//! fields. Strings are UTF-8 behind a two-byte length; MQTT 5 adds
//! properties, behind a variable byte integer of their length, to most
//! packets.

/// The packet types.
pub const CONNECT: u8 = 1;
pub const CONNACK: u8 = 2;
pub const PUBLISH: u8 = 3;
pub const PUBACK: u8 = 4;
pub const PUBREC: u8 = 5;
pub const PUBREL: u8 = 6;
pub const PUBCOMP: u8 = 7;
pub const SUBSCRIBE: u8 = 8;
pub const SUBACK: u8 = 9;
pub const UNSUBSCRIBE: u8 = 10;
pub const UNSUBACK: u8 = 11;
pub const PINGREQ: u8 = 12;
pub const PINGRESP: u8 = 13;
pub const DISCONNECT: u8 = 14;

/// The properties the driver writes or reads (MQTT 5.0 §2.2.2.2).
pub const MESSAGE_EXPIRY: u8 = 0x02;
pub const SESSION_EXPIRY: u8 = 0x11;
pub const SERVER_KEEP_ALIVE: u8 = 0x13;
pub const REASON_STRING: u8 = 0x1F;
pub const RECEIVE_MAXIMUM: u8 = 0x21;
pub const USER_PROPERTY: u8 = 0x26;
pub const MAXIMUM_PACKET: u8 = 0x27;

/// The protocol levels: 5 for MQTT 5.0, 4 for 3.1.1.
pub const V5: u8 = 5;
pub const V311: u8 = 4;

/// How a packet doesn't read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken(pub String);

/// A packet's fixed header: its type, its flags and how long the rest is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: u8,
    pub flags: u8,
    pub length: usize,
    /// How many bytes the header itself took.
    pub took: usize,
}

/// The fixed header at the start of `bytes`, once it is whole.
pub fn header(bytes: &[u8]) -> Result<Option<Header>, Broken> {
    let Some(first) = bytes.first() else {
        return Ok(None);
    };
    let mut length: usize = 0;
    let mut shift = 0;
    for at in 1..=4 {
        let Some(byte) = bytes.get(at) else {
            return Ok(None);
        };
        length |= usize::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Ok(Some(Header {
                kind: first >> 4,
                flags: first & 0x0F,
                length,
                took: at + 1,
            }));
        }
        shift += 7;
    }
    Err(Broken("a remaining length longer than four bytes".into()))
}

/// `n` as a variable byte integer.
pub fn varint(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if n == 0 {
            break;
        }
    }
}

/// A packet of `kind` with `flags` around `body`.
pub fn packet(kind: u8, flags: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![(kind << 4) | (flags & 0x0F)];
    varint(body.len(), &mut out);
    out.extend_from_slice(body);
    out
}

/// A string behind its two-byte length.
pub fn string(text: &str, out: &mut Vec<u8>) {
    binary(text.as_bytes(), out);
}

/// Bytes behind their two-byte length.
pub fn binary(bytes: &[u8], out: &mut Vec<u8>) {
    let length = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(bytes.get(..usize::from(length)).unwrap_or(bytes));
}

/// What a connection opens with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connect<'a> {
    pub level: u8,
    pub client_id: &'a str,
    pub username: Option<&'a str>,
    pub password: Option<&'a str>,
    pub keep_alive: u16,
    pub session_expiry: u32,
    pub receive_maximum: u16,
    pub maximum_packet: u32,
}

/// CONNECT: the session kept, never started clean.
pub fn connect(connect: &Connect<'_>) -> Vec<u8> {
    let mut body = Vec::new();
    string("MQTT", &mut body);
    body.push(connect.level);
    let mut flags = 0u8;
    if connect.username.is_some() {
        flags |= 0x80;
    }
    if connect.password.is_some() {
        flags |= 0x40;
    }
    body.push(flags);
    body.extend_from_slice(&connect.keep_alive.to_be_bytes());
    if connect.level == V5 {
        let mut properties = vec![SESSION_EXPIRY];
        properties.extend_from_slice(&connect.session_expiry.to_be_bytes());
        properties.push(RECEIVE_MAXIMUM);
        properties.extend_from_slice(&connect.receive_maximum.to_be_bytes());
        properties.push(MAXIMUM_PACKET);
        properties.extend_from_slice(&connect.maximum_packet.to_be_bytes());
        varint(properties.len(), &mut body);
        body.extend_from_slice(&properties);
    }
    string(connect.client_id, &mut body);
    if let Some(username) = connect.username {
        string(username, &mut body);
    }
    if let Some(password) = connect.password {
        binary(password.as_bytes(), &mut body);
    }
    packet(CONNECT, 0, &body)
}

/// A cursor over a packet's body.
#[derive(Debug)]
pub struct Fields<'b> {
    bytes: &'b [u8],
    at: usize,
}

impl<'b> Fields<'b> {
    pub fn new(bytes: &'b [u8]) -> Fields<'b> {
        Fields { bytes, at: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'b [u8], Broken> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| Broken("too long".into()))?;
        let taken = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| Broken("a packet shorter than its fields".into()))?;
        self.at = end;
        Ok(taken)
    }

    pub fn byte(&mut self) -> Result<u8, Broken> {
        Ok(*self.take(1)?.first().unwrap_or(&0))
    }

    pub fn u16(&mut self) -> Result<u16, Broken> {
        let two = self.take(2)?;
        Ok(u16::from_be_bytes([
            *two.first().unwrap_or(&0),
            *two.get(1).unwrap_or(&0),
        ]))
    }

    pub fn u32(&mut self) -> Result<u32, Broken> {
        let four = self.take(4)?;
        let mut out = [0u8; 4];
        out.copy_from_slice(four);
        Ok(u32::from_be_bytes(out))
    }

    pub fn varint(&mut self) -> Result<usize, Broken> {
        let mut n: usize = 0;
        for shift in [0, 7, 14, 21] {
            let byte = self.byte()?;
            n |= usize::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Ok(n);
            }
        }
        Err(Broken(
            "a variable byte integer longer than four bytes".into(),
        ))
    }

    pub fn string(&mut self) -> Result<String, Broken> {
        let length = usize::from(self.u16()?);
        let bytes = self.take(length)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| Broken("a string that isn't UTF-8".into()))
    }

    pub fn binary(&mut self) -> Result<Vec<u8>, Broken> {
        let length = usize::from(self.u16()?);
        Ok(self.take(length)?.to_vec())
    }

    pub fn rest(&mut self) -> &'b [u8] {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        self.at = self.bytes.len();
        rest
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.bytes.len()
    }

    /// MQTT 5 properties: those the driver reads, by their identifiers,
    /// each as the number it holds; a string or pair is skipped.
    pub fn properties(&mut self) -> Result<Vec<(u8, u32)>, Broken> {
        let length = self.varint()?;
        let mut inner = Fields::new(self.take(length)?);
        let mut out = Vec::new();
        while !inner.is_empty() {
            let id = inner.byte()?;
            match id {
                // A byte.
                0x01 | 0x17 | 0x19 | 0x24 | 0x25 | 0x28 | 0x29 | 0x2A => {
                    out.push((id, u32::from(inner.byte()?)));
                }
                // Two bytes.
                0x13 | 0x21 | 0x22 | 0x23 => out.push((id, u32::from(inner.u16()?))),
                // Four bytes.
                0x02 | 0x11 | 0x18 | 0x27 => out.push((id, inner.u32()?)),
                0x0B => out.push((id, u32::try_from(inner.varint()?).unwrap_or(u32::MAX))),
                // A string or binary.
                0x03 | 0x08 | 0x09 | 0x12 | 0x15 | 0x16 | 0x1A | 0x1C | 0x1F => {
                    inner.binary()?;
                }
                // A pair of strings.
                USER_PROPERTY => {
                    inner.binary()?;
                    inner.binary()?;
                }
                other => return Err(Broken(format!("an unknown property 0x{other:02x}"))),
            }
        }
        Ok(out)
    }
}

/// What the broker answered a CONNECT with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connack {
    pub session_present: bool,
    /// The reason code (MQTT 5) or return code (3.1.1).
    pub code: u8,
    pub keep_alive: Option<u16>,
    pub maximum_packet: Option<u32>,
    /// A two-byte answer, as a 3.1.1 broker writes one, even to a client
    /// that spoke MQTT 5.
    pub short: bool,
}

pub fn connack(body: &[u8], level: u8) -> Result<Connack, Broken> {
    let mut fields = Fields::new(body);
    let flags = fields.byte()?;
    let code = fields.byte()?;
    let short = fields.is_empty();
    let mut out = Connack {
        session_present: flags & 0x01 != 0,
        code,
        keep_alive: None,
        maximum_packet: None,
        short,
    };
    if level == V5 && !short {
        for (id, value) in fields.properties()? {
            match id {
                SERVER_KEEP_ALIVE => out.keep_alive = u16::try_from(value).ok(),
                MAXIMUM_PACKET => out.maximum_packet = Some(value),
                _ => {}
            }
        }
    }
    Ok(out)
}

/// A PUBLISH, either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publish {
    pub topic: String,
    pub qos: u8,
    pub dup: bool,
    pub retain: bool,
    pub packet_id: u16,
    pub payload: Vec<u8>,
}

/// Reads a PUBLISH's body.
pub fn publish(flags: u8, body: &[u8], level: u8) -> Result<Publish, Broken> {
    let mut fields = Fields::new(body);
    let topic = fields.string()?;
    let qos = (flags >> 1) & 0x03;
    if qos == 3 {
        return Err(Broken("a PUBLISH at QoS 3".into()));
    }
    let packet_id = if qos > 0 { fields.u16()? } else { 0 };
    if level == V5 {
        fields.properties()?;
    }
    Ok(Publish {
        topic,
        qos,
        dup: flags & 0x08 != 0,
        retain: flags & 0x01 != 0,
        packet_id,
        payload: fields.rest().to_vec(),
    })
}

/// The topic at the start of a PUBLISH's body, from as much as was read:
/// for a packet too large to keep.
pub fn topic_of(body: &[u8]) -> Option<String> {
    Fields::new(body).string().ok()
}

/// Writes a PUBLISH: on MQTT 5 with the event's id and type as user
/// properties and, for one not retained, what is left of its time as its
/// expiry.
pub fn publish_packet(
    publish: &Publish,
    level: u8,
    user: &[(&str, &str)],
    expiry_seconds: Option<u32>,
) -> Vec<u8> {
    let mut body = Vec::new();
    string(&publish.topic, &mut body);
    if publish.qos > 0 {
        body.extend_from_slice(&publish.packet_id.to_be_bytes());
    }
    if level == V5 {
        let mut properties = Vec::new();
        if let Some(seconds) = expiry_seconds {
            properties.push(MESSAGE_EXPIRY);
            properties.extend_from_slice(&seconds.to_be_bytes());
        }
        for (name, value) in user {
            properties.push(USER_PROPERTY);
            string(name, &mut properties);
            string(value, &mut properties);
        }
        varint(properties.len(), &mut body);
        body.extend_from_slice(&properties);
    }
    body.extend_from_slice(&publish.payload);
    let mut flags = publish.qos << 1;
    if publish.retain {
        flags |= 0x01;
    }
    if publish.dup {
        flags |= 0x08;
    }
    packet(PUBLISH, flags, &body)
}

/// PUBACK, PUBREC, PUBREL or PUBCOMP for `packet_id`, success.
pub fn ack(kind: u8, packet_id: u16) -> Vec<u8> {
    let flags = if kind == PUBREL { 0x02 } else { 0 };
    packet(kind, flags, &packet_id.to_be_bytes())
}

/// What an acknowledgement says: its packet id and reason code, 0 when
/// it gives none.
pub fn acked(body: &[u8]) -> Result<(u16, u8), Broken> {
    let mut fields = Fields::new(body);
    let id = fields.u16()?;
    let code = if fields.is_empty() { 0 } else { fields.byte()? };
    Ok((id, code))
}

/// SUBSCRIBE to each `(filter, qos, retain_handling)`: on 3.1.1 only the
/// quality of service is sent.
pub fn subscribe(packet_id: u16, filters: &[(&str, u8, u8)], level: u8) -> Vec<u8> {
    let mut body = packet_id.to_be_bytes().to_vec();
    if level == V5 {
        body.push(0);
    }
    for (filter, qos, handling) in filters {
        string(filter, &mut body);
        let mut options = qos & 0x03;
        if level == V5 {
            options |= (handling & 0x03) << 4;
        }
        body.push(options);
    }
    packet(SUBSCRIBE, 0x02, &body)
}

/// UNSUBSCRIBE from each filter.
pub fn unsubscribe(packet_id: u16, filters: &[&str], level: u8) -> Vec<u8> {
    let mut body = packet_id.to_be_bytes().to_vec();
    if level == V5 {
        body.push(0);
    }
    for filter in filters {
        string(filter, &mut body);
    }
    packet(UNSUBSCRIBE, 0x02, &body)
}

/// A SUBACK or UNSUBACK: its packet id and each filter's code (3.1.1's
/// UNSUBACK gives none).
pub fn suback(body: &[u8], level: u8) -> Result<(u16, Vec<u8>), Broken> {
    let mut fields = Fields::new(body);
    let id = fields.u16()?;
    if level == V5 {
        fields.properties()?;
    }
    Ok((id, fields.rest().to_vec()))
}

/// A DISCONNECT's reason code: 0 when it gives none.
pub fn disconnect_code(body: &[u8]) -> u8 {
    body.first().copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remaining_length_is_a_variable_byte_integer() {
        for n in [0usize, 127, 128, 16_383, 16_384, 2_097_151, 268_435_455] {
            let mut out = vec![0x30];
            varint(n, &mut out);
            let read = header(&out).expect("reads").expect("whole");
            assert_eq!((read.length, read.took), (n, out.len()));
        }
        assert_eq!(header(&[0x30, 0x80]), Ok(None));
    }

    #[test]
    fn a_publish_reads_back_as_written_on_each_version() {
        for level in [V5, V311] {
            let publish = Publish {
                topic: "cmnd/plug-1/POWER".into(),
                qos: 1,
                dup: false,
                retain: true,
                packet_id: 7,
                payload: b"ON".to_vec(),
            };
            let bytes = publish_packet(&publish, level, &[("id", "e-1")], Some(30));
            let read = header(&bytes).expect("reads").expect("whole");
            assert_eq!(read.kind, PUBLISH);
            let body = &bytes[read.took..];
            assert_eq!(super::publish(read.flags, body, level), Ok(publish.clone()));
        }
    }

    #[test]
    fn a_3_1_1_connack_reads_on_either_version() {
        let short = connack(&[0x00, 0x01], V5).expect("reads");
        assert!(short.short);
        assert_eq!(short.code, 1);
        let long = connack(&[0x01, 0x00, 0x03, SERVER_KEEP_ALIVE, 0x00, 0x3C], V5).expect("reads");
        assert!(long.session_present);
        assert_eq!(long.keep_alive, Some(60));
    }
}
