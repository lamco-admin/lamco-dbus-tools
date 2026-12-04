//! Firejail's grants: A profile's `dbus-user` and `dbus-system` lines.
//!
//! Firejail runs the same xdg-dbus-proxy Flatpak does and fills its options
//! from the profile, through a pipe the proxy consumes, so they can't be read
//! back from a running proxy. They're rebuilt from the profile instead, and
//! can then be evaluated and probed as Flatpak's are.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// What a profile does with one bus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    /// Neither `filter` nor `none`: The real socket stays reachable.
    Unfiltered,
    /// No bus.
    None,
    /// Through the proxy, with these options.
    Filter(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Profile {
    pub name: String,
    pub path: PathBuf,
    pub user: Mode,
    pub system: Mode,
    /// The files read, the profile's includes among them.
    pub read: Vec<PathBuf>,
}

/// The directories profiles are looked for in: The user's first.
pub(crate) fn dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(h) = std::env::var_os("HOME") {
        out.push(PathBuf::from(h).join(".config/firejail"));
    }
    out.push(PathBuf::from("/etc/firejail"));
    out
}

fn find(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(PathBuf::from(name));
    }
    dirs.iter().map(|d| d.join(name)).find(|p| p.exists())
}

struct State {
    user: Option<bool>,
    system: Option<bool>,
    user_rules: Vec<String>,
    system_rules: Vec<String>,
    ignored: Vec<String>,
    read: Vec<PathBuf>,
}

fn walk(path: &Path, dirs: &[PathBuf], st: &mut State, depth: u32) {
    if depth > 16 || st.read.iter().any(|p| p == path) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    st.read.push(path.to_owned());
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(what) = line.strip_prefix("ignore ") {
            st.ignored.push(what.trim().to_owned());
            continue;
        }
        if st
            .ignored
            .iter()
            .any(|i| line == i || line.starts_with(&format!("{i} ")))
        {
            continue;
        }
        if let Some(inc) = line.strip_prefix("include ") {
            if let Some(p) = find(inc.trim(), dirs) {
                walk(&p, dirs, st, depth + 1);
            }
            continue;
        }
        let (cmd, arg) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(c, a)| (c, a.trim()));
        match cmd {
            "nodbus" => {
                st.user = Some(false);
                st.system = Some(false);
            }
            "dbus-user" => st.user = Some(arg == "filter"),
            "dbus-system" => st.system = Some(arg == "filter"),
            _ => {
                for (prefix, rules) in [
                    ("dbus-user.", &mut st.user_rules),
                    ("dbus-system.", &mut st.system_rules),
                ] {
                    if let Some(kind) = cmd.strip_prefix(prefix)
                        && matches!(kind, "see" | "talk" | "own" | "call" | "broadcast")
                    {
                        rules.push(format!("--{kind}={arg}"));
                    }
                }
            }
        }
    }
}

fn mode(on: Option<bool>, rules: &[String]) -> Mode {
    match on {
        Option::None => Mode::Unfiltered,
        Some(false) => Mode::None,
        Some(true) => Mode::Filter(
            std::iter::once("--filter".to_owned())
                .chain(rules.iter().cloned())
                .collect(),
        ),
    }
}

/// The profile `path`, with its includes, read.
pub(crate) fn profile(path: &Path, dirs: &[PathBuf]) -> Profile {
    let mut st = State {
        user: None,
        system: None,
        user_rules: Vec::new(),
        system_rules: Vec::new(),
        ignored: Vec::new(),
        read: Vec::new(),
    };
    walk(path, dirs, &mut st, 0);
    Profile {
        name: path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: path.to_owned(),
        user: mode(st.user, &st.user_rules),
        system: mode(st.system, &st.system_rules),
        read: st.read,
    }
}

/// Every profile in the profile directories, the user's shadowing the
/// system's of the same name.
pub(crate) fn profiles() -> Vec<Profile> {
    let dirs = dirs();
    let mut seen = std::collections::BTreeMap::new();
    for d in &dirs {
        let Ok(entries) = std::fs::read_dir(d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "profile") {
                let name = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                seen.entry(name).or_insert(p);
            }
        }
    }
    seen.values().map(|p| profile(p, &dirs)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_with_its_includes_becomes_proxy_options() {
        let dir = std::env::temp_dir().join(format!("lamco-firejail-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("made");
        std::fs::write(
            dir.join("editor.profile"),
            "# an editor\ninclude editor.local\ninclude common-dbus.inc\ndbus-user filter\n\
             dbus-user.own org.example.Editor\ndbus-user.talk org.freedesktop.Notifications\n\
             dbus-user.call org.freedesktop.portal.*=*\ndbus-system none\n",
        )
        .expect("written");
        std::fs::write(
            dir.join("common-dbus.inc"),
            "dbus-user.see org.example.Seen\n",
        )
        .expect("written");
        let p = profile(&dir.join("editor.profile"), std::slice::from_ref(&dir));
        assert_eq!(
            p.user,
            Mode::Filter(vec![
                "--filter".to_owned(),
                "--see=org.example.Seen".to_owned(),
                "--own=org.example.Editor".to_owned(),
                "--talk=org.freedesktop.Notifications".to_owned(),
                "--call=org.freedesktop.portal.*=*".to_owned(),
            ])
        );
        assert_eq!(p.system, Mode::None);
        assert_eq!(
            p.read.len(),
            2,
            "a missing include is skipped, as Firejail does with .local files"
        );
        std::fs::write(
            dir.join("plain.profile"),
            "include editor.local\nprivate-tmp\n",
        )
        .expect("written");
        let p = profile(&dir.join("plain.profile"), std::slice::from_ref(&dir));
        assert_eq!((p.user, p.system), (Mode::Unfiltered, Mode::Unfiltered));
        std::fs::write(
            dir.join("ign.profile"),
            "ignore dbus-user none\ninclude editor.profile\n",
        )
        .expect("written");
        let p = profile(&dir.join("ign.profile"), std::slice::from_ref(&dir));
        assert!(matches!(p.user, Mode::Filter(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
