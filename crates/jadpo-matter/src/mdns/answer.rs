//! What an mDNS message says of a service, as rs-matter reads it, within
//! the bounds a device's own answer keeps to. Anything on the network may
//! have sent it.

use std::net::IpAddr;

use rs_matter::transport::network::mdns::builtin::parse_into_answer;
#[cfg(target_os = "macos")]
use rs_matter::transport::network::mdns::{DottedName, MdnsRemoteService};

/// The most addresses taken from one answer: rs-matter tries four.
pub const ADDRESSES: usize = 8;

/// The most of a device's own settings (its TXT record) taken from one
/// answer, where Matter has eleven.
pub const TEXTS: usize = 32;

/// Where a service is, by one answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// Its instance's whole name, dotted.
    pub name: String,
    pub port: u16,
    pub addrs: Vec<IpAddr>,
    pub texts: Vec<(String, String)>,
    /// The interface its link-local addresses are on, `0` when not known.
    pub scope: u32,
}

impl Answer {
    /// The answer `message` holds, heard on the interface `scope`: `None`
    /// for one that names no service, port or address a device may have.
    pub fn read(message: &[u8], scope: u32) -> Option<Answer> {
        let said = parse_into_answer(message, Some(scope)).ok()??;
        let port = said.port.filter(|port| *port != 0)?;
        // Each address asked of rs-matter reads the message again, so no
        // more are than may be kept.
        let addrs: Vec<IpAddr> = said.addrs.take(ADDRESSES).filter(usable).collect();
        if addrs.is_empty() {
            return None;
        }
        Some(Answer {
            name: said.instance_name.to_string(),
            port,
            addrs,
            texts: said
                .txt
                .take(TEXTS)
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            scope,
        })
    }

    /// Hands it to `deposit` as rs-matter takes it.
    #[cfg(target_os = "macos")]
    pub(crate) fn give<R>(
        &self,
        deposit: impl FnOnce(
            &MdnsRemoteService<
                DottedName<'_>,
                std::iter::Copied<std::slice::Iter<'_, IpAddr>>,
                std::iter::Copied<std::slice::Iter<'_, (&str, &str)>>,
            >,
        ) -> R,
    ) -> R {
        let texts: Vec<(&str, &str)> = self
            .texts
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        deposit(&MdnsRemoteService {
            instance_name: DottedName(&self.name),
            port: Some(self.port),
            addrs: self.addrs.iter().copied(),
            txt: texts.iter().copied(),
            scope_id: self.scope,
        })
    }
}

/// Whether a device can be at `ip`.
fn usable(ip: &IpAddr) -> bool {
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || matches!(ip, IpAddr::V4(v4) if v4.is_broadcast()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "0000000000000001-0000000000000002._matter._tcp.local";

    fn labels(name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for label in name.split('.') {
            out.push(u8::try_from(label.len()).unwrap());
            out.extend(label.as_bytes());
        }
        out.push(0);
        out
    }

    fn message(records: &[(&str, u16, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![0, 0, 0x84, 0, 0, 0];
        out.extend(u16::try_from(records.len()).unwrap().to_be_bytes());
        out.extend([0; 4]);
        for (name, kind, data) in records {
            out.extend(labels(name));
            out.extend(kind.to_be_bytes());
            out.extend([0, 1, 0, 0, 0, 10]);
            out.extend(u16::try_from(data.len()).unwrap().to_be_bytes());
            out.extend(data);
        }
        out
    }

    fn service(port: u16) -> (&'static str, u16, Vec<u8>) {
        let mut data = vec![0, 0, 0, 0];
        data.extend(port.to_be_bytes());
        data.extend(labels("plug.local"));
        (NAME, 33, data)
    }

    fn address(last: u8) -> (&'static str, u16, Vec<u8>) {
        ("plug.local", 1, vec![192, 0, 2, last])
    }

    #[test]
    fn an_answer_gives_the_port_the_addresses_and_the_settings() {
        let link_local: std::net::Ipv6Addr = "fe80::7".parse().unwrap();
        let said = message(&[
            service(5540),
            (NAME, 16, b"\x07SII=500\x03T=1".to_vec()),
            ("plug.local", 28, link_local.octets().to_vec()),
            address(7),
            ("another.local", 1, vec![192, 0, 2, 8]),
        ]);
        let answer = Answer::read(&said, 4).expect("an answer");
        assert_eq!(answer.name, NAME);
        assert_eq!(answer.port, 5540);
        assert_eq!(
            answer.addrs,
            [
                IpAddr::V6(link_local),
                "192.0.2.7".parse::<IpAddr>().unwrap()
            ]
        );
        assert_eq!(
            answer.texts,
            [
                ("SII".to_string(), "500".to_string()),
                ("T".to_string(), "1".to_string())
            ]
        );
        assert_eq!(answer.scope, 4);
        // Cut short anywhere it is no answer or part of one, never a panic.
        for end in 0..said.len() {
            let _ = Answer::read(&said[..end], 4);
        }
        // A question is no answer.
        let mut asked = said;
        asked[2] = 0;
        assert_eq!(Answer::read(&asked, 4), None);
    }

    #[test]
    fn an_answer_is_bounded_and_names_somewhere_a_device_can_be() {
        let mut records = vec![service(5540), (NAME, 16, b"\x03A=1".repeat(200))];
        records.extend((0..200).map(address));
        let answer = Answer::read(&message(&records), 4).expect("an answer");
        assert_eq!(answer.addrs.len(), ADDRESSES);
        assert_eq!(answer.texts.len(), TEXTS);

        assert_eq!(Answer::read(&message(&[service(0), address(7)]), 4), None);
        assert_eq!(Answer::read(&message(&[service(5540)]), 4), None);
        for nowhere in [[127, 0, 0, 1], [0, 0, 0, 0], [224, 0, 0, 251], [255; 4]] {
            let said = message(&[service(5540), ("plug.local", 1, nowhere.to_vec())]);
            assert_eq!(Answer::read(&said, 4), None, "{nowhere:?}");
        }
    }
}
