//! `host-journal`: The journal's lines that bear on a bus, for a span of
//! time: The bus's own, the service manager's about D-Bus and the services
//! a bus can start, and what those services wrote.
//!
//! Layer 0: It reads a file of the host's through `journalctl`. Each line
//! keeps journald's stamp of when it received it, which is after the line
//! was written.

use std::collections::BTreeSet;

use crate::capture::{DissectorOutcome, OutcomeStatus};
use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Kind, Native, Record};
use crate::timing::{ClockSource, Stamp};
use crate::transport::journal::{self, Line};

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "host-journal",
    prefix: "host.journal",
    layer: Layer::Files,
    transport: "host",
};

/// What makes a line bear on the bus.
#[derive(Debug, Clone, Default)]
pub(crate) struct Interest {
    /// The bus's processes: dbus-daemon, or dbus-broker and its launcher.
    pub bus_pids: BTreeSet<u64>,
    /// The names the bus can start, and any it was asked to.
    pub names: BTreeSet<String>,
    /// The service manager's process: 1, or the user's manager.
    pub manager_pid: Option<u64>,
    /// The units the bus asked the service manager to start services in,
    /// from its own lines: Filled in as the journal is read.
    pub units: BTreeSet<String>,
}

impl Interest {
    fn mentions_a_name(&self, text: &str) -> Option<&str> {
        self.names
            .iter()
            .find(|n| text.contains(n.as_str()))
            .map(String::as_str)
    }

    /// The bus name in a unit a broker's launcher made to start a service,
    /// `dbus-:<unique>-<name>@<n>.service`, when it's one of this bus's.
    fn started_unit(&self, unit: &str) -> bool {
        unit.strip_prefix("dbus-:")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(_, name)| name.rsplit_once('@'))
            .is_some_and(|(name, _)| self.names.contains(name))
    }

    /// Why the line is kept, or `None`.
    fn why(&self, line: &Line) -> Option<&'static str> {
        if line.pid.is_some_and(|p| self.bus_pids.contains(&p)) {
            return Some("the bus");
        }
        let unit = line
            .user_unit
            .as_deref()
            .or(line.unit.as_deref())
            .unwrap_or("");
        let manager = line.pid.is_some() && line.pid == self.manager_pid
            || line.comm.as_deref() == Some("systemd") && line.pid == Some(1);
        if self.started_unit(unit)
            || (!manager && self.units.contains(unit))
            || line
                .identifier
                .as_deref()
                .is_some_and(|i| self.names.contains(i))
        {
            return Some("a service the bus started");
        }
        let about_the_bus = BUS_UNITS.iter().any(|u| line.message.contains(u))
            || self.mentions_a_name(&line.message).is_some()
            || self.units.iter().any(|u| line.message.contains(u.as_str()))
            || line
                .message
                .split_whitespace()
                .any(|w| self.started_unit(w.trim_end_matches([':', '.', ','])));
        if manager && about_the_bus {
            return Some("the service manager");
        }
        None
    }
}

/// The units a bus itself runs as.
const BUS_UNITS: &[&str] = &["dbus.service", "dbus-broker.service", "dbus.socket"];

fn record_of(line: &Line, why: &str) -> Record {
    let opt = |v: &Option<String>| v.clone().map_or(Native::Null, Native::Str);
    let mut r = Record::observed_at(
        (DESCRIPTOR.id, DESCRIPTOR.prefix),
        "line",
        Kind::Event,
        Native::Map(vec![
            ("message".to_owned(), Native::Str(line.message.clone())),
            ("from".to_owned(), Native::Str(why.to_owned())),
            ("pid".to_owned(), line.pid.map_or(Native::Null, Native::U64)),
            ("uid".to_owned(), line.uid.map_or(Native::Null, Native::U64)),
            ("comm".to_owned(), opt(&line.comm)),
            ("identifier".to_owned(), opt(&line.identifier)),
            ("unit".to_owned(), opt(&line.unit)),
            ("user_unit".to_owned(), opt(&line.user_unit)),
            (
                "priority".to_owned(),
                line.priority.map_or(Native::Null, Native::U64),
            ),
        ]),
        crate::timing::monotonic_now_ns(),
    );
    r.stamps = vec![
        Stamp {
            clock: ClockSource::KernelMonotonic,
            value_ns: line.monotonic_ns,
            role: "received by journald".to_owned(),
        },
        Stamp {
            clock: ClockSource::Wall,
            value_ns: line.realtime_us.saturating_mul(1000),
            role: "received by journald".to_owned(),
        },
    ];
    r
}

/// The lines received between `start_ns` and `end_ns` on the monotonic
/// clock of this boot that bear on the bus.
pub(crate) fn observe(
    interest: &Interest,
    start_ns: u64,
    end_ns: u64,
) -> (Vec<Record>, DissectorOutcome) {
    let began = Stamp::instrument_now("started");
    let Some(boot) = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok() else {
        let fault = crate::fault::Fault::not_available("this machine's boot id couldn't be read");
        return (Vec::new(), DESCRIPTOR.fell_short(&fault, began));
    };
    // journalctl filters by the wall clock: From the span's start, less a
    // margin, and the monotonic span is kept below.
    let now_mono = crate::timing::monotonic_now_ns();
    let now_wall = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let since = now_wall.saturating_sub(now_mono.saturating_sub(start_ns) / 1_000_000_000 + 2);
    match journal::read(boot.trim(), since) {
        Err(fault) => (Vec::new(), DESCRIPTOR.fell_short(&fault, began)),
        Ok((lines, more)) => {
            let total = lines.len();
            // The units the bus started services in, so that their own lines
            // and the manager's about them are kept.
            let activated = crate::mechanism::units::activated_units(
                lines
                    .iter()
                    .filter(|l| l.pid.is_some_and(|p| interest.bus_pids.contains(&p)))
                    .map(|l| l.message.as_str()),
            );
            let mut interest = interest.clone();
            interest.units.extend(activated.into_values());
            let records: Vec<Record> = lines
                .iter()
                .filter(|l| l.monotonic_ns >= start_ns && l.monotonic_ns <= end_ns)
                .filter_map(|l| interest.why(l).map(|why| record_of(l, why)))
                .collect();
            let detail = format!(
                "{} of the {total} lines this user may read from the span bear on the bus{}. Each stamp is journald's \
                 receipt, after the line was written.",
                records.len(),
                if more {
                    format!(", and more than {} were there", journal::MAX_LINES)
                } else {
                    String::new()
                }
            );
            let n = records.len();
            (
                records,
                DESCRIPTOR.outcome(OutcomeStatus::Ran, n, Some(detail), began),
            )
        }
    }
}

/// The bus's processes from what the snapshot read: The process it named,
/// and the broker under its launcher.
pub(crate) fn bus_pids(driver_pid: Option<u64>) -> BTreeSet<u64> {
    let mut out = BTreeSet::new();
    let Some(pid) = driver_pid else { return out };
    out.insert(pid);
    if let Ok(children) = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")) {
        out.extend(
            children
                .split_whitespace()
                .filter_map(|c| c.parse::<u64>().ok()),
        );
    }
    out
}

/// The service manager that starts this bus's services: The user's for a
/// session bus, and 1 otherwise. The system's manager knows the user's as
/// the main process of `user@<uid>.service`, and says so to any user.
pub(crate) fn manager_pid(session: bool) -> Option<u64> {
    if !session {
        return Some(1);
    }
    let uid = rustix::process::getuid().as_raw();
    let out = std::process::Command::new("systemctl")
        .args([
            "show",
            &format!("user@{uid}.service"),
            "--property=MainPID",
            "--value",
        ])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .ok()
        .filter(|p| *p > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal_line(pid: u64, comm: &str, user_unit: &str, message: &str) -> Line {
        Line {
            monotonic_ns: 0,
            realtime_us: 0,
            pid: Some(pid),
            uid: Some(1000),
            comm: Some(comm.to_owned()),
            identifier: Some(comm.to_owned()),
            unit: Some("user@1000.service".to_owned()),
            user_unit: Some(user_unit.to_owned()),
            priority: Some(6),
            message: message.to_owned(),
        }
    }

    #[test]
    fn the_unit_the_bus_started_a_service_in_keeps_its_lines() {
        // The lines of a start on Debian 13's session bus, through the user's
        // manager, of a unit not named after its bus name.
        let interest = Interest {
            names: ["com.example.Previewer".to_owned()].into(),
            manager_pid: Some(798),
            units: ["com-example-previewer.service".to_owned()].into(),
            ..Interest::default()
        };
        let starting = journal_line(
            798,
            "systemd",
            "init.scope",
            "Starting com-example-previewer.service - Example previewer...",
        );
        assert_eq!(interest.why(&starting), Some("the service manager"));
        let own = journal_line(
            2167,
            "python3",
            "com-example-previewer.service",
            "cache loaded",
        );
        assert_eq!(interest.why(&own), Some("a service the bus started"));
        let other = journal_line(2200, "python3", "other.service", "cache loaded");
        assert_eq!(interest.why(&other), None);
    }

    #[test]
    fn a_started_unit_belongs_to_this_bus_only_by_its_name() {
        let interest = Interest {
            names: ["com.example.Slow".to_owned()].into(),
            ..Interest::default()
        };
        assert!(interest.started_unit("dbus-:1.4184-com.example.Slow@0.service"));
        assert!(!interest.started_unit("dbus-:1.4184-com.example.Fails@0.service"));
        assert!(!interest.started_unit("dbus.service"));
    }
}
