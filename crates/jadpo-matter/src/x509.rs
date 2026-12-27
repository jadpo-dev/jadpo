//! The X.509 side of device attestation (area 11, "Attestation"; chunk
//! MT2): a certificate or a revocation list read for what its checks need.
//!
//! rs-matter-cert reads each attestation certificate's Matter profile, its
//! key usage, constraints and vendor and product ids. This reads the same
//! DER with RustCrypto's `x509-cert`, over the strict DER reader `der`,
//! for the rest: the exact bytes the issuer signed, the signature, the
//! serial number, and the issuer's and subject's names as encoded. A
//! certificate whose encoding isn't DER's one form, so that the bytes
//! signed would differ from the bytes decoded, isn't read at all.

use p256::ecdsa::signature::hazmat::PrehashVerifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use sha2::Digest as _;
use x509_cert::Certificate;
use x509_cert::crl::CertificateList;
use x509_cert::der::asn1::{BitString, ObjectIdentifier};
use x509_cert::der::{Decode as _, Encode as _, Reader as _, SliceReader, Tag, Tagged as _};
use x509_cert::ext::pkix::{AuthorityKeyIdentifier, SubjectKeyIdentifier};
use x509_cert::spki::AlgorithmIdentifierOwned;

/// ECDSA with SHA-256 (RFC 5758), the one signature Matter's device
/// attestation uses.
const ECDSA_WITH_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");

/// An elliptic-curve public key (RFC 5480).
const EC_PUBLIC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");

/// The P-256 curve, `prime256v1` (RFC 5480).
const PRIME256V1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");

/// A key identifier's length in Matter: a SHA-1 digest's 20 bytes.
pub const KEY_ID_LEN: usize = 20;

/// The three parts of a signed X.509 structure: the bytes signed, how,
/// and the signature.
struct SignedParts<'a> {
    signed: &'a [u8],
    algorithm: AlgorithmIdentifierOwned,
    signature: BitString,
}

/// A revocation list's entry: the serial number revoked, and the issuer
/// it names for itself, encoded, when it names one.
pub type RevokedEntry = (Vec<u8>, Option<Vec<u8>>);

/// `SEQUENCE { signed, algorithm, signature }` split as written, with
/// nothing after it.
fn split(der: &[u8]) -> Option<SignedParts<'_>> {
    let mut reader = SliceReader::new(der).ok()?;
    let parts = reader
        .sequence(|inner| {
            let signed = inner.tlv_bytes()?;
            let algorithm = AlgorithmIdentifierOwned::decode(inner)?;
            let signature = BitString::decode(inner)?;
            Ok(SignedParts {
                signed,
                algorithm,
                signature,
            })
        })
        .ok()?;
    reader.finish(parts).ok()
}

/// The ECDSA signature a BIT STRING holds in DER, when the structure says
/// it is signed with ECDSA over SHA-256. RFC 5758 leaves the algorithm's
/// parameters out; an explicit NULL, which some approved authorities
/// write, says the same and is taken too. Anything else is refused.
fn signature(parts: &SignedParts<'_>) -> Option<Signature> {
    let no_parameters = parts
        .algorithm
        .parameters
        .as_ref()
        .is_none_or(|any| any.tag() == Tag::Null && any.value().is_empty());
    if parts.algorithm.oid != ECDSA_WITH_SHA256 || !no_parameters {
        return None;
    }
    Signature::from_der(parts.signature.as_bytes()?).ok()
}

/// Whether `signature` is `key`'s over `signed`, with SHA-256.
pub fn verifies(key: &VerifyingKey, signed: &[u8], signature: &Signature) -> bool {
    key.verify_prehash(&sha2::Sha256::digest(signed), signature)
        .is_ok()
}

/// An X.509 certificate, read for its signature and names.
#[derive(Clone, Debug)]
pub struct Cert<'a> {
    der: &'a [u8],
    signed: &'a [u8],
    signature: Signature,
    parsed: Certificate,
    key: VerifyingKey,
}

impl<'a> Cert<'a> {
    /// The certificate `der` holds: one in DER's one form, signed with
    /// ECDSA over SHA-256, whose key is a P-256 key. `None` for anything
    /// else.
    pub fn read(der: &'a [u8]) -> Option<Cert<'a>> {
        let parts = split(der)?;
        let parsed = Certificate::from_der(der).ok()?;
        // The bytes signed are the bytes decoded, re-encoded: DER has one
        // form, so a certificate written otherwise is refused.
        if parsed.tbs_certificate.to_der().ok()?.as_slice() != parts.signed
            || parsed.tbs_certificate.signature != parts.algorithm
        {
            return None;
        }
        let signature = signature(&parts)?;
        let spki = &parsed.tbs_certificate.subject_public_key_info;
        let curve: ObjectIdentifier = spki.algorithm.parameters.as_ref()?.decode_as().ok()?;
        if spki.algorithm.oid != EC_PUBLIC_KEY || curve != PRIME256V1 {
            return None;
        }
        let key = VerifyingKey::from_sec1_bytes(spki.subject_public_key.as_bytes()?).ok()?;
        Some(Cert {
            der,
            signed: parts.signed,
            signature,
            parsed,
            key,
        })
    }

    /// The certificate's DER.
    pub fn der(&self) -> &'a [u8] {
        self.der
    }

    /// The certificate's public key.
    pub fn key(&self) -> &VerifyingKey {
        &self.key
    }

    /// Its public key as the 65 bytes of an uncompressed P-256 point.
    pub fn key_point(&self) -> Vec<u8> {
        self.key.to_sec1_point(false).as_bytes().to_vec()
    }

    /// Whether `issuer`'s key signed it.
    pub fn signed_by(&self, issuer: &VerifyingKey) -> bool {
        verifies(issuer, self.signed, &self.signature)
    }

    /// Whether it signed itself: its issuer is its subject, and its own key
    /// verifies its signature.
    pub fn self_signed(&self) -> bool {
        self.issuer() == self.subject() && self.signed_by(&self.key)
    }

    /// Whether `issuer` issued it: its issuer's name is `issuer`'s
    /// subject, its authority key id `issuer`'s subject key id, and
    /// `issuer`'s key signed it.
    pub fn issued_by(&self, issuer: &Cert<'_>) -> bool {
        self.issuer() == issuer.subject()
            && self.authority_key_id().is_some()
            && self.authority_key_id() == issuer.subject_key_id()
            && self.signed_by(issuer.key())
    }

    /// The issuer's name, as encoded.
    pub fn issuer(&self) -> Vec<u8> {
        self.parsed
            .tbs_certificate
            .issuer
            .to_der()
            .unwrap_or_default()
    }

    /// The subject's name, as encoded.
    pub fn subject(&self) -> Vec<u8> {
        self.parsed
            .tbs_certificate
            .subject
            .to_der()
            .unwrap_or_default()
    }

    /// The subject's name as text, for a person reading: each attribute
    /// in the order written, `CN=Matter Test PAA, vid=FFF1`, Matter's ids
    /// as Matter writes them.
    pub fn subject_text(&self) -> String {
        let mut parts = Vec::new();
        for rdn in &self.parsed.tbs_certificate.subject.0 {
            for attribute in rdn.0.iter() {
                let label = NAMES
                    .iter()
                    .find(|(oid, _)| *oid == attribute.oid)
                    .map_or_else(
                        || attribute.oid.to_string(),
                        |(_, label)| (*label).to_string(),
                    );
                let value = attribute
                    .value
                    .decode_as::<String>()
                    .or_else(|_| {
                        attribute
                            .value
                            .decode_as::<x509_cert::der::asn1::PrintableString>()
                            .map(|text| text.to_string())
                    })
                    .unwrap_or_else(|_| "?".to_string());
                parts.push(format!("{label}={value}"));
            }
        }
        parts.join(", ")
    }

    /// The Matter vendor and product ids its subject names (Matter Core
    /// 6.1.1): each attribute's four hexadecimal digits, or, in a
    /// certificate made before those attributes, `Mvid:` and `Mpid:` in
    /// its common name.
    pub fn matter_ids(&self) -> (Option<u16>, Option<u16>) {
        let mut vendor = None;
        let mut product = None;
        let mut common = None;
        for rdn in &self.parsed.tbs_certificate.subject.0 {
            for attribute in rdn.0.iter() {
                // Written as a UTF8String or, by some authorities, a
                // PrintableString, as rs-matter's profile reads either.
                let text = match attribute.value.tag() {
                    Tag::Utf8String | Tag::PrintableString => {
                        std::str::from_utf8(attribute.value.value())
                            .ok()
                            .map(str::to_string)
                    }
                    _ => None,
                };
                if attribute.oid == MATTER_VENDOR_ID {
                    vendor = text.as_deref().and_then(four_hex);
                } else if attribute.oid == MATTER_PRODUCT_ID {
                    product = text.as_deref().and_then(four_hex);
                } else if attribute.oid == COMMON_NAME {
                    common = text;
                }
            }
        }
        let tagged = |marker: &str| {
            let name = common.as_deref()?;
            let at = name.find(marker)?;
            four_hex(name.get(at + marker.len()..at + marker.len() + 4)?)
        };
        (
            vendor.or_else(|| tagged("Mvid:")),
            product.or_else(|| tagged("Mpid:")),
        )
    }

    /// The serial number, as [`serial`] gives one.
    pub fn serial(&self) -> Vec<u8> {
        serial(self.parsed.tbs_certificate.serial_number.as_bytes())
    }

    /// The subject key identifier, when there is exactly one.
    pub fn subject_key_id(&self) -> Option<Vec<u8>> {
        let (_, found) = self
            .parsed
            .tbs_certificate
            .get::<SubjectKeyIdentifier>()
            .ok()??;
        Some(found.0.as_bytes().to_vec())
    }

    /// The authority key identifier's key identifier, when there is
    /// exactly one.
    pub fn authority_key_id(&self) -> Option<Vec<u8>> {
        let (_, found) = self
            .parsed
            .tbs_certificate
            .get::<AuthorityKeyIdentifier>()
            .ok()??;
        Some(found.key_identifier?.as_bytes().to_vec())
    }
}

/// A serial number as compared: the integer's bytes with the zeros DER
/// puts before a positive number whose first bit is set taken off, so a
/// certificate's and a revocation list's entry agree however each wrote
/// it.
pub fn serial(bytes: &[u8]) -> Vec<u8> {
    let start = bytes
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or_else(|| bytes.len().saturating_sub(1));
    bytes.get(start..).unwrap_or_default().to_vec()
}

/// A certificate revocation list (RFC 5280 §5), read whole.
#[derive(Clone, Debug)]
pub struct Crl<'a> {
    signed: &'a [u8],
    signature: Signature,
    parsed: CertificateList,
}

impl<'a> Crl<'a> {
    /// The revocation list `der` holds, in DER's one form and signed with
    /// ECDSA over SHA-256.
    pub fn read(der: &'a [u8]) -> Option<Crl<'a>> {
        let parts = split(der)?;
        let parsed = CertificateList::from_der(der).ok()?;
        if parsed.tbs_cert_list.to_der().ok()?.as_slice() != parts.signed
            || parsed.tbs_cert_list.signature != parts.algorithm
        {
            return None;
        }
        let signature = signature(&parts)?;
        Some(Crl {
            signed: parts.signed,
            signature,
            parsed,
        })
    }

    /// By when a later one replaces it, in seconds since 1970, when it says.
    pub fn next_update(&self) -> Option<u64> {
        let next = self.parsed.tbs_cert_list.next_update?;
        Some(next.to_unix_duration().as_secs())
    }

    /// Whether `signer`'s key signed it.
    pub fn signed_by(&self, signer: &VerifyingKey) -> bool {
        verifies(signer, self.signed, &self.signature)
    }

    /// Its issuer's name, as encoded.
    pub fn issuer(&self) -> Vec<u8> {
        self.parsed
            .tbs_cert_list
            .issuer
            .to_der()
            .unwrap_or_default()
    }

    /// Its authority key identifier's key identifier, when there is
    /// exactly one.
    pub fn authority_key_id(&self) -> Option<Vec<u8>> {
        let mut found = self
            .parsed
            .tbs_cert_list
            .crl_extensions
            .iter()
            .flatten()
            .filter(|extension| extension.extn_id == AUTHORITY_KEY_ID);
        let only = found.next()?;
        if found.next().is_some() {
            return None;
        }
        let read = AuthorityKeyIdentifier::from_der(only.extn_value.as_bytes()).ok()?;
        Some(read.key_identifier?.as_bytes().to_vec())
    }

    /// The URIs its issuing distribution point names in full, when it has
    /// one: `None` without the extension, and an empty list for one that
    /// names none.
    pub fn distribution_point_uris(&self) -> Option<Vec<String>> {
        use x509_cert::ext::pkix::crl::dp::IssuingDistributionPoint;
        use x509_cert::ext::pkix::name::{DistributionPointName, GeneralName};
        let extension = self
            .parsed
            .tbs_cert_list
            .crl_extensions
            .iter()
            .flatten()
            .find(|extension| extension.extn_id == ISSUING_DISTRIBUTION_POINT)?;
        let point = IssuingDistributionPoint::from_der(extension.extn_value.as_bytes()).ok()?;
        let mut uris = Vec::new();
        if let Some(DistributionPointName::FullName(names)) = point.distribution_point {
            for name in names {
                match name {
                    GeneralName::UniformResourceIdentifier(uri) => uris.push(uri.to_string()),
                    _ => return Some(Vec::new()),
                }
            }
        }
        Some(uris)
    }

    /// Each revoked certificate's serial number, as [`serial`] gives it,
    /// with the issuer an entry names for itself, encoded, when it names
    /// one (an indirect list's `certificateIssuer`, RFC 5280 §5.3.3).
    /// `None` when an entry's issuer can't be read.
    pub fn revoked(&self) -> Option<Vec<RevokedEntry>> {
        use x509_cert::ext::pkix::name::{GeneralName, GeneralNames};
        let mut out = Vec::new();
        for entry in self
            .parsed
            .tbs_cert_list
            .revoked_certificates
            .iter()
            .flatten()
        {
            let issuer = match entry
                .crl_entry_extensions
                .iter()
                .flatten()
                .find(|extension| extension.extn_id == CERTIFICATE_ISSUER)
            {
                None => None,
                Some(extension) => {
                    let names = GeneralNames::from_der(extension.extn_value.as_bytes()).ok()?;
                    let named = names.into_iter().find_map(|name| match name {
                        GeneralName::DirectoryName(name) => name.to_der().ok(),
                        _ => None,
                    })?;
                    Some(named)
                }
            };
            out.push((serial(entry.serial_number.as_bytes()), issuer));
        }
        Some(out)
    }
}

/// Matter's vendor id attribute (Matter Core 6.1.1).
const MATTER_VENDOR_ID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.4.1.37244.2.1");

/// Matter's product id attribute.
const MATTER_PRODUCT_ID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.4.1.37244.2.2");

/// The common name attribute (X.520).
const COMMON_NAME: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.4.3");

/// What a person reading a subject calls each attribute it shows by name.
const NAMES: [(ObjectIdentifier, &str); 9] = [
    (COMMON_NAME, "CN"),
    (ObjectIdentifier::new_unwrap("2.5.4.5"), "SERIALNUMBER"),
    (ObjectIdentifier::new_unwrap("2.5.4.6"), "C"),
    (ObjectIdentifier::new_unwrap("2.5.4.7"), "L"),
    (ObjectIdentifier::new_unwrap("2.5.4.8"), "ST"),
    (ObjectIdentifier::new_unwrap("2.5.4.10"), "O"),
    (ObjectIdentifier::new_unwrap("2.5.4.11"), "OU"),
    (MATTER_VENDOR_ID, "vid"),
    (MATTER_PRODUCT_ID, "pid"),
];

/// The id four upper-case hexadecimal digits write, as Matter writes one.
fn four_hex(text: &str) -> Option<u16> {
    (text.len() == 4
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte)))
    .then(|| u16::from_str_radix(text, 16).ok())
    .flatten()
}

/// The authority key identifier extension (RFC 5280 §4.2.1.1).
const AUTHORITY_KEY_ID: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.35");

/// The issuing distribution point extension (RFC 5280 §5.2.5).
const ISSUING_DISTRIBUTION_POINT: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.28");

/// A revocation list entry's certificate issuer (RFC 5280 §5.3.3).
const CERTIFICATE_ISSUER: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.29");

/// `bytes` as upper-case hexadecimal, two digits a byte.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02X}");
        out
    })
}

/// The bytes hexadecimal `text` writes, two digits a byte, either case;
/// `None` for anything else.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digits: Vec<u8> = text
        .bytes()
        .map(|byte| {
            char::from(byte)
                .to_digit(16)
                .and_then(|d| u8::try_from(d).ok())
        })
        .collect::<Option<_>>()?;
    Some(
        digits
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[high, low]| high * 16 + low)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_serial_number_loses_its_leading_zeros_only() {
        assert_eq!(serial(&[0x00, 0x80, 0x01]), vec![0x80, 0x01]);
        assert_eq!(serial(&[0x0A, 0xB0]), vec![0x0A, 0xB0]);
        assert_eq!(serial(&[0x00]), vec![0x00]);
        assert_eq!(serial(&[0x00, 0x00, 0x05]), vec![0x05]);
    }

    #[test]
    fn hexadecimal_reads_back() {
        assert_eq!(hex(&[0x0A, 0xFF, 0x00]), "0AFF00");
        assert_eq!(unhex("0aff00"), Some(vec![0x0A, 0xFF, 0x00]));
        assert_eq!(unhex("0AF"), None);
        assert_eq!(unhex("0G"), None);
    }
}
