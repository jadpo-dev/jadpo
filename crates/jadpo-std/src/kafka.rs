//! A connection with `driver: Driver.kafka`, as plain data (area 11, "The
//! Kafka driver"; chunk L2g): the brokers it reaches, the one topic it
//! reads and writes, the consumer group its servers read that topic as,
//! how it signs in and how it is secured. The checker reads these from
//! `app.jadpo`; the driver (`jadpo_drivers::kafka`) is built from them.

use serde::Serialize;

use crate::SaslMechanism;
use crate::connections::{DatabaseTls, Said};

/// One connection with `driver: Driver.kafka`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct KafkaPlan {
    /// `brokers:`, the brokers it bootstraps from: `host:port`, comma
    /// separated, the port 9092 when one gives none.
    pub brokers: Said,
    /// `topic:`, the one topic it reads and publishes to.
    pub topic: Said,
    /// `group:`, the consumer group the app's servers read the topic as;
    /// `None` for a connection only `publishing:` uses.
    pub group: Option<Said>,
    /// `credential: { mechanism: username: password: }`.
    pub credential: Option<KafkaCredential>,
    /// How it is secured, as a database connection is (area 5,
    /// "PostgreSQL over TLS"): TLS against the host's roots but to this
    /// machine, TLS against `authority:`'s certificate, or `tls: false`.
    pub tls: DatabaseTls,
}

/// How a Kafka connection signs in with SASL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct KafkaCredential {
    pub mechanism: SaslMechanism,
    pub username: Said,
    /// The secret setting's number, never read by code.
    pub password: u32,
}

impl KafkaPlan {
    /// The settings it is built from, by number.
    pub fn settings(&self) -> Vec<u32> {
        let authority = match self.tls {
            DatabaseTls::Authority(at) => Some(at),
            DatabaseTls::Roots | DatabaseTls::Off => None,
        };
        [
            self.brokers.setting(),
            self.topic.setting(),
            self.group.as_ref().and_then(Said::setting),
            self.credential
                .as_ref()
                .and_then(|credential| credential.username.setting()),
            self.credential
                .as_ref()
                .map(|credential| credential.password),
            authority,
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// Kafka's own port.
pub const PORT: u16 = 9092;

/// The longest topic name Kafka takes.
pub const NAME_MAX: usize = 249;

/// Whether `name` is a topic's or a group's name as Jadpo takes one:
/// Kafka's own form for a topic, 1 to 249 ASCII letters, digits, `.`, `_`
/// and `-`, and never `.` or `..`. A group is held to the same, so every
/// name reads the same in a broker's tools.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// One broker a connection bootstraps from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Broker {
    pub host: String,
    pub port: u16,
}

/// The brokers `text` lists, `host:port` separated by commas, the port
/// [`PORT`] when one gives none and an IPv6 address in brackets; why not,
/// never the text itself, when it lists none or one doesn't read.
pub fn brokers(text: &str) -> Result<Vec<Broker>, String> {
    let mut out = Vec::new();
    for (at, part) in text.split(',').enumerate() {
        let part = part.trim();
        let place = at + 1;
        if part.is_empty() {
            return Err(format!("broker {place} is empty"));
        }
        if part.contains("://") || part.contains('/') || part.contains('@') {
            return Err(format!(
                "broker {place} isn't `host:port`: a broker is named without a scheme, a path or a user"
            ));
        }
        let (host, port) = if let Some(rest) = part.strip_prefix('[') {
            let Some((host, after)) = rest.split_once(']') else {
                return Err(format!("broker {place}'s address has no closing `]`"));
            };
            let port = match after.strip_prefix(':') {
                Some(port) => Some(port),
                None if after.is_empty() => None,
                None => return Err(format!("broker {place} isn't `host:port`")),
            };
            (host.to_string(), port)
        } else {
            match part.rsplit_once(':') {
                Some((host, port)) => (host.to_string(), Some(port)),
                None => (part.to_string(), None),
            }
        };
        let port = match port {
            None => PORT,
            Some(port) => match port.parse::<u16>() {
                Ok(port) if port > 0 => port,
                _ => return Err(format!("broker {place}'s port isn't a port")),
            },
        };
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            return Err(format!("broker {place} names no host"));
        }
        out.push(Broker { host, port });
    }
    Ok(out)
}

/// Whether `host` is this machine, which a connection reaches without
/// TLS unless it names an authority, as PostgreSQL's driver does.
pub fn this_machine(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brokers_read_as_hosts_and_ports() {
        assert_eq!(
            brokers("b-1.kafka.example.test:9096, b-2.kafka.example.test,[::1]:19092"),
            Ok(vec![
                Broker {
                    host: "b-1.kafka.example.test".into(),
                    port: 9096
                },
                Broker {
                    host: "b-2.kafka.example.test".into(),
                    port: 9092
                },
                Broker {
                    host: "::1".into(),
                    port: 19092
                },
            ])
        );
        assert!(brokers("").is_err());
        assert!(brokers("a:1,,b:2").is_err());
        assert!(brokers("kafka://a:9092").is_err());
        assert!(brokers("a:0").is_err());
        assert!(brokers("a:port").is_err());
        // Why it doesn't read never repeats what was given.
        let why = brokers("user:hunter2@a:9092").unwrap_err();
        assert!(!why.contains("hunter2"), "{why}");
    }

    #[test]
    fn names_are_kafkas_topic_names() {
        assert!(name_ok("warehouse-events"));
        assert!(name_ok("orders.v1_eu"));
        assert!(!name_ok(""));
        assert!(!name_ok("."));
        assert!(!name_ok(".."));
        assert!(!name_ok("with space"));
        assert!(!name_ok(&"a".repeat(250)));
        assert!(name_ok(&"a".repeat(249)));
    }

    #[test]
    fn this_machine_is_localhost_and_loopback_addresses() {
        assert!(this_machine("localhost"));
        assert!(this_machine("127.0.0.1"));
        assert!(this_machine("::1"));
        assert!(!this_machine("kafka.example.test"));
        assert!(!this_machine("10.0.0.4"));
    }

    #[test]
    fn a_connection_is_built_from_its_settings() {
        let plan = KafkaPlan {
            brokers: Said::Setting(1),
            topic: Said::Written("warehouse-events".into()),
            group: Some(Said::Setting(4)),
            credential: Some(KafkaCredential {
                mechanism: SaslMechanism::ScramSha512,
                username: Said::Setting(2),
                password: 3,
            }),
            tls: DatabaseTls::Authority(0),
        };
        assert_eq!(plan.settings(), [1, 4, 2, 3, 0]);
    }
}
