//! The trust store device attestation checks against (area 11, "The trust
//! store"; chunk MT2): the authorities a device's chain may end at, the
//! keys a product's certification may be signed with, and the
//! certificates revoked under them, in two halves kept apart.
//!
//! - **Production**, read from the CSA's ledger, the Distributed
//!   Compliance Ledger, when a release is made
//!   (`tools/release/matter_trust_store.py`): `src/trust/production.json`.
//! - **Test**, the CSA's published development and test authorities,
//!   which anyone can sign with: `src/trust/test.json`. A device whose chain
//!   or certification is theirs is a test device, let in only with
//!   `test_devices: true`.
//!
//! Each release carries both, compiled in ([`TrustStore::built_in`]).
//! Every certificate is read and checked again as the store is read:
//! each authority signed itself and keeps to Matter's profile for one,
//! and each certification key is a P-256 key. A store that doesn't read
//! is an error, never an empty store.

use std::collections::{BTreeMap, BTreeSet};

use base64ct::{Base64, Encoding as _};
use p256::ecdsa::VerifyingKey;
use rs_matter_cert::x509::cert::PaaCert;
use serde::{Deserialize, Serialize};

use crate::attestation::{Certificates, Issued};
use crate::x509::{Cert, KEY_ID_LEN, hex, unhex};

/// The production half as the last release read it from the CSA's ledger.
const PRODUCTION: &str = include_str!("trust/production.json");

/// The test half: the CSA's published development and test authorities.
const TEST: &str = include_str!("trust/test.json");

/// The version of the store's file this reads.
pub const FORMAT: u32 = 1;

/// The most days a release's production half may be older than the
/// release: the CSA approves new authorities and revokes certificates
/// every week, so a release older than this would refuse new devices and
/// let in revoked ones.
pub const MAX_AGE_DAYS: u64 = 30;

/// One half of the store as its file holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreFile {
    /// [`FORMAT`].
    pub format: u32,
    /// Where it was read from: the ledger's address, or the repository
    /// and commit the test credentials are published at.
    pub source: String,
    /// When, as `YYYY-MM-DDTHH:MM:SSZ`.
    pub read_at: String,
    /// The authorities a device's chain may end at.
    pub authorities: Vec<Named>,
    /// The keys a product's certification may be signed with.
    pub certification_keys: Vec<Named>,
    /// The certificates revoked, under each issuer.
    pub revoked: Vec<Revoked>,
    /// The revocation lists the ledger names that couldn't be read when
    /// this was, or were read and out of date, each with why; an issuer's entries read earlier are kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<Unread>,
}

/// A certificate, with its subject for a person reading the file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub subject: String,
    /// Its DER, in Base64.
    pub certificate: String,
}

/// The serial numbers revoked under one issuer: its key id and its name,
/// as the revoked certificates name them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revoked {
    /// The issuer's subject key id, in hexadecimal.
    pub authority_key_id: String,
    /// The issuer's name, its DER in Base64.
    pub issuer: String,
    /// Each serial number, in hexadecimal, as [`crate::x509::serial`]
    /// gives it.
    pub serials: Vec<String>,
}

/// A revocation list the ledger names that the release couldn't read, or
/// read out of date.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unread {
    pub vendor_id: u16,
    pub label: String,
    pub url: String,
    pub why: String,
    /// The subject key id of the issuer whose certificates it revokes, in
    /// hexadecimal, as the ledger names it. Missing from a half read before
    /// this was kept, and from a point whose own doesn't read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer_key_id: Option<String>,
    /// Whether the list was read, its entries kept, and only a later one
    /// was already due: for whoever makes a release, and never a reason to
    /// warn of a device. Missing means it wasn't read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub out_of_date: bool,
}

/// Why a store didn't read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

/// An authority a device's chain may end at.
#[derive(Clone, Debug)]
pub(crate) struct Authority {
    pub(crate) der: Vec<u8>,
    pub(crate) key_id: Vec<u8>,
    pub(crate) subject: Vec<u8>,
    pub(crate) key: VerifyingKey,
    pub(crate) vendor_id: Option<u16>,
    pub(crate) name: String,
}

/// The serial numbers revoked under each issuer, by its key id and its
/// encoded name.
pub(crate) type Revocations = BTreeMap<(Vec<u8>, Vec<u8>), BTreeSet<Vec<u8>>>;

/// One half of the store, read and checked.
#[derive(Clone, Debug)]
pub struct Authorities {
    source: String,
    read_at: String,
    authorities: Vec<Authority>,
    certification_keys: BTreeMap<Vec<u8>, VerifyingKey>,
    revoked: Revocations,
    /// Each revocation list that couldn't be read, by its issuer's key id
    /// when the file has it; one read out of date is left out.
    unread: Vec<(Option<Vec<u8>>, Unread)>,
}

impl Authorities {
    /// The half `text`, a [`StoreFile`] in JSON, holds.
    pub fn read(text: &str) -> Result<Authorities, StoreError> {
        let file: StoreFile = serde_json::from_str(text)
            .map_err(|error| StoreError(format!("the store isn't a store's file: {error}")))?;
        Authorities::from_file(&file)
    }

    /// The half `file` holds, each certificate checked.
    pub fn from_file(file: &StoreFile) -> Result<Authorities, StoreError> {
        if file.format != FORMAT {
            return Err(StoreError(format!(
                "the store is format {}, and this reads format {FORMAT}",
                file.format
            )));
        }
        let mut authorities = Vec::new();
        for named in &file.authorities {
            let der = base64(&named.certificate, &named.subject)?;
            authorities.push(authority(&der).ok_or_else(|| {
                StoreError(format!(
                    "`{}` isn't an authority's certificate that signed itself",
                    named.subject
                ))
            })?);
        }
        let mut certification_keys = BTreeMap::new();
        for named in &file.certification_keys {
            let der = base64(&named.certificate, &named.subject)?;
            let (key_id, key) = certification_key(&der).ok_or_else(|| {
                StoreError(format!(
                    "`{}` isn't a certification key's certificate",
                    named.subject
                ))
            })?;
            certification_keys.insert(key_id, key);
        }
        let mut revoked: Revocations = BTreeMap::new();
        for entry in &file.revoked {
            let key_id = unhex(&entry.authority_key_id)
                .filter(|id| id.len() == KEY_ID_LEN)
                .ok_or_else(|| {
                    StoreError(format!(
                        "`{}` isn't an issuer's key id",
                        entry.authority_key_id
                    ))
                })?;
            let issuer = base64(&entry.issuer, &entry.authority_key_id)?;
            let serials = revoked.entry((key_id, issuer)).or_default();
            for serial in &entry.serials {
                serials.insert(
                    unhex(serial)
                        .filter(|serial| !serial.is_empty())
                        .ok_or_else(|| StoreError(format!("`{serial}` isn't a serial number")))?,
                );
            }
        }
        let mut unread = Vec::new();
        for list in &file.unread {
            let issuer = match &list.issuer_key_id {
                Some(text) => Some(
                    unhex(text)
                        .filter(|id| id.len() == KEY_ID_LEN)
                        .ok_or_else(|| StoreError(format!("`{text}` isn't an issuer's key id")))?,
                ),
                None => None,
            };
            if !list.out_of_date {
                unread.push((issuer, list.clone()));
            }
        }
        Ok(Authorities {
            source: file.source.clone(),
            read_at: file.read_at.clone(),
            authorities,
            certification_keys,
            revoked,
            unread,
        })
    }

    /// Where it was read from.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// When it was read, as `YYYY-MM-DDTHH:MM:SSZ`.
    pub fn read_at(&self) -> &str {
        &self.read_at
    }

    /// How many authorities it holds.
    pub fn authority_count(&self) -> usize {
        self.authorities.len()
    }

    /// Each authority's subject key id.
    pub fn authority_key_ids(&self) -> Vec<Vec<u8>> {
        self.authorities
            .iter()
            .map(|found| found.key_id.clone())
            .collect()
    }

    /// Each certification key's id.
    pub fn certification_key_ids(&self) -> Vec<Vec<u8>> {
        self.certification_keys.keys().cloned().collect()
    }

    /// How many serial numbers it holds revoked, under every issuer.
    pub fn revoked_count(&self) -> usize {
        self.revoked.values().map(BTreeSet::len).sum()
    }

    /// The authority whose key id is `key_id` and whose name is `name`.
    pub(crate) fn authority(&self, key_id: &[u8], name: &[u8]) -> Option<&Authority> {
        self.authorities
            .iter()
            .find(|found| found.key_id == key_id && found.subject == name)
    }

    /// The certification key whose id is `key_id`.
    pub(crate) fn certification_key(&self, key_id: &[u8]) -> Option<&VerifyingKey> {
        self.certification_keys.get(key_id)
    }

    /// Whether the certificate numbered `serial` that the issuer with key
    /// id `key_id` and name `issuer` issued is revoked.
    pub(crate) fn is_revoked(&self, key_id: &[u8], issuer: &[u8], serial: &[u8]) -> bool {
        self.revoked
            .get(&(key_id.to_vec(), issuer.to_vec()))
            .is_some_and(|serials| serials.contains(serial))
    }

    /// The revocation lists that couldn't be read which may name a
    /// certificate issued by one of `issuers`, key ids: a list's issuer is
    /// one of them, or, for a list whose issuer the file doesn't give, its
    /// vendor is one of `vendors`.
    pub(crate) fn unread_for<'a>(
        &'a self,
        issuers: &'a [Vec<u8>],
        vendors: &'a [u16],
    ) -> impl Iterator<Item = &'a Unread> {
        self.unread
            .iter()
            .filter(|(issuer, list)| match issuer {
                Some(issuer) => issuers.contains(issuer),
                None => vendors.contains(&list.vendor_id),
            })
            .map(|(_, list)| list)
    }
}

/// The whole store: production and test, kept apart.
#[derive(Clone, Debug)]
pub struct TrustStore {
    pub production: Authorities,
    pub test: Authorities,
}

/// What a store says of a paired device's certificates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revocation {
    /// No list the store has names one, and every list that may was read.
    Clear,
    /// A list that may name one couldn't be read.
    Unknown,
    /// A list names one.
    Revoked,
}

impl TrustStore {
    /// What this store's lists say of the device whose certificates are
    /// `certificates`, as they were kept when it paired: the revocation
    /// check of [`crate::attestation::verify`], asked again without the
    /// device. `None` when they don't read.
    pub fn revocation(&self, certificates: &Certificates) -> Option<Revocation> {
        let read = |issued: &Issued| {
            Some((
                unhex(&issued.issuer_key_id).filter(|id| id.len() == KEY_ID_LEN)?,
                Base64::decode_vec(&issued.issuer).ok()?,
                unhex(&issued.serial).filter(|serial| !serial.is_empty())?,
            ))
        };
        let both = [
            read(&certificates.device)?,
            read(&certificates.intermediate)?,
        ];
        let halves = [&self.production, &self.test];
        if halves.iter().any(|half| {
            both.iter()
                .any(|(key_id, issuer, serial)| half.is_revoked(key_id, issuer, serial))
        }) {
            return Some(Revocation::Revoked);
        }
        let issuers = both.map(|(key_id, _, _)| key_id);
        let vendors = [certificates.vendor_id];
        let unread = halves
            .iter()
            .any(|half| half.unread_for(&issuers, &vendors).next().is_some());
        Some(if unread {
            Revocation::Unknown
        } else {
            Revocation::Clear
        })
    }

    /// The store this release carries.
    pub fn built_in() -> Result<TrustStore, StoreError> {
        TrustStore::read(PRODUCTION, TEST)
    }

    /// The store whose production half `production` holds and whose test
    /// half `test` does, each a [`StoreFile`] in JSON. No authority or
    /// certification key may be in both: a test authority's key is
    /// public, so one listed as production would let anyone in.
    pub fn read(production: &str, test: &str) -> Result<TrustStore, StoreError> {
        let store = TrustStore {
            production: Authorities::read(production)?,
            test: Authorities::read(test)?,
        };
        let test_ids: BTreeSet<Vec<u8>> = store
            .test
            .authority_key_ids()
            .into_iter()
            .chain(store.test.certification_key_ids())
            .collect();
        let both = store
            .production
            .authority_key_ids()
            .into_iter()
            .chain(store.production.certification_key_ids())
            .find(|id| test_ids.contains(id));
        if let Some(id) = both {
            return Err(StoreError(format!(
                "the test key {} is in the production half",
                hex(&id)
            )));
        }
        Ok(store)
    }
}

/// The DER `text` holds in Base64, for `what`.
fn base64(text: &str, what: &str) -> Result<Vec<u8>, StoreError> {
    Base64::decode_vec(text).map_err(|_| StoreError(format!("`{what}` isn't Base64")))
}

/// The authority `der` holds: in Matter's profile for one (rs-matter's
/// reading), signed by its own key, with a 20-byte key id both readings
/// agree on.
pub(crate) fn authority(der: &[u8]) -> Option<Authority> {
    let profile = PaaCert::new(der).ok()?;
    let cert = Cert::read(der)?;
    let key_id = cert.subject_key_id()?;
    if key_id.len() != KEY_ID_LEN
        || profile.subject_key_id().ok()? != key_id.as_slice()
        || profile.public_key().ok()? != cert.key_point().as_slice()
        || !cert.self_signed()
    {
        return None;
    }
    Some(Authority {
        der: der.to_vec(),
        key_id,
        subject: cert.subject(),
        key: *cert.key(),
        vendor_id: profile.vendor_id().ok(),
        name: cert.subject_text(),
    })
}

/// A certification key's id and key, from its certificate `der`.
pub(crate) fn certification_key(der: &[u8]) -> Option<(Vec<u8>, VerifyingKey)> {
    let cert = Cert::read(der)?;
    let key_id = cert.subject_key_id()?;
    (key_id.len() == KEY_ID_LEN).then(|| (key_id, *cert.key()))
}

/// The Unix time `text`, `YYYY-MM-DDTHH:MM:SSZ`, is.
pub fn unix_time(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() != 20
        || bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || bytes.get(10) != Some(&b'T')
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
        || bytes.get(19) != Some(&b'Z')
    {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<u64> { text.get(from..to)?.parse().ok() };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let days_before_year: u64 = (1970..year).map(|y| if leap(y) { 366 } else { 365 }).sum();
    let days_before_month: u64 = (1..month).map(|m| days_in_month(year, m)).sum();
    let days = days_before_year + days_before_month + day - 1;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn leap(year: u64) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u64, month: u64) -> u64 {
    match month {
        2 if leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `unix` as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn time_text(unix: u64) -> String {
    let (mut days, rest) = (unix / 86_400, unix % 86_400);
    let mut year = 1970;
    loop {
        let length = if leap(year) { 366 } else { 365 };
        if days < length {
            break;
        }
        days -= length;
        year += 1;
    }
    let mut month = 1;
    while days >= days_in_month(year, month) {
        days -= days_in_month(year, month);
        month += 1;
    }
    format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}Z",
        days + 1,
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// Whether a production half read at `read_at` is too old for a release
/// made at `now_unix`: older than [`MAX_AGE_DAYS`], or read after it.
pub fn stale(read_at: &str, now_unix: u64) -> Result<bool, StoreError> {
    let read = unix_time(read_at)
        .ok_or_else(|| StoreError(format!("`{read_at}` isn't a time the store was read at")))?;
    Ok(read > now_unix || now_unix - read > MAX_AGE_DAYS * 86_400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_back() {
        for text in [
            "1970-01-01T00:00:00Z",
            "2000-02-29T23:59:59Z",
            "2026-12-25T08:00:00Z",
            "2100-03-01T12:30:05Z",
        ] {
            let unix = unix_time(text).unwrap();
            assert_eq!(time_text(unix), text);
        }
        assert_eq!(unix_time("2026-12-25T00:00:00Z"), Some(1_798_156_800));
        for bad in [
            "2026-02-30T00:00:00Z",
            "2026-12-25 00:00:00Z",
            "2026-12-25T24:00:00Z",
            "2026-12-25T00:00:00",
        ] {
            assert_eq!(unix_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_store_older_than_thirty_days_is_stale() {
        let read = 1_798_156_800;
        assert!(!stale("2026-12-25T00:00:00Z", read).unwrap());
        assert!(!stale("2026-12-25T00:00:00Z", read + 30 * 86_400).unwrap());
        assert!(stale("2026-12-25T00:00:00Z", read + 30 * 86_400 + 1).unwrap());
        // A store read after the release is no store this release made.
        assert!(stale("2026-12-25T00:00:00Z", read - 1).unwrap());
        assert!(stale("yesterday", read).is_err());
    }
}
