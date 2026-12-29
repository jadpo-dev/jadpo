//! What the controller reads of a device as it pairs (area 11, "Devices
//! and endpoints"; chunk MT3), and again when it says it has changed
//! (chunk MT6): its basic information and each endpoint's device types,
//! clusters and feature maps, by Matter's own numbers. The native host
//! names them as `Matter.Device` holds them.
//!
//! A device is a stranger until it has proved what it is, and even then
//! its answers are only its say: every list is bounded, every text is cut
//! to Matter's own limit and has its control characters taken out (a
//! vendor name is printed on an operator's terminal), and an answer that
//! doesn't read is left out rather than trusted.

/// What a device was found to be as it paired: the vendor and product its
/// certificates prove, how it is reached, and what it says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceReport {
    pub vendor_id: u16,
    pub product_id: u16,
    pub network: Network,
    pub attestation: crate::Attestation,
    /// Its attestation certificates, as a revocation list names one.
    pub certificates: crate::attestation::Certificates,
    /// The revocation lists that couldn't be read which may name one.
    pub unread: Vec<crate::attestation::UnreadList>,
    pub description: Description,
}

/// What a device says of itself, which an update may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub vendor_name: Option<String>,
    pub product_name: Option<String>,
    pub serial_number: Option<String>,
    pub unique_id: Option<String>,
    pub software_version: Option<String>,
    /// Its parts, every endpoint but the root, by number.
    pub endpoints: Vec<EndpointReport>,
}

/// One endpoint, by Matter's numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndpointReport {
    pub number: u16,
    /// Its device types' ids.
    pub device_types: Vec<u32>,
    /// Its server clusters' ids.
    pub clusters: Vec<u32>,
    /// The feature map of each of its clusters that has one, by cluster
    /// id, for the clusters Jadpo knows.
    pub features: Vec<(u32, u32)>,
}

/// How a device is reached, as its network commissioning cluster says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Ethernet,
    Wifi,
    Thread,
}

impl Network {
    /// Its name in Jadpo, `Matter.Network`'s value.
    pub fn name(self) -> &'static str {
        match self {
            Network::Ethernet => "ethernet",
            Network::Wifi => "wifi",
            Network::Thread => "thread",
        }
    }

    /// The network a feature map of the network commissioning cluster
    /// names: Wi-Fi (bit 0), Thread (bit 1) or Ethernet (bit 2).
    pub fn from_features(map: u32) -> Network {
        if map & 0b001 != 0 {
            Network::Wifi
        } else if map & 0b010 != 0 {
            Network::Thread
        } else {
            Network::Ethernet
        }
    }
}

/// The most endpoints a device's record keeps: Matter's own limit on an
/// endpoint's number is 65534, and a device that claims more parts than
/// this is lying about something.
pub const MAX_ENDPOINTS: usize = 64;
/// The most device types, clusters or feature maps an endpoint keeps.
pub const MAX_PER_ENDPOINT: usize = 64;
/// The most characters of a vendor or product name, a serial number or a
/// unique id (Matter Core 11.1.5).
pub const NAME_MAX: usize = 32;
/// The most characters of a software version's text (Matter Core 11.1.5).
pub const VERSION_MAX: usize = 64;

/// Whether a character of a device's text is one no one sees, or turns the
/// text after it around: a control character, a zero-width one or one that
/// sets the text's direction (Unicode's `Default_Ignorable_Code_Point` and
/// `Bidi_Control`, those a name has no use for).
fn unseen(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{61C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// `text` as a record keeps it: at most `max` characters, each one that is
/// seen, so an escape sequence a device sends never reaches a terminal and
/// its name never reads as another; `None` once nothing is left.
pub fn cleaned(text: &str, max: usize) -> Option<String> {
    let kept: String = text.chars().filter(|ch| !unseen(*ch)).take(max).collect();
    let kept = kept.trim().to_string();
    (!kept.is_empty()).then_some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_devices_text_loses_its_control_characters() {
        assert_eq!(
            cleaned("Acme\u{1b}[2J Lighting", NAME_MAX),
            Some("Acme[2J Lighting".to_string())
        );
        assert_eq!(cleaned("\u{7}\u{0}", NAME_MAX), None);
        assert_eq!(
            cleaned("Acme\u{202E}pmaL\u{200B} \u{2066}1\u{FEFF}", NAME_MAX),
            Some("AcmepmaL 1".to_string())
        );
        assert_eq!(
            cleaned(&"x".repeat(40), NAME_MAX).map(|t| t.len()),
            Some(32)
        );
    }

    #[test]
    fn the_network_is_the_commissioning_clusters() {
        assert_eq!(Network::from_features(0b001), Network::Wifi);
        assert_eq!(Network::from_features(0b010), Network::Thread);
        assert_eq!(Network::from_features(0b100), Network::Ethernet);
        assert_eq!(Network::from_features(0), Network::Ethernet);
    }
}
