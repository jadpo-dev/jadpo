//! `wifi:`, the network a device out of its box is given (area 11,
//! "Pairing a new device"; chunk MT8). Its name and password are held in
//! memory that is wiped when it is dropped, shown by `Debug` as redacted
//! and named by no error; only a device whose attestation passed is sent
//! them, over the pairing's encrypted session.

use zeroize::Zeroizing;

/// The most bytes a network's name has (IEEE 802.11), and Matter's
/// `AddOrUpdateWiFiNetwork` takes.
pub const SSID_MAX: usize = 32;

/// How many bytes a password has: WPA's shortest passphrase, and the 64
/// digits of a key written out, the most Matter takes.
pub const PASSWORD: std::ops::RangeInclusive<usize> = 8..=64;

/// A Wi-Fi network's name and password.
#[derive(Clone, PartialEq, Eq)]
pub struct Wifi {
    ssid: Zeroizing<String>,
    password: Zeroizing<String>,
}

/// Which of a network's two parts no network has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WifiError {
    Ssid,
    Password,
}

impl core::fmt::Display for WifiError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WifiError::Ssid => {
                write!(f, "a Wi-Fi network's name is 1 to {SSID_MAX} bytes long")
            }
            WifiError::Password => write!(
                f,
                "a Wi-Fi network's password is {} to {} bytes long",
                PASSWORD.start(),
                PASSWORD.end()
            ),
        }
    }
}

impl std::error::Error for WifiError {}

impl Wifi {
    pub fn new(ssid: &str, password: &str) -> Result<Wifi, WifiError> {
        if ssid.is_empty() || ssid.len() > SSID_MAX {
            return Err(WifiError::Ssid);
        }
        if !PASSWORD.contains(&password.len()) {
            return Err(WifiError::Password);
        }
        Ok(Wifi {
            ssid: Zeroizing::new(ssid.to_string()),
            password: Zeroizing::new(password.to_string()),
        })
    }

    pub(crate) fn ssid(&self) -> &[u8] {
        self.ssid.as_bytes()
    }

    pub(crate) fn password(&self) -> &[u8] {
        self.password.as_bytes()
    }
}

impl core::fmt::Debug for Wifi {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Wifi(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A password of `length` letters, made afresh.
    fn password(length: usize) -> String {
        let mut random = vec![0; length];
        getrandom::fill(&mut random).unwrap();
        random
            .iter()
            .map(|byte| char::from(b'a' + byte % 26))
            .collect()
    }

    #[test]
    fn a_name_and_password_are_as_long_as_a_networks() {
        let shortest = password(8);
        assert!(Wifi::new("n", &shortest).is_ok());
        assert!(Wifi::new(&"n".repeat(32), &password(64)).is_ok());
        assert_eq!(Wifi::new("", &shortest), Err(WifiError::Ssid));
        assert_eq!(Wifi::new(&"é".repeat(17), &shortest), Err(WifiError::Ssid));
        assert_eq!(Wifi::new("n", &password(7)), Err(WifiError::Password));
        assert_eq!(Wifi::new("n", &password(65)), Err(WifiError::Password));
    }

    #[test]
    fn neither_is_shown() {
        let wifi = Wifi::new("the-network", &password(12)).unwrap();
        assert_eq!(format!("{wifi:?}"), "Wifi(<redacted>)");
        assert!(!WifiError::Ssid.to_string().contains("the-network"));
    }
}
