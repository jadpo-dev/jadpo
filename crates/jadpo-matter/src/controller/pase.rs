//! The session a pairing code opens (area 11, "Pairing, step by step"),
//! its key derivation bounded.
//!
//! PASE turns the passcode into keys with PBKDF2, for as many rounds as the
//! device says, before anything the device says is authenticated. The
//! derivation runs whole on the controller's thread, where nothing can stop
//! it part way, so a count Matter doesn't allow is refused before it runs
//! ([`Bounded`]).
//!
//! rs-matter says the same of a device that is busy and of a passcode that
//! isn't the device's, so [`Bounded`] tells them apart by how far the
//! opening came, and [`Held`] keeps the busy ones to be asked again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rs_matter::crypto::{
    CanonEcPointRef, CanonEcScalarRef, CanonPkcPublicKeyRef, CanonPkcSecretKeyRef, CanonUint320Ref,
    Crypto, CryptoSensitive, CryptoSensitiveRef, PbKdf,
};
use rs_matter::error::{Error, ErrorCode};

/// How many rounds of PBKDF2 a device may ask for: the Matter Core
/// Specification's `CRYPTO_PBKDF_ITERATIONS_MIN` and `_MAX` (3.9,
/// "Password-Based Key Derivation Function").
pub(super) const ROUNDS: core::ops::RangeInclusive<usize> = 1_000..=100_000;

/// How long a device that is busy is left before each time it is asked
/// again. A device lets go of a pairing that went quiet after 60 seconds,
/// which these outlast; and it closes its window after 20 failed tries,
/// which these stay well under, whatever it counts as one.
pub(super) const PAUSES: [Duration; 7] = [
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
    Duration::from_secs(15),
    Duration::from_secs(15),
    Duration::from_secs(15),
];

/// How many of [`PAUSES`] a device gets whose session didn't open for
/// something else that isn't the passcode, which may pass sooner or not at
/// all, and which it may count as a failed try.
pub(super) const CUT_SHORT: usize = 2;

/// The devices of one pairing that are asked again, by `D`: each after every
/// one of [`PAUSES`], or fewer, and no more.
pub(super) struct Held<D>(Vec<Busy<D>>);

struct Busy<D> {
    device: D,
    /// How many of [`PAUSES`] it has had.
    paused: usize,
    /// When to ask it again, unless it has been.
    due: Option<Instant>,
}

impl<D: PartialEq + Clone> Held<D> {
    pub(super) fn new() -> Self {
        Held(Vec::new())
    }

    /// `device` didn't open at `now`: whether it is asked again, which it is
    /// after the first `most` of [`PAUSES`].
    pub(super) fn again(&mut self, device: &D, now: Instant, most: usize) -> bool {
        let paused = match self.0.iter().find(|held| held.device == *device) {
            Some(held) => held.paused,
            None => 0,
        };
        let due = PAUSES.iter().take(most).nth(paused).map(|at| now + *at);
        self.0.retain(|held| held.device != *device);
        self.0.push(Busy {
            device: device.clone(),
            paused: paused + 1,
            due,
        });
        due.is_some()
    }

    /// When the next one is to be asked again.
    pub(super) fn due(&self) -> Option<Instant> {
        self.0.iter().filter_map(|held| held.due).min()
    }

    /// The one to ask again now, if its pause is over.
    pub(super) fn take(&mut self, now: Instant) -> Option<D> {
        let held = self
            .0
            .iter_mut()
            .filter(|held| held.due.is_some_and(|due| due <= now))
            .min_by_key(|held| held.due)?;
        held.due = None;
        Some(held.device.clone())
    }
}

/// `inner`, refusing to derive a key in a number of rounds outside
/// [`ROUNDS`], which it then says it did.
pub(super) struct Bounded<'c, C> {
    inner: &'c C,
    refused: AtomicBool,
    derived: AtomicBool,
    compared: AtomicBool,
}

impl<'c, C> Bounded<'c, C> {
    pub(super) fn new(inner: &'c C) -> Self {
        Bounded {
            inner,
            refused: AtomicBool::new(false),
            derived: AtomicBool::new(false),
            compared: AtomicBool::new(false),
        }
    }

    /// Whether the device gave what a key is derived from, so that it had
    /// taken the pairing up.
    pub(super) fn derived(&self) -> bool {
        self.derived.load(Ordering::Relaxed)
    }

    /// Whether the device answered with what its own passcode makes, which
    /// is compared with what the code's does: only then was the passcode
    /// tried. The two confirmations are the only MACs of an opening.
    pub(super) fn compared(&self) -> bool {
        self.compared.load(Ordering::Relaxed)
    }

    /// Whether the device asked for a number of rounds it was refused.
    pub(super) fn refused(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }
}

/// One derivation, of as many rounds as Matter allows.
pub(super) struct Rounds<'a, P> {
    inner: P,
    refused: &'a AtomicBool,
    derived: &'a AtomicBool,
}

impl<P: PbKdf> PbKdf for Rounds<'_, P> {
    fn derive<const PASS_LEN: usize, const KEY_LEN: usize>(
        self,
        pass: CryptoSensitiveRef<'_, PASS_LEN>,
        iter: usize,
        salt: &[u8],
        key: &mut CryptoSensitive<KEY_LEN>,
    ) -> Result<(), Error> {
        self.derived.store(true, Ordering::Relaxed);
        if !ROUNDS.contains(&iter) {
            self.refused.store(true, Ordering::Relaxed);
            return Err(ErrorCode::ConstraintError.into());
        }
        self.inner.derive(pass, iter, salt, key)
    }
}

/// Everything but the derivation is `inner`'s own, a MAC noted.
impl<C: Crypto> Crypto for Bounded<'_, C> {
    type Rand<'a>
        = C::Rand<'a>
    where
        Self: 'a;
    type WeakRand<'a>
        = C::WeakRand<'a>
    where
        Self: 'a;
    type Hash<'a>
        = C::Hash<'a>
    where
        Self: 'a;
    type Hash1<'a>
        = C::Hash1<'a>
    where
        Self: 'a;
    type Hmac<'a>
        = C::Hmac<'a>
    where
        Self: 'a;
    type Kdf<'a>
        = C::Kdf<'a>
    where
        Self: 'a;
    type Aead<'a>
        = C::Aead<'a>
    where
        Self: 'a;
    type PublicKey<'a>
        = C::PublicKey<'a>
    where
        Self: 'a;
    type SecretKey<'a>
        = C::SecretKey<'a>
    where
        Self: 'a;
    type SigningSecretKey<'a>
        = C::SigningSecretKey<'a>
    where
        Self: 'a;
    type EcScalar<'a>
        = C::EcScalar<'a>
    where
        Self: 'a;
    type EcPoint<'a>
        = C::EcPoint<'a>
    where
        Self: 'a;
    type PbKdf<'a>
        = Rounds<'a, C::PbKdf<'a>>
    where
        Self: 'a;

    fn pbkdf(&self) -> Result<Self::PbKdf<'_>, Error> {
        Ok(Rounds {
            inner: self.inner.pbkdf()?,
            refused: &self.refused,
            derived: &self.derived,
        })
    }

    fn hmac<const KEY_LEN: usize>(
        &self,
        key: CryptoSensitiveRef<'_, KEY_LEN>,
    ) -> Result<Self::Hmac<'_>, Error> {
        self.compared.store(true, Ordering::Relaxed);
        self.inner.hmac(key)
    }

    fn rand(&self) -> Result<Self::Rand<'_>, Error> {
        self.inner.rand()
    }

    fn weak_rand(&self) -> Result<Self::WeakRand<'_>, Error> {
        self.inner.weak_rand()
    }

    fn hash(&self) -> Result<Self::Hash<'_>, Error> {
        self.inner.hash()
    }

    fn hash1(&self) -> Result<Self::Hash1<'_>, Error> {
        self.inner.hash1()
    }

    fn kdf(&self) -> Result<Self::Kdf<'_>, Error> {
        self.inner.kdf()
    }

    fn aead(&self) -> Result<Self::Aead<'_>, Error> {
        self.inner.aead()
    }

    fn pub_key(&self, key: CanonPkcPublicKeyRef<'_>) -> Result<Self::PublicKey<'_>, Error> {
        self.inner.pub_key(key)
    }

    fn secret_key(&self, key: CanonPkcSecretKeyRef<'_>) -> Result<Self::SecretKey<'_>, Error> {
        self.inner.secret_key(key)
    }

    fn generate_secret_key(&self) -> Result<Self::SecretKey<'_>, Error> {
        self.inner.generate_secret_key()
    }

    fn singleton_singing_secret_key(&self) -> Result<Self::SigningSecretKey<'_>, Error> {
        self.inner.singleton_singing_secret_key()
    }

    fn ec_scalar(&self, scalar: CanonEcScalarRef<'_>) -> Result<Self::EcScalar<'_>, Error> {
        self.inner.ec_scalar(scalar)
    }

    fn ec_scalar_mod_p(&self, uint: CanonUint320Ref<'_>) -> Result<Self::EcScalar<'_>, Error> {
        self.inner.ec_scalar_mod_p(uint)
    }

    fn generate_ec_scalar(&self) -> Result<Self::EcScalar<'_>, Error> {
        self.inner.generate_ec_scalar()
    }

    fn ec_point(&self, point: CanonEcPointRef<'_>) -> Result<Self::EcPoint<'_>, Error> {
        self.inner.ec_point(point)
    }

    fn ec_generator_point(&self) -> Result<Self::EcPoint<'_>, Error> {
        self.inner.ec_generator_point()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Unopened, unopened};
    use super::*;
    use rs_matter::crypto::test_only_crypto;

    #[test]
    fn a_key_is_derived_only_in_as_many_rounds_as_matter_allows() {
        let crypto = test_only_crypto();
        let mut passcode = [0u8; 4];
        let mut salt = [0u8; 16];
        getrandom::fill(&mut passcode).expect("randomness");
        getrandom::fill(&mut salt).expect("randomness");
        let derive = |rounds: usize| {
            let bounded = Bounded::new(&crypto);
            let mut key = CryptoSensitive::<32>::new();
            let derived = bounded.pbkdf().and_then(|derivation| {
                derivation.derive(CryptoSensitiveRef::new(&passcode), rounds, &salt, &mut key)
            });
            (derived.is_ok(), bounded.refused())
        };
        for allowed in [1_000, 2_000, 100_000] {
            assert_eq!(derive(allowed), (true, false), "{allowed}");
        }
        for refused in [0, 999, 100_001, 0xFFFF_FFFF] {
            assert_eq!(derive(refused), (false, true), "{refused}");
        }
    }

    #[test]
    fn a_code_is_wrong_only_once_the_device_has_answered_with_its_own() {
        let crypto = test_only_crypto();
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("randomness");
        let why = |code: ErrorCode, rounds: Option<usize>, compared: bool| {
            let bounded = Bounded::new(&crypto);
            if let Some(rounds) = rounds {
                let mut key = CryptoSensitive::<32>::new();
                let derivation = bounded.pbkdf().expect("a derivation");
                let _ =
                    derivation.derive(CryptoSensitiveRef::new(&secret), rounds, &secret, &mut key);
            }
            if compared {
                assert!(bounded.hmac(CryptoSensitiveRef::new(&secret)).is_ok());
            }
            unopened(&code.into(), &bounded)
        };
        let refusal = ErrorCode::Invalid;
        assert_eq!(why(refusal, None, false), Unopened::Busy);
        assert_eq!(why(refusal, Some(1), false), Unopened::Derivation);
        assert_eq!(why(refusal, Some(1_000), false), Unopened::Refused);
        assert_eq!(why(refusal, Some(1_000), true), Unopened::WrongCode);
        for (rounds, compared) in [(None, false), (Some(1_000), true)] {
            let unread = why(ErrorCode::InvalidOpcode, rounds, compared);
            assert_eq!(unread, Unopened::Refused);
            let late = why(ErrorCode::TxTimeout, rounds, compared);
            assert_eq!(late, Unopened::Unanswered);
        }
    }

    #[test]
    fn a_busy_device_is_asked_again_until_it_has_let_go_of_another_and_no_more() {
        let start = Instant::now();
        let mut held = Held::new();
        let mut now = start;
        let mut again = 0;
        while held.again(&1, now, PAUSES.len()) {
            assert_eq!(held.take(now), None, "not before its pause is over");
            now = held.due().expect("it is due");
            assert_eq!(held.take(now), Some(1));
            assert_eq!((held.due(), held.take(now)), (None, None), "once a pause");
            again += 1;
        }
        assert_eq!((again, held.due()), (PAUSES.len(), None));
        assert!(now - start > Duration::from_secs(60));
        assert!(1 + again < 20);
        // Another's pauses are its own.
        assert!(held.again(&2, now, CUT_SHORT));
        assert_eq!(held.due(), Some(now + PAUSES[0]));
        assert!(held.again(&2, now, CUT_SHORT));
        assert!(!held.again(&2, now, CUT_SHORT));
    }
}
