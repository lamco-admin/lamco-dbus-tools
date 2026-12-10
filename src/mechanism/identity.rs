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
            version_output,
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
