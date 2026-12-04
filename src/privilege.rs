//! The helper's privilege: When `dbussee-monitor` was started setuid root,
//! what it may do with that, and the steps that make it safe.
//!
//! Only a privileged connection may monitor the system bus. The helper is
//! installed setuid root and executable by one group, `lamco-dbus-monitor`.
//! With privilege it listens only to the system bus, at its fixed socket,
//! and never to an address it's given or a bus the environment names. It
//! checks the caller is in the group, so a file installed with the wrong
//! mode still refuses others. It makes its real uid root too, so the user
//! who started it can't stop it with a signal, which would stall the bus.
//! And it refuses a dbus-daemon with the monitoring flaw fixed in 1.16.4.

use rustix::process::{Gid, Uid};

/// The group whose members may use the helper with privilege.
pub(crate) const GROUP: &str = "lamco-dbus-monitor";

/// Where the system bus listens. Never read from the environment with
/// privilege.
pub(crate) const SYSTEM_BUS: &str = "unix:path=/run/dbus/system_bus_socket";

/// What the helper does with what it was started as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Started as an ordinary program: Run as it is.
    Ordinary,
    /// Setuid, for another bus than the system's: Give up privilege first.
    DropPrivilege,
    /// Setuid, for the system bus, by a member of the group: Keep it.
    Privileged,
    /// Setuid, and not allowed.
    Refuse(String),
}

/// Decides, from the ids and what was asked.
pub(crate) fn plan(real: Uid, effective: Uid, system_bus: bool, in_group: bool) -> Plan {
    if real == effective || !effective.is_root() {
        return Plan::Ordinary;
    }
    if !system_bus {
        return Plan::DropPrivilege;
    }
    if real.is_root() || in_group {
        Plan::Privileged
    } else {
        Plan::Refuse(format!(
            "listening to the system bus needs membership of the group {GROUP}, which this user hasn't got"
        ))
    }
}

/// The group's id in `/etc/group`'s text.
pub(crate) fn group_id(etc_group: &str, name: &str) -> Option<Gid> {
    etc_group.lines().find_map(|line| {
        let mut parts = line.split(':');
        (parts.next()? == name).then_some(())?;
        let _password = parts.next()?;
        parts.next()?.trim().parse::<u32>().ok().map(Gid::from_raw)
    })
}

/// The caller is in the group: As its own group or one of its others.
pub(crate) fn caller_in_group() -> bool {
    let Ok(text) = std::fs::read_to_string("/etc/group") else {
        return false;
    };
    let Some(gid) = group_id(&text, GROUP) else {
        return false;
    };
    rustix::process::getgid() == gid
        || rustix::process::getgroups().is_ok_and(|groups| groups.contains(&gid))
}

/// Gives up privilege for good: Real, effective and saved uid all the
/// caller's. Called while the helper has only one thread.
pub(crate) fn drop_to_caller() -> std::io::Result<()> {
    let me = rustix::process::getuid();
    rustix::thread::set_thread_res_uid(me, me, me).map_err(std::io::Error::from)
}

/// Makes every uid root, so the caller can no longer signal the helper.
/// Called while the helper has only one thread.
pub(crate) fn become_root_wholly() -> std::io::Result<()> {
    let root = Uid::ROOT;
    rustix::thread::set_thread_res_uid(root, root, root).map_err(std::io::Error::from)
}

/// The version a dbus-daemon program prints, with the program run as
/// nobody, since the helper runs as root.
pub(crate) fn daemon_version(program: &std::path::Path) -> Option<String> {
    use std::os::unix::process::CommandExt;
    let out = std::process::Command::new(program)
        .arg("--version")
        .env_clear()
        .uid(65534)
        .gid(65534)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next()?;
    first.split_whitespace().last().map(str::to_owned)
}

/// The version of the program behind the system bus, when it's a
/// dbus-daemon, from the process the bus names for itself.
pub(crate) fn system_daemon_version(bus_pid: u32) -> Option<String> {
    let comm = std::fs::read_to_string(format!("/proc/{bus_pid}/comm")).ok()?;
    if comm.trim() != "dbus-daemon" {
        return None;
    }
    let exe = std::fs::read_link(format!("/proc/{bus_pid}/exe")).ok()?;
    daemon_version(&exe)
}

/// The version has the flaw fixed in 1.16.4.
pub(crate) fn has_known_flaw(version: &str) -> bool {
    let numbers: Vec<u32> = version
        .split(['.', '-', '+', '~'])
        .take(3)
        .filter_map(|p| p.parse().ok())
        .collect();
    numbers.len() == 3 && numbers.as_slice() < [1, 16, 4].as_slice()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privilege_is_kept_only_for_the_system_bus_and_a_member() {
        let (me, root) = (Uid::from_raw(1000), Uid::ROOT);
        assert_eq!(plan(me, me, true, false), Plan::Ordinary);
        assert_eq!(plan(root, root, true, false), Plan::Ordinary);
        assert_eq!(plan(me, root, false, true), Plan::DropPrivilege);
        assert_eq!(plan(me, root, true, true), Plan::Privileged);
        assert!(matches!(plan(me, root, true, false), Plan::Refuse(_)));
    }

    #[test]
    fn the_group_is_read_by_name() {
        let text = "root:x:0:\nlamco-dbus-monitor:x:987:alice\nusers:x:100:\n";
        assert_eq!(group_id(text, GROUP), Some(Gid::from_raw(987)));
        assert_eq!(group_id(text, "nobody-here"), None);
        assert_eq!(group_id("lamco-dbus-monitor-old:x:5:\n", GROUP), None);
    }

    #[test]
    fn the_flaw_is_in_versions_before_1_16_4() {
        assert!(has_known_flaw("1.16.2"));
        assert!(has_known_flaw("1.14.10"));
        assert!(!has_known_flaw("1.16.4"));
        assert!(!has_known_flaw("1.17.0"));
        assert!(!has_known_flaw("not a version"));
    }
}
