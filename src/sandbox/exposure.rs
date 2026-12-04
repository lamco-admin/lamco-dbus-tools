//! Grants that amount to leaving a sandbox: A name whose service does what
//! the sandbox is there to stop, or the bus's own socket.
//!
//! The list is the design's (section 12), each entry with what it lets an
//! application do. Where that rests on the service's source, the research
//! read it (T10, section 7.2: The host-command service's `HostCommand`);
//! the others are what each service is for.

use serde::Serialize;

/// Each name, and what talking to it lets an application do.
pub(crate) const ESCAPES: &[(&str, &str)] = &[
    (
        "org.freedesktop.Flatpak",
        "run any command on the host, outside the sandbox (its Development.HostCommand)",
    ),
    (
        "org.freedesktop.systemd1",
        "start any program as a unit of the user's service manager, outside the sandbox",
    ),
    (
        "org.freedesktop.impl.portal.PermissionStore",
        "rewrite every application's portal permissions",
    ),
    ("org.gnome.Shell", "drive the desktop shell"),
    (
        "ca.desrt.dconf",
        "change any setting, some of which start programs",
    ),
    (
        "org.gtk.vfs",
        "reach files outside its filesystem grant through the file-access services",
    ),
];

/// One grant that amounts to leaving the sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Escape {
    /// The grant as written: A name, possibly with `.*`, or a socket.
    pub granted: String,
    pub level: String,
    /// The service it reaches.
    pub reaches: String,
    pub lets: String,
}

/// Whether the policy name `granted`, possibly ending in `.*`, covers `name`.
pub(crate) fn covers(granted: &str, name: &str) -> bool {
    match granted.strip_suffix(".*") {
        Some(base) => name == base || name.strip_prefix(base).is_some_and(|r| r.starts_with('.')),
        None => granted == name,
    }
}

/// The escapes in a bus policy: Each name at `talk` or `own` that covers an
/// escape. `org.gtk.vfs` is reached by its subnames, so a grant of any of
/// them counts.
pub(crate) fn escapes<'a>(policy: impl Iterator<Item = (&'a String, &'a String)>) -> Vec<Escape> {
    let mut out = Vec::new();
    for (granted, level) in policy {
        if !matches!(level.as_str(), "talk" | "own") {
            continue;
        }
        for (name, lets) in ESCAPES {
            let reached = covers(granted, name)
                || (*name == "org.gtk.vfs"
                    && granted
                        .strip_suffix(".*")
                        .unwrap_or(granted)
                        .starts_with("org.gtk.vfs"));
            if reached {
                out.push(Escape {
                    granted: granted.clone(),
                    level: level.clone(),
                    reaches: (*name).to_owned(),
                    lets: (*lets).to_owned(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_wide_grant_counts_and_a_look_doesnt() {
        let p: BTreeMap<String, String> = [
            ("org.freedesktop.*", "talk"),
            ("org.gtk.vfs.*", "talk"),
            ("org.gnome.Shell", "see"),
            ("org.freedesktop.Notifications", "talk"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
        .collect();
        let e = escapes(p.iter());
        let reached: Vec<&str> = e.iter().map(|x| x.reaches.as_str()).collect();
        assert_eq!(
            reached,
            [
                "org.freedesktop.Flatpak",
                "org.freedesktop.systemd1",
                "org.freedesktop.impl.portal.PermissionStore",
                "org.gtk.vfs"
            ]
        );
        assert!(covers("org.foo.*", "org.foo"));
        assert!(!covers("org.foo.*", "org.foobar"));
    }
}
