//! Who held each name and when: The snapshot at the start, then each change
//! the bus announced.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use serde::Serialize;

use crate::lens::calls::span;
use crate::lens::traffic::{OwnerChange, Traffic};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct NameHistory {
    pub name: String,
    pub owner_at_start: Option<String>,
    pub owner_at_end: Option<String>,
    /// Each change: When, from the start, in nanoseconds; old and new owner,
    /// empty for none; and its record.
    pub changes: Vec<(u64, String, String, usize)>,
}

impl NameHistory {
    /// It had one owner, then another, at some point.
    pub(crate) fn changed_hands(&self) -> bool {
        self.changes
            .iter()
            .any(|(_, old, new, _)| !old.is_empty() && !new.is_empty())
    }

    /// It had an owner at some point and has none at the end.
    pub(crate) fn lost(&self) -> bool {
        self.owner_at_end.is_none() && (self.owner_at_start.is_some() || !self.changes.is_empty())
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub(crate) struct Ownership {
    /// Well-known names, each with its history.
    pub names: Vec<NameHistory>,
    /// Unique names that joined the bus during the recording.
    pub joined: usize,
    /// Unique names that left it.
    pub left: usize,
    pub snapshot: bool,
}

pub(crate) fn of(traffic: &Traffic) -> Ownership {
    let mut names: BTreeMap<String, NameHistory> = traffic
        .owners_at_start
        .iter()
        .map(|(name, owner)| {
            let h = NameHistory {
                name: name.clone(),
                owner_at_start: Some(owner.clone()),
                owner_at_end: Some(owner.clone()),
                changes: Vec::new(),
            };
            (name.clone(), h)
        })
        .collect();
    let (mut joined, mut left) = (0, 0);
    for OwnerChange {
        record,
        at_ns,
        name,
        old,
        new,
    } in &traffic.changes
    {
        if name.starts_with(':') {
            joined += usize::from(old.is_empty() && !new.is_empty());
            left += usize::from(!old.is_empty() && new.is_empty());
            continue;
        }
        let h = names.entry(name.clone()).or_insert_with(|| NameHistory {
            name: name.clone(),
            owner_at_start: (!old.is_empty()).then(|| old.clone()),
            owner_at_end: None,
            changes: Vec::new(),
        });
        h.changes.push((
            at_ns.saturating_sub(traffic.start_ns),
            old.clone(),
            new.clone(),
            *record,
        ));
        h.owner_at_end = (!new.is_empty()).then(|| new.clone());
    }
    Ownership {
        names: names.into_values().collect(),
        joined,
        left,
        snapshot: !traffic.owners_at_start.is_empty(),
    }
}

/// Every name a unique name owned at any time in the recording.
pub(crate) fn names_of(traffic: &Traffic, unique: &str) -> Vec<String> {
    let mut out: BTreeSet<String> = traffic
        .owners_at_start
        .iter()
        .filter(|(_, o)| *o == unique)
        .map(|(n, _)| n.clone())
        .collect();
    out.extend(
        traffic
            .changes
            .iter()
            .filter(|c| c.new == unique && !c.name.starts_with(':'))
            .map(|c| c.name.clone()),
    );
    out.into_iter().collect()
}

/// A connection as a report names it: Its unique name, and the well-known
/// names it held in the recording.
pub(crate) fn label(traffic: &Traffic, name: &str) -> String {
    if !name.starts_with(':') {
        return name.to_owned();
    }
    match names_of(traffic, name).as_slice() {
        [] => name.to_owned(),
        names => format!("{name} ({})", names.join(", ")),
    }
}

pub(crate) fn text(o: &Ownership) -> String {
    let mut out = String::new();
    let changed: Vec<&NameHistory> = o.names.iter().filter(|n| !n.changes.is_empty()).collect();
    let _ = writeln!(
        out,
        "{} well-known names{}; {} of them changed during the recording. {} connections joined and {} left.",
        o.names.len(),
        if o.snapshot {
            ""
        } else {
            ", none from a snapshot, which this capture doesn't hold"
        },
        changed.len(),
        o.joined,
        o.left
    );
    if !changed.is_empty() {
        let width = changed
            .iter()
            .map(|n| n.name.len())
            .max()
            .unwrap_or(4)
            .max(4);
        let _ = writeln!(
            out,
            "\n{:<width$}  {:>10}  {:<10}  NEW OWNER",
            "NAME", "AT", "OLD OWNER"
        );
        for h in &changed {
            for (at, old, new, _) in &h.changes {
                let dash = |s: &str| {
                    if s.is_empty() {
                        "-".to_owned()
                    } else {
                        s.to_owned()
                    }
                };
                let _ = writeln!(
                    out,
                    "{:<width$}  {:>10}  {:<10}  {}",
                    h.name,
                    span(*at),
                    dash(old),
                    dash(new)
                );
            }
        }
    }
    let hands: Vec<&str> = o
        .names
        .iter()
        .filter(|n| n.changed_hands())
        .map(|n| n.name.as_str())
        .collect();
    if !hands.is_empty() {
        let _ = writeln!(out, "\nChanged hands: {}", hands.join(", "));
    }
    let lost: Vec<&str> = o
        .names
        .iter()
        .filter(|n| n.lost())
        .map(|n| n.name.as_str())
        .collect();
    if !lost.is_empty() {
        let _ = writeln!(
            out,
            "\nLost and not retaken by the end: {}",
            lost.join(", ")
        );
    }
    out
}
