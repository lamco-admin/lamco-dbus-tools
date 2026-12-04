//! A call's time split at every socket it crossed, from the kernel's stamps:
//! The time in the bus apart from the time in the service.
//!
//! This lens needs the `kernel-sockets` mechanism, from a recording made
//! with `--kernel`, and says so when the recording hasn't it. Joined to the
//! calls `dbusdo` made, each call is followed through eight stamps, each the
//! end of a write or a read on one socket:
//!
//! 1. The caller writes the call.
//! 2. The bus reads it.
//! 3. The bus writes it to the service.
//! 4. The service reads it.
//! 5. The service writes its answer.
//! 6. The bus reads that.
//! 7. The bus writes it to the caller.
//! 8. The caller reads it.
//!
//! The seven gaps between them sum to the kernel's span of the call, from
//! the caller's write to its read. `dbusdo` stamps before it writes and
//! after it reads, so that span lies inside the caller's own: The caller's
//! figure less the kernel's span is the caller's own time, building the call
//! and handling the answer. A call whose kernel span reaches outside the
//! caller's span was joined wrongly, and is counted, not shown.
//!
//! Each stamp is the end of its write or read. A message becomes readable at
//! some moment during its write, so a read can end before the write that fed
//! it does: Each gap from a write to its read is known to within that
//! write's own length, which is stated.

use std::collections::HashMap;
use std::fmt::Write;

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::calls::span;
use crate::record::{Native, Record};
use crate::timing::{ClockSource, Distribution};

/// The seven gaps, in order, as the text names them.
pub(crate) const GAPS: [&str; 7] = [
    "caller to bus",
    "in the bus, the call",
    "bus to service",
    "in the service",
    "service to bus",
    "in the bus, the answer",
    "bus to caller",
];

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Split {
    pub serial: u32,
    /// The seven gaps, signed: A read can end before the write feeding it.
    pub gaps_ns: [i64; 7],
    /// From the caller's write ending to its read ending.
    pub kernel_ns: u64,
    /// From the caller's write beginning to its read ending: The span that
    /// must lie inside the caller's.
    pub kernel_whole_ns: u64,
    pub caller_ns: u64,
    /// The caller's own time: Its figure less the kernel's whole span.
    pub own_ns: u64,
    /// The longest of the four writes: How far a write-to-read gap can be
    /// from when the message became readable.
    pub write_ns: u64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Splits {
    pub acts: usize,
    pub split: Vec<Split>,
    /// Calls whose eight stamps weren't all found.
    pub incomplete: usize,
    /// Calls whose kernel span reached outside the caller's: Joined wrongly.
    pub outside: usize,
    /// The bus's two parts together, and the service's, of every call split.
    pub bus: Option<Distribution>,
    pub service: Option<Distribution>,
    pub sockets: Option<Distribution>,
    pub own: Option<Distribution>,
    pub caller: Option<Distribution>,
    pub gaps: Vec<Option<Distribution>>,
    pub most_write_ns: u64,
}

#[derive(Debug, Clone, Copy)]
struct K {
    sent: bool,
    pid: u32,
    sock: u64,
    peer: u64,
    serial: u32,
    reply_serial: u32,
    msg_type: u8,
    at: u64,
    begun: u64,
}

fn kernel_stamp(r: &Record, sent: bool, begun: bool) -> Option<u64> {
    let role = match (sent, begun) {
        (true, false) => "sent",
        (true, true) => "sent begun",
        (false, false) => "received",
        (false, true) => "received begun",
    };
    r.stamps
        .iter()
        .find(|s| s.clock == ClockSource::KernelMonotonic && s.role == role)
        .map(|s| s.value_ns)
}

fn events(c: &Capture) -> Vec<K> {
    c.records
        .iter()
        .filter(|r| r.mechanism_id == crate::kernel::DESCRIPTOR.id && r.member == "message")
        .filter_map(|r| {
            let sent = r.field("direction").and_then(Native::as_str)? == "sent";
            let u = |k: &str| r.field(k).and_then(Native::as_u64);
            let msg_type = match r.field("type").and_then(Native::as_str)? {
                "method_call" => 1,
                "method_return" => 2,
                "error" => 3,
                "signal" => 4,
                _ => 0,
            };
            Some(K {
                sent,
                pid: u32::try_from(u("pid")?).ok()?,
                sock: u("sock")?,
                peer: u("peer")?,
                serial: u32::try_from(u("serial")?).ok()?,
                reply_serial: u32::try_from(u("reply_serial")?).ok()?,
                msg_type,
                at: kernel_stamp(r, sent, false)?,
                begun: kernel_stamp(r, sent, true)?,
            })
        })
        .collect()
}

/// Whether a recording has the kernel's stamps at all.
pub(crate) fn has_kernel(c: &Capture) -> bool {
    c.records
        .iter()
        .any(|r| r.mechanism_id == crate::kernel::DESCRIPTOR.id)
}

fn signed(a: u64, b: u64) -> i64 {
    i64::try_from(i128::from(a) - i128::from(b)).unwrap_or(i64::MAX)
}

/// The eight stamps of one call, when all are there.
fn follow(
    all: &[K],
    by_serial: &HashMap<u32, Vec<usize>>,
    pid: u32,
    serial: u32,
    sent: u64,
) -> Option<[K; 8]> {
    let of = |s: u32| by_serial.get(&s).into_iter().flatten().map(|&i| all[i]);
    // 1: The caller's write of the call, the first after it stamped sending.
    let w1 = of(serial)
        .filter(|k| k.sent && k.pid == pid && k.msg_type == 1 && k.begun >= sent)
        .min_by_key(|k| k.at)?;
    // 2: The bus's read of it, on the bus's side of the caller's connection.
    let r2 = of(serial).find(|k| !k.sent && k.sock == w1.peer && k.msg_type == 1)?;
    let bus = r2.pid;
    // 5, 6, 7: The service's answer, the one the bus passed to this caller.
    let (w5, r6, w7) = all
        .iter()
        .filter(|k| k.sent && k.pid != bus && k.msg_type >= 2 && k.msg_type <= 3)
        .filter(|k| k.reply_serial == serial && k.at >= r2.at)
        .find_map(|w5| {
            let w7 = of(w5.serial).find(|k| {
                k.sent && k.pid == bus && k.sock == w1.peer && k.reply_serial == serial
            })?;
            let r6 = of(w5.serial).find(|k| !k.sent && k.sock == w5.peer)?;
            Some((*w5, r6, w7))
        })?;
    // 3, 4: The bus's write of the call to that service, and the service's read.
    let w3 = of(serial).find(|k| k.sent && k.pid == bus && k.sock == w5.peer && k.msg_type == 1)?;
    let r4 = of(serial).find(|k| !k.sent && k.sock == w5.sock && k.msg_type == 1)?;
    // 8: The caller's read of the answer.
    let r8 = of(w5.serial).find(|k| !k.sent && k.sock == w1.sock && k.reply_serial == serial)?;
    Some([w1, r2, w3, r4, w5, r6, w7, r8])
}

pub(crate) fn of(recording: &Capture, acts: &Capture) -> Splits {
    let all = events(recording);
    let mut by_serial: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, k) in all.iter().enumerate() {
        by_serial.entry(k.serial).or_default().push(i);
    }
    let acted: Vec<(u32, u32, u64, u64)> = acts
        .records
        .iter()
        .filter(|r| r.mechanism_id == "driver-acts" && r.member == "call")
        .filter_map(|r| {
            let pid = u32::try_from(r.field("pid").and_then(Native::as_u64)?).ok()?;
            let serial = u32::try_from(r.field("serial").and_then(Native::as_u64)?).ok()?;
            let stamp = |role: &str| {
                r.stamps
                    .iter()
                    .find(|s| s.role == role && s.clock == ClockSource::InstrumentArrival)
                    .map(|s| s.value_ns)
            };
            Some((pid, serial, stamp("sent")?, stamp("answered")?))
        })
        .collect();
    let mut out = Splits {
        acts: acted.len(),
        split: Vec::new(),
        incomplete: 0,
        outside: 0,
        bus: None,
        service: None,
        sockets: None,
        own: None,
        caller: None,
        gaps: Vec::new(),
        most_write_ns: 0,
    };
    for (pid, serial, sent, answered) in acted {
        let Some(k) = follow(&all, &by_serial, pid, serial, sent) else {
            out.incomplete += 1;
            continue;
        };
        if k[7].at > answered || k[0].begun < sent {
            out.outside += 1;
            continue;
        }
        let mut gaps_ns = [0i64; 7];
        for (i, g) in gaps_ns.iter_mut().enumerate() {
            *g = signed(k[i + 1].at, k[i].at);
        }
        let write_ns = [k[0], k[2], k[4], k[6]]
            .iter()
            .map(|w| w.at.saturating_sub(w.begun))
            .max()
            .unwrap_or(0);
        let whole = k[7].at.saturating_sub(k[0].begun);
        let caller_ns = answered.saturating_sub(sent);
        out.most_write_ns = out.most_write_ns.max(write_ns);
        out.split.push(Split {
            serial,
            gaps_ns,
            kernel_ns: k[7].at.saturating_sub(k[0].at),
            kernel_whole_ns: whole,
            caller_ns,
            own_ns: caller_ns.saturating_sub(whole),
            write_ns,
        });
    }
    let positive = |f: &dyn Fn(&Split) -> i64| -> Option<Distribution> {
        let v: Vec<u64> = out
            .split
            .iter()
            .map(|s| u64::try_from(f(s).max(0)).unwrap_or(0))
            .collect();
        Distribution::of_lengths(&v)
    };
    out.bus = positive(&|s| s.gaps_ns[1] + s.gaps_ns[5]);
    out.service = positive(&|s| s.gaps_ns[3]);
    out.sockets = positive(&|s| s.gaps_ns[0] + s.gaps_ns[2] + s.gaps_ns[4] + s.gaps_ns[6]);
    out.own = positive(&|s| i64::try_from(s.own_ns).unwrap_or(i64::MAX));
    out.caller = positive(&|s| i64::try_from(s.caller_ns).unwrap_or(i64::MAX));
    out.gaps = (0..7).map(|i| positive(&|s| s.gaps_ns[i])).collect();
    out
}

fn line(name: &str, d: Option<&Distribution>) -> String {
    d.map_or_else(
        || format!("    {name}: none"),
        |d| {
            format!(
                "    {name}: median {}, 95th {}, max {}",
                span(d.median_ns),
                span(d.p95_ns),
                span(d.max_ns)
            )
        },
    )
}

pub(crate) fn text(s: &Splits) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "\nSplit by the kernel's stamps at each socket: {} of {} calls followed through all eight{}{}.",
        s.split.len(),
        s.acts,
        if s.incomplete > 0 {
            format!("; {} missing a stamp", s.incomplete)
        } else {
            String::new()
        },
        if s.outside > 0 {
            format!(
                "; {} whose stamps fell outside the caller's span, joined wrongly and left out",
                s.outside
            )
        } else {
            String::new()
        }
    );
    if s.split.is_empty() {
        return out;
    }
    let _ = writeln!(out, "{}", line("in the bus, both ways", s.bus.as_ref()));
    let _ = writeln!(out, "{}", line("in the service", s.service.as_ref()));
    let _ = writeln!(
        out,
        "{}",
        line("across the four sockets", s.sockets.as_ref())
    );
    let _ = writeln!(out, "{}", line("the caller's own time", s.own.as_ref()));
    let _ = writeln!(out, "{}", line("the caller's figure", s.caller.as_ref()));
    let _ = writeln!(out, "  Each gap:");
    for (name, d) in GAPS.iter().zip(&s.gaps) {
        let _ = writeln!(
            out,
            "{}",
            line(name, d.as_ref()).replacen("    ", "      ", 1)
        );
    }
    let _ = writeln!(
        out,
        "  Every call's eight stamps lie inside its span at the caller, which sums its own time and the kernel's \
         span. A gap from a write to its read is known to within that write's length, at most {} here.",
        span(s.most_write_ns)
    );
    out
}
