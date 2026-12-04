//! What `/proc` says of a process. Layer 0: Files are read and nothing else.
//!
//! A process of another user refuses some of these. A file that can't be read
//! is recorded as not read, with the reason, and never as empty.

use crate::record::Native;

fn read(pid: u32, file: &str) -> Result<String, String> {
    std::fs::read_to_string(format!("/proc/{pid}/{file}")).map_err(|e| e.to_string())
}

/// The short name the kernel has for the process.
pub(crate) fn comm(pid: u32) -> Native {
    read(pid, "comm").map_or_else(Native::not_read, |text| {
        Native::Str(text.trim_end().to_owned())
    })
}

/// The program the process runs, as the link `/proc/PID/exe` names it.
pub(crate) fn exe(pid: u32) -> Native {
    std::fs::read_link(format!("/proc/{pid}/exe")).map_or_else(
        |e| Native::not_read(e.to_string()),
        |path| Native::Str(path.display().to_string()),
    )
}

/// The arguments the process was started with.
pub(crate) fn cmdline(pid: u32) -> Native {
    read(pid, "cmdline").map_or_else(Native::not_read, |text| {
        Native::List(
            text.split('\0')
                .filter(|a| !a.is_empty())
                .map(|a| Native::Str(a.to_owned()))
                .collect(),
        )
    })
}

/// The control group of the process, which names its unit or scope.
pub(crate) fn cgroup(pid: u32) -> Native {
    read(pid, "cgroup").map_or_else(Native::not_read, |text| {
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix("0::"))
            .unwrap_or(text.trim_end());
        Native::Str(line.to_owned())
    })
}
