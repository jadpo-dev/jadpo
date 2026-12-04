//! The host a plain HTTP request asks for: its one `Host` header, read from
//! the request's head before anything is passed on.

use crate::Read;
use crate::grants::plain;

/// The most of a request's head read for its `Host`.
pub const LONGEST: usize = 16 * 1024;

/// What the start of an HTTP connection, `bytes`, says of the host it
/// asks for.
pub fn host(bytes: &[u8]) -> Read {
    let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
        return if bytes.len() >= LONGEST {
            Read::Refused("its request's head is too long")
        } else {
            Read::More
        };
    };
    let Ok(head) = std::str::from_utf8(&bytes[..end]) else {
        return Read::Refused("it isn't HTTP");
    };
    let mut lines = head.split("\r\n");
    let request: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
    if request.len() != 3 || !request[2].starts_with("HTTP/1.") {
        return Read::Refused("it isn't HTTP/1");
    }
    let mut hosts = lines.filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return Read::Refused("it doesn't name one host");
    };
    // A port other than HTTP's own isn't passed through.
    let host = match host.rsplit_once(':') {
        Some((host, "80")) => host,
        Some(_) => return Read::Refused("it names a port other than 80"),
        None => host,
    };
    Read::Name(plain(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_a_request_asks_for_is_read() {
        assert_eq!(
            host(b"GET /css?family=Inter HTTP/1.1\r\nUser-Agent: x\r\nhost: Fonts.Example.com\r\n\r\n"),
            Read::Name("fonts.example.com".to_string())
        );
        assert_eq!(
            host(b"GET / HTTP/1.0\r\nHost: fonts.example.com:80\r\n\r\nbody"),
            Read::Name("fonts.example.com".to_string())
        );
        assert_eq!(host(b"GET / HTTP/1.1\r\nHost: fonts.exa"), Read::More);
    }

    #[test]
    fn a_request_naming_no_one_host_is_refused() {
        for request in [
            &b"GET / HTTP/1.1\r\n\r\n"[..],
            b"GET / HTTP/1.1\r\nHost: a.example.com\r\nHost: b.example.com\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: fonts.example.com:8080\r\n\r\n",
            b"\x16\x03\x01\x00\x05hello\r\n\r\n",
            b"CONNECT fonts.example.com:443\r\n\r\n",
        ] {
            assert!(matches!(host(request), Read::Refused(_)), "{request:?}");
        }
        assert!(matches!(host(&[b'a'; LONGEST]), Read::Refused(_)));
    }
}
