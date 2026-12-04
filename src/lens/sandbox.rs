//! The sandbox lens: An inventory's grants, its findings, and with a
//! recording of the same time, which granted names each running
//! application's connections were seen calling.
//!
//! A host monitor sees a proxied application as its proxy's connections, so
//! the inventory's tie of each connection to its instance is what lets a
//! recording be read per application. Calls the proxy hid or refused never
//! reach the bus, and on dbus-daemon a monitor doesn't see them at all; what
//! the lens counts is what the bus passed on.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::findings::{self, Finding};
use crate::lens::traffic::{self, Kind};
use crate::record::Native;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Used {
    pub app: String,
    pub instance: String,
    pub connections: Vec<String>,
    /// Each destination its connections called, with how many calls.
    pub called: BTreeMap<String, usize>,
    /// The well-known names each unique destination called owned when the
    /// recording began, where it owned any.
    pub names_of: BTreeMap<String, Vec<String>>,
    /// Names granted at talk or own that weren't called.
    pub unused: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Report {
    pub findings: Vec<Finding>,
    pub used: Vec<Used>,
    /// Why nothing was said about use, when nothing was.
    pub use_not_read: Option<String>,
}

fn texts(v: Option<&Native>) -> Vec<String> {
    v.and_then(Native::as_list)
        .unwrap_or_default()
        .iter()
        .filter_map(Native::as_str)
        .map(str::to_owned)
        .collect()
}

/// The granted names of an application's session options, without its own
/// names, which every application gets, or the portals.
fn granted(options: &[String], app: &str) -> Vec<String> {
    options
        .iter()
        .filter_map(|o| {
            o.strip_prefix("--talk=")
                .or_else(|| o.strip_prefix("--own="))
        })
        .filter(|n| {
            !n.starts_with(app)
                && !n.starts_with("org.mpris.MediaPlayer2.")
                && !n.starts_with("org.freedesktop.portal.")
        })
        .map(str::to_owned)
        .collect()
}

pub(crate) fn of(inventory: &Capture, recording: Option<&Capture>) -> Report {
    let mut found: Vec<Finding> = findings::of(inventory, &crate::lens::bus::read(inventory))
        .into_iter()
        .filter(|f| f.id.starts_with("SBX-"))
        .collect();
    let mut used = Vec::new();
    let use_not_read = match recording {
        None => Some("no recording was given".to_owned()),
        Some(rec) if (rec.clock.machine_id.is_some() && rec.clock.machine_id != inventory.clock.machine_id) || rec.clock.boot_id != inventory.clock.boot_id => {
            Some("the recording is of another machine or boot, so its connections aren't the inventory's".to_owned())
        }
        Some(rec) => {
            let t = traffic::read(rec);
            for (i, r) in inventory.records.iter().enumerate() {
                if r.mechanism_id != "sandbox-instances" || r.member != "flatpak_instance" {
                    continue;
                }
                let connections = texts(r.field("connections"));
                if connections.is_empty() {
                    continue;
                }
                let app = r.field("app").and_then(Native::as_str).unwrap_or("?").to_owned();
                let mut called: BTreeMap<String, usize> = BTreeMap::new();
                for m in t.msgs.iter().filter(|m| m.kind == Kind::Call) {
                    if m.sender.as_ref().is_some_and(|s| connections.contains(s))
                        && let Some(d) = &m.destination
                    {
                        *called.entry(d.clone()).or_default() += 1;
                    }
                }
                // A unique destination is named by its owner's well-known
                // names as the recording saw them at the end, where it can be.
                let owners: BTreeMap<String, BTreeSet<String>> = t.owners_at_start.iter().fold(BTreeMap::new(), |mut acc, (n, o)| {
                    acc.entry(o.clone()).or_default().insert(n.clone());
                    acc
                });
                // An own grant is used by taking the name, which the bus's
                // owner changes show.
                let owned: BTreeSet<String> = t
                    .changes
                    .iter()
                    .filter(|c| connections.contains(&c.new))
                    .map(|c| c.name.clone())
                    .chain(t.owners_at_start.iter().filter(|(_, o)| connections.contains(o)).map(|(n, _)| n.clone()))
                    .collect();
                let reached: BTreeSet<String> = owned
                    .iter()
                    .cloned()
                    .chain(called
                    .keys()
                    .flat_map(|d| std::iter::once(d.clone()).chain(owners.get(d).into_iter().flatten().cloned())))
                    .collect();
                let options = texts(r.field("session_options_live"));
                let options = if options.is_empty() { texts(r.field("session_options_files")) } else { options };
                let mut unused: Vec<String> = granted(&options, &app)
                    .into_iter()
                    .filter(|g| !reached.iter().any(|n| crate::sandbox::exposure::covers(g, n)))
                    .collect();
                unused.sort();
                let names_of: BTreeMap<String, Vec<String>> = called
                    .keys()
                    .filter(|d| d.starts_with(':'))
                    .filter_map(|d| owners.get(d).map(|n| (d.clone(), n.iter().cloned().collect())))
                    .collect();
                if !unused.is_empty() {
                    found.push(findings::finding(
                        "SBX-004",
                        format!(
                            "{app}, instance {}: Granted {} and not seen calling it, or taking it, in the recording's {:.0} s. A grant used \
                             only now and then looks the same; a longer recording settles it.",
                            r.field("id").and_then(Native::as_str).unwrap_or("?"),
                            unused.join(", "),
                            t.seconds()
                        ),
                        vec![i],
                    ));
                }
                used.push(Used { instance: r.field("id").and_then(Native::as_str).unwrap_or("?").to_owned(), app, connections, called, names_of, unused });
            }
            None
        }
    };
    Report {
        findings: found,
        used,
        use_not_read,
    }
}

pub(crate) fn text(r: &Report) -> String {
    let mut out = String::new();
    if r.findings.is_empty() {
        let _ = writeln!(out, "No sandbox findings.");
    }
    for f in &r.findings {
        let _ = writeln!(out, "{} {}: {}", f.id, f.title, f.detail);
    }
    for u in &r.used {
        let _ = writeln!(
            out,
            "\n{} (instance {}), connections {}:",
            u.app,
            u.instance,
            u.connections.join(" ")
        );
        if u.called.is_empty() {
            let _ = writeln!(out, "  no calls seen");
        }
        for (d, n) in &u.called {
            match u.names_of.get(d) {
                Some(names) if !names.is_empty() => {
                    let shown = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                    let more = if names.len() > 3 {
                        format!(" and {} more", names.len() - 3)
                    } else {
                        String::new()
                    };
                    let _ = writeln!(out, "  {n:>6} calls to {d} ({shown}{more})");
                }
                _ => {
                    let _ = writeln!(out, "  {n:>6} calls to {d}");
                }
            }
        }
    }
    if let Some(why) = &r.use_not_read {
        let _ = writeln!(out, "\nWhat each application used isn't said: {why}.");
    }
    out
}
