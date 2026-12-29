//! Making the trust store from a reading of the CSA's ledger (area 11,
//! "The trust store"; chunk MT2), offline, as the release step's second
//! half does: a revocation list is kept only when its signer chains to an
//! authority the ledger approves and its signature verifies, what can't be
//! read is named with why, and a revocation read before is kept whatever
//! the lists read now say.

use base64ct::{Base64, Encoding as _};
use jadpo_matter::dcl::{DclRead, Half, Point, make};
use jadpo_matter::trust_store::StoreFile;

const PAI: &[u8] = include_bytes!("fixtures/csa/Matter-Development-PAI-FFF1-noPID-Cert.der");
const CRL: &[u8] = include_bytes!("fixtures/csa/Matter-Development-PAI-FFF1-noPID-CRL.der");
const REVOKED: [&str; 3] = ["0AB042494323FE54", "19367D978EAC533A", "2569383D24BB36EA"];

fn test_half() -> StoreFile {
    serde_json::from_str(include_str!("../src/trust/test.json")).unwrap()
}

/// A reading with the test half's authorities and certification key and
/// one revocation point, the CSA's test intermediate's, serving `crl`.
fn read(crl: Option<&[u8]>, unread: Option<&str>) -> DclRead {
    let half = test_half();
    DclRead {
        source: "test".to_string(),
        read_at: "2026-12-25T00:00:00Z".to_string(),
        authorities: half
            .authorities
            .iter()
            .map(|a| a.certificate.clone())
            .collect(),
        certification_keys: half
            .certification_keys
            .iter()
            .map(|k| k.certificate.clone())
            .collect(),
        revocation_points: vec![Point {
            vendor_id: 0xFFF1,
            product_id: 0,
            label: "Matter-Development-PAI-FFF1-noPID".to_string(),
            is_paa: false,
            issuer_key_id: "63:54:0E:47:F6:4B:1C:38:D1:38:84:A4:62:D1:6C:19:5D:8F:FB:3C"
                .to_string(),
            signer: Base64::encode_string(PAI),
            delegator: None,
            url: "https://example.test/pai.crl".to_string(),
            revocation_type: 1,
            crl: crl.map(Base64::encode_string),
            unread: unread.map(str::to_string),
        }],
    }
}

fn serials(file: &StoreFile) -> Vec<String> {
    file.revoked
        .iter()
        .flat_map(|entry| entry.serials.clone())
        .collect()
}

#[test]
fn a_list_its_signer_signed_is_kept() {
    let made = make(&read(Some(CRL), None), Half::Test, None).unwrap();
    assert_eq!(serials(&made.file), REVOKED);
    assert_eq!(made.file.unread, []);
    assert_eq!(made.file.authorities.len(), 3);
    assert_eq!(made.file.certification_keys.len(), 1);
    // The test half's certification key signs itself, which no production
    // key may: the production half takes only the CSA's authority's.
    assert!(make(&read(Some(CRL), None), Half::Production, None).is_err());
}

#[test]
fn a_list_whose_signature_doesnt_verify_is_left_out() {
    let mut tampered = CRL.to_vec();
    *tampered.last_mut().unwrap() ^= 0x01;
    let made = make(&read(Some(&tampered), None), Half::Test, None).unwrap();
    assert_eq!(serials(&made.file), Vec::<String>::new());
    assert_eq!(made.file.unread.len(), 1);
    assert_eq!(
        made.file.unread[0].why,
        "its list's signature doesn't verify with its signer's key"
    );
}

#[test]
fn a_signer_no_approved_authority_issued_is_left_out() {
    let mut reading = read(Some(CRL), None);
    // Only the authority that didn't issue the intermediate.
    reading.authorities.retain(|der| {
        let der = Base64::decode_vec(der).unwrap();
        jadpo_matter::x509::Cert::read(&der).unwrap().subject_text() == "CN=Matter Development PAA"
    });
    let made = make(&reading, Half::Test, None).unwrap();
    assert_eq!(serials(&made.file), Vec::<String>::new());
    assert_eq!(
        made.file.unread[0].why,
        "its signer doesn't chain to an authority the DCL approves"
    );
}

#[test]
fn a_revocation_read_before_is_kept_while_its_list_cant_be_read() {
    let before = make(&read(Some(CRL), None), Half::Test, None).unwrap().file;
    let made = make(&read(None, Some("timed out")), Half::Test, Some(&before)).unwrap();
    assert_eq!(serials(&made.file), REVOKED);
    assert_eq!(
        made.file.unread[0].why,
        "its list couldn't be read: timed out"
    );
    // With the issuer whose certificates it would revoke.
    assert_eq!(
        made.file.unread[0].issuer_key_id.as_deref(),
        Some("63540E47F64B1C38D13884A462D16C195D8FFB3C")
    );
    assert!(!made.file.unread[0].out_of_date);
    // Without the previous store there is nothing to keep.
    let made = make(&read(None, Some("timed out")), Half::Test, None).unwrap();
    assert_eq!(serials(&made.file), Vec::<String>::new());
}

/// Whoever serves a list can serve an older one, whose signature still
/// verifies, and so bring a revoked certificate back.
#[test]
fn a_revocation_stays_one_when_an_older_list_is_served() {
    let mut before = make(&read(Some(CRL), None), Half::Test, None).unwrap().file;
    before.revoked[0].serials.push("7B".to_string());
    let made = make(&read(Some(CRL), None), Half::Test, Some(&before)).unwrap();
    let mut kept = REVOKED.map(str::to_string).to_vec();
    kept.push("7B".to_string());
    kept.sort();
    let mut now = serials(&made.file);
    now.sort();
    assert_eq!(now, kept);
    assert_eq!(made.file.unread, []);
}

/// What an out-of-date list revokes is still revoked, and the store says
/// that later revocations may be missing.
#[test]
fn a_list_past_its_replacement_is_kept_and_named() {
    let mut reading = read(Some(CRL), None);
    reading.read_at = "2125-01-01T00:00:00Z".to_string();
    let made = make(&reading, Half::Test, None).unwrap();
    assert_eq!(serials(&made.file), REVOKED);
    assert_eq!(made.file.unread.len(), 1);
    assert!(
        made.file.unread[0]
            .why
            .starts_with("its list is out of date"),
        "{}",
        made.file.unread[0].why
    );
    assert!(made.file.unread[0].out_of_date);
}

#[test]
fn a_point_naming_another_vendor_is_left_out() {
    let mut reading = read(Some(CRL), None);
    reading.revocation_points[0].vendor_id = 0xFFF2;
    let made = make(&reading, Half::Test, None).unwrap();
    assert_eq!(
        made.file.unread[0].why,
        "its signer's vendor isn't the point's"
    );
}
