//! Making a half of the trust store from a reading of the CSA's ledger
//! (area 11, "The trust store"; chunk MT2), as a release does.
//!
//! `tools/release/matter_trust_store.py` reads the ledger, the CSA's
//! Distributed Compliance Ledger, over the network: every approved root
//! of device attestation, the certification keys the CSA's certification
//! authority issued, and every revocation point with the revocation list
//! its address serves. [`make`] then checks all of it here, offline, and
//! writes what passed as a [`StoreFile`]:
//!
//! - **Authorities**: each root that keeps to Matter's profile for an
//!   authority and signed itself.
//! - **Certification keys**: each certificate the CSA's certification
//!   authority (an authority with the CSA's vendor id, `0xC5A0`) issued
//!   and signed, or, in the test half, each one that signed itself.
//! - **Revocations**, by the algorithm of Matter Core 6.2.4.1: a point's
//!   signer, and its delegator when it has one, chain to an authority
//!   above, with the vendor and product ids the point names; its list
//!   names the signer's key id and name and is signed by the signer's key
//!   (a check the CSA's own tool leaves to do); a list among several of
//!   its issuer's names its own address; and each serial number is kept
//!   under the authority the point names, skipping an entry that names
//!   another issuer.
//!
//! A point whose list couldn't be read, or failed a check, is named in the
//! store's `unread` with why and its issuer's key id. So is one whose list was to be replaced by
//! the time it was read: its own serial numbers are kept, but later ones may
//! be missing. Every serial number the previous store held is kept, whatever
//! the lists read now say, since a revocation stays one and an older list
//! still carries its signer's signature; to withdraw one, take it out of the
//! store's file.

use std::collections::{BTreeMap, BTreeSet};

use base64ct::{Base64, Encoding as _};
use serde::{Deserialize, Serialize};

use crate::trust_store::{
    FORMAT, Named, Revocations, Revoked, StoreError, StoreFile, Unread, authority,
    certification_key, unix_time,
};
use crate::x509::{Cert, Crl, KEY_ID_LEN, hex, unhex};

/// The CSA's own vendor id, which its certification authority carries.
pub const CSA_VENDOR_ID: u16 = 0xC5A0;

/// A revocation point whose type is a revocation list (the ledger's
/// `revocationType` 1).
const CRL_TYPE: u32 = 1;

/// What the release tool read, each certificate and list its DER in
/// Base64.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DclRead {
    pub source: String,
    /// When, as `YYYY-MM-DDTHH:MM:SSZ`.
    pub read_at: String,
    pub authorities: Vec<String>,
    pub certification_keys: Vec<String>,
    pub revocation_points: Vec<Point>,
}

/// One revocation point, as the ledger lists it, with its list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub vendor_id: u16,
    #[serde(default)]
    pub product_id: u16,
    pub label: String,
    pub is_paa: bool,
    /// The subject key id of the issuer whose certificates it revokes,
    /// hexadecimal, with or without colons.
    pub issuer_key_id: String,
    /// The certificate of the key that signs the list.
    pub signer: String,
    /// The certificate that issued the signer's, when the authority
    /// delegated signing.
    #[serde(default)]
    pub delegator: Option<String>,
    pub url: String,
    pub revocation_type: u32,
    /// The list its address served.
    #[serde(default)]
    pub crl: Option<String>,
    /// Why the list couldn't be read, when it couldn't.
    #[serde(default)]
    pub unread: Option<String>,
}

/// Which half of the store is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// From the CSA's ledger: certification keys are the CSA's
    /// certification authority's.
    Production,
    /// From the CSA's published test credentials: certification keys sign
    /// themselves.
    Test,
}

/// A half made, and what was left out of it, for the person releasing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub file: StoreFile,
    /// Each certificate left out, with why.
    pub left_out: Vec<String>,
}

/// The half `read` makes, keeping everything `previous` revoked.
pub fn make(read: &DclRead, half: Half, previous: Option<&StoreFile>) -> Result<Made, StoreError> {
    let Some(read_at) = unix_time(&read.read_at) else {
        return Err(StoreError(format!(
            "`{}` isn't a time the DCL was read at",
            read.read_at
        )));
    };
    let mut left_out = Vec::new();

    // The authorities.
    let mut seen = BTreeSet::new();
    let mut roots = Vec::new();
    for encoded in &read.authorities {
        let Ok(der) = Base64::decode_vec(encoded) else {
            left_out.push("a root that isn't Base64".to_string());
            continue;
        };
        if !seen.insert(der.clone()) {
            continue;
        }
        match authority(&der) {
            Some(found) => roots.push(found),
            None => left_out.push(format!(
                "root `{}`: not an authority in Matter's profile that signed itself",
                subject_of(&der)
            )),
        }
    }
    if roots.is_empty() {
        return Err(StoreError(
            "the DCL gave no authority that reads".to_string(),
        ));
    }
    roots.sort_by(|a, b| (&a.name, &a.der).cmp(&(&b.name, &b.der)));

    // The certification keys.
    let mut keys = BTreeMap::new();
    for encoded in &read.certification_keys {
        let Ok(der) = Base64::decode_vec(encoded) else {
            left_out.push("a certification key that isn't Base64".to_string());
            continue;
        };
        let issued = Cert::read(&der).is_some_and(|cert| match half {
            Half::Production => roots.iter().any(|root| {
                root.vendor_id == Some(CSA_VENDOR_ID)
                    && Cert::read(&root.der).is_some_and(|issuer| cert.issued_by(&issuer))
            }),
            Half::Test => cert.self_signed(),
        });
        match (issued, certification_key(&der)) {
            (true, Some((key_id, _))) => {
                keys.insert(
                    key_id,
                    Named {
                        subject: subject_of(&der),
                        certificate: Base64::encode_string(&der),
                    },
                );
            }
            _ => left_out.push(format!(
                "certification key `{}`: not issued by the CSA's certification authority",
                subject_of(&der)
            )),
        }
    }
    if half == Half::Production && keys.is_empty() {
        let mut said = "the DCL gave no certification key the CSA's certification authority issued"
            .to_string();
        for left in &left_out {
            said.push_str("; ");
            said.push_str(left);
        }
        return Err(StoreError(said));
    }

    // The revocations.
    let mut revoked: Revocations = BTreeMap::new();
    let mut unread = Vec::new();
    for point in &read.revocation_points {
        let (why, out_of_date) = match revocations(point, &roots, &read.revocation_points) {
            Ok(list) => {
                revoked
                    .entry((list.authority_key_id, list.authority_name))
                    .or_default()
                    .extend(list.serials);
                if list.next_update.is_none_or(|next| next >= read_at) {
                    continue;
                }
                let why = "its list is out of date: a later one was due before it was read, so what was revoked since may be missing";
                (why.to_string(), true)
            }
            Err(why) => (why, false),
        };
        unread.push(Unread {
            vendor_id: point.vendor_id,
            label: point.label.clone(),
            url: point.url.clone(),
            why,
            issuer_key_id: key_id(&point.issuer_key_id)
                .filter(|id| id.len() == KEY_ID_LEN)
                .map(|id| hex(&id)),
            out_of_date,
        });
    }
    for entry in previous
        .map(|file| file.revoked.as_slice())
        .unwrap_or_default()
    {
        let (Some(key_id), Ok(issuer)) = (
            key_id(&entry.authority_key_id),
            Base64::decode_vec(&entry.issuer),
        ) else {
            continue;
        };
        let serials = revoked.entry((key_id, issuer)).or_default();
        serials.extend(entry.serials.iter().filter_map(|serial| unhex(serial)));
    }
    unread.sort();

    let file = StoreFile {
        format: FORMAT,
        source: read.source.clone(),
        read_at: read.read_at.clone(),
        authorities: roots
            .iter()
            .map(|root| Named {
                subject: root.name.clone(),
                certificate: Base64::encode_string(&root.der),
            })
            .collect(),
        certification_keys: keys.into_values().collect(),
        revoked: revoked
            .into_iter()
            .filter(|(_, serials)| !serials.is_empty())
            .map(|((key_id, issuer), serials)| Revoked {
                authority_key_id: hex(&key_id),
                issuer: Base64::encode_string(&issuer),
                serials: serials.iter().map(|serial| hex(serial)).collect(),
            })
            .collect(),
        unread,
    };
    Ok(Made { file, left_out })
}

/// A key id written in hexadecimal, with or without colons.
fn key_id(text: &str) -> Option<Vec<u8>> {
    unhex(&text.replace(':', ""))
}

fn subject_of(der: &[u8]) -> String {
    Cert::read(der).map_or_else(
        || "a certificate that doesn't read".to_string(),
        |cert| cert.subject_text(),
    )
}

/// What a point's list says.
struct List {
    /// The authority whose certificates it revokes.
    authority_key_id: Vec<u8>,
    authority_name: Vec<u8>,
    serials: Vec<Vec<u8>>,
    /// By when a later one replaces it, in seconds since 1970, when it says.
    next_update: Option<u64>,
}

/// What `point`'s list says, or why it is left out.
fn revocations(
    point: &Point,
    roots: &[crate::trust_store::Authority],
    points: &[Point],
) -> Result<List, String> {
    if point.revocation_type != CRL_TYPE {
        return Err("not a revocation list".to_string());
    }
    let signer_der = Base64::decode_vec(&point.signer)
        .map_err(|_| "its signer's certificate isn't Base64".to_string())?;
    let signer = Cert::read(&signer_der)
        .ok_or_else(|| "its signer's certificate doesn't read".to_string())?;
    let delegator_der = match point.delegator.as_deref().filter(|text| !text.is_empty()) {
        Some(text) => Some(
            Base64::decode_vec(text)
                .map_err(|_| "its delegator's certificate isn't Base64".to_string())?,
        ),
        None => None,
    };
    let delegator = match &delegator_der {
        Some(der) => Some(
            Cert::read(der)
                .ok_or_else(|| "its delegator's certificate doesn't read".to_string())?,
        ),
        None => None,
    };

    // The vendor and product ids the point names are its signer's, or its
    // delegator's.
    let (signer_vendor, signer_product) = signer.matter_ids();
    if point.is_paa {
        if signer_vendor.is_some_and(|vendor| vendor != point.vendor_id) {
            return Err("its signer's vendor isn't the point's".to_string());
        }
    } else {
        let (vendor, product) = delegator
            .as_ref()
            .map_or((signer_vendor, signer_product), Cert::matter_ids);
        if vendor != Some(point.vendor_id) {
            return Err("its signer's vendor isn't the point's".to_string());
        }
        if product.is_some_and(|product| product != point.product_id) {
            return Err("its signer's product isn't the point's".to_string());
        }
    }

    // The signer, and its delegator, chain to an authority the ledger
    // approves.
    let anchor = delegator.as_ref().unwrap_or(&signer);
    let found = |key_id: Option<Vec<u8>>, name: Vec<u8>| {
        let key_id = key_id?;
        roots
            .iter()
            .find(|root| root.key_id == key_id && root.subject == name)
    };
    let root = if anchor.self_signed() {
        found(anchor.subject_key_id(), anchor.subject())
    } else {
        found(anchor.authority_key_id(), anchor.issuer())
    }
    .ok_or_else(|| "its signer doesn't chain to an authority the DCL approves".to_string())?;
    let root_cert =
        Cert::read(&root.der).ok_or_else(|| "its authority doesn't read".to_string())?;
    let chains = |cert: &Cert<'_>| {
        (cert.self_signed() && cert.der() == root.der.as_slice()) || cert.issued_by(&root_cert)
    };
    let chained = match &delegator {
        Some(delegator) => signer.issued_by(delegator) && chains(delegator),
        None => chains(&signer),
    };
    if !chained {
        return Err("its signer's chain to its authority doesn't verify".to_string());
    }

    // The list: read, named by its signer, signed by its signer's key.
    if let Some(why) = &point.unread {
        return Err(format!("its list couldn't be read: {why}"));
    }
    let crl_der = Base64::decode_vec(point.crl.as_deref().unwrap_or_default())
        .ok()
        .filter(|der| !der.is_empty())
        .ok_or_else(|| "no list was read".to_string())?;
    let crl = Crl::read(&crl_der).ok_or_else(|| "its list doesn't read".to_string())?;
    let signer_key_id = signer
        .subject_key_id()
        .ok_or_else(|| "its signer has no key id".to_string())?;
    if crl.authority_key_id().as_ref() != Some(&signer_key_id) {
        return Err("its list doesn't name its signer's key id".to_string());
    }
    if crl.issuer() != signer.subject() {
        return Err("its list doesn't name its signer".to_string());
    }
    if !crl.signed_by(signer.key()) {
        return Err("its list's signature doesn't verify with its signer's key".to_string());
    }
    // An issuer with several lists for one vendor names each list's own
    // address in it.
    let siblings = points
        .iter()
        .filter(|other| {
            key_id(&other.issuer_key_id).as_ref() == Some(&signer_key_id)
                && other.vendor_id == point.vendor_id
        })
        .count();
    if siblings > 1 && crl.distribution_point_uris() != Some(vec![point.url.clone()]) {
        return Err(
            "its issuer has several lists and this one doesn't name its address".to_string(),
        );
    }

    // The authority whose certificates it revokes.
    let authority_cert = if point.is_paa && !signer.self_signed() {
        &root_cert
    } else {
        delegator.as_ref().unwrap_or(&signer)
    };
    let authority_key_id = authority_cert
        .subject_key_id()
        .ok_or_else(|| "its authority has no key id".to_string())?;
    if key_id(&point.issuer_key_id).as_ref() != Some(&authority_key_id) {
        return Err("the point's issuer isn't its list's authority".to_string());
    }
    let authority_name = authority_cert.subject();
    let entries = crl
        .revoked()
        .ok_or_else(|| "an entry of its list names an issuer that doesn't read".to_string())?;
    let serials = entries
        .into_iter()
        .filter(|(_, issuer)| {
            issuer
                .as_ref()
                .is_none_or(|issuer| *issuer == authority_name)
        })
        .map(|(serial, _)| serial)
        .collect();
    Ok(List {
        authority_key_id,
        authority_name,
        serials,
        next_update: crl.next_update(),
    })
}
