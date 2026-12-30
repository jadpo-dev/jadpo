//! The standard library's own data a plan points at rather than holds
//! (a standard type's name, a standard enum's codes), written in the
//! canonical byte encoding by the standard type's name and read back as
//! the standard library's own (chunk 8.1a), so a decoded plan points at the
//! same tables the built one did. Each module is a serde `with` module.

use serde::{Serialize, Serializer};

use crate::StandardType;
use crate::canonical::{Decode, Error, Reader};

/// A standard type's name, as the standard library's table holds it. A
/// field of this type, rather than `&'static str` written out, keeps
/// serde from reading it as text borrowed from the bytes, which a plan
/// decoded once and kept can't be.
pub type Name = &'static str;

/// The standard type called `name`, as the table holds it, or why there is
/// none.
fn entry(name: &str) -> Result<&'static StandardType, String> {
    crate::standard_type(name).ok_or_else(|| format!("no standard type is called `{name}`"))
}

/// The codes of the standard enum called `name`, or why there are none.
fn codes_of(name: &str) -> Result<codes::Codes, String> {
    entry(name)?
        .codes()
        .ok_or_else(|| format!("`{name}` is no standard enum"))
}

/// What `found` gives, or `blank` and the bytes refused.
fn known<T>(r: &mut Reader<'_>, found: Result<T, String>, blank: T) -> T {
    found.unwrap_or_else(|why| {
        r.refuse(Error::Custom(why));
        blank
    })
}

/// A standard type's name.
pub mod name {
    use super::*;

    pub fn serialize<S: Serializer>(name: &&'static str, s: S) -> Result<S::Ok, S::Error> {
        name.serialize(s)
    }

    #[inline(never)]
    pub(crate) fn decode(r: &mut Reader<'_>) -> Name {
        let found = entry(r.text()).map(|entry| entry.name);
        known(r, found, "")
    }

    /// As [`decode`], for the tests' reader over serde's data model.
    #[cfg(feature = "testing")]
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Name, D::Error> {
        let name = <String as serde::Deserialize>::deserialize(d)?;
        let entry = entry(&name).map_err(serde::de::Error::custom)?;
        Ok(entry.name)
    }
}

/// A standard type's name, or none.
pub mod optional {
    use super::*;

    pub fn serialize<S: Serializer>(name: &Option<&'static str>, s: S) -> Result<S::Ok, S::Error> {
        name.serialize(s)
    }

    pub(crate) fn decode(r: &mut Reader<'_>) -> Option<Name> {
        let name = Option::<String>::decode(r)?;
        let found = entry(&name).map(|entry| Some(entry.name));
        known(r, found, None)
    }

    /// As [`decode`], for the tests' reader over serde's data model.
    #[cfg(feature = "testing")]
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Name>, D::Error> {
        match <Option<String> as serde::Deserialize>::deserialize(d)? {
            Some(name) => {
                let entry = entry(&name).map_err(serde::de::Error::custom)?;
                Ok(Some(entry.name))
            }
            None => Ok(None),
        }
    }
}

/// A standard enum's codes, by the enum's name.
pub mod codes {
    use super::*;

    pub(super) type Codes = &'static [(&'static str, &'static str)];

    pub fn serialize<S: Serializer>(codes: &Codes, s: S) -> Result<S::Ok, S::Error> {
        let holding = crate::STANDARD_TYPES.iter().find(|entry| {
            entry
                .codes()
                .is_some_and(|held| std::ptr::eq(held, *codes) || held == *codes)
        });
        match holding {
            Some(entry) => entry.name.serialize(s),
            None => Err(serde::ser::Error::custom("codes no standard enum holds")),
        }
    }

    pub(crate) fn decode(r: &mut Reader<'_>) -> Codes {
        let found = codes_of(r.text());
        known(r, found, &[])
    }

    /// As [`decode`], for the tests' reader over serde's data model.
    #[cfg(feature = "testing")]
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Codes, D::Error> {
        let name = <String as serde::Deserialize>::deserialize(d)?;
        codes_of(&name).map_err(serde::de::Error::custom)
    }
}
