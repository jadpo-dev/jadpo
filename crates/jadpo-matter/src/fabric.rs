//! A fabric's keys and certificates (area 11, "Making a fabric" and "Keys
//! and secrets"; chunk MT1).
//!
//! A fabric is the set of keys that sign each device in. [`new_fabric`]
//! makes one on this machine with no network:
//!
//! - **the root**: a P-256 key and a self-signed root certificate (RCAC)
//!   naming the fabric's id. The key is a [`RootKey`], kept apart: it
//!   signs the intermediate certificate and nothing else, and never
//!   enters the setting or the running app.
//! - **the intermediate**: a key and a certificate (ICAC) the root signs,
//!   which signs each device's certificate as it is paired.
//! - **Jadpo's own**: a key and an operational certificate (NOC) the
//!   intermediate signs, for node [`JADPO_NODE_ID`], with which Jadpo
//!   opens a session with each device.
//! - **the group key**: the fabric's identity protection key (IPK), 16
//!   random bytes every device is given.
//!
//! Every certificate is in Matter's own TLV encoding (Matter Core 6.5),
//! signed over its X.509 form, with no end date, since many devices have
//! no clock, and valid from a day before it was made, for a device whose
//! clock is behind.
//!
//! [`Fabric`] is what a `Matter.Fabric` setting holds: everything above
//! but the root key, as one line of text ([`Fabric::to_setting`]).
//! [`Fabric::from_setting`] reads it back and checks it whole before the
//! app holds it: the chain's signatures from Jadpo's certificate through
//! the intermediate to the root, each certificate's role and fabric, and
//! that each private key is the one its certificate names. Nothing
//! secret is shown by `Debug` or written into a [`FabricError`].
//!
//! [`Fabric::rotated`] gives a fabric a new intermediate and Jadpo a new
//! key and certificate, signed by the root key (area 11, "Sharing a
//! device, and its access"; chunk MT11). A device keeps the root it was
//! given and checks the certificates each session shows against that, so
//! every device paired before answers the new ones, the old ones and
//! both at once, and nothing is sent to any of them.

use std::fmt;
use std::io::{Read as _, Write as _};
use std::path::Path;

use base64ct::{Base64UrlUnpadded, Encoding as _};
use p256::pkcs8::{DecodePrivateKey as _, EncodePrivateKey as _, LineEnding};
use rs_matter_cert::r#gen::{
    CertGenerator, CertType, IssuerDN, SubjectDN, Validity, encode_serial_asn1,
};
use rs_matter_cert::{CertRef, MAX_CERT_TLV_AND_ASN1_LEN, MAX_CERT_TLV_LEN};
use rs_matter_crypto::backend::rustcrypto::RustCrypto;
use rs_matter_crypto::{
    CanonPkcPublicKey, CanonPkcPublicKeyRef, CanonPkcSecretKey, CanonPkcSecretKeyRef, Crypto,
    PublicKey as _, SecretKey as _, SigningSecretKey as _,
};
use rs_matter_tlv::TLVElement;
use rs_matter_utils::epoch::UtcTime;
use sha2::Digest as _;
use zeroize::Zeroizing;

/// The vendor ID the CSA keeps for testing, which a fabric names unless
/// `--vendor-id` gives a company's own (area 11, "Making a fabric").
pub const TEST_VENDOR_ID: u16 = 0xFFF1;

/// Jadpo's own node id on every fabric it makes: the first operational
/// node id. Devices are given the ids after it, which only grow.
pub const JADPO_NODE_ID: u64 = 1;

/// The node id the first device paired on a fabric is given.
pub const FIRST_DEVICE_NODE_ID: u64 = JADPO_NODE_ID + 1;

/// The largest operational node id (Matter Core 2.5.5.1); the ids above it
/// are reserved.
pub const LAST_OPERATIONAL_NODE_ID: u64 = 0xFFFF_FFEF_FFFF_FFFF;

/// What every `Matter.Fabric` setting's text starts with, and the version
/// of what follows.
pub const SETTING_PREFIX: &str = "jadpo-matter-fabric:1:";

/// The seconds from the Unix epoch to Matter's, 2000-01-01T00:00:00Z.
pub const MATTER_EPOCH_UNIX: u64 = 946_684_800;

/// How long before it is made a certificate is valid from: a day, for a
/// device whose clock is behind.
const BACKDATED_BY: u64 = 24 * 60 * 60;

/// The field of a certificate that says when it is valid from (Matter
/// Core 6.5.2).
const NOT_BEFORE: u8 = 4;

const KEY_LEN: usize = 32;
const IPK_LEN: usize = 16;
const PUBLIC_KEY_LEN: usize = 65;
const SETTING_VERSION: u8 = 1;

/// The longest root key file read: a P-256 key in PKCS #8 PEM is about 240
/// bytes, and a tool may write a few lines of text before it.
const ROOT_KEY_FILE_MAX: usize = 8 * 1024;

/// The fabric's keys and certificates as the running app holds them: what
/// a `Matter.Fabric` setting carries. It holds no root key.
#[derive(Clone)]
pub struct Fabric {
    fabric_id: u64,
    vendor_id: u16,
    node_id: u64,
    root_cert: Vec<u8>,
    icac_cert: Vec<u8>,
    icac_key: Zeroizing<[u8; KEY_LEN]>,
    noc_cert: Vec<u8>,
    noc_key: Zeroizing<[u8; KEY_LEN]>,
    ipk: Zeroizing<[u8; IPK_LEN]>,
}

/// The fabric's root key: the one key that can give the fabric a new
/// intermediate. Kept in a file of its own, never in the setting.
pub struct RootKey(Zeroizing<[u8; KEY_LEN]>);

/// What `jadpo matter fabric show` says of a fabric: nothing secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabricSummary {
    /// The fabric's id, as 16 hexadecimal digits in capitals.
    pub fabric_id: String,
    pub vendor_id: u16,
    /// The SHA-256 of the root certificate's X.509 form, in 64 lower-case
    /// hexadecimal digits, so it fits a line of 80 columns whole.
    pub root_fingerprint: String,
    /// Jadpo's own node id, as 16 hexadecimal digits in capitals.
    pub node_id: String,
}

/// Why a fabric couldn't be made or read. It names what was wrong, never
/// a key or a certificate's bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FabricError {
    /// The text isn't a fabric's setting at all.
    NotAFabric,
    /// A setting of a later version than this Jadpo reads.
    Version(u8),
    /// The setting's text was cut short, padded or isn't Base64url.
    Malformed(&'static str),
    /// A certificate doesn't read, or isn't the one its place needs.
    Certificate(&'static str),
    /// A signature in the chain didn't verify.
    Chain(&'static str),
    /// A private key isn't the one its certificate names.
    KeyMismatch(&'static str),
    /// The operating system gave no random bytes.
    Randomness,
}

impl fmt::Display for FabricError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FabricError::NotAFabric => write!(
                f,
                "it isn't a fabric's setting, which starts `{SETTING_PREFIX}` and is made by `jadpo matter fabric new`"
            ),
            FabricError::Version(version) => write!(
                f,
                "it is a fabric's setting of version {version}, which this Jadpo doesn't read"
            ),
            FabricError::Malformed(what) => write!(f, "its {what} doesn't read"),
            FabricError::Certificate(what) => {
                write!(f, "its {what} isn't a valid certificate for its place")
            }
            FabricError::Chain(what) => write!(f, "{what}"),
            FabricError::KeyMismatch(what) => write!(f, "{what}"),
            FabricError::Randomness => {
                write!(
                    f,
                    "the operating system gave no random bytes to make keys from"
                )
            }
        }
    }
}

impl std::error::Error for FabricError {}

impl fmt::Debug for Fabric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fabric")
            .field("fabric_id", &format_args!("{:016X}", self.fabric_id))
            .field("vendor_id", &format_args!("0x{:04X}", self.vendor_id))
            .field("node_id", &format_args!("{:016X}", self.node_id))
            .field("keys", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for RootKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RootKey(<redacted>)")
    }
}

/// The generator every key and id is drawn from: the operating system's.
type Rng = rand_core::UnwrapErr<getrandom::SysRng>;

/// A key no operation here signs with, given to rs-matter's back end as
/// the device-attestation key it asks for: zero is no P-256 key, so a
/// call that reached for it would fail rather than sign.
static NO_ATTESTATION_KEY: [u8; KEY_LEN] = [0; KEY_LEN];

fn crypto() -> Result<RustCrypto<'static, Rng>, FabricError> {
    // `UnwrapErr` panics on a generator that fails: ask it once first, so
    // a machine with none is refused instead.
    let mut probe = [0u8; 8];
    getrandom::fill(&mut probe).map_err(|_| FabricError::Randomness)?;
    Ok(RustCrypto::new(
        rand_core::UnwrapErr(getrandom::SysRng),
        CanonPkcSecretKeyRef::new(&NO_ATTESTATION_KEY),
    ))
}

fn random_u64() -> Result<u64, FabricError> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| FabricError::Randomness)?;
    Ok(u64::from_be_bytes(bytes))
}

/// A random id that isn't zero, which Matter never uses as an id.
fn random_id() -> Result<u64, FabricError> {
    loop {
        let id = random_u64()?;
        if id != 0 {
            return Ok(id);
        }
    }
}

/// A key pair made by `crypto`: its private key and public key.
fn key_pair<C: Crypto>(
    crypto: &C,
) -> Result<(Zeroizing<[u8; KEY_LEN]>, CanonPkcPublicKey), FabricError> {
    let key = crypto
        .generate_secret_key()
        .map_err(|_| FabricError::Randomness)?;
    let mut public = CanonPkcPublicKey::new();
    key.pub_key()
        .and_then(|public_key| public_key.write_canon(&mut public))
        .map_err(|_| FabricError::Randomness)?;
    let mut secret = CanonPkcSecretKey::new();
    key.write_canon(&mut secret)
        .map_err(|_| FabricError::Randomness)?;
    Ok((Zeroizing::new(*secret.access()), public))
}

/// The certificate of `kind` for `subject`, signed by `signer` whose
/// public key is `issuer_public`, or by its own key for the root.
#[allow(clippy::too_many_arguments)]
fn certificate<C: Crypto>(
    crypto: &C,
    kind: CertType,
    validity: Validity,
    subject: SubjectDN<'_>,
    issuer: IssuerDN,
    subject_public: &CanonPkcPublicKey,
    issuer_public: Option<&CanonPkcPublicKey>,
    signer: &[u8; KEY_LEN],
) -> Result<Vec<u8>, FabricError> {
    let serial = encode_serial_asn1(random_id()?);
    let signing = crypto
        .secret_key(CanonPkcSecretKeyRef::new(signer))
        .map_err(|_| FabricError::Certificate("signing key"))?;
    let mut buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
    let length = CertGenerator::new(&mut buf)
        .generate(
            crypto,
            kind,
            &serial,
            validity,
            subject,
            issuer,
            subject_public.reference(),
            issuer_public.map(CanonPkcPublicKey::reference),
            &signing,
        )
        .map_err(|_| FabricError::Certificate(kind_name(kind)))?;
    buf.truncate(length);
    Ok(buf)
}

fn kind_name(kind: CertType) -> &'static str {
    match kind {
        CertType::Rcac => "root certificate",
        CertType::Icac => "intermediate certificate",
        CertType::Noc => "operational certificate",
    }
}

/// What the root key signs, and what that signs: a new intermediate, and
/// Jadpo's own key and certificate.
struct Issued {
    icac_cert: Vec<u8>,
    icac_key: Zeroizing<[u8; KEY_LEN]>,
    noc_cert: Vec<u8>,
    noc_key: Zeroizing<[u8; KEY_LEN]>,
}

/// A new intermediate for fabric `fabric_id`, signed by `root_key`, the
/// key of the root named `root_id`, and a new key and certificate for
/// Jadpo's own node, `node_id`, signed by the intermediate.
fn issue<C: Crypto>(
    crypto: &C,
    validity: Validity,
    fabric_id: u64,
    root_id: u64,
    node_id: u64,
    root_key: &[u8; KEY_LEN],
    root_public: &CanonPkcPublicKey,
) -> Result<Issued, FabricError> {
    let (icac_key, icac_public) = key_pair(crypto)?;
    let icac_id = random_id()?;
    let icac_cert = certificate(
        crypto,
        CertType::Icac,
        validity,
        SubjectDN {
            node_id: None,
            fabric_id: Some(fabric_id),
            cat_ids: &[],
            ca_id: Some(icac_id),
        },
        IssuerDN {
            ca_id: Some(root_id),
            fabric_id: Some(fabric_id),
            is_rcac: true,
        },
        &icac_public,
        Some(root_public),
        root_key,
    )?;
    let (noc_key, noc_public) = key_pair(crypto)?;
    let noc_cert = certificate(
        crypto,
        CertType::Noc,
        validity,
        SubjectDN {
            node_id: Some(node_id),
            fabric_id: Some(fabric_id),
            cat_ids: &[],
            ca_id: None,
        },
        IssuerDN {
            ca_id: Some(icac_id),
            fabric_id: Some(fabric_id),
            is_rcac: false,
        },
        &noc_public,
        Some(&icac_public),
        &icac_key,
    )?;
    Ok(Issued {
        icac_cert,
        icac_key,
        noc_cert,
        noc_key,
    })
}

/// A new fabric for vendor `vendor_id`, made at `now_unix`, seconds since
/// the Unix epoch: the fabric the setting holds, and its root key, kept
/// apart.
pub fn new_fabric(vendor_id: u16, now_unix: u64) -> Result<(Fabric, RootKey), FabricError> {
    let crypto = crypto()?;
    let fabric_id = random_id()?;
    let matter_now = now_unix.saturating_sub(MATTER_EPOCH_UNIX);
    let validity = Validity {
        // Never 0, which Matter's X.509 form reads as no date at all.
        not_before: u32::try_from(matter_now.saturating_sub(BACKDATED_BY))
            .unwrap_or(u32::MAX)
            .max(1),
        not_after: 0,
    };
    let (root_key, root_public) = key_pair(&crypto)?;
    let root_id = random_id()?;
    let root_cert = certificate(
        &crypto,
        CertType::Rcac,
        validity,
        SubjectDN {
            node_id: None,
            fabric_id: Some(fabric_id),
            cat_ids: &[],
            ca_id: Some(root_id),
        },
        IssuerDN {
            ca_id: None,
            fabric_id: None,
            is_rcac: false,
        },
        &root_public,
        None,
        &root_key,
    )?;
    let issued = issue(
        &crypto,
        validity,
        fabric_id,
        root_id,
        JADPO_NODE_ID,
        &root_key,
        &root_public,
    )?;
    let mut ipk = Zeroizing::new([0u8; IPK_LEN]);
    loop {
        getrandom::fill(ipk.as_mut()).map_err(|_| FabricError::Randomness)?;
        if ipk.iter().any(|byte| *byte != 0) {
            break;
        }
    }
    let fabric = Fabric {
        fabric_id,
        vendor_id,
        node_id: JADPO_NODE_ID,
        root_cert,
        icac_cert: issued.icac_cert,
        icac_key: issued.icac_key,
        noc_cert: issued.noc_cert,
        noc_key: issued.noc_key,
        ipk,
    };
    // What was made is held to the same checks as a setting read back.
    fabric.check(matter_now)?;
    Ok((fabric, RootKey(root_key)))
}

impl Fabric {
    /// The fabric's id: random, never 0.
    pub fn fabric_id(&self) -> u64 {
        self.fabric_id
    }

    /// The vendor ID the fabric names Jadpo's admin by.
    pub fn vendor_id(&self) -> u16 {
        self.vendor_id
    }

    /// Jadpo's own node id on the fabric.
    pub fn node_id(&self) -> u64 {
        self.node_id
    }

    /// The name devices on the fabric go by on the network, before the
    /// hyphen and their node id (Matter Core 4.3.2.2): worked out from the
    /// root's public key and the fabric's id.
    pub fn compressed_id(&self) -> Result<u64, FabricError> {
        let root = CertRef::new(TLVElement::new(&self.root_cert));
        let key = root
            .pubkey()
            .ok()
            .and_then(|key| <&[u8; PUBLIC_KEY_LEN]>::try_from(key).ok())
            .ok_or(FabricError::Certificate(
                "the root certificate has no public key",
            ))?;
        Ok(rs_matter::fabric::Fabric::compute_compressed_fabric_id(
            crypto()?,
            CanonPkcPublicKeyRef::new(key),
            self.fabric_id,
        ))
    }

    /// The root certificate, Matter TLV: public, the trust every device
    /// is given.
    pub fn root_certificate(&self) -> &[u8] {
        &self.root_cert
    }

    /// The intermediate certificate, Matter TLV.
    pub fn intermediate_certificate(&self) -> &[u8] {
        &self.icac_cert
    }

    /// Jadpo's own operational certificate, Matter TLV.
    pub fn operational_certificate(&self) -> &[u8] {
        &self.noc_cert
    }

    /// Jadpo's own operational key, for the controller's node alone.
    pub(crate) fn noc_key(&self) -> &[u8; KEY_LEN] {
        &self.noc_key
    }

    /// The intermediate's key, which signs each device's certificate.
    pub(crate) fn icac_key(&self) -> &[u8; KEY_LEN] {
        &self.icac_key
    }

    /// The fabric's group key, as each device is given it.
    pub(crate) fn ipk(&self) -> &[u8; IPK_LEN] {
        &self.ipk
    }

    /// The root certificate's X.509 form, DER: what its fingerprint is
    /// taken over.
    pub fn root_x509(&self) -> Result<Vec<u8>, FabricError> {
        x509_der(&self.root_cert)
    }

    /// What `jadpo matter fabric show` and `/health/ready` may say of it.
    pub fn summary(&self) -> FabricSummary {
        let fingerprint = self
            .root_x509()
            .map(|der| {
                sha2::Sha256::digest(&der)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            })
            .unwrap_or_default();
        FabricSummary {
            fabric_id: format!("{:016X}", self.fabric_id),
            vendor_id: self.vendor_id,
            root_fingerprint: fingerprint,
            node_id: format!("{:016X}", self.node_id),
        }
    }

    /// The setting's text: [`SETTING_PREFIX`] and the fabric as unpadded
    /// Base64url. It is secret: it holds the intermediate key, Jadpo's
    /// own key and the group key.
    pub fn to_setting(&self) -> Zeroizing<String> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(
            1 + 8 + 2 + 8 + IPK_LEN + 2 * KEY_LEN + 6 + 3 * MAX_CERT_TLV_LEN,
        ));
        bytes.push(SETTING_VERSION);
        bytes.extend_from_slice(&self.fabric_id.to_be_bytes());
        bytes.extend_from_slice(&self.vendor_id.to_be_bytes());
        bytes.extend_from_slice(&self.node_id.to_be_bytes());
        bytes.extend_from_slice(self.ipk.as_ref());
        bytes.extend_from_slice(self.icac_key.as_ref());
        bytes.extend_from_slice(self.noc_key.as_ref());
        for cert in [&self.root_cert, &self.icac_cert, &self.noc_cert] {
            let length = u16::try_from(cert.len()).unwrap_or(u16::MAX);
            bytes.extend_from_slice(&length.to_be_bytes());
            bytes.extend_from_slice(cert);
        }
        let mut text = Zeroizing::new(String::from(SETTING_PREFIX));
        text.push_str(&Base64UrlUnpadded::encode_string(&bytes));
        text
    }

    /// The fabric a setting's text holds, checked whole at `now_unix`:
    /// refused unless every certificate reads, the chain's signatures
    /// verify from Jadpo's certificate to the root, each names the
    /// fabric and its role, and each key is its certificate's.
    pub fn from_setting(text: &str, now_unix: u64) -> Result<Fabric, FabricError> {
        let Some(encoded) = text.trim().strip_prefix(SETTING_PREFIX) else {
            return Err(match text.trim().strip_prefix("jadpo-matter-fabric:") {
                Some(rest) => rest
                    .split(':')
                    .next()
                    .and_then(|version| version.parse::<u8>().ok())
                    .map_or(FabricError::NotAFabric, FabricError::Version),
                None => FabricError::NotAFabric,
            });
        };
        let bytes = Zeroizing::new(
            Base64UrlUnpadded::decode_vec(encoded)
                .map_err(|_| FabricError::Malformed("Base64url"))?,
        );
        let mut reader = Reader(&bytes);
        let version = reader.u8()?;
        if version != SETTING_VERSION {
            return Err(FabricError::Version(version));
        }
        let fabric_id = reader.u64()?;
        let vendor_id = reader.u16()?;
        let node_id = reader.u64()?;
        let ipk = Zeroizing::new(reader.array::<IPK_LEN>()?);
        let icac_key = Zeroizing::new(reader.array::<KEY_LEN>()?);
        let noc_key = Zeroizing::new(reader.array::<KEY_LEN>()?);
        let root_cert = reader.certificate()?;
        let icac_cert = reader.certificate()?;
        let noc_cert = reader.certificate()?;
        if !reader.0.is_empty() {
            return Err(FabricError::Malformed("length"));
        }
        let fabric = Fabric {
            fabric_id,
            vendor_id,
            node_id,
            root_cert,
            icac_cert,
            icac_key,
            noc_cert,
            noc_key,
            ipk,
        };
        fabric.check(now_unix.saturating_sub(MATTER_EPOCH_UNIX))?;
        Ok(fabric)
    }

    /// This fabric with a new intermediate key and certificate and a new
    /// key and certificate of Jadpo's own, signed by `root`, its root key,
    /// checked whole at `now_unix`; refused for any other fabric's.
    ///
    /// Everything a device holds or finds Jadpo by stays: the root
    /// certificate, the fabric's id, Jadpo's node id, which its access
    /// list names, the group key and the vendor. The certificates are
    /// valid from when the root is, so a device whose clock took the old
    /// ones takes these.
    pub fn rotated(&self, root: &RootKey, now_unix: u64) -> Result<Fabric, FabricError> {
        if !root.is_root_of(self) {
            return Err(FabricError::KeyMismatch(
                "the root key isn't the one the fabric's root certificate names",
            ));
        }
        let crypto = crypto()?;
        let root_cert = TLVElement::new(&self.root_cert);
        let not_before = root_cert
            .structure()
            .and_then(|fields| fields.find_ctx(NOT_BEFORE))
            .and_then(|field| field.u32())
            .map_err(|_| FabricError::Certificate("root certificate"))?;
        let root_id = CertRef::new(root_cert)
            .get_ca_id()
            .map_err(|_| FabricError::Certificate("root certificate"))?;
        let mut root_public = CanonPkcPublicKey::new();
        crypto
            .secret_key(CanonPkcSecretKeyRef::new(&root.0))
            .and_then(|key| key.pub_key()?.write_canon(&mut root_public))
            .map_err(|_| FabricError::Certificate("signing key"))?;
        let issued = issue(
            &crypto,
            Validity {
                not_before,
                not_after: 0,
            },
            self.fabric_id,
            root_id,
            self.node_id,
            &root.0,
            &root_public,
        )?;
        let fabric = Fabric {
            icac_cert: issued.icac_cert,
            icac_key: issued.icac_key,
            noc_cert: issued.noc_cert,
            noc_key: issued.noc_key,
            ..self.clone()
        };
        fabric.check(now_unix.saturating_sub(MATTER_EPOCH_UNIX))?;
        Ok(fabric)
    }

    /// Every check a fabric is held to, at `matter_now`, seconds since
    /// Matter's epoch.
    fn check(&self, matter_now: u64) -> Result<(), FabricError> {
        if self.fabric_id == 0 {
            return Err(FabricError::Certificate("fabric id"));
        }
        if !(1..=LAST_OPERATIONAL_NODE_ID).contains(&self.node_id) {
            return Err(FabricError::Certificate("node id"));
        }
        if self.ipk.iter().all(|byte| *byte == 0) {
            return Err(FabricError::Malformed("group key"));
        }
        let root = CertRef::new(TLVElement::new(&self.root_cert));
        let icac = CertRef::new(TLVElement::new(&self.icac_cert));
        let noc = CertRef::new(TLVElement::new(&self.noc_cert));
        // Each is the certificate its place needs, of this fabric.
        let root_fabric = root
            .get_fabric_id()
            .map_err(|_| FabricError::Certificate("root certificate"))?;
        let icac_fabric = icac
            .get_fabric_id()
            .map_err(|_| FabricError::Certificate("intermediate certificate"))?;
        let noc_fabric = noc
            .get_fabric_id()
            .map_err(|_| FabricError::Certificate("operational certificate"))?;
        if [root_fabric, icac_fabric, noc_fabric] != [self.fabric_id; 3] {
            return Err(FabricError::Chain(
                "its certificates don't all name the fabric's id",
            ));
        }
        if !root
            .is_self_signed()
            .map_err(|_| FabricError::Certificate("root certificate"))?
            || root.get_ca_id().is_err()
        {
            return Err(FabricError::Certificate("root certificate"));
        }
        if icac.get_ca_id().is_err()
            || icac
                .is_self_signed()
                .map_err(|_| FabricError::Certificate("intermediate certificate"))?
        {
            return Err(FabricError::Certificate("intermediate certificate"));
        }
        if noc.get_node_id().ok() != Some(self.node_id) {
            return Err(FabricError::Certificate("operational certificate"));
        }
        // The signatures, from Jadpo's certificate to the root, with
        // rs-matter's own checks of each one's constraints and usage.
        let crypto = crypto()?;
        let time = UtcTime::LastKnown(matter_now.saturating_mul(1_000_000));
        let mut buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
        noc.verify_chain_start(&crypto, time)
            .add_cert(&icac, &mut buf)
            .map_err(|_| {
                FabricError::Chain("Jadpo's certificate isn't signed by the fabric's intermediate")
            })?
            .add_cert(&root, &mut buf)
            .map_err(|_| FabricError::Chain("the intermediate isn't signed by the fabric's root"))?
            .finalise(&mut buf)
            .map_err(|_| FabricError::Chain("the root certificate isn't signed by its own key"))?;
        // Each private key is the one its certificate names.
        let matches = |key: &[u8; KEY_LEN], cert: &CertRef<'_>| -> bool {
            let Ok(secret) = p256::SecretKey::from_slice(key) else {
                return false;
            };
            let public = secret.public_key();
            let point = p256::Sec1Point::from(public);
            cert.pubkey()
                .is_ok_and(|named| named.len() == PUBLIC_KEY_LEN && named == point.as_bytes())
        };
        if !matches(&self.icac_key, &icac) {
            return Err(FabricError::KeyMismatch(
                "its intermediate key isn't the intermediate certificate's",
            ));
        }
        if !matches(&self.noc_key, &noc) {
            return Err(FabricError::KeyMismatch(
                "Jadpo's own key isn't its operational certificate's",
            ));
        }
        Ok(())
    }
}

impl RootKey {
    /// The key as PKCS #8 in PEM, RFC 5958's `PRIVATE KEY`: secret.
    pub fn to_pem(&self) -> Result<Zeroizing<String>, RootKeyError> {
        let secret =
            p256::SecretKey::from_slice(self.0.as_ref()).map_err(|_| RootKeyError::Encoding)?;
        let pem = secret
            .to_pkcs8_pem(LineEnding::LF)
            .map_err(|_| RootKeyError::Encoding)?;
        Ok(Zeroizing::new(pem.as_str().to_string()))
    }

    /// The root key a PEM file holds, for `fabric rotate`.
    pub fn from_pem(pem: &str) -> Result<RootKey, RootKeyError> {
        let secret = p256::SecretKey::from_pkcs8_pem(pem).map_err(|_| RootKeyError::Encoding)?;
        let mut bytes = Zeroizing::new([0u8; KEY_LEN]);
        bytes.copy_from_slice(&secret.to_bytes());
        Ok(RootKey(bytes))
    }

    /// The root key the file at `path` holds, for `fabric rotate`: a
    /// regular file, read no further than such a file goes on, its text
    /// wiped once read.
    pub fn read(path: &Path) -> Result<RootKey, RootKeyError> {
        let failed = |error: std::io::Error| RootKeyError::Read(error.kind());
        // Asked first: opening a pipe would wait for its writer.
        if !std::fs::metadata(path).map_err(failed)?.is_file() {
            return Err(RootKeyError::Encoding);
        }
        let file = std::fs::File::open(path).map_err(failed)?;
        // Room for the whole of it at once, so no copy is left behind as
        // it grows.
        let mut bytes = Zeroizing::new(Vec::with_capacity(ROOT_KEY_FILE_MAX + 1));
        file.take(ROOT_KEY_FILE_MAX as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(failed)?;
        if bytes.len() > ROOT_KEY_FILE_MAX {
            return Err(RootKeyError::Encoding);
        }
        let pem = std::str::from_utf8(&bytes).map_err(|_| RootKeyError::Encoding)?;
        RootKey::from_pem(pem)
    }

    /// Whether it is the key `fabric`'s root certificate names.
    pub fn is_root_of(&self, fabric: &Fabric) -> bool {
        let Ok(secret) = p256::SecretKey::from_slice(self.0.as_ref()) else {
            return false;
        };
        let point = p256::Sec1Point::from(secret.public_key());
        CertRef::new(TLVElement::new(&fabric.root_cert))
            .pubkey()
            .is_ok_and(|named| named == point.as_bytes())
    }

    /// Writes the key to a new file at `path`, readable and writable by
    /// its owner alone, and never over a file already there.
    pub fn write_new(&self, path: &Path) -> Result<(), RootKeyError> {
        let pem = self.to_pem()?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => RootKeyError::Exists,
            _ => RootKeyError::Write(error.kind()),
        })?;
        let written = file
            .write_all(pem.as_bytes())
            .and_then(|()| file.sync_all());
        if let Err(error) = written {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(RootKeyError::Write(error.kind()));
        }
        Ok(())
    }
}

/// Why the root key's file wasn't written or read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootKeyError {
    /// A file is already there, which is never replaced.
    Exists,
    /// The file couldn't be made or written.
    Write(std::io::ErrorKind),
    /// The file couldn't be read.
    Read(std::io::ErrorKind),
    /// The key doesn't encode as PKCS #8, or the file holds no P-256 key.
    Encoding,
}

impl fmt::Display for RootKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RootKeyError::Exists => {
                f.write_str("a file is already there, and it is never replaced")
            }
            RootKeyError::Write(kind) => write!(f, "it couldn't be written: {kind}"),
            RootKeyError::Read(kind) => write!(f, "it couldn't be read: {kind}"),
            RootKeyError::Encoding => f.write_str("it isn't a P-256 key in PKCS #8 PEM"),
        }
    }
}

impl std::error::Error for RootKeyError {}

/// A certificate's whole X.509 form, DER: its to-be-signed part as
/// rs-matter writes it from the TLV, ECDSA with SHA-256, and its
/// signature as a DER `ECDSA-Sig-Value`.
fn x509_der(tlv: &[u8]) -> Result<Vec<u8>, FabricError> {
    let cert = CertRef::new(TLVElement::new(tlv));
    let mut buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
    let length = cert
        .as_asn1(&mut buf)
        .map_err(|_| FabricError::Certificate("root certificate"))?;
    let tbs = buf
        .get(..length)
        .ok_or(FabricError::Certificate("root certificate"))?;
    let raw = TLVElement::new(tlv)
        .structure()
        .and_then(|fields| fields.find_ctx(11))
        .and_then(|field| field.str())
        .map_err(|_| FabricError::Certificate("root certificate"))?;
    let signature = p256::ecdsa::Signature::from_slice(raw)
        .map_err(|_| FabricError::Certificate("root certificate"))?;
    let signature = signature.to_der();
    // ecdsa-with-SHA256, 1.2.840.10045.4.3.2.
    const ALGORITHM: [u8; 12] = [
        0x30, 0x0A, 0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02,
    ];
    let mut bit_string = vec![0x00];
    bit_string.extend_from_slice(signature.as_bytes());
    let mut body = tbs.to_vec();
    body.extend_from_slice(&ALGORITHM);
    body.extend(der(0x03, &bit_string));
    Ok(der(0x30, &body))
}

/// One DER element: `tag`, its length in the shortest form, `content`.
fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length = content.len();
    if length < 0x80 {
        out.push(u8::try_from(length).unwrap_or(0));
    } else {
        let bytes = length.to_be_bytes();
        let significant: Vec<u8> = bytes
            .iter()
            .copied()
            .skip_while(|byte| *byte == 0)
            .collect();
        out.push(0x80 | u8::try_from(significant.len()).unwrap_or(0));
        out.extend_from_slice(&significant);
    }
    out.extend_from_slice(content);
    out
}

/// Reads a setting's bytes in order.
struct Reader<'b>(&'b [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], FabricError> {
        if self.0.len() < n {
            return Err(FabricError::Malformed("length"));
        }
        let (taken, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], FabricError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, FabricError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, FabricError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, FabricError> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn certificate(&mut self) -> Result<Vec<u8>, FabricError> {
        let length = usize::from(self.u16()?);
        if length == 0 || length > MAX_CERT_TLV_LEN {
            return Err(FabricError::Malformed("certificate's length"));
        }
        Ok(self.take(length)?.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_798_156_800; // 2026-12-25T00:00:00Z

    #[test]
    fn the_der_length_is_in_its_shortest_form() {
        assert_eq!(der(0x04, &[1, 2]), [0x04, 2, 1, 2]);
        let long = vec![0u8; 0x1234];
        assert_eq!(&der(0x04, &long)[..4], [0x04, 0x82, 0x12, 0x34]);
        let medium = vec![0u8; 0x90];
        assert_eq!(&der(0x04, &medium)[..3], [0x04, 0x81, 0x90]);
    }

    #[test]
    fn a_setting_reads_back_as_the_fabric_it_was_written_from() {
        let (fabric, _) = new_fabric(TEST_VENDOR_ID, NOW).expect("a fabric");
        let text = fabric.to_setting();
        let read = Fabric::from_setting(&text, NOW).expect("it reads back");
        assert_eq!(read.summary(), fabric.summary());
        assert_eq!(read.to_setting(), text);
    }

    #[test]
    fn neither_debug_shows_a_key() {
        let (fabric, root) = new_fabric(TEST_VENDOR_ID, NOW).expect("a fabric");
        let shown = format!("{fabric:?} {root:?}");
        assert!(shown.contains("<redacted>"), "{shown}");
        let setting = fabric.to_setting();
        let encoded = setting.strip_prefix(SETTING_PREFIX).unwrap_or_default();
        assert!(!shown.contains(&encoded[..16]), "{shown}");
    }
}
