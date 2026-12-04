//! `dbusdo policy probe`: A policy file given to each real daemon on a
//! private bus, probes sent, and each answer held to the evaluator.
//!
//! Neither daemon ships cases an evaluator can be checked against, so the
//! toolkit makes them: Each run records what the daemon of that version
//! answered, beside what the evaluator said and the rule it named. The bus
//! is configured with a base (everything open, or the stock system bus's
//! rules), then the file under test included, so a file from `system.d`
//! is probed as the system bus reads it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::policy::eval::{self, Message, Peer, Type};
use crate::policy::grammar::{self, Files, Implementation};
use crate::sandbox::mirror::{PrivateBus, StandIn};
use crate::transport::rawbus::{self, RawBus};

const WAIT: Duration = Duration::from_secs(5);

/// One probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Probe {
    /// A method call, with no interface header when `interface` is `None`.
    Call {
        destination: String,
        interface: Option<String>,
        member: String,
        path: String,
    },
    /// `RequestName`.
    Own { name: String },
}

impl Probe {
    /// `call DEST INTERFACE|- MEMBER [PATH]` or `own NAME`.
    pub(crate) fn parse(line: &str) -> Result<Self, String> {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            ["call", d, i, m] | ["call", d, i, m, _] => Ok(Self::Call {
                destination: (*d).to_owned(),
                interface: (*i != "-").then(|| (*i).to_owned()),
                member: (*m).to_owned(),
                path: w.get(4).map_or("/", |p| *p).to_owned(),
            }),
            ["own", n] => Ok(Self::Own {
                name: (*n).to_owned(),
            }),
            _ => Err(format!(
                "`{line}` isn't a probe: call DEST INTERFACE|- MEMBER [PATH], or own NAME"
            )),
        }
    }

    pub(crate) fn text(&self) -> String {
        match self {
            Self::Call {
                destination,
                interface,
                member,
                path,
            } => {
                format!(
                    "call {destination} {} {member} {path}",
                    interface.as_deref().unwrap_or("-")
                )
            }
            Self::Own { name } => format!("own {name}"),
        }
    }
}

/// The rules the file under test is included after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Base {
    /// Every send and receive allowed, as on a session bus; owning only as
    /// the file allows.
    Open,
    /// The stock system bus's rules: Calls denied but to the bus itself,
    /// signals and replies allowed, owning denied.
    System,
}

impl Base {
    fn text(self) -> &'static str {
        match self {
            Self::Open => {
                "  <policy context=\"default\">\n    <allow send_destination=\"*\"/>\n    <allow receive_sender=\"*\"/>\n  </policy>\n"
            }
            Self::System => {
                "  <policy context=\"default\">\n    <allow user=\"*\"/>\n    <deny own=\"*\"/>\n    <deny send_type=\"method_call\"/>\n    \
                 <allow send_type=\"signal\"/>\n    <allow send_requested_reply=\"true\" send_type=\"method_return\"/>\n    \
                 <allow send_requested_reply=\"true\" send_type=\"error\"/>\n    <allow receive_type=\"method_call\"/>\n    \
                 <allow receive_type=\"method_return\"/>\n    <allow receive_type=\"error\"/>\n    <allow receive_type=\"signal\"/>\n    \
                 <allow send_destination=\"org.freedesktop.DBus\" send_interface=\"org.freedesktop.DBus\"/>\n    \
                 <allow send_destination=\"org.freedesktop.DBus\" send_interface=\"org.freedesktop.DBus.Introspectable\"/>\n    \
                 <allow send_destination=\"org.freedesktop.DBus\" send_interface=\"org.freedesktop.DBus.Properties\"/>\n  </policy>\n"
            }
        }
    }
}

/// One probe on one implementation.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Answer {
    pub implementation: Implementation,
    pub probe: String,
    /// What the daemon did: `allowed`, `denied`, or the error it answered.
    pub observed: String,
    pub expected: String,
    /// The rule the evaluator named, by place and as written.
    pub rule: Option<String>,
    pub not_evaluated: Vec<String>,
    pub agree: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Run {
    pub implementation: Implementation,
    pub version: Option<String>,
    /// Whether it started on the file, and whether the evaluator said it would.
    pub started: bool,
    pub refusal_expected: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Report {
    pub policy: PathBuf,
    pub base: Base,
    pub user: String,
    pub runs: Vec<Run>,
    pub answers: Vec<Answer>,
    pub disagree: usize,
    /// Rules whose constructs have no oracle case.
    pub unproven: Vec<String>,
}

/// This user, by name, with its groups in the order the machine lists them.
pub(crate) fn me() -> Peer {
    let uid = rustix::process::getuid().as_raw();
    let words = |args: &[&str]| {
        std::process::Command::new("id")
            .args(args)
            .output()
            .ok()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let user = words(&["-un"])
        .into_iter()
        .next()
        .unwrap_or_else(|| uid.to_string());
    Peer {
        user,
        groups: words(&["-Gn"]),
        at_console: None,
        names: Vec::new(),
    }
}

pub(crate) fn version_of(which: Implementation) -> Option<String> {
    let program = match which {
        Implementation::Daemon => PathBuf::from("dbus-daemon"),
        Implementation::Broker => std::env::var_os("LAMCO_DBUS_BROKER_DIR")
            .map(|d| PathBuf::from(d).join("dbus-broker"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("dbus-broker")),
    };
    let out = std::process::Command::new(program)
        .arg("--version")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines()
        .next()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
}

fn config_policy(base: Base, file: &Path, stand_ins: &[String]) -> String {
    let mut p = base.text().to_owned();
    let _ = std::fmt::Write::write_fmt(
        &mut p,
        format_args!("  <include>{}</include>\n", file.display()),
    );
    if !stand_ins.is_empty() {
        p.push_str("  <policy context=\"mandatory\">\n");
        for n in stand_ins {
            let _ = std::fmt::Write::write_fmt(&mut p, format_args!("    <allow own=\"{n}\"/>\n"));
        }
        p.push_str("  </policy>\n");
    }
    p
}

/// What the evaluator says of one probe, from `client`, a connection of
/// `sender`: For a call, the send rules and, when they allow it, the
/// receive rules of the recipient, which is the same user.
fn verdict_for(policy: &grammar::Policy, p: &Probe, sender: &Peer, client: &str) -> eval::Verdict {
    match p {
        Probe::Call {
            destination,
            interface,
            member,
            path,
        } => {
            let m = Message {
                kind: Type::MethodCall,
                destination: Some(destination.clone()),
                path: Some(path.clone()),
                interface: interface.clone(),
                member: Some(member.clone()),
                fds: 0,
            };
            let owns = [destination.clone()];
            let send = eval::may_send(policy, sender, &m, Some(&owns));
            let recv = eval::may_receive(policy, sender, &m, &[client.to_owned()]);
            if send.allowed && !recv.allowed {
                recv
            } else {
                send
            }
        }
        Probe::Own { name } => eval::may_own(policy, sender, name),
    }
}

#[cfg(test)]
/// What the evaluator says of each probe on `which`, with no bus: The same
/// configuration the probe gives a daemon, read and evaluated. `None` for
/// all when the evaluator says the daemon refuses to start.
pub(crate) fn evaluate(
    which: Implementation,
    base: Base,
    file: &Path,
    probes: &[Probe],
    dir: &Path,
    sender: &Peer,
) -> Vec<(String, Option<String>)> {
    let destinations: Vec<String> = probes
        .iter()
        .filter_map(|p| {
            if let Probe::Call { destination, .. } = p {
                Some(destination.clone())
            } else {
                None
            }
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let _ = std::fs::create_dir_all(dir);
    probes
        .iter()
        .map(|p| {
            let stand = if matches!(p, Probe::Call { .. }) {
                destinations.clone()
            } else {
                Vec::new()
            };
            let conf = dir.join("bus.conf");
            let _ = std::fs::write(
                &conf,
                format!(
                    "<busconfig>\n{}</busconfig>\n",
                    config_policy(base, file, &stand)
                ),
            );
            let policy = grammar::read(&conf, which, &Files(PathBuf::from("/")), Path::new("/"));
            let v = policy
                .refused
                .is_none()
                .then(|| verdict_for(&policy, p, sender, ":1.1").word().to_owned());
            (p.text(), v)
        })
        .collect()
}

fn observed_of(got: &Result<rawbus::Got, String>) -> String {
    match got {
        Ok(g) => match g.error_name() {
            Some("org.freedesktop.DBus.Error.AccessDenied") => "denied".to_owned(),
            Some(e) => e.to_owned(),
            None => "allowed".to_owned(),
        },
        Err(e) => format!("no answer: {e}"),
    }
}

/// Sends one probe and sets the daemon's answer beside the evaluator's.
fn ask(
    client: &mut RawBus,
    policy: &grammar::Policy,
    p: &Probe,
    sender: &Peer,
    which: Implementation,
    base_file: &Path,
) -> Result<Answer, String> {
    let verdict = verdict_for(policy, p, sender, &client.unique);
    let got = match p {
        Probe::Call {
            destination,
            interface,
            member,
            path,
        } => {
            let bytes =
                client.method_call(Some(destination), path, interface.as_deref(), member, &())?;
            client.call(&RawBus::with_flags(&bytes, 2)?, WAIT)
        }
        Probe::Own { name } => {
            let bytes = client.method_call(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "RequestName",
                &(name.as_str(), 4_u32),
            )?;
            client.call(&bytes, WAIT)
        }
    };
    let observed = observed_of(&got);
    let expected = verdict.word().to_owned();
    Ok(Answer {
        implementation: which,
        probe: p.text(),
        agree: observed == expected,
        observed,
        expected,
        rule: verdict.by.as_ref().map(|r| {
            let place = if r.file == base_file {
                format!("the base, line {}", r.line)
            } else {
                r.place()
            };
            format!("{place} {}", r.text)
        }),
        not_evaluated: verdict.not_evaluated,
    })
}

/// Probes on one implementation, one bus for the calls and one for the
/// requests to own, since the calls need their destinations owned.
fn on(
    which: Implementation,
    file: &Path,
    base: Base,
    probes: &[Probe],
    work: &Path,
    sender: &Peer,
) -> Result<(Run, Vec<Answer>), String> {
    let mut answers = Vec::new();
    let mut run = Run {
        implementation: which,
        version: version_of(which),
        started: true,
        refusal_expected: None,
        notes: Vec::new(),
    };
    let destinations: Vec<String> = {
        let mut d: Vec<String> = probes
            .iter()
            .filter_map(|p| {
                if let Probe::Call { destination, .. } = p {
                    Some(destination.clone())
                } else {
                    None
                }
            })
            .filter(|d| d != "org.freedesktop.DBus")
            .collect();
        d.sort();
        d.dedup();
        d
    };
    for phase in ["calls", "owns"] {
        let mine: Vec<&Probe> = probes
            .iter()
            .filter(|p| {
                matches!(
                    (phase, p),
                    ("calls", Probe::Call { .. }) | ("owns", Probe::Own { .. })
                )
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        let dir = work.join(format!("{}-{phase}", which.label()));
        let stand = if phase == "calls" {
            destinations.clone()
        } else {
            Vec::new()
        };
        let text = config_policy(base, file, &stand);
        let bus = PrivateBus::start_as(&dir, &text, which);
        let policy = grammar::read(
            &dir.join("bus.conf"),
            which,
            &Files(PathBuf::from("/")),
            Path::new("/"),
        );
        // Notes on the configuration written here, the base's rules among
        // them, are about the probe's own bus and not the file probed.
        let own = dir.join("bus.conf");
        run.notes = policy
            .notes
            .iter()
            .filter(|n| n.file != own)
            .map(|n| format!("{}:{}: {}", n.file.display(), n.line, n.text))
            .collect();
        run.refusal_expected.clone_from(&policy.refused);
        let bus = match bus {
            Ok(b) => b,
            Err(why) => {
                run.started = false;
                run.notes.push(format!("didn't start: {why}"));
                return Ok((run, answers));
            }
        };
        let ins: Vec<StandIn> = stand
            .iter()
            .map(|n| StandIn::start(&bus.socket, std::slice::from_ref(n)))
            .collect::<Result<_, _>>()?;
        let mut client = RawBus::connect(&bus.socket, WAIT)?;
        for p in mine {
            answers.push(ask(
                &mut client,
                &policy,
                p,
                sender,
                which,
                &dir.join("bus.conf"),
            )?);
        }
        drop(client);
        drop(ins);
        drop(bus);
    }
    Ok((run, answers))
}

/// Probes `file` on each of `which` that's here.
pub(crate) fn run(
    file: &Path,
    base: Base,
    which: &[Implementation],
    probes: &[Probe],
    work: &Path,
) -> Result<Report, String> {
    let file = std::fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let sender = me();
    let mut runs = Vec::new();
    let mut answers = Vec::new();
    for w in which {
        if !PrivateBus::available(*w) {
            continue;
        }
        let (r, a) = on(*w, &file, base, probes, work, &sender)?;
        runs.push(r);
        answers.extend(a);
    }
    if runs.is_empty() {
        return Err("neither bus implementation can be started here".to_owned());
    }
    let refusals_wrong = runs
        .iter()
        .filter(|r| r.started == r.refusal_expected.is_some())
        .count();
    let disagree = answers.iter().filter(|a| !a.agree).count() + refusals_wrong;
    let unproven = [Implementation::Daemon]
        .iter()
        .flat_map(|i| {
            eval::unproven(&grammar::read(
                &file,
                *i,
                &Files(PathBuf::from("/")),
                Path::new("/"),
            ))
        })
        .collect();
    Ok(Report {
        policy: file,
        base,
        user: sender.user,
        runs,
        answers,
        disagree,
        unproven,
    })
}

pub(crate) fn text(r: &Report) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} on a base of {:?}, probed as {}:",
        r.policy.display(),
        r.base,
        r.user
    );
    for run in &r.runs {
        let _ = writeln!(
            out,
            "  {} {}: {}",
            run.implementation.label(),
            run.version.as_deref().unwrap_or("(version unknown)"),
            match (run.started, &run.refusal_expected) {
                (true, None) => "started".to_owned(),
                (false, Some(why)) => format!("refused to start, as the evaluator said: {why}"),
                (true, Some(why)) =>
                    format!("started, though the evaluator said it would refuse: {why}"),
                (false, None) => "refused to start, which the evaluator didn't expect".to_owned(),
            }
        );
        for n in &run.notes {
            let _ = writeln!(out, "    {n}");
        }
    }
    for a in &r.answers {
        let _ = writeln!(
            out,
            "{} {:<12} {:<52} {:<8} {}",
            if a.agree { " " } else { "!" },
            a.implementation.label(),
            a.probe,
            a.observed,
            if a.agree {
                String::new()
            } else {
                format!("(the evaluator said {})", a.expected)
            }
        );
        if let Some(rule) = &a.rule {
            let _ = writeln!(out, "      by {rule}");
        }
        for n in &a.not_evaluated {
            let _ = writeln!(out, "      not evaluated: {n}");
        }
    }
    if !r.unproven.is_empty() {
        let _ = writeln!(
            out,
            "Rules with constructs no oracle case covers yet, read but not proven: {}",
            r.unproven.join("; ")
        );
    }
    let _ = writeln!(
        out,
        "{}",
        if r.disagree == 0 {
            "The evaluator agrees with every daemon on every probe.".to_owned()
        } else {
            format!(
                "The evaluator and a daemon disagree on {} probes, marked !.",
                r.disagree
            )
        }
    );
    // A file under the current directory is named from it, as it was most
    // likely given; the JSON keeps the full path.
    match std::env::current_dir() {
        Ok(here) if here != Path::new("/") => out.replace(&format!("{}/", here.display()), ""),
        _ => out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every answer each daemon version gave, kept in `tests/fixtures/oracle`,
    /// as the evaluator still says it, with no daemon running.
    #[test]
    fn the_evaluator_still_says_what_each_daemon_answered() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut checked = 0;
        for version in std::fs::read_dir(root.join("tests/fixtures/oracle"))
            .expect("fixtures")
            .flatten()
        {
            for f in std::fs::read_dir(version.path())
                .expect("a version")
                .flatten()
            {
                let doc: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(f.path()).expect("read"))
                        .expect("JSON");
                let which = if doc["implementation"] == "daemon" {
                    Implementation::Daemon
                } else {
                    Implementation::Broker
                };
                let base = if doc["base"] == "system" {
                    Base::System
                } else {
                    Base::Open
                };
                let case = root
                    .join("tests/oracle")
                    .join(f.path().with_extension("conf").file_name().expect("a name"));
                let probes: Vec<Probe> = std::fs::read_to_string(case.with_extension("probes"))
                    .expect("probes")
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .map(|l| Probe::parse(l).expect("a probe"))
                    .collect();
                let dir = std::env::temp_dir()
                    .join(format!("oracle-fixture-{}-{checked}", std::process::id()));
                let said = evaluate(which, base, &case, &probes, &dir, &Peer::user("tester"));
                let _ = std::fs::remove_dir_all(&dir);
                if doc["started"] == false {
                    assert!(
                        said.iter().all(|(_, v)| v.is_none()),
                        "{}: the evaluator should say it refuses to start",
                        f.path().display()
                    );
                    checked += 1;
                    continue;
                }
                let answered: Vec<(String, String)> = doc["answers"]
                    .as_array()
                    .expect("answers")
                    .iter()
                    .map(|a| {
                        (
                            a["probe"].as_str().unwrap_or_default().to_owned(),
                            a["observed"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect();
                for (probe, observed) in &answered {
                    let mine = said
                        .iter()
                        .find(|(p, _)| p == probe)
                        .and_then(|(_, v)| v.clone());
                    assert_eq!(
                        mine.as_deref(),
                        Some(observed.as_str()),
                        "{}: {probe}",
                        f.path().display()
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "fixtures are there");
    }
}
