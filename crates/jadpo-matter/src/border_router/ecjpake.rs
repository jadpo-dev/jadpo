//! EC-JPAKE over P-256 with SHA-256, as Thread uses it (draft-cragie-tls-
//! ecjpake-01, sections 7.4.2 on; RFC 8236's J-PAKE on a curve): two sides
//! that hold the same one-time code agree on a key, and one that holds
//! another code learns only that it was wrong, one guess for each try.
//!
//! **This is hand-written cryptography**, kept to the arithmetic the
//! protocol adds: the curve, its scalars and the hash are RustCrypto's
//! (`p256`, `sha2`), whose operations on secrets take the same time
//! whatever they are. What it holds to:
//!
//! - every point read is uncompressed, on the curve and not the identity,
//!   and every sum of points used as a generator is not the identity;
//! - every point read comes with a proof that its sender knows its
//!   discrete logarithm (a Schnorr proof, RFC 8235), checked before the
//!   point is used, with the sender's own name in it, and its response is
//!   a scalar below the group's order;
//! - a side that sends back one of ours, or the same point twice, is
//!   refused;
//! - every secret scalar is drawn from the system's generator, never zero,
//!   and wiped when it is dropped.
//!
//! The names follow the draft: the client's keys are x1 and x2, the
//! server's x3 and x4, and `s` is the code as a number.

use p256::elliptic_curve::PrimeField as _;
use p256::elliptic_curve::group::Group as _;
use p256::elliptic_curve::ops::Reduce as _;
use p256::elliptic_curve::point::AffineCoordinates as _;
use p256::elliptic_curve::sec1::{FromSec1Point as _, ToSec1Point as _};
use p256::{AffinePoint, FieldBytes, ProjectivePoint, Scalar, Sec1Point};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use super::Random;
use super::wire::Reader;

/// The longest code: a scalar's 32 bytes, which is also the longest
/// OpenThread takes.
pub const CODE_MAX: usize = 32;

/// An uncompressed point of P-256.
const POINT: usize = 65;

/// `ECParameters` of the draft's `ServerECJPAKEParams`: a named curve,
/// secp256r1.
const CURVE: [u8; 3] = [3, 0, 23];

/// Why an exchange stopped. None says anything of the code or the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The bytes aren't the message they should be.
    Malformed,
    /// A point that isn't on the curve, or is the identity.
    Point,
    /// A proof that doesn't hold.
    Proof,
    /// One of our own points sent back, or a point sent twice.
    Echo,
    /// The system's generator gave nothing.
    Random,
    /// A step taken before the one it needs.
    Order,
}

/// Which side of the exchange this is. `jadpo` is only ever the client;
/// the tests are the server too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Client,
    Server,
}

impl Role {
    /// The name in this side's own proofs, and in the other's.
    fn names(self) -> (&'static [u8], &'static [u8]) {
        match self {
            Role::Client => (b"client", b"server"),
            Role::Server => (b"server", b"client"),
        }
    }
}

/// One side of an exchange.
pub struct Exchange {
    role: Role,
    /// `s`.
    code: Zeroizing<Scalar>,
    /// x1 and x2 for the client, x3 and x4 for the server.
    keys: [Zeroizing<Scalar>; 2],
    points: [ProjectivePoint; 2],
    /// The other side's two points, once their proofs held.
    theirs: Option<[ProjectivePoint; 2]>,
    /// Its point of the second round, once its proof held.
    second: Option<ProjectivePoint>,
}

impl core::fmt::Debug for Exchange {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Exchange({:?}, <redacted>)", self.role)
    }
}

impl Exchange {
    /// An exchange over `code`, with fresh keys.
    pub fn new(role: Role, code: &[u8], random: Random<'_>) -> Result<Exchange, Fault> {
        let keys = [scalar(random)?, scalar(random)?];
        Exchange::with_keys(role, code, keys)
    }

    /// An exchange with these keys, for the published reference handshake.
    pub fn with_keys(
        role: Role,
        code: &[u8],
        keys: [Zeroizing<Scalar>; 2],
    ) -> Result<Exchange, Fault> {
        let mut wide = Zeroizing::new(FieldBytes::default());
        // The code is a big-endian number (the draft's 7.4.2.4), so its
        // bytes go at the end.
        let start = CODE_MAX.checked_sub(code.len()).ok_or(Fault::Malformed)?;
        wide.get_mut(start..)
            .ok_or(Fault::Malformed)?
            .copy_from_slice(code);
        let code = Zeroizing::new(Scalar::reduce(&*wide));
        if bool::from(p256::elliptic_curve::Field::is_zero(&*code)) {
            return Err(Fault::Malformed);
        }
        let points = [
            ProjectivePoint::mul_by_generator(&*keys[0]),
            ProjectivePoint::mul_by_generator(&*keys[1]),
        ];
        Ok(Exchange {
            role,
            code,
            keys,
            points,
            theirs: None,
            second: None,
        })
    }

    /// This side's first round, `ECJPAKEKeyKPPairList`: two points and
    /// their proofs.
    pub fn round_one(&self, random: Random<'_>) -> Result<Vec<u8>, Fault> {
        let (own, _) = self.role.names();
        let mut out = Vec::with_capacity(2 * (2 * (POINT + 1) + 33));
        for (key, point) in self.keys.iter().zip(&self.points) {
            write_proved(
                &mut out,
                &ProjectivePoint::GENERATOR,
                key,
                point,
                own,
                random,
            )?;
        }
        Ok(out)
    }

    /// Reads the other side's first round.
    pub fn read_round_one(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        self.read_round_one_echoed(bytes)?;
        let ours = &self.points;
        match &self.theirs {
            Some([first, second])
                if first != second && !ours.contains(first) && !ours.contains(second) =>
            {
                Ok(())
            }
            _ => {
                self.theirs = None;
                Err(Fault::Echo)
            }
        }
    }

    /// [`Exchange::read_round_one`] without its refusal of a point sent
    /// back, for one caller: the test of the published reference handshake,
    /// which gives the client's second key and the server's first the same
    /// value.
    pub fn read_round_one_echoed(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        let (_, theirs) = self.role.names();
        let mut reader = Reader::new(bytes);
        let first = read_proved(&mut reader, &ProjectivePoint::GENERATOR, theirs)?;
        let second = read_proved(&mut reader, &ProjectivePoint::GENERATOR, theirs)?;
        if !reader.is_empty() {
            return Err(Fault::Malformed);
        }
        self.theirs = Some([first, second]);
        Ok(())
    }

    /// This side's second round: `ClientECJPAKEParams`, or the server's,
    /// which names the curve first.
    pub fn round_two(&self, random: Random<'_>) -> Result<Vec<u8>, Fault> {
        let (own, _) = self.role.names();
        let [first, second] = self.theirs.as_ref().ok_or(Fault::Order)?;
        // The client's generator is X1 + X3 + X4, the server's
        // X3 + X1 + X2, and its key x2·s or x4·s.
        let generator = generator(&self.points[0], first, second)?;
        let key = Zeroizing::new(*self.keys[1] * *self.code);
        let point = generator * *key;
        let mut out = Vec::with_capacity(CURVE.len() + 2 * (POINT + 1) + 33);
        if self.role == Role::Server {
            out.extend_from_slice(&CURVE);
        }
        write_proved(&mut out, &generator, &key, &point, own, random)?;
        Ok(out)
    }

    /// Reads the other side's second round.
    pub fn read_round_two(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        let (_, theirs) = self.role.names();
        let [first, _] = self.theirs.as_ref().ok_or(Fault::Order)?;
        // Its generator is ours of the other side: X1 + X2 + X3 for the
        // server's, X3 + X4 + X1 for the client's.
        let generator = generator(&self.points[0], &self.points[1], first)?;
        let mut reader = Reader::new(bytes);
        if self.role == Role::Client && reader.array() != Some(CURVE) {
            return Err(Fault::Malformed);
        }
        let point = read_proved(&mut reader, &generator, theirs)?;
        if !reader.is_empty() {
            return Err(Fault::Malformed);
        }
        self.second = Some(point);
        Ok(())
    }

    /// The premaster secret, SHA-256 of the shared point's x: the client's
    /// K is (Xs − X4·x2·s)·x2, the server's (Xc − X2·x4·s)·x4.
    pub fn premaster(&self) -> Result<Zeroizing<[u8; 32]>, Fault> {
        let [_, theirs] = self.theirs.as_ref().ok_or(Fault::Order)?;
        let second = self.second.as_ref().ok_or(Fault::Order)?;
        let key = Zeroizing::new(*self.keys[1] * *self.code);
        let masked = Zeroizing::new(*theirs * *key);
        let shared = Zeroizing::new((*second - *masked) * *self.keys[1]);
        if bool::from(shared.is_identity()) {
            return Err(Fault::Point);
        }
        let x = Zeroizing::new(shared.to_affine().x());
        Ok(Zeroizing::new(Sha256::digest(x.as_slice()).into()))
    }
}

/// A scalar from the system's generator, below the group's order and not
/// zero. One draw in 2^32 is out of range, so eight always do.
fn scalar(random: Random<'_>) -> Result<Zeroizing<Scalar>, Fault> {
    for _ in 0..8 {
        let mut bytes = Zeroizing::new(FieldBytes::default());
        if !random(&mut bytes) {
            return Err(Fault::Random);
        }
        if let Some(key) = known(&bytes) {
            return Ok(key);
        }
    }
    Err(Fault::Random)
}

/// The scalar `bytes` write, when it is below the group's order and not
/// zero.
pub fn known(bytes: &FieldBytes) -> Option<Zeroizing<Scalar>> {
    let key = Zeroizing::new(Option::<Scalar>::from(Scalar::from_repr(*bytes))?);
    (!bool::from(p256::elliptic_curve::Field::is_zero(&*key))).then_some(key)
}

/// The sum of three points, which a proof then takes for its generator.
fn generator(
    one: &ProjectivePoint,
    two: &ProjectivePoint,
    three: &ProjectivePoint,
) -> Result<ProjectivePoint, Fault> {
    let sum = *one + *two + *three;
    if bool::from(sum.is_identity()) {
        return Err(Fault::Point);
    }
    Ok(sum)
}

fn uncompressed(point: &ProjectivePoint) -> Sec1Point {
    point.to_affine().to_sec1_point(false)
}

/// What a proof hashes (the draft's 7.4.2.2.2.1): the generator, the
/// commitment, the point and its owner's name, each after its length in
/// four bytes.
fn challenge(
    generator: &ProjectivePoint,
    commitment: &ProjectivePoint,
    point: &ProjectivePoint,
    name: &[u8],
) -> Scalar {
    let mut hash = Sha256::new();
    for point in [generator, commitment, point] {
        hash.update([0, 0, 0, 65]);
        hash.update(uncompressed(point).as_bytes());
    }
    // "client" and "server" are both six letters.
    hash.update([0, 0, 0, 6]);
    hash.update(name);
    Scalar::reduce(&hash.finalize())
}

/// Writes `ECJPAKEKeyKP`: `point`, which is `key` times `generator`, and
/// the proof that whoever writes it knows `key`.
fn write_proved(
    out: &mut Vec<u8>,
    generator: &ProjectivePoint,
    key: &Scalar,
    point: &ProjectivePoint,
    name: &[u8],
    random: Random<'_>,
) -> Result<(), Fault> {
    let nonce = scalar(random)?;
    let commitment = *generator * *nonce;
    let response = *nonce - *key * challenge(generator, &commitment, point, name);
    for point in [point, &commitment] {
        out.push(65);
        out.extend_from_slice(uncompressed(point).as_bytes());
    }
    out.push(32);
    out.extend_from_slice(&response.to_repr());
    Ok(())
}

/// Reads `ECJPAKEKeyKP`: a point `name` sent, once its proof over
/// `generator` holds.
fn read_proved(
    reader: &mut Reader<'_>,
    generator: &ProjectivePoint,
    name: &[u8],
) -> Result<ProjectivePoint, Fault> {
    let point = read_point(reader)?;
    let commitment = read_point(reader)?;
    let written = reader.short().ok_or(Fault::Malformed)?;
    // MbedTLS leaves a response's leading zeros out.
    let start = 32usize
        .checked_sub(written.len())
        .filter(|start| *start < 32)
        .ok_or(Fault::Malformed)?;
    let mut bytes = FieldBytes::default();
    bytes
        .get_mut(start..)
        .ok_or(Fault::Malformed)?
        .copy_from_slice(written);
    let response = Option::<Scalar>::from(Scalar::from_repr(bytes)).ok_or(Fault::Proof)?;
    let expected = *generator * response + point * challenge(generator, &commitment, &point, name);
    if expected != commitment {
        return Err(Fault::Proof);
    }
    Ok(point)
}

/// Reads `ECPoint`: uncompressed, on the curve and not the identity.
/// P-256's cofactor is one, so it is then in the group.
fn read_point(reader: &mut Reader<'_>) -> Result<ProjectivePoint, Fault> {
    let bytes = reader.short().ok_or(Fault::Malformed)?;
    if bytes.len() != POINT || bytes.first() != Some(&4) {
        return Err(Fault::Point);
    }
    let written = Sec1Point::from_bytes(bytes).map_err(|_| Fault::Point)?;
    let point = Option::<AffinePoint>::from(AffinePoint::from_sec1_point(&written))
        .map(ProjectivePoint::from)
        .ok_or(Fault::Point)?;
    if bool::from(point.is_identity()) {
        return Err(Fault::Point);
    }
    Ok(point)
}
