//! `kernel-sockets`: Stamps from the kernel at send and at receive on every
//! socket of a bus, and the connections it refused.
//!
//! Layer 7. The hooks are in `kernel/dbus_hooks.bpf.c`, loaded by
//! `dbuskeep kernel` (built with the `kernel` feature) with two
//! capabilities, `CAP_BPF` and `CAP_PERFMON`. The rest of the toolkit reads
//! what that service kept and never loads anything: A recorder asks it to
//! watch its bus when it starts and for that bus's events of its span when
//! it stops, and writes them as this mechanism's records.
//!
//! Each event's stamp is the kernel's `CLOCK_MONOTONIC` at the end of the
//! write or the read, the clock the recorder stamps with, so a kernel stamp
//! and a recorded one subtract.

#[cfg(feature = "kernel")]
pub(crate) mod hooks;
#[cfg(feature = "kernel")]
pub(crate) mod server;

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::capture::{DissectorOutcome, OutcomeStatus};
use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Kind, Native, Record};
use crate::timing::{ClockSource, Stamp};

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "kernel-sockets",
    prefix: "kernel.sockets",
    layer: Layer::Kernel,
    transport: "kernel",
};

/// The service's socket, in the system service's directory.
pub(crate) const SOCKET_NAME: &str = "kernel.sock";

/// Where a recorder finds the service: The variable, for tests, or the
/// system service's directory.
pub(crate) fn socket_path() -> PathBuf {
    std::env::var_os("LAMCO_DBUS_TOOLS_KERNEL_SOCKET").map_or_else(
        || Path::new(crate::keep::SYSTEM_DIR).join(SOCKET_NAME),
        PathBuf::from,
    )
}

/// What an event is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EventKind {
    /// A message started in the bytes a process wrote or read.
    Message,
    /// A connection to the bus refused by a rule.
    Refused,
    /// Where a message was due the bytes weren't one, so that direction of
    /// that socket wasn't followed again until a write or read started
    /// with one.
    Lost,
}

/// One event, as the in-kernel program wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Event {
    pub kind: EventKind,
    /// When the write or read ended.
    pub at_ns: u64,
    /// When it began: A message becomes readable at some moment between the
    /// two stamps of its write.
    pub begun_ns: u64,
    /// True for a write, false for a read.
    pub sent: bool,
    /// The process that wrote or read.
    pub pid: u32,
    pub cgroup: u64,
    /// The socket written or read, and its peer, as the kernel's own
    /// addresses: Used only to pair the two ends of a connection, never shown.
    pub sock: u64,
    pub peer: u64,
    /// Where in that direction's bytes the message starts, from when the
    /// hooks first saw the socket.
    pub offset: u64,
    pub bus: u32,
    pub serial: u32,
    pub reply_serial: u32,
    /// The message's length, header and body.
    pub length: u32,
    pub msg_type: u8,
    pub flags: u8,
}

/// Reading an event as the program lays it out in the ring.
#[cfg_attr(
    all(not(feature = "kernel"), not(test)),
    expect(
        dead_code,
        reason = "read from the ring by the hooks, built with the kernel feature"
    )
)]
mod ring {
    use super::{Event, EventKind};

    /// The size of one event in the ring: `struct event` in the program.
    pub(crate) const EVENT_SIZE: usize = 72;

    fn u64_at(b: &[u8], at: usize) -> u64 {
        let mut a = [0u8; 8];
        a.copy_from_slice(&b[at..at + 8]);
        u64::from_ne_bytes(a)
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        let mut a = [0u8; 4];
        a.copy_from_slice(&b[at..at + 4]);
        u32::from_ne_bytes(a)
    }

    impl Event {
        /// An event from the ring's bytes, laid out as `struct event`.
        pub(crate) fn parse(b: &[u8]) -> Option<Self> {
            if b.len() < EVENT_SIZE {
                return None;
            }
            let kind = match b[60] {
                1 => EventKind::Message,
                2 => EventKind::Refused,
                3 => EventKind::Lost,
                _ => return None,
            };
            Some(Self {
                kind,
                at_ns: u64_at(b, 0),
                begun_ns: u64_at(b, 64),
                sock: u64_at(b, 8),
                peer: u64_at(b, 16),
                cgroup: u64_at(b, 24),
                offset: u64_at(b, 32),
                pid: u32_at(b, 40),
                bus: u32_at(b, 44),
                serial: u32_at(b, 48),
                reply_serial: u32_at(b, 52),
                length: u32_at(b, 56),
                sent: b[61] == 0,
                msg_type: b[62],
                flags: b[63],
            })
        }
    }
}

impl Event {
    pub(crate) fn type_name(&self) -> &'static str {
        match self.msg_type {
            1 => "method_call",
            2 => "method_return",
            3 => "error",
            4 => "signal",
            _ => "invalid",
        }
    }

    fn record(&self) -> Record {
        let (member, role) = match (self.kind, self.sent) {
            (EventKind::Message, true) => ("message", "sent"),
            (EventKind::Message, false) => ("message", "received"),
            (EventKind::Refused, _) => ("refused", "refused"),
            (EventKind::Lost, true) => ("lost", "sent"),
            (EventKind::Lost, false) => ("lost", "received"),
        };
        let mut r = Record::observed_at(
            (DESCRIPTOR.id, DESCRIPTOR.prefix),
            member,
            Kind::Event,
            Native::Map(vec![
                (
                    "direction".to_owned(),
                    Native::Str(if self.sent { "sent" } else { "received" }.to_owned()),
                ),
                ("pid".to_owned(), Native::U32(self.pid)),
                ("cgroup".to_owned(), Native::U64(self.cgroup)),
                ("sock".to_owned(), Native::U64(self.sock)),
                ("peer".to_owned(), Native::U64(self.peer)),
                ("offset".to_owned(), Native::U64(self.offset)),
                ("serial".to_owned(), Native::U32(self.serial)),
                ("reply_serial".to_owned(), Native::U32(self.reply_serial)),
                ("length".to_owned(), Native::U32(self.length)),
                ("type".to_owned(), Native::Str(self.type_name().to_owned())),
                ("flags".to_owned(), Native::U32(u32::from(self.flags))),
            ]),
            self.at_ns,
        );
        r.stamps.push(Stamp {
            clock: ClockSource::KernelMonotonic,
            value_ns: self.at_ns,
            role: role.to_owned(),
        });
        r.stamps.push(Stamp {
            clock: ClockSource::KernelMonotonic,
            value_ns: self.begun_ns,
            role: format!("{role} begun"),
        });
        r
    }
}

/// What a recorder asks the service.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Ask {
    /// `watch`: Start keeping this bus's events. `events`: This bus's events
    /// from `from_ns` to `to_ns`. `status`: What the service holds.
    #[serde(rename = "ask")]
    pub what: String,
    /// The bus's socket: A path, or `@name` for an abstract one.
    #[serde(default)]
    pub bus_path: Option<String>,
    #[serde(default)]
    pub from_ns: Option<u64>,
    #[serde(default)]
    pub to_ns: Option<u64>,
}

/// The service's first line to a recorder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Reply {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub refused: Option<String>,
    /// After `events`: How many events follow, one JSON line each.
    #[serde(default)]
    pub events: Option<u64>,
    /// After `events`: What the hooks counted that bears on the events, for
    /// the record: Events the ring had no room for, and places a message was
    /// due and wasn't found.
    #[serde(default)]
    pub dropped: Option<u64>,
    #[serde(default)]
    pub lost: Option<u64>,
    #[serde(default)]
    pub status: Option<serde_json::Value>,
}

/// The socket of a bus address, as the hooks know it: `unix:path=` gives a
/// path, `unix:abstract=` an `@` name. Other transports have no local socket.
pub(crate) fn socket_of_address(address: &str) -> Option<String> {
    address.split(';').find_map(|one| {
        let rest = one.strip_prefix("unix:")?;
        rest.split(',').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            match k {
                "path" => Some(unescape(v)),
                "abstract" => Some(format!("@{}", unescape(v))),
                _ => None,
            }
        })
    })
}

/// The socket of the bus a recording is of: What the address says, from the
/// environment for the session and system buses as the libraries read it,
/// or the standard place. The accessibility bus's address is asked of the
/// session bus, so it has none here.
pub(crate) fn socket_of_target(target: &crate::transport::bus::Target) -> Option<String> {
    use crate::transport::bus::Target;
    let address = match target {
        Target::Session => std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().or_else(|| {
            std::env::var("XDG_RUNTIME_DIR")
                .ok()
                .map(|d| format!("unix:path={d}/bus"))
        })?,
        Target::System => std::env::var("DBUS_SYSTEM_BUS_ADDRESS")
            .unwrap_or_else(|_| "unix:path=/run/dbus/system_bus_socket".to_owned()),
        Target::Address(a) => a.clone(),
        Target::Accessibility => return None,
    };
    socket_of_address(&address)
}

/// D-Bus addresses escape bytes as `%xx`.
fn unescape(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(x) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(x);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Why an exchange with the service fell short, as a mechanism's status.
type Short = (OutcomeStatus, String);

fn exchange(ask: &Ask) -> Result<(Reply, BufReader<UnixStream>), Short> {
    let path = socket_path();
    let failed = |m: String| (OutcomeStatus::Failed, m);
    let mut stream = UnixStream::connect(&path).map_err(|e| {
        (
            OutcomeStatus::NotAvailable,
            format!(
                "the kernel part isn't running: {} couldn't be reached ({e}). It's `dbuskeep kernel`, \
                 built with the kernel feature",
                path.display()
            ),
        )
    })?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut line = serde_json::to_vec(ask).map_err(|e| failed(e.to_string()))?;
    line.push(b'\n');
    stream
        .write_all(&line)
        .map_err(|e| failed(format!("the kernel part couldn't be asked: {e}")))?;
    let mut lines = BufReader::new(stream);
    let mut first = String::new();
    lines
        .read_line(&mut first)
        .map_err(|e| failed(format!("the kernel part didn't answer: {e}")))?;
    let reply: Reply = serde_json::from_str(first.trim())
        .map_err(|e| failed(format!("the kernel part's answer couldn't be read: {e}")))?;
    if let Some(why) = &reply.refused {
        return Err((
            OutcomeStatus::Refused,
            format!("the kernel part refused: {why}"),
        ));
    }
    Ok((reply, lines))
}

/// Ask the service to keep this bus's events from now on.
pub(crate) fn watch(bus_path: &str) -> Result<(), Short> {
    exchange(&Ask {
        what: "watch".to_owned(),
        bus_path: Some(bus_path.to_owned()),
        from_ns: None,
        to_ns: None,
    })
    .map(|_| ())
}

/// What the service holds.
pub(crate) fn status() -> Result<serde_json::Value, Short> {
    exchange(&Ask {
        what: "status".to_owned(),
        bus_path: None,
        from_ns: None,
        to_ns: None,
    })
    .map(|(r, _)| r.status.unwrap_or(serde_json::Value::Null))
}

/// This bus's events between two stamps, as records, and what the read
/// found, for the capture's account of its mechanisms.
pub(crate) fn collect(
    bus_path: &str,
    from_ns: u64,
    to_ns: u64,
    started: Stamp,
) -> (Vec<Record>, DissectorOutcome) {
    let got = exchange(&Ask {
        what: "events".to_owned(),
        bus_path: Some(bus_path.to_owned()),
        from_ns: Some(from_ns),
        to_ns: Some(to_ns),
    });
    let (reply, lines) = match got {
        Ok(x) => x,
        Err((status, why)) => {
            return (
                Vec::new(),
                DESCRIPTOR.outcome(status, 0, Some(why), started),
            );
        }
    };
    let mut records = Vec::new();
    let mut unreadable = 0u64;
    for line in lines.lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<Event>(&line) {
            Ok(e) => records.push(e.record()),
            Err(_) => unreadable += 1,
        }
    }
    let expected = reply.events.unwrap_or(0);
    let got = records.len() as u64;
    let mut detail = format!(
        "{got} events from the kernel's hooks on {bus_path}, each stamped by the kernel at the end of the \
         write or read on CLOCK_MONOTONIC"
    );
    let (dropped, lost) = (reply.dropped.unwrap_or(0), reply.lost.unwrap_or(0));
    if dropped > 0 {
        let _ = write!(
            detail,
            "; {dropped} events found no room in the ring while this service ran, on any bus"
        );
    }
    if lost > 0 {
        let _ = write!(
            detail,
            "; {lost} times where a message was due the bytes weren't one, on any bus"
        );
    }
    let status = if got == expected && unreadable == 0 {
        OutcomeStatus::Ran
    } else {
        let _ = write!(
            detail,
            "; the service said {expected} would follow and {got} were read, {unreadable} unreadable"
        );
        OutcomeStatus::Failed
    };
    let n = records.len();
    (
        records,
        DESCRIPTOR.outcome(status, n, Some(detail), started),
    )
}

#[cfg(test)]
mod tests {
    use super::ring::EVENT_SIZE;
    use super::*;

    fn raw(kind: u8, sent: bool) -> Vec<u8> {
        let mut b = vec![0u8; EVENT_SIZE];
        b[0..8].copy_from_slice(&1234u64.to_ne_bytes());
        b[8..16].copy_from_slice(&0xaau64.to_ne_bytes());
        b[16..24].copy_from_slice(&0xbbu64.to_ne_bytes());
        b[40..44].copy_from_slice(&77u32.to_ne_bytes());
        b[44..48].copy_from_slice(&1u32.to_ne_bytes());
        b[48..52].copy_from_slice(&9u32.to_ne_bytes());
        b[52..56].copy_from_slice(&4u32.to_ne_bytes());
        b[56..60].copy_from_slice(&120u32.to_ne_bytes());
        b[60] = kind;
        b[61] = u8::from(!sent);
        b[62] = 2;
        b[64..72].copy_from_slice(&1200u64.to_ne_bytes());
        b
    }

    #[test]
    fn an_event_is_read_as_the_program_lays_it_out() {
        let e = Event::parse(&raw(1, true)).expect("an event");
        assert_eq!(e.kind, EventKind::Message);
        assert!(e.sent);
        assert_eq!((e.at_ns, e.sock, e.peer, e.pid), (1234, 0xaa, 0xbb, 77));
        assert_eq!(e.begun_ns, 1200);
        assert_eq!((e.bus, e.serial, e.reply_serial, e.length), (1, 9, 4, 120));
        assert_eq!(e.type_name(), "method_return");
        assert!(!Event::parse(&raw(2, false)).expect("an event").sent);
        assert_eq!(Event::parse(&raw(9, true)), None);
        assert_eq!(Event::parse(&[0u8; 10]), None);
    }

    #[test]
    fn a_bus_address_gives_its_socket() {
        assert_eq!(
            socket_of_address("unix:path=/run/user/1000/bus").as_deref(),
            Some("/run/user/1000/bus")
        );
        assert_eq!(
            socket_of_address("tcp:host=x;unix:abstract=/tmp/dbus-AbC,guid=1").as_deref(),
            Some("@/tmp/dbus-AbC")
        );
        assert_eq!(
            socket_of_address("unix:path=/tmp/a%20b").as_deref(),
            Some("/tmp/a b")
        );
        assert_eq!(socket_of_address("tcp:host=localhost,port=1"), None);
    }
}
