//! `host-units`: The service manager's units behind a bus's services, as
//! `systemctl show` gives them: State, result, and when each step happened
//! on the monotonic clock.
//!
//! Layer 0 for the files `systemctl` reads, layer 1 as it asks the service
//! manager over its own bus. A unit a broker's launcher made to start a
//! service is transient: Once it has ended, the manager forgets it, and its
//! record says it wasn't found.
//!
//! For each name the journal says was started, it also asks for the units
//! meant to start that name: `dbus-NAME.service`, the alias a service file's
//! `SystemdService=` conventionally names, and `NAME.service` when its
//! `BusName=` is the name.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use crate::capture::{DissectorOutcome, OutcomeStatus};
use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Native, Record};
use crate::timing::Stamp;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "host-units",
    prefix: "host.units",
    layer: Layer::Files,
    transport: "host",
};

const PROPERTIES: &[&str] = &[
    "Id",
    "LoadState",
    "ActiveState",
    "SubState",
    "Result",
    "ExecMainStatus",
    "NRestarts",
    "InactiveExitTimestampMonotonic",
    "ActiveEnterTimestampMonotonic",
    "ActiveExitTimestampMonotonic",
    "InactiveEnterTimestampMonotonic",
];

/// The units the journal's lines name: Words ending in `.service` after
/// "Started " or before a colon, and dbus-daemon's `unit='U'`.
pub(crate) fn named_in(lines: &[Record]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for r in lines {
        let Some(message) = r.field("message").and_then(Native::as_str) else {
            continue;
        };
        for word in message.split_whitespace() {
            let w = word.trim_end_matches([':', '.', ',']);
            if w.ends_with(".service") && w.len() > ".service".len() {
                out.insert(w.to_owned());
            }
        }
        out.extend(unit_in(message));
    }
    out
}

/// The unit dbus-daemon names when it asks the service manager to start a
/// service: `Activating via systemd: service name='N' unit='U'`. It's the
/// service file's `SystemdService=`, which needn't be named after the bus
/// name at all, as `xdg-desktop-portal.service` isn't.
fn unit_in(message: &str) -> Option<String> {
    without_context(message)
        .starts_with("Activating via systemd")
        .then(|| message.split_once(" unit='"))
        .flatten()
        .and_then(|(_, rest)| rest.split_once('\''))
        .map(|(unit, _)| unit.to_owned())
        .filter(|u| !u.is_empty())
}

/// Each name the bus asked the service manager to start, with the unit it
/// named for it, from the bus's own lines.
pub(crate) fn activated_units<'a>(
    messages: impl Iterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for message in messages {
        if let Some(unit) = unit_in(message)
            && let Some((_, rest)) = message.split_once("service name='")
            && let Some((name, _)) = rest.split_once('\'')
        {
            out.insert(name.to_owned(), unit);
        }
    }
    out
}

/// What `systemctl show` is asked of a unit meant to start a name.
const MEANT_FOR_PROPERTIES: &[&str] = &["Id", "Names", "LoadState", "BusName", "FragmentPath"];

/// The bus names the journal's lines say were started: dbus-daemon's
/// `Activating service name='N'` and `Activating via systemd: service
/// name='N'`, and the unit dbus-broker's launcher makes, `dbus-:1.5-N@0.service`.
pub(crate) fn started_in(lines: &[Record]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for r in lines {
        let Some(message) = r.field("message").and_then(Native::as_str) else {
            continue;
        };
        if without_context(message).starts_with("Activating")
            && let Some((_, rest)) = message.split_once("service name='")
            && let Some((name, _)) = rest.split_once('\'')
        {
            out.insert(name.to_owned());
        }
        for word in message.split_whitespace() {
            if let Some(name) = word
                .trim_end_matches([':', '.', ','])
                .strip_prefix("dbus-:")
                .and_then(|r| r.split_once('-'))
                .and_then(|(_, rest)| rest.rsplit_once('@'))
                .map(|(name, _)| name)
                .filter(|n| n.contains('.'))
            {
                out.insert(name.to_owned());
            }
        }
    }
    out
}

/// A journal line from dbus-daemon without the context it puts first,
/// `[system] ` or `[session uid=1000 pid=1234 pidfd=4] `.
pub(crate) fn without_context(message: &str) -> &str {
    message
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("] "))
        .map_or(message, |(_, line)| line)
}

fn show(unit: &str, user: bool) -> Native {
    show_with(unit, user, PROPERTIES)
}

fn show_with(unit: &str, user: bool, properties: &[&str]) -> Native {
    let mut cmd = Command::new("systemctl");
    if user {
        cmd.arg("--user");
    }
    cmd.arg("show")
        .arg(unit)
        .arg(format!("--property={}", properties.join(",")));
    match cmd.output() {
        Err(e) => Native::not_read(format!("systemctl couldn't be run: {e}")),
        Ok(out) if !out.status.success() => {
            Native::not_read(format!("systemctl show exited with {}", out.status))
        }
        Ok(out) => Native::Map(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| {
                    let value =
                        if k.ends_with("Monotonic") || k == "ExecMainStatus" || k == "NRestarts" {
                            v.parse::<u64>().map_or_else(
                                |_| Native::Str(v.to_owned()),
                                |n| {
                                    // The manager gives its monotonic stamps in microseconds.
                                    if k.ends_with("Monotonic") {
                                        Native::U64(n.saturating_mul(1000))
                                    } else {
                                        Native::U64(n)
                                    }
                                },
                            )
                        } else {
                            Native::Str(v.to_owned())
                        };
                    let key = if k.ends_with("Monotonic") {
                        format!("{k}_ns")
                    } else {
                        k.to_owned()
                    };
                    (key, value)
                })
                .collect(),
        ),
    }
}

/// Each unit's state, and for each started name the units meant to start
/// it, from the user's manager for a session bus and the system's otherwise:
/// The two named after it, and the one the bus said it started it in.
pub(crate) fn observe(
    units: &BTreeSet<String>,
    started: &BTreeSet<String>,
    activated: &BTreeMap<String, String>,
    user: bool,
) -> (Vec<Record>, DissectorOutcome) {
    let began = Stamp::instrument_now("started");
    let manager = || Native::Str(if user { "user" } else { "system" }.to_owned());
    let mut records: Vec<Record> = units
        .iter()
        .map(|u| {
            DESCRIPTOR.record(
                "unit",
                Native::Map(vec![
                    ("unit".to_owned(), Native::Str(u.clone())),
                    (
                        "manager".to_owned(),
                        Native::Str(if user { "user" } else { "system" }.to_owned()),
                    ),
                    ("state".to_owned(), show(u, user)),
                ]),
            )
        })
        .collect();
    let n = records.len();
    records.extend(started.iter().map(|name| {
        DESCRIPTOR.record(
            "meant_for",
            Native::Map(vec![
                ("name".to_owned(), Native::Str(name.clone())),
                ("manager".to_owned(), manager()),
                (
                    "units".to_owned(),
                    Native::List(
                        [format!("dbus-{name}.service"), format!("{name}.service")]
                            .into_iter()
                            .chain(activated.get(name).cloned())
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .map(|asked| {
                                Native::Map(vec![
                                    ("asked".to_owned(), Native::Str(asked.clone())),
                                    (
                                        "state".to_owned(),
                                        show_with(&asked, user, MEANT_FOR_PROPERTIES),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        )
    }));
    let detail = format!(
        "{n} units the journal's lines named, and the units meant to start {} names it says were started, read \
         with systemctl show. A transient unit that has ended reads as not-found: The manager forgets it.",
        started.len()
    );
    (
        records,
        DESCRIPTOR.outcome(OutcomeStatus::Ran, n, Some(detail), began),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(message: &str) -> Record {
        crate::mechanism::journal::DESCRIPTOR.record(
            "line",
            Native::Map(vec![(
                "message".to_owned(),
                Native::Str(message.to_owned()),
            )]),
        )
    }

    #[test]
    fn the_unit_dbus_daemon_started_a_name_in_is_read_from_its_line() {
        // Debian 13's session bus, starting a service whose file has
        // SystemdService=com-example-previewer.service.
        let message = "[session uid=1000 pid=815 pidfd=5] Activating via systemd: service \
                       name='com.example.Previewer' unit='com-example-previewer.service' requested by ':1.127' \
                       (uid=1000 pid=2166 comm=\"busctl --user call com.example.Previewer /preview\")";
        let activated = activated_units([message].into_iter());
        assert_eq!(
            activated.get("com.example.Previewer").map(String::as_str),
            Some("com-example-previewer.service")
        );
        assert!(named_in(&[line(message)]).contains("com-example-previewer.service"));
        // A start by the bus itself names no unit.
        assert!(
            activated_units(
                [
                    "[session uid=1000 pid=1 pidfd=4] Activating service name='com.example.A' \
                 requested by ':1.2' (uid=1000 pid=2 comm=\"x\")"
                ]
                .into_iter()
            )
            .is_empty()
        );
    }

    #[test]
    fn the_started_names_are_read_from_each_bus_s_lines() {
        let lines = [
            // dbus-daemon 1.16 on a session bus, starting the program itself.
            line(
                "[session uid=1000 pid=2118540 pidfd=4] Activating service name='com.example.A' requested by ':1.2' \
                 (uid=1000 pid=2118508 comm=\"x\")",
            ),
            // dbus-daemon on a system bus, through the service manager.
            line(
                "[system] Activating via systemd: service name='org.freedesktop.hostname1' \
                 unit='dbus-org.freedesktop.hostname1.service' requested by ':1.9' (uid=1000 pid=1 comm=\"x\")",
            ),
            // dbus-broker's launcher's unit, as the service manager names it.
            line("Started dbus-:1.2-com.example.B@0.service."),
            line("Started session-2.scope - Session 2 of User alice."),
        ];
        let names: Vec<String> = started_in(&lines).into_iter().collect();
        assert_eq!(
            names,
            [
                "com.example.A",
                "com.example.B",
                "org.freedesktop.hostname1"
            ]
        );
    }

    #[test]
    fn a_line_without_context_is_left_as_it_is() {
        assert_eq!(without_context("[system] Activating x"), "Activating x");
        assert_eq!(without_context("Activating x"), "Activating x");
        assert_eq!(
            without_context("[unclosed Activating"),
            "[unclosed Activating"
        );
    }
}
