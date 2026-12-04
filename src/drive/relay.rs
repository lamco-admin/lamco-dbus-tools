//! `relay`: One program run behind a recording relay.
//!
//! The relay listens on a socket of its own, gives the program that
//! socket's address as its bus, and joins each connection the program makes
//! to the real bus. The bytes go through unchanged, file descriptors with
//! them. Beside the forwarding it reads the stream back into the
//! authentication lines and the messages, and stamps each one twice: When
//! the relay read it, and when it had passed it on. Those are the program's
//! own moments, within a hop of the socket, which a monitor can't give.
//!
//! The bus sees the relay's process, not the program's. The uid is the same,
//! so the bus's authentication passes, but everything a service learns by
//! asking the bus who called is the relay: Its pid, and through the pid its
//! session, its cgroup and its security label. The capture states it.

use std::collections::HashMap;
use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

use crate::drive::act::Ctx;
use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::mechanism::messages::{self, Bodies, Seen};
use crate::record::{Kind, Native, Record};
use crate::timing::{self, ClockSource, Stamp};
use crate::transport::bus::Target;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "relay-messages",
    prefix: "relay.messages",
    layer: Layer::Interpose,
    transport: "dbus",
};

/// What `relay` was asked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RelayAsk {
    pub program: Vec<String>,
    pub bodies: Bodies,
}

/// The longest message the specification allows: 128 MiB.
const LONGEST: usize = 128 << 20;
/// The most descriptors one read takes; the kernel's own limit is 253.
const MOST_FDS: usize = 253;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leg {
    ToBus,
    ToProgram,
}

impl Leg {
    fn label(self) -> &'static str {
        match self {
            Self::ToBus => "to_bus",
            Self::ToProgram => "to_program",
        }
    }
}

enum Piece {
    Line(String),
    Message(Vec<u8>),
}

/// One direction's stream, read back into lines and messages.
struct Reader {
    leg: Leg,
    buf: Vec<u8>,
    /// Where `buf` starts in the stream.
    at: u64,
    authing: bool,
    /// Why the stream stopped being read, when it did. The bytes are still
    /// passed on.
    lost: Option<String>,
}

fn u32_at(b: &[u8], i: usize, big: bool) -> usize {
    let w = [b[i], b[i + 1], b[i + 2], b[i + 3]];
    (if big {
        u32::from_be_bytes(w)
    } else {
        u32::from_le_bytes(w)
    }) as usize
}

impl Reader {
    fn new(leg: Leg) -> Self {
        Self {
            leg,
            buf: Vec::new(),
            at: 0,
            authing: true,
            lost: None,
        }
    }

    fn take(&mut self, n: usize) -> Vec<u8> {
        self.at += n as u64;
        self.buf.drain(..n).collect()
    }

    /// The pieces the bytes complete, each with where it started.
    fn feed(&mut self, bytes: &[u8]) -> Vec<(u64, Piece)> {
        let mut out = Vec::new();
        if self.lost.is_some() {
            return out;
        }
        self.buf.extend_from_slice(bytes);
        loop {
            let start = self.at;
            if self.authing {
                // The client's first byte is a nul, which carries its
                // credentials on some systems.
                if self.leg == Leg::ToBus && self.at == 0 && self.buf.first() == Some(&0) {
                    self.take(1);
                    out.push((start, Piece::Line("(nul)".to_owned())));
                    continue;
                }
                // The bus's answers are lines; the first message after them
                // starts with its byte order and a type from 1 to 4.
                if self.leg == Leg::ToProgram
                    && self.buf.len() >= 2
                    && matches!(self.buf[0], b'l' | b'B')
                    && (1..=4).contains(&self.buf[1])
                {
                    self.authing = false;
                    continue;
                }
                let Some(end) = self.buf.windows(2).position(|w| w == b"\r\n") else {
                    if self.buf.len() > 16 << 10 {
                        self.lost = Some("an authentication line longer than 16 KiB".to_owned());
                    }
                    break;
                };
                let line = self.take(end + 2);
                let text = String::from_utf8_lossy(&line[..end]).into_owned();
                if self.leg == Leg::ToBus && text == "BEGIN" {
                    self.authing = false;
                }
                // A DATA line carries a challenge or its answer: Its length is
                // kept, not what it says.
                let kept = if text.starts_with("DATA") {
                    format!("DATA ({end} bytes, not kept)")
                } else {
                    text
                };
                out.push((start, Piece::Line(kept)));
                continue;
            }
            if self.buf.len() < 16 {
                break;
            }
            let big = match self.buf[0] {
                b'l' => false,
                b'B' => true,
                other => {
                    self.lost = Some(format!(
                        "a message starting with the byte {other:#04x}, which is no byte order"
                    ));
                    break;
                }
            };
            let body = u32_at(&self.buf, 4, big);
            let fields = u32_at(&self.buf, 12, big);
            let total = (16 + fields).next_multiple_of(8) + body;
            if total > LONGEST {
                self.lost = Some(format!(
                    "a message of {total} bytes, longer than the specification allows"
                ));
                break;
            }
            if self.buf.len() < total {
                break;
            }
            let m = self.take(total);
            out.push((start, Piece::Message(m)));
        }
        out
    }
}

/// What the connections share.
struct Shared {
    bodies: Bodies,
    records: Mutex<Vec<(usize, Leg, Record)>>,
    /// The unique name the bus gave each connection.
    names: Mutex<HashMap<usize, String>>,
    fds: [AtomicU64; 2],
    lost: Mutex<Vec<String>>,
    streams: Mutex<Vec<UnixStream>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    stop: AtomicBool,
    /// Connections accepted.
    accepted: AtomicU64,
    /// The uids clients named in `AUTH EXTERNAL`, and how often the bus
    /// answered REJECTED.
    claimed: Mutex<Vec<u32>>,
    rejected: AtomicU64,
}

/// Notes the uid a client names, and a refusal by the bus.
fn note_auth(shared: &Shared, leg: Leg, line: &str) {
    match leg {
        Leg::ToBus => {
            // EXTERNAL's argument is the uid as decimal text, hex encoded.
            if let Some(hex) = line.strip_prefix("AUTH EXTERNAL ")
                && let Some(uid) = (0..hex.len())
                    .step_by(2)
                    .map(|i| {
                        hex.get(i..i + 2)
                            .and_then(|h| u8::from_str_radix(h, 16).ok())
                            .map(char::from)
                    })
                    .collect::<Option<String>>()
                    .and_then(|t| t.parse().ok())
            {
                shared.claimed.lock().expect("not poisoned").push(uid);
            }
        }
        Leg::ToProgram => {
            if line.starts_with("REJECTED") {
                shared.rejected.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

fn record_of(
    shared: &Shared,
    conn: usize,
    leg: Leg,
    at: u64,
    piece: Piece,
    read_ns: u64,
    passed_ns: u64,
) -> Record {
    let (member, mut fields) = match piece {
        Piece::Line(line) => {
            note_auth(shared, leg, &line);
            ("auth", vec![("line".to_owned(), Native::Str(line))])
        }
        Piece::Message(bytes) => {
            let seen = Seen {
                bytes: &bytes,
                position: at,
                live: None,
                packet: None,
            };
            let Native::Map(fields) = messages::payload(&seen, shared.bodies) else {
                unreachable!("a message's payload is a map")
            };
            if leg == Leg::ToProgram
                && let Ok(h) = crate::transport::wire::parse(&bytes)
                && let Some(d) = h.text(6)
            {
                shared
                    .names
                    .lock()
                    .expect("not poisoned")
                    .entry(conn)
                    .or_insert_with(|| d.to_owned());
            }
            ("message", fields)
        }
    };
    fields.push(("leg".to_owned(), Native::Str(leg.label().to_owned())));
    fields.push(("connection".to_owned(), Native::U64(conn as u64)));
    let mut r = Record::observed_at(
        (DESCRIPTOR.id, DESCRIPTOR.prefix),
        member,
        Kind::Event,
        Native::Map(fields),
        read_ns,
    );
    "read".clone_into(&mut r.stamps[0].role);
    r.stamps.push(Stamp {
        clock: ClockSource::InstrumentArrival,
        value_ns: passed_ns,
        role: "passed".to_owned(),
    });
    r
}

/// Passes one direction on, descriptors with the bytes they came with, and
/// reads it back.
fn pump(from: &UnixStream, to: &UnixStream, conn: usize, leg: Leg, shared: &Shared) {
    let mut reader = Reader::new(leg);
    let mut data = vec![0_u8; 64 << 10];
    let mut space = vec![MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(MOST_FDS))];
    let mut send_space =
        vec![MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(MOST_FDS))];
    loop {
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let got = match recvmsg(
            from,
            &mut [IoSliceMut::new(&mut data)],
            &mut control,
            RecvFlags::CMSG_CLOEXEC,
        ) {
            Ok(got) => got,
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => break,
        };
        let read_ns = timing::monotonic_now_ns();
        let fds: Vec<OwnedFd> = control
            .drain()
            .flat_map(|m| match m {
                RecvAncillaryMessage::ScmRights(f) => f.collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        let n = got.bytes;
        if n == 0 && fds.is_empty() {
            break;
        }
        shared.fds[leg as usize].fetch_add(fds.len() as u64, Ordering::Relaxed);
        let borrowed: Vec<BorrowedFd<'_>> = fds.iter().map(AsFd::as_fd).collect();
        let mut control_out = SendAncillaryBuffer::new(&mut send_space);
        if !borrowed.is_empty() && !control_out.push(SendAncillaryMessage::ScmRights(&borrowed)) {
            shared.lost.lock().expect("not poisoned").push(format!(
                "{} descriptors didn't fit to pass on",
                borrowed.len()
            ));
            break;
        }
        let Ok(mut sent) = sendmsg(
            to,
            &[IoSlice::new(&data[..n])],
            &mut control_out,
            SendFlags::NOSIGNAL,
        ) else {
            break;
        };
        while sent < n {
            match sendmsg(
                to,
                &[IoSlice::new(&data[sent..n])],
                &mut SendAncillaryBuffer::default(),
                SendFlags::NOSIGNAL,
            ) {
                Ok(w) => sent += w,
                Err(rustix::io::Errno::INTR) => {}
                Err(_) => return,
            }
        }
        let passed_ns = timing::monotonic_now_ns();
        drop(borrowed);
        drop(fds);
        let pieces = reader.feed(&data[..n]);
        let mut records = shared.records.lock().expect("not poisoned");
        for (at, piece) in pieces {
            records.push((
                conn,
                leg,
                record_of(shared, conn, leg, at, piece, read_ns, passed_ns),
            ));
        }
    }
    let _ = to.shutdown(Shutdown::Write);
    if let Some(why) = reader.lost {
        shared
            .lost
            .lock()
            .expect("not poisoned")
            .push(format!("connection {conn}, {}: {why}", leg.label()));
    }
}

/// Where a bus listens, from its address: A path or an abstract name.
fn connect(address: &str) -> Result<UnixStream, String> {
    for one in address.split(';') {
        let Some(params) = one.strip_prefix("unix:") else {
            continue;
        };
        for kv in params.split(',') {
            if let Some(path) = kv.strip_prefix("path=") {
                return UnixStream::connect(unescape(path))
                    .map_err(|e| format!("connecting to {path}: {e}"));
            }
            if let Some(name) = kv.strip_prefix("abstract=") {
                use std::os::linux::net::SocketAddrExt;
                let addr =
                    std::os::unix::net::SocketAddr::from_abstract_name(unescape(name).as_bytes())
                        .map_err(|e| e.to_string())?;
                return UnixStream::connect_addr(&addr)
                    .map_err(|e| format!("connecting to @{name}: {e}"));
            }
        }
    }
    Err(format!(
        "`{address}` has no unix path or abstract name the relay can connect to"
    ))
}

/// An address value with its %xx escapes undone.
fn unescape(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(x) = v
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(x);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn address_of(target: &Target) -> Result<(String, &'static str), String> {
    let session = || {
        std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .ok()
            .filter(|a| !a.is_empty())
            .or_else(|| {
                std::env::var("XDG_RUNTIME_DIR")
                    .ok()
                    .map(|d| format!("unix:path={d}/bus"))
            })
    };
    match target {
        Target::Session => Ok((
            session().ok_or("no session bus address")?,
            "DBUS_SESSION_BUS_ADDRESS",
        )),
        Target::System => Ok((
            std::env::var("DBUS_SYSTEM_BUS_ADDRESS")
                .unwrap_or_else(|_| crate::privilege::SYSTEM_BUS.to_owned()),
            "DBUS_SYSTEM_BUS_ADDRESS",
        )),
        Target::Address(a) => Ok((a.clone(), "DBUS_SESSION_BUS_ADDRESS")),
        Target::Accessibility => {
            Err("the relay runs a program on the session or system bus".to_owned())
        }
    }
}

/// A directory only this user can enter, for the relay's socket.
pub(crate) fn socket_dir() -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let base =
        std::env::var("XDG_RUNTIME_DIR").map_or_else(|_| std::env::temp_dir(), PathBuf::from);
    let dir = base.join(format!(
        "dbusdo-relay-{}-{}",
        std::process::id(),
        timing::monotonic_now_ns()
    ));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("making {}: {e}", dir.display()))?;
    Ok(dir)
}

fn accept_loop(listener: &UnixListener, bus_address: &str, shared: &Arc<Shared>) {
    for (conn, program) in listener.incoming().enumerate() {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(program) = program else { continue };
        shared.accepted.fetch_add(1, Ordering::Relaxed);
        let bus = match connect(bus_address) {
            Ok(b) => b,
            Err(why) => {
                shared
                    .lost
                    .lock()
                    .expect("not poisoned")
                    .push(format!("connection {conn}: {why}"));
                continue;
            }
        };
        let (Ok(p2), Ok(b2)) = (program.try_clone(), bus.try_clone()) else {
            continue;
        };
        {
            let mut streams = shared.streams.lock().expect("not poisoned");
            if let (Ok(p), Ok(b)) = (program.try_clone(), bus.try_clone()) {
                streams.push(p);
                streams.push(b);
            }
        }
        let (s1, s2) = (Arc::clone(shared), Arc::clone(shared));
        let up = std::thread::spawn(move || pump(&program, &bus, conn, Leg::ToBus, &s1));
        let down = std::thread::spawn(move || pump(&b2, &p2, conn, Leg::ToProgram, &s2));
        shared
            .threads
            .lock()
            .expect("not poisoned")
            .extend([up, down]);
    }
}

/// How the program ran.
struct Ran {
    pid: Option<u32>,
    status: Option<std::process::ExitStatus>,
    started_ns: u64,
    ended_ns: u64,
    bus_address: String,
}

/// Stops accepting, closes every connection, and waits for the threads.
fn wind_down(
    shared: &Shared,
    socket: &std::path::Path,
    dir: &std::path::Path,
    accepting: JoinHandle<()>,
) {
    shared.stop.store(true, Ordering::SeqCst);
    // Wakes the accepting thread, which then sees it should stop.
    drop(UnixStream::connect(socket));
    let _ = accepting.join();
    for s in shared.streams.lock().expect("not poisoned").iter() {
        let _ = s.shutdown(Shutdown::Both);
    }
    let threads: Vec<_> = std::mem::take(&mut *shared.threads.lock().expect("not poisoned"));
    for t in threads {
        let _ = t.join();
    }
    let _ = std::fs::remove_file(socket);
    let _ = std::fs::remove_dir(dir);
}

/// The records in the order they were read, each message to the bus with
/// the sender the bus would give it, and how many went each way.
fn collect(ctx: &mut Ctx, shared: &Shared) -> (HashMap<usize, String>, [u64; 2]) {
    let names = shared.names.lock().expect("not poisoned").clone();
    let mut records = std::mem::take(&mut *shared.records.lock().expect("not poisoned"));
    records.sort_by_key(|(_, _, r)| r.instrument_arrival_ns);
    let mut counts = [0_u64; 2];
    for (conn, leg, mut r) in records {
        if r.member == "message" {
            counts[leg as usize] += 1;
            // What the bus would write in the sender field, for a lens that
            // pairs a call with its answer.
            if leg == Leg::ToBus
                && let (Some(name), Native::Map(f)) = (names.get(&conn), &mut r.payload)
            {
                f.push(("sender_by_relay".to_owned(), Native::Str(name.clone())));
            }
        }
        ctx.records.push(r);
    }
    (names, counts)
}

/// What the bus saw instead of the program. Measured on Debian 13: The
/// relay and the program it started share the user, the login session and
/// the cgroup, and only the process differs.
fn identity_of(shared: &Shared, ran: &Ran) -> String {
    let me = rustix::process::getuid().as_raw();
    let mut out = format!(
        "The bus saw this relay, process {}{}. The relay started the program, so the two start out with the same user, \
         login session and cgroup: A service that asks the bus who called gets the relay's pid, pidfd and executable, \
         and polkit and the portals, which go by the session, the user and the cgroup, see the program's own. Behind \
         the relay a program is on the bus as uid {me}, whatever user it runs as: One that changes user gets in when \
         its library lets the bus read the socket's credentials, as sd-bus and GLib do, and is refused when it names \
         its own uid, as libdbus does.",
        std::process::id(),
        ran.pid.map_or_else(String::new, |p| format!(
            ", where the program is process {p}"
        ))
    );
    let claimed = shared.claimed.lock().expect("not poisoned");
    let others: Vec<String> = claimed
        .iter()
        .filter(|u| **u != me)
        .map(u32::to_string)
        .collect();
    let rejected = shared.rejected.load(Ordering::Relaxed);
    if rejected > 0 {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                " The bus refused authentication {}{}.",
                if rejected == 1 {
                    "once".to_owned()
                } else {
                    format!("{rejected} times")
                },
                if others.is_empty() {
                    String::new()
                } else {
                    format!(
                        ": The program named uid {}, and the bus compares that with the relay's, {me}",
                        others.join(", ")
                    )
                }
            ),
        );
    }
    out
}

/// The relay's act: What ran, what passed, and what the bus saw instead of
/// the program.
fn act_of(
    ask: &RelayAsk,
    shared: &Shared,
    names: &HashMap<usize, String>,
    counts: [u64; 2],
    ran: &Ran,
) -> (Record, String) {
    let lost = shared.lost.lock().expect("not poisoned").clone();
    let identity = identity_of(shared, ran);
    let count = |n: u64| Native::U64(n);
    let mut act = crate::drive::act::DESCRIPTOR.record(
        "relay",
        Native::Map(vec![
            (
                "program".to_owned(),
                Native::List(ask.program.iter().cloned().map(Native::Str).collect()),
            ),
            (
                "program_pid".to_owned(),
                ran.pid.map_or(Native::Null, |p| count(u64::from(p))),
            ),
            ("relay_pid".to_owned(), count(u64::from(std::process::id()))),
            (
                "exit".to_owned(),
                ran.status
                    .and_then(|s| s.code())
                    .map_or(Native::Null, |c| Native::I64(i64::from(c))),
            ),
            ("bus".to_owned(), Native::Str(ran.bus_address.clone())),
            (
                "connections".to_owned(),
                count(shared.accepted.load(Ordering::Relaxed)),
            ),
            (
                "auth_rejected".to_owned(),
                count(shared.rejected.load(Ordering::Relaxed)),
            ),
            (
                "names".to_owned(),
                Native::List(names.values().cloned().map(Native::Str).collect()),
            ),
            ("messages_to_bus".to_owned(), count(counts[0])),
            ("messages_to_program".to_owned(), count(counts[1])),
            (
                "fds_to_bus".to_owned(),
                count(shared.fds[0].load(Ordering::Relaxed)),
            ),
            (
                "fds_to_program".to_owned(),
                count(shared.fds[1].load(Ordering::Relaxed)),
            ),
            (
                "bodies".to_owned(),
                Native::Str(ask.bodies.label().to_owned()),
            ),
            ("identity".to_owned(), Native::Str(identity.clone())),
            (
                "lost".to_owned(),
                Native::List(lost.into_iter().map(Native::Str).collect()),
            ),
        ]),
    );
    act.stamps = vec![
        Stamp {
            clock: ClockSource::InstrumentArrival,
            value_ns: ran.started_ns,
            role: "started".to_owned(),
        },
        Stamp {
            clock: ClockSource::InstrumentArrival,
            value_ns: ran.ended_ns,
            role: "ended".to_owned(),
        },
    ];
    (act, identity)
}

pub(crate) fn relay(ctx: &mut Ctx, ask: &RelayAsk, quiet: bool) -> Result<(), String> {
    let (bus_address, variable) = address_of(&ctx.target)?;
    // Fail here, before the program starts, when the bus can't be reached.
    drop(connect(&bus_address)?);
    let (program, args) = ask
        .program
        .split_first()
        .ok_or("`relay` needs a program to run")?;
    let dir = socket_dir()?;
    let socket = dir.join("bus");
    let listener = UnixListener::bind(&socket)
        .map_err(|e| format!("listening on {}: {e}", socket.display()))?;
    let shared = Arc::new(Shared {
        bodies: ask.bodies,
        records: Mutex::new(Vec::new()),
        names: Mutex::new(HashMap::new()),
        fds: [AtomicU64::new(0), AtomicU64::new(0)],
        lost: Mutex::new(Vec::new()),
        streams: Mutex::new(Vec::new()),
        threads: Mutex::new(Vec::new()),
        stop: AtomicBool::new(false),
        accepted: AtomicU64::new(0),
        claimed: Mutex::new(Vec::new()),
        rejected: AtomicU64::new(0),
    });
    let accepting = {
        let shared = Arc::clone(&shared);
        let bus_address = bus_address.clone();
        std::thread::spawn(move || accept_loop(&listener, &bus_address, &shared))
    };
    let started_ns = timing::monotonic_now_ns();
    let child = std::process::Command::new(program)
        .args(args)
        .env(variable, format!("unix:path={}", socket.display()))
        .spawn()
        .and_then(|mut child| {
            let pid = child.id();
            child.wait().map(|s| (pid, s))
        });
    let ran = Ran {
        pid: child.as_ref().ok().map(|(p, _)| *p),
        status: child.as_ref().ok().map(|(_, s)| *s),
        started_ns,
        ended_ns: timing::monotonic_now_ns(),
        bus_address,
    };
    wind_down(&shared, &socket, &dir, accepting);
    let (names, counts) = collect(ctx, &shared);
    let (act, identity) = act_of(ask, &shared, &names, counts, &ran);
    ctx.records.push(act);
    if !quiet {
        eprintln!(
            "Relayed {} messages to the bus and {} back, on {} connections, {} descriptors passed. {identity}",
            counts[0],
            counts[1],
            shared.accepted.load(Ordering::Relaxed),
            shared.fds[0].load(Ordering::Relaxed) + shared.fds[1].load(Ordering::Relaxed)
        );
        for l in shared.lost.lock().expect("not poisoned").iter() {
            eprintln!("Not read back: {l}. Its bytes were still passed on.");
        }
    }
    match child {
        Err(e) => Err(format!("starting {program}: {e}")),
        Ok((_, s)) if !s.success() => Err(format!("{program} ended with {s}")),
        Ok(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message as a client sends it; `text` makes each one different.
    fn message(text: &str) -> Vec<u8> {
        zbus::Message::method_call("/o", "M")
            .destination("a.b")
            .build(&(text, 7_u32))
            .expect("built")
            .data()
            .bytes()
            .to_vec()
    }

    #[test]
    fn a_client_stream_reads_back_into_its_lines_and_messages_however_it_is_cut() {
        let (a, b) = (message("one"), message("second"));
        let mut stream = b"\0AUTH EXTERNAL 31303030\r\nNEGOTIATE_UNIX_FD\r\nBEGIN\r\n".to_vec();
        let messages_at = stream.len();
        stream.extend_from_slice(&a);
        stream.extend_from_slice(&b);
        for cut in [
            1,
            7,
            16,
            23,
            messages_at + 3,
            messages_at + a.len() - 1,
            stream.len(),
        ] {
            let mut r = Reader::new(Leg::ToBus);
            let mut pieces = r.feed(&stream[..cut]);
            pieces.extend(r.feed(&stream[cut..]));
            let lines: Vec<&str> = pieces
                .iter()
                .filter_map(|(_, p)| {
                    if let Piece::Line(l) = p {
                        Some(l.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(
                lines,
                [
                    "(nul)",
                    "AUTH EXTERNAL 31303030",
                    "NEGOTIATE_UNIX_FD",
                    "BEGIN"
                ],
                "cut at {cut}"
            );
            let found: Vec<(u64, &Vec<u8>)> = pieces
                .iter()
                .filter_map(|(at, p)| {
                    if let Piece::Message(m) = p {
                        Some((*at, m))
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(
                found,
                [
                    (messages_at as u64, &a),
                    ((messages_at + a.len()) as u64, &b)
                ],
                "cut at {cut}"
            );
            assert!(r.lost.is_none());
        }
    }

    #[test]
    fn the_bus_side_turns_from_lines_to_messages_without_being_told() {
        let m = message("three");
        let mut stream = b"OK 0123456789abcdef0123456789abcdef\r\nAGREE_UNIX_FD\r\n".to_vec();
        stream.extend_from_slice(&m);
        let mut r = Reader::new(Leg::ToProgram);
        let pieces = r.feed(&stream);
        assert_eq!(pieces.len(), 3);
        assert!(matches!(&pieces[2].1, Piece::Message(got) if *got == m));
    }

    #[test]
    fn a_stream_that_isnt_dbus_stops_being_read_and_says_why() {
        let mut r = Reader::new(Leg::ToBus);
        r.feed(b"BEGIN\r\n");
        assert!(r.feed(&[b'x'; 32]).is_empty());
        assert!(
            r.lost
                .as_deref()
                .is_some_and(|w| w.contains("no byte order")),
            "{:?}",
            r.lost
        );
    }

    #[test]
    fn the_uid_a_client_names_is_read_and_a_refusal_counted() {
        let shared = Shared {
            bodies: Bodies::Length,
            records: Mutex::new(Vec::new()),
            names: Mutex::new(HashMap::new()),
            fds: [AtomicU64::new(0), AtomicU64::new(0)],
            lost: Mutex::new(Vec::new()),
            streams: Mutex::new(Vec::new()),
            threads: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            accepted: AtomicU64::new(0),
            claimed: Mutex::new(Vec::new()),
            rejected: AtomicU64::new(0),
        };
        note_auth(&shared, Leg::ToBus, "AUTH EXTERNAL 30");
        note_auth(&shared, Leg::ToBus, "AUTH EXTERNAL 31303030");
        note_auth(&shared, Leg::ToBus, "AUTH EXTERNAL");
        note_auth(&shared, Leg::ToProgram, "REJECTED EXTERNAL");
        assert_eq!(*shared.claimed.lock().expect("not poisoned"), [0, 1000]);
        assert_eq!(shared.rejected.load(Ordering::Relaxed), 1);
    }
}
