//! Queues: What the bus held for each connection to read, over the polls of
//! its counters, and which connections weren't reading.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::calls::span;
use crate::record::Native;

/// Bytes waiting for one connection, at any poll, past which it isn't
/// reading.
pub(crate) const STUCK_BYTES: u64 = 1024 * 1024;
/// Polls in a row a queue has to grow over to count as not being read.
pub(crate) const GROWING_POLLS: usize = 3;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Queue {
    pub unique_name: String,
    /// Bytes waiting at each poll, `None` where that poll didn't list it.
    pub outgoing_bytes: Vec<Option<u64>>,
    /// The most waiting at any poll.
    pub peak_bytes: u64,
    /// The most ever held for it since it joined, as dbus-daemon counts it:
    /// History, not now, so it isn't used to judge.
    pub ever_bytes: Option<u64>,
    /// It grew at every poll, over at least `GROWING_POLLS` of them.
    pub growing: bool,
    /// The poll records it rests on.
    pub records: Vec<usize>,
}

impl Queue {
    pub(crate) fn not_reading(&self) -> bool {
        self.peak_bytes >= STUCK_BYTES || (self.growing && self.peak_bytes >= 64 * 1024)
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub(crate) struct Queues {
    pub polls: usize,
    /// From the first poll to the last, in nanoseconds.
    pub span_ns: u64,
    pub each: Vec<Queue>,
    /// How the bus was asked, as the first poll says.
    pub asked_with: Option<String>,
}

pub(crate) fn of(capture: &Capture) -> Queues {
    let polls: Vec<(usize, &crate::record::Record)> = capture
        .records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.mechanism_id == "bus-counters" && r.member == "poll")
        .collect();
    let mut by: BTreeMap<String, Queue> = BTreeMap::new();
    for (i, (index, r)) in polls.iter().enumerate() {
        let peers = r
            .field("peers")
            .and_then(Native::as_list)
            .unwrap_or_default();
        for p in peers {
            let Some(unique) = p.get("unique_name").and_then(Native::as_str) else {
                continue;
            };
            let q = by.entry(unique.to_owned()).or_insert_with(|| Queue {
                unique_name: unique.to_owned(),
                outgoing_bytes: vec![None; polls.len()],
                peak_bytes: 0,
                ever_bytes: None,
                growing: false,
                records: Vec::new(),
            });
            let bytes = p.get("outgoing_bytes").and_then(Native::as_u64);
            q.outgoing_bytes[i] = bytes;
            q.peak_bytes = q.peak_bytes.max(bytes.unwrap_or(0));
            if let Some(ever) = p.get("peak_outgoing_bytes").and_then(Native::as_u64) {
                q.ever_bytes = Some(q.ever_bytes.unwrap_or(0).max(ever));
            }
            q.records.push(*index);
        }
    }
    for q in by.values_mut() {
        let seen: Vec<u64> = q.outgoing_bytes.iter().filter_map(|b| *b).collect();
        q.growing = seen.len() >= GROWING_POLLS && seen.windows(2).all(|w| w[1] > w[0]);
    }
    let mut queues: Vec<Queue> = by.into_values().collect();
    queues.sort_by_key(|q| std::cmp::Reverse((q.peak_bytes, q.ever_bytes)));
    let span_ns = match (polls.first(), polls.last()) {
        (Some((_, a)), Some((_, b))) => b
            .instrument_arrival_ns
            .saturating_sub(a.instrument_arrival_ns),
        _ => 0,
    };
    Queues {
        polls: polls.len(),
        span_ns,
        each: queues,
        asked_with: polls
            .first()
            .and_then(|(_, r)| r.field("asked_with"))
            .and_then(Native::as_str)
            .map(str::to_owned),
    }
}

/// A size as a person reads it.
pub(crate) fn bytes(n: u64) -> String {
    match n {
        n if n >= 1024 * 1024 => format!("{:.1} MiB", n as f64 / (1024.0 * 1024.0)),
        n if n >= 1024 => format!("{:.1} KiB", n as f64 / 1024.0),
        n => format!("{n} B"),
    }
}

pub(crate) fn text(q: &Queues, label: &dyn Fn(&str) -> String, top: usize) -> String {
    let mut out = String::new();
    if q.polls == 0 {
        return "No counters in this capture: dbussee stats polls them, and record does with --stats.\n".to_owned();
    }
    let _ = writeln!(
        out,
        "{} polls over {}, asked with {}. What the bus held for each connection to read: The most at any poll, \
         at the last, and the most ever since it joined, where the bus counts it.",
        q.polls,
        span(q.span_ns),
        q.asked_with.as_deref().unwrap_or("-")
    );
    let shown: Vec<&Queue> = q
        .each
        .iter()
        .filter(|x| x.peak_bytes > 0 || x.ever_bytes.unwrap_or(0) > 0)
        .take(top)
        .collect();
    if shown.is_empty() {
        let _ = writeln!(out, "\nNothing was waiting for any connection at any poll.");
        return out;
    }
    let names: Vec<String> = shown.iter().map(|x| label(&x.unique_name)).collect();
    let w = names.iter().map(String::len).max().unwrap_or(10).max(10);
    let _ = writeln!(
        out,
        "\n{:<w$}  {:>10}  {:>10}  {:>10}  NOTE",
        "CONNECTION", "MOST", "LAST", "EVER"
    );
    for (x, name) in shown.iter().zip(&names) {
        let last = x.outgoing_bytes.iter().rev().find_map(|b| *b).unwrap_or(0);
        let note = if x.not_reading() {
            "not reading"
        } else if x.growing {
            "growing"
        } else {
            ""
        };
        let ever = x.ever_bytes.map_or_else(|| "-".to_owned(), bytes);
        let _ = writeln!(
            out,
            "{name:<w$}  {:>10}  {:>10}  {ever:>10}  {note}",
            bytes(x.peak_bytes),
            bytes(last)
        );
    }
    out
}
