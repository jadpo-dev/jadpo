//! What OpenThread keeps between one start of its stack and the next, in
//! this process's memory alone: the network's dataset, how far its frame
//! counters have gone, its own address and its children.
//!
//! It holds the network's keys, which Jadpo never stores (area 11, "Keys
//! and secrets"), so it isn't written anywhere and each value is wiped as
//! it goes. A radio that resets or is plugged in again is given a stack
//! that starts from it, as a device that restarted would: with its own
//! address and counters past any it sent with, so no frame is ever sealed
//! twice with one number. After Jadpo itself restarts there is none, and
//! the stack is a new router, whose new random address starts its
//! counters afresh.

use openthread::{Settings, SettingsError, SettingsKey};
use zeroize::Zeroizing;

/// The most values kept, of every kind: a child's record each for the 64
/// a router may have, and a few more.
const VALUES_MAX: usize = 128;

/// OpenThread's settings, held in memory.
#[derive(Default)]
pub(crate) struct Kept {
    /// Each value by its key, in the order it was added.
    values: Vec<(u16, Zeroizing<Vec<u8>>)>,
}

impl Kept {
    /// Whether a network's dataset is held, so the stack goes on with it
    /// rather than the one it was first given: the network may have changed
    /// its own since.
    pub(crate) fn has_network(&self) -> bool {
        self.values
            .iter()
            .any(|(key, _)| *key == SettingsKey::ActiveDataset as u16)
    }
}

impl Settings for Kept {
    fn init(&mut self, _sensitive: &[u16]) {}

    /// Copies as much of the value as `room` takes, and gives its whole
    /// length, as `otPlatSettingsGet` does.
    fn get(
        &mut self,
        key: u16,
        index: usize,
        room: &mut [u8],
    ) -> Result<Option<usize>, SettingsError> {
        let mut of_key = self.values.iter().filter(|(kept, _)| *kept == key);
        let Some((_, value)) = of_key.nth(index) else {
            return Ok(None);
        };
        for (to, from) in room.iter_mut().zip(value.iter()) {
            *to = *from;
        }
        Ok(Some(value.len()))
    }

    fn add(&mut self, key: u16, value: &[u8]) -> Result<(), SettingsError> {
        if self.values.len() >= VALUES_MAX {
            return Err(SettingsError::NoBufs);
        }
        self.values.push((key, Zeroizing::new(value.to_vec())));
        Ok(())
    }

    fn remove(&mut self, key: u16, index: Option<usize>) -> Result<bool, SettingsError> {
        let before = self.values.len();
        let mut at = 0;
        self.values.retain(|(kept, _)| {
            if *kept != key {
                return true;
            }
            at += 1;
            index.is_some_and(|index| index != at - 1)
        });
        Ok(self.values.len() < before)
    }

    fn set(&mut self, key: u16, value: &[u8]) -> Result<(), SettingsError> {
        self.remove(key, None)?;
        self.add(key, value)
    }

    fn clear(&mut self) -> Result<(), SettingsError> {
        self.values.clear();
        Ok(())
    }

    fn deinit(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(kept: &mut Kept, key: u16) -> Vec<Vec<u8>> {
        let mut room = [0; 8];
        (0..)
            .map_while(|at| kept.get(key, at, &mut room).unwrap())
            .zip(0..)
            .map(|(length, at)| {
                kept.get(key, at, &mut room).unwrap();
                room[..length.min(8)].to_vec()
            })
            .collect()
    }

    #[test]
    fn values_are_kept_by_key_in_the_order_they_came() {
        let mut kept = Kept::default();
        kept.add(5, b"one").unwrap();
        kept.add(6, b"other").unwrap();
        kept.add(5, b"two").unwrap();
        kept.add(5, b"three").unwrap();
        assert!(kept.remove(5, Some(1)).unwrap());
        assert_eq!(all(&mut kept, 5), [b"one".to_vec(), b"three".to_vec()]);
        kept.set(5, b"only").unwrap();
        assert_eq!(all(&mut kept, 5), [b"only".to_vec()]);
        assert!(!kept.remove(5, Some(1)).unwrap());
        assert!(kept.remove(5, None).unwrap());
        assert!(!kept.remove(5, None).unwrap());
        assert_eq!(all(&mut kept, 6), [b"other".to_vec()]);
    }

    #[test]
    fn a_value_longer_than_its_room_gives_its_whole_length() {
        let mut kept = Kept::default();
        kept.set(1, b"longer").unwrap();
        let mut room = [0; 3];
        assert_eq!(kept.get(1, 0, &mut room), Ok(Some(6)));
        assert_eq!(&room, b"lon");
        assert_eq!(kept.get(1, 0, &mut []), Ok(Some(6)));
    }

    #[test]
    fn no_more_than_its_most_is_kept() {
        let mut kept = Kept::default();
        for _ in 0..VALUES_MAX {
            kept.add(5, b"child").unwrap();
        }
        assert_eq!(kept.add(5, b"child"), Err(SettingsError::NoBufs));
    }
}
