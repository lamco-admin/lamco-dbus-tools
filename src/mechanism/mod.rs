//! The mechanisms: Each is one source of records in a capture.
//!
//! A mechanism records what it was told, in the bus's own terms. An answer
//! that was an error is recorded as that error, by name. Nothing here judges
//! what it sees: That is what the lenses are for.

pub(crate) mod counters;
pub(crate) mod identity;
pub(crate) mod instrument;
pub(crate) mod interfaces;
pub(crate) mod journal;
pub(crate) mod messages;
pub(crate) mod names;
pub(crate) mod units;

use crate::capture::{DissectorOutcome, Gates, OutcomeStatus};
use crate::fault::{Fault, FaultKind};
use crate::layer::Layer;
use crate::record::{Kind, Native, Record};
use crate::timing::{MeasuredDuration, Stamp};

/// What a capture says of a mechanism beside its records.
pub(crate) struct Descriptor {
    pub id: &'static str,
    pub prefix: &'static str,
    pub layer: Layer,
    /// How the instrument reaches it: `dbus` or `host`.
    pub transport: &'static str,
}

impl Descriptor {
    /// One record of this mechanism, stamped now.
    pub(crate) fn record(&self, member: &str, payload: Native) -> Record {
        Record::observed_now((self.id, self.prefix), member, Kind::Snapshot, payload)
    }

    /// The mechanism's entry in a capture's list.
    pub(crate) fn outcome(
        &self,
        status: OutcomeStatus,
        records: usize,
        detail: Option<String>,
        started: Stamp,
    ) -> DissectorOutcome {
        DissectorOutcome {
            mechanism_id: self.id.to_owned(),
            finding_prefix: self.prefix.to_owned(),
            function: "bus".to_owned(),
            transport: self.transport.to_owned(),
            // A monitor's messages are pushed to it as they pass; everything
            // else here is asked for.
            observability: format!(
                "{}, layer {} ({})",
                if self.layer == Layer::Listen {
                    "pushed"
                } else {
                    "polled"
                },
                self.layer as u8,
                self.layer.label()
            ),
            gates: Gates::NONE,
            status,
            record_count: records,
            detail,
            took: Some(MeasuredDuration::between(
                started,
                Stamp::instrument_now("ended"),
            )),
            cut_short_by: None,
        }
    }

    /// The entry of a mechanism that could not run, from why.
    pub(crate) fn fell_short(&self, fault: &Fault, started: Stamp) -> DissectorOutcome {
        let status = match fault.kind {
            FaultKind::NotAvailable => OutcomeStatus::NotAvailable,
            FaultKind::Refused => OutcomeStatus::Refused,
            FaultKind::Failed => OutcomeStatus::Failed,
            FaultKind::TimedOut => OutcomeStatus::TimedOut,
        };
        self.outcome(status, 0, Some(fault.message.clone()), started)
    }
}

/// What a question was answered with: The value under `value`, or the fault
/// under `fault` with the bus's own error name and message where it gave one.
pub(crate) fn answer(result: Result<Native, Fault>) -> Native {
    match result {
        Ok(value) => Native::Map(vec![("value".to_owned(), value)]),
        Err(fault) => {
            let mut fields = vec![(
                "fault".to_owned(),
                Native::Str(fault.kind.label().to_owned()),
            )];
            if let Some(raised) = &fault.bus_error {
                fields.push(("error_name".to_owned(), Native::Str(raised.name.clone())));
                if let Some(message) = &raised.message {
                    fields.push(("error_message".to_owned(), Native::Str(message.clone())));
                }
            } else {
                fields.push(("message".to_owned(), Native::Str(fault.message)));
            }
            Native::Map(fields)
        }
    }
}

/// A list of strings as a record value.
pub(crate) fn strings(items: Vec<String>) -> Native {
    Native::List(items.into_iter().map(Native::Str).collect())
}
