//! Two captures compared: What differs in what lasts.
//!
//! Some things differ between any two readings of one machine: Unique
//! names, process ids, how many connections there are, and timings. They
//! aren't differences anyone made, so they aren't compared. What is: The
//! bus's program, version, features and interfaces; each well-known name,
//! the program that owns it and who waits for it; the names that can be
//! started; and, for two recordings, the methods called and the errors
//! seen. Timing is compared only when asked, past a stated threshold.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::bus::{self, BusFacts};
use crate::lens::calls::{self, By};
use crate::lens::traffic::{self, Kind};
use crate::record::Native;

/// A median that moved by this factor or more is a difference, with
/// `--timing`.
pub(crate) const TIMING_FACTOR: f64 = 2.0;
/// The fewest calls each side needs for its median to be compared.
pub(crate) const TIMING_MIN_CALLS: usize = 20;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Difference {
    /// What kind of thing: `bus`, `name`, `owner`, `waiting`, `activatable`,
    /// `method`, `error` or `timing`.
    pub kind: &'static str,
    pub subject: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Comparison {
    pub same_machine: Option<bool>,
    pub same_boot: Option<bool>,
    pub both_recordings: bool,
    pub differences: Vec<Difference>,
}

fn activatable(capture: &Capture) -> BTreeSet<String> {
    capture
        .records
        .iter()
        .find(|r| r.mechanism_id == "bus-identity" && r.member == "activatable_names")
        .and_then(|r| r.payload.get("value"))
        .and_then(Native::as_list)
        .map(|l| {
            l.iter()
                .filter_map(Native::as_str)
                .filter(|n| !n.starts_with(':'))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Each well-known name with the program that owns it and who waits.
fn owners(facts: &BusFacts) -> BTreeMap<String, (Option<String>, usize)> {
    facts
        .names
        .iter()
        .map(|n| {
            let comm = n
                .owner
                .as_deref()
                .and_then(|o| facts.connections.iter().find(|c| c.unique_name == o))
                .and_then(|c| c.comm.clone());
            (n.name.clone(), (comm, n.waiting.len()))
        })
        .collect()
}

fn set_difference(
    kind: &'static str,
    a: &BTreeSet<String>,
    b: &BTreeSet<String>,
    out: &mut Vec<Difference>,
) {
    for gone in a.difference(b) {
        out.push(Difference {
            kind,
            subject: gone.clone(),
            before: Some("present".to_owned()),
            after: None,
        });
    }
    for new in b.difference(a) {
        out.push(Difference {
            kind,
            subject: new.clone(),
            before: None,
            after: Some("present".to_owned()),
        });
    }
}

fn changed(
    kind: &'static str,
    subject: &str,
    a: Option<String>,
    b: Option<String>,
    out: &mut Vec<Difference>,
) {
    if a != b {
        out.push(Difference {
            kind,
            subject: subject.to_owned(),
            before: a,
            after: b,
        });
    }
}

fn traffic_sets(capture: &Capture) -> (BTreeSet<String>, BTreeSet<String>) {
    let t = traffic::read(capture);
    let methods = t
        .msgs
        .iter()
        .filter(|m| m.kind == Kind::Call)
        .map(|m| format!("{} {}", m.destination.as_deref().unwrap_or("-"), m.method()))
        .collect();
    let errors = t
        .msgs
        .iter()
        .filter(|m| m.kind == Kind::Error)
        .filter_map(|m| m.error_name.clone())
        .collect();
    (methods, errors)
}

fn medians(capture: &Capture) -> BTreeMap<String, (usize, u64)> {
    let t = traffic::read(capture);
    let c = calls::of(&t);
    calls::rows(&c, By::Both)
        .into_iter()
        .filter_map(|r| {
            let d = r.distribution?;
            Some((
                format!(
                    "{} {}",
                    r.destination.as_deref().unwrap_or("-"),
                    r.method.as_deref().unwrap_or("-")
                ),
                (d.count, d.median_ns),
            ))
        })
        .collect()
}

fn timing_differences(a: &Capture, b: &Capture, out: &mut Vec<Difference>) {
    let (ma, mb) = (medians(a), medians(b));
    for (subject, &(na, da)) in &ma {
        let Some(&(nb, db)) = mb.get(subject) else {
            continue;
        };
        if na < TIMING_MIN_CALLS || nb < TIMING_MIN_CALLS || da == 0 || db == 0 {
            continue;
        }
        let factor = db as f64 / da as f64;
        if factor >= TIMING_FACTOR || factor <= 1.0 / TIMING_FACTOR {
            out.push(Difference {
                kind: "timing",
                subject: subject.clone(),
                before: Some(format!("median {} over {na} calls", calls::span(da))),
                after: Some(format!("median {} over {nb} calls", calls::span(db))),
            });
        }
    }
}

pub(crate) fn of(a: &Capture, b: &Capture, timing: bool) -> Comparison {
    let (fa, fb) = (bus::read(a), bus::read(b));
    let mut out = Vec::new();
    changed(
        "bus",
        "program",
        Some(fa.implementation.label()),
        Some(fb.implementation.label()),
        &mut out,
    );
    changed(
        "bus",
        "version",
        fa.version.clone(),
        fb.version.clone(),
        &mut out,
    );
    let set = |v: &[String]| v.iter().cloned().collect::<BTreeSet<_>>();
    set_difference("bus", &set(&fa.features), &set(&fb.features), &mut out);
    for d in &mut out {
        if d.kind == "bus" && d.subject != "program" && d.subject != "version" {
            d.subject = format!("feature {}", d.subject);
        }
    }
    let (oa, ob) = (owners(&fa), owners(&fb));
    let (na, nb): (BTreeSet<String>, BTreeSet<String>) =
        (oa.keys().cloned().collect(), ob.keys().cloned().collect());
    set_difference("name", &na, &nb, &mut out);
    for name in na.intersection(&nb) {
        let ((ca, wa), (cb, wb)) = (&oa[name], &ob[name]);
        changed("owner", name, ca.clone(), cb.clone(), &mut out);
        changed(
            "waiting",
            name,
            Some(wa.to_string()),
            Some(wb.to_string()),
            &mut out,
        );
    }
    set_difference("activatable", &activatable(a), &activatable(b), &mut out);
    let both = [a, b]
        .iter()
        .all(|c| c.records.iter().any(|r| r.mechanism_id == "bus-messages"));
    if both {
        let ((ma, ea), (mb, eb)) = (traffic_sets(a), traffic_sets(b));
        set_difference("method", &ma, &mb, &mut out);
        set_difference("error", &ea, &eb, &mut out);
        if timing {
            timing_differences(a, b, &mut out);
        }
    }
    let same =
        |x: &Option<String>, y: &Option<String>| x.as_ref().zip(y.as_ref()).map(|(x, y)| x == y);
    Comparison {
        same_machine: same(&a.clock.machine_id, &b.clock.machine_id),
        same_boot: same(&a.clock.boot_id, &b.clock.boot_id),
        both_recordings: both,
        differences: out,
    }
}

pub(crate) fn text(c: &Comparison, timing: bool) -> String {
    let mut out = String::new();
    let machine = match (c.same_machine, c.same_boot) {
        (Some(true), Some(true)) => "One machine, one boot.",
        (Some(true), _) => "One machine, two boots.",
        (Some(false), _) => "Two machines.",
        (None, _) => "Which machine each came from isn't known for both.",
    };
    let _ = writeln!(
        out,
        "{machine} Compared: The bus, its well-known names and their owners' programs, who waits for them, the names \
         that can be started{}{}.",
        if c.both_recordings {
            ", and the methods called and errors seen"
        } else {
            ""
        },
        if timing {
            ", and medians that moved by 2 times or more over 20 calls or more"
        } else {
            ""
        }
    );
    let _ = writeln!(
        out,
        "Not compared, since they differ between any two readings: Unique names, process ids, connection counts{}.",
        if timing {
            ""
        } else {
            " and timings (--timing compares medians)"
        }
    );
    if c.differences.is_empty() {
        let _ = writeln!(out, "\nNo differences.");
        return out;
    }
    let _ = writeln!(out, "\n{} differences:", c.differences.len());
    for d in &c.differences {
        let line = match (&d.before, &d.after) {
            (None, Some(_)) if d.after.as_deref() == Some("present") => {
                format!("+ {} {}", d.kind, d.subject)
            }
            (Some(_), None) if d.before.as_deref() == Some("present") => {
                format!("- {} {}", d.kind, d.subject)
            }
            (before, after) => format!(
                "~ {} {}: {} -> {}",
                d.kind,
                d.subject,
                before.as_deref().unwrap_or("none"),
                after.as_deref().unwrap_or("none")
            ),
        };
        let _ = writeln!(out, "  {line}");
    }
    out
}
