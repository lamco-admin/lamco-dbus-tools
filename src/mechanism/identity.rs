//! `bus-identity`: What the bus says of itself, and what `/proc` says of the
//! process that is the bus.
//!
//! Which implementation the bus is, and its version, are not asked for here
//! and are in no record. The records hold the evidence: The process's name
//! and program, and what that program prints when asked for its version.

use crate::layer::Layer;
use crate::mechanism::{Descriptor, answer, strings};
use crate::record::{Native, Record};
use crate::transport::bus::{Bus, DRIVER};
use crate::transport::proc;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "bus-identity",
    prefix: "bus.identity",
    layer: Layer::AskBus,
    transport: "dbus",
};

/// What a program prints for `--version`. Layer 0: A program on disk is run,
/// and it is the program of the bus, not the running bus.
fn version_output(program: &str) -> Native {
    match std::process::Command::new(program)
        .arg("--version")
        .output()
    {
        Ok(out) => Native::Map(vec![
            ("program".to_owned(), Native::Str(program.to_owned())),
            (
                "exit_code".to_owned(),
                out.status.code().map_or(Native::Null, Native::I32),
            ),
            (
                "stdout".to_owned(),
                Native::Str(String::from_utf8_lossy(&out.stdout).trim_end().to_owned()),
            ),
            (
                "stderr".to_owned(),
                Native::Str(String::from_utf8_lossy(&out.stderr).trim_end().to_owned()),
            ),
        ]),
        Err(error) => Native::not_read(format!("running {program} --version: {error}")),
    }
}

/// The programs of the buses this toolkit knows. Another is never run on a
/// bus's word.
const BUS_PROGRAMS: [&str; 3] = ["dbus-daemon", "dbus-broker", "dbus-broker-launch"];

/// Why the program of the process `pid` isn't run for its `--version`, or
/// none when it may be.
///
/// The pid is what the bus says of itself, and a bus another user runs can
/// name any process. Running the program of that process, as the user
/// running this tool and perhaps as root, would let that bus pick a program
/// to run. So it is run only when `/proc`, which the bus can't write, says
/// the process belongs to the user running the tool or to root, and the
/// program is one of the buses'. The machine's own system bus is the one
/// exception to the user: Its daemon runs as an account of its own
/// (`messagebus`, `dbus`), and nobody else can serve its socket.
fn why_not_run(pid: u32, program: &str, system_bus: bool) -> Option<String> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    refusal_to_run(
        crate::keep::process_uid(&status),
        rustix::process::getuid().as_raw(),
        program,
        system_bus,
    )
}

/// Whether the system bus this process reaches is the machine's own: The
/// address isn't one an environment variable moved, and the directory that
/// holds the socket belongs to root and can't be written by anyone else, so
/// no other user can have put a bus of their own at that path.
fn reaches_the_machines_system_bus() -> bool {
    use std::os::unix::fs::MetadataExt;
    if let Ok(address) = std::env::var("DBUS_SYSTEM_BUS_ADDRESS")
        && address != "unix:path=/run/dbus/system_bus_socket"
        && address != "unix:path=/var/run/dbus/system_bus_socket"
    {
        return false;
    }
    std::fs::metadata("/run/dbus")
        .is_ok_and(|dir| dir.is_dir() && dir.uid() == 0 && dir.mode() & 0o022 == 0)
}

/// [`why_not_run`] once the process's user has been read. `system_bus` says
/// the bus is the machine's own, whose daemon's account is trusted.
fn refusal_to_run(
    process_uid: Option<u32>,
    my_uid: u32,
    program: &str,
    system_bus: bool,
) -> Option<String> {
    match process_uid {
        Some(uid) if uid == my_uid || uid == 0 => {}
        Some(_) if system_bus => {}
        Some(uid) => {
            return Some(format!(
                "the process the bus names for itself belongs to user {uid}, who is neither the user running this \
                 nor root, and a bus's own word isn't enough to run a program"
            ));
        }
        None => {
            return Some(
                "the user of the process the bus names for itself couldn't be read, and a bus's own word isn't enough \
                 to run a program"
                    .to_owned(),
            );
        }
    }
    let name = program.rsplit('/').next().unwrap_or(program);
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    (!BUS_PROGRAMS.contains(&name)).then(|| {
        format!(
            "{name} isn't the program of a bus this toolkit knows (dbus-daemon, dbus-broker), and a bus's own word \
             isn't enough to run another"
        )
    })
}

/// What a command printed, when it ran and succeeded.
fn printed(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Whether dpkg's list of the files of the package `name` holds `program`.
fn dpkg_lists(name: &str, program: &str) -> bool {
    let info = std::path::Path::new("/var/lib/dpkg/info");
    let with_arch = format!("{name}:");
    std::iter::once(info.join(format!("{name}.list")))
        .chain(
            std::fs::read_dir(info)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| {
                    let f = e.file_name().to_string_lossy().into_owned();
                    f.starts_with(&with_arch)
                        && std::path::Path::new(&f)
                            .extension()
                            .is_some_and(|x| x == "list")
                })
                .map(|e| e.path()),
        )
        .any(|path| {
            std::fs::read_to_string(path).is_ok_and(|list| list.lines().any(|line| line == program))
        })
}

/// The package that owns `program`, by the package managers this build
/// knows. A distribution carries a fix under the upstream version it
/// patched, so the upstream version alone can't say whether a flaw fixed
/// upstream is there, and the package's own release is the evidence that can.
/// Layer 0: The package database on disk is read, not the running bus.
fn package_of(program: &str) -> Native {
    let found = |manager: &str, name: &str, version: &str| {
        Native::Map(vec![
            ("program".to_owned(), Native::Str(program.to_owned())),
            ("manager".to_owned(), Native::Str(manager.to_owned())),
            ("package".to_owned(), Native::Str(name.to_owned())),
            ("version".to_owned(), Native::Str(version.to_owned())),
        ])
    };
    let mut asked = Vec::new();
    if printed("dpkg-query", &["--version"]).is_some() {
        asked.push("dpkg");
        // The package named as the program is asked first, by its own list
        // of files: A search of every package's (`dpkg-query -S`) takes
        // about 80 ms, and a recording begins only after it.
        let named = std::path::Path::new(program)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| dpkg_lists(n, program))
            .map(str::to_owned);
        let owner = named.or_else(|| {
            // `dbus-daemon: /usr/bin/dbus-daemon`, the package with its
            // architecture where it has one.
            printed("dpkg-query", &["-S", program])
                .map(|o| o.split(':').next().unwrap_or_default().trim().to_owned())
        });
        if let Some(name) = owner
            && let Some(version) = printed("dpkg-query", &["-W", "-f", "${Version}", &name])
        {
            return found("dpkg", &name, &version);
        }
    }
    if printed("rpm", &["--version"]).is_some() {
        asked.push("rpm");
        if let Some(owner) = printed(
            "rpm",
            &["-qf", "--qf", "%{NAME} %{VERSION}-%{RELEASE}\\n", program],
        ) && let Some((name, version)) = owner.lines().next().and_then(|l| l.split_once(' '))
        {
            return found("rpm", name, version);
        }
    }
    if printed("pacman", &["--version"]).is_some() {
        asked.push("pacman");
        // `/usr/bin/dbus-daemon is owned by dbus 1.16.6-1`
        if let Some(owner) = printed("pacman", &["-Qo", program])
            && let Some((name, version)) = owner
                .lines()
                .next()
                .and_then(|l| l.split_once(" is owned by "))
                .and_then(|(_, o)| o.split_once(' '))
        {
            return found("pacman", name, version);
        }
    }
    if asked.is_empty() {
        Native::not_read("no package manager this build knows (dpkg, rpm, pacman) is here")
    } else {
        Native::Map(vec![
            ("program".to_owned(), Native::Str(program.to_owned())),
            ("owned_by".to_owned(), Native::Null),
            (
                "asked".to_owned(),
                Native::List(asked.iter().map(|m| Native::Str((*m).to_owned())).collect()),
            ),
        ])
    }
}

/// The program of the kernel's short name for a process, as found on this
/// user's PATH. Only a name of a bus this build knows is looked for, since
/// the short name is cut at 15 characters.
fn on_path(comm: &Native) -> Option<String> {
    let name = comm
        .as_str()
        .filter(|name| matches!(*name, "dbus-daemon" | "dbus-broker"))?;
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .map(|found| found.display().to_string())
}

pub(crate) async fn observe(bus: &Bus) -> Vec<Record> {
    let d = &DESCRIPTOR;
    let mut records = vec![
        d.record(
            "bus",
            Native::Map(vec![("target".to_owned(), Native::Str(bus.target.label()))]),
        ),
        d.record("id", answer(bus.id().await.map(Native::Str))),
        d.record("features", answer(bus.property("Features").await)),
        d.record("interfaces", answer(bus.property("Interfaces").await)),
        d.record("stats", answer(bus.stats().await)),
        d.record(
            "activatable_names",
            answer(bus.activatable_names().await.map(strings)),
        ),
    ];
    let credentials = bus.credentials(DRIVER).await;
    let pid = credentials
        .as_ref()
        .ok()
        .and_then(|c| c.get("ProcessID"))
        .and_then(Native::as_u64)
        .and_then(|p| u32::try_from(p).ok());
    records.push(d.record("driver_credentials", answer(credentials)));
    if let Some(pid) = pid {
        let system_bus = matches!(bus.target, crate::transport::bus::Target::System)
            && reaches_the_machines_system_bus();
        let exe = proc::exe(pid);
        let cmdline = proc::cmdline(pid);
        // The link to the running program is closed to other users, as the
        // system bus's is. Its command line usually isn't, and names the file
        // it was started from: A file on disk, which an upgrade since may
        // have replaced, and the record says which source it came from.
        let started_as = cmdline
            .as_list()
            .and_then(|args| args.first())
            .and_then(Native::as_str)
            .filter(|first| first.starts_with('/'))
            .map(str::to_owned);
        let (program, source) = match (exe.as_str(), started_as) {
            (Some(path), _) => (Some(path.to_owned()), "exe"),
            (None, Some(path)) => (Some(path), "cmdline"),
            // The command line names no file, as a unit can set the first
            // word to a bare name (`@dbus-daemon`). The weakest evidence is
            // left: A program of the process's name on this user's PATH.
            (None, None) => match on_path(&proc::comm(pid)) {
                Some(path) => (Some(path), "path"),
                None => (None, "none"),
            },
        };
        let mut version = program.as_deref().map_or_else(
            || {
                Native::not_read(
                    "neither the program nor the command line of the bus could be read",
                )
            },
            |program| match why_not_run(pid, program, system_bus) {
                None => version_output(program),
                Some(why) => Native::not_read(format!("not run: {why}")),
            },
        );
        if let Native::Map(fields) = &mut version {
            fields.push(("program_from".to_owned(), Native::Str(source.to_owned())));
        }
        records.push(d.record(
            "driver_process",
            Native::Map(vec![
                ("pid".to_owned(), Native::U32(pid)),
                ("comm".to_owned(), proc::comm(pid)),
                ("exe".to_owned(), exe),
                ("cmdline".to_owned(), cmdline),
                ("cgroup".to_owned(), proc::cgroup(pid)),
            ]),
        ));
        records.push(d.record("driver_version", version));
        if let Some(program) = program.as_deref() {
            records.push(d.record("driver_package", package_of(program)));
        }
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_run_by_the_same_user_or_root_has_its_program_run() {
        assert_eq!(
            refusal_to_run(Some(1000), 1000, "/usr/bin/dbus-daemon", false),
            None
        );
        assert_eq!(
            refusal_to_run(Some(0), 1000, "/usr/bin/dbus-daemon", false),
            None
        );
        assert_eq!(
            refusal_to_run(Some(0), 0, "/opt/x/dbus-broker-launch", false),
            None
        );
    }

    #[test]
    fn another_user_s_process_is_not_run_whatever_it_is_called() {
        let said =
            refusal_to_run(Some(1001), 1000, "/usr/bin/dbus-daemon", false).expect("refused");
        assert!(said.contains("user 1001"), "{said}");
        // A hostile bus can name a process of its own user, with any program.
        assert!(refusal_to_run(Some(1001), 0, "/home/x/evil", false).is_some());
        assert!(refusal_to_run(None, 1000, "/usr/bin/dbus-daemon", false).is_some());
    }

    #[test]
    fn a_program_that_isn_t_a_bus_s_is_not_run_even_for_the_same_user() {
        let said = refusal_to_run(Some(1000), 1000, "/usr/bin/rm", false).expect("refused");
        assert!(said.contains("rm isn't the program of a bus"), "{said}");
        assert!(refusal_to_run(Some(0), 0, "/tmp/dbus-daemon-evil", false).is_some());
    }

    #[test]
    fn the_machine_s_system_bus_runs_as_an_account_of_its_own_and_its_program_is_run() {
        // `messagebus` and `dbus` are neither the user running the tool nor root.
        assert_eq!(
            refusal_to_run(Some(100), 1000, "/usr/bin/dbus-daemon", true),
            None
        );
        assert_eq!(
            refusal_to_run(Some(81), 1000, "/usr/bin/dbus-broker-launch", true),
            None
        );
        // The same process on a bus that isn't the machine's own is refused.
        assert!(refusal_to_run(Some(100), 1000, "/usr/bin/dbus-daemon", false).is_some());
    }

    #[test]
    fn the_machine_s_system_bus_doesn_t_make_any_program_or_unknown_user_trusted() {
        assert!(refusal_to_run(Some(100), 1000, "/usr/bin/rm", true).is_some());
        assert!(refusal_to_run(Some(100), 1000, "/tmp/dbus-daemon-evil", true).is_some());
        assert!(refusal_to_run(None, 1000, "/usr/bin/dbus-daemon", true).is_some());
    }

    #[test]
    fn a_pid_of_another_user_s_process_is_refused_from_proc() {
        // Pid 1 is root's, so the refusal here comes from the program's name,
        // and a pid with no process gives no user to trust.
        assert!(why_not_run(1, "/usr/bin/rm", false).is_some());
        assert!(why_not_run(u32::MAX, "/usr/bin/dbus-daemon", false).is_some());
        assert!(why_not_run(u32::MAX, "/usr/bin/dbus-daemon", true).is_some());
    }
}
