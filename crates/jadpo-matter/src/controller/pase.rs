//! The session a pairing code opens (area 11, "Pairing, step by step"),
//! its key derivation bounded.
//!
//! PASE turns the passcode into keys with PBKDF2, for as many rounds as the
//! device says, before anything the device says is authenticated. The
//! derivation runs whole on the controller's thread, where nothing can stop
//! it part way, so a count Matter doesn't allow is refused before it runs
//! ([`Bounded`]).

use std::sync::atomic::{AtomicBool, Ordering};

use rs_matter::crypto::{
    CanonEcPointRef, CanonEcScalarRef, CanonPkcPublicKeyRef, CanonPkcSecretKeyRef, CanonUint320Ref,
    Crypto, CryptoSensitive, CryptoSensitiveRef, PbKdf,
};
use rs_matter::error::{Error, ErrorCode};

/// How many rounds of PBKDF2 a device may ask for: the Matter Core
/// Specification's `CRYPTO_PBKDF_ITERATIONS_MIN` and `_MAX` (3.9,
/// "Password-Based Key Derivation Function").
pub(super) const ROUNDS: core::ops::RangeInclusive<usize> = 1_000..=100_000;

/// `inner`, refusing to derive a key in a number of rounds outside
/// [`ROUNDS`], which it then says it did.
pub(super) struct Bounded<'c, C> {
    inner: &'c C,
    refused: AtomicBool,
}

impl<'c, C> Bounded<'c, C> {
    pub(super) fn new(inner: &'c C) -> Self {
        Bounded {
            inner,
            refused: AtomicBool::new(false),
        }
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
}

impl<P: PbKdf> PbKdf for Rounds<'_, P> {
    fn derive<const PASS_LEN: usize, const KEY_LEN: usize>(
        self,
        pass: CryptoSensitiveRef<'_, PASS_LEN>,
        iter: usize,
        salt: &[u8],
        key: &mut CryptoSensitive<KEY_LEN>,
    ) -> Result<(), Error> {
        if !ROUNDS.contains(&iter) {
            self.refused.store(true, Ordering::Relaxed);
            return Err(ErrorCode::ConstraintError.into());
        }
        self.inner.derive(pass, iter, salt, key)
    }
}

/// Everything but the derivation is `inner`'s own.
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
        })
    }

    fn hmac<const KEY_LEN: usize>(
        &self,
        key: CryptoSensitiveRef<'_, KEY_LEN>,
    ) -> Result<Self::Hmac<'_>, Error> {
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
}
