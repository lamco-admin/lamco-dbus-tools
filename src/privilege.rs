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

/// What was found of the program behind the system bus.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DaemonVersion {
    /// The process behind the bus isn't a dbus-daemon, so the flaw of the
    /// dbus-daemon before 1.16.4 isn't in question.
    NotADaemon,
    Version(String),
    /// It is a dbus-daemon and its version couldn't be read, with the reason.
    /// This is not "no flaw": Where the program was replaced by an upgrade
    /// since the daemon started, the file on disk is the new version and the
    /// running one is the old, which is the case the guard is for.
    Unreadable(String),
}

/// The version of the program behind the system bus, when it's a
/// dbus-daemon, from the process the bus names for itself.
pub(crate) fn system_daemon_version(bus_pid: u32) -> DaemonVersion {
    daemon_version_under(std::path::Path::new("/proc"), bus_pid, daemon_version)
}

/// [`system_daemon_version`] with the process directory and the way a version
/// is read as parameters, for a test to give them.
fn daemon_version_under(
    proc: &std::path::Path,
    bus_pid: u32,
    read_version: impl Fn(&std::path::Path) -> Option<String>,
) -> DaemonVersion {
    let Ok(comm) = std::fs::read_to_string(proc.join(bus_pid.to_string()).join("comm")) else {
        return DaemonVersion::NotADaemon;
    };
    if comm.trim() != "dbus-daemon" {
        return DaemonVersion::NotADaemon;
    }
    let exe = match std::fs::read_link(proc.join(bus_pid.to_string()).join("exe")) {
        Ok(exe) => exe,
        Err(e) => {
            return DaemonVersion::Unreadable(format!(
                "the link to its program can't be read: {e}"
            ));
        }
    };
    // The kernel appends this to the link of a program whose file has been
    // replaced or removed, as a package upgrade does. Running that name would
    // fail, and running the file now at the old path would report the new
    // version for the old process.
    if exe.to_string_lossy().ends_with(" (deleted)") {
        return DaemonVersion::Unreadable(format!(
            "its program {} was replaced after it started",
            exe.display()
        ));
    }
    match read_version(&exe) {
        Some(version) => DaemonVersion::Version(version),
        None => DaemonVersion::Unreadable(format!("{} printed no version", exe.display())),
    }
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

    /// A process directory as `/proc` lays it out: `PID/comm` and the
    /// symlink `PID/exe`.
    fn fake_proc(name: &str, comm: &str, exe: Option<&str>) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("lamco-dbus-proc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("4242")).expect("a directory");
        std::fs::write(root.join("4242/comm"), format!("{comm}\n")).expect("comm");
        if let Some(exe) = exe {
            std::os::unix::fs::symlink(exe, root.join("4242/exe")).expect("exe link");
        }
        root
    }

    #[test]
    fn a_daemon_whose_program_was_replaced_is_unreadable_and_not_clear() {
        let root = fake_proc(
            "deleted",
            "dbus-daemon",
            Some("/usr/bin/dbus-daemon (deleted)"),
        );
        // The reader must not be asked: It would run whatever is at that
        // path now, and give the new version.
        let found = daemon_version_under(&root, 4242, |_| panic!("the program must not be run"));
        assert!(
            matches!(&found, DaemonVersion::Unreadable(why) if why.contains("replaced")),
            "{found:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_daemon_whose_version_is_not_printed_is_unreadable() {
        let root = fake_proc("silent", "dbus-daemon", Some("/usr/bin/dbus-daemon"));
        let found = daemon_version_under(&root, 4242, |_| None);
        assert!(matches!(found, DaemonVersion::Unreadable(_)), "{found:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_daemon_with_no_readable_link_is_unreadable() {
        let root = fake_proc("nolink", "dbus-daemon", None);
        let found = daemon_version_under(&root, 4242, |_| Some("1.16.6".to_owned()));
        assert!(matches!(found, DaemonVersion::Unreadable(_)), "{found:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_readable_daemon_gives_its_version_and_another_bus_is_not_a_daemon() {
        let root = fake_proc("fine", "dbus-daemon", Some("/usr/bin/dbus-daemon"));
        assert_eq!(
            daemon_version_under(&root, 4242, |p| {
                assert_eq!(p, std::path::Path::new("/usr/bin/dbus-daemon"));
                Some("1.14.10".to_owned())
            }),
            DaemonVersion::Version("1.14.10".to_owned())
        );
        let _ = std::fs::remove_dir_all(&root);
        let broker = fake_proc(
            "broker",
            "dbus-broker",
            Some("/usr/bin/dbus-broker (deleted)"),
        );
        assert_eq!(
            daemon_version_under(&broker, 4242, |_| None),
            DaemonVersion::NotADaemon
        );
        let _ = std::fs::remove_dir_all(&broker);
    }
}
