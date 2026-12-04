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
    }
    records
}
