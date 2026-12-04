//! Calls left without a reply when a recording ended, and the chains of who
//! waits on whom among them.
//!
//! A reply is matched to its call exactly: The reply's destination and reply
//! serial against the call's sender and serial. A call to a well-known name
//! is waiting on whoever owned that name when the call was made, which the
//! name snapshot and the bus's owner changes in the recording give.

use std::collections::BTreeMap;

use crate::capture::Capture;
use std::fmt::Write;

use crate::lens::bus::BusFacts;
use crate::lens::{calls, traffic};

/// What this reading can't see, said with every result.
pub(crate) const LIMITS: &[&str] = &[
    "A call made before the recording began isn't seen, so it can't be counted as waiting.",
    "A call whose reply the recording's rules didn't take looks as if it is waiting. --service and --all take replies; a --match rule may not.",
    "A call that asked for no reply isn't counted.",
    "A call is waiting as of the end of the recording. Its caller may have given up, which never shows on the bus.",
    "A chain is a callee that had a call of its own outstanding while its caller waited: Evidence of a wait, not proof of its cause.",
];

/// One call with no reply.
#[derive(Debug, Clone)]
pub(crate) struct Waiting {
    pub caller: String,
    pub destination: Option<String>,
    /// The unique name of whoever owned the destination when the call was made.
    pub callee: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub path: Option<String>,
    pub serial: u32,
    /// How long it had waited when the recording ended.
    pub waited_ns: u64,
    /// The call's record, by index in the capture.
    pub record: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Pending {
    pub calls: Vec<Waiting>,
    /// Who waits on whom, two hops or more, each from a caller nobody waits on.
    pub chains: Vec<Vec<String>>,
    /// Callers that wait on each other in a ring: Each waits for a reply the
    /// next can't send until it has its own.
    pub cycles: Vec<Vec<String>>,
    pub messages: usize,
}

pub(crate) fn of(capture: &Capture) -> Pending {
    of_traffic(&traffic::read(capture))
}

pub(crate) fn of_traffic(traffic: &traffic::Traffic) -> Pending {
    let calls = calls::of(traffic);
    let mut out: Vec<Waiting> = calls
        .pairs
        .iter()
        .filter(|p| p.answer.is_none())
        .map(|p| Waiting {
            caller: p.call.sender.clone().unwrap_or_default(),
            destination: p.call.destination.clone(),
            callee: p.call.owner.clone(),
            interface: p.call.interface.clone(),
            member: p.call.member.clone(),
            path: p.call.path.clone(),
            serial: p.call.serial.unwrap_or(0),
            waited_ns: traffic.end_ns.saturating_sub(p.call.at_ns),
            record: p.call.record,
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.waited_ns));
    let (chains, cycles) = chains_of(&out);
    Pending {
        calls: out,
        chains,
        cycles,
        messages: traffic.msgs.len(),
    }
}

/// Follows who waits on whom.
fn chains_of(calls: &[Waiting]) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
    let mut on: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for call in calls {
        if let Some(callee) = &call.callee {
            on.entry(call.caller.as_str())
                .or_default()
                .push(callee.as_str());
        }
    }
    let waited_on: std::collections::BTreeSet<&str> = on.values().flatten().copied().collect();
    let mut chains = Vec::new();
    let mut cycles: Vec<Vec<String>> = Vec::new();
    for start in on.keys() {
        let mut path = vec![*start];
        let mut node = *start;
        while let Some(next) = on.get(node).and_then(|n| n.first()).copied() {
            if let Some(at) = path.iter().position(|p| *p == next) {
                let mut ring: Vec<String> = path[at..].iter().map(|s| (*s).to_owned()).collect();
                // One form of each ring: It starts at its lowest name.
                let low = ring
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, n)| (*n).clone())
                    .map_or(0, |(i, _)| i);
                ring.rotate_left(low);
                if !cycles.contains(&ring) {
                    cycles.push(ring);
                }
                break;
            }
            path.push(next);
            node = next;
            if path.len() > 32 {
                break;
            }
        }
        if path.len() >= 3 && !waited_on.contains(start) {
            chains.push(path.into_iter().map(str::to_owned).collect());
        }
    }
    (chains, cycles)
}

/// A connection as a report names it: Its unique name, and its process
/// where the snapshot read one.
pub(crate) fn who(name: Option<&str>, facts: &BusFacts) -> String {
    let Some(name) = name else {
        return "-".to_owned();
    };
    match facts.connections.iter().find(|c| c.unique_name == name) {
        Some(c) => match (&c.comm, c.pid) {
            (Some(comm), Some(pid)) => format!("{name} {comm} ({pid})"),
            (Some(comm), None) => format!("{name} {comm}"),
            _ => name.to_owned(),
        },
        None => name.to_owned(),
    }
}

/// The calls waiting, the chains and the rings, and what can't be seen.
/// `listened_s` is how long a live command listened, when one did.
pub(crate) fn text(found: &Pending, facts: &BusFacts, listened_s: Option<u64>) -> String {
    let mut out = String::new();
    let n = found.calls.len();
    let over = listened_s.map_or_else(
        || format!("Of {} messages,", found.messages),
        |s| format!("After listening {s} s to {} messages,", found.messages),
    );
    if n == 0 {
        let _ = writeln!(out, "{over} no call was waiting for a reply when it ended.");
    } else {
        let _ = writeln!(
            out,
            "{over} {n} call{} waiting for a reply when it ended:\n",
            if n == 1 { " was" } else { "s were" }
        );
        for call in &found.calls {
            let to = match (&call.destination, &call.callee) {
                (Some(d), Some(c)) if d != c => format!("{d} ({})", who(Some(c), facts)),
                (Some(d), _) => who(Some(d), facts),
                (None, _) => "-".to_owned(),
            };
            let _ = writeln!(
                out,
                "  {:>8.2} s  {} -> {to}\n              {}.{} on {}, serial {}",
                call.waited_ns as f64 / 1e9,
                who(Some(&call.caller), facts),
                call.interface.as_deref().unwrap_or("-"),
                call.member.as_deref().unwrap_or("-"),
                call.path.as_deref().unwrap_or("-"),
                call.serial
            );
        }
    }
    if !found.chains.is_empty() {
        let _ = writeln!(out, "\nWho waits on whom:");
        for chain in &found.chains {
            let names: Vec<String> = chain.iter().map(|c| who(Some(c), facts)).collect();
            let _ = writeln!(out, "  {}", names.join(" -> "));
        }
    }
    if !found.cycles.is_empty() {
        let _ = writeln!(out, "\nWaiting on each other, so none of them can answer:");
        for ring in &found.cycles {
            let mut names: Vec<String> = ring.iter().map(|c| who(Some(c), facts)).collect();
            names.push(who(ring.first().map(String::as_str), facts));
            let _ = writeln!(out, "  {}", names.join(" -> "));
        }
    }
    let _ = writeln!(out, "\nWhat this can't see:");
    for limit in LIMITS {
        let _ = writeln!(out, "  {limit}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(from: &str, to: &str, serial: u32) -> Waiting {
        Waiting {
            caller: from.to_owned(),
            destination: Some(to.to_owned()),
            callee: Some(to.to_owned()),
            interface: None,
            member: None,
            path: None,
            serial,
            waited_ns: 0,
            record: 0,
        }
    }

    #[test]
    fn chains_and_rings_are_found() {
        let (chains, cycles) = chains_of(&[call(":1.1", ":1.2", 1), call(":1.2", ":1.3", 2)]);
        assert_eq!(
            chains,
            vec![vec![
                ":1.1".to_owned(),
                ":1.2".to_owned(),
                ":1.3".to_owned()
            ]]
        );
        assert!(cycles.is_empty(), "{cycles:?}");
        let (chains, cycles) = chains_of(&[call(":1.5", ":1.4", 1), call(":1.4", ":1.5", 2)]);
        assert!(chains.is_empty(), "{chains:?}");
        assert_eq!(cycles, vec![vec![":1.4".to_owned(), ":1.5".to_owned()]]);
        let (chains, _) = chains_of(&[call(":1.1", ":1.2", 1)]);
        assert!(chains.is_empty(), "one hop is a call, not a chain");
    }
}
