//! What has happened and the runtime hasn't taken yet.
//!
//! The runtime takes each [`Happening`] in turn, and may be behind: its
//! database may be slow or gone. What waits for it stays bounded however
//! much the devices say: a device has one place, where a report that comes
//! while another waits is put with it, each attribute as it was reported
//! last. A pairing's steps wait in order, a few for each pairing asked for.
//! Of each part of the controller that stopped, only the last time waits.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use super::Happening;
use super::subscriptions::merge;

/// What waits for the runtime, for one reader. It ends once the
/// controller has stopped and all that waited is taken.
#[derive(Clone)]
pub struct Happenings {
    waiting: Arc<Mutex<Waiting>>,
    woken: async_channel::Receiver<()>,
}

/// The controller's side of [`Happenings`]: dropped, it ends them.
pub(super) struct Teller {
    waiting: Arc<Mutex<Waiting>>,
    wake: async_channel::Sender<()>,
}

/// A pair of them.
pub(super) fn channel() -> (Teller, Happenings) {
    let waiting = Arc::new(Mutex::new(Waiting::default()));
    let (wake, woken) = async_channel::bounded(1);
    (
        Teller {
            waiting: Arc::clone(&waiting),
            wake,
        },
        Happenings { waiting, woken },
    )
}

impl core::fmt::Debug for Happenings {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Happenings").finish_non_exhaustive()
    }
}

impl Happenings {
    /// The next, once there is one; `None` when the controller has
    /// stopped and none is left.
    pub async fn recv(&self) -> Option<Happening> {
        loop {
            if let Some(happening) = self.try_recv() {
                return Some(happening);
            }
            if self.woken.recv().await.is_err() {
                // What was told as it stopped.
                return self.try_recv();
            }
        }
    }

    /// The next, if one waits.
    pub fn try_recv(&self) -> Option<Happening> {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl Teller {
    pub(super) fn tell(&self, happening: Happening) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .add(happening);
        let _ = self.wake.try_send(());
    }
}

#[derive(Default)]
struct Waiting {
    pairings: VecDeque<Happening>,
    /// The devices something waits of, in the order they first had.
    devices: VecDeque<Device>,
    trouble: VecDeque<Happening>,
}

/// What waits of one device: what it reported, then whether it stopped
/// answering or left after that.
struct Device {
    node_id: u64,
    reported: Option<Happening>,
    then: Option<Happening>,
}

impl Waiting {
    fn add(&mut self, happening: Happening) {
        let node_id = match &happening {
            Happening::Step { .. } | Happening::Paired { .. } | Happening::Failed { .. } => {
                self.pairings.push_back(happening);
                return;
            }
            Happening::Trouble { what, .. } => {
                self.trouble.retain(
                    |other| !matches!(other, Happening::Trouble { what: of, .. } if of == what),
                );
                self.trouble.push_back(happening);
                return;
            }
            Happening::Reported { node_id, .. }
            | Happening::Unreachable { node_id }
            | Happening::Left { node_id } => *node_id,
        };
        let at = match self
            .devices
            .iter()
            .position(|device| device.node_id == node_id)
        {
            Some(at) => at,
            None => {
                self.devices.push_back(Device {
                    node_id,
                    reported: None,
                    then: None,
                });
                self.devices.len() - 1
            }
        };
        let Some(device) = self.devices.get_mut(at) else {
            return;
        };
        match happening {
            Happening::Reported {
                received_at_ms: now,
                clusters: news,
                description: described,
                ..
            } => {
                // It answers after all.
                device.then = None;
                if let Some(Happening::Reported {
                    received_at_ms,
                    clusters,
                    description,
                    ..
                }) = &mut device.reported
                {
                    *received_at_ms = now;
                    merge(clusters, news);
                    if described.is_some() {
                        *description = described;
                    }
                } else {
                    device.reported = Some(Happening::Reported {
                        node_id,
                        received_at_ms: now,
                        clusters: news,
                        description: described,
                    });
                }
            }
            other => device.then = Some(other),
        }
    }

    fn take(&mut self) -> Option<Happening> {
        if let Some(happening) = self
            .pairings
            .pop_front()
            .or_else(|| self.trouble.pop_front())
        {
            return Some(happening);
        }
        let mut device = self.devices.pop_front()?;
        if let Some(reported) = device.reported.take() {
            if device.then.is_some() {
                self.devices.push_front(device);
            }
            return Some(reported);
        }
        device.then
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tlv;
    use crate::controller::Reported;

    fn reported(node_id: u64, at: i64, attributes: Vec<(u32, Tlv)>) -> Happening {
        Happening::Reported {
            node_id,
            received_at_ms: at,
            clusters: vec![Reported {
                endpoint: 1,
                cluster: 0x0006,
                version: Some(u32::try_from(at).unwrap()),
                attributes,
            }],
            description: None,
        }
    }

    #[test]
    fn a_devices_waiting_reports_are_one_with_the_latest_of_each_attribute() {
        let (teller, happenings) = channel();
        for at in 1..=10_000 {
            teller.tell(reported(7, at, vec![(0, Tlv::Bool(at % 2 == 0))]));
        }
        teller.tell(reported(8, 1, vec![(0, Tlv::Bool(true))]));
        teller.tell(reported(7, 10_001, vec![(1, Tlv::Unsigned(3))]));
        assert_eq!(
            happenings.try_recv(),
            Some(reported(
                7,
                10_001,
                vec![(0, Tlv::Bool(true)), (1, Tlv::Unsigned(3))]
            ))
        );
        assert_eq!(
            happenings.try_recv(),
            Some(reported(8, 1, vec![(0, Tlv::Bool(true))]))
        );
        assert_eq!(happenings.try_recv(), None);
    }

    #[test]
    fn a_device_that_answers_again_before_its_silence_is_taken_was_never_silent() {
        let (teller, happenings) = channel();
        teller.tell(Happening::Unreachable { node_id: 7 });
        teller.tell(reported(7, 1, vec![(0, Tlv::Bool(true))]));
        assert!(matches!(
            happenings.try_recv(),
            Some(Happening::Reported { .. })
        ));
        assert_eq!(happenings.try_recv(), None);

        teller.tell(reported(7, 2, vec![(0, Tlv::Bool(true))]));
        teller.tell(Happening::Left { node_id: 7 });
        assert!(matches!(
            happenings.try_recv(),
            Some(Happening::Reported { .. })
        ));
        assert_eq!(happenings.try_recv(), Some(Happening::Left { node_id: 7 }));
    }

    #[test]
    fn a_part_that_keeps_stopping_waits_once() {
        let (teller, happenings) = channel();
        let trouble = |what, why: u32| Happening::Trouble {
            what,
            why: why.to_string(),
        };
        for why in 0..100 {
            teller.tell(trouble("discovery", why));
        }
        teller.tell(trouble("messages", 1));
        assert_eq!(happenings.try_recv(), Some(trouble("discovery", 99)));
        assert_eq!(happenings.try_recv(), Some(trouble("messages", 1)));
        assert_eq!(happenings.try_recv(), None);
    }

    #[test]
    fn what_waits_is_still_taken_once_the_controller_has_stopped() {
        let (teller, happenings) = channel();
        teller.tell(Happening::Unreachable { node_id: 7 });
        drop(teller);
        let next = || futures_lite::future::block_on(happenings.recv());
        assert_eq!(next(), Some(Happening::Unreachable { node_id: 7 }));
        assert_eq!(next(), None);
    }
}
