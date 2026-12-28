//! A fabric as `jadpo matter fabric new` makes it (area 11, "Making a
//! fabric" and "Keys and secrets"; chunk MT1), read by a second
//! implementation of Matter's certificate format, phunapps/matter-rust's
//! `matter-cert`, which shares no code with rs-matter's generator: the
//! root, intermediate and operational certificates parse, form one chain
//! to the root at the time they were made and every time after, and carry
//! the roles and ids Matter's operational PKI requires. The setting holds
//! no root key, the root key's file is its owner's alone and never
//! replaced, and a setting whose certificates, signatures or keys were
//! changed is refused, naming what without showing any of it. A rotated
//! fabric (chunk MT11) keeps all a device knows it by, and its new
//! certificates and its old ones form chains to the one root.

use base64ct::{Base64UrlUnpadded, Encoding as _};
use jadpo_matter::fabric::{JADPO_NODE_ID, MATTER_EPOCH_UNIX, SETTING_PREFIX, TEST_VENDOR_ID};
use jadpo_matter::{Fabric, FabricError, RootKey, RootKeyError, new_fabric};
use matter_cert::{
    CertificateChain, KeyUsage, MatterCertificate, MatterTime, TrustAnchor, TrustedRoots,
};

/// 2026-12-25T00:00:00Z.
const NOW: u64 = 1_798_156_800;

fn made() -> (Fabric, RootKey) {
    new_fabric(TEST_VENDOR_ID, NOW).expect("a fabric")
}

fn parsed(tlv: &[u8]) -> MatterCertificate {
    MatterCertificate::from_tlv(tlv).expect("the independent parser reads it")
}

/// The setting's bytes, after its prefix.
fn setting_bytes(fabric: &Fabric) -> Vec<u8> {
    let text = fabric.to_setting();
    let encoded = text.strip_prefix(SETTING_PREFIX).expect("the prefix");
    Base64UrlUnpadded::decode_vec(encoded).expect("Base64url")
}

fn setting_of(bytes: &[u8]) -> String {
    format!(
        "{SETTING_PREFIX}{}",
        Base64UrlUnpadded::encode_string(bytes)
    )
}

/// The root key's 32 bytes, read from its PEM by p256.
fn root_bytes(root: &RootKey) -> [u8; 32] {
    use p256::pkcs8::DecodePrivateKey as _;
    let pem = root.to_pem().expect("a PEM");
    let key = p256::SecretKey::from_pkcs8_pem(&pem).expect("PKCS #8");
    key.to_bytes().into()
}

#[test]
fn the_three_certificates_form_one_chain_an_independent_parser_accepts() {
    let (fabric, _) = made();
    let root = parsed(fabric.root_certificate());
    let icac = parsed(fabric.intermediate_certificate());
    let noc = parsed(fabric.operational_certificate());
    let mut roots = TrustedRoots::new();
    roots.add(TrustAnchor::from_root_cert(&root));
    let chain = [noc.clone(), icac.clone()];
    for at in [NOW, NOW + 10 * 365 * 24 * 60 * 60, NOW + 60] {
        CertificateChain::new(&chain)
            .validate(&roots, MatterTime::from_unix_secs(at))
            .unwrap_or_else(|error| panic!("the chain validates at {at}: {error:?}"));
    }
    // The root signs itself.
    root.verify_signed_by(root.public_key())
        .expect("the root is self-signed");
    // Roles and ids, as Matter's operational PKI requires (Matter Core
    // 6.5.5): the root and intermediate are authorities, the operational
    // certificate isn't, and all three name the one fabric.
    let fabric_id = fabric.fabric_id();
    assert_ne!(fabric_id, 0);
    for cert in [&root, &icac, &noc] {
        assert_eq!(cert.subject().fabric_id(), Some(fabric_id));
        assert_eq!(cert.not_after(), MatterTime::NO_EXPIRY, "no end date");
        assert!(
            cert.not_before() <= MatterTime::from_unix_secs(NOW),
            "valid when made"
        );
    }
    assert!(root.subject().rcac_id().is_some());
    assert_eq!(root.issuer(), root.subject());
    assert!(icac.subject().icac_id().is_some());
    assert_eq!(icac.issuer(), root.subject());
    assert_eq!(noc.issuer(), icac.subject());
    assert_eq!(noc.subject().node_id(), Some(JADPO_NODE_ID));
    assert_eq!(fabric.node_id(), JADPO_NODE_ID);
    for authority in [&root, &icac] {
        let constraints = authority
            .extensions()
            .basic_constraints
            .as_ref()
            .expect("basic constraints");
        assert!(constraints.is_ca);
        assert!(
            authority
                .extensions()
                .key_usage
                .is_some_and(|usage| usage.contains(KeyUsage::KEY_CERT_SIGN))
        );
    }
    assert!(
        !noc.extensions()
            .basic_constraints
            .as_ref()
            .is_some_and(|constraints| constraints.is_ca)
    );
    assert!(
        noc.extensions()
            .key_usage
            .is_some_and(|usage| usage.contains(KeyUsage::DIGITAL_SIGNATURE))
    );
    // A node's certificate is for both ends of a session: serverAuth (1)
    // and clientAuth (2), Matter's own numbering of RFC 5280's purposes.
    let purposes = noc
        .extensions()
        .extended_key_usage
        .clone()
        .expect("extended key usage");
    assert!(
        purposes.contains(&1) && purposes.contains(&2),
        "{purposes:?}"
    );
}

#[test]
fn the_root_certificates_x509_form_is_the_one_the_independent_parser_writes() {
    let (fabric, _) = made();
    let root = parsed(fabric.root_certificate());
    let der = fabric.root_x509().expect("its DER");
    let tbs = root.to_x509_tbs_der().expect("the parser's TBS");
    // The whole certificate is SEQUENCE { tbs, algorithm, signature }:
    // its to-be-signed part, as both implementations write it, comes
    // straight after the outer header.
    let header = if der[1] & 0x80 == 0 {
        2
    } else {
        2 + usize::from(der[1] & 0x7f)
    };
    assert_eq!(der[0], 0x30);
    assert_eq!(&der[header..header + tbs.len()], tbs.as_slice());
    let summary = fabric.summary();
    assert_eq!(summary.root_fingerprint.len(), 64);
    assert_eq!(summary.fabric_id, format!("{:016X}", fabric.fabric_id()));
    assert_eq!(summary.vendor_id, TEST_VENDOR_ID);
}

#[test]
fn the_setting_holds_no_root_key() {
    let (fabric, root) = made();
    let bytes = setting_bytes(&fabric);
    let key = root_bytes(&root);
    assert!(
        !bytes.windows(key.len()).any(|window| window == key),
        "the root key's bytes are nowhere in the setting"
    );
    // Nor is its public half used for anything but the root certificate:
    // the root's key isn't the intermediate's or Jadpo's.
    let public = p256::SecretKey::from_slice(&key)
        .expect("a key")
        .public_key();
    let point = p256::Sec1Point::from(public);
    let root_cert = parsed(fabric.root_certificate());
    assert_eq!(root_cert.public_key().as_bytes(), point.as_bytes());
    for other in [
        fabric.intermediate_certificate(),
        fabric.operational_certificate(),
    ] {
        assert_ne!(parsed(other).public_key().as_bytes(), point.as_bytes());
    }
    assert!(root.is_root_of(&fabric));
    // The PEM is a private key's alone.
    let pem = root.to_pem().expect("a PEM");
    assert!(pem.starts_with("-----BEGIN PRIVATE KEY-----\n"));
    assert!(
        !fabric
            .to_setting()
            .contains(pem.lines().nth(1).unwrap_or("-"))
    );
}

#[test]
fn two_fabrics_share_nothing() {
    let (one, one_root) = made();
    let (two, two_root) = made();
    assert_ne!(one.fabric_id(), two.fabric_id());
    assert_ne!(
        one.summary().root_fingerprint,
        two.summary().root_fingerprint
    );
    assert_ne!(root_bytes(&one_root), root_bytes(&two_root));
    assert!(!one_root.is_root_of(&two));
    assert_ne!(*one.to_setting(), *two.to_setting());
}

#[test]
fn a_vendor_id_given_is_kept() {
    let (fabric, _) = new_fabric(0x1349, NOW).expect("a fabric");
    let read = Fabric::from_setting(&fabric.to_setting(), NOW).expect("it reads");
    assert_eq!(read.vendor_id(), 0x1349);
}

/// The places in the setting's bytes, as `Fabric::to_setting` writes them.
const IPK: usize = 1 + 8 + 2 + 8;
const ICAC_KEY: usize = IPK + 16;
const NOC_KEY: usize = ICAC_KEY + 32;
const ROOT_CERT: usize = NOC_KEY + 32;

/// The certificates' places: each one's start and length.
fn certificates(bytes: &[u8]) -> [(usize, usize); 3] {
    let mut at = ROOT_CERT;
    let mut out = [(0, 0); 3];
    for slot in &mut out {
        let length = usize::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]));
        *slot = (at + 2, length);
        at += 2 + length;
    }
    out
}

fn refused(bytes: &[u8]) -> FabricError {
    Fabric::from_setting(&setting_of(bytes), NOW).expect_err("refused")
}

#[test]
fn a_changed_signature_breaks_the_chain() {
    let (fabric, _) = made();
    let bytes = setting_bytes(&fabric);
    for (which, (start, length)) in certificates(&bytes).into_iter().enumerate() {
        // A certificate's signature is its last field, 64 bytes before the
        // structure's end marker.
        let mut changed = bytes.clone();
        changed[start + length - 10] ^= 0x01;
        let error = refused(&changed);
        assert!(
            matches!(error, FabricError::Chain(_) | FabricError::Certificate(_)),
            "certificate {which}: {error:?}"
        );
    }
}

#[test]
fn a_key_that_isnt_its_certificates_is_refused() {
    let (fabric, _) = made();
    let (other, _) = made();
    let bytes = setting_bytes(&fabric);
    let theirs = setting_bytes(&other);
    for (at, what) in [(ICAC_KEY, "intermediate"), (NOC_KEY, "Jadpo's own")] {
        let mut changed = bytes.clone();
        changed[at..at + 32].copy_from_slice(&theirs[at..at + 32]);
        let error = refused(&changed);
        assert!(matches!(error, FabricError::KeyMismatch(_)), "{error:?}");
        assert!(error.to_string().contains(what), "{error}");
    }
}

#[test]
fn certificates_from_another_fabric_are_refused() {
    let (fabric, _) = made();
    let (other, _) = made();
    let bytes = setting_bytes(&fabric);
    let theirs = setting_bytes(&other);
    // Their root in place of ours: the intermediate isn't its child.
    let ours = certificates(&bytes);
    let mine = certificates(&theirs);
    let mut changed = bytes[..ROOT_CERT].to_vec();
    changed.extend_from_slice(&theirs[mine[0].0 - 2..mine[0].0 + mine[0].1]);
    changed.extend_from_slice(&bytes[ours[1].0 - 2..]);
    let error = refused(&changed);
    assert!(
        matches!(error, FabricError::Chain(_) | FabricError::Certificate(_)),
        "{error:?}"
    );
    // The fabric's id changed: the certificates don't name it.
    let mut renamed = bytes.clone();
    renamed[1] ^= 0x80;
    assert!(matches!(refused(&renamed), FabricError::Chain(_)));
}

#[test]
fn a_setting_that_isnt_one_is_refused_without_showing_it() {
    let (fabric, _) = made();
    let text = fabric.to_setting();
    assert_eq!(
        Fabric::from_setting("not a fabric", NOW).expect_err("refused"),
        FabricError::NotAFabric
    );
    let later = text.replacen(":1:", ":2:", 1);
    assert_eq!(
        Fabric::from_setting(&later, NOW).expect_err("refused"),
        FabricError::Version(2)
    );
    let short = &text[..text.len() - 40];
    let error = Fabric::from_setting(short, NOW).expect_err("refused");
    assert!(matches!(error, FabricError::Malformed(_)), "{error:?}");
    let mut longer = setting_bytes(&fabric);
    longer.push(0);
    assert!(matches!(refused(&longer), FabricError::Malformed(_)));
    let mut zero_ipk = setting_bytes(&fabric);
    zero_ipk[IPK..IPK + 16].fill(0);
    assert!(matches!(refused(&zero_ipk), FabricError::Malformed(_)));
    // No error shows any of the setting's text.
    let encoded = text.strip_prefix(SETTING_PREFIX).unwrap_or_default();
    for error in [
        Fabric::from_setting(short, NOW).expect_err("refused"),
        refused(&longer),
        refused(&zero_ipk),
    ] {
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains(&encoded[..12]), "{shown}");
    }
}

#[test]
fn a_fabric_made_before_the_matter_epoch_is_still_valid_from_its_start() {
    // A clock at the Unix epoch: the certificates start a second after
    // Matter's, never at 0, which Matter's X.509 form reads as no date.
    let (fabric, _) = new_fabric(TEST_VENDOR_ID, 0).expect("a fabric");
    let root = parsed(fabric.root_certificate());
    assert_eq!(
        root.not_before(),
        MatterTime::from_unix_secs(MATTER_EPOCH_UNIX + 1)
    );
}

#[test]
fn the_root_key_file_is_its_owners_alone_and_never_replaced() {
    let (fabric, root) = made();
    let folder = std::env::temp_dir().join(format!(
        "jadpo-matter-root-{}-{}",
        std::process::id(),
        fabric.summary().fabric_id
    ));
    std::fs::create_dir_all(&folder).expect("a folder");
    let path = folder.join("home-fabric-root.pem");
    root.write_new(&path).expect("written");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path)
            .expect("there")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    }
    let written = std::fs::read_to_string(&path).expect("read");
    let read = RootKey::from_pem(&written).expect("the same key");
    assert!(read.is_root_of(&fabric));
    // A second key is never written over the first.
    let (_, other) = made();
    assert_eq!(other.write_new(&path), Err(RootKeyError::Exists));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), written);
    std::fs::remove_dir_all(&folder).expect("cleaned up");
}

/// The chain a session shows for `fabric`, to the root `device` was given.
fn trusted_by(device: &Fabric, fabric: &Fabric, at: u64) -> Result<(), matter_cert::Error> {
    let mut roots = TrustedRoots::new();
    roots.add(TrustAnchor::from_root_cert(&parsed(
        device.root_certificate(),
    )));
    CertificateChain::new(&[
        parsed(fabric.operational_certificate()),
        parsed(fabric.intermediate_certificate()),
    ])
    .validate(&roots, MatterTime::from_unix_secs(at))
}

/// What a device was given at pairing stays as it was, so nothing has to
/// reach it; everything the setting signs with is new.
#[test]
fn a_rotated_fabric_keeps_what_devices_know_and_changes_every_key_it_signs_with() {
    let (before, root) = made();
    let later = NOW + 40 * 24 * 60 * 60;
    let after = before.rotated(&root, later).expect("rotated");
    let (old, new) = (setting_bytes(&before), setting_bytes(&after));
    // Version, fabric id, vendor, node id and group key.
    assert_eq!(old[..ICAC_KEY], new[..ICAC_KEY]);
    assert_eq!(before.root_certificate(), after.root_certificate());
    assert_eq!(before.summary(), after.summary());
    assert_ne!(old[ICAC_KEY..NOC_KEY], new[ICAC_KEY..NOC_KEY]);
    assert_ne!(old[NOC_KEY..ROOT_CERT], new[NOC_KEY..ROOT_CERT]);
    let ids = |fabric: &Fabric| {
        let icac = parsed(fabric.intermediate_certificate());
        let noc = parsed(fabric.operational_certificate());
        (
            icac.subject().icac_id().expect("an intermediate"),
            icac.public_key().as_bytes().to_vec(),
            noc.public_key().as_bytes().to_vec(),
            noc.subject().node_id(),
        )
    };
    let (old_id, old_icac, old_noc, old_node) = ids(&before);
    let (new_id, new_icac, new_noc, new_node) = ids(&after);
    assert_ne!(old_id, new_id);
    assert_ne!(old_icac, new_icac);
    assert_ne!(old_noc, new_noc);
    assert_eq!(
        (old_node, new_node),
        (Some(JADPO_NODE_ID), Some(JADPO_NODE_ID))
    );
    // The root key is in neither.
    let key = root_bytes(&root);
    assert!(!new.windows(key.len()).any(|window| window == key));
    // And it reads back as any setting does.
    let read = Fabric::from_setting(&after.to_setting(), later).expect("it reads back");
    assert_eq!(*read.to_setting(), *after.to_setting());
}

/// A rotation stopped anywhere leaves one setting or the other, on one
/// server or on each of two: a device answers whichever chain it is shown,
/// before the rotation, after it, after another, and after going back.
#[test]
fn a_device_trusts_the_old_the_new_and_every_later_certificate() {
    let (first, root) = made();
    let second = first.rotated(&root, NOW + 60).expect("rotated");
    let third = second.rotated(&root, NOW + 120).expect("rotated again");
    for device in [&first, &second, &third] {
        for shown in [&first, &second, &third] {
            for at in [NOW, NOW + 60, NOW + 20 * 365 * 24 * 60 * 60] {
                trusted_by(device, shown, at).expect("one root");
            }
        }
    }
    let (stranger, _) = made();
    trusted_by(&stranger, &second, NOW).expect_err("another fabric's root");
}

/// Rotated on a machine whose clock is years ahead, the certificates are
/// still valid to a device whose clock is right.
#[test]
fn rotated_certificates_are_valid_from_when_the_root_is() {
    let (before, root) = made();
    let ahead = NOW + 10 * 365 * 24 * 60 * 60;
    let after = before.rotated(&root, ahead).expect("rotated");
    let from = parsed(before.root_certificate()).not_before();
    for certificate in [
        after.intermediate_certificate(),
        after.operational_certificate(),
    ] {
        assert_eq!(parsed(certificate).not_before(), from);
        assert_eq!(parsed(certificate).not_after(), MatterTime::NO_EXPIRY);
    }
    trusted_by(&before, &after, NOW).expect("valid at once");
}

#[test]
fn another_fabrics_root_key_rotates_nothing() {
    let (fabric, _) = made();
    let (_, other) = made();
    let error = fabric.rotated(&other, NOW).expect_err("refused");
    assert!(matches!(error, FabricError::KeyMismatch(_)), "{error:?}");
    assert!(error.to_string().contains("root key"), "{error}");
}

#[test]
fn a_root_key_file_is_read_within_bounds() {
    let (fabric, root) = made();
    let folder = std::env::temp_dir().join(format!(
        "jadpo-matter-read-{}-{}",
        std::process::id(),
        fabric.summary().fabric_id
    ));
    std::fs::create_dir_all(&folder).expect("a folder");
    let path = folder.join("root.pem");
    root.write_new(&path).expect("written");
    assert!(RootKey::read(&path).expect("it reads").is_root_of(&fabric));
    assert_eq!(
        RootKey::read(&folder.join("none.pem")).map(|_| ()),
        Err(RootKeyError::Read(std::io::ErrorKind::NotFound))
    );
    // A folder, something else, bytes that aren't text, and a file that
    // goes on: none of them a key.
    assert_eq!(
        RootKey::read(&folder).map(|_| ()),
        Err(RootKeyError::Encoding)
    );
    for (name, bytes) in [
        ("other", b"not a key".to_vec()),
        ("bytes", vec![0xFF; 64]),
        ("long", {
            let mut long = root.to_pem().expect("a PEM").as_bytes().to_vec();
            long.resize(1 << 20, b'\n');
            long
        }),
    ] {
        let path = folder.join(name);
        std::fs::write(&path, bytes).expect("written");
        assert_eq!(
            RootKey::read(&path).map(|_| ()),
            Err(RootKeyError::Encoding),
            "{name}"
        );
    }
    std::fs::remove_dir_all(&folder).expect("cleaned up");
}
