//! Snap's grants: The `dbus` rules of the `AppArmor` profiles `snapd` writes for
//! each application, in `/var/lib/snapd/apparmor/profiles/snap.NAME.APP`.
//!
//! There's no proxy to run for a snap. The bus asks the kernel's security
//! module about each message, so a grant is read as rules and can't be
//! asked by execution from outside the snap's confinement.

use std::path::{Path, PathBuf};

use serde::Serialize;

pub(crate) const PROFILES: &str = "/var/lib/snapd/apparmor/profiles";

/// One `dbus` rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Rule {
    /// `send`, `receive`, `bind`, `eavesdrop`, as the rule lists them; empty
    /// for all.
    pub access: Vec<String>,
    pub bus: Option<String>,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    /// For `bind`: The name the snap may own.
    pub name: Option<String>,
    pub peer_name: Option<String>,
    pub peer_label: Option<String>,
    /// The rule as written.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Profile {
    /// `snap.NAME.APP`.
    pub label: String,
    pub path: PathBuf,
    pub rules: Vec<Rule>,
}

fn value_of(words: &str, key: &str) -> Option<String> {
    let at = words.find(&format!("{key}="))?;
    let rest = &words[at + key.len() + 1..];
    let v = if let Some(q) = rest.strip_prefix('"') {
        q.split('"').next().unwrap_or_default()
    } else {
        // An alternation like `{,.*}` holds commas of its own.
        let mut depth = 0_i32;
        let end = rest
            .char_indices()
            .find(|(_, c)| {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                depth <= 0 && matches!(c, ' ' | ',' | ')' | '\t')
            })
            .map_or(rest.len(), |(i, _)| i);
        &rest[..end]
    };
    Some(v.to_owned())
}

/// The `dbus` rules of a profile's text. A rule begins with the word
/// `dbus` and ends at the comma that closes it.
pub(crate) fn rules(text: &str) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if current.is_none()
            && (line == "dbus"
                || line.starts_with("dbus ")
                || line.starts_with("dbus,")
                || line.starts_with("dbus("))
        {
            current = Some(String::new());
        }
        let Some(acc) = current.as_mut() else {
            continue;
        };
        if !acc.is_empty() {
            acc.push(' ');
        }
        acc.push_str(line);
        if line.ends_with(',') {
            let text = current.take().unwrap_or_default();
            let body = text.trim_start_matches("dbus").trim_end_matches(',').trim();
            let access = body
                .strip_prefix('(')
                .and_then(|b| b.split(')').next())
                .map(|a| {
                    a.split([',', ' '])
                        .filter(|w| !w.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let (peer_name, peer_label) = body.find("peer=(").map_or((None, None), |i| {
                let peer = &body[i + 6..body[i..].find(')').map_or(body.len(), |j| i + j)];
                (value_of(peer, "name"), value_of(peer, "label"))
            });
            let outside_peer = body.find("peer=(").map_or(body, |i| &body[..i]);
            out.push(Rule {
                access,
                bus: value_of(outside_peer, "bus"),
                path: value_of(outside_peer, "path"),
                interface: value_of(outside_peer, "interface"),
                member: value_of(outside_peer, "member"),
                name: value_of(outside_peer, "name"),
                peer_name,
                peer_label,
                text,
            });
        }
    }
    out
}

/// Every snap profile with its `dbus` rules.
pub(crate) fn profiles(dir: &Path) -> Vec<Profile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Profile> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("snap."))
        .filter_map(|e| {
            let text = std::fs::read_to_string(e.path()).ok()?;
            Some(Profile {
                label: e.file_name().to_string_lossy().into_owned(),
                path: e.path(),
                rules: rules(&text),
            })
        })
        .collect();
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbus_rules_read_as_snapd_writes_them() {
        let r = rules(
            "#include <tunables/global>\nprofile \"snap.ex.app\" {\n  dbus (send)\n      bus=session\n      \
             path=/org/freedesktop/Notifications\n      interface=org.freedesktop.Notifications\n      \
             member=\"{GetCapabilities,Notify}\"\n      peer=(name=org.freedesktop.Notifications, label=unconfined),\n  \
             dbus (bind)\n      bus=session\n      name=org.example.Ex{,.*},\n  # dbus (eavesdrop),\n  \
             dbus (receive, send) bus=system peer=(label=snap.ex.*),\n}\n",
        );
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].access, ["send"]);
        assert_eq!(
            r[0].interface.as_deref(),
            Some("org.freedesktop.Notifications")
        );
        assert_eq!(r[0].member.as_deref(), Some("{GetCapabilities,Notify}"));
        assert_eq!(
            r[0].peer_name.as_deref(),
            Some("org.freedesktop.Notifications")
        );
        assert_eq!(r[0].peer_label.as_deref(), Some("unconfined"));
        assert_eq!(r[1].access, ["bind"]);
        assert_eq!(r[1].name.as_deref(), Some("org.example.Ex{,.*}"));
        assert_eq!(r[2].access, ["receive", "send"]);
        assert_eq!(r[2].bus.as_deref(), Some("system"));
        assert_eq!(r[2].peer_label.as_deref(), Some("snap.ex.*"));
    }
}
