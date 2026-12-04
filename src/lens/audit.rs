//! The policy and exposure audit: Findings from a collection, a comparison
//! with an earlier one, and SARIF.
//!
//! Each finding carries a fingerprint built from what it's about, the rule
//! as written and its file, the name, or the action, and never from a line
//! number, so a finding keeps its fingerprint when lines move and an audit
//! of next month says which findings are new.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::PathBuf;

use serde::Serialize;

use crate::audit::collect::{Collection, Row, Which, table};
use crate::lens::findings::{Finding, finding};
use crate::policy::grammar::{Context, Implementation, Kind, Rule};

/// A finding with what it's about.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Found {
    #[serde(flatten)]
    pub finding: Finding,
    pub fingerprint: String,
    pub file: Option<PathBuf>,
    pub line: Option<u32>,
}

fn found(
    id: &'static str,
    detail: String,
    about: &str,
    file: Option<PathBuf>,
    line: Option<u32>,
) -> Found {
    Found {
        fingerprint: format!("{id}|{about}"),
        finding: finding(id, detail, Vec::new()),
        file,
        line,
    }
}

/// Whether a rule is in the bus's own root configuration, which sets the
/// bus's defaults on purpose: The checks below are for the files packages
/// and administrators add.
fn in_root(c: &Collection, r: &Rule) -> bool {
    c.policies
        .first()
        .and_then(|p| p.files.first())
        .is_some_and(|f| *f == r.file)
}

fn for_everyone(ctx: &Context) -> bool {
    matches!(
        ctx,
        Context::Default | Context::Mandatory | Context::AtConsole(_)
    ) || matches!(ctx, Context::User(u) | Context::Group(u) if u == "*")
}

fn rule_findings(c: &Collection, out: &mut Vec<Found>) {
    let Some(daemon) = c
        .policies
        .iter()
        .find(|p| p.implementation == Implementation::Daemon)
    else {
        return;
    };
    for b in &daemon.blocks {
        if let Some(why) = &b.dropped {
            out.push(found("POL-005", format!("{}:{}: The block for {why}, so its {} rules don't apply, a deny among them or not.", b.file.display(), b.line, b.rules.len()), &format!("{}|{why}", b.file.display()), Some(b.file.clone()), Some(b.line)));
        }
        if matches!(b.context, Context::AtConsole(_)) && !b.rules.is_empty() {
            out.push(found("POL-006", format!("{}:{}: An at_console block, which applies by whether a user has a seat, known only at run time; dbus-broker marks it deprecated.", b.file.display(), b.line), &format!("{}|at_console", b.file.display()), Some(b.file.clone()), Some(b.line)));
        }
        if c.bus != Which::System {
            continue;
        }
        for r in b
            .rules
            .iter()
            .filter(|r| r.allow && !in_root(c, r) && for_everyone(&b.context))
        {
            let about = format!("{}|{}", r.file.display(), r.text);
            match r.kind {
                Kind::Send if r.get("send_destination") == Some("*") => {
                    out.push(found(
                        "POL-002",
                        format!(
                            "{}:{}: {} lets every user send to every name on the system bus.",
                            r.file.display(),
                            r.line,
                            r.text
                        ),
                        &about,
                        Some(r.file.clone()),
                        Some(r.line),
                    ));
                }
                Kind::Send
                    if r.get("send_destination").is_none()
                        && ["send_interface", "send_member", "send_path"]
                            .iter()
                            .any(|k| r.get(k).is_some()) =>
                {
                    out.push(found("POL-001", format!("{}:{}: {} names no destination, so it opens that to every service on the bus. Lintian calls it dbus-policy-without-send-destination.", r.file.display(), r.line, r.text), &about, Some(r.file.clone()), Some(r.line)));
                }
                Kind::Own => {
                    out.push(found("POL-003", format!("{}:{}: {} lets every user take the name, and so stand in for the service to whoever calls it by name.", r.file.display(), r.line, r.text), &about, Some(r.file.clone()), Some(r.line)));
                }
                _ => {}
            }
        }
    }
}

/// Where the two implementations read the same files differently.
fn difference_findings(c: &Collection, out: &mut Vec<Found>) {
    let (Some(d), Some(b)) = (
        c.policies
            .iter()
            .find(|p| p.implementation == Implementation::Daemon),
        c.policies
            .iter()
            .find(|p| p.implementation == Implementation::Broker),
    ) else {
        return;
    };
    let mut by_file: std::collections::BTreeMap<PathBuf, Vec<String>> =
        std::collections::BTreeMap::new();
    let root = d.files.first().cloned();
    for n in &b.notes {
        if n.text.contains("dbus-broker") && Some(&n.file) != root.as_ref() {
            by_file
                .entry(n.file.clone())
                .or_default()
                .push(format!("line {}: {}", n.line, n.text));
        }
    }
    for r in d
        .blocks
        .iter()
        .filter(|x| x.dropped.is_none())
        .flat_map(|x| &x.rules)
        .filter(|r| !in_root(c, r))
    {
        if !r.allow && r.kind == Kind::Send && r.get("send_interface").is_some_and(|i| i != "*") {
            by_file.entry(r.file.clone()).or_default().push(format!("line {}: {} also refuses a call with no interface on dbus-daemon, and not on dbus-broker", r.line, r.text));
        }
        if r.allow && r.kind == Kind::Own && r.get("own").is_some_and(|o| o != "*") {
            by_file.entry(r.file.clone()).or_default().push(format!(
                "line {}: {} also grants the names below it on dbus-broker",
                r.line, r.text
            ));
        }
    }
    for (file, lines) in by_file {
        out.push(found(
            "POL-004",
            format!("{}: {}.", file.display(), lines.join("; ")),
            &format!("{}|{}", file.display(), lines.len()),
            Some(file),
            None,
        ));
    }
    for p in [d, b] {
        if let Some(why) = &p.refused {
            out.push(found(
                "POL-007",
                format!(
                    "{} refuses to start on this configuration: {why}.",
                    p.implementation.label()
                ),
                &format!("{}|refused", p.implementation.label()),
                None,
                None,
            ));
        }
    }
    // Both implementations read the same files, so a file that isn't
    // well-formed is noted by each: One finding for it, naming the
    // implementation only when the other read it.
    let mut malformed: Vec<(&std::path::Path, u32, &str, Vec<&str>)> = Vec::new();
    for p in [d, b] {
        for n in p
            .notes
            .iter()
            .filter(|n| n.text.starts_with("not well-formed"))
        {
            let label = p.implementation.label();
            match malformed
                .iter_mut()
                .find(|(f, l, t, _)| *f == n.file.as_path() && *l == n.line && *t == n.text)
            {
                Some((_, _, _, by)) => by.push(label),
                None => malformed.push((n.file.as_path(), n.line, n.text.as_str(), vec![label])),
            }
        }
    }
    for (file, line, text, by) in malformed {
        let only = if by.len() == 1 {
            format!(", as {} reads it", by[0])
        } else {
            String::new()
        };
        out.push(found(
            "POL-007",
            format!("{}:{line}: {text}{only}", file.display()),
            &format!("{}|not well-formed", file.display()),
            Some(file.to_path_buf()),
            Some(line),
        ));
    }
}

/// Session bus names that amount to running code or reading files as the
/// user, each with what it lets any peer do (T9, section 7.2).
const SESSION_REACH: &[(&str, &str)] = &[
    (
        "org.freedesktop.systemd1",
        "start any command as a unit of the user's service manager",
    ),
    (
        "org.freedesktop.Flatpak",
        "run commands on the host for a sandboxed application",
    ),
    (
        "org.freedesktop.secrets",
        "read the secrets of an unlocked keyring",
    ),
    (
        "ca.desrt.dconf",
        "change any setting, some of which start programs",
    ),
    (
        "org.a11y.Bus",
        "hand out the accessibility bus, where any peer reads the widget tree",
    ),
    (
        "org.gtk.vfs.Daemon",
        "mount and browse files on the user's behalf",
    ),
    (
        "org.gnome.Shell.Extensions",
        "install and run shell extensions",
    ),
];

fn name_findings(c: &Collection, rows: &[Row], out: &mut Vec<Found>) {
    for r in rows {
        let whole = r.reach.iter().any(|x| x.call_whole);
        let root = r.runs_as.as_deref().is_none_or(|u| u == "root");
        if c.bus == Which::System
            && whole
            && root
            && r.unit.is_some()
            && r.exposure.is_none_or(|e| e >= 9.0)
        {
            out.push(found(
                "AUD-001",
                format!(
                    "{}: Every user may call every method, it runs as root, and its unit {} {}.",
                    r.name,
                    r.unit.as_deref().unwrap_or("?"),
                    r.exposure.map_or("wasn't scored".to_owned(), |e| format!(
                        "scores {e} {}",
                        r.exposure_label.as_deref().unwrap_or("")
                    ))
                ),
                &r.name,
                r.service_file.clone(),
                None,
            ));
        }
        if let (Some(o), Some(unit)) = (&r.owner, &r.unit)
            && let Some(live) = &o.unit
            && live != unit
            && !std::path::Path::new(live)
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("scope"))
        {
            out.push(found(
                "AUD-007",
                format!(
                    "{}: Owned by process {} in {live}, where the files give {unit}.",
                    r.name,
                    o.pid.unwrap_or(0)
                ),
                &r.name,
                None,
                None,
            ));
        }
    }
    if c.bus == Which::Session {
        let held: Vec<String> = SESSION_REACH
            .iter()
            .filter_map(|(n, what)| {
                let row = rows.iter().find(|r| {
                    r.name == *n
                        || (n.starts_with("org.gtk.vfs") && r.name.starts_with("org.gtk.vfs"))
                })?;
                Some(format!(
                    "{} ({what}{})",
                    row.name,
                    row.owner.as_ref().map_or(String::new(), |o| format!(
                        "; held by {}",
                        o.unit.as_deref().unwrap_or(&o.unique)
                    ))
                ))
            })
            .collect();
        if !held.is_empty() {
            out.push(found(
                "AUD-006",
                format!("Any program of this user may call: {}.", held.join("; ")),
                "session",
                None,
                None,
            ));
        }
    }
}

fn polkit_findings(c: &Collection, rows: &[Row], out: &mut Vec<Found>) {
    if c.bus != Which::System {
        return;
    }
    // One finding for each service: Most such actions only read, which the
    // files can't say.
    let mut by: std::collections::BTreeMap<String, Vec<&crate::audit::polkit::Action>> =
        std::collections::BTreeMap::new();
    for a in c
        .actions
        .iter()
        .filter(|a| a.allow_any.as_deref() == Some("yes"))
    {
        by.entry(
            a.id.rsplit_once('.')
                .map_or(a.id.clone(), |(p, _)| p.to_owned()),
        )
        .or_default()
        .push(a);
    }
    for (prefix, acts) in by {
        let ids: Vec<&str> = acts.iter().map(|a| a.id.as_str()).collect();
        out.push(found(
            "AUD-002",
            format!(
                "{prefix}: {} granted to any client, without a prompt, from any session or none: {}. Whether each only reads isn't in the files.",
                if ids.len() == 1 { "one action is".to_owned() } else { format!("{} actions are", ids.len()) },
                ids.join(", ")
            ),
            &prefix,
            Some(acts[0].file.clone()),
            Some(acts[0].line),
        ));
    }
    for r in rows
        .iter()
        .filter(|r| r.runs_as.as_deref().is_none_or(|u| u == "root"))
    {
        let yes: Vec<&String> = r
            .actions
            .iter()
            .filter(|id| {
                c.actions
                    .iter()
                    .any(|a| &a.id == *id && a.allow_active.as_deref() == Some("yes"))
            })
            .collect();
        if !yes.is_empty() {
            out.push(found("AUD-003", format!("{}: {} of its actions are granted to an active local user without a prompt: {}.", r.name, yes.len(), yes.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")), &format!("{}|{}", r.name, yes.len()), None, None));
        }
    }
    for s in c
        .services
        .iter()
        .filter(|s| !s.name_matches_file && s.read_by.contains('d') && c.bus == Which::System)
    {
        out.push(found("AUD-004", format!("{}: Its name is {}, and dbus-daemon's activation helper finds a service by its file's name. Lintian calls it dbus-system-service-wrong-name.", s.path.display(), s.name.as_deref().unwrap_or("missing")), &s.path.display().to_string(), Some(s.path.clone()), None));
    }
    let unreadable: Vec<String> = c
        .unreadable
        .iter()
        .map(|u| format!("{} ({})", u.path.display(), u.why))
        .chain(
            c.rules
                .iter()
                .filter(|r| !r.readable)
                .map(|r| r.path.display().to_string()),
        )
        .collect();
    if !unreadable.is_empty() {
        out.push(found("AUD-005", format!("Not readable here, so the audit doesn't know what they grant: {}. Local rules there tend to loosen the defaults; run as root to read them.", unreadable.join(", ")), "unreadable", None, None));
    }
}

/// Every finding of a collection.
pub(crate) fn findings(c: &Collection) -> (Vec<Row>, Vec<Found>) {
    let rows = table(c);
    let mut out = Vec::new();
    rule_findings(c, &mut out);
    difference_findings(c, &mut out);
    name_findings(c, &rows, &mut out);
    polkit_findings(c, &rows, &mut out);
    // A fingerprint names a file as it is on the system read, not where the
    // tree was read from: Two trees in two directories, such as two images,
    // then compare file for file. The detail keeps the path as it was read.
    let root = c.root.display().to_string();
    let root = root.trim_end_matches('/');
    if !root.is_empty() {
        for f in &mut out {
            f.fingerprint = f.fingerprint.replace(root, "");
        }
    }
    (rows, out)
}

/// A finding's state against a baseline: SARIF's own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    New,
    Unchanged,
    Absent,
}

impl State {
    fn sarif(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Unchanged => "unchanged",
            Self::Absent => "absent",
        }
    }
}

/// What changed between two collections, beside the findings.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Change {
    pub what: String,
}

pub(crate) fn changes(old: &Collection, new: &Collection) -> Vec<Change> {
    let (a, b) = (table(old), table(new));
    let mut out = Vec::new();
    let names = |t: &[Row]| t.iter().map(|r| r.name.clone()).collect::<BTreeSet<_>>();
    let (na, nb) = (names(&a), names(&b));
    for n in nb.difference(&na) {
        out.push(Change {
            what: format!("new name {n}"),
        });
    }
    for n in na.difference(&nb) {
        out.push(Change {
            what: format!("name gone: {n}"),
        });
    }
    for r in &b {
        let Some(o) = a.iter().find(|x| x.name == r.name) else {
            continue;
        };
        for (x, y) in o.reach.iter().zip(&r.reach) {
            if x.call_whole != y.call_whole
                || x.own != y.own
                || x.call_interfaces != y.call_interfaces
            {
                out.push(Change {
                    what: format!(
                        "{} on {}: every user may now {}, where before {}",
                        r.name,
                        y.implementation.label(),
                        reach_words(y),
                        reach_words(x)
                    ),
                });
            }
        }
        if let (Some(e0), Some(e1)) = (o.exposure, r.exposure)
            && e1 > e0
        {
            out.push(Change {
                what: format!("{}: its unit's exposure rose from {e0} to {e1}", r.name),
            });
        }
        if crate::audit::polkit::looseness(r.loosest_active.as_deref())
            > crate::audit::polkit::looseness(o.loosest_active.as_deref())
        {
            out.push(Change {
                what: format!(
                    "{}: an action is looser for active users: {}",
                    r.name,
                    r.loosest_active.as_deref().unwrap_or("?")
                ),
            });
        }
    }
    out
}

fn reach_words(r: &crate::audit::collect::Reach) -> String {
    let call = if r.call_whole {
        "call every method".to_owned()
    } else if r.call_interfaces.is_empty() {
        "call nothing".to_owned()
    } else {
        format!("call {}", r.call_interfaces.join(", "))
    };
    format!("{call}{}", if r.own { " and own the name" } else { "" })
}

/// The findings of `new`, each with its state against `old`, and those of
/// `old` no longer there.
pub(crate) fn against(old: &[Found], new: &[Found]) -> Vec<(Found, State)> {
    let before: BTreeSet<&str> = old.iter().map(|f| f.fingerprint.as_str()).collect();
    let now: BTreeSet<&str> = new.iter().map(|f| f.fingerprint.as_str()).collect();
    let mut out: Vec<(Found, State)> = new
        .iter()
        .map(|f| {
            (
                f.clone(),
                if before.contains(f.fingerprint.as_str()) {
                    State::Unchanged
                } else {
                    State::New
                },
            )
        })
        .collect();
    out.extend(
        old.iter()
            .filter(|f| !now.contains(f.fingerprint.as_str()))
            .map(|f| (f.clone(), State::Absent)),
    );
    out
}

/// The findings as SARIF 2.1.0.
pub(crate) fn sarif(found: &[(Found, Option<State>)]) -> serde_json::Value {
    let rules: Vec<serde_json::Value> = crate::lens::findings::CATALOG
        .iter()
        .filter(|(id, _, _)| id.starts_with("POL-") || id.starts_with("AUD-"))
        .map(
            |(id, _, title)| serde_json::json!({ "id": id, "shortDescription": { "text": title } }),
        )
        .collect();
    let results: Vec<serde_json::Value> = found
        .iter()
        .map(|(f, state)| {
            let mut r = serde_json::json!({
                "ruleId": f.finding.id,
                "level": if matches!(f.finding.severity, crate::lens::findings::Severity::Problem) { "error" } else { "note" },
                "message": { "text": f.finding.detail },
                "partialFingerprints": { "lamcoDbusTools/v1": f.fingerprint },
            });
            if let Some(file) = &f.file {
                let mut loc = serde_json::json!({ "physicalLocation": { "artifactLocation": { "uri": format!("file://{}", file.display()) } } });
                if let Some(l) = f.line {
                    loc["physicalLocation"]["region"] = serde_json::json!({ "startLine": l });
                }
                r["locations"] = serde_json::json!([loc]);
            }
            if let Some(s) = state {
                r["baselineState"] = serde_json::json!(s.sarif());
            }
            r
        })
        .collect();
    serde_json::json!({
        "version": "2.1.0",
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "runs": [{ "tool": { "driver": { "name": "dbustell", "version": env!("CARGO_PKG_VERSION"), "rules": rules } }, "results": results }],
    })
}

/// The per-name table and the findings, as text.
pub(crate) fn text(
    c: &Collection,
    rows: &[Row],
    found: &[(Found, Option<State>)],
    changes: &[Change],
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "The {} bus under {}: {} names, {} service files, {} units{}, {} polkit actions, {} AppArmor profiles with D-Bus rules{}.",
        if c.bus == Which::System {
            "system"
        } else {
            "session"
        },
        c.root.display(),
        rows.len(),
        c.services.len(),
        c.units.len(),
        c.analyze_version
            .as_deref()
            .map_or(String::new(), |v| format!(" scored by {v}")),
        c.actions.len(),
        c.apparmor.len(),
        if c.selinux { ", SELinux on" } else { "" }
    );
    let _ = writeln!(
        out,
        "\n{:<44} {:<9} {:<30} {:>5} {:<24} ACTIONS",
        "NAME", "RUNS AS", "UNIT", "SCORE", "EVERY USER MAY"
    );
    for r in rows {
        let d = r.reach.first();
        let may = d.map_or("-".to_owned(), |x| {
            let mut w = if x.call_whole {
                "call all".to_owned()
            } else if x.call_interfaces.is_empty() {
                "call none".to_owned()
            } else {
                format!("call {} ifaces", x.call_interfaces.len())
            };
            if x.own {
                w.push_str(", own");
            }
            w
        });
        let _ = writeln!(
            out,
            "{:<44} {:<9} {:<30} {:>5} {:<24} {}{}",
            r.name,
            r.runs_as.as_deref().unwrap_or("-"),
            r.unit.as_deref().unwrap_or("-"),
            r.exposure.map_or("-".to_owned(), |e| format!("{e:.1}")),
            may,
            r.actions.len(),
            if r.differs() {
                "   (dbus-broker differs)"
            } else {
                ""
            }
        );
    }
    let _ = writeln!(out, "\n{} findings:", found.len());
    for (f, s) in found {
        let _ = writeln!(
            out,
            "{} {}{}: {}",
            f.finding.id,
            f.finding.title,
            s.map_or(String::new(), |s| format!(" [{}]", s.sarif())),
            f.finding.detail
        );
    }
    if !changes.is_empty() {
        let _ = writeln!(out, "\nChanged since the baseline:");
        for ch in changes {
            let _ = writeln!(out, "  {}", ch.what);
        }
    }
    out
}
