//! Signals: Who sends which, how often, and when one comes in a storm.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde::Serialize;

use crate::lens::ownership::label;
use crate::lens::traffic::{Kind, Traffic};

/// One emitter's signals of one kind past which a second's worth is a storm.
pub(crate) const STORM_PER_SECOND: usize = 100;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Row {
    pub sender: Option<String>,
    pub signal: String,
    pub path: Option<String>,
    pub count: usize,
    /// Over the whole recording.
    pub per_second: f64,
    /// The most in any one second, counted from each signal.
    pub peak_per_second: usize,
    pub bytes: u64,
    /// A record of the busiest second.
    pub peak_record: Option<usize>,
    /// Sent to one connection, not broadcast.
    pub unicast: bool,
}

/// A kind of signal: Its sender, `interface.member` and path.
type Kinds = (Option<String>, String, Option<String>);

/// The most of `times` within any span of one second.
fn peak(times: &[u64]) -> (usize, usize) {
    let (mut best, mut at, mut lo) = (0, 0, 0);
    for hi in 0..times.len() {
        while times[hi].saturating_sub(times[lo]) >= 1_000_000_000 {
            lo += 1;
        }
        if hi - lo + 1 > best {
            best = hi - lo + 1;
            at = hi;
        }
    }
    (best, at)
}

pub(crate) fn of(traffic: &Traffic) -> Vec<Row> {
    let mut groups: BTreeMap<Kinds, Vec<&crate::lens::traffic::Msg>> = BTreeMap::new();
    for m in traffic.msgs.iter().filter(|m| m.kind == Kind::Signal) {
        groups
            .entry((m.sender.clone(), m.method(), m.path.clone()))
            .or_default()
            .push(m);
    }
    let seconds = traffic.seconds().max(1e-9);
    let mut rows: Vec<Row> = groups
        .into_iter()
        .map(|((sender, signal, path), msgs)| {
            let times: Vec<u64> = msgs.iter().map(|m| m.at_ns).collect();
            let (peak_per_second, at) = peak(&times);
            Row {
                sender,
                signal,
                path,
                count: msgs.len(),
                per_second: msgs.len() as f64 / seconds,
                peak_per_second,
                bytes: msgs.iter().filter_map(|m| m.body_bytes).sum(),
                peak_record: msgs.get(at).map(|m| m.record),
                unicast: msgs.iter().all(|m| m.destination.is_some()),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.peak_per_second
            .cmp(&a.peak_per_second)
            .then(b.count.cmp(&a.count))
    });
    rows
}

pub(crate) fn text(rows: &[Row], traffic: &Traffic, top: usize) -> String {
    let mut out = String::new();
    let total: usize = rows.iter().map(|r| r.count).sum();
    let _ = writeln!(
        out,
        "{total} signals in {:.1} s, {} kinds by sender, member and path. A storm is {STORM_PER_SECOND} or more of one kind \
         in one second.",
        traffic.seconds(),
        rows.len()
    );
    if rows.is_empty() {
        return out;
    }
    let shown: Vec<&Row> = rows.iter().take(top).collect();
    let who = |r: &Row| {
        r.sender
            .as_deref()
            .map_or_else(|| "-".to_owned(), |s| label(traffic, s))
    };
    let sw = shown.iter().map(|r| who(r).len()).max().unwrap_or(6).max(6);
    let gw = shown
        .iter()
        .map(|r| r.signal.len())
        .max()
        .unwrap_or(6)
        .max(6);
    let _ = writeln!(
        out,
        "\n{:<sw$}  {:<gw$}  {:>7}  {:>8}  {:>6}  PATH",
        "SENDER", "SIGNAL", "COUNT", "PER S", "PEAK"
    );
    for r in shown {
        let storm = if r.peak_per_second >= STORM_PER_SECOND {
            "  (storm)"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "{:<sw$}  {:<gw$}  {:>7}  {:>8.2}  {:>6}  {}{storm}",
            who(r),
            r.signal,
            r.count,
            r.per_second,
            r.peak_per_second,
            r.path.as_deref().unwrap_or("-")
        );
    }
    if rows.len() > top {
        let _ = writeln!(out, "\n{} more kinds. --top shows more.", rows.len() - top);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_peak_is_the_most_in_any_one_second() {
        let s = 1_000_000_000;
        assert_eq!(super::peak(&[0, s / 2, s - 1, s, 3 * s]).0, 3);
        assert_eq!(super::peak(&[]).0, 0);
    }
}
