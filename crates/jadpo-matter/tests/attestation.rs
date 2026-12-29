//! Device attestation (area 11, "Attestation" and "Test devices"; chunk
//! MT2), against the trust store this release carries and the CSA's own
//! published development certificates (fixtures/csa/README.md): those
//! verify only with `test_devices: true`, and a chain with a bad
//! signature, a vendor that differs between certificate and
//! certification, an expired intermediate, a revoked device certificate
//! and a challenge signed by another key are each refused with their
//! reason. The chains the CSA doesn't publish are made here, with
//! authorities and certification keys of the tests' own.

use jadpo_matter::attestation::{Attestation, Certificate, Evidence, NONCE_LEN, Refusal, verify};
use jadpo_matter::trust_store::{
    Authorities, Named, Revocation, Revoked, StoreFile, TrustStore, Unread,
};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey as _;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, DnValue, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, date_time_ymd,
};

/// 2026-12-25T00:00:00Z.
const NOW: u64 = 1_798_156_800;

const NONCE: [u8; NONCE_LEN] = [7; NONCE_LEN];
const CHALLENGE: [u8; 16] = [9; 16];

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/csa/", $name)).as_slice()
    };
}

const FFF2_DAC: &[u8] = fixture!("Matter-Development-DAC-FFF2-8001-Cert.der");
const FFF2_KEY: &[u8] = fixture!("Matter-Development-DAC-FFF2-8001-Key.der");
const FFF2_PAI: &[u8] = fixture!("Matter-Development-PAI-FFF2-noPID-Cert.der");
const FFF1_DAC: &[u8] = fixture!("Matter-Development-DAC-FFF1-8001-Cert.der");
const FFF1_KEY: &[u8] = fixture!("Matter-Development-DAC-FFF1-8001-Key.der");
const FFF1_PAI: &[u8] = fixture!("Matter-Development-PAI-FFF1-noPID-Cert.der");
const REVOKED_DAC: &[u8] = fixture!("Matter-Development-DAC-FFF1-8001-Revoked-01-Cert.der");
const REVOKED_KEY: &[u8] = fixture!("Matter-Development-DAC-FFF1-8001-Revoked-01-Key.der");
const REVOKED_PAI: &[u8] = fixture!("Chip-Test-PAI-FFF1-noPID-Revoked-Cert.der");
const UNDER_REVOKED_DAC: &[u8] = fixture!("Chip-Test-DAC-FFF1-8001-Signed-By-Revoked-PAI-Cert.der");
const UNDER_REVOKED_KEY: &[u8] = fixture!("Chip-Test-DAC-FFF1-8001-Signed-By-Revoked-PAI-Key.der");
const CD_FFF2_8001: &[u8] = fixture!("Chip-Test-CD-FFF2-8001.der");
const CD_FFF3_8001: &[u8] = fixture!("Chip-Test-CD-FFF3-8001.der");

/// A published device's key: the private scalar of its SEC 1 DER.
fn device_key(der: &[u8]) -> SigningKey {
    SigningKey::from_slice(&der[7..39]).expect("a P-256 key")
}

/// Matter TLV attestation elements holding `declaration` and `nonce`.
fn elements(declaration: &[u8], nonce: &[u8]) -> Vec<u8> {
    let mut out = vec![0x15];
    for (tag, value) in [(1u8, declaration), (2, nonce)] {
        let length = u16::try_from(value.len()).unwrap();
        if let Ok(short) = u8::try_from(length) {
            out.extend([0x30, tag, short]);
        } else {
            out.extend([0x31, tag]);
            out.extend(length.to_le_bytes());
        }
        out.extend(value);
    }
    // The timestamp, which a commissioner with a clock doesn't use.
    out.extend([0x26, 0x03]);
    out.extend(0u32.to_le_bytes());
    out.push(0x18);
    out
}

/// What a device holding `key` answers with `dac` and `pai`, for the
/// product `declaration` certifies, as basic information `ids` names.
struct Answer {
    dac: Vec<u8>,
    pai: Vec<u8>,
    elements: Vec<u8>,
    signature: Vec<u8>,
    ids: (u16, u16),
}

impl Answer {
    fn new(
        dac: &[u8],
        pai: &[u8],
        key: &SigningKey,
        declaration: &[u8],
        ids: (u16, u16),
    ) -> Answer {
        let elements = elements(declaration, &NONCE);
        let signature: Signature = key.sign(&[elements.as_slice(), &CHALLENGE].concat());
        Answer {
            dac: dac.to_vec(),
            pai: pai.to_vec(),
            elements,
            signature: signature.to_bytes().to_vec(),
            ids,
        }
    }

    fn evidence(&self) -> Evidence<'_> {
        Evidence {
            device_certificate: &self.dac,
            intermediate_certificate: &self.pai,
            elements: &self.elements,
            signature: &self.signature,
            challenge: &CHALLENGE,
            nonce: &NONCE,
            vendor_id: self.ids.0,
            product_id: self.ids.1,
        }
    }

    fn check(&self, store: &TrustStore, test_devices: bool) -> Result<Attestation, Refusal> {
        verify(&self.evidence(), store, test_devices, NOW).map(|attested| attested.attestation)
    }
}

fn shipped() -> TrustStore {
    TrustStore::built_in().expect("the store this release carries reads")
}

/// The published FFF2 device, as itself.
fn fff2() -> Answer {
    Answer::new(
        FFF2_DAC,
        FFF2_PAI,
        &device_key(FFF2_KEY),
        CD_FFF2_8001,
        (0xFFF2, 0x8001),
    )
}

/// `der` with its last byte, the end of its signature, changed.
fn resigned(der: &[u8]) -> Vec<u8> {
    let mut out = der.to_vec();
    *out.last_mut().unwrap() ^= 0x01;
    out
}

#[test]
fn the_csas_development_certificates_verify_only_with_test_devices() {
    let store = shipped();
    assert_eq!(fff2().check(&store, true), Ok(Attestation::Test));
    let refused = fff2().check(&store, false).unwrap_err();
    assert_eq!(refused, Refusal::TestDevice);
    assert_eq!(refused.reason(), "test_device");
    // What passes says what it is.
    let attested = verify(&fff2().evidence(), &store, true, NOW).unwrap();
    assert_eq!(
        (
            attested.vendor_id,
            attested.product_id,
            attested.authority.as_str()
        ),
        (0xFFF2, 0x8001, "CN=Matter Test PAA")
    );
    // The test authorities are only ever in the test half: with the
    // production half alone the same device is no one's.
    let production_only = TrustStore {
        production: store.production.clone(),
        test: empty(),
    };
    assert_eq!(
        fff2().check(&production_only, true),
        Err(Refusal::UnknownAuthority)
    );
}

#[test]
fn a_chain_with_a_bad_signature_is_refused() {
    let store = shipped();
    let mut answer = fff2();
    answer.dac = resigned(FFF2_DAC);
    assert_eq!(
        answer.check(&store, true),
        Err(Refusal::BadSignature(Certificate::Device))
    );
    let mut answer = fff2();
    answer.pai = resigned(FFF2_PAI);
    assert_eq!(
        answer.check(&store, true),
        Err(Refusal::BadSignature(Certificate::Intermediate))
    );
    assert_eq!(
        Refusal::BadSignature(Certificate::Device).reason(),
        "attestation"
    );
    // The other intermediate didn't issue the device's certificate.
    let mut answer = fff2();
    answer.pai = FFF1_PAI.to_vec();
    assert_eq!(answer.check(&store, true), Err(Refusal::NotIssued));
}

#[test]
fn a_vendor_that_differs_between_certificate_and_certification_is_refused() {
    let store = shipped();
    // The basic information agrees with the certification, FFF3; the
    // device's certificate says FFF2.
    let answer = Answer::new(
        FFF2_DAC,
        FFF2_PAI,
        &device_key(FFF2_KEY),
        CD_FFF3_8001,
        (0xFFF3, 0x8001),
    );
    let refused = answer.check(&store, true).unwrap_err();
    assert_eq!(
        refused,
        Refusal::VendorMismatch {
            certified: 0xFFF3,
            device: 0xFFF2,
            from: "the device's certificate"
        }
    );
    assert_eq!(refused.reason(), "attestation");
    assert_eq!(
        refused.to_string(),
        "the certification names vendor 0xFFF3, and the device's certificate names 0xFFF2"
    );
    // The basic information agrees with the certificate instead.
    let answer = Answer::new(
        FFF2_DAC,
        FFF2_PAI,
        &device_key(FFF2_KEY),
        CD_FFF3_8001,
        (0xFFF2, 0x8001),
    );
    assert_eq!(
        answer.check(&store, true),
        Err(Refusal::VendorMismatch {
            certified: 0xFFF3,
            device: 0xFFF2,
            from: "its basic information"
        })
    );
    // A product the certification doesn't name.
    let answer = Answer::new(
        FFF2_DAC,
        FFF2_PAI,
        &device_key(FFF2_KEY),
        CD_FFF2_8001,
        (0xFFF2, 0x8002),
    );
    assert_eq!(
        answer.check(&store, true),
        Err(Refusal::ProductMismatch {
            device: 0x8002,
            from: "its basic information"
        })
    );
}

#[test]
fn an_expired_intermediate_is_refused() {
    let made = Made::new(Some((2021, 2025)));
    assert_eq!(
        made.answer().check(&made.store(), true),
        Err(Refusal::Expired(Certificate::Intermediate))
    );
    // The same chain with an intermediate still valid passes, so it is
    // the expiry that refuses it.
    let valid = Made::new(None);
    assert_eq!(
        valid.answer().check(&valid.store(), true),
        Ok(Attestation::Test)
    );
    // And one not valid yet.
    let early = Made::new(Some((2027, 2030)));
    assert_eq!(
        early.answer().check(&early.store(), true),
        Err(Refusal::NotYetValid(Certificate::Intermediate))
    );
}

#[test]
fn a_revoked_device_certificate_is_refused() {
    let store = shipped();
    let answer = Answer::new(
        REVOKED_DAC,
        FFF1_PAI,
        &device_key(REVOKED_KEY),
        CD_FFF2_8001,
        (0xFFF1, 0x8001),
    );
    let refused = answer.check(&store, true).unwrap_err();
    assert_eq!(refused, Refusal::Revoked(Certificate::Device));
    assert_eq!(refused.reason(), "revoked");
    // Revocation is checked whether test devices are let in or not.
    assert_eq!(
        answer.check(&store, false),
        Err(Refusal::Revoked(Certificate::Device))
    );
    // The intermediate's other device isn't revoked, and goes on to fail
    // only on its certification, which is FFF2's.
    let answer = Answer::new(
        FFF1_DAC,
        FFF1_PAI,
        &device_key(FFF1_KEY),
        CD_FFF2_8001,
        (0xFFF2, 0x8001),
    );
    assert!(matches!(
        answer.check(&store, true),
        Err(Refusal::VendorMismatch { .. })
    ));
    // An intermediate its authority revoked.
    let answer = Answer::new(
        UNDER_REVOKED_DAC,
        REVOKED_PAI,
        &device_key(UNDER_REVOKED_KEY),
        CD_FFF2_8001,
        (0xFFF1, 0x8001),
    );
    assert_eq!(
        answer.check(&store, true),
        Err(Refusal::Revoked(Certificate::Intermediate))
    );
}

/// The store `made`'s chain verifies against, its test half's file changed
/// by `change`.
fn changed(made: &Made, change: impl FnOnce(&mut StoreFile)) -> TrustStore {
    let mut file = made.file(include_str!("../src/trust/test.json"));
    change(&mut file);
    TrustStore {
        production: shipped().production,
        test: Authorities::from_file(&file).unwrap(),
    }
}

/// A revocation list that couldn't be read, of the issuer with this key id
/// or, without one, of vendor `vendor_id`.
fn unread(vendor_id: u16, issuer_key_id: Option<&str>) -> Unread {
    Unread {
        vendor_id,
        label: "Example\u{7} list".to_string(),
        url: "https://example.test/list.crl".to_string(),
        why: "its list couldn't be read".to_string(),
        issuer_key_id: issuer_key_id.map(str::to_string),
        out_of_date: false,
    }
}

/// A list that was read, though a later one was due, warns of no device,
/// where the same list unread does; what it revokes is still refused.
#[test]
fn an_out_of_date_list_warns_of_nothing_and_still_revokes() {
    let made = Made::new(None);
    let answer = made.answer();
    let attested = |out_of_date: bool| {
        let store = changed(&made, |file| {
            file.unread = vec![Unread {
                out_of_date,
                ..unread(0xFFF2, None)
            }];
        });
        verify(&answer.evidence(), &store, true, NOW).unwrap()
    };
    assert_eq!(attested(false).unread.len(), 1);
    let found = attested(true);
    assert_eq!(found.unread, []);
    let device = &found.certificates.device;
    let store = changed(&made, |file| {
        file.unread = vec![Unread {
            out_of_date: true,
            ..unread(0xFFF2, Some(&device.issuer_key_id))
        }];
        file.revoked.push(Revoked {
            authority_key_id: device.issuer_key_id.clone(),
            issuer: device.issuer.clone(),
            serials: vec![device.serial.clone()],
        });
    });
    assert_eq!(
        answer.check(&store, true),
        Err(Refusal::Revoked(Certificate::Device))
    );
}

/// A device whose maker's list couldn't be read passes, naming the list;
/// another issuer's list says nothing of it; and a list with no issuer
/// named counts for its vendor's devices.
#[test]
fn a_device_an_unread_list_may_name_passes_and_says_so() {
    let made = Made::new(None);
    let answer = made.answer();
    let attested = |list: Option<Unread>| {
        let store = changed(&made, |file| file.unread = list.into_iter().collect());
        verify(&answer.evidence(), &store, true, NOW).unwrap()
    };
    let read = attested(None);
    assert_eq!(read.unread, []);
    let other = "00".repeat(20);
    // By either issuer of the chain, whatever vendor the list names.
    for issuer in [
        &read.certificates.device.issuer_key_id,
        &read.certificates.intermediate.issuer_key_id,
    ] {
        let found = attested(Some(unread(0xFFF3, Some(issuer))));
        assert_eq!(found.unread.len(), 1, "{issuer}");
        assert_eq!(found.unread[0].label, "Example list");
        assert_eq!(found.unread[0].why, "its list couldn't be read");
    }
    assert_eq!(attested(Some(unread(0xFFF2, Some(&other)))).unread, []);
    assert_eq!(attested(Some(unread(0xFFF2, None))).unread.len(), 1);
    assert_eq!(attested(Some(unread(0xFFF3, None))).unread, []);
}

/// What is kept of a device's certificates is enough for a later release's
/// list to name them; and a revocation Jadpo knows refuses the device
/// though its issuer's list couldn't be read, as does any other check.
#[test]
fn an_unread_list_lets_in_no_device_another_check_refuses() {
    let made = Made::new(None);
    let answer = made.answer();
    let kept = verify(&answer.evidence(), &made.store(), true, NOW)
        .unwrap()
        .certificates;
    // As it is kept with the device, and read back.
    let text = serde_json::to_string(&kept).unwrap();
    let kept: jadpo_matter::attestation::Certificates = serde_json::from_str(&text).unwrap();
    for (issued, which) in [
        (&kept.device, Certificate::Device),
        (&kept.intermediate, Certificate::Intermediate),
    ] {
        let store = changed(&made, |file| {
            file.revoked.push(Revoked {
                authority_key_id: issued.issuer_key_id.clone(),
                issuer: issued.issuer.clone(),
                serials: vec![issued.serial.clone()],
            });
            file.unread = vec![unread(0xFFF2, Some(&issued.issuer_key_id))];
        });
        assert_eq!(answer.check(&store, true), Err(Refusal::Revoked(which)));
    }
    let store = changed(&made, |file| {
        file.unread = vec![unread(0xFFF2, Some(&kept.device.issuer_key_id))];
    });
    assert_eq!(answer.check(&store, false), Err(Refusal::TestDevice));
    let expired = Made::new(Some((2021, 2025)));
    let store = changed(&expired, |file| file.unread = vec![unread(0xFFF2, None)]);
    assert_eq!(
        expired.answer().check(&store, true),
        Err(Refusal::Expired(Certificate::Intermediate))
    );
}

/// A paired device is asked about again by what was kept of it: a store
/// that has come to revoke either certificate says so, one whose list
/// couldn't be read that it isn't known, and one with a list only out of
/// date that it is clear.
#[test]
fn a_paired_device_is_asked_about_again_by_what_was_kept() {
    let made = Made::new(None);
    let kept = verify(&made.answer().evidence(), &made.store(), true, NOW)
        .unwrap()
        .certificates;
    assert_eq!(made.store().revocation(&kept), Some(Revocation::Clear));
    let revoking = |issued: &jadpo_matter::attestation::Issued| Revoked {
        authority_key_id: issued.issuer_key_id.clone(),
        issuer: issued.issuer.clone(),
        serials: vec![issued.serial.clone()],
    };
    for issued in [&kept.device, &kept.intermediate] {
        let list = unread(0xFFF2, Some(&issued.issuer_key_id));
        let store = changed(&made, |file| file.unread = vec![list.clone()]);
        assert_eq!(store.revocation(&kept), Some(Revocation::Unknown));
        let store = changed(&made, |file| {
            file.unread = vec![Unread {
                out_of_date: true,
                ..list.clone()
            }];
        });
        assert_eq!(store.revocation(&kept), Some(Revocation::Clear));
        let store = changed(&made, |file| {
            file.unread = vec![list.clone()];
            file.revoked.push(revoking(issued));
        });
        assert_eq!(store.revocation(&kept), Some(Revocation::Revoked));
        // In the production half too, whichever let the device in.
        let mut file: StoreFile =
            serde_json::from_str(include_str!("../src/trust/production.json")).unwrap();
        file.revoked.push(revoking(issued));
        let store = TrustStore {
            production: Authorities::from_file(&file).unwrap(),
            test: made.store().test,
        };
        assert_eq!(store.revocation(&kept), Some(Revocation::Revoked));
    }
    let mut broken = kept;
    broken.device.serial = "not hexadecimal".to_string();
    assert_eq!(made.store().revocation(&broken), None);
}

/// A store whose unread list names an issuer that isn't one doesn't read.
#[test]
fn an_unread_lists_issuer_must_read() {
    let mut file: StoreFile = serde_json::from_str(include_str!("../src/trust/test.json")).unwrap();
    file.unread = vec![unread(0xFFF1, Some("0102"))];
    assert!(Authorities::from_file(&file).is_err());
}

#[test]
fn a_challenge_signed_by_another_key_is_refused() {
    let store = shipped();
    // The FFF1 device's key signs for the FFF2 device's certificate.
    let answer = Answer::new(
        FFF2_DAC,
        FFF2_PAI,
        &device_key(FFF1_KEY),
        CD_FFF2_8001,
        (0xFFF2, 0x8001),
    );
    let refused = answer.check(&store, true).unwrap_err();
    assert_eq!(refused, Refusal::ChallengeSignature);
    assert_eq!(refused.reason(), "attestation");
    // The right key over another session's challenge.
    let answer = fff2();
    let mut evidence = answer.evidence();
    let other = [8u8; 16];
    evidence.challenge = &other;
    assert_eq!(
        verify(&evidence, &store, true, NOW),
        Err(Refusal::ChallengeSignature)
    );
    // The right key and challenge over another nonce than Jadpo sent.
    let mut evidence = answer.evidence();
    let other = [6u8; NONCE_LEN];
    evidence.nonce = &other;
    assert_eq!(verify(&evidence, &store, true, NOW), Err(Refusal::Nonce));
}

#[test]
fn a_certification_must_be_signed_by_a_key_in_the_store() {
    let store = shipped();
    let tampered = resigned(CD_FFF2_8001);
    let answer = Answer::new(
        FFF2_DAC,
        FFF2_PAI,
        &device_key(FFF2_KEY),
        &tampered,
        (0xFFF2, 0x8001),
    );
    assert_eq!(
        answer.check(&store, true),
        Err(Refusal::CertificationSignature)
    );
    // Signed by a key the store doesn't hold.
    let made = Made::new(None);
    let stranger = Made::new(None);
    let answer = made.answer_for(&stranger.declaration(0, 0xFFF2));
    assert_eq!(
        answer.check(&made.store(), true),
        Err(Refusal::UnknownCertificationKey)
    );
    // A test key may not sign an official certification.
    let official = made.answer_for(&made.declaration(2, 0xFFF2));
    assert_eq!(
        official.check(&made.store(), true),
        Err(Refusal::TestKeyOfficial)
    );
}

#[test]
fn a_certified_device_under_a_production_authority_is_production() {
    let made = Made::new(None);
    let store = made.production_store();
    let answer = made.answer_for(&made.declaration(2, 0xFFF2));
    assert_eq!(answer.check(&store, false), Ok(Attestation::Production));
    // Certified for development and test, it is a test device even so.
    let answer = made.answer_for(&made.declaration(0, 0xFFF2));
    assert_eq!(answer.check(&store, false), Err(Refusal::TestDevice));
    assert_eq!(answer.check(&store, true), Ok(Attestation::Test));
}

#[test]
fn an_authority_writing_null_signature_parameters_still_reads() {
    // NXP's root, which the CSA's ledger approves, writes the signature
    // algorithm's parameters as NULL (fixtures/dcl/README.md).
    let der = include_bytes!("fixtures/dcl/NXP-Matter-PAA-Cert.der");
    let cert = jadpo_matter::x509::Cert::read(der).expect("it reads");
    assert!(cert.self_signed());
    assert_eq!(
        cert.subject_text(),
        "SERIALNUMBER=63709330400001, O=NXP Semiconductors N.V., C=NL, CN=NXP Matter PAA"
    );
    // Parameters that aren't NULL, the same length: an empty OCTET STRING.
    let null = [
        0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02, 0x05, 0x00,
    ];
    let mut other = der.to_vec();
    let mut at = 0;
    while let Some(found) = other[at..].windows(null.len()).position(|w| w == null) {
        let end = at + found + null.len();
        other[end - 2] = 0x04;
        at = end;
    }
    assert_ne!(other, der.to_vec());
    assert!(jadpo_matter::x509::Cert::read(&other).is_none());
}

#[test]
fn a_vendor_id_written_as_a_printable_string_is_read() {
    // Some authorities write the Matter ids as PrintableStrings, which
    // rs-matter's profile reads too, so an authority's vendor is checked
    // whichever it is.
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "Jadpo Test PAA");
    for (oid, value) in [(VENDOR_ID, "FFF2"), (PRODUCT_ID, "8001")] {
        name.push(
            DnType::CustomDnType(oid.to_vec()),
            DnValue::PrintableString(value.try_into().unwrap()),
        );
    }
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
    let cert = params.self_signed(&key).unwrap();
    let read = jadpo_matter::x509::Cert::read(cert.der()).unwrap();
    assert_eq!(read.matter_ids(), (Some(0xFFF2), Some(0x8001)));
}

#[test]
fn a_device_certificate_whose_key_may_sign_certificates_is_refused() {
    // Matter's profile gives a device's key digital signatures only.
    let made = Made::with(
        (2021, 2099),
        vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyCertSign,
        ],
    );
    assert_eq!(
        made.answer().check(&made.store(), true),
        Err(Refusal::Unreadable(Certificate::Device))
    );
}

#[test]
fn a_device_no_trusted_authority_issued_is_refused() {
    let made = Made::new(None);
    assert_eq!(
        made.answer().check(&shipped(), true),
        Err(Refusal::UnknownAuthority)
    );
    // A certificate that isn't one in Matter's profile.
    let mut answer = fff2();
    answer.dac = FFF2_PAI.to_vec();
    assert_eq!(
        answer.check(&shipped(), true),
        Err(Refusal::Unreadable(Certificate::Device))
    );
}

#[test]
fn the_shipped_store_keeps_production_and_test_apart() {
    use rs_matter_cert::attest::cd_keys::{TEST_CD_KID, lookup_cd_signing_key};
    let store = shipped();
    // The CSA's five certification keys rs-matter knows are all in the
    // production half, read from the ledger, and its test key isn't.
    let production = store.production.certification_key_ids();
    let known = production
        .iter()
        .filter(|id| lookup_cd_signing_key(id).is_some())
        .count();
    assert_eq!(known, 5, "{production:?}");
    assert!(!production.iter().any(|id| *id == TEST_CD_KID));
    assert!(
        store
            .test
            .certification_key_ids()
            .iter()
            .any(|id| *id == TEST_CD_KID)
    );
    assert!(store.production.authority_count() > 50);
    assert_eq!(store.test.authority_count(), 3);
    // A store listing a test authority as production is refused: anyone
    // can sign with a test authority's key.
    let test = include_str!("../src/trust/test.json");
    assert!(TrustStore::read(test, test).is_err());
}

fn empty() -> Authorities {
    Authorities::from_file(&StoreFile {
        format: 1,
        source: String::new(),
        read_at: "2026-12-25T00:00:00Z".to_string(),
        authorities: Vec::new(),
        certification_keys: Vec::new(),
        revoked: Vec::new(),
        unread: Vec::new(),
    })
    .unwrap()
}

// --- chains of the tests' own -------------------------------------------

const VENDOR_ID: &[u64] = &[1, 3, 6, 1, 4, 1, 37244, 2, 1];
const PRODUCT_ID: &[u64] = &[1, 3, 6, 1, 4, 1, 37244, 2, 2];

fn name(common: &str, vendor: Option<&str>, product: Option<&str>) -> DistinguishedName {
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, common);
    if let Some(vendor) = vendor {
        name.push(
            DnType::CustomDnType(VENDOR_ID.to_vec()),
            DnValue::Utf8String(vendor.to_string()),
        );
    }
    if let Some(product) = product {
        name.push(
            DnType::CustomDnType(PRODUCT_ID.to_vec()),
            DnValue::Utf8String(product.to_string()),
        );
    }
    name
}

/// An authority, intermediate and device of the tests' own, vendor FFF2
/// product 8001, with a certification key of their own.
struct Made {
    authority: Vec<u8>,
    intermediate: Vec<u8>,
    dac: Vec<u8>,
    device: SigningKey,
    certification_cert: Vec<u8>,
    certification_key: SigningKey,
    certification_key_id: Vec<u8>,
}

impl Made {
    /// The chain, its intermediate valid from the start of the first
    /// year to the start of the second, or from 2021 to 2099.
    fn new(intermediate: Option<(i32, i32)>) -> Made {
        Made::with(
            intermediate.unwrap_or((2021, 2099)),
            vec![KeyUsagePurpose::DigitalSignature],
        )
    }

    /// The chain, its intermediate valid from the start of `from` to the
    /// start of `to`, the device's key usable for `usages`.
    fn with((from, to): (i32, i32), usages: Vec<KeyUsagePurpose>) -> Made {
        let authority_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
        let mut authority = CertificateParams::default();
        authority.distinguished_name = name("Jadpo Test PAA", None, None);
        authority.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
        authority.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        authority.not_before = date_time_ymd(2021, 1, 1);
        authority.not_after = date_time_ymd(2099, 1, 1);
        let authority_cert = authority.self_signed(&authority_key).unwrap();
        let authority_issuer = Issuer::new(authority, authority_key);

        let intermediate_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
        let mut intermediate = CertificateParams::default();
        intermediate.distinguished_name = name("Jadpo Test PAI", Some("FFF2"), None);
        intermediate.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        intermediate.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        intermediate.use_authority_key_identifier_extension = true;
        intermediate.not_before = date_time_ymd(from, 1, 1);
        intermediate.not_after = date_time_ymd(to, 1, 1);
        let intermediate_cert = intermediate
            .signed_by(&intermediate_key, &authority_issuer)
            .unwrap();
        let intermediate_issuer = Issuer::new(intermediate, intermediate_key);

        let device_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
        let mut device = CertificateParams::default();
        device.distinguished_name = name("Jadpo Test DAC", Some("FFF2"), Some("8001"));
        device.is_ca = IsCa::ExplicitNoCa;
        device.key_usages = usages;
        device.use_authority_key_identifier_extension = true;
        device.not_before = date_time_ymd(2021, 1, 1);
        device.not_after = date_time_ymd(2099, 1, 1);
        let device_cert = device
            .signed_by(&device_pair, &intermediate_issuer)
            .unwrap();
        let device_key = SigningKey::from_pkcs8_der(&device_pair.serialize_der()).unwrap();

        let certification_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
        let mut certification = CertificateParams::default();
        certification.distinguished_name = name("Jadpo Test CD Signing Authority", None, None);
        certification.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
        certification.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        certification.not_before = date_time_ymd(2021, 1, 1);
        certification.not_after = date_time_ymd(2099, 1, 1);
        let certification_cert = certification.self_signed(&certification_pair).unwrap();
        let certification_key =
            SigningKey::from_pkcs8_der(&certification_pair.serialize_der()).unwrap();
        let certification_key_id = jadpo_matter::x509::Cert::read(certification_cert.der())
            .unwrap()
            .subject_key_id()
            .unwrap();

        Made {
            authority: authority_cert.der().to_vec(),
            intermediate: intermediate_cert.der().to_vec(),
            dac: device_cert.der().to_vec(),
            device: device_key,
            certification_cert: certification_cert.der().to_vec(),
            certification_key,
            certification_key_id,
        }
    }

    /// A certification declaration of `certification_type`, for `vendor`
    /// product 8001, signed by this chain's certification key.
    fn declaration(&self, certification_type: u8, vendor: u16) -> Vec<u8> {
        let mut content = vec![0x15, 0x24, 0x00, 0x01, 0x25, 0x01];
        content.extend(vendor.to_le_bytes());
        content.extend([0x36, 0x02, 0x05, 0x01, 0x80, 0x18, 0x25, 0x03, 0x34, 0x12]);
        content.extend([0x2C, 0x04, 19]);
        content.extend(b"ZIG20141ZB330001-24");
        content.extend([0x24, 0x05, 0x00, 0x24, 0x06, 0x00, 0x25, 0x07, 0x76, 0x98]);
        content.extend([0x24, 0x08, certification_type, 0x18]);
        let signature: Signature = self.certification_key.sign(&content);
        cms(
            &content,
            &self.certification_key_id,
            signature.to_der().as_bytes(),
        )
    }

    /// The device's answer, for its own certification for development
    /// and test.
    fn answer(&self) -> Answer {
        self.answer_for(&self.declaration(0, 0xFFF2))
    }

    /// The device's answer, for `declaration`.
    fn answer_for(&self, declaration: &[u8]) -> Answer {
        Answer::new(
            &self.dac,
            &self.intermediate,
            &self.device,
            declaration,
            (0xFFF2, 0x8001),
        )
    }

    fn file(&self, base: &str) -> StoreFile {
        let mut file: StoreFile = serde_json::from_str(base).unwrap();
        let encode = |der: &[u8]| <base64ct::Base64 as base64ct::Encoding>::encode_string(der);
        file.authorities.push(Named {
            subject: "CN=Jadpo Test PAA".to_string(),
            certificate: encode(&self.authority),
        });
        file.certification_keys.push(Named {
            subject: "CN=Jadpo Test CD Signing Authority".to_string(),
            certificate: encode(&self.certification_cert),
        });
        file
    }

    /// The shipped store, this chain's authority and certification key
    /// among its test ones.
    fn store(&self) -> TrustStore {
        TrustStore {
            production: shipped().production,
            test: Authorities::from_file(&self.file(include_str!("../src/trust/test.json")))
                .unwrap(),
        }
    }

    /// A store whose production half holds this chain's authority and
    /// certification key, as the CSA's ledger would.
    fn production_store(&self) -> TrustStore {
        TrustStore {
            production: Authorities::from_file(
                &self.file(include_str!("../src/trust/production.json")),
            )
            .unwrap(),
            test: shipped().test,
        }
    }
}

/// DER's tag, length and `content`.
fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length = content.len();
    if length < 0x80 {
        out.push(length as u8);
    } else if length < 0x100 {
        out.extend([0x81, length as u8]);
    } else {
        out.extend([0x82, (length >> 8) as u8, length as u8]);
    }
    out.extend(content);
    out
}

/// A certification declaration's CMS signed data (Matter Core 6.3.1):
/// `content` signed by the key whose id is `key_id`, with `signature`.
fn cms(content: &[u8], key_id: &[u8], signature: &[u8]) -> Vec<u8> {
    const SIGNED_DATA: &[u8] = &[
        0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02,
    ];
    const DATA: &[u8] = &[
        0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01,
    ];
    const SHA256: &[u8] = &[
        0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
    ];
    const ECDSA_SHA256: &[u8] = &[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02];
    let version = [0x02, 0x01, 0x03];
    let digest = tlv(0x30, SHA256);
    let encapsulated = tlv(0x30, &[DATA, &tlv(0xA0, &tlv(0x04, content))].concat());
    let signer = tlv(
        0x30,
        &[
            &version[..],
            &tlv(0x80, key_id),
            &digest,
            &tlv(0x30, ECDSA_SHA256),
            &tlv(0x04, signature),
        ]
        .concat(),
    );
    let signed = tlv(
        0x30,
        &[
            &version[..],
            &tlv(0x31, &digest),
            &encapsulated,
            &tlv(0x31, &signer),
        ]
        .concat(),
    );
    tlv(0x30, &[SIGNED_DATA, &tlv(0xA0, &signed)].concat())
}

#[test]
fn a_declaration_the_tests_make_reads_as_the_csas_does() {
    // The CSA's own declaration's content, signed by its test key, parses
    // the way the tests' own one does.
    let parsed = rs_matter_cert::attest::cd::CmsSignedData::parse(CD_FFF2_8001).unwrap();
    let made = Made::new(None);
    let ours = made.declaration(0, 0xFFF2);
    let read = rs_matter_cert::attest::cd::CmsSignedData::parse(&ours).unwrap();
    assert_eq!(read.cd_content, parsed.cd_content);
    assert_eq!(read.signer_key_id, made.certification_key_id.as_slice());
}
