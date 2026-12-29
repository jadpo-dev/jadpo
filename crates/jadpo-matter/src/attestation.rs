//! Device attestation (area 11, "Attestation" and "Test devices"; chunk
//! MT2): whether a device is the certified product it claims to be,
//! checked before it is given a certificate of the fabric's.
//!
//! [`verify`] takes what a device answers during pairing, its
//! certificate, its maker's intermediate certificate, its attestation
//! elements and its signature over them and the session's challenge, and
//! checks, in this order, refusing at the first that fails:
//!
//! 1. **The chain.** The device's certificate (the DAC) and the
//!    intermediate (the PAI) each keep to Matter's profile for one; the
//!    intermediate issued the device's certificate, by name, key id and
//!    signature; and an authority (a PAA) in the trust store issued the
//!    intermediate, the same way. Every certificate of the three is valid
//!    now, and their vendor and product ids agree as Matter's profile
//!    requires.
//! 2. **Revocation.** Neither the device's certificate nor the
//!    intermediate is on the store's list of revoked certificates.
//! 3. **The challenge.** The device's key signed its attestation
//!    elements followed by the session's challenge, so the certificate is
//!    its own and the answer is to this session; and the elements carry
//!    the nonce Jadpo sent.
//! 4. **The certification.** The product's certification declaration is
//!    signed by a certification key in the store, and names the vendor
//!    and product the device's basic information and certificates do, and
//!    the authority, when it lists the ones it allows.
//!
//! A revocation list the store couldn't read refuses nobody by itself:
//! nothing says the device is on it. A device that passed every check says
//! which such lists may name it ([`Attested::unread`]), and what a later
//! release's lists are asked about it by ([`Attested::certificates`]).
//!
//! A device whose authority or certification key is a test one, or whose
//! certification is for development and test, is a test device: checked
//! in full the same way, then refused `test_device` unless the connection
//! says `test_devices: true`. Nothing skips a check.

use base64ct::{Base64, Encoding as _};
use p256::ecdsa::Signature;
use rs_matter_cert::attest::cd::{
    CertificationElements, CertificationType, CmsSignedData, DeviceInfoForAttestation,
};
use rs_matter_cert::x509::cert::{DacCert, PaiCert};
use rs_matter_tlv::{TLVElement, TLVSequence};
use serde::{Deserialize, Serialize};

use crate::trust_store::{Authorities, Authority, TrustStore};
use crate::x509::{Cert, KEY_ID_LEN, hex, verifies};

/// The attestation challenge's length: the PASE session gives one.
pub const CHALLENGE_LEN: usize = 16;

/// The attestation nonce's length: Jadpo draws one for each request.
pub const NONCE_LEN: usize = 32;

/// The longest DER certificate a device may send (Matter Core 6.1.3).
pub const MAX_CERTIFICATE_LEN: usize = 600;

/// The longest attestation elements a device may send (Matter Core
/// 11.18.6.2).
pub const MAX_ELEMENTS_LEN: usize = 900;

/// What a device answered during pairing, and what Jadpo sent it.
#[derive(Clone, Copy, Debug)]
pub struct Evidence<'a> {
    /// Its device attestation certificate, DER.
    pub device_certificate: &'a [u8],
    /// Its product attestation intermediate's certificate, DER.
    pub intermediate_certificate: &'a [u8],
    /// Its attestation elements, Matter TLV.
    pub elements: &'a [u8],
    /// Its signature over the elements and the challenge: ECDSA P-256
    /// over SHA-256, `r || s`, 64 bytes.
    pub signature: &'a [u8],
    /// The session's attestation challenge.
    pub challenge: &'a [u8],
    /// The nonce Jadpo sent with its request.
    pub nonce: &'a [u8; NONCE_LEN],
    /// The vendor id the device's basic information gives.
    pub vendor_id: u16,
    /// The product id the device's basic information gives.
    pub product_id: u16,
}

/// What a device that passed is: `Matter.Attestation`'s two values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attestation {
    /// Its chain ends at a production authority the CSA lists, and the
    /// CSA certified its product.
    Production,
    /// Its chain or certification is the CSA's test authorities', or its
    /// certification is for development and test.
    Test,
}

impl Attestation {
    /// Its name in Jadpo, `production` or `test`.
    pub fn name(self) -> &'static str {
        match self {
            Attestation::Production => "production",
            Attestation::Test => "test",
        }
    }
}

/// A device that passed every check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attested {
    pub attestation: Attestation,
    pub vendor_id: u16,
    pub product_id: u16,
    /// The authority its chain ends at, by subject.
    pub authority: String,
    /// Its two certificates, as a revocation list names one.
    pub certificates: Certificates,
    /// The revocation lists that couldn't be read which may name one of
    /// them, so whether it was revoked there isn't known.
    pub unread: Vec<UnreadList>,
}

/// What a revocation list is asked about a device by, kept with the device
/// as it pairs so a later release's lists can be: the vendor its
/// certificates name, and its two certificates. All of it is public.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Certificates {
    pub vendor_id: u16,
    pub device: Issued,
    pub intermediate: Issued,
}

/// A certificate by its issuer and number, written as the trust store
/// writes a revoked one ([`crate::trust_store::Revoked`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    /// The issuer's subject key id, in hexadecimal.
    pub issuer_key_id: String,
    /// The issuer's name, its DER in Base64.
    pub issuer: String,
    /// The serial number, in hexadecimal.
    pub serial: String,
}

/// A revocation list the release couldn't read, for the log: the ledger's
/// name for it and why, with no control characters and cut short, since
/// others wrote both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadList {
    pub label: String,
    pub why: String,
}

/// The most characters of an [`UnreadList`]'s texts.
const MOST_SHOWN: usize = 200;

/// One of the device's three certificates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Certificate {
    /// The device's own, its device attestation certificate.
    Device,
    /// Its maker's intermediate.
    Intermediate,
    /// The authority the intermediate chains to.
    Authority,
}

impl Certificate {
    fn name(self) -> &'static str {
        match self {
            Certificate::Device => "the device's certificate",
            Certificate::Intermediate => "the intermediate certificate",
            Certificate::Authority => "the authority's certificate",
        }
    }
}

/// Why a device was refused, the first check it failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A certificate isn't one in Matter's profile for its place.
    Unreadable(Certificate),
    /// The intermediate's name and key id aren't those the device's
    /// certificate names as its issuer.
    NotIssued,
    /// No authority in the trust store issued the intermediate.
    UnknownAuthority,
    /// A certificate's signature doesn't verify with its issuer's key.
    BadSignature(Certificate),
    /// A certificate's validity ended before now.
    Expired(Certificate),
    /// A certificate's validity starts after now.
    NotYetValid(Certificate),
    /// A certificate is on the list of revoked ones.
    Revoked(Certificate),
    /// The attestation elements aren't Matter's, or don't carry a
    /// certification declaration and a nonce.
    UnreadableElements,
    /// The device's signature over the elements and the challenge
    /// doesn't verify with its certificate's key.
    ChallengeSignature,
    /// The elements carry another nonce than the one Jadpo sent.
    Nonce,
    /// The certification declaration isn't one Matter's profile reads.
    UnreadableCertification,
    /// No certification key in the trust store has the declaration's
    /// key id.
    UnknownCertificationKey,
    /// The declaration's signature doesn't verify with its key.
    CertificationSignature,
    /// A test certification key signed an official certification.
    TestKeyOfficial,
    /// The vendor the declaration names isn't the device's.
    VendorMismatch {
        certified: u16,
        device: u16,
        from: &'static str,
    },
    /// The device's product isn't one the declaration names.
    ProductMismatch { device: u16, from: &'static str },
    /// The declaration lists the authorities it allows, and not this one.
    AuthorityNotAllowed,
    /// Every check passed and the device is a test device, which the
    /// connection doesn't let in.
    TestDevice,
}

impl Refusal {
    /// The `Matter.PairingRefusal` it is: `attestation`, `revoked` or
    /// `test_device`.
    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::Revoked(_) => "revoked",
            Refusal::TestDevice => "test_device",
            _ => "attestation",
        }
    }

    /// A short name for the check that failed, for logs and tests.
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Unreadable(_) => "certificate_malformed",
            Refusal::NotIssued => "chain_broken",
            Refusal::UnknownAuthority => "authority_unknown",
            Refusal::BadSignature(_) => "certificate_signature",
            Refusal::Expired(_) => "certificate_expired",
            Refusal::NotYetValid(_) => "certificate_not_yet_valid",
            Refusal::Revoked(_) => "certificate_revoked",
            Refusal::UnreadableElements => "elements_unreadable",
            Refusal::ChallengeSignature => "challenge_signature",
            Refusal::Nonce => "nonce",
            Refusal::UnreadableCertification => "certification_unreadable",
            Refusal::UnknownCertificationKey => "certification_key_unknown",
            Refusal::CertificationSignature => "certification_signature",
            Refusal::TestKeyOfficial => "certification_test_key",
            Refusal::VendorMismatch { .. } => "vendor_mismatch",
            Refusal::ProductMismatch { .. } => "product_mismatch",
            Refusal::AuthorityNotAllowed => "authority_not_allowed",
            Refusal::TestDevice => "test_device",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unreadable(which) => write!(
                f,
                "{} isn't one in Matter's profile for its place in the chain",
                which.name()
            ),
            Refusal::NotIssued => f.write_str(
                "the intermediate certificate isn't the issuer the device's certificate names",
            ),
            Refusal::UnknownAuthority => {
                f.write_str("no authority Jadpo trusts issued the intermediate certificate")
            }
            Refusal::BadSignature(which) => write!(
                f,
                "{}'s signature doesn't verify with its issuer's key",
                which.name()
            ),
            Refusal::Expired(which) => write!(f, "{} has expired", which.name()),
            Refusal::NotYetValid(which) => write!(f, "{} isn't valid yet", which.name()),
            Refusal::Revoked(which) => write!(
                f,
                "{} is on the CSA's list of revoked certificates",
                which.name()
            ),
            Refusal::UnreadableElements => f.write_str(
                "the device's attestation elements don't hold a certification declaration and a nonce",
            ),
            Refusal::ChallengeSignature => f.write_str(
                "the device's signature over Jadpo's challenge doesn't verify with its certificate's key",
            ),
            Refusal::Nonce => f.write_str("the device answered another nonce than Jadpo sent"),
            Refusal::UnreadableCertification => {
                f.write_str("the product's certification declaration isn't one Matter reads")
            }
            Refusal::UnknownCertificationKey => f.write_str(
                "the product's certification declaration is signed by no key Jadpo trusts",
            ),
            Refusal::CertificationSignature => f.write_str(
                "the product's certification declaration's signature doesn't verify with its key",
            ),
            Refusal::TestKeyOfficial => {
                f.write_str("a test key signed an official certification declaration")
            }
            Refusal::VendorMismatch {
                certified,
                device,
                from,
            } => write!(
                f,
                "the certification names vendor 0x{certified:04X}, and {from} names 0x{device:04X}"
            ),
            Refusal::ProductMismatch { device, from } => write!(
                f,
                "the certification doesn't name product 0x{device:04X}, which {from} names"
            ),
            Refusal::AuthorityNotAllowed => f.write_str(
                "the certification lists the authorities it allows, and not the device's",
            ),
            Refusal::TestDevice => f.write_str(
                "its certificates are a test authority's, and the connection doesn't allow test devices",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// The device `evidence` describes, checked against `store` at
/// `now_unix`, letting in a test device only when `test_devices`.
pub fn verify(
    evidence: &Evidence<'_>,
    store: &TrustStore,
    test_devices: bool,
    now_unix: u64,
) -> Result<Attested, Refusal> {
    // 1. The chain: each certificate read twice, by rs-matter for its
    // Matter profile and by `x509-cert` for its signed bytes, and the two
    // readings must agree.
    let chain = chain(evidence, store, now_unix)?;

    // 2. Revocation, of the device's certificate under the intermediate
    // and of the intermediate under the authority.
    let revoked = |authorities: &Authorities, cert: &Cert<'_>| {
        let (Some(key_id), issuer) = (cert.authority_key_id(), cert.issuer()) else {
            return true;
        };
        authorities.is_revoked(&key_id, &issuer, &cert.serial())
    };
    for authorities in [&store.production, &store.test] {
        if revoked(authorities, &chain.device) {
            return Err(Refusal::Revoked(Certificate::Device));
        }
        if revoked(authorities, &chain.intermediate) {
            return Err(Refusal::Revoked(Certificate::Intermediate));
        }
    }

    // 3. The challenge, signed by the device's own key, over this
    // session's challenge, carrying Jadpo's nonce.
    if evidence.challenge.len() != CHALLENGE_LEN || evidence.elements.len() > MAX_ELEMENTS_LEN {
        return Err(Refusal::UnreadableElements);
    }
    let signature = <[u8; 64]>::try_from(evidence.signature)
        .ok()
        .and_then(|raw| Signature::from_slice(&raw).ok())
        .ok_or(Refusal::ChallengeSignature)?;
    let signed = [evidence.elements, evidence.challenge].concat();
    if !verifies(chain.device.key(), &signed, &signature) {
        return Err(Refusal::ChallengeSignature);
    }
    let elements = elements(evidence.elements).ok_or(Refusal::UnreadableElements)?;
    if elements.nonce != evidence.nonce.as_slice() {
        return Err(Refusal::Nonce);
    }

    // 4. The certification.
    let certification = certification(elements.declaration, store)?;
    let elements = &certification.elements;
    let ids = Ids {
        basic_vendor: evidence.vendor_id,
        basic_product: evidence.product_id,
        device_vendor: chain.device_vendor,
        device_product: chain.device_product,
        intermediate_vendor: chain.intermediate_vendor,
        intermediate_product: chain.intermediate_product,
    };
    matches(elements, &ids, &chain.authority.key_id)?;
    // rs-matter's own reading of the same rules, so a rule either reading
    // keeps is kept.
    let mut paa_skid = [0u8; KEY_ID_LEN];
    if chain.authority.key_id.len() == KEY_ID_LEN {
        paa_skid.copy_from_slice(&chain.authority.key_id);
    }
    elements
        .validate(&DeviceInfoForAttestation {
            vendor_id: ids.basic_vendor,
            product_id: ids.basic_product,
            dac_vendor_id: ids.device_vendor,
            dac_product_id: ids.device_product,
            pai_vendor_id: ids.intermediate_vendor,
            pai_product_id: ids.intermediate_product.unwrap_or(0),
            paa_skid,
        })
        .map_err(|_| Refusal::UnreadableCertification)?;

    let attestation = if chain.test_authority
        || certification.test_key
        || elements.certification_type == CertificationType::DevelopmentAndTest
    {
        Attestation::Test
    } else {
        Attestation::Production
    };
    if attestation == Attestation::Test && !test_devices {
        return Err(Refusal::TestDevice);
    }
    let (certificates, unread) = revocable(&chain, store)?;
    Ok(Attested {
        attestation,
        vendor_id: evidence.vendor_id,
        product_id: evidence.product_id,
        authority: chain.authority.name.clone(),
        certificates,
        unread,
    })
}

/// How revocation lists name the two certificates of `chain`, and the
/// lists `store` couldn't read that may name one.
fn revocable(
    chain: &Chain<'_>,
    store: &TrustStore,
) -> Result<(Certificates, Vec<UnreadList>), Refusal> {
    let device_issuer = chain
        .device
        .authority_key_id()
        .ok_or(Refusal::Unreadable(Certificate::Device))?;
    let intermediate_issuer = chain
        .intermediate
        .authority_key_id()
        .ok_or(Refusal::Unreadable(Certificate::Intermediate))?;
    let issued = |cert: &Cert<'_>, issuer: &[u8]| Issued {
        issuer_key_id: hex(issuer),
        issuer: Base64::encode_string(&cert.issuer()),
        serial: hex(&cert.serial()),
    };
    let certificates = Certificates {
        vendor_id: chain.device_vendor,
        device: issued(&chain.device, &device_issuer),
        intermediate: issued(&chain.intermediate, &intermediate_issuer),
    };
    let issuers = [device_issuer, intermediate_issuer];
    let vendors: Vec<u16> = [Some(chain.device_vendor), chain.authority.vendor_id]
        .into_iter()
        .flatten()
        .collect();
    let shown = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_control())
            .take(MOST_SHOWN)
            .collect()
    };
    let unread = [&store.production, &store.test]
        .into_iter()
        .flat_map(|half| half.unread_for(&issuers, &vendors))
        .map(|list| UnreadList {
            label: shown(&list.label),
            why: shown(&list.why),
        })
        .collect();
    Ok((certificates, unread))
}

/// A chain that verified.
struct Chain<'a> {
    device: Cert<'a>,
    intermediate: Cert<'a>,
    authority: Authority,
    test_authority: bool,
    device_vendor: u16,
    device_product: u16,
    intermediate_vendor: u16,
    intermediate_product: Option<u16>,
}

fn chain<'a>(
    evidence: &Evidence<'a>,
    store: &TrustStore,
    now_unix: u64,
) -> Result<Chain<'a>, Refusal> {
    let device_der = evidence.device_certificate;
    let intermediate_der = evidence.intermediate_certificate;
    if device_der.len() > MAX_CERTIFICATE_LEN {
        return Err(Refusal::Unreadable(Certificate::Device));
    }
    if intermediate_der.len() > MAX_CERTIFICATE_LEN {
        return Err(Refusal::Unreadable(Certificate::Intermediate));
    }
    let device_profile =
        DacCert::new(device_der).map_err(|_| Refusal::Unreadable(Certificate::Device))?;
    let device = Cert::read(device_der).ok_or(Refusal::Unreadable(Certificate::Device))?;
    let intermediate_profile = PaiCert::new(intermediate_der)
        .map_err(|_| Refusal::Unreadable(Certificate::Intermediate))?;
    let intermediate =
        Cert::read(intermediate_der).ok_or(Refusal::Unreadable(Certificate::Intermediate))?;
    // Both readings name the same keys and key ids.
    let agree = |profile_key: Option<&[u8]>,
                 profile_subject: Option<&[u8]>,
                 profile_authority: Option<&[u8]>,
                 cert: &Cert<'_>| {
        profile_key == Some(cert.key_point().as_slice())
            && profile_subject.is_some()
            && profile_subject.map(<[u8]>::to_vec) == cert.subject_key_id()
            && profile_authority.is_some()
            && profile_authority.map(<[u8]>::to_vec) == cert.authority_key_id()
    };
    if !agree(
        device_profile.public_key().ok(),
        device_profile.subject_key_id().ok(),
        device_profile.authority_key_id().ok(),
        &device,
    ) {
        return Err(Refusal::Unreadable(Certificate::Device));
    }
    if !agree(
        intermediate_profile.public_key().ok(),
        intermediate_profile.subject_key_id().ok(),
        intermediate_profile.authority_key_id().ok(),
        &intermediate,
    ) {
        return Err(Refusal::Unreadable(Certificate::Intermediate));
    }

    // The intermediate issued the device's certificate.
    if device.issuer() != intermediate.subject()
        || device.authority_key_id() != intermediate.subject_key_id()
    {
        return Err(Refusal::NotIssued);
    }
    if !device.signed_by(intermediate.key()) {
        return Err(Refusal::BadSignature(Certificate::Device));
    }

    // An authority in the store issued the intermediate: a production one
    // first, then a test one.
    let key_id = intermediate
        .authority_key_id()
        .ok_or(Refusal::Unreadable(Certificate::Intermediate))?;
    let issuer = intermediate.issuer();
    let (authority, test_authority) = match store.production.authority(&key_id, &issuer) {
        Some(found) => (found.clone(), false),
        None => match store.test.authority(&key_id, &issuer) {
            Some(found) => (found.clone(), true),
            None => return Err(Refusal::UnknownAuthority),
        },
    };
    if !intermediate.signed_by(&authority.key) {
        return Err(Refusal::BadSignature(Certificate::Intermediate));
    }

    // Every certificate is valid now, the authority's included.
    let authority_profile = rs_matter_cert::x509::cert::PaaCert::new(&authority.der)
        .map_err(|_| Refusal::Unreadable(Certificate::Authority))?;
    let validity = [
        (
            Certificate::Device,
            device_profile.not_before_unix(),
            device_profile.not_after_unix(),
        ),
        (
            Certificate::Intermediate,
            intermediate_profile.not_before_unix(),
            intermediate_profile.not_after_unix(),
        ),
        (
            Certificate::Authority,
            authority_profile.not_before_unix(),
            authority_profile.not_after_unix(),
        ),
    ];
    for (which, from, to) in validity {
        let (Ok(from), Ok(to)) = (from, to) else {
            return Err(Refusal::Unreadable(which));
        };
        if now_unix < from {
            return Err(Refusal::NotYetValid(which));
        }
        if now_unix > to {
            return Err(Refusal::Expired(which));
        }
    }

    // The vendor and product ids each certificate carries, which
    // rs-matter's profile has already checked agree along the chain.
    let device_vendor = device_profile
        .vendor_id()
        .map_err(|_| Refusal::Unreadable(Certificate::Device))?;
    let device_product = device_profile
        .product_id()
        .map_err(|_| Refusal::Unreadable(Certificate::Device))?;
    let intermediate_vendor = intermediate_profile
        .vendor_id()
        .map_err(|_| Refusal::Unreadable(Certificate::Intermediate))?;
    let intermediate_product = intermediate_profile.product_id().ok();
    if device_vendor != intermediate_vendor
        || authority
            .vendor_id
            .is_some_and(|vendor| vendor != intermediate_vendor)
    {
        return Err(Refusal::NotIssued);
    }
    if intermediate_product.is_some_and(|product| product != device_product) {
        return Err(Refusal::NotIssued);
    }
    Ok(Chain {
        device,
        intermediate,
        authority,
        test_authority,
        device_vendor,
        device_product,
        intermediate_vendor,
        intermediate_product,
    })
}

/// The attestation elements' certification declaration and nonce.
struct Elements<'a> {
    declaration: &'a [u8],
    nonce: &'a [u8],
}

/// The elements `tlv` holds: one anonymous structure, with exactly one
/// certification declaration (tag 1), one 32-byte nonce (tag 2), one
/// timestamp (tag 3), at most one firmware information (tag 4), and any
/// vendor's own fields, and nothing after it.
fn elements(tlv: &[u8]) -> Option<Elements<'_>> {
    let mut top = TLVSequence(tlv).iter();
    let element: TLVElement<'_> = top.next()?.ok()?;
    if top.next().is_some() {
        return None;
    }
    let structure = element.structure().ok()?;
    let mut declaration = None;
    let mut nonce = None;
    let mut timestamp = false;
    let mut firmware = false;
    for field in structure.iter() {
        let field = field.ok()?;
        match field.try_ctx().ok()? {
            Some(1) if declaration.is_none() => declaration = Some(field.str().ok()?),
            Some(2) if nonce.is_none() => nonce = Some(field.str().ok()?),
            Some(3) if !timestamp => {
                field.u32().ok()?;
                timestamp = true;
            }
            Some(4) if !firmware => {
                field.str().ok()?;
                firmware = true;
            }
            // A context tag repeated, or one Matter doesn't define.
            Some(_) => return None,
            // A vendor's own field, under its profile's tag.
            None => {}
        }
    }
    let nonce = nonce.filter(|nonce| nonce.len() == NONCE_LEN)?;
    if !timestamp {
        return None;
    }
    Some(Elements {
        declaration: declaration?,
        nonce,
    })
}

/// A certification declaration whose signature verified.
struct Certified {
    elements: CertificationElements,
    test_key: bool,
}

fn certification(declaration: &[u8], store: &TrustStore) -> Result<Certified, Refusal> {
    let cms = CmsSignedData::parse(declaration).map_err(|_| Refusal::UnreadableCertification)?;
    let (key, test_key) = match store.production.certification_key(cms.signer_key_id) {
        Some(key) => (key, false),
        None => match store.test.certification_key(cms.signer_key_id) {
            Some(key) => (key, true),
            None => return Err(Refusal::UnknownCertificationKey),
        },
    };
    let signature =
        Signature::from_slice(&cms.signature_raw).map_err(|_| Refusal::CertificationSignature)?;
    if !verifies(key, cms.cd_content, &signature) {
        return Err(Refusal::CertificationSignature);
    }
    let elements = CertificationElements::decode(cms.cd_content)
        .map_err(|_| Refusal::UnreadableCertification)?;
    if test_key && elements.certification_type == CertificationType::Official {
        return Err(Refusal::TestKeyOfficial);
    }
    Ok(Certified { elements, test_key })
}

/// The vendor and product ids the device gives, in its basic information
/// and its certificates.
#[derive(Clone, Copy)]
struct Ids {
    basic_vendor: u16,
    basic_product: u16,
    device_vendor: u16,
    device_product: u16,
    intermediate_vendor: u16,
    intermediate_product: Option<u16>,
}

/// Whether the certification names the vendor and product the device
/// gives (Matter Core 6.2.3.1): its vendor is the basic information's,
/// which lists the product; the certificates' vendor is the
/// certification's, or the origin it names for a device made under
/// another vendor's certificates, and so is their product; and the
/// authority is one it allows, when it lists them.
fn matches(
    elements: &CertificationElements,
    ids: &Ids,
    authority_key_id: &[u8],
) -> Result<(), Refusal> {
    let products = elements
        .product_ids
        .get(..elements.product_ids_count)
        .unwrap_or_default();
    if elements.vendor_id != ids.basic_vendor {
        return Err(Refusal::VendorMismatch {
            certified: elements.vendor_id,
            device: ids.basic_vendor,
            from: "its basic information",
        });
    }
    if !products.contains(&ids.basic_product) {
        return Err(Refusal::ProductMismatch {
            device: ids.basic_product,
            from: "its basic information",
        });
    }
    // A device made under another vendor's certificates names that
    // vendor and product as its origin.
    let origin = elements.dac_origin_vid_pid_present.then_some((
        elements.dac_origin_vendor_id,
        elements.dac_origin_product_id,
    ));
    let vendor = origin.map_or(elements.vendor_id, |(vendor, _)| vendor);
    let product_ok = |product: u16| match origin {
        Some((_, origin)) => product == origin,
        None => products.contains(&product),
    };
    for (device, from) in [
        (ids.device_vendor, "the device's certificate"),
        (ids.intermediate_vendor, "the intermediate certificate"),
    ] {
        if device != vendor {
            return Err(Refusal::VendorMismatch {
                certified: vendor,
                device,
                from,
            });
        }
    }
    if !product_ok(ids.device_product) {
        return Err(Refusal::ProductMismatch {
            device: ids.device_product,
            from: "the device's certificate",
        });
    }
    if let Some(product) = ids.intermediate_product
        && !product_ok(product)
    {
        return Err(Refusal::ProductMismatch {
            device: product,
            from: "the intermediate certificate",
        });
    }
    let allowed = elements
        .authorized_paa_list
        .get(..elements.authorized_paa_list_count)
        .unwrap_or_default();
    if !allowed.is_empty() && !allowed.iter().any(|id| id.as_slice() == authority_key_id) {
        return Err(Refusal::AuthorityNotAllowed);
    }
    Ok(())
}
