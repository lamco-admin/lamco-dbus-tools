//! `dbuskeep kernel`: The hooks loaded, their events kept for a window, and
//! each bus's events given only to whoever may read that bus.
//!
//! One thread drains the hooks' ring into the history and lets the oldest
//! go; a thread for each request answers it. The hooks see every bus on the
//! machine they're told of, so the service decides who gets what: The system
//! bus's events go to root and the group `lamco-dbus-monitor`, as its
//! messages do from `dbuskeep run`; any other bus's go to the user who owns
//! its socket, and root. An abstract socket has no owner, so only root may
//! have its events.

use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::fault::Fault;
use crate::keep::{may_ask, own_dir};
use crate::kernel::hooks::Hooks;
use crate::kernel::{Ask, Event, EventKind, Reply, SOCKET_NAME};

/// What the service was asked to do.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    pub window: Duration,
    /// The most events held, the oldest let go first past it.
    pub max_events: usize,
    /// A socket path in place of the system's, for tests.
    pub socket: Option<PathBuf>,
    /// Connections to refuse: A cgroup, as its path under the cgroup
    /// filesystem, and the bus socket it may not connect to.
    pub refuse: Vec<(PathBuf, String)>,
}

/// The system bus's socket, by both names it goes by.
const SYSTEM_BUS: [&str; 2] = [
    "/run/dbus/system_bus_socket",
    "/var/run/dbus/system_bus_socket",
];

/// Where the cgroup filesystem is mounted.
const CGROUPS: &str = "/sys/fs/cgroup";

struct Kept {
    hooks: Hooks,
    events: VecDeque<Event>,
    aged_out: u64,
    drained: u64,
    /// How many buses each user other than root added. The hooks hold a
    /// fixed number of buses and never let one go, and a user may add one
    /// whose socket the service can't look at, so without a limit one user
    /// could fill the table and keep every other user out.
    added_by: std::collections::BTreeMap<u32, u32>,
}

/// The most buses one user other than root may add: A session bus, the
/// accessibility bus and a few private ones, with room for many users in
/// the hooks' table of 64.
const WATCHES_PER_USER: u32 = 8;

/// How an asker's right to a bus's events is settled.
#[derive(Debug, PartialEq, Eq)]
enum Right {
    Granted,
    /// The socket couldn't be looked at, as the unit, with no capability over
    /// files, can't look into a user's runtime directory: The bus's own
    /// process decides, once its events show which it is.
    ByBusProcess,
}

/// Whether the process `pid`, as `uid`, may have the events of the bus at
/// `path`.
fn may_read(uid: u32, pid: u32, path: &str) -> Result<Right, String> {
    if SYSTEM_BUS.contains(&path) {
        return may_ask(uid, pid, 0).map(|()| Right::Granted);
    }
    if uid == 0 {
        return Ok(Right::Granted);
    }
    if path.starts_with('@') {
        return Err(
            "an abstract socket has no owner to check, so only root may have its events".to_owned(),
        );
    }
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Ok(Right::ByBusProcess);
        }
        Err(e) => return Err(format!("{path} couldn't be read: {e}")),
    };
    if !meta.file_type().is_socket() {
        return Err(format!("{path} isn't a socket"));
    }
    if meta.uid() != uid {
        return Err(format!(
            "{path} is user {}'s, and a bus's events go only to the user whose socket it is, and root",
            meta.uid()
        ));
    }
    Ok(Right::Granted)
}

/// The bus's own process, from its events: The bus is at one end of every
/// connection to it, so the one process at an end of every connection seen,
/// the asker's own set aside, is the bus.
fn bus_process<'a>(events: impl Iterator<Item = &'a Event>, asker: u32) -> Result<u32, String> {
    let mut ends: std::collections::BTreeMap<(u64, u64), std::collections::BTreeSet<u32>> =
        std::collections::BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for e in events.filter(|e| e.kind == EventKind::Message && e.sock != 0 && e.peer != 0) {
        seen.insert(e.sock);
        ends.entry((e.sock.min(e.peer), e.sock.max(e.peer)))
            .or_default()
            .insert(e.pid);
    }
    // Only a connection seen from both its ends says who is at each.
    ends.retain(|(a, b), _| seen.contains(a) && seen.contains(b));
    let mut common = ends
        .values()
        .cloned()
        .reduce(|a, b| a.intersection(&b).copied().collect())
        .unwrap_or_default();
    common.remove(&asker);
    match common.len() {
        1 => Ok(common.into_iter().next().expect("one")),
        0 => Err(format!(
            "its owner couldn't be checked: The socket can't be looked at from here, and no one process is at an end \
             of each of the {} connections seen, as the bus would be",
            ends.len()
        )),
        n => Err(format!(
            "its owner couldn't be checked: The socket can't be looked at from here, and {n} processes are at an end of \
             each of the {} connections seen, so which is the bus isn't known yet",
            ends.len()
        )),
    }
}

/// The real user of a process, from `/proc/PID/status`, which anyone may read.
fn user_of(pid: u32) -> Result<u32, String> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status"))
        .map_err(|e| format!("the bus's process {pid} couldn't be read: {e}"))?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|u| u.parse().ok())
        .ok_or_else(|| format!("the bus's process {pid} names no user"))
}

fn reply(stream: &mut UnixStream, r: &Reply) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(r).map_err(std::io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)
}

fn refused(stream: &mut UnixStream, why: String) {
    let _ = reply(
        stream,
        &Reply {
            refused: Some(why),
            ..Reply::default()
        },
    );
}

fn lock(kept: &Mutex<Kept>) -> std::sync::MutexGuard<'_, Kept> {
    kept.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn serve(mut stream: UnixStream, kept: &Mutex<Kept>, settings: &Settings) {
    let (uid, pid) = match rustix::net::sockopt::socket_peercred(&stream) {
        Ok(c) => (
            c.uid.as_raw(),
            u32::try_from(c.pid.as_raw_nonzero().get()).unwrap_or(0),
        ),
        Err(e) => {
            refused(
                &mut stream,
                format!("the asker's credentials couldn't be read: {e}"),
            );
            return;
        }
    };
    let Ok(read_side) = stream.try_clone() else {
        return;
    };
    let mut line = String::new();
    if std::io::BufReader::new(read_side)
        .read_line(&mut line)
        .is_err()
    {
        return;
    }
    let ask: Ask = match serde_json::from_str(line.trim()) {
        Ok(a) => a,
        Err(e) => {
            refused(
                &mut stream,
                format!("the request isn't one this service reads: {e}"),
            );
            return;
        }
    };
    if ask.what == "status" {
        answer_status(&mut stream, kept, settings);
        return;
    }
    let Some(path) = ask.bus_path.clone() else {
        refused(
            &mut stream,
            format!("`{}` needs the bus's socket", ask.what),
        );
        return;
    };
    let right = match may_read(uid, pid, &path) {
        Ok(r) => r,
        Err(why) => {
            refused(&mut stream, why);
            return;
        }
    };
    match ask.what.as_str() {
        "watch" => {
            let mut k = lock(kept);
            let new = !k.hooks.buses().iter().any(|b| b == &path);
            let count = k.added_by.get(&uid).copied().unwrap_or(0);
            if new && uid != 0 && count >= WATCHES_PER_USER {
                drop(k);
                refused(
                    &mut stream,
                    format!(
                        "user {uid} has added {count} buses, the most one user may: The hooks hold a fixed number \
                         for every user. Root may add more, or restart the part to start again"
                    ),
                );
                return;
            }
            let added = k.hooks.add_bus(&path);
            if new && uid != 0 && added.is_ok() {
                *k.added_by.entry(uid).or_default() += 1;
            }
            drop(k);
            match added {
                Ok(_) => {
                    let _ = reply(
                        &mut stream,
                        &Reply {
                            ok: true,
                            ..Reply::default()
                        },
                    );
                }
                Err(f) => refused(&mut stream, f.message),
            }
        }
        "events" => {
            let asker = (right == Right::ByBusProcess).then_some((uid, pid));
            answer_events(&mut stream, kept, &path, &ask, asker);
        }
        other => refused(
            &mut stream,
            format!("`{other}` isn't something this service answers: watch, events or status"),
        ),
    }
}

fn answer_status(stream: &mut UnixStream, kept: &Mutex<Kept>, settings: &Settings) {
    let k = lock(kept);
    let [dropped, lost, split] = k.hooks.counters();
    let status = serde_json::json!({
        "program": "dbuskeep kernel",
        "version": env!("CARGO_PKG_VERSION"),
        "process": std::process::id(),
        "buses": k.hooks.buses().len(),
        "refusing": k.hooks.refusing(),
        "events_held": k.events.len(),
        "events_read": k.drained,
        "aged_out": k.aged_out,
        "window_s": settings.window.as_secs(),
        "ring_full": dropped,
        "headers_not_found": lost,
        "headers_split": split,
    });
    drop(k);
    let _ = reply(
        stream,
        &Reply {
            ok: true,
            status: Some(status),
            ..Reply::default()
        },
    );
}

/// The bus's events of the span asked: A line saying how many, then one
/// line of JSON for each. `asker`, when the socket couldn't be looked at: The
/// asker's user and process, held to the user of the bus's own process.
fn answer_events(
    stream: &mut UnixStream,
    kept: &Mutex<Kept>,
    path: &str,
    ask: &Ask,
    asker: Option<(u32, u32)>,
) {
    let (lines, counters) = {
        let k = lock(kept);
        let Some(index) = k.hooks.buses().iter().position(|b| b == path) else {
            drop(k);
            refused(
                stream,
                format!("{path} isn't watched: Ask to watch it before the span wanted"),
            );
            return;
        };
        let bus = u32::try_from(index + 1).unwrap_or(u32::MAX);
        if let Some((uid, pid)) = asker {
            let owner =
                bus_process(k.events.iter().filter(|e| e.bus == bus), pid).and_then(user_of);
            match owner {
                Ok(owner) if owner == uid => {}
                Ok(owner) => {
                    drop(k);
                    refused(
                        stream,
                        format!(
                            "{path} is a bus of user {owner}'s, by its process, and a bus's events go only to the user \
                             whose bus it is, and root"
                        ),
                    );
                    return;
                }
                Err(why) => {
                    drop(k);
                    refused(stream, format!("{path}: {why}"));
                    return;
                }
            }
        }
        let (from, to) = (ask.from_ns.unwrap_or(0), ask.to_ns.unwrap_or(u64::MAX));
        let lines: Vec<String> = k
            .events
            .iter()
            .filter(|e| e.bus == bus && e.at_ns >= from && e.at_ns <= to)
            .filter_map(|e| serde_json::to_string(e).ok())
            .collect();
        (lines, k.hooks.counters())
    };
    let head = Reply {
        ok: true,
        events: Some(lines.len() as u64),
        dropped: Some(counters[0]),
        lost: Some(counters[1]),
        ..Reply::default()
    };
    if reply(stream, &head).is_err() {
        return;
    }
    let mut out = std::io::BufWriter::new(stream);
    for l in lines {
        if out.write_all(l.as_bytes()).is_err() || out.write_all(b"\n").is_err() {
            return;
        }
    }
    let _ = out.flush();
}

/// The id the kernel gives a cgroup: Its directory's inode number.
fn cgroup_id(path: &Path) -> Result<u64, Fault> {
    let full = Path::new(CGROUPS).join(path.strip_prefix("/").unwrap_or(path));
    std::fs::metadata(&full).map(|m| m.ino()).map_err(|e| {
        Fault::refused(format!(
            "the cgroup {} couldn't be read: {e}",
            full.display()
        ))
    })
}

fn drain(kept: &Mutex<Kept>, stop: &AtomicBool, settings: &Settings) {
    let window_ns = u64::try_from(settings.window.as_nanos()).unwrap_or(u64::MAX);
    while !stop.load(Ordering::Relaxed) {
        let read = {
            let mut k = kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut fresh = Vec::new();
            let n = k.hooks.drain(|e| fresh.push(e));
            k.drained += n as u64;
            k.events.extend(fresh);
            let now = crate::timing::monotonic_now_ns();
            while let Some(oldest) = k.events.front() {
                let too_old = now.saturating_sub(oldest.at_ns) > window_ns;
                if !too_old && k.events.len() <= settings.max_events {
                    break;
                }
                k.events.pop_front();
                k.aged_out += 1;
            }
            n
        };
        if read == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

pub(crate) async fn run(settings: Settings) -> Result<(), Fault> {
    let mut hooks = Hooks::load(!settings.refuse.is_empty())?;
    for (cgroup, bus) in &settings.refuse {
        let id = cgroup_id(cgroup)?;
        let index = hooks.add_bus(bus)?;
        hooks.refuse(id, index)?;
    }
    let path = match &settings.socket {
        Some(p) => p.clone(),
        None => own_dir()
            .ok_or_else(|| {
                Fault::not_available(
                    "there's no runtime directory for the socket: XDG_RUNTIME_DIR isn't set",
                )
            })?
            .join(SOCKET_NAME),
    };
    let listener = crate::keep::server::bind(&path)?;
    let kept = Arc::new(Mutex::new(Kept {
        hooks,
        events: VecDeque::new(),
        aged_out: 0,
        drained: 0,
        added_by: std::collections::BTreeMap::new(),
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let drainer = {
        let (kept, stop, settings) = (Arc::clone(&kept), Arc::clone(&stop), settings.clone());
        std::thread::spawn(move || drain(&kept, &stop, &settings))
    };
    {
        let (kept, settings) = (Arc::clone(&kept), settings.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (kept, settings) = (Arc::clone(&kept), settings.clone());
                std::thread::spawn(move || serve(stream, &kept, &settings));
            }
        });
    }
    println!(
        "dbuskeep kernel: hooks on local stream sockets loaded{}, keeping {} of events, answering at {}",
        if settings.refuse.is_empty() {
            String::new()
        } else {
            format!(", refusing {} connections", settings.refuse.len())
        },
        crate::lens::calls::span(u64::try_from(settings.window.as_nanos()).unwrap_or(u64::MAX)),
        path.display()
    );
    let _ = std::io::stdout().flush();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        Some(()) = async { match term.as_mut() { Some(t) => t.recv().await, None => std::future::pending().await } } => {},
    }
    stop.store(true, Ordering::Relaxed);
    let _ = drainer.join();
    let _ = std::fs::remove_file(&path);
    // The hooks are detached and unloaded when the last reference goes.
    drop(kept);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_s_events_go_to_its_owner_and_root() {
        let dir = std::env::temp_dir().join(format!("kernel-may-read-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let sock = dir.join("bus");
        let _ = std::fs::remove_file(&sock);
        let _listener = std::os::unix::net::UnixListener::bind(&sock).expect("a socket");
        let me = rustix::process::geteuid().as_raw();
        let path = sock.display().to_string();
        assert_eq!(may_read(me, 1, &path), Ok(Right::Granted));
        assert!(may_read(0, 1, &path).is_ok());
        assert!(may_read(me.wrapping_add(1), 1, &path).is_err());
        assert!(may_read(me, 1, "@/tmp/dbus-abstract").is_err());
        assert!(may_read(0, 1, "@/tmp/dbus-abstract").is_ok());
        let file = dir.join("plain");
        std::fs::write(&file, b"").expect("a file");
        assert!(may_read(me, 1, &file.display().to_string()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn message(pid: u32, sock: u64, peer: u64) -> Event {
        Event {
            kind: EventKind::Message,
            at_ns: 0,
            begun_ns: 0,
            sent: true,
            pid,
            cgroup: 0,
            sock,
            peer,
            offset: 0,
            bus: 1,
            serial: 1,
            reply_serial: 0,
            length: 16,
            msg_type: 1,
            flags: 0,
        }
    }

    #[test]
    fn the_bus_s_process_is_the_one_at_an_end_of_every_connection() {
        // The bus, 50, with three clients: The asker, 7, on two connections,
        // and 8 and 9 on one each. Each connection's two ends write.
        let events = [
            message(7, 1, 2),
            message(50, 2, 1),
            message(7, 3, 4),
            message(50, 4, 3),
            message(8, 5, 6),
            message(50, 6, 5),
            message(9, 7, 8),
        ];
        assert_eq!(bus_process(events.iter(), 7), Ok(50));
        // The asker's own connections alone: It's set aside, and the bus is left.
        assert_eq!(bus_process(events[..4].iter(), 7), Ok(50));
        // One connection between two others: Which end is the bus isn't known.
        assert!(bus_process(events[4..6].iter(), 7).is_err());
        // Nothing seen yet.
        assert!(bus_process(std::iter::empty(), 7).is_err());
    }

    #[test]
    fn a_process_s_user_is_read_from_its_status() {
        let me = rustix::process::getuid().as_raw();
        assert_eq!(user_of(std::process::id()), Ok(me));
        assert!(user_of(u32::MAX).is_err());
    }

    #[test]
    fn a_socket_that_cant_be_looked_at_is_left_to_the_bus_s_process() {
        if rustix::process::geteuid().is_root() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("kernel-closed-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let sock = dir.join("bus");
        let _ = std::fs::remove_file(&sock);
        let _listener = std::os::unix::net::UnixListener::bind(&sock).expect("a socket");
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o000))
            .expect("closed");
        let me = rustix::process::geteuid().as_raw();
        let right = may_read(me, 1, &sock.display().to_string());
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .expect("opened");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(right, Ok(Right::ByBusProcess));
    }
}
