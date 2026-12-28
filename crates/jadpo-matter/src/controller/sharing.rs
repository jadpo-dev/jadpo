//! Opening a paired device's pairing window for another app (area 11,
//! "Sharing a device, and its access"; chunk MT11): Administrator
//! Commissioning's `OpenCommissioningWindow`, over the device's
//! operational session.
//!
//! The window takes a passcode drawn for it alone, never the device's own:
//! the device is given the passcode's verifier, which opens nothing by
//! itself, and only [`SharingCode`] holds what does. Each opening draws the
//! passcode, its salt and the discriminator again, so an earlier code, or
//! one whose answer was lost, never opens a later window.
//!
//! A device has one window at a time. One Jadpo itself opened before is
//! closed and opened again with the new code, since whoever asks again
//! wants a code that works; one another app or the device's button opened
//! is theirs and stays. A window closes by itself on the device, when a
//! device pairs through it or its time is up, so nothing here has to be
//! running for that.

use core::ops::RangeInclusive;

use rs_matter::BasicCommData;
use rs_matter::crypto::Crypto;
use rs_matter::dm::clusters::decl::administrator_commissioning;
use rs_matter::dm::clusters::decl::administrator_commissioning::{
    AdministratorCommissioningClient as _, CommandId, CommissioningWindowStatusEnum, StatusCode,
};
use rs_matter::dm::clusters::decl::operational_credentials::OperationalCredentialsClient as _;
use rs_matter::error::Error;
use rs_matter::im::IMStatusCode;
use rs_matter::pairing::DiscoveryCapabilities;
use rs_matter::pairing::qr::{CommFlowType, NoOptionalData, QrPayload, no_optional_data};
use rs_matter::sc::pase::spake2p::{Spake2P, Spake2pVerifierStr};
use rs_matter::sc::pase::{Spake2pVerifierPassword, Spake2pVerifierPasswordRef};
use rs_matter::tlv::{TLVTag, TLVWrite as _};
use rs_matter::utils::timers::{Duration, Timer};
use zeroize::{Zeroize as _, Zeroizing};

use jadpo_std::matter::setup_code;

use super::answers::Invoked;
use super::{Answered, Node, ROOT, STEP_SECS, answered_status, invoke, status_code};

/// How long a window may be open: the least and the most a device takes
/// (Matter Core 11.19.8.1).
pub const WINDOW_SECS: RangeInclusive<u16> = 180..=900;

/// The rounds of key derivation the window's passcode takes, of the 1,000
/// to 100,000 Matter allows: rs-matter's own number. The passcode is worth
/// nothing once the window closes and the device allows few guesses while
/// it is open, so more would only hold up the app that pairs.
const ROUNDS: u32 = 2_000;

/// The salt's length, the longest Matter allows.
const SALT_LEN: usize = 32;

/// How long after asking a device takes the command itself, which Matter
/// has it take only as a timed one: the SDK's own number.
const TIMED_MS: u16 = 10_000;

/// How often a window is asked for once Jadpo's own earlier one is closed:
/// a device may still be undoing a pairing that was under way through it.
const AGAIN: u32 = 4;

/// Which device to share, and for how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareRequest {
    pub node_id: u64,
    /// The device's own vendor and product, for the QR code.
    pub vendor_id: u16,
    pub product_id: u16,
    /// Within [`WINDOW_SECS`].
    pub window_secs: u16,
}

/// The code that pairs a shared device with another app, in memory that is
/// wiped when it is dropped; `Debug` shows neither form.
#[derive(Clone, PartialEq, Eq)]
pub struct SharingCode {
    /// Eleven digits, as `34970112332`.
    pub manual: Zeroizing<String>,
    /// The text its QR code holds, `MT:` first.
    pub qr: Zeroizing<String>,
    /// Whether it replaced a code Jadpo gave before, which opens nothing
    /// now.
    pub replaced: bool,
}

impl core::fmt::Debug for SharingCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SharingCode")
            .field("code", &"<redacted>")
            .field("replaced", &self.replaced)
            .finish()
    }
}

/// How sharing a device went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shared {
    /// Its window is open, and this code pairs it.
    Opened(SharingCode),
    /// Another app, or the device's own button, has its window open.
    WindowOpen,
    /// Another app is pairing with it or changing it now.
    Busy,
    /// It refused, with this interaction-model status code.
    Refused(u8),
    /// It didn't answer, or this machine gave no randomness.
    Unreachable,
}

/// How asking a device to open its window went.
enum Offered {
    Opened(SharingCode),
    Busy,
    Refused(u8),
    Unreachable,
}

/// Whose window a device says is open.
enum Window {
    None,
    Ours,
    Another,
}

impl<C: Crypto> Node<'_, C> {
    /// Opens the device's window, for as long as `wanted` says that its
    /// asker is still there to be given the code.
    pub(super) async fn share(&self, request: &ShareRequest, wanted: impl Fn() -> bool) -> Shared {
        let node_id = request.node_id;
        let shared = self.shared(request, wanted).await;
        match &shared {
            Shared::Opened(_) => log::info!(
                "matter: node {node_id:016X}'s pairing window is open for {} seconds",
                request.window_secs
            ),
            other => log::info!("matter: node {node_id:016X} wasn't shared: {other:?}"),
        }
        shared
    }

    async fn shared(&self, request: &ShareRequest, wanted: impl Fn() -> bool) -> Shared {
        match self.offer(request, &wanted).await {
            Offered::Opened(code) => return Shared::Opened(code),
            Offered::Refused(status) => return Shared::Refused(status),
            Offered::Unreachable => return Shared::Unreachable,
            Offered::Busy => {}
        }
        match self.window(request.node_id).await {
            Some(Window::Ours) => {}
            Some(Window::Another) => return Shared::WindowOpen,
            Some(Window::None) => return Shared::Busy,
            None => return Shared::Unreachable,
        }
        if !self.close_window(request.node_id).await {
            return Shared::Unreachable;
        }
        for tried in 1..=AGAIN {
            match self.offer(request, &wanted).await {
                Offered::Opened(code) => {
                    return Shared::Opened(SharingCode {
                        replaced: true,
                        ..code
                    });
                }
                Offered::Refused(status) => return Shared::Refused(status),
                Offered::Unreachable => return Shared::Unreachable,
                Offered::Busy if tried < AGAIN => Timer::after(Duration::from_secs(1)).await,
                Offered::Busy => {}
            }
        }
        Shared::Busy
    }

    /// Asks the device to open its window for a passcode drawn now.
    async fn offer(&self, request: &ShareRequest, wanted: &impl Fn() -> bool) -> Offered {
        let Some(drawn) = Drawn::new(self.crypto) else {
            log::error!("matter: no pairing code could be made for a shared device");
            return Offered::Unreachable;
        };
        let Some(code) = drawn.code(request.vendor_id, request.product_id) else {
            log::error!("matter: no pairing code could be written for a shared device");
            return Offered::Unreachable;
        };
        let Some(exchange) = self.operational(request.node_id).await else {
            return Offered::Unreachable;
        };
        if !wanted() {
            return Offered::Unreachable;
        }
        let asked = self
            .bounded(
                STEP_SECS,
                invoke(
                    exchange,
                    Some(TIMED_MS),
                    ROOT,
                    administrator_commissioning::FULL_CLUSTER.id,
                    CommandId::OpenCommissioningWindow as u32,
                    // `OpenCommissioningWindow`'s fields, by their ids:
                    // the timeout, the passcode's verifier, the
                    // discriminator, and the rounds and salt it was made
                    // with (Matter Core 11.19.8.1).
                    |w| {
                        w.start_struct(&TLVTag::Context(1))?;
                        w.u16(&TLVTag::Context(0), request.window_secs)?;
                        w.str(&TLVTag::Context(1), drawn.verifier.access())?;
                        w.u16(&TLVTag::Context(2), drawn.comm.discriminator)?;
                        w.u32(&TLVTag::Context(3), ROUNDS)?;
                        w.str(&TLVTag::Context(4), drawn.salt.as_slice())?;
                        w.end_container()?;
                        Ok(())
                    },
                ),
            )
            .await;
        match said(asked.map_err(|failure| failure.matter())) {
            Said::Done => Offered::Opened(code),
            Said::Status {
                cluster: Some(cluster),
                ..
            } if cluster == StatusCode::Busy as u8 => Offered::Busy,
            Said::Status { status, .. } if status == status_code(IMStatusCode::Busy) => {
                Offered::Busy
            }
            Said::Status { status, .. } => Offered::Refused(status),
            // The window may be open, for a code nobody has: it closes by
            // itself, and sharing the device again replaces it.
            Said::Nothing => Offered::Unreachable,
        }
    }

    /// Whose window the device says is open; `None` when it doesn't answer.
    async fn window(&self, node_id: u64) -> Option<Window> {
        let exchange = self.operational(node_id).await?;
        let status = self
            .bounded(
                STEP_SECS,
                exchange
                    .administrator_commissioning()
                    .window_status_read(ROOT),
            )
            .await
            .ok()?;
        if status == CommissioningWindowStatusEnum::WindowNotOpen {
            return Some(Window::None);
        }
        let exchange = self.operational(node_id).await?;
        let opener = self
            .bounded(
                STEP_SECS,
                exchange
                    .administrator_commissioning()
                    .admin_fabric_index_read(ROOT),
            )
            .await
            .ok()?;
        let exchange = self.operational(node_id).await?;
        let own = self
            .bounded(
                STEP_SECS,
                exchange
                    .operational_credentials()
                    .current_fabric_index_read(ROOT),
            )
            .await
            .ok()?;
        // A window opened at the device names no fabric.
        let ours = status == CommissioningWindowStatusEnum::EnhancedWindowOpen
            && opener.into_option() == Some(own);
        Some(if ours { Window::Ours } else { Window::Another })
    }

    /// Closes the device's window, with any pairing under way through it;
    /// `false` when it doesn't answer. One that closed by itself since is
    /// closed.
    async fn close_window(&self, node_id: u64) -> bool {
        let Some(exchange) = self.operational(node_id).await else {
            return false;
        };
        let asked = self
            .bounded(
                STEP_SECS,
                invoke(
                    exchange,
                    Some(TIMED_MS),
                    ROOT,
                    administrator_commissioning::FULL_CLUSTER.id,
                    CommandId::RevokeCommissioning as u32,
                    |w| Ok(crate::tlv::write_struct(w, &TLVTag::Context(1), &[])?),
                ),
            )
            .await;
        // What it refuses leaves the window open, which opening it again
        // then says.
        !matches!(
            said(asked.map_err(|failure| failure.matter())),
            Said::Nothing
        )
    }
}

/// What a device said of a command.
enum Said {
    Done,
    Status { status: u8, cluster: Option<u8> },
    Nothing,
}

fn said(asked: Result<Invoked, Option<Error>>) -> Said {
    match asked {
        Ok(invoked) => match invoked.answered() {
            Answered::Done => Said::Done,
            Answered::Status(status) => Said::Status {
                status,
                cluster: invoked.cluster_status(),
            },
            _ => Said::Nothing,
        },
        Err(Some(error)) => answered_status(&error).map_or(Said::Nothing, |status| Said::Status {
            status,
            cluster: None,
        }),
        Err(None) => Said::Nothing,
    }
}

/// What one window is opened with, drawn for it alone; its passcode is
/// wiped when it is dropped.
struct Drawn {
    comm: BasicCommData,
    salt: Zeroizing<[u8; SALT_LEN]>,
    verifier: Spake2pVerifierStr,
}

impl Drawn {
    /// `None` when the system gives no randomness.
    fn new<C: Crypto>(crypto: &C) -> Option<Drawn> {
        let mut salt = Zeroizing::new([0u8; SALT_LEN]);
        getrandom::fill(salt.as_mut_slice()).ok()?;
        let mut bytes = [0u8; 2];
        getrandom::fill(&mut bytes).ok()?;
        let comm = BasicCommData {
            password: passcode()?,
            discriminator: u16::from_le_bytes(bytes) & 0x0FFF,
        };
        let mut verifier = Spake2pVerifierStr::new();
        Spake2P::compute_verifier(
            crypto,
            comm.password.reference(),
            ROUNDS,
            salt.as_slice(),
            &mut verifier,
        )
        .ok()?;
        Some(Drawn {
            comm,
            salt,
            verifier,
        })
    }

    /// Both forms of the code, read back as another app reads them before
    /// anyone is given them. A vendor or product Matter has no such number
    /// of is left out of the QR code, whose code pairs without them.
    fn code(&self, vendor_id: u16, product_id: u16) -> Option<SharingCode> {
        let mut digits = self.comm.compute_pairing_code().into_bytes();
        let manual = core::str::from_utf8(&digits)
            .ok()
            .map(|digits| Zeroizing::new(digits.to_string()));
        digits.as_mut_slice().zeroize();
        let manual = manual?;
        let mut payload = self.payload(vendor_id, product_id);
        if !payload.is_valid() {
            payload = self.payload(0, 0);
        }
        // Three characters and Base-38's nineteen for the eleven bytes.
        let mut text = Zeroizing::new([0u8; 64]);
        let qr = payload
            .as_str(text.as_mut_slice())
            .ok()
            .map(|(text, _)| Zeroizing::new(text.to_string()))?;
        let (typed, read) = (setup_code::parse(&manual)?, setup_code::parse(&qr)?);
        let long = self.comm.discriminator;
        let right = |code: &setup_code::SetupCodeParts| {
            code.passcode.to_le_bytes() == *self.comm.password.access()
                && code.discriminator.matches(long)
        };
        (right(&typed) && right(&read)).then_some(SharingCode {
            manual,
            qr,
            replaced: false,
        })
    }

    fn payload(&self, vendor_id: u16, product_id: u16) -> QrPayload<'static, NoOptionalData> {
        QrPayload::new(
            DiscoveryCapabilities::IP,
            CommFlowType::Standard,
            self.comm.clone(),
            vendor_id,
            product_id,
            "",
            no_optional_data,
        )
    }
}

/// A passcode at random, each Matter allows as likely as another.
fn passcode() -> Option<Spake2pVerifierPassword> {
    // One in four is past the largest, so a run this long never happens.
    for _ in 0..256 {
        let mut bytes = Zeroizing::new([0u8; 4]);
        getrandom::fill(bytes.as_mut_slice()).ok()?;
        if let Some(allowed) = allowed(u32::from_le_bytes(*bytes)) {
            let allowed = Zeroizing::new(allowed.to_le_bytes());
            return Some(Spake2pVerifierPassword::new_from_ref(
                Spake2pVerifierPasswordRef::new(&allowed),
            ));
        }
    }
    None
}

/// The passcode the lower 27 bits of `random` are, the fewest that hold
/// every passcode; `None` for one Matter forbids.
fn allowed(random: u32) -> Option<u32> {
    let passcode = random & 0x07FF_FFFF;
    setup_code::passcode_ok(passcode).then_some(passcode)
}

#[cfg(test)]
mod tests {
    use rs_matter::crypto::{CanonPkcSecretKeyRef, default_crypto};

    use super::*;

    #[test]
    fn a_passcode_matter_forbids_is_never_drawn() {
        for repeated in 0..=9 {
            assert_eq!(allowed(repeated * 11_111_111), None, "{repeated} repeated");
        }
        let run = (1..=8).fold(0, |run, digit| run * 10 + digit);
        let back = (1..=8).rev().fold(0, |run, digit| run * 10 + digit);
        assert_eq!((allowed(run), allowed(back)), (None, None));
        assert_eq!(allowed(100_000_000), None, "nine digits");
        assert_eq!(allowed(run + 1), Some(run + 1));
        for _ in 0..1_000 {
            let drawn = passcode().expect("randomness");
            assert!(setup_code::passcode_ok(u32::from_le_bytes(*drawn.access())));
        }
    }

    #[test]
    fn each_window_has_its_own_code_which_reads_as_it_was_drawn() {
        let crypto = default_crypto(
            rand_core::UnwrapErr(getrandom::SysRng),
            CanonPkcSecretKeyRef::new(&super::super::NO_KEY),
        );
        let one = Drawn::new(&crypto).expect("drawn");
        let other = Drawn::new(&crypto).expect("drawn");
        assert!(one.comm.password.access() != other.comm.password.access());
        assert!(one.salt != other.salt);
        assert!(one.verifier.access() != other.verifier.access());
        // A device's own ids, and those Matter has no such vendor or
        // product of, which the code leaves out.
        for (ids, kept) in [
            ((0xFFF1, 0x8001), Some((0xFFF1, 0x8001))),
            ((0x1234, 0), None),
            ((0xFFFF, 7), None),
            ((0, 0), None),
        ] {
            let code = one.code(ids.0, ids.1).expect("a code");
            assert_eq!(code.manual.len(), 11);
            assert!(code.qr.starts_with("MT:"));
            let read = setup_code::parse(&code.qr).expect("it reads");
            assert_eq!(read.vendor_product, kept, "{ids:?}");
        }
    }
}
