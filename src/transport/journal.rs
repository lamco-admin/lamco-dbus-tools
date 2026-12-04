//! The journal, read through `journalctl`: Lines of one boot within a span
//! of the monotonic clock, as JSON.
//!
//! `journalctl` is run, never linked, so nothing here depends on which
//! systemd the machine has. A line's monotonic stamp is when journald
//! received it, on `CLOCK_MONOTONIC` of its boot, so it subtracts from the
//! recorder's arrivals on the same machine and boot.

use std::process::Command;

use crate::fault::Fault;

/// One line, with the fields the toolkit reads.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    /// journald's receipt, on `CLOCK_MONOTONIC`, in nanoseconds.
    pub monotonic_ns: u64,
    /// The same moment on the wall clock, in microseconds since 1970.
    pub realtime_us: u64,
    pub pid: Option<u64>,
    pub uid: Option<u64>,
    pub comm: Option<String>,
    pub identifier: Option<String>,
    pub unit: Option<String>,
    pub user_unit: Option<String>,
    pub priority: Option<u64>,
    pub message: String,
}

/// The most lines one reading takes.
pub(crate) const MAX_LINES: usize = 20_000;

fn text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        // journald gives a field that isn't text as an array of bytes.
        serde_json::Value::Array(bytes) => {
            let b: Vec<u8> = bytes
                .iter()
                .filter_map(|x| x.as_u64().and_then(|n| u8::try_from(n).ok()))
                .collect();
            Some(String::from_utf8_lossy(&b).into_owned())
        }
        _ => None,
    }
}

fn number(v: &serde_json::Value) -> Option<u64> {
    text(v)?.parse().ok()
}

/// Lines of the boot `boot_id` received from `since_wall_s` on, on the wall
/// clock, which `journalctl` filters by; the caller keeps those in its
/// monotonic span. Returns the lines and whether more were there than taken.
pub(crate) fn read(boot_id: &str, since_wall_s: u64) -> Result<(Vec<Line>, bool), Fault> {
    let boot = boot_id.replace('-', "");
    let out = Command::new("journalctl")
        .args(["--output=json", "--no-pager", "--quiet"])
        .arg(format!("--since=@{since_wall_s}"))
        .arg(format!("_BOOT_ID={boot}"))
        .output()
        .map_err(|e| Fault::not_available(format!("journalctl couldn't be run: {e}")))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(Fault::failed(format!(
            "journalctl exited with {}: {why}",
            out.status
        )));
    }
    let mut lines = Vec::new();
    let mut more = false;
    for raw in String::from_utf8_lossy(&out.stdout).lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
            continue;
        };
        let get = |k: &str| v.get(k);
        let Some(mono_us) = get("__MONOTONIC_TIMESTAMP").and_then(number) else {
            continue;
        };
        if lines.len() == MAX_LINES {
            more = true;
            break;
        }
        lines.push(Line {
            monotonic_ns: mono_us.saturating_mul(1000),
            realtime_us: get("__REALTIME_TIMESTAMP").and_then(number).unwrap_or(0),
            pid: get("_PID").and_then(number),
            uid: get("_UID").and_then(number),
            comm: get("_COMM").and_then(text),
            identifier: get("SYSLOG_IDENTIFIER").and_then(text),
            unit: get("_SYSTEMD_UNIT").and_then(text),
            user_unit: get("_SYSTEMD_USER_UNIT").and_then(text),
            priority: get("PRIORITY").and_then(number),
            message: get("MESSAGE").and_then(text).unwrap_or_default(),
        });
    }
    // A user who may not read the system's journal is told so on standard
    // error and given their own lines; that isn't a failure.
    Ok((lines, more))
}
