//! What starts each bus name and as whom: The bus's service files, the
//! service manager's units behind them, and each unit's hardening score,
//! from files (T9, part 5).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sandbox::keyfile::KeyFile;

/// Where service files are read from, and by which implementation: `d` for
/// dbus-daemon, `b` for dbus-broker.
pub(crate) const SYSTEM_SERVICE_DIRS: &[(&str, &str)] = &[
    ("etc/dbus-1/system-services", "b"),
    ("run/dbus-1/system-services", "b"),
    ("usr/local/share/dbus-1/system-services", "db"),
    ("usr/share/dbus-1/system-services", "db"),
    ("lib/dbus-1/system-services", "d"),
];

pub(crate) const SESSION_SERVICE_DIRS: &[(&str, &str)] = &[
    ("usr/local/share/dbus-1/services", "db"),
    ("usr/share/dbus-1/services", "db"),
];

const UNIT_DIRS: &[&str] = &[
    "etc/systemd/system",
    "run/systemd/system",
    "usr/lib/systemd/system",
    "lib/systemd/system",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ServiceFile {
    pub path: PathBuf,
    pub name: Option<String>,
    pub exec: Option<String>,
    pub user: Option<String>,
    pub systemd_service: Option<String>,
    pub assumed_apparmor_label: Option<String>,
    /// Which implementations read its directory: `d`, `b` or both.
    pub read_by: String,
    /// The file's name is its `Name=` with `.service`, which dbus-daemon's
    /// activation helper needs on the system bus.
    pub name_matches_file: bool,
}

pub(crate) fn service_files(root: &Path, dirs: &[(&str, &str)]) -> Vec<ServiceFile> {
    let mut out = Vec::new();
    for (d, by) in dirs {
        let Ok(entries) = std::fs::read_dir(root.join(d)) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "service"))
            .collect();
        files.sort();
        for path in files {
            let Some(kf) = KeyFile::read(&path) else {
                continue;
            };
            let g = |k: &str| kf.get("D-BUS Service", k).map(str::to_owned);
            let name = g("Name");
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            out.push(ServiceFile {
                name_matches_file: name.is_some() && name == stem,
                exec: g("Exec"),
                user: g("User"),
                systemd_service: g("SystemdService"),
                assumed_apparmor_label: g("AssumedAppArmorLabel"),
                read_by: (*by).to_owned(),
                name,
                path,
            });
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Unit {
    pub name: String,
    pub path: PathBuf,
    pub user: Option<String>,
    pub dynamic_user: bool,
    pub kind: Option<String>,
    pub bus_name: Option<String>,
    /// Its `[Install] Alias=` names, and the enabled links to it.
    pub aliases: Vec<String>,
    /// `systemd-analyze security --offline=yes`: The exposure, 0 to 10, and
    /// its label; `None` when it wasn't scored.
    pub exposure: Option<f64>,
    pub exposure_label: Option<String>,
}

/// Every system unit with a bus name, an alias, or a name a service file
/// gives, the first directory holding a name winning.
pub(crate) fn units(root: &Path, wanted: &[String]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let mut links: Vec<(String, String)> = Vec::new();
    for d in UNIT_DIRS {
        let Ok(entries) = std::fs::read_dir(root.join(d)) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "service"))
            .collect();
        files.sort();
        for path in files {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Ok(target) = std::fs::read_link(&path) {
                if let Some(t) = target.file_name() {
                    links.push((name, t.to_string_lossy().into_owned()));
                }
                continue;
            }
            if out.iter().any(|u| u.name == name) {
                continue;
            }
            let Some(kf) = KeyFile::read(&path) else {
                continue;
            };
            let s = |k: &str| kf.get("Service", k).map(str::to_owned);
            out.push(Unit {
                user: s("User"),
                dynamic_user: s("DynamicUser")
                    .is_some_and(|v| matches!(v.as_str(), "yes" | "true" | "1")),
                kind: s("Type"),
                bus_name: s("BusName"),
                aliases: kf
                    .get("Install", "Alias")
                    .map(|a| a.split_whitespace().map(str::to_owned).collect())
                    .unwrap_or_default(),
                exposure: None,
                exposure_label: None,
                name,
                path,
            });
        }
    }
    for (link, target) in links {
        if let Some(u) = out.iter_mut().find(|u| u.name == target)
            && !u.aliases.contains(&link)
        {
            u.aliases.push(link);
        }
    }
    out.retain(|u| {
        u.bus_name.is_some() || wanted.iter().any(|w| *w == u.name || u.aliases.contains(w))
    });
    out
}

/// The unit a service file's `SystemdService=` names, through its aliases.
pub(crate) fn unit_for<'a>(units: &'a [Unit], name: &str) -> Option<&'a Unit> {
    units
        .iter()
        .find(|u| u.name == name || u.aliases.iter().any(|a| a == name))
}

/// The version of the scoring program, since its table of weights changes
/// between versions and a score is comparable only within one.
pub(crate) fn analyze_version() -> Option<String> {
    let out = std::process::Command::new("systemd-analyze")
        .arg("--version")
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(str::to_owned)
}

/// Scores each unit with `systemd-analyze security --offline=yes`.
pub(crate) fn score(units: &mut [Unit], root: &Path) {
    for u in units.iter_mut() {
        let mut c = std::process::Command::new("systemd-analyze");
        c.args(["security", "--offline=yes", "--no-pager"]);
        if root == Path::new("/") {
            c.arg(&u.path);
        } else {
            c.arg(format!("--root={}", root.display()));
            c.arg(&u.name);
        }
        let Ok(out) = c.output() else { continue };
        let text = String::from_utf8_lossy(&out.stdout);
        // "→ Overall exposure level for x.service: 9.6 UNSAFE 😨"
        if let Some(line) = text
            .lines()
            .find(|l| l.contains("Overall exposure level for"))
            && let Some(after) = line.rsplit(": ").next()
        {
            let mut w = after.split_whitespace();
            u.exposure = w.next().and_then(|n| n.parse().ok());
            u.exposure_label = w.next().map(str::to_owned);
        }
    }
}
