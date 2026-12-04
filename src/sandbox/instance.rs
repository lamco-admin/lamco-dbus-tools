//! Running Flatpak instances, the proxy each runs behind, the options that
//! proxy enforces, and the bus connections that are the application's.
//!
//! Flatpak records each instance in `$XDG_RUNTIME_DIR/.flatpak/<id>/`. Its
//! proxy runs in a sandbox of its own that has the application's
//! `/.flatpak-info` mounted, which is how the portals tie a proxy to an
//! application, and here too. The proxy takes its options through
//! `--args=FD`, a sealed memory file it keeps open, which another process
//! of the same user can read back: The exact filter being enforced. Each
//! connection the application makes is the proxy's own connection to the
//! bus, so the bus names the proxy's process for it.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::sandbox::keyfile::KeyFile;

/// One instance, from its directory.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Instance {
    pub id: String,
    pub app: Option<String>,
    /// The application's process, from bwrap's own record.
    pub child_pid: Option<u32>,
    /// Whether the sandbox still holds its lock: The instance is running.
    pub running: bool,
    pub session_bus_proxy: bool,
    pub system_bus_proxy: bool,
    pub proxies: Vec<Proxy>,
}

/// One proxy process and what it enforces, per bus.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Proxy {
    pub pid: u32,
    /// Each bus it stands in front of: The bus's address, its socket for the
    /// application, and the options for it.
    pub buses: Vec<ProxiedBus>,
    /// Why the options couldn't be read, when they couldn't.
    pub unread: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ProxiedBus {
    pub address: String,
    pub socket: String,
    pub options: Vec<String>,
}

fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
}

/// The instance's lock is held while it runs: bwrap holds `.ref` with
/// `--lock-file`. Without a way to test the lock, a child that's still
/// there counts.
fn alive(pid: Option<u32>) -> bool {
    pid.is_some_and(|p| Path::new(&format!("/proc/{p}")).exists())
}

/// A proxy's options, split at each address and socket path: The proxy
/// takes `ADDRESS SOCKETPATH [OPTIONS]...` once for each bus.
pub(crate) fn split_buses(args: &[String]) -> Vec<ProxiedBus> {
    let mut out: Vec<ProxiedBus> = Vec::new();
    let mut words = args.iter().peekable();
    while let Some(w) = words.next() {
        if w.starts_with("--") {
            if let Some(b) = out.last_mut() {
                b.options.push(w.clone());
            }
            continue;
        }
        let socket = words
            .next_if(|s| !s.starts_with("--"))
            .cloned()
            .unwrap_or_default();
        out.push(ProxiedBus {
            address: w.clone(),
            socket,
            options: Vec::new(),
        });
    }
    out
}

/// The options of the proxy `pid`: Its command line, and the words in the
/// file named by `--args=FD`, separated by nuls.
pub(crate) fn proxy_args(pid: u32) -> Result<Vec<String>, String> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline"))
        .map_err(|e| format!("reading its command line: {e}"))?;
    let mut words: Vec<String> = raw
        .split(|b| *b == 0)
        .filter(|w| !w.is_empty())
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    words.remove(0);
    let mut out = Vec::new();
    for w in words {
        if let Some(fd) = w.strip_prefix("--args=") {
            let bytes = std::fs::read(format!("/proc/{pid}/fd/{fd}"))
                .map_err(|e| format!("reading its arguments file, descriptor {fd}: {e}"))?;
            out.extend(
                bytes
                    .split(|b| *b == 0)
                    .filter(|w| !w.is_empty())
                    .map(|w| String::from_utf8_lossy(w).into_owned()),
            );
        } else if !w.starts_with("--fd=") {
            out.push(w);
        }
    }
    Ok(out)
}

/// The proxy processes of this user, each with the instance its
/// `/.flatpak-info` names.
fn proxies() -> Vec<(u32, Option<String>)> {
    let me = rustix::process::getuid().as_raw();
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in dir.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if comm.trim() != "xdg-dbus-proxy" {
            continue;
        }
        let owner = std::fs::metadata(format!("/proc/{pid}"))
            .map_or(u32::MAX, |m| std::os::unix::fs::MetadataExt::uid(&m));
        if owner != me {
            continue;
        }
        let instance = KeyFile::read(Path::new(&format!("/proc/{pid}/root/.flatpak-info")))
            .and_then(|kf| kf.get("Instance", "instance-id").map(str::to_owned));
        out.push((pid, instance));
    }
    out.sort();
    out
}

/// Every instance Flatpak has recorded for this user, with its proxies.
pub(crate) fn instances() -> Vec<Instance> {
    let Some(base) = runtime_dir().map(|d| d.join(".flatpak")) else {
        return Vec::new();
    };
    let Ok(dir) = std::fs::read_dir(&base) else {
        return Vec::new();
    };
    let running_proxies = proxies();
    let mut out = Vec::new();
    for e in dir.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let Some(info) = KeyFile::read(&e.path().join("info")) else {
            continue;
        };
        let child_pid = std::fs::read_to_string(e.path().join("bwrapinfo.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v["child-pid"].as_u64())
            .and_then(|p| u32::try_from(p).ok());
        let flag = |k: &str| info.get("Instance", k) == Some("true");
        let proxies = running_proxies
            .iter()
            .filter(|(_, inst)| inst.as_deref() == Some(id.as_str()))
            .map(|(pid, _)| match proxy_args(*pid) {
                Ok(args) => Proxy {
                    pid: *pid,
                    buses: split_buses(&args),
                    unread: None,
                },
                Err(why) => Proxy {
                    pid: *pid,
                    buses: Vec::new(),
                    unread: Some(why),
                },
            })
            .collect();
        out.push(Instance {
            app: info.get("Application", "name").map(str::to_owned),
            running: alive(child_pid),
            session_bus_proxy: flag("session-bus-proxy"),
            system_bus_proxy: flag("system-bus-proxy"),
            child_pid,
            proxies,
            id,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxys_words_split_into_one_set_for_each_bus() {
        let w: Vec<String> = [
            "unix:path=/run/user/1000/bus",
            "/run/user/1000/.dbus-proxy/session-bus-proxy-AB12",
            "--filter",
            "--own=org.gnome.TextEditor.*",
            "--talk=org.gtk.vfs.*",
            "unix:path=/run/user/1000/at-spi/bus",
            "/run/user/1000/.dbus-proxy/a11y-bus-proxy-CD34",
            "--filter",
            "--sloppy-names",
        ]
        .map(str::to_owned)
        .to_vec();
        let b = split_buses(&w);
        assert_eq!(b.len(), 2);
        assert_eq!(
            b[0].options,
            [
                "--filter",
                "--own=org.gnome.TextEditor.*",
                "--talk=org.gtk.vfs.*"
            ]
        );
        assert_eq!(b[1].address, "unix:path=/run/user/1000/at-spi/bus");
        assert_eq!(b[1].options, ["--filter", "--sloppy-names"]);
    }
}
