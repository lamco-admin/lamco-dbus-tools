//! A capture's traffic as the lenses read it: Each message's header as
//! plain fields, when it was seen, and who owned its destination then.
//!
//! Every lens of stage 3 starts here, so that a name is resolved to its
//! owner one way, and a time is read from one clock, for all of them.

use std::collections::HashMap;

use crate::capture::Capture;
use crate::lens::bus;
use crate::record::Native;
use crate::timing::ClockSource;

/// The bus's own name, as the sender of what it says itself.
pub(crate) const BUS: &str = "org.freedesktop.DBus";

/// The message types as the specification numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Call,
    Return,
    Error,
    Signal,
    Other(u64),
}

/// One message.
#[derive(Debug, Clone)]
pub(crate) struct Msg {
    /// The record's index in the capture.
    pub record: usize,
    /// When it was seen, in nanoseconds on the traffic's clock.
    pub at_ns: u64,
    pub kind: Kind,
    pub flags: u64,
    pub serial: Option<u32>,
    pub reply_serial: Option<u32>,
    pub sender: Option<String>,
    pub destination: Option<String>,
    /// The unique name that owned `destination` when the message was seen,
    /// or `destination` itself when it is a unique name.
    pub owner: Option<String>,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub error_name: Option<String>,
    pub body_bytes: Option<u64>,
    pub position: Option<u64>,
    /// For a call to the bus's `StartServiceByName`: The name it asks for,
    /// from the body, which a recording always decodes.
    pub start_name: Option<String>,
    /// For `UpdateActivationEnvironment`: The variables it set, by name.
    pub activation_variables: Vec<String>,
}

impl Msg {
    /// The call asked for no reply.
    pub(crate) fn no_reply_expected(&self) -> bool {
        self.flags & 1 != 0
    }

    /// The call allowed the service to ask a person, as for a password.
    pub(crate) fn may_wait_on_a_person(&self) -> bool {
        self.flags & 4 != 0
    }

    /// `interface.member`, or what there is of it.
    pub(crate) fn method(&self) -> String {
        match (&self.interface, &self.member) {
            (Some(i), Some(m)) => format!("{i}.{m}"),
            (None, Some(m)) => m.clone(),
            (Some(i), None) => format!("{i}.?"),
            (None, None) => "?".to_owned(),
        }
    }
}

/// A change of who owns a name, as the bus announced it.
#[derive(Debug, Clone)]
pub(crate) struct OwnerChange {
    pub record: usize,
    pub at_ns: u64,
    pub name: String,
    /// Empty when the name had no owner.
    pub old: String,
    /// Empty when the name has none now.
    pub new: String,
}

/// Which clock the traffic's times are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Clock {
    /// The recorder's arrival, on `CLOCK_MONOTONIC`.
    Arrival,
    /// A standard capture file's writer's wall clock, which can jump.
    Wall,
}

impl Clock {
    pub(crate) fn basis(self) -> &'static str {
        match self {
            Self::Arrival => "the recorder's arrival times, on CLOCK_MONOTONIC",
            Self::Wall => {
                "the wall clock of the tool that wrote the imported file, which can jump, so a figure across \
                 a jump is wrong"
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Traffic {
    pub msgs: Vec<Msg>,
    pub clock: Clock,
    /// Who owned each well-known name when the recording began.
    pub owners_at_start: HashMap<String, String>,
    pub changes: Vec<OwnerChange>,
    /// The first and last message's times, or the recording's window when
    /// it is on the same clock.
    pub start_ns: u64,
    pub end_ns: u64,
    /// The messages were read by a relay on one program's socket, not by a
    /// monitor: Their stamps are that program's own moments.
    pub relayed: bool,
}

impl Traffic {
    /// How long the traffic covers, in seconds.
    pub(crate) fn seconds(&self) -> f64 {
        self.end_ns.saturating_sub(self.start_ns) as f64 / 1e9
    }
}

fn text(p: &Native, key: &str) -> Option<String> {
    p.get(key).and_then(Native::as_str).map(str::to_owned)
}

fn number(p: &Native, key: &str) -> Option<u64> {
    p.get(key).and_then(Native::as_u64)
}

fn raw(p: &Native, key: &str) -> Option<u64> {
    p.get(key)
        .and_then(|v| v.get("raw"))
        .and_then(Native::as_u64)
}

fn kind_of(p: &Native) -> Kind {
    match raw(p, "type") {
        Some(1) => Kind::Call,
        Some(2) => Kind::Return,
        Some(3) => Kind::Error,
        Some(4) => Kind::Signal,
        Some(n) => Kind::Other(n),
        None => Kind::Other(0),
    }
}

/// The names of a `NameOwnerChanged` signal: Name, old owner, new owner.
pub(crate) fn owner_change(p: &Native) -> Option<(String, String, String)> {
    let args: Vec<String> = p.get("body").and_then(Native::as_list).map(|l| {
        l.iter()
            .filter_map(Native::as_str)
            .map(str::to_owned)
            .collect()
    })?;
    match <[String; 3]>::try_from(args) {
        Ok([name, old, new]) => Some((name, old, new)),
        Err(_) => None,
    }
}

/// A message record, from a monitor or from a relay on one program's socket.
fn is_message(r: &crate::record::Record) -> bool {
    matches!(r.mechanism_id.as_ref(), "bus-messages" | "relay-messages") && r.member == "message"
}

/// A field holding a list of text, as text.
fn texts_of(p: &Native, key: &str) -> Vec<String> {
    p.get(key)
        .and_then(Native::as_list)
        .map(|l| {
            l.iter()
                .filter_map(Native::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn read(capture: &Capture) -> Traffic {
    let owners_at_start: HashMap<String, String> = bus::read(capture)
        .names
        .into_iter()
        .filter_map(|n| Some((n.name, n.owner?)))
        .collect();
    let mut owners = owners_at_start.clone();
    let mut msgs = Vec::new();
    let mut changes = Vec::new();
    let mut wall = false;
    let mut relayed = false;
    for (record, r) in capture.records.iter().enumerate() {
        if !is_message(r) {
            continue;
        }
        relayed |= r.mechanism_id == "relay-messages";
        let p = &r.payload;
        let at_ns = match r.stamps.iter().find(|s| s.clock == ClockSource::Wall) {
            Some(s) => {
                wall = true;
                s.value_ns
            }
            None => r.instrument_arrival_ns,
        };
        let destination = text(p, "destination");
        let owner = destination.as_ref().and_then(|d| {
            if d.starts_with(':') {
                Some(d.clone())
            } else {
                owners.get(d).cloned()
            }
        });
        let msg = Msg {
            record,
            at_ns,
            kind: kind_of(p),
            flags: raw(p, "flags").unwrap_or(0),
            serial: number(p, "serial").and_then(|n| u32::try_from(n).ok()),
            reply_serial: number(p, "reply_serial").and_then(|n| u32::try_from(n).ok()),
            sender: text(p, "sender").or_else(|| text(p, "sender_by_relay")),
            destination,
            owner,
            path: text(p, "path"),
            interface: text(p, "interface"),
            member: text(p, "member"),
            error_name: text(p, "error_name"),
            body_bytes: number(p, "body_bytes"),
            position: number(p, "position"),
            start_name: p
                .get("body")
                .and_then(Native::as_list)
                .and_then(|l| l.first())
                .and_then(Native::as_str)
                .map(str::to_owned)
                .filter(|_| text(p, "member").as_deref() == Some("StartServiceByName")),
            activation_variables: texts_of(p, "activation_variables"),
        };
        if msg.kind == Kind::Signal
            && msg.sender.as_deref() == Some(BUS)
            && msg.member.as_deref() == Some("NameOwnerChanged")
            && let Some((name, old, new)) = owner_change(p)
        {
            if new.is_empty() {
                owners.remove(&name);
            } else {
                owners.insert(name.clone(), new.clone());
            }
            changes.push(OwnerChange {
                record,
                at_ns,
                name,
                old,
                new,
            });
        }
        msgs.push(msg);
    }
    let first = msgs.first().map_or(0, |m| m.at_ns);
    let last = msgs.iter().map(|m| m.at_ns).max().unwrap_or(first);
    let clock = if wall { Clock::Wall } else { Clock::Arrival };
    let (start_ns, end_ns) = if clock == Clock::Arrival
        && capture.window.start.clock == ClockSource::InstrumentArrival
        && capture.window.end.clock == ClockSource::InstrumentArrival
        && !msgs.is_empty()
    {
        (
            capture.window.start.value_ns.min(first),
            capture.window.end.value_ns.max(last),
        )
    } else {
        (first, last)
    };
    Traffic {
        msgs,
        clock,
        owners_at_start,
        changes,
        start_ns,
        end_ns,
        relayed,
    }
}
