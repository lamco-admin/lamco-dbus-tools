//! Calls and their answers: Each call paired with its reply or error, and
//! the time between them as distributions by destination and method.
//!
//! A pair is exact: The call's sender and serial against the answer's
//! destination and reply serial. Each figure spans "the bus passed on the
//! call" to "the bus passed on the answer", as the recorder read them. It
//! holds the bus's own queueing, the service waking and the service
//! working, and a monitor can't tell those apart.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use serde::Serialize;

use crate::lens::traffic::{BUS, Kind, Msg, Traffic};
use crate::timing::Distribution;

/// One call and what answered it.
#[derive(Debug, Clone)]
pub(crate) struct Pair<'a> {
    pub call: &'a Msg,
    pub answer: Option<&'a Msg>,
}

impl Pair<'_> {
    /// From the call to its answer, when it had one.
    pub(crate) fn took_ns(&self) -> Option<u64> {
        self.answer.map(|a| a.at_ns.saturating_sub(self.call.at_ns))
    }

    /// The bus itself answered: It was the destination, or it refused or
    /// couldn't deliver the call.
    pub(crate) fn answered_by_bus(&self) -> bool {
        self.answer
            .is_some_and(|a| a.sender.as_deref() == Some(BUS))
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Calls<'a> {
    /// Every call that asked for a reply, in the order seen.
    pub pairs: Vec<Pair<'a>>,
    /// Calls that asked for no reply.
    pub no_reply_asked: usize,
    /// Answers whose call isn't in the capture: Made before it began, or
    /// not taken by its rules.
    pub answers_without_call: usize,
    /// The shortest time from a call the bus answered itself to its answer.
    pub floor_ns: Option<u64>,
}

pub(crate) fn of(traffic: &Traffic) -> Calls<'_> {
    let mut calls = Calls::default();
    let mut open: HashMap<(&str, u32), usize> = HashMap::new();
    for msg in &traffic.msgs {
        match msg.kind {
            Kind::Call if msg.no_reply_expected() => calls.no_reply_asked += 1,
            Kind::Call => {
                if let (Some(sender), Some(serial)) = (msg.sender.as_deref(), msg.serial) {
                    open.insert((sender, serial), calls.pairs.len());
                    calls.pairs.push(Pair {
                        call: msg,
                        answer: None,
                    });
                }
            }
            Kind::Return | Kind::Error => {
                let key = msg.destination.as_deref().zip(msg.reply_serial);
                match key.and_then(|k| open.remove(&k)) {
                    Some(i) => calls.pairs[i].answer = Some(msg),
                    None => calls.answers_without_call += 1,
                }
            }
            _ => {}
        }
    }
    calls.floor_ns = calls
        .pairs
        .iter()
        .filter(|p| p.call.destination.as_deref() == Some(BUS) && p.answered_by_bus())
        .filter_map(Pair::took_ns)
        .min();
    calls
}

/// How the figures are grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum By {
    /// Destination and method together.
    Both,
    Method,
    Destination,
}

/// One group's figures.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Row {
    pub destination: Option<String>,
    pub method: Option<String>,
    pub calls: usize,
    pub replies: usize,
    pub errors: usize,
    /// Calls with no answer by the end.
    pub unanswered: usize,
    /// Calls that allowed the service to ask a person. They're in the
    /// figures: The flag allows a prompt and doesn't say one happened, and
    /// some callers, busctl among them, set it on every call.
    pub may_have_waited_on_a_person: usize,
    /// The records of the call and answer that took longest.
    pub slowest: Option<(usize, usize)>,
    pub distribution: Option<Distribution>,
}

/// The figures for each group, the slowest at the 99th percentile first.
pub(crate) fn rows(calls: &Calls<'_>, by: By) -> Vec<Row> {
    let mut groups: BTreeMap<(Option<String>, Option<String>), Vec<&Pair<'_>>> = BTreeMap::new();
    for pair in &calls.pairs {
        let destination = pair.call.destination.clone();
        let method = Some(pair.call.method());
        let key = match by {
            By::Both => (destination, method),
            By::Method => (None, method),
            By::Destination => (destination, None),
        };
        groups.entry(key).or_default().push(pair);
    }
    let mut rows: Vec<Row> = groups
        .into_iter()
        .map(|((destination, method), pairs)| {
            let person = pairs
                .iter()
                .filter(|p| p.call.may_wait_on_a_person() && !p.answered_by_bus())
                .count();
            let timed: Vec<&&Pair<'_>> = pairs.iter().collect();
            let lengths: Vec<u64> = timed.iter().filter_map(|p| p.took_ns()).collect();
            let slowest = timed
                .iter()
                .filter_map(|p| Some((p.took_ns()?, p.call.record, p.answer?.record)))
                .max()
                .map(|(_, c, a)| (c, a));
            Row {
                destination,
                method,
                calls: pairs.len(),
                replies: pairs
                    .iter()
                    .filter(|p| p.answer.is_some_and(|a| a.kind == Kind::Return))
                    .count(),
                errors: pairs
                    .iter()
                    .filter(|p| p.answer.is_some_and(|a| a.kind == Kind::Error))
                    .count(),
                unanswered: pairs.iter().filter(|p| p.answer.is_none()).count(),
                may_have_waited_on_a_person: person,
                slowest,
                distribution: Distribution::of_lengths(&lengths),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        let p = |r: &Row| r.distribution.as_ref().map_or(0, |d| d.p99_ns);
        p(b).cmp(&p(a)).then(b.calls.cmp(&a.calls))
    });
    rows
}

/// Every answered call's duration, for the whole capture.
pub(crate) fn overall(calls: &Calls<'_>) -> Option<Distribution> {
    let lengths: Vec<u64> = calls.pairs.iter().filter_map(Pair::took_ns).collect();
    Distribution::of_lengths(&lengths)
}

/// A length of time as a person reads it: Microseconds, milliseconds or
/// seconds, with three figures.
pub(crate) fn span(ns: u64) -> String {
    let n = ns as f64;
    if ns < 1_000 {
        format!("{ns} ns")
    } else if ns < 1_000_000 {
        let us = format!("{:.2}", n / 1e3);
        format!("{} µs", us.trim_end_matches('0').trim_end_matches('.'))
    } else if ns < 1_000_000_000 {
        format!("{:.2} ms", n / 1e6)
    } else {
        format!("{:.2} s", n / 1e9)
    }
}

/// What the timing figures span and what they rest on, for every report.
pub(crate) fn preamble(calls: &Calls<'_>, traffic: &Traffic) -> String {
    let mut out = String::new();
    let (mut replies, mut errors, mut none, mut person) = (0, 0, 0, 0);
    for p in &calls.pairs {
        match p.answer.map(|a| a.kind) {
            Some(Kind::Return) => replies += 1,
            Some(_) => errors += 1,
            None => none += 1,
        }
        person += usize::from(p.call.may_wait_on_a_person() && !p.answered_by_bus());
    }
    let _ = writeln!(
        out,
        "{} calls asked for a reply: {replies} replied, {errors} answered with an error, {none} had no answer by the end. \
         {} asked for none.",
        calls.pairs.len(),
        calls.no_reply_asked
    );
    let _ = writeln!(
        out,
        "Each figure runs {}. Times are {}.",
        spans(traffic),
        traffic.clock.basis()
    );
    match calls.floor_ns {
        Some(floor) => {
            let _ = writeln!(
                out,
                "Floor: {}, the shortest call the bus answered itself. A figure near it says only that the answer came \
                 at once.",
                span(floor)
            );
        }
        None => {
            let _ = writeln!(
                out,
                "Floor: Not known. No call the bus answered itself is in this capture."
            );
        }
    }
    if person > 0 {
        let _ = writeln!(
            out,
            "{person} calls to services allowed the service to ask a person, as for a password. They're in the figures: \
             The flag allows a prompt and doesn't say one happened, and some callers, busctl among them, set it on \
             every call. Whether a person was asked is in the permission log, which a later version reads."
        );
    }
    if calls.answers_without_call > 0 {
        let _ = writeln!(
            out,
            "{} answers have no call in the capture: It was made before the recording began, or the rules didn't \
             take it.",
            calls.answers_without_call
        );
    }
    out
}

fn dist_cells(d: Option<&Distribution>) -> [String; 5] {
    d.map_or_else(
        || {
            [
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
            ]
        },
        |d| {
            [
                span(d.min_ns),
                span(d.median_ns),
                span(d.p95_ns),
                span(d.p99_ns),
                span(d.max_ns),
            ]
        },
    )
}

/// The timing report: The preamble, the whole capture's figures, and a row
/// for each group, at most `top` of them.
/// What a call's figure spans, which depends on where the messages were read.
pub(crate) fn spans(traffic: &Traffic) -> &'static str {
    if traffic.relayed {
        "from the relay reading the call from the program to the relay reading its answer from the bus: It holds \
         the call's way to the bus, the bus's queueing, the service waking and working, and the answer's way back \
         to the relay. A different figure from a monitor's, never pooled with one"
    } else {
        "from the bus passing on the call to the bus passing on its answer, as the recorder read them: It holds the \
         bus's queueing, the service waking and the service working"
    }
}

pub(crate) fn text(calls: &Calls<'_>, traffic: &Traffic, by: By, top: usize) -> String {
    let mut out = preamble(calls, traffic);
    let all = overall(calls);
    let [min, med, p95, p99, max] = dist_cells(all.as_ref());
    let _ = writeln!(
        out,
        "\nAll answered calls: {}, min {min}, median {med}, 95th {p95}, 99th {p99}, max {max}",
        all.as_ref().map_or(0, |d| d.count)
    );
    let rows = rows(calls, by);
    if rows.is_empty() {
        return out;
    }
    let width = |f: &dyn Fn(&Row) -> String, head: &str| {
        rows.iter()
            .take(top)
            .map(|r| f(r).len())
            .max()
            .unwrap_or(0)
            .max(head.len())
    };
    let dest = |r: &Row| r.destination.clone().unwrap_or_else(|| "-".to_owned());
    let meth = |r: &Row| r.method.clone().unwrap_or_else(|| "-".to_owned());
    let (dw, mw) = (width(&dest, "DESTINATION"), width(&meth, "METHOD"));
    let _ = writeln!(
        out,
        "\n{:<dw$}  {:<mw$}  {:>6}  {:>5}  {:>9}  {:>9}  {:>9}  {:>9}  {:>9}",
        "DESTINATION", "METHOD", "CALLS", "ERR", "MIN", "MEDIAN", "95TH", "99TH", "MAX"
    );
    for row in rows.iter().take(top) {
        let [min, med, p95, p99, max] = dist_cells(row.distribution.as_ref());
        let _ = writeln!(
            out,
            "{:<dw$}  {:<mw$}  {:>6}  {:>5}  {min:>9}  {med:>9}  {p95:>9}  {p99:>9}  {max:>9}",
            dest(row),
            meth(row),
            row.calls,
            row.errors
        );
    }
    if rows.len() > top {
        let _ = writeln!(out, "\n{} more groups. --top shows more.", rows.len() - top);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lens::traffic::{Clock, Traffic};

    fn msg(
        record: usize,
        at_ns: u64,
        kind: Kind,
        sender: &str,
        destination: &str,
        serial: u32,
        reply: Option<u32>,
    ) -> Msg {
        Msg {
            record,
            at_ns,
            kind,
            flags: 0,
            serial: Some(serial),
            reply_serial: reply,
            sender: Some(sender.to_owned()),
            destination: Some(destination.to_owned()),
            owner: None,
            path: Some("/o".to_owned()),
            interface: Some("a.B".to_owned()),
            member: Some(if kind == Kind::Call {
                "M".to_owned()
            } else {
                String::new()
            }),
            error_name: (kind == Kind::Error).then(|| "a.Err".to_owned()),
            body_bytes: None,
            position: Some(record as u64),
            start_name: None,
            activation_variables: Vec::new(),
        }
    }

    fn traffic(msgs: Vec<Msg>) -> Traffic {
        Traffic {
            msgs,
            clock: Clock::Arrival,
            owners_at_start: HashMap::new(),
            changes: Vec::new(),
            start_ns: 0,
            end_ns: 0,
            relayed: false,
        }
    }

    #[test]
    fn a_span_reads_in_its_unit() {
        assert_eq!(span(400), "400 ns");
        assert_eq!(span(4_000), "4 µs");
        assert_eq!(span(4_250), "4.25 µs");
        assert_eq!(span(1_234_567), "1.23 ms");
        assert_eq!(span(2_500_000_000), "2.50 s");
    }

    #[test]
    fn a_call_pairs_with_its_answer_by_sender_and_serial_and_nothing_else() {
        let t = traffic(vec![
            msg(0, 100, Kind::Call, ":1.1", "s.x", 5, None),
            msg(1, 150, Kind::Call, ":1.2", "s.x", 5, None),
            // An answer to :1.2's serial 5 first, then :1.1's.
            msg(2, 400, Kind::Return, ":1.9", ":1.2", 7, Some(5)),
            msg(3, 900, Kind::Error, ":1.9", ":1.1", 8, Some(5)),
            msg(4, 950, Kind::Return, ":1.9", ":1.3", 9, Some(1)),
            msg(5, 1000, Kind::Call, ":1.1", BUS, 6, None),
            msg(6, 1004, Kind::Return, BUS, ":1.1", 1, Some(6)),
        ]);
        let calls = of(&t);
        assert_eq!(calls.pairs.len(), 3);
        assert_eq!(calls.pairs[0].took_ns(), Some(800));
        assert_eq!(calls.pairs[1].took_ns(), Some(250));
        assert_eq!(calls.answers_without_call, 1);
        assert_eq!(calls.floor_ns, Some(4));
        let rows = rows(&calls, By::Both);
        let x = rows
            .iter()
            .find(|r| r.destination.as_deref() == Some("s.x"))
            .expect("a row");
        assert_eq!((x.calls, x.replies, x.errors), (2, 1, 1));
        assert_eq!(x.distribution.as_ref().map(|d| d.max_ns), Some(800));
        assert_eq!(x.slowest, Some((0, 3)));
    }
}
