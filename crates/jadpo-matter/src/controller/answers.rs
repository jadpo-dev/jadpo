//! What a device's answers and reports say, read from their messages
//! alone, and how much of one Jadpo takes.
//!
//! A device sends an answer in as many messages as it likes, each asking
//! for the next, and nothing in Matter ends one. So a read's answer and a
//! report are taken up to [`PIECES`] messages and [`VALUES`] values, many
//! times what a bridge with every endpoint a record keeps has to say; one
//! that goes past either is refused whole ([`TooLong`]).

use core::num::NonZeroU8;

use rs_matter::error::Error;
use rs_matter::im::{AttrResp, CmdResp, IMStatusCode, InvokeResp, ReportDataResp, WriteResp};

use super::{Answered, kept, status_code};
use crate::tlv::Tlv;

/// The most messages one report or one read's answer may come in, each at
/// most the 1,280 bytes a Matter message is.
pub(crate) const PIECES: usize = 1_024;

/// The most values one report or one read's answer may hold, a list's
/// items and a struct's fields counted, and 32 bytes of a text as one.
pub(crate) const VALUES: usize = 65_536;

/// The most attributes kept of one cluster, several times what the largest
/// has: any past them aren't the cluster's.
pub(crate) const ATTRIBUTES: usize = 256;

/// It went on past [`PIECES`] or [`VALUES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TooLong;

/// What a report or an answer has taken of its limits.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Taken {
    pieces: usize,
    values: usize,
}

impl Taken {
    pub(crate) fn piece(&mut self) -> Result<(), TooLong> {
        self.pieces += 1;
        if self.pieces > PIECES {
            return Err(TooLong);
        }
        Ok(())
    }

    pub(crate) fn value(&mut self, value: &Tlv) -> Result<(), TooLong> {
        self.values = self.values.saturating_add(size(value));
        if self.values > VALUES {
            return Err(TooLong);
        }
        Ok(())
    }
}

/// How many values `value` holds, itself counted.
fn size(value: &Tlv) -> usize {
    1 + match value {
        Tlv::Text(text) => text.len() / 32,
        Tlv::Bytes(bytes) => bytes.len() / 32,
        Tlv::Struct(fields) => fields.iter().map(|(_, value)| size(value)).sum(),
        Tlv::List(items) => items.iter().map(size).sum(),
        _ => 0,
    }
}

/// What a command's answer says so far, piece by piece.
#[derive(Debug, Default)]
pub(crate) struct Invoked {
    done: bool,
    status: Option<u8>,
    /// What the cluster itself says of a command that failed.
    cluster_status: Option<u8>,
    pieces: Taken,
}

impl Invoked {
    /// Adds one message's: `None` where the device answered with a status
    /// response alone, which rs-matter gives only for a success.
    pub(crate) fn add(&mut self, response: Option<&InvokeResp<'_>>) -> Result<(), TooLong> {
        self.pieces.piece()?;
        let Some(response) = response else {
            self.done = true;
            return Ok(());
        };
        for answer in response
            .invoke_responses
            .iter()
            .flat_map(|responses| responses.iter())
        {
            match answer {
                Ok(CmdResp::Cmd(_)) => self.done = true,
                Ok(CmdResp::Status(answer)) if answer.status.status == IMStatusCode::Success => {
                    self.done = true;
                }
                Ok(CmdResp::Status(answer)) => {
                    self.status = Some(status_code(answer.status.status));
                    self.cluster_status = answer.status.cluster_status.map(NonZeroU8::get);
                }
                Err(_) => {}
            }
        }
        Ok(())
    }

    /// How the command went. An answer that says nothing of it, or that
    /// doesn't read, leaves it unknown: the device had the command.
    pub(crate) fn answered(&self) -> Answered {
        match self.status {
            Some(status) => Answered::Status(status),
            None if self.done => Answered::Done,
            None => Answered::Lost,
        }
    }

    /// The cluster's own number for why the command failed, when it gave
    /// one beside the status.
    pub(crate) fn cluster_status(&self) -> Option<u8> {
        self.cluster_status
    }
}

/// How a write went, by its answer: unknown when it says nothing of it.
pub(crate) fn written(response: &WriteResp<'_>) -> Answered {
    let mut done = false;
    for status in response.write_responses.iter() {
        let Ok(status) = status else {
            return Answered::Lost;
        };
        let status = status.status.status;
        if status != IMStatusCode::Success {
            return Answered::Status(status_code(status));
        }
        done = true;
    }
    if done { Answered::Done } else { Answered::Lost }
}

/// What a read's answer says so far, piece by piece.
#[derive(Debug, Default)]
pub(crate) struct Read {
    attributes: Vec<(u32, Tlv)>,
    status: Option<u8>,
    taken: Taken,
}

impl Read {
    /// Adds one message's. An attribute that doesn't read is left out, as
    /// one of a report is.
    pub(crate) fn add(&mut self, response: &ReportDataResp<'_>) -> Result<(), TooLong> {
        self.taken.piece()?;
        for report in response
            .attr_reports
            .iter()
            .flat_map(|reports| reports.iter())
        {
            match report {
                Ok(AttrResp::Data(data)) => {
                    let (Some(attribute), Ok(value)) = (data.path.attr, Tlv::read(&data.data))
                    else {
                        continue;
                    };
                    self.taken.value(&value)?;
                    kept(
                        &mut self.attributes,
                        attribute,
                        data.path.list_index.is_some(),
                        value,
                    );
                }
                // The endpoint or cluster isn't there: a wildcard read
                // leaves out each attribute the cluster lacks, without a
                // status.
                Ok(AttrResp::Status(status))
                    if status.path.attr.is_none()
                        && status.status.status != IMStatusCode::Success =>
                {
                    self.status = Some(status_code(status.status.status));
                }
                Ok(AttrResp::Status(_)) | Err(_) => {}
            }
        }
        Ok(())
    }

    /// The attributes it gave. A cluster always has its global ones: none
    /// at all is a wildcard read of a cluster or endpoint that isn't there,
    /// which a device leaves out without a status.
    pub(crate) fn answered(self) -> Answered {
        if let Some(status) = self.status {
            return Answered::Status(status);
        }
        if self.attributes.is_empty() {
            return Answered::Status(status_code(IMStatusCode::UnsupportedCluster));
        }
        Answered::Attributes(self.attributes)
    }
}

/// A read's answer that went on past the limits, or whose message doesn't
/// read: no answer, and a read changes nothing.
pub(crate) fn unread(node_id: u64, error: Option<&Error>) -> Answered {
    match error {
        Some(error) => log::info!(
            "matter: node {node_id:016X}'s answer to a read doesn't read: rs-matter error {}",
            error.code() as u32
        ),
        None => log::warn!(
            "matter: node {node_id:016X}'s answer to a read went on past {PIECES} messages or {VALUES} values, so it was dropped"
        ),
    }
    Answered::Lost
}

#[cfg(test)]
mod tests {
    use rs_matter::tlv::{FromTLV as _, TLVElement};

    use super::*;

    /// A message of these fields, each by its tag, as Matter TLV.
    fn message(fields: Vec<(u8, Tlv)>) -> Vec<u8> {
        let mut buf = vec![0u8; 4_096];
        let mut to = rs_matter::utils::storage::WriteBuf::new(&mut buf);
        Tlv::Struct(fields)
            .write(&mut to, &rs_matter::tlv::TLVTag::Anonymous)
            .expect("it fits");
        to.as_slice().to_vec()
    }

    fn invoked(fields: Vec<(u8, Tlv)>) -> Answered {
        let bytes = message(fields);
        let mut invoked = Invoked::default();
        let response = InvokeResp::from_tlv(&TLVElement::new(&bytes)).expect("it reads");
        invoked.add(Some(&response)).expect("it isn't too long");
        invoked.answered()
    }

    /// A device that answers without saying how the command went had it,
    /// and may have done it.
    #[test]
    fn a_command_whose_answer_says_nothing_of_it_is_lost_and_never_done() {
        let none = || vec![(0, Tlv::Bool(false))];
        assert_eq!(invoked(none()), Answered::Lost);
        let mut empty = none();
        empty.push((1, Tlv::List(Vec::new())));
        assert_eq!(invoked(empty), Answered::Lost);
        let mut unreadable = none();
        unreadable.push((1, Tlv::List(vec![Tlv::Struct(vec![(7, Tlv::Null)])])));
        assert_eq!(invoked(unreadable), Answered::Lost);
        let mut plain = Invoked::default();
        plain.add(None).expect("one message");
        assert_eq!(plain.answered(), Answered::Done);
    }

    #[test]
    fn an_answer_is_taken_up_to_its_limits() {
        let mut taken = Taken::default();
        for _ in 0..PIECES {
            assert_eq!(taken.piece(), Ok(()));
        }
        assert_eq!(taken.piece(), Err(TooLong));

        let mut taken = Taken::default();
        let page = Tlv::List(vec![Tlv::Bool(true); VALUES / 2 - 1]);
        assert_eq!(taken.value(&page), Ok(()));
        assert_eq!(taken.value(&page), Ok(()));
        assert_eq!(taken.value(&Tlv::Null), Err(TooLong));
        // A long text counts for more than one.
        let mut taken = Taken::default();
        let text = Tlv::Text("x".repeat(32 * VALUES));
        assert_eq!(taken.value(&text), Err(TooLong));
    }
}
