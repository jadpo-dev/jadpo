//! What the fuzz target `matter` (`fuzz/src/matter.rs`) drives: a device's
//! messages, read as the controller reads them, without a device; and what
//! one nearby says over Bluetooth, carried as a pairing carries it.

use rs_matter::im::{InvokeResp, ReportDataResp, WriteResp};
use rs_matter::tlv::{FromTLV as _, TLVElement, TLVTag, TLVWrite, TlvError};
use rs_matter::transport::network::MAX_RX_PACKET_SIZE;
use rs_matter::utils::storage::WriteBuf;

pub use crate::bluetooth::fuzzed::{advertised, nearby, nearby_frames};
use crate::controller::{Answered, Reported, answers, subscriptions};
use crate::device::Description;
use crate::tlv::Tlv;

/// The most values a report or a read's answer holds.
pub const VALUES: usize = answers::VALUES;
/// The most attributes kept of one cluster.
pub const ATTRIBUTES: usize = answers::ATTRIBUTES;
/// The most clusters of endpoints kept of one report.
pub const CLUSTERS: usize = subscriptions::CLUSTERS;

/// The longest message Bluetooth carries.
pub const MESSAGE: usize = MAX_RX_PACKET_SIZE;

/// What a report of these messages gives a device watched for `clusters`:
/// the clusters, the fabrics it says it is leaving, and what it says it
/// is; `None` when one doesn't read or it goes on past the limits.
pub fn report(
    clusters: &[u32],
    pieces: &[&[u8]],
) -> Option<(Vec<Reported>, Vec<u8>, Option<Description>)> {
    subscriptions::fuzzed(clusters, |add| {
        pieces.iter().try_for_each(|piece| {
            let element = TLVElement::new(piece);
            add(&ReportDataResp::from_tlv(&element).ok()?)
        })
    })
}

/// Where a device is, by an answer to an mDNS question, as a Mac's
/// controller asks one, and the most it takes of one.
pub use crate::mdns::answer::{ADDRESSES, Answer, TEXTS};

/// How a command went, by the messages that answer it.
pub fn invoked(pieces: &[&[u8]]) -> Answered {
    let mut invoked = answers::Invoked::default();
    for piece in pieces {
        let element = TLVElement::new(piece);
        let Ok(response) = InvokeResp::from_tlv(&element) else {
            return Answered::Lost;
        };
        if invoked.add(Some(&response)).is_err() {
            return Answered::Lost;
        }
    }
    invoked.answered()
}

/// How a write went, by the message that answers it.
pub fn written(message: &[u8]) -> Answered {
    let element = TLVElement::new(message);
    WriteResp::from_tlv(&element).map_or(Answered::Lost, |response| answers::written(&response))
}

/// What a read gives, by the messages that answer it.
pub fn read(pieces: &[&[u8]]) -> Answered {
    let mut read = answers::Read::default();
    for piece in pieces {
        let element = TLVElement::new(piece);
        let Ok(response) = ReportDataResp::from_tlv(&element) else {
            return Answered::Lost;
        };
        if read.add(&response).is_err() {
            return Answered::Lost;
        }
    }
    read.answered()
}

/// `earlier` with a `later` report's clusters over it.
pub fn merged(mut earlier: Vec<Reported>, later: Vec<Reported>) -> Vec<Reported> {
    subscriptions::merge(&mut earlier, later);
    earlier
}

/// The value `bytes` hold.
pub fn tlv(bytes: &[u8]) -> Option<Tlv> {
    Tlv::read(&TLVElement::new(bytes)).ok()
}

/// `value` as TLV.
pub fn bytes(value: &Tlv) -> Option<Vec<u8>> {
    message(|w| value.write(w, &TLVTag::Anonymous))
}

/// The interaction model's revision, which each message ends with, and its
/// tag.
const REVISION: (TLVTag, u8) = (TLVTag::Context(0xFF), 12);

/// A report's message, as a device sends one of subscription
/// `subscription`: each value under its endpoint, cluster and attribute,
/// with `more` messages to come or none.
pub fn report_message(
    subscription: u32,
    attributes: &[(u16, u32, u32, Tlv)],
    more: bool,
) -> Option<Vec<u8>> {
    message(|w| {
        w.start_struct(&TLVTag::Anonymous)?;
        w.u32(&TLVTag::Context(0), subscription)?;
        w.start_array(&TLVTag::Context(1))?;
        for (endpoint, cluster, attribute, value) in attributes {
            w.start_struct(&TLVTag::Anonymous)?;
            w.start_struct(&TLVTag::Context(1))?;
            w.u32(&TLVTag::Context(0), 1)?;
            w.start_list(&TLVTag::Context(1))?;
            w.u16(&TLVTag::Context(2), *endpoint)?;
            w.u32(&TLVTag::Context(3), *cluster)?;
            w.u32(&TLVTag::Context(4), *attribute)?;
            w.end_container()?;
            value.write(w, &TLVTag::Context(2))?;
            w.end_container()?;
            w.end_container()?;
        }
        w.end_container()?;
        if more {
            w.bool(&TLVTag::Context(3), true)?;
        }
        w.u8(&REVISION.0, REVISION.1)?;
        w.end_container()
    })
}

/// The answer to a command that ended with `status`.
pub fn invoke_answer(status: u8) -> Option<Vec<u8>> {
    message(|w| {
        w.start_struct(&TLVTag::Anonymous)?;
        w.bool(&TLVTag::Context(0), false)?;
        w.start_array(&TLVTag::Context(1))?;
        w.start_struct(&TLVTag::Anonymous)?;
        w.start_struct(&TLVTag::Context(1))?;
        w.start_list(&TLVTag::Context(0))?;
        w.u16(&TLVTag::Context(0), 1)?;
        w.u32(&TLVTag::Context(1), 6)?;
        w.u32(&TLVTag::Context(2), 2)?;
        w.end_container()?;
        ended(w, status)?;
        w.end_container()?;
        w.end_container()?;
        w.end_container()?;
        w.u8(&REVISION.0, REVISION.1)?;
        w.end_container()
    })
}

/// The answer to a write that ended with `status`.
pub fn write_answer(status: u8) -> Option<Vec<u8>> {
    message(|w| {
        w.start_struct(&TLVTag::Anonymous)?;
        w.start_array(&TLVTag::Context(0))?;
        w.start_struct(&TLVTag::Anonymous)?;
        w.start_list(&TLVTag::Context(0))?;
        w.u16(&TLVTag::Context(2), 1)?;
        w.u32(&TLVTag::Context(3), 6)?;
        w.u32(&TLVTag::Context(4), 0x4003)?;
        w.end_container()?;
        ended(w, status)?;
        w.end_container()?;
        w.end_container()?;
        w.u8(&REVISION.0, REVISION.1)?;
        w.end_container()
    })
}

/// How a path went, under the tag 1.
fn ended(w: &mut WriteBuf<'_>, status: u8) -> Result<(), TlvError> {
    w.start_struct(&TLVTag::Context(1))?;
    w.u8(&TLVTag::Context(0), status)?;
    w.end_container()
}

/// What `write` writes, up to the most a message over TCP could hold.
fn message(write: impl FnOnce(&mut WriteBuf<'_>) -> Result<(), TlvError>) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; 1 << 20];
    let mut w = WriteBuf::new(&mut buf);
    write(&mut w).ok()?;
    Some(w.as_slice().to_vec())
}
