//! Findings: Named, repeatable observations about a capture, each with a
//! stable identifier and the records it rests on.
//!
//! A finding is a reading of the records and says so. Its identifier never
//! changes meaning; a finding that is dropped keeps its number retired.

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::bus::{BusFacts, Implementation, Packaged, version_numbers};
use crate::lens::traffic::Kind;
use crate::lens::{activation, calls, errors, ownership, pending, queues, signals, traffic};
use crate::record::Native;

/// How much a finding matters to someone reading a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Severity {
    /// Worth knowing. Nothing is wrong by itself.
    Notice,
    /// Something doesn't work as it should.
    Problem,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Finding {
    pub id: &'static str,
    pub severity: Severity,
    pub title: &'static str,
    /// What was seen, in this capture's own terms.
    pub detail: String,
    /// Indexes of the records the finding rests on. Empty when it rests on
    /// the capture's header or on a mechanism's outcome.
    pub records: Vec<usize>,
}

/// Every finding this build can report: Identifier, severity, title.
pub(crate) const CATALOG: &[(&str, Severity, &str)] = &[
    (
        "POL-001",
        Severity::Problem,
        "An allow with no destination opens an interface to every service",
    ),
    (
        "POL-002",
        Severity::Problem,
        "Every user may send to every name on the system bus",
    ),
    (
        "POL-003",
        Severity::Problem,
        "Every user may own a name on the system bus",
    ),
    (
        "POL-004",
        Severity::Notice,
        "A policy file reads differently on the two bus implementations",
    ),
    (
        "POL-005",
        Severity::Notice,
        "A policy block for a user or group this machine lacks is dropped whole",
    ),
    (
        "POL-006",
        Severity::Notice,
        "An at_console block, decided only at run time",
    ),
    (
        "POL-007",
        Severity::Problem,
        "A bus refuses its configuration, or a file isn't well-formed",
    ),
    (
        "AUD-001",
        Severity::Problem,
        "A root service every user may call, with little hardening",
    ),
    (
        "AUD-002",
        Severity::Notice,
        "Permission actions any client is granted without a prompt",
    ),
    (
        "AUD-003",
        Severity::Notice,
        "A root service's actions granted to active local users without a prompt",
    ),
    (
        "AUD-004",
        Severity::Problem,
        "A system service file whose name isn't its bus name",
    ),
    (
        "AUD-005",
        Severity::Notice,
        "Permission files the audit couldn't read",
    ),
    (
        "AUD-006",
        Severity::Notice,
        "Session bus names that amount to running code or reading files as the user",
    ),
    (
        "AUD-007",
        Severity::Notice,
        "A name owned by another unit than the files give",
    ),
    (
        "SBX-001",
        Severity::Problem,
        "A sandbox is granted a way out of it",
    ),
    (
        "SBX-002",
        Severity::Problem,
        "A running application's proxy enforces other options than its files give",
    ),
    (
        "SBX-003",
        Severity::Problem,
        "The host's proxy failed a probe for a known flaw",
    ),
    (
        "SBX-004",
        Severity::Notice,
        "A grant the application wasn't seen to use",
    ),
    (
        "SBX-005",
        Severity::Notice,
        "A proxy's options couldn't be read back",
    ),
    (
        "SBX-006",
        Severity::Problem,
        "The host's proxy and the evaluator of its filter disagreed",
    ),
    ("BUS-001", Severity::Notice, "No bus answered"),
    (
        "BUS-002",
        Severity::Notice,
        "Which program is the bus could not be told",
    ),
    (
        "BUS-003",
        Severity::Notice,
        "This dbus-daemon has the monitoring flaw fixed in 1.16.4",
    ),
    (
        "BUS-004",
        Severity::Notice,
        "dbus-broker took messages to anyone for a rule naming a destination",
    ),
    (
        "BUS-005",
        Severity::Problem,
        "This dbus-daemon is an upstream build without the reply fixes of 1.16.6",
    ),
    (
        "BUS-006",
        Severity::Notice,
        "This dbus-daemon's upstream version predates fixes its package may carry",
    ),
    (
        "NAME-001",
        Severity::Notice,
        "The bus would not say who is behind a connection",
    ),
    (
        "NAME-002",
        Severity::Notice,
        "A name has connections waiting to take it",
    ),
    (
        "INS-001",
        Severity::Notice,
        "The capture does not fully name its clock",
    ),
    (
        "CALL-001",
        Severity::Problem,
        "Calls were left without an answer",
    ),
    (
        "CALL-002",
        Severity::Problem,
        "Callers wait on each other in a ring",
    ),
    (
        "CALL-003",
        Severity::Problem,
        "The bus answered for a service that never did",
    ),
    (
        "CALL-004",
        Severity::Notice,
        "The bus refused or couldn't deliver calls",
    ),
    ("CALL-005", Severity::Notice, "A call took a second or more"),
    (
        "CALL-006",
        Severity::Problem,
        "A message was sent to a caller as though it answered its call",
    ),
    ("NAME-003", Severity::Notice, "A name changed hands"),
    (
        "NAME-004",
        Severity::Notice,
        "A name was lost and not retaken",
    ),
    (
        "NAME-005",
        Severity::Problem,
        "A connection isn't reading what's sent to it",
    ),
    ("SIG-001", Severity::Notice, "A signal came in a storm"),
    ("DRIFT-001", Severity::Problem, "An interface was removed"),
    ("DRIFT-002", Severity::Problem, "A method was removed"),
    ("DRIFT-003", Severity::Problem, "A signal was removed"),
    ("DRIFT-004", Severity::Problem, "A property was removed"),
    (
        "DRIFT-005",
        Severity::Problem,
        "A method's or signal's arguments changed",
    ),
    ("DRIFT-006", Severity::Problem, "A property's type changed"),
    (
        "DRIFT-007",
        Severity::Problem,
        "A property's access was narrowed or changed",
    ),
    (
        "DRIFT-008",
        Severity::Problem,
        "Whether a method replies changed",
    ),
    (
        "DRIFT-009",
        Severity::Problem,
        "A property's change signal changed in a way old clients rely on",
    ),
    ("DRIFT-010", Severity::Problem, "An object was removed"),
    (
        "DRIFT-011",
        Severity::Notice,
        "Added or widened: Old clients are unaffected, new ones need the new version",
    ),
    (
        "DRIFT-012",
        Severity::Notice,
        "Renamed, deprecated or annotated: Nothing on the wire changed",
    ),
    ("ACT-001", Severity::Problem, "A service failed to start"),
    (
        "ACT-002",
        Severity::Notice,
        "A service took a second or more to start",
    ),
    (
        "ACT-003",
        Severity::Problem,
        "A call asked for a name nothing provides",
    ),
    (
        "ACT-004",
        Severity::Notice,
        "A service was started for a caller that didn't wait for it",
    ),
    (
        "ACT-005",
        Severity::Problem,
        "A service started before the activation environment was complete",
    ),
    (
        "ACT-006",
        Severity::Notice,
        "A service was started outside the unit meant for it",
    ),
    (
        "INS-002",
        Severity::Notice,
        "The recording ended before it was asked to",
    ),
    (
        "INS-003",
        Severity::Problem,
        "Messages are missing from the recording",
    ),
    (
        "INS-004",
        Severity::Notice,
        "The times are another tool's wall clock",
    ),
];

/// A call unanswered this long by the end is a finding.
pub(crate) const WAITING_NS: u64 = 1_000_000_000;
/// A call that took this long is a finding.
pub(crate) const SLOW_NS: u64 = 1_000_000_000;
/// A start that took this long, from the request to the name being taken,
/// is a finding.
pub(crate) const SLOW_START_NS: u64 = 1_000_000_000;

pub(crate) fn finding(id: &'static str, detail: String, records: Vec<usize>) -> Finding {
    let (_, severity, title) = CATALOG
        .iter()
        .find(|(known, _, _)| *known == id)
        .expect("a finding is in the catalog");
    Finding {
        id,
        severity: *severity,
        title,
        detail,
        records,
    }
}

/// What a capture of a dbus-broker bus says of the bus itself: BUS-004.
fn broker_findings(capture: &Capture, found: &mut Vec<Finding>) {
    let rules = destinations_ignored(capture);
    if rules.is_empty() {
        return;
    }
    found.push(finding(
        "BUS-004",
        format!(
            "{}: dbus-broker never applies a rule's destination, so each took every message the rest of it takes, \
             sent to anyone. --service NAME is sender='NAME' or destination='NAME', so it takes everything here. \
             With dbuskeep keeping the bus, --rules-as-specified has the service apply destination as the \
             specification says.",
            rules.join("; ")
        ),
        Vec::new(),
    ));
}

/// The rules a recording's monitor was given that name a destination, when
/// the bus, or the service reading them as the bus does, filtered: Those
/// dbus-broker applied without their destination.
pub(crate) fn destinations_ignored(capture: &Capture) -> Vec<String> {
    use crate::listen::rule::{Reading, Rule};
    let Some(monitor) = capture
        .records
        .iter()
        .find(|r| r.mechanism_id == "instrument" && r.member == "monitor")
    else {
        return Vec::new();
    };
    let as_specified = monitor
        .field("filtered_by")
        .and_then(Native::as_str)
        .is_some_and(|f| f.contains("specification"));
    if as_specified {
        return Vec::new();
    }
    // The command's rules, as it was given them: Through the service, the
    // monitor's own rules are the service's, which are everything.
    monitor
        .field("asked")
        .and_then(|a| a.get("rules"))
        .or_else(|| monitor.field("rules"))
        .and_then(Native::as_list)
        .map(|rules| {
            rules
                .iter()
                .filter_map(Native::as_str)
                .filter(|t| {
                    Rule::parse(t, Reading::Specification).is_ok_and(|r| r.has_destination())
                })
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The findings of a dbus-daemon's version, by where its program came from:
/// An upstream build has what its version says, and a distribution's package
/// may carry fixes its upstream version predates, which only its own
/// release can say.
fn daemon_findings(version: Option<&str>, packaged: &Packaged) -> Vec<Finding> {
    let Some(version) = version else {
        return Vec::new();
    };
    let numbers = version_numbers(version);
    let before = |fixed: &[u32]| numbers.as_slice() < fixed;
    let mut predates = Vec::new();
    if before(DAEMON_FIXED) {
        predates.push("the monitoring flaw fixed in 1.16.4 (CVE-2026-120749)".to_owned());
    }
    if before(DAEMON_DROPS_POSED) {
        predates.push(
            "the reply flaws fixed in 1.16.6 (CVE-2026-143951 and CVE-2026-143952)".to_owned(),
        );
    }
    if predates.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    match packaged {
        Packaged::Unowned => {
            if before(DAEMON_FIXED) {
                found.push(finding(
                    "BUS-003",
                    format!(
                        "dbus-daemon {version}, which no package owns, so it's an upstream build. Before 1.16.4, an \
                         unprivileged user could crash a system bus while a privileged monitor was attached to it. It \
                         matters when this is a system bus and someone monitors it with privilege."
                    ),
                    Vec::new(),
                ));
            }
            found.push(finding(
                "BUS-005",
                format!(
                    "dbus-daemon {version}, which no package owns, so it's an upstream build without the fixes of \
                     1.16.6. The bus takes a signal or a method call carrying a pending call's serial as the call's \
                     reply and then refuses the true answer (CVE-2026-143952), and libdbus of the same release takes \
                     such a message as the answer (CVE-2026-143951). On a system bus, a service can forge answers to \
                     the callers it serves."
                ),
                Vec::new(),
            ));
        }
        Packaged::Owned {
            manager,
            name,
            version: release,
        } => found.push(finding(
            "BUS-006",
            format!(
                "dbus-daemon {version}, from the package {name} {release} ({manager}). Its upstream version predates \
                 {}. A distribution carries such fixes under the version it patched, so the package's own changelog \
                 or security notices say whether this one has them, and its upstream version doesn't.",
                say_some(&predates)
            ),
            Vec::new(),
        )),
        Packaged::NotRead => found.push(finding(
            "BUS-006",
            format!(
                "dbus-daemon {version}. Its upstream version predates {}. Which package it came from wasn't read, \
                 and a distribution carries such fixes under the version it patched, so its upstream version alone \
                 doesn't say whether it has them.",
                say_some(&predates)
            ),
            Vec::new(),
        )),
    }
    found
}

/// The first version of dbus-daemon without the flaw of BUS-003.
const DAEMON_FIXED: &[u32] = &[1, 16, 4];

/// The dbus-daemon version with the monitoring flaw of BUS-003, when this
/// bus is one. A distribution may have patched the flaw without changing the
/// version, which the version can't show.
pub(crate) fn known_flaw(facts: &BusFacts) -> Option<String> {
    if facts.implementation != Implementation::Daemon {
        return None;
    }
    facts
        .version
        .clone()
        .filter(|v| version_numbers(v).as_slice() < DAEMON_FIXED)
}

/// Whether the bus is a dbus-daemon whose version couldn't be read. That is
/// not a bus without the flaw of BUS-003: A daemon not restarted since an
/// upgrade runs the old program, whose file is gone, so no version of it can
/// be read, and that is the case the guard is for.
pub(crate) fn daemon_version_unread(facts: &BusFacts) -> bool {
    facts.implementation == Implementation::Daemon && facts.version.is_none()
}

fn texts(v: Option<&Native>) -> Vec<String> {
    v.and_then(Native::as_list)
        .unwrap_or_default()
        .iter()
        .filter_map(Native::as_str)
        .map(str::to_owned)
        .collect()
}

/// The sandbox findings: From an inventory's records, and from a probe's.
fn flatpak_app_findings(i: usize, r: &crate::record::Record, found: &mut Vec<Finding>) {
    let id = r.field("id").and_then(Native::as_str).unwrap_or("?");
    let escapes = r
        .field("escapes")
        .and_then(Native::as_list)
        .unwrap_or_default();
    if !escapes.is_empty() {
        let each: Vec<String> = escapes
            .iter()
            .map(|e| {
                let g = |k: &str| e.get(k).and_then(Native::as_str).unwrap_or("?");
                format!(
                    "{} ({}) reaches {}, which lets it {}",
                    g("granted"),
                    g("level"),
                    g("reaches"),
                    g("lets")
                )
            })
            .collect();
        found.push(finding(
            "SBX-001",
            format!("Flatpak {id}: {}.", each.join("; ")),
            vec![i],
        ));
    }
}

fn instance_findings(i: usize, r: &crate::record::Record, found: &mut Vec<Finding>) {
    let id = r.field("id").and_then(Native::as_str).unwrap_or("?");
    let app = r.field("app").and_then(Native::as_str).unwrap_or("?");
    if matches!(r.field("same_as_files"), Some(Native::Bool(false))) {
        let live = texts(r.field("session_options_live"));
        let files = texts(r.field("session_options_files"));
        let extra: Vec<&String> = live.iter().filter(|o| !files.contains(o)).collect();
        let missing: Vec<&String> = files.iter().filter(|o| !live.contains(o)).collect();
        found.push(finding(
                        "SBX-002",
                        format!(
                            "{app}, instance {id}: Its proxy also has {} and lacks {}. A command line given to flatpak run, or a \
                             change to the files since it started, would do it.",
                            if extra.is_empty() { "nothing".to_owned() } else { extra.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ") },
                            if missing.is_empty() { "nothing".to_owned() } else { missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ") }
                        ),
                        vec![i],
                    ));
    }
    let unread = texts(r.field("unread"));
    if let Some(why) = unread.first() {
        found.push(finding(
            "SBX-005",
            format!("{app}, instance {id}: {why}."),
            vec![i],
        ));
    }
}

fn probe_findings(i: usize, r: &crate::record::Record, found: &mut Vec<Finding>) {
    let report = r.field("report");
    let flawed: Vec<String> = report
        .and_then(|p| p.get("flaws"))
        .and_then(Native::as_list)
        .unwrap_or_default()
        .iter()
        .filter(|f| f.get("result").and_then(Native::as_str) == Some("flawed"))
        .map(|f| {
            format!(
                "{}: {}",
                f.get("id").and_then(Native::as_str).unwrap_or("?"),
                f.get("what").and_then(Native::as_str).unwrap_or("?")
            )
        })
        .collect();
    let version = report
        .and_then(|p| p.get("proxy_version"))
        .and_then(Native::as_str)
        .unwrap_or("its version unknown");
    if !flawed.is_empty() {
        found.push(finding(
            "SBX-003",
            format!(
                "{version}. The probe found the flaw, so the fix isn't in it: {}.",
                flawed.join("; ")
            ),
            vec![i],
        ));
    }
    let disagree = report
        .and_then(|p| p.get("disagree"))
        .and_then(Native::as_u64)
        .unwrap_or(0);
    if disagree > 0 {
        found.push(finding(
                        "SBX-006",
                        format!("{version}: {disagree} probes. The proxy has a flaw or a change the evaluator doesn't model; the probe's report says which probes."),
                        vec![i],
                    ));
    }
}

fn sandbox_findings(capture: &Capture, found: &mut Vec<Finding>) {
    let mut whole_firejail = Vec::new();
    for (i, r) in capture.records.iter().enumerate() {
        match (r.mechanism_id.as_ref(), r.member.as_str()) {
            ("sandbox-grants", "flatpak_app") => {
                flatpak_app_findings(i, r, found);
            }
            ("sandbox-grants", "firejail_profile") => {
                if r.field("session_reach").and_then(Native::as_str) == Some("whole") {
                    whole_firejail.push((
                        i,
                        r.field("name")
                            .and_then(Native::as_str)
                            .unwrap_or("?")
                            .to_owned(),
                    ));
                }
            }
            ("sandbox-instances", "flatpak_instance") => {
                instance_findings(i, r, found);
            }
            ("driver-acts", "sandbox_probe") => {
                probe_findings(i, r, found);
            }
            _ => {}
        }
    }
    if let Some((first, _)) = whole_firejail.first() {
        let names: Vec<&str> = whole_firejail
            .iter()
            .map(|(_, n)| n.as_str())
            .take(12)
            .collect();
        found.push(finding(
            "SBX-001",
            format!(
                "{} Firejail profiles leave the session bus whole, setting neither dbus-user filter nor none, so a program \
                 run with them may do everything this user may on it: {}{}.",
                whole_firejail.len(),
                names.join(", "),
                if whole_firejail.len() > names.len() { ", and others" } else { "" }
            ),
            vec![*first],
        ));
    }
}

pub(crate) fn of(capture: &Capture, facts: &BusFacts) -> Vec<Finding> {
    let mut found = Vec::new();
    // A capture of a sandbox inventory or of dbusdo's acts was never a reading
    // of a bus, so a bus not being examined in it says nothing.
    let not_of_a_bus = !capture.dissectors.is_empty()
        && capture.dissectors.iter().all(|d| {
            matches!(
                d.mechanism_id.as_str(),
                "sandbox-grants" | "sandbox-instances" | "driver-acts" | "relay-messages"
            )
        });
    if not_of_a_bus {
    } else if let Some(why) = &facts.not_examined {
        found.push(finding("BUS-001", why.clone(), Vec::new()));
    } else {
        match &facts.implementation {
            Implementation::Other(_) | Implementation::Unknown(_) => {
                found.push(finding(
                    "BUS-002",
                    format!(
                        "The process behind the bus: {}.",
                        facts.implementation.label()
                    ),
                    Vec::new(),
                ));
            }
            Implementation::Daemon => {
                found.extend(daemon_findings(facts.version.as_deref(), &facts.packaged));
            }
            Implementation::Broker => broker_findings(capture, &mut found),
        }
    }
    let refused: Vec<_> = facts
        .connections
        .iter()
        .filter(|c| c.refused.is_some())
        .collect();
    if let Some(first) = refused.first() {
        found.push(finding(
            "NAME-001",
            format!(
                "{} of {} connections, the first {} ({}).",
                refused.len(),
                facts.connections.len(),
                first.unique_name,
                first.refused.as_deref().unwrap_or("no reason given")
            ),
            refused.iter().map(|c| c.record).collect(),
        ));
    }
    for name in facts.names.iter().filter(|n| !n.waiting.is_empty()) {
        found.push(finding(
            "NAME-002",
            format!(
                "{} is owned by {} and {} waiting: {}.",
                name.name,
                name.owner.as_deref().unwrap_or("nobody"),
                if name.waiting.len() == 1 {
                    "one connection is"
                } else {
                    "several are"
                },
                name.waiting.join(", ")
            ),
            Vec::new(),
        ));
    }
    let clock = &capture.clock;
    if clock.machine_id.is_none() || clock.boot_id.is_none() || clock.instrument_clock_id.is_none()
    {
        found.push(finding("INS-001", "The machine, the boot or the clock's id is missing, so this capture's times can't be set against another's.".to_owned(), Vec::new()));
    }
    queue_findings(capture, &mut found);
    sandbox_findings(capture, &mut found);
    let traffic = traffic::read(capture);
    if !traffic.msgs.is_empty() {
        traffic_findings(capture, &traffic, &mut found);
    }
    found
}

fn say_some(list: &[String]) -> String {
    match list {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., final_one] if list.len() <= 4 => format!("{} and {final_one}", init.join(", ")),
        [first, second, rest @ ..] => format!("{first}, {second} and {} more", rest.len()),
    }
}

fn traffic_findings(capture: &Capture, traffic: &traffic::Traffic, found: &mut Vec<Finding>) {
    let calls = calls::of(traffic);
    let pending = pending::of_traffic(traffic);
    let late: Vec<&pending::Waiting> = pending
        .calls
        .iter()
        .filter(|c| c.waited_ns >= WAITING_NS)
        .collect();
    if let Some(first) = late.first() {
        found.push(finding(
            "CALL-001",
            format!(
                "{} calls had waited a second or more when the recording ended, the longest {} to {} {}.{} for {}.",
                late.len(),
                first.caller,
                first.destination.as_deref().unwrap_or("-"),
                first.interface.as_deref().unwrap_or("-"),
                first.member.as_deref().unwrap_or("-"),
                calls::span(first.waited_ns)
            ),
            late.iter().map(|c| c.record).collect(),
        ));
    }
    for ring in &pending.cycles {
        let records = pending
            .calls
            .iter()
            .filter(|c| ring.contains(&c.caller))
            .map(|c| c.record)
            .collect();
        found.push(finding(
            "CALL-002",
            format!(
                "{} each wait for the next to answer, and the last for the first, so none can.",
                ring.join(" -> ")
            ),
            records,
        ));
    }
    error_findings(capture, traffic, &calls, found);
    slow_findings(&calls, found);
    posed_findings(capture, traffic, &calls, found);
    activation_findings(capture, traffic, &calls, found);
    name_findings(traffic, found);
    recording_findings(capture, traffic, found);
}

fn error_findings(
    capture: &Capture,
    traffic: &traffic::Traffic,
    calls: &calls::Calls<'_>,
    found: &mut Vec<Finding>,
) {
    let mut rows = errors::of(traffic, calls);
    errors::join_logs(&mut rows, capture, calls);
    let gave_up: Vec<&errors::Row> = rows
        .iter()
        .filter(|r| r.bus_for_a_service && r.error_name == "org.freedesktop.DBus.Error.NoReply")
        .collect();
    if !gave_up.is_empty() {
        let calls_named: Vec<String> = gave_up.iter().filter_map(|r| r.call.clone()).collect();
        found.push(finding(
            "CALL-003",
            format!(
                "{} calls ended in NoReply from the bus, since the service left without answering or a time limit passed: {}.",
                gave_up.iter().map(|r| r.count).sum::<usize>(),
                say_some(&calls_named)
            ),
            gave_up.iter().flat_map(|r| r.records.clone()).collect(),
        ));
    }
    let refused: Vec<&errors::Row> = rows
        .iter()
        .filter(|r| r.bus_for_a_service && r.error_name != "org.freedesktop.DBus.Error.NoReply")
        .collect();
    if !refused.is_empty() {
        let what: Vec<String> = refused
            .iter()
            .map(|r| {
                format!(
                    "{} {}",
                    r.count,
                    r.error_name
                        .trim_start_matches("org.freedesktop.DBus.Error.")
                )
            })
            .collect();
        found.push(finding(
            "CALL-004",
            format!(
                "The bus answered calls to services itself: {}.{}",
                say_some(&what),
                refused
                    .iter()
                    .find_map(|r| r.logged.as_deref())
                    .map(|l| format!(" It logged: {l}"))
                    .unwrap_or_default(),
            ) + &refused
                .iter()
                .find_map(|r| r.selinux.as_deref())
                .map(|why| format!(" {why}."))
                .unwrap_or_default(),
            refused.iter().flat_map(|r| r.records.clone()).collect(),
        ));
    }
}

const SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";

fn activation_findings(
    capture: &Capture,
    traffic: &traffic::Traffic,
    calls: &calls::Calls<'_>,
    found: &mut Vec<Finding>,
) {
    let starts = activation::of(capture);
    for a in &starts.each {
        start_findings(a, starts.uncertainty_ns, found);
        missed_findings(a, found);
    }
    unknown_findings(traffic, calls, found);
}

/// ACT-001, ACT-002 and ACT-004: A start that failed, was slow, or lost its caller.
fn start_findings(
    a: &activation::Activation,
    uncertainty_ns: Option<u64>,
    found: &mut Vec<Finding>,
) {
    let by = a.requested_by.as_deref().unwrap_or("a caller");
    if a.outcome() == "failed" && a.error.as_deref() != Some(SERVICE_UNKNOWN) {
        let why = match (&a.failed, &a.error) {
            (Some((_, why, who)), _) => format!("as {who} logged it: {why}"),
            (None, Some(e)) => format!("the request was answered with {e}"),
            (None, None) => "no reason was recorded".to_owned(),
        };
        found.push(finding(
            "ACT-001",
            format!("{}, requested by {by}, didn't start, {why}.", a.name),
            [Some(a.request_record), a.failed.as_ref().map(|f| f.0)]
                .into_iter()
                .flatten()
                .collect(),
        ));
    }
    if let Some(t) = a.to_acquired_ns().filter(|t| *t >= SLOW_START_NS) {
        found.push(finding(
            "ACT-002",
            format!(
                "{} took its name {} after {by} asked for it{}{}.",
                a.name,
                calls::span(t),
                a.to_started_ns()
                    .map(|s| format!(", the start beginning {} in", calls::span(s)))
                    .unwrap_or_default(),
                uncertainty_ns
                    .map(|u| format!(", each figure ± {}", calls::span(u)))
                    .unwrap_or_default()
            ),
            [Some(a.request_record), a.acquired.map(|x| x.0)]
                .into_iter()
                .flatten()
                .collect(),
        ));
    }
    if let Some((record, at)) = a.caller_left {
        found.push(finding(
            "ACT-004",
            format!(
                "{by} asked for {} and left {} later, {}.",
                a.name,
                calls::span(at.saturating_sub(a.request_ns)),
                a.to_acquired_ns().map_or_else(
                    || "before the name was taken".to_owned(),
                    |t| format!("before the name was taken at {}", calls::span(t))
                )
            ),
            vec![a.request_record, record],
        ));
    }
}

/// ACT-005 and ACT-006: What a started service missed: Its environment, or its unit.
fn missed_findings(a: &activation::Activation, found: &mut Vec<Finding>) {
    for (record, at, names) in &a.environment_after {
        found.push(finding(
            "ACT-005",
            format!(
                "{} took its name {} before the activation environment was changed{}. A program's environment is \
                 set when it starts, so it runs without {}. A service started later gets it.",
                a.name,
                calls::span(at.saturating_sub(a.acquired.map_or(a.request_ns, |x| x.1))),
                if names.is_empty() {
                    String::new()
                } else {
                    format!(", setting {}", names.join(", "))
                },
                if names.is_empty() {
                    "what was set".to_owned()
                } else {
                    say_some(names)
                }
            ),
            [Some(a.request_record), a.acquired.map(|x| x.0), Some(*record)]
                .into_iter()
                .flatten()
                .collect(),
        ));
    }
    if let (Some(unit), Some(by @ (activation::Starter::Bus | activation::Starter::Launcher))) =
        (&a.meant_unit, a.started_by)
    {
        found.push(finding(
            "ACT-006",
            format!(
                "{}: {}, though the service manager has {unit} for it. The service file has no \
                 SystemdService= naming it, so the unit's settings, its sandboxing among them, didn't apply.",
                a.name,
                by.label()
            ),
            [Some(a.request_record), a.started.as_ref().map(|s| s.0)]
                .into_iter()
                .flatten()
                .collect(),
        ));
    }
}

/// The first version of dbus-daemon that drops a signal or a method call
/// carrying a reply serial (CVE-2026-143952).
const DAEMON_DROPS_POSED: &[u32] = &[1, 16, 6];

/// CALL-006: Messages sent to a caller as though they answered its call.
/// What the bus does with one is said as measured on 2026-12-09 with the
/// toolkit's tests, since a recording holds it either way: A monitor sees a
/// message before the bus decides whether to deliver it.
fn posed_findings(
    capture: &Capture,
    traffic: &traffic::Traffic,
    calls: &calls::Calls<'_>,
    found: &mut Vec<Finding>,
) {
    let Some(first) = calls.posed.first() else {
        return;
    };
    let what = match first.posed.kind {
        Kind::Signal => "a signal carrying its call's serial as a reply serial",
        Kind::Call => "a method call carrying its call's serial as a reply serial",
        Kind::Error => "an error from a connection other than the one called",
        _ => "a return from a connection other than the one called",
    };
    let call = first.call;
    let facts = crate::lens::bus::read(capture);
    let bus = posed_on_bus(
        &first.posed.kind,
        &facts.implementation,
        facts.version.as_deref(),
    );
    let mut records: Vec<usize> = calls
        .posed
        .iter()
        .flat_map(|p| [p.call.record, p.posed.record])
        .collect();
    records.sort_unstable();
    records.dedup();
    found.push(finding(
        "CALL-006",
        format!(
            "{}, {what}, from {} to {}, whose call went to {} {}.{}.{bus}",
            if calls.posed.len() == 1 {
                "One".to_owned()
            } else {
                format!("{}, the first", calls.posed.len())
            },
            who_is(
                capture,
                traffic,
                first.posed.sender.as_deref().unwrap_or("-")
            ),
            call.sender.as_deref().unwrap_or("-"),
            call.destination.as_deref().unwrap_or("-"),
            call.interface.as_deref().unwrap_or("-"),
            call.member.as_deref().unwrap_or("-"),
        ),
        records,
    ));
}

/// What a bus does with a message posing as an answer, as measured.
fn posed_on_bus(kind: &Kind, implementation: &Implementation, version: Option<&str>) -> String {
    if !matches!(kind, Kind::Signal | Kind::Call) {
        return " dbus-daemon 1.16.2 and 1.16.6 and dbus-broker 37 each drop a return from a connection \
                other than the one called."
            .to_owned();
    }
    match (implementation, version) {
        (Implementation::Daemon, Some(v)) if version_numbers(v).as_slice() < DAEMON_DROPS_POSED => {
            format!(
                " This bus, dbus-daemon {v}, takes such a message as the reply and refuses the true answer \
             (CVE-2026-143952), and a caller using libdbus before 1.16.6 takes it as its answer \
             (CVE-2026-143951)."
            )
        }
        (Implementation::Daemon, Some(v)) => {
            format!(" This bus, dbus-daemon {v}, drops such a message before the caller sees it.")
        }
        (Implementation::Broker, _) => {
            " dbus-broker 37 delivers such a message to the caller, and a caller \
             using libdbus before 1.16.6 takes it as its answer (CVE-2026-143951)."
                .to_owned()
        }
        _ => String::new(),
    }
}

/// ACT-003: Calls for a name nothing provides.
/// Whether `name` had an owner when the message at `record` was seen.
fn owned_at(traffic: &traffic::Traffic, name: &str, record: usize) -> bool {
    let mut owned = traffic.owners_at_start.contains_key(name);
    for c in traffic.changes.iter().take_while(|c| c.record < record) {
        if c.name == name {
            owned = !c.new.is_empty();
        }
    }
    owned
}

/// A call to a name is answered `ServiceUnknown` only when nobody owns it
/// and nothing can start it. `StartServiceByName` is answered so by
/// dbus-broker whenever there's no service file, owned or not
/// (`bus/driver.c` in dbus-broker 37), so a request to start a name counts
/// only when the name had no owner, and never for the bus's own name.
fn unknown_findings(
    traffic: &traffic::Traffic,
    calls: &calls::Calls<'_>,
    found: &mut Vec<Finding>,
) {
    let unknown: Vec<&calls::Pair<'_>> = calls
        .pairs
        .iter()
        .filter(|p| {
            p.answered_by_bus()
                && p.answer
                    .is_some_and(|x| x.error_name.as_deref() == Some(SERVICE_UNKNOWN))
        })
        .collect();
    let mut names: Vec<String> = Vec::new();
    let mut counted: Vec<&calls::Pair<'_>> = Vec::new();
    for p in unknown {
        let name = if p.call.member.as_deref() == Some("StartServiceByName")
            && p.call.destination.as_deref() == Some(traffic::BUS)
        {
            p.call
                .start_name
                .clone()
                .filter(|n| n != traffic::BUS && !owned_at(traffic, n, p.call.record))
        } else {
            p.call.destination.clone().filter(|d| !d.starts_with(':'))
        };
        let Some(n) = name else { continue };
        counted.push(p);
        if !names.contains(&n) {
            names.push(n);
        }
    }
    if !names.is_empty() {
        found.push(finding(
            "ACT-003",
            format!(
                "{} answered ServiceUnknown by the bus: No connection owns {} and no service file provides {}.",
                if counted.len() == 1 {
                    "1 call was".to_owned()
                } else {
                    format!("{} calls were", counted.len())
                },
                say_some(&names),
                if names.len() == 1 { "it" } else { "them" }
            ),
            counted
                .iter()
                .flat_map(|p| [p.call.record].into_iter().chain(p.answer.map(|a| a.record)))
                .collect(),
        ));
    }
}

fn slow_findings(calls: &calls::Calls<'_>, found: &mut Vec<Finding>) {
    let slow: Vec<&calls::Pair<'_>> = calls
        .pairs
        .iter()
        .filter(|p| p.took_ns().is_some_and(|t| t >= SLOW_NS))
        .collect();
    if let Some(worst) = slow.iter().max_by_key(|p| p.took_ns()) {
        found.push(finding(
            "CALL-005",
            format!(
                "{} calls took a second or more, the longest {} {} at {}.",
                slow.len(),
                worst.call.destination.as_deref().unwrap_or("-"),
                worst.call.method(),
                calls::span(worst.took_ns().unwrap_or(0))
            ),
            slow.iter()
                .flat_map(|p| {
                    [p.call.record]
                        .into_iter()
                        .chain(p.answer.map(|a| a.record))
                })
                .collect(),
        ));
    }
}

fn name_findings(traffic: &traffic::Traffic, found: &mut Vec<Finding>) {
    let owners = ownership::of(traffic);
    let hands: Vec<&ownership::NameHistory> =
        owners.names.iter().filter(|n| n.changed_hands()).collect();
    if !hands.is_empty() {
        let names: Vec<String> = hands.iter().map(|n| n.name.clone()).collect();
        found.push(finding(
            "NAME-003",
            format!(
                "{} names passed from one owner to another: {}.",
                hands.len(),
                say_some(&names)
            ),
            hands
                .iter()
                .flat_map(|n| n.changes.iter().map(|c| c.3))
                .collect(),
        ));
    }
    let lost: Vec<&ownership::NameHistory> = owners.names.iter().filter(|n| n.lost()).collect();
    if !lost.is_empty() {
        let names: Vec<String> = lost.iter().map(|n| n.name.clone()).collect();
        found.push(finding(
            "NAME-004",
            format!(
                "{} names had an owner and had none at the end: {}.",
                lost.len(),
                say_some(&names)
            ),
            lost.iter()
                .filter_map(|n| n.changes.last().map(|c| c.3))
                .collect(),
        ));
    }
    for storm in signals::of(traffic)
        .iter()
        .filter(|r| r.peak_per_second >= signals::STORM_PER_SECOND)
    {
        found.push(finding(
            "SIG-001",
            format!(
                "{} sent {} {} at {} in one second.",
                storm.sender.as_deref().unwrap_or("-"),
                storm.peak_per_second,
                storm.signal,
                storm.path.as_deref().unwrap_or("-")
            ),
            storm.peak_record.into_iter().collect(),
        ));
    }
}

fn recording_findings(capture: &Capture, traffic: &traffic::Traffic, found: &mut Vec<Finding>) {
    if let Some((index, record)) = capture
        .records
        .iter()
        .enumerate()
        .find(|(_, r)| r.mechanism_id == "instrument" && r.member == "monitor")
        && let Some(ended) = record.payload.get("ended").and_then(Native::as_str)
        && ended != "stopped"
    {
        let detail = record.payload.get("ended_detail");
        let text = if ended == "detached" {
            let at = detail
                .and_then(|d| d.get("at_position"))
                .and_then(Native::as_u64)
                .unwrap_or(0);
            let held = detail
                .and_then(|d| d.get("held_bytes"))
                .and_then(Native::as_u64);
            let budget = record
                .payload
                .get("budget_bytes")
                .and_then(Native::as_u64)
                .unwrap_or(0);
            match held {
                Some(held) => format!(
                    "The recorder detached itself at message {at}: {held} bytes waited to be written, past its budget \
                     of {budget}. The capture is whole up to there."
                ),
                None => format!(
                    "The recorder's helper detached itself at message {at}, past its budget of {budget}; how many \
                     bytes waited wasn't read. The capture is whole up to there."
                ),
            }
        } else {
            format!(
                "The recorder was cut off by the bus: {}. The capture is whole up to there.",
                detail.map(Native::to_text).unwrap_or_default()
            )
        };
        found.push(finding("INS-002", text, vec![index]));
    }
    let mut positions: Vec<u64> = traffic.msgs.iter().filter_map(|m| m.position).collect();
    positions.sort_unstable();
    let missing: u64 = positions
        .windows(2)
        .map(|w| w[1].saturating_sub(w[0]).saturating_sub(1))
        .sum();
    if missing > 0 {
        found.push(finding(
            "INS-003",
            format!("{missing} positions in what the monitor read have no record."),
            Vec::new(),
        ));
    }
    if traffic.clock == traffic::Clock::Wall {
        found.push(finding(
            "INS-004",
            "The messages' times are the wall clock of the tool that wrote the imported file. A figure across a jump of \
             that clock is wrong, and the file says nothing of which machine it came from."
                .to_owned(),
            Vec::new(),
        ));
    }
}

fn queue_findings(capture: &Capture, found: &mut Vec<Finding>) {
    let q = queues::of(capture);
    let traffic = traffic::read(capture);
    for x in q.each.iter().filter(|x| x.not_reading()) {
        found.push(finding(
            "NAME-005",
            format!(
                "The bus held {} at most for {} to read{}, over {} polls. A program that stops reading makes the bus \
                 hold what's sent to it, and past the bus's limit stall its senders or cut them off.",
                queues::bytes(x.peak_bytes),
                who_is(capture, &traffic, &x.unique_name),
                if x.growing { ", growing at every poll" } else { "" },
                q.polls
            ),
            x.records.clone(),
        ));
    }
}

/// A connection with the well-known names it held and the process behind it.
fn who_is(capture: &Capture, traffic: &traffic::Traffic, unique: &str) -> String {
    let facts = crate::lens::bus::read(capture);
    let process = facts
        .connections
        .iter()
        .find(|c| c.unique_name == unique)
        .and_then(|c| match (&c.comm, c.pid) {
            (Some(comm), Some(pid)) => Some(format!(", process {comm} ({pid})")),
            (Some(comm), None) => Some(format!(", process {comm}")),
            _ => None,
        });
    format!(
        "{}{}",
        ownership::label(traffic, unique),
        process.unwrap_or_default()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_list_is_said_with_and_before_the_last() {
        let l = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(say_some(&l(&["a"])), "a");
        assert_eq!(say_some(&l(&["a", "b"])), "a and b");
        assert_eq!(say_some(&l(&["a", "b", "c"])), "a, b and c");
        assert_eq!(say_some(&l(&["a", "b", "c", "d"])), "a, b, c and d");
        assert_eq!(say_some(&l(&["a", "b", "c", "d", "e"])), "a, b and 3 more");
    }

    #[test]
    fn an_identifier_is_in_the_catalog_once() {
        let mut ids: Vec<_> = CATALOG.iter().map(|(id, _, _)| *id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
        for (id, _, title) in CATALOG {
            assert!(
                id.split_once('-').is_some_and(|(family, number)| family
                    .chars()
                    .all(|c| c.is_ascii_uppercase())
                    && number.len() == 3),
                "{id}"
            );
            assert!(!title.ends_with('.'), "{id}: a title is not a sentence");
        }
    }

    #[test]
    fn what_a_bus_does_with_a_message_posing_as_an_answer_is_said_by_its_version() {
        let old = posed_on_bus(&Kind::Signal, &Implementation::Daemon, Some("1.16.4"));
        assert!(
            old.contains("takes such a message as the reply") && old.contains("CVE-2026-143952"),
            "{old}"
        );
        let new = posed_on_bus(&Kind::Call, &Implementation::Daemon, Some("1.16.6"));
        assert!(new.contains("drops such a message"), "{new}");
        let broker = posed_on_bus(&Kind::Signal, &Implementation::Broker, Some("37"));
        assert!(broker.contains("delivers such a message"), "{broker}");
        assert!(!broker.contains("  "), "{broker}");
        let unknown = posed_on_bus(&Kind::Signal, &Implementation::Daemon, None);
        assert_eq!(unknown, "");
        let other = posed_on_bus(&Kind::Return, &Implementation::Broker, None);
        assert!(other.contains("each drop a return"), "{other}");
    }

    #[test]
    fn a_daemon_older_than_a_fix_is_a_problem_only_as_an_upstream_build() {
        let ids = |v: &str, p: &Packaged| -> Vec<&'static str> {
            daemon_findings(Some(v), p).iter().map(|f| f.id).collect()
        };
        let debian = Packaged::Owned {
            manager: "dpkg".to_owned(),
            name: "dbus-daemon".to_owned(),
            version: "1.14.10-1~deb12u2".to_owned(),
        };
        assert_eq!(ids("1.16.2", &Packaged::Unowned), ["BUS-003", "BUS-005"]);
        assert_eq!(ids("1.16.4", &Packaged::Unowned), ["BUS-005"]);
        assert_eq!(ids("1.16.6", &Packaged::Unowned), Vec::<&str>::new());
        assert_eq!(ids("1.14.10", &debian), ["BUS-006"]);
        assert_eq!(ids("1.16.4", &Packaged::NotRead), ["BUS-006"]);
        assert_eq!(ids("1.16.6", &debian), Vec::<&str>::new());
        let said = &daemon_findings(Some("1.14.10"), &debian)[0].detail;
        assert!(
            said.contains("dbus-daemon 1.14.10-1~deb12u2 (dpkg)")
                && said.contains("1.16.4 (CVE-2026-120749) and the reply flaws"),
            "{said}"
        );
        assert_eq!(daemon_findings(None, &Packaged::Unowned).len(), 0);
    }
}
