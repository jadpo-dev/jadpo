//! `thread:`, the Thread network a device out of its box is given (area
//! 11, "Pairing a new device"; chunk MT9), held as [`crate::wifi`] holds a
//! Wi-Fi network's password: a dataset has the network's key, so its bytes
//! are in memory that is wiped when it is dropped, shown by `Debug` as
//! redacted and named by no error; only a device whose attestation passed
//! is sent them, over the pairing's encrypted session.

use jadpo_std::matter::dataset;
use zeroize::Zeroizing;

/// What is wrong with a text that isn't a dataset: nothing the text says.
pub use jadpo_std::matter::dataset::Problem as ThreadDatasetError;

/// A Thread network's active operational dataset.
#[derive(Clone, PartialEq, Eq)]
pub struct ThreadDataset {
    room: Zeroizing<dataset::Room>,
    length: usize,
    extended_pan_id: [u8; 8],
}

impl ThreadDataset {
    /// The dataset `text` writes in hexadecimal, as a
    /// `Matter.ThreadDataset` setting holds it.
    pub fn read(text: &str) -> Result<ThreadDataset, ThreadDatasetError> {
        let mut room = Zeroizing::new([0; dataset::MAX_BYTES]);
        let read = dataset::read(text, &mut room)?;
        let (length, extended_pan_id) = (read.tlvs().len(), read.extended_pan_id());
        Ok(ThreadDataset {
            room,
            length,
            extended_pan_id,
        })
    }

    /// Its bytes, exactly as they were written: secret, so what takes them
    /// wipes its copy.
    pub fn tlvs(&self) -> &[u8] {
        self.room.get(..self.length).unwrap_or_default()
    }

    /// The network's extended PAN ID, which is its id in Matter's network
    /// commissioning cluster (Matter Core 11.9.5.3).
    pub(crate) fn network_id(&self) -> &[u8] {
        &self.extended_pan_id
    }
}

impl core::fmt::Debug for ThreadDataset {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ThreadDataset(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made() -> String {
        dataset::generate(&|bytes| getrandom::fill(bytes).is_ok()).unwrap()
    }

    #[test]
    fn a_dataset_is_held_as_it_was_written() {
        let text = made();
        let held = ThreadDataset::read(&text).unwrap();
        let hex: String = held
            .tlvs()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(hex, text);
        // The network's id is in it, after its type and length.
        let id: String = held
            .network_id()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert!(text.contains(&format!("0208{id}")));
    }

    #[test]
    fn it_is_never_shown() {
        let text = made();
        let held = ThreadDataset::read(&text).unwrap();
        assert_eq!(format!("{held:?}"), "ThreadDataset(<redacted>)");
        let refused = ThreadDataset::read(&text[..60]).unwrap_err();
        assert!(!refused.to_string().contains(&text[20..32]), "{refused}");
    }
}
