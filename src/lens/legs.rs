//! The caller's acts and a recording of the same calls, joined: Each call's
//! three legs.
//!
//! `dbusdo` stamps a call when it sends it and when it reads its answer.
//! A recording beside it stamps the bus passing the call on and the bus
//! passing the answer on. On one machine and boot all four are readings of
//! one monotonic clock. The two figures agree when the bus's span is no
//! longer than the caller's, to within the recording's stated uncertainty:
//! A comparison of durations, which doesn't depend on how late the recorder
//! read. The difference is both trips across the socket together. How it
//! splits into the way out and the way back depends on how late the
//! recorder read each message, which the same calls bound from below.

use std::collections::HashMap;
use std::fmt::Write;

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::calls::{self, span};
use crate::lens::traffic::{self, BUS};
use crate::record::Native;
use crate::timing::{ClockSource, Distribution};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Leg {
    pub serial: u32,
    /// Sent at the caller, to the bus passing the call on.
    pub out_ns: i64,
    /// The bus passing the call on, to the bus passing the answer on.
    pub bus_ns: u64,
    /// The bus passing the answer on, to the caller reading it.
    pub back_ns: i64,
    /// Sent to read, at the caller.
    pub caller_ns: u64,
    /// Both trips together: The caller's figure less the bus's.
    pub trips_ns: i64,
    /// The recorder read the answer after the caller did, beyond the
    /// uncertainty, by this: Its stamp is late by at least this much, since
    /// an answer passes the bus before it reaches the caller.
    pub late_ns: u64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Legs {
    pub acts: usize,
    pub joined: usize,
    pub calls: Vec<Leg>,
    /// How far each of the recording's stamps can be from the truth.
    pub uncertainty_ns: u64,
    /// Calls whose span at the bus is longer than at the caller, beyond the
    /// uncertainty and what the recorder's late reading of the answer
    /// explains. A call's span at the bus can't truly be longer, so each is
    /// the recorder's own error on that call.
    pub disagree: usize,
    /// Calls whose answer the recorder read late, judged by their span at the
    /// bus less that lateness, and the most any was late by.
    pub corrected: usize,
    pub corrected_by_ns: u64,
    /// Each of the bus's percentiles judged, from the minimum to
    /// `judged_to`, is no longer than the caller's same one, within the
    /// uncertainty. The maximum is one call, and its error is that call's: It
    /// is reported, not judged.
    pub distributions_agree: bool,
    /// The highest percentile judged: One with at least ten calls above it,
    /// so a few late stamps can't decide it. The 95th from 200 calls, the
    /// 99th from 1,000.
    pub judged_to: u64,
    /// The recorder read an answer after the caller had, by up to this: Its
    /// stamps run late by at least this much, so the split of the two trips
    /// is known only to within it.
    pub reader_late_ns: u64,
    /// The most a call's span at the bus was longer than at the caller.
    pub worst_excess_ns: u64,
    pub trips: Option<Distribution>,
    pub caller: Option<Distribution>,
    pub bus: Option<Distribution>,
    pub out: Option<Distribution>,
    pub back: Option<Distribution>,
    /// Why the two couldn't be joined, when they couldn't.
    pub refused: Option<String>,
}

fn stamp(r: &crate::record::Record, role: &str) -> Option<u64> {
    r.stamps
        .iter()
        .find(|s| s.role == role && s.clock == ClockSource::InstrumentArrival)
        .map(|s| s.value_ns)
}

/// The two captures are on one clock: One machine and one boot.
fn same_clock(a: &Capture, b: &Capture) -> Result<(), String> {
    let (x, y) = (&a.clock, &b.clock);
    match (&x.machine_id, &y.machine_id, &x.boot_id, &y.boot_id) {
        (Some(m1), Some(m2), Some(b1), Some(b2)) if m1 == m2 && b1 == b2 => Ok(()),
        (Some(m1), Some(m2), _, _) if m1 != m2 => {
            Err("the two captures are of two machines, whose clocks don't subtract".to_owned())
        }
        _ => Err(
            "the two captures aren't of one boot of one machine, so their clocks don't subtract"
                .to_owned(),
        ),
    }
}

fn dist(v: &[u64]) -> Option<Distribution> {
    Distribution::of_lengths(v)
}

pub(crate) fn of(recording: &Capture, acts: &Capture) -> Legs {
    let calls_acted: Vec<(&str, u32, u64, u64)> = acts
        .records
        .iter()
        .filter(|r| r.mechanism_id == "driver-acts" && r.member == "call")
        .filter_map(|r| {
            let sender = r.field("sender").and_then(Native::as_str)?;
            let serial = u32::try_from(r.field("serial").and_then(Native::as_u64)?).ok()?;
            Some((sender, serial, stamp(r, "sent")?, stamp(r, "answered")?))
        })
        .collect();
    let mut legs = Legs {
        acts: calls_acted.len(),
        joined: 0,
        calls: Vec::new(),
        uncertainty_ns: 0,
        disagree: 0,
        distributions_agree: false,
        judged_to: 50,
        corrected: 0,
        corrected_by_ns: 0,
        reader_late_ns: 0,
        worst_excess_ns: 0,
        trips: None,
        caller: None,
        bus: None,
        out: None,
        back: None,
        refused: None,
    };
    if let Err(why) = same_clock(recording, acts) {
        legs.refused = Some(why);
        return legs;
    }
    let t = traffic::read(recording);
    let found = calls::of(&t);
    let by_key: HashMap<(&str, u32), &calls::Pair<'_>> = found
        .pairs
        .iter()
        .filter_map(|p| Some(((p.call.sender.as_deref()?, p.call.serial?), p)))
        .collect();
    legs.uncertainty_ns = found
        .pairs
        .iter()
        .filter(|p| p.call.destination.as_deref() == Some(BUS) && p.answered_by_bus())
        .filter_map(calls::Pair::took_ns)
        .max()
        .unwrap_or(0);
    let u = i64::try_from(legs.uncertainty_ns).unwrap_or(i64::MAX);
    for (sender, serial, sent, answered) in calls_acted {
        let Some(pair) = by_key.get(&(sender, serial)) else {
            continue;
        };
        let Some(answer) = pair.answer else { continue };
        let (seen, replied) = (pair.call.at_ns, answer.at_ns);
        let signed =
            |a: u64, b: u64| i64::try_from(i128::from(a) - i128::from(b)).unwrap_or(i64::MAX);
        let leg = Leg {
            serial,
            out_ns: signed(seen, sent),
            bus_ns: replied.saturating_sub(seen),
            back_ns: signed(answered, replied),
            caller_ns: answered.saturating_sub(sent),
            trips_ns: signed(answered.saturating_sub(sent), replied.saturating_sub(seen)),
            late_ns: u64::try_from(-signed(answered, replied) - u).unwrap_or(0),
        };
        if leg.late_ns > 0 {
            legs.corrected += 1;
            legs.corrected_by_ns = legs.corrected_by_ns.max(leg.late_ns);
        }
        if leg.trips_ns + i64::try_from(leg.late_ns).unwrap_or(0) < -u {
            legs.disagree += 1;
        }
        legs.reader_late_ns = legs
            .reader_late_ns
            .max(u64::try_from(-leg.back_ns).unwrap_or(0));
        legs.worst_excess_ns = legs
            .worst_excess_ns
            .max(u64::try_from(-leg.trips_ns).unwrap_or(0));
        legs.calls.push(leg);
    }
    summarize(&mut legs);
    legs
}

/// The distributions of the joined calls, and whether they agree.
fn summarize(legs: &mut Legs) {
    legs.joined = legs.calls.len();
    let pos = |v: i64| u64::try_from(v.max(0)).unwrap_or(0);
    legs.caller = dist(&legs.calls.iter().map(|l| l.caller_ns).collect::<Vec<_>>());
    legs.bus = dist(&legs.calls.iter().map(|l| l.bus_ns).collect::<Vec<_>>());
    let n = legs.joined as u64;
    let enough_above = |p: u64| n * (100 - p) / 100 >= 10;
    legs.judged_to = if enough_above(99) {
        99
    } else if enough_above(95) {
        95
    } else {
        50
    };
    // The bus's spans as judged: Each less what the recorder's late reading
    // of its answer is known to have added.
    let judged = dist(
        &legs
            .calls
            .iter()
            .map(|l| l.bus_ns.saturating_sub(l.late_ns))
            .collect::<Vec<_>>(),
    );
    legs.distributions_agree = match (&legs.caller, &judged) {
        (Some(c), Some(b)) => {
            let within = |bus: u64, caller: u64| bus <= caller.saturating_add(legs.uncertainty_ns);
            within(b.min_ns, c.min_ns)
                && within(b.median_ns, c.median_ns)
                && (!enough_above(95) || within(b.p95_ns, c.p95_ns))
                && (!enough_above(99) || within(b.p99_ns, c.p99_ns))
        }
        _ => false,
    };
    legs.trips = dist(
        &legs
            .calls
            .iter()
            .map(|l| pos(l.trips_ns))
            .collect::<Vec<_>>(),
    );
    legs.out = dist(&legs.calls.iter().map(|l| pos(l.out_ns)).collect::<Vec<_>>());
    legs.back = dist(
        &legs
            .calls
            .iter()
            .map(|l| pos(l.back_ns))
            .collect::<Vec<_>>(),
    );
}

fn line(name: &str, d: Option<&Distribution>) -> String {
    d.map_or_else(
        || format!("  {name:<22} -"),
        |d| {
            format!(
                "  {name:<22} min {:>9}  median {:>9}  95th {:>9}  99th {:>9}  max {:>9}",
                span(d.min_ns),
                span(d.median_ns),
                span(d.p95_ns),
                span(d.p99_ns),
                span(d.max_ns)
            )
        },
    )
}

pub(crate) fn text(l: &Legs) -> String {
    let mut out = String::new();
    if let Some(why) = &l.refused {
        let _ = writeln!(
            out,
            "The caller's acts and the recording weren't joined: {why}."
        );
        return out;
    }
    let _ = writeln!(
        out,
        "{} of the caller's {} calls are in the recording, joined by the caller's name and the call's serial. On one \
         machine's monotonic clock:",
        l.joined, l.acts
    );
    let _ = writeln!(out, "{}", line("At the caller", l.caller.as_ref()));
    let _ = writeln!(out, "{}", line("At the bus", l.bus.as_ref()));
    let _ = writeln!(out, "{}", line("Both trips together", l.trips.as_ref()));
    let _ = writeln!(
        out,
        "\nAt the caller is from sending the call to reading its answer; at the bus, from the bus passing the call on \
         to it passing the answer on, as the recorder saw them, each good to ± {}. Both trips together are the first \
         less the second: The call's way to the bus and the answer's way back.",
        span(l.uncertainty_ns)
    );
    if l.distributions_agree {
        let _ = writeln!(
            out,
            "The distributions agree: At each percentile, minimum to the {}, the span at the bus is no longer than at \
             the caller, within that. {}{}The maximum is one call, and any error on it is that call's.",
            if l.judged_to == 50 {
                "median".to_owned()
            } else {
                format!("{}th", l.judged_to)
            },
            if l.judged_to < 99 {
                format!(
                    "A percentile is judged with at least ten calls above it, so a few late stamps can't decide it: The \
                     99th needs 1,000 calls, these are {}. ",
                    l.joined
                )
            } else {
                String::new()
            },
            if l.corrected > 0 {
                format!(
                    "{} calls' answers the recorder read after the caller did, by up to {}: Each is judged by its span \
                     at the bus less that, the least its stamp was late by. ",
                    l.corrected,
                    span(l.corrected_by_ns)
                )
            } else {
                String::new()
            }
        );
    } else {
        let _ = writeln!(
            out,
            "The distributions don't agree: At some percentile the span at the bus is longer than at the caller, by more than that."
        );
    }
    if l.disagree > 0 {
        let _ = writeln!(
            out,
            "{} of the {} calls read longer at the bus than at the caller, by up to {}. A call's span at the bus can't \
             truly be longer, so that is how far the recorder's two stamps of one call can be off, when its reader is \
             scheduled late for one of them: The real uncertainty of a single call's figure at the bus.",
            l.disagree,
            l.joined,
            span(l.worst_excess_ns)
        );
    }
    let _ = writeln!(
        out,
        "How the trips split between the way out and the way back isn't known better than {}: The recorder read some \
         answers that long after the caller did, so its stamps run late by at least that.",
        span(l.reader_late_ns)
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legs_of(n: usize, late: usize) -> Legs {
        let mut legs = Legs {
            acts: n,
            joined: 0,
            calls: (0..n)
                .map(|i| {
                    // A late stamp puts the bus's span past the caller's.
                    let bus = if i < late { 500_000 } else { 50_000 };
                    Leg {
                        serial: u32::try_from(i).unwrap_or(0),
                        out_ns: 25_000,
                        bus_ns: bus,
                        back_ns: 25_000,
                        caller_ns: 100_000,
                        trips_ns: 100_000 - i64::try_from(bus).unwrap_or(0),
                        late_ns: 0,
                    }
                })
                .collect(),
            uncertainty_ns: 10_000,
            disagree: 0,
            corrected: 0,
            corrected_by_ns: 0,
            distributions_agree: false,
            judged_to: 50,
            reader_late_ns: 0,
            worst_excess_ns: 0,
            trips: None,
            caller: None,
            bus: None,
            out: None,
            back: None,
            refused: None,
        };
        summarize(&mut legs);
        legs
    }

    #[test]
    fn a_percentile_is_judged_only_with_ten_calls_above_it() {
        // 200 calls, 3 stamped late: The 99th rests on two calls and isn't judged.
        let l = legs_of(200, 3);
        assert_eq!(l.judged_to, 95);
        assert!(l.distributions_agree);
        // 1,000 calls, 3% stamped late: The 99th has ten above it and is judged.
        let l = legs_of(1000, 30);
        assert_eq!(l.judged_to, 99);
        assert!(!l.distributions_agree);
        // Too few for the 95th: Only the minimum and the median.
        assert_eq!(legs_of(100, 0).judged_to, 50);
    }

    #[test]
    fn an_answer_read_late_is_judged_less_its_lateness() {
        // A quarter of 200 calls with the answer read 450 µs after the caller
        // had it: Late by that much at least, so judged by 50 µs, and agreeing.
        let mut l = legs_of(200, 50);
        for c in l.calls.iter_mut().take(50) {
            c.back_ns = -450_000;
            c.late_ns = 450_000 - 10_000;
        }
        summarize(&mut l);
        assert!(l.distributions_agree, "{:?}", l.bus);
    }
}
