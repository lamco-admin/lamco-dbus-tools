//! Errors: Each error name by who sent it and the call it answered, with
//! the bus's own apart from the services'.
//!
//! An error the bus sends in answer to a call to a service is the bus
//! refusing or failing to deliver it: Access denied, no such name, or the
//! service not answering in time.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde::Serialize;

use crate::lens::calls::Calls;
use crate::lens::ownership::label;
use crate::lens::traffic::{BUS, Kind, Traffic};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Row {
    pub error_name: String,
    /// The bus sent it.
    pub by_bus: bool,
    /// The bus sent it in answer to a call to someone else: It refused the
    /// call, or couldn't deliver it, or gave up waiting.
    pub bus_for_a_service: bool,
    pub sender: Option<String>,
    /// The call it answered, as `destination interface.member`.
    pub call: Option<String>,
    pub count: usize,
    pub records: Vec<usize>,
    /// For a refusal: The bus's own log line about it, when the capture
    /// holds the journal and the bus logged one.
    pub logged: Option<String>,
    /// For a refusal `SELinux` decided: The permission denied and the two
    /// contexts, from the access vector record logged beside the bus's line.
    pub selinux: Option<String>,
}

pub(crate) fn of(traffic: &Traffic, calls: &Calls<'_>) -> Vec<Row> {
    let answered: BTreeMap<usize, &crate::lens::calls::Pair<'_>> = calls
        .pairs
        .iter()
        .filter_map(|p| Some((p.answer?.record, p)))
        .collect();
    let mut rows: BTreeMap<(String, Option<String>, Option<String>), Row> = BTreeMap::new();
    for msg in traffic.msgs.iter().filter(|m| m.kind == Kind::Error) {
        let pair = answered.get(&msg.record);
        let call = pair.map(|p| {
            format!(
                "{} {}",
                p.call.destination.as_deref().unwrap_or("-"),
                p.call.method()
            )
        });
        let by_bus = msg.sender.as_deref() == Some(BUS);
        let for_service =
            by_bus && pair.is_some_and(|p| p.call.destination.as_deref() != Some(BUS));
        let name = msg
            .error_name
            .clone()
            .unwrap_or_else(|| "(no error name)".to_owned());
        let sender = if by_bus {
            Some(BUS.to_owned())
        } else {
            msg.sender.clone()
        };
        let row = rows
            .entry((name.clone(), sender.clone(), call.clone()))
            .or_insert_with(|| Row {
                error_name: name,
                by_bus,
                bus_for_a_service: for_service,
                sender,
                call,
                count: 0,
                records: Vec::new(),
                logged: None,
                selinux: None,
            });
        row.count += 1;
        row.records.push(msg.record);
    }
    let mut rows: Vec<Row> = rows.into_values().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.count));
    rows
}

/// A bus's line about a message it refused: dbus-daemon's `Rejected send
/// message`, or dbus-broker's `A security policy denied :1.5 to send ...`.
fn is_refusal(line: &str) -> bool {
    line.contains("Rejected") || line.contains("A security policy denied")
}

/// The access vector record `SELinux` makes of a D-Bus decision, which the bus logs
/// through the audit system beside its own line.
fn is_dbus_avc(line: &str) -> bool {
    line.contains("avc:") && line.contains("denied") && line.contains("tclass=dbus")
}

/// The bus's line about the refused call from `sender` to `member`, and
/// `SELinux`'s record beside it, when there is one: The permission and the
/// two contexts.
fn logged_for(lines: &[&str], sender: &str, member: &str) -> (Option<String>, Option<String>) {
    let quoted = (
        format!("sender=\"{sender}\""),
        format!("member=\"{member}\""),
    );
    let broker = (format!("denied {sender} to send"), format!(".{member} to "));
    let Some(at) = lines.iter().position(|l| {
        is_refusal(l)
            && ((l.contains(&quoted.0) && l.contains(&quoted.1))
                || (l.contains(&broker.0) && l.contains(&broker.1)))
    }) else {
        return (None, None);
    };
    // The record is logged just before the bus's line, or just after it.
    let avc = lines[at.saturating_sub(2)..at]
        .iter()
        .rev()
        .chain(lines.get(at + 1))
        .find(|l| is_dbus_avc(l))
        .map(|l| {
            let field = |k: &str| {
                l.split_whitespace()
                    .find_map(|w| w.strip_prefix(k))
                    .unwrap_or("?")
                    .to_owned()
            };
            let perm = l
                .split_once('{')
                .and_then(|(_, r)| r.split_once('}'))
                .map_or("?", |(p, _)| p.trim());
            format!(
                "SELinux denied {perm} from {} to {}",
                field("scontext="),
                field("tcontext=")
            )
        });
    (Some(lines[at].to_owned()), avc)
}

/// Joins each refusal the bus sent to its own log line about it: A line of
/// the bus's in the journal saying it rejected a message, naming the
/// refused call's sender and member, and `SELinux`'s record of it when it
/// decided.
pub(crate) fn join_logs(rows: &mut [Row], capture: &crate::capture::Capture, calls: &Calls<'_>) {
    let lines: Vec<&str> = capture
        .records
        .iter()
        .filter(|r| r.mechanism_id == "host-journal")
        .filter(|r| r.field("from").and_then(crate::record::Native::as_str) == Some("the bus"))
        .filter_map(|r| r.field("message").and_then(crate::record::Native::as_str))
        .filter(|m| is_refusal(m) || is_dbus_avc(m))
        .collect();
    if lines.is_empty() {
        return;
    }
    for row in rows
        .iter_mut()
        .filter(|r| r.by_bus && r.error_name.ends_with(".AccessDenied"))
    {
        let Some(call) = calls
            .pairs
            .iter()
            .find(|p| p.answer.is_some_and(|a| row.records.contains(&a.record)))
            .map(|p| p.call)
        else {
            continue;
        };
        let (Some(sender), Some(member)) = (call.sender.as_deref(), call.member.as_deref()) else {
            continue;
        };
        (row.logged, row.selinux) = logged_for(&lines, sender, member);
    }
}

pub(crate) fn text(rows: &[Row], traffic: &Traffic) -> String {
    let mut out = String::new();
    let total: usize = rows.iter().map(|r| r.count).sum();
    if total == 0 {
        return "No errors.\n".to_owned();
    }
    let (bus, services): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|r| r.by_bus);
    let _ = writeln!(
        out,
        "{total} errors: {} from the bus itself, {} from services.",
        bus.iter().map(|r| r.count).sum::<usize>(),
        services.iter().map(|r| r.count).sum::<usize>()
    );
    for (title, group) in [
        (
            "From the bus, about calls to services: Refused, not delivered, or not answered in time",
            bus.iter()
                .filter(|r| r.bus_for_a_service)
                .copied()
                .collect::<Vec<_>>(),
        ),
        (
            "From the bus, about calls to the bus",
            bus.iter()
                .filter(|r| !r.bus_for_a_service)
                .copied()
                .collect(),
        ),
        ("From services", services),
    ] {
        if group.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n{title}:");
        for r in group {
            let from = if r.by_bus {
                String::new()
            } else {
                format!(
                    " from {}",
                    r.sender
                        .as_deref()
                        .map_or_else(|| "-".to_owned(), |s| label(traffic, s))
                )
            };
            let call = r.call.as_deref().map_or_else(
                || ", answering a call not in the capture".to_owned(),
                |c| format!(", answering {c}"),
            );
            let _ = writeln!(out, "  {:>5}  {}{from}{call}", r.count, r.error_name);
            if let Some(line) = &r.logged {
                let _ = writeln!(out, "         the bus logged: {line}");
            }
            if let Some(why) = &r.selinux {
                let _ = writeln!(out, "         {why}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_joined_to_each_bus_s_line_and_selinux_s_record() {
        // Fedora 44, dbus-broker 37, SELinux enforcing: A socket labelled
        // cupsd_t calling logind.
        let avc = "USER_AVC pid=722 uid=81 auid=4294967295 ses=4294967295 subj=system_u:system_r:system_dbusd_t:s0-s0:c0.c1023 \
                   msg='avc:  denied  { send_msg } for  scontext=system_u:system_r:cupsd_t:s0 \
                   tcontext=system_u:system_r:systemd_logind_t:s0 tclass=dbus permissive=0 exe=\"/usr/bin/dbus-broker\"'";
        let broker = "A security policy denied :1.173 to send method call \
                      /org/freedesktop/login1:org.freedesktop.DBus.Peer.Ping to org.freedesktop.login1.";
        let (line, why) = logged_for(&[avc, broker], ":1.173", "Ping");
        assert_eq!(line.as_deref(), Some(broker));
        assert_eq!(
            why.as_deref(),
            Some(
                "SELinux denied send_msg from system_u:system_r:cupsd_t:s0 to system_u:system_r:systemd_logind_t:s0"
            )
        );
        // Another sender's refusal isn't this one's.
        assert_eq!(logged_for(&[avc, broker], ":1.174", "Ping"), (None, None));
        // dbus-daemon's own line, refused by its policy file: No SELinux.
        let daemon = "[session uid=1000 pid=1 pidfd=4] Rejected send message, 1 matched rules; type=\"method_call\", \
                      sender=\":1.2\" (uid=1000 pid=2 comm=\"x\") interface=\"com.example.Svc\" member=\"Echo\" error \
                      name=\"(unset)\" requested_reply=\"0\" destination=\"com.example.Svc\"";
        let (line, why) = logged_for(&[daemon], ":1.2", "Echo");
        assert_eq!(line.as_deref(), Some(daemon));
        assert_eq!(why, None);
    }
}
