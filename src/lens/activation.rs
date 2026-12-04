//! Activation: Each time the bus was asked to start a service, when it
//! began, when the service took its name, and why it failed when it did.
//!
//! The request and the name being taken are messages, on the recorder's
//! clock. When the bus or the service manager began the start is a journal
//! line, stamped when journald received it, on the same machine's monotonic
//! clock. A recording made with the journal holds both; then each step
//! subtracts from the others, and each figure says how far it can be wrong.

use std::fmt::Write;

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::calls::{self, span};
use crate::lens::traffic::{self, BUS, Kind, Traffic};
use crate::record::Native;
use crate::timing::ClockSource;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Activation {
    pub name: String,
    /// `StartServiceByName`, or a call to the name that started it.
    pub how: String,
    pub requested_by: Option<String>,
    /// The request's record, and when it was seen.
    pub request_record: usize,
    pub request_ns: u64,
    /// The bus or the service manager began the start: The journal line
    /// and when journald received it.
    pub started: Option<(usize, u64, String)>,
    /// The service took its name: The record and when it was seen.
    pub acquired: Option<(usize, u64)>,
    /// Why it failed, in the words of whoever logged it, with the record.
    pub failed: Option<(usize, String, String)>,
    /// What the service itself wrote to the journal.
    pub service_said: Vec<String>,
    /// The error the request was answered with, when it was.
    pub error: Option<String>,
    /// Who ran the service's program, from the journal's start line.
    pub started_by: Option<Starter>,
    /// A unit the service manager has for this name, which the start went
    /// around: Its id.
    pub meant_unit: Option<String>,
    /// The caller's connection closed before the name was taken: The record
    /// and when.
    pub caller_left: Option<(usize, u64)>,
    /// Changes to the activation environment after the name was taken,
    /// which the service's environment can't hold: The record, when, and
    /// the variables by name.
    pub environment_after: Vec<(usize, u64, Vec<String>)>,
}

/// Who ran a started service's program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Starter {
    /// dbus-daemon ran it itself.
    Bus,
    /// dbus-broker's launcher, in a unit of its own making.
    Launcher,
    /// The service manager, in the unit the service file names.
    Manager,
}

impl Starter {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Bus => "dbus-daemon ran its program itself",
            Self::Launcher => "dbus-broker's launcher ran it in a unit of its own making",
            Self::Manager => "the service manager ran its unit",
        }
    }
}

impl Activation {
    pub(crate) fn outcome(&self) -> &'static str {
        if self.acquired.is_some() {
            "started"
        } else if self.failed.is_some() || self.error.is_some() {
            "failed"
        } else {
            "unfinished"
        }
    }

    pub(crate) fn to_acquired_ns(&self) -> Option<u64> {
        self.acquired
            .map(|(_, at)| at.saturating_sub(self.request_ns))
    }

    pub(crate) fn to_started_ns(&self) -> Option<u64> {
        self.started
            .as_ref()
            .map(|(_, at, _)| at.saturating_sub(self.request_ns))
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Starts {
    pub each: Vec<Activation>,
    /// How far two of the recorder's stamps can be from the true gap
    /// between them: The longest the bus took to answer a call to itself,
    /// which it answers at once.
    pub uncertainty_ns: Option<u64>,
    /// The capture holds the journal for its span.
    pub with_journal: bool,
}

/// A journal line of the capture: Its record, journald's monotonic stamp,
/// who it's from, its message, its unit and its identifier.
struct JournalLine {
    record: usize,
    at_ns: u64,
    from: String,
    message: String,
    unit: String,
    identifier: String,
}

fn journal_lines(capture: &Capture) -> Vec<JournalLine> {
    capture
        .records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.mechanism_id == "host-journal")
        .filter_map(|(record, r)| {
            let at_ns = r
                .stamps
                .iter()
                .find(|s| s.clock == ClockSource::KernelMonotonic)?
                .value_ns;
            let text = |k: &str| r.field(k).and_then(Native::as_str).unwrap_or("").to_owned();
            let unit = if text("user_unit").is_empty() {
                text("unit")
            } else {
                text("user_unit")
            };
            Some(JournalLine {
                record,
                at_ns,
                from: text("from"),
                message: text("message"),
                unit,
                identifier: text("identifier"),
            })
        })
        .collect()
}

/// Each name the bus asked the service manager to start, with its unit.
fn activated_in(lines: &[JournalLine]) -> std::collections::BTreeMap<String, String> {
    crate::mechanism::units::activated_units(
        lines
            .iter()
            .filter(|l| l.from == "the bus")
            .map(|l| l.message.as_str()),
    )
}

/// The broker's launcher's unit for a start of `name`.
fn is_unit_for(unit: &str, name: &str) -> bool {
    unit.strip_prefix("dbus-:")
        .and_then(|r| r.split_once('-'))
        .is_some_and(|(_, rest)| {
            rest.strip_prefix(name)
                .is_some_and(|tail| tail.starts_with('@'))
        })
}

/// Each request to start a name, as the bus would take it: A
/// `StartServiceByName` for a name no one owns, or a call that may start
/// its destination to a name it can start and no one owns. While a start is
/// open, until its name is taken or the bus answers its request with an
/// error, another request for the name joins it rather than starting again.
fn requests(traffic: &Traffic, activatable: &[String]) -> Vec<Activation> {
    let mut out: Vec<Activation> = Vec::new();
    let mut owned: std::collections::HashSet<String> =
        traffic.owners_at_start.keys().cloned().collect();
    // The starts not yet over: Each name, and its request's sender and serial.
    let mut open: std::collections::HashMap<String, (Option<String>, Option<u32>)> =
        std::collections::HashMap::new();
    let mut changes = traffic.changes.iter().peekable();
    for m in &traffic.msgs {
        while changes.peek().is_some_and(|c| c.record <= m.record) {
            let c = changes.next().expect("peeked");
            if c.new.is_empty() {
                owned.remove(&c.name);
            } else {
                owned.insert(c.name.clone());
                open.remove(&c.name);
            }
        }
        if m.kind == Kind::Error && m.sender.as_deref() == Some(BUS) {
            open.retain(|_, (by, serial)| {
                !(serial.is_some()
                    && *serial == m.reply_serial
                    && by.as_deref() == m.destination.as_deref())
            });
            continue;
        }
        if m.kind != Kind::Call {
            continue;
        }
        let asked = if m.destination.as_deref() == Some(BUS)
            && m.member.as_deref() == Some("StartServiceByName")
        {
            m.start_name
                .clone()
                .filter(|n| !owned.contains(n))
                .map(|n| (n, "StartServiceByName".to_owned()))
        } else if let Some(dest) = m.destination.as_deref()
            && !dest.starts_with(':')
            && dest != BUS
            && !owned.contains(dest)
            && m.flags & 2 == 0
            && activatable.iter().any(|a| a == dest)
        {
            Some((dest.to_owned(), format!("a call to {}", m.method())))
        } else {
            None
        };
        let Some((name, how)) = asked.filter(|(n, _)| !open.contains_key(n)) else {
            continue;
        };
        open.insert(name.clone(), (m.sender.clone(), m.serial));
        out.push(new_request(name, &how, m));
    }
    out
}

fn new_request(name: String, how: &str, m: &traffic::Msg) -> Activation {
    Activation {
        name,
        how: how.to_owned(),
        requested_by: m.sender.clone(),
        request_record: m.record,
        request_ns: m.at_ns,
        started: None,
        acquired: None,
        failed: None,
        service_said: Vec::new(),
        error: None,
        started_by: None,
        meant_unit: None,
        caller_left: None,
        environment_after: Vec::new(),
    }
}

/// Who a journal start line says ran the program.
fn starter_of(message: &str) -> Option<Starter> {
    let message = crate::mechanism::units::without_context(message);
    if message.contains("Activating via systemd") {
        Some(Starter::Manager)
    } else if message.starts_with("Activating service name=") {
        Some(Starter::Bus)
    } else if message.contains("dbus-:") {
        Some(Starter::Launcher)
    } else if message.starts_with("Started ") {
        Some(Starter::Manager)
    } else {
        None
    }
}

/// The unit the service manager has for `name`, as the recording asked it:
/// `dbus-NAME.service` when it's loaded, or `NAME.service` when its
/// `BusName=` is the name.
/// How long before the recorder read a request the bus may have logged
/// starting it.
const READ_LATE_NS: u64 = 100_000_000;

fn meant_unit(capture: &Capture, name: &str, activated: Option<&String>) -> Option<String> {
    let record = capture.records.iter().find(|r| {
        r.mechanism_id == "host-units"
            && r.member == "meant_for"
            && r.field("name").and_then(Native::as_str) == Some(name)
    })?;
    record
        .field("units")
        .and_then(Native::as_list)?
        .iter()
        .find_map(|u| {
            let asked = u.get("asked").and_then(Native::as_str)?;
            let state = u.get("state")?;
            let get = |k: &str| state.get(k).and_then(Native::as_str).unwrap_or("");
            // The service file's SystemdService= names this unit, by the
            // convention or as the bus said it started the name in it.
            let alias = asked == format!("dbus-{name}.service")
                || Some(asked) == activated.map(String::as_str);
            (get("LoadState") == "loaded" && (alias || get("BusName") == name))
                .then(|| get("Id").to_owned())
        })
}

/// What became of a start after it was asked for: The unit it went around,
/// a caller that left, and changes to the activation environment it missed.
fn afterwards(
    a: &mut Activation,
    capture: &Capture,
    traffic: &Traffic,
    calls: &calls::Calls<'_>,
    activated: &std::collections::BTreeMap<String, String>,
) {
    a.meant_unit = meant_unit(capture, &a.name, activated.get(&a.name));
    let until = a.acquired.map_or(u64::MAX, |(_, at)| at);
    a.caller_left = a.requested_by.as_ref().and_then(|caller| {
        traffic
            .changes
            .iter()
            .find(|c| {
                &c.name == caller && c.new.is_empty() && c.at_ns >= a.request_ns && c.at_ns < until
            })
            .map(|c| (c.record, c.at_ns))
    });
    let Some((_, taken)) = a.acquired else {
        return;
    };
    a.environment_after = traffic
        .msgs
        .iter()
        .filter(|m| {
            m.kind == Kind::Call
                && m.destination.as_deref() == Some(BUS)
                && m.member.as_deref() == Some("UpdateActivationEnvironment")
                && m.at_ns > taken
        })
        .filter(|m| {
            // An update the bus refused changed nothing.
            !calls.pairs.iter().any(|p| {
                p.call.record == m.record && p.answer.is_some_and(|x| x.kind == Kind::Error)
            })
        })
        .map(|m| (m.record, m.at_ns, m.activation_variables.clone()))
        .collect();
}

pub(crate) fn of(capture: &Capture) -> Starts {
    let traffic = traffic::read(capture);
    let calls = calls::of(&traffic);
    let activatable: Vec<String> = capture
        .records
        .iter()
        .find(|r| r.mechanism_id == "bus-identity" && r.member == "activatable_names")
        .and_then(|r| r.field("value"))
        .and_then(Native::as_list)
        .map(|l| {
            l.iter()
                .filter_map(Native::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut activations = requests(&traffic, &activatable);
    let lines = journal_lines(capture);
    let activated = activated_in(&lines);
    // Only dbus-broker's launcher starts a service in a `dbus-:` unit of its
    // own. On a dbus-daemon bus such a line is another bus's start of the
    // same name, which the journal, shared by every bus, holds too.
    let launcher_units =
        crate::lens::bus::read(capture).implementation != crate::lens::bus::Implementation::Daemon;
    // The recorder stamps a request when it reads it, which can be well after
    // the bus logged starting it: 5.6 ms once in eight runs of a test alone.
    // A line is this start's from that long before its request, but never
    // from before an earlier request for the same name, whose lines it is.
    let floors: Vec<u64> = activations
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let earlier = activations[..i]
                .iter()
                .filter(|e| e.name == a.name)
                .map(|e| e.request_ns + 1)
                .max()
                .unwrap_or(0);
            a.request_ns.saturating_sub(READ_LATE_NS).max(earlier)
        })
        .collect();
    for (a, floor) in activations.iter_mut().zip(floors) {
        let after = |at: u64| at >= floor;
        a.acquired = traffic
            .changes
            .iter()
            .find(|c| c.name == a.name && !c.new.is_empty() && c.at_ns >= a.request_ns)
            .map(|c| (c.record, c.at_ns));
        a.error = calls
            .pairs
            .iter()
            .find(|p| p.call.record == a.request_record)
            .and_then(|p| p.answer)
            .filter(|ans| ans.kind == Kind::Error)
            .and_then(|ans| ans.error_name.clone());
        // The unit the bus asked the service manager to start the name in,
        // when it did: Its own lines and the manager's about it are the start's.
        let unit = activated.get(&a.name);
        for l in lines.iter().filter(|l| after(l.at_ns)) {
            let quoted = format!("'{}'", a.name);
            let mine = l.message.contains(&quoted)
                || unit.is_some_and(|u| l.unit == *u || l.message.contains(u.as_str()))
                || (launcher_units
                    && (is_unit_for(&l.unit, &a.name)
                        || l.message.contains(&format!("-{}@", a.name))));
            if !mine && l.identifier != a.name {
                continue;
            }
            if a.started.is_none()
                && (l.message.contains("Activating") || l.message.starts_with("Started "))
            {
                a.started_by = starter_of(&l.message);
                a.started = Some((l.record, l.at_ns, l.message.clone()));
            } else if a.failed.is_none() && l.from != "a service the bus started" {
                if let Some((_, why)) = l
                    .message
                    .split_once(&format!("Activated service {quoted} failed: "))
                {
                    a.failed = Some((l.record, why.to_owned(), "the bus".to_owned()));
                } else if l.message.contains("Main process exited")
                    || l.message.contains("Failed with result")
                {
                    let why = l
                        .message
                        .split_once(": ")
                        .map_or(l.message.as_str(), |(_, w)| w);
                    a.failed = Some((l.record, why.to_owned(), "the service manager".to_owned()));
                }
            } else if l.from == "a service the bus started" && a.service_said.len() < 10 {
                a.service_said.push(l.message.clone());
            }
        }
    }
    for a in &mut activations {
        afterwards(a, capture, &traffic, &calls, &activated);
    }
    let uncertainty_ns = calls
        .pairs
        .iter()
        .filter(|p| p.call.destination.as_deref() == Some(BUS) && p.answered_by_bus())
        .filter_map(calls::Pair::took_ns)
        .max();
    Starts {
        each: activations,
        uncertainty_ns,
        with_journal: capture.dissector("host-journal").is_some(),
    }
}

pub(crate) fn text(a: &Starts) -> String {
    let mut out = String::new();
    let u = a
        .uncertainty_ns
        .map_or_else(|| "not known".to_owned(), |u| format!("± {}", span(u)));
    let _ = writeln!(
        out,
        "{} activations. Request to name taken is on the recorder's clock, {u}: The longest the bus took to answer a \
         call to itself, which it answers at once. {}",
        a.each.len(),
        if a.with_journal {
            "Request to started is to journald's receipt of the bus's or the service manager's line, on the same \
             monotonic clock, and also holds however long journald took to receive it."
        } else {
            "This capture has no journal, so when each start began isn't known: Record without --no-host."
        }
    );
    for x in &a.each {
        let by = x.requested_by.as_deref().unwrap_or("-");
        let _ = writeln!(
            out,
            "\n{}: {}, requested by {by} with {}",
            x.name,
            x.outcome(),
            x.how
        );
        if let Some((_, at, _)) = &x.started {
            let when = if *at >= x.request_ns {
                format!("{} after the request", span(at - x.request_ns))
            } else {
                format!(
                    "{} before the recorder read the request, which it read late",
                    span(x.request_ns - at)
                )
            };
            let _ = writeln!(
                out,
                "    started {when}{}",
                x.started_by
                    .map(|b| format!(": {}", b.label()))
                    .unwrap_or_default()
            );
        }
        if let Some(t) = x.to_acquired_ns() {
            let _ = writeln!(out, "    name taken {} after the request, {u}", span(t));
        }
        if let Some(unit) = &x.meant_unit {
            let _ = writeln!(out, "    the service manager has a unit for it: {unit}");
        }
        if let Some((_, at)) = x.caller_left {
            let _ = writeln!(
                out,
                "    the caller left {} after the request",
                span(at.saturating_sub(x.request_ns))
            );
        }
        for (_, at, names) in &x.environment_after {
            let _ = writeln!(
                out,
                "    the activation environment changed {} after the request{}",
                span(at.saturating_sub(x.request_ns)),
                if names.is_empty() {
                    String::new()
                } else {
                    format!(": {}", names.join(", "))
                }
            );
        }
        if let Some((_, why, who)) = &x.failed {
            let _ = writeln!(out, "    failed, as {who} logged it: {why}");
        }
        if let Some(e) = &x.error {
            let _ = writeln!(out, "    the request was answered with {e}");
        }
        for said in &x.service_said {
            let _ = writeln!(out, "    the service wrote: {said}");
        }
    }
    out
}
