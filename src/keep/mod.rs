//! `dbuskeep`: The optional service. One monitor of a bus for every reader,
//! the last minutes of what it read always kept, served over a socket of its
//! own and never over the bus it watches.
//!
//! A reader asks on one line of JSON and gets the helper's frames back: A
//! hello, who owned each name as of the first message, the messages it
//! kept from the time asked for, then the live ones until the reader closes
//! its side. So a recorder reads the service the way it reads the helper,
//! and everything after the reading is the same as with its own monitor.
//!
//! Who may ask: A user's service, only that user, and root. The system
//! service, root and the group the helper trusts, which may record the
//! system bus already: Another user's bus, or the system bus, needs
//! authorization, as systemd's monitor decides it.

pub(crate) mod request;
pub(crate) mod server;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Where a user's service puts its sockets, under the runtime directory.
const USER_SUBDIR: &str = "lamco-dbus-tools/keep";

/// Where the system service puts its sockets.
pub(crate) const SYSTEM_DIR: &str = "/run/lamco-dbus-tools/keep";

/// The directory for this process's own service.
pub(crate) fn own_dir() -> Option<PathBuf> {
    if rustix::process::geteuid().is_root() {
        return Some(PathBuf::from(SYSTEM_DIR));
    }
    user_dir()
}

fn user_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .map(|d| d.join(USER_SUBDIR))
}

/// A service's socket is named by the bus's id, so whatever address a reader
/// reaches the bus by, it finds the service of that bus.
pub(crate) fn socket_name(bus_id: &str) -> String {
    format!("{bus_id}.sock")
}

/// The sockets of a service of the bus `bus_id` there may be: The user's
/// first, then the system's.
pub(crate) fn candidates(bus_id: &str) -> Vec<PathBuf> {
    [user_dir(), Some(PathBuf::from(SYSTEM_DIR))]
        .into_iter()
        .flatten()
        .map(|d| d.join(socket_name(bus_id)))
        .filter(|p| p.exists())
        .collect()
}

/// What a reader asks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Request {
    /// `follow`: The messages from `from_ns` on, then the live ones.
    /// `status`: One line of JSON on what the service holds.
    pub ask: String,
    /// The earliest arrival wanted, on the machine's monotonic clock. None
    /// is from now.
    #[serde(default)]
    pub from_ns: Option<u64>,
    /// The most bytes the service may queue for this reader: Past it, the
    /// reader is cut off, as a recorder's own guard would let go. None is
    /// the recorder's default.
    #[serde(default)]
    pub budget_bytes: Option<u64>,
    /// Match rules: Only the messages one of them takes are sent, as the bus
    /// would send a monitor given them. None is every message.
    #[serde(default)]
    pub rules: Option<Vec<String>>,
    /// `specification`: The rules read and applied as the specification
    /// gives them, not as the bus does. Left out, as the bus does.
    #[serde(default)]
    pub reading: Option<String>,
}

/// The service's first line to a reader.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Answer {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub refused: Option<String>,
    #[serde(default)]
    pub status: Option<serde_json::Value>,
}

/// Whether the process `pid`, as `uid`, may ask a service running as
/// `own_uid`. A user's service answers that user and root; the system
/// service, root and the helper's group.
pub(crate) fn may_ask(uid: u32, pid: u32, own_uid: u32) -> Result<(), String> {
    if uid == own_uid || uid == 0 {
        return Ok(());
    }
    if own_uid != 0 {
        return Err(format!(
            "this service is user {own_uid}'s, and a user's service answers only that user"
        ));
    }
    let group = std::fs::read_to_string("/etc/group")
        .ok()
        .and_then(|g| crate::privilege::group_id(&g, crate::privilege::GROUP))
        .map(rustix::process::Gid::as_raw);
    // The pid comes from the socket, taken when the reader connected, and
    // its groups from /proc, read now. A reader could have connected, passed
    // the socket to a child and exited, its pid since reused by a member's
    // process. So the process at that pid must be the reader's own user's:
    // A reused pid of the same user has that user's groups, which aren't
    // the group's unless the user is in it.
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    if process_uid(&status) != Some(uid) {
        return Err(format!(
            "the process that connected (pid {pid}, user {uid}) is gone or is another user's now, so its groups \
             can't be read"
        ));
    }
    let groups = process_groups(&status);
    match group {
        Some(g) if groups.contains(&g) => Ok(()),
        Some(_) => Err(format!(
            "the system service answers root and the group {}, which this process isn't in",
            crate::privilege::GROUP
        )),
        None => Err(format!(
            "the system service answers root and the group {}, which this machine hasn't got",
            crate::privilege::GROUP
        )),
    }
}

/// A process's real user from its `/proc` status.
pub(crate) fn process_uid(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|u| u.parse().ok())
}

/// A process's groups from its `/proc` status: Its group and the others.
fn process_groups(status: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Gid:") {
            out.extend(
                rest.split_whitespace()
                    .take(1)
                    .filter_map(|g| g.parse::<u32>().ok()),
            );
        } else if let Some(rest) = line.strip_prefix("Groups:") {
            out.extend(
                rest.split_whitespace()
                    .filter_map(|g| g.parse::<u32>().ok()),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_s_groups_are_its_own_and_its_others() {
        let status = "Name:\tbash\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\nGroups:\t24 27 999 1000 \n";
        assert_eq!(process_groups(status), [1000, 24, 27, 999, 1000]);
    }

    #[test]
    fn a_process_s_user_is_its_real_uid() {
        let status = "Name:\tbash\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\n";
        assert_eq!(process_uid(status), Some(1000));
        assert_eq!(process_uid("Name:\tbash\n"), None);
    }

    #[test]
    fn the_system_service_refuses_a_pid_that_is_another_user_s_now() {
        // This test's own process is the current user's. Asked as if it
        // were another user's, as a reused pid would be, it's refused
        // before any group is looked at.
        let me = rustix::process::getuid().as_raw();
        let pid = std::process::id();
        let other = if me == 4242 { 4243 } else { 4242 };
        let refused = may_ask(other, pid, 0).expect_err("refused");
        assert!(refused.contains("another user's"), "{refused}");
    }

    #[test]
    fn a_user_s_service_answers_its_user_and_root() {
        assert!(may_ask(1000, 1, 1000).is_ok());
        assert!(may_ask(0, 1, 1000).is_ok());
        assert!(may_ask(1001, 1, 1000).is_err());
    }
}
