//! `dbuskeep run`: The monitor, the history and the readers.
//!
//! Three kinds of thread share one state: The monitor's reader hands each
//! message to the keeper thread, which adds it to the history, lets the
//! oldest go and hands it to every reader; and a thread for each reader
//! writes to that reader's socket. A reader that falls behind is cut off
//! with an end that says so, so no reader can make the others or the bus
//! wait.

use std::collections::{BTreeMap, VecDeque};
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::fault::Fault;
use crate::keep::{Answer, Request, may_ask, own_dir, request, socket_name};
use crate::listen::rule::{Reading, Rule, Seen};
use crate::mechanism::messages::{self, Bodies};
use crate::record::Native;
use crate::timing;
use crate::transport::bus::{Bus, Target};
use crate::transport::helper::{self, Ending, Hello, Owners, Service};
use crate::transport::monitor::{self, Stop, Taken};

/// What the service was asked to keep.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    pub target: Target,
    pub window: Duration,
    pub held_cap_bytes: u64,
    pub accept_known_flaw: bool,
    /// A socket path in place of the one named by the bus's id, for tests.
    pub socket: Option<PathBuf>,
}

/// The messages a reader's queue holds before it's cut off.
const READER_QUEUE: usize = 100_000;

/// One message kept.
#[derive(Clone)]
struct Item {
    arrival_ns: u64,
    position: u64,
    bytes: Arc<Vec<u8>>,
    /// A well-known name's new owner, empty when released, when this is the
    /// bus's `NameOwnerChanged` for one.
    change: Option<(String, String)>,
}

/// A reader's rules, applied as its bus applies a monitor's, with who owned
/// each name as of the message being tested.
struct Filter {
    rules: Vec<Rule>,
    args: usize,
    owners: BTreeMap<String, String>,
    /// The names whose last change gave them an owner when they had none:
    /// dbus-daemon sends the `NameAcquired` for such a name before it
    /// records the owner, so that signal isn't to the name there.
    from_nobody: std::collections::BTreeSet<String>,
}

impl Filter {
    fn new(rules: Vec<Rule>, owners: BTreeMap<String, String>) -> Self {
        let args = rules.iter().map(Rule::args_needed).max().unwrap_or(0);
        Self {
            rules,
            args,
            owners,
            from_nobody: std::collections::BTreeSet::new(),
        }
    }

    fn change(&mut self, change: &(String, String)) {
        if !change.1.is_empty() && !self.owners.contains_key(&change.0) {
            self.from_nobody.insert(change.0.clone());
        } else {
            self.from_nobody.remove(&change.0);
        }
        apply(&mut self.owners, change);
    }

    /// Whether any rule takes `item`, with the owners as the message
    /// passed; then the owner change it carries, if any, is applied. Every
    /// message is passed through here in order, taken or not.
    fn passes(&mut self, item: &Item) -> bool {
        let daemon = self
            .rules
            .first()
            .is_some_and(|r| r.reading() == Reading::DbusDaemon);
        let taken = Seen::of(&item.bytes, self.args.max(usize::from(daemon))).is_some_and(|seen| {
            let unrecorded = daemon
                .then(|| acquired_name(&seen))
                .flatten()
                .filter(|n| self.from_nobody.contains(*n))
                .map(str::to_owned);
            let owners = &self.owners;
            let owner = |name: &str| {
                if unrecorded.as_deref() == Some(name) {
                    return None;
                }
                owners.get(name).cloned()
            };
            self.rules.iter().any(|r| r.takes(&seen, &owner))
        });
        if let Some(c) = &item.change {
            self.change(c);
        }
        taken
    }
}

/// The name a `NameAcquired` from the bus announces.
fn acquired_name(seen: &Seen) -> Option<&str> {
    (seen.kind == 4
        && seen.sender.as_deref() == Some(crate::lens::traffic::BUS)
        && seen.member.as_deref() == Some("NameAcquired"))
    .then(|| seen.args.first().and_then(|a| a.text.as_deref()))
    .flatten()
}

struct Reader {
    id: u64,
    to: SyncSender<Item>,
    /// Its rules, or none for everything.
    filter: Option<Filter>,
    /// Bytes queued for it and not yet written, and the most it may have.
    queued: Arc<AtomicU64>,
    budget: u64,
}

/// A reader's budget when it names none: The recorder's default.
const DEFAULT_BUDGET: u64 = 16 * 1024 * 1024;

/// The most the service queues for one reader, whatever the reader asks:
/// A reader chooses its budget, and the system's service holds it in root's
/// memory, once for each reader.
const MAX_BUDGET: u64 = 256 * 1024 * 1024;

/// A reader as registered: What it gets from the history, the owners as of
/// its first message, and its queue for the rest with the bytes in it.
struct Registered {
    id: u64,
    history: Vec<Item>,
    owners: BTreeMap<String, String>,
    queue: Receiver<Item>,
    queued: Arc<AtomicU64>,
}

struct State {
    history: VecDeque<Item>,
    held_bytes: u64,
    /// Who owned each well-known name as of the oldest message kept.
    owners_at_oldest: BTreeMap<String, String>,
    readers: Vec<Reader>,
    next_reader: u64,
    /// Why each reader cut off was cut off.
    /// Why each reader cut off was cut off, and the bytes queued for it then.
    cut_off: BTreeMap<u64, (String, u64)>,
    messages_read: u64,
    aged_out: u64,
    stopping: bool,
}

/// What every reader is told of the service.
struct Info {
    hello: Hello,
    bus_id: String,
    target: String,
    window: Duration,
    own_uid: u32,
    /// How the bus reads a rule's text, which a reader's rules are read as.
    reading: Reading,
}

fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// The bus's `NameOwnerChanged` for a well-known name: The name and its new
/// owner.
fn change_of(taken: &Taken) -> Option<(String, String)> {
    let h = crate::transport::wire::parse(taken.data()).ok()?;
    if h.kind != 4
        || h.text(7) != Some(crate::lens::traffic::BUS)
        || h.text(3) != Some("NameOwnerChanged")
    {
        return None;
    }
    let record = messages::record_of(taken, Bodies::Length, None);
    let (name, _, new) = crate::lens::traffic::owner_change(&record.payload)?;
    (!name.starts_with(':')).then_some((name, new))
}

fn apply(owners: &mut BTreeMap<String, String>, change: &(String, String)) {
    if change.1.is_empty() {
        owners.remove(&change.0);
    } else {
        owners.insert(change.0.clone(), change.1.clone());
    }
}

impl State {
    fn age(&mut self, now_ns: u64, window: Duration, cap: u64) {
        let oldest = now_ns.saturating_sub(nanos(window));
        while self
            .history
            .front()
            .is_some_and(|i| i.arrival_ns < oldest || self.held_bytes > cap)
        {
            let item = self.history.pop_front().expect("a front");
            self.held_bytes = self.held_bytes.saturating_sub(item.bytes.len() as u64);
            if let Some(c) = &item.change {
                apply(&mut self.owners_at_oldest, c);
            }
            self.aged_out += 1;
        }
    }

    fn take(&mut self, item: Item) {
        self.messages_read += 1;
        self.held_bytes += item.bytes.len() as u64;
        let mut cut = Vec::new();
        let size = item.bytes.len() as u64;
        for r in &mut self.readers {
            if let Some(f) = &mut r.filter
                && !f.passes(&item)
            {
                continue;
            }
            let queued = r.queued.load(Ordering::Acquire);
            if queued + size > r.budget {
                cut.push((
                    r.id,
                    format!(
                        "more than its budget of {} bytes waited to be written to it: The reader fell behind",
                        r.budget
                    ),
                    queued,
                ));
                continue;
            }
            match r.to.try_send(item.clone()) {
                Ok(()) => {
                    r.queued.fetch_add(size, Ordering::AcqRel);
                }
                Err(TrySendError::Full(_)) => cut.push((
                    r.id,
                    format!("its queue of {READER_QUEUE} messages filled: The reader fell behind"),
                    queued,
                )),
                Err(TrySendError::Disconnected(_)) => {
                    cut.push((r.id, "it went away".to_owned(), queued));
                }
            }
        }
        for (id, why, queued) in cut {
            self.readers.retain(|r| r.id != id);
            self.cut_off.insert(id, (why, queued));
        }
        self.history.push_back(item);
    }

    /// A new reader from `from_ns`, taking what its rules take, or
    /// everything: What it gets from the history, who owned each name as of
    /// the first of that, and its queue for the rest.
    fn register(&mut self, from_ns: u64, budget: u64, rules: Option<Vec<Rule>>) -> Registered {
        let mut filter = rules.map(|r| Filter::new(r, self.owners_at_oldest.clone()));
        let mut owners = self.owners_at_oldest.clone();
        let mut first: Option<BTreeMap<String, String>> = None;
        let mut sent = Vec::new();
        for item in &self.history {
            if item.arrival_ns < from_ns {
                if let Some(f) = &mut filter
                    && let Some(c) = &item.change
                {
                    f.change(c);
                }
            } else {
                let before = owners.clone();
                let take = filter.as_mut().is_none_or(|f| f.passes(item));
                if take {
                    first.get_or_insert(before);
                    sent.push(item.clone());
                }
            }
            if let Some(c) = &item.change {
                apply(&mut owners, c);
            }
        }
        // Who owned each name as of the first message sent; with none sent
        // yet, as of now, which is when the live ones begin.
        let owners = first.unwrap_or(owners);
        let (to, from) = std::sync::mpsc::sync_channel(READER_QUEUE);
        let id = self.next_reader;
        self.next_reader += 1;
        let queued = Arc::new(AtomicU64::new(0));
        self.readers.push(Reader {
            id,
            to,
            filter,
            queued: Arc::clone(&queued),
            budget,
        });
        Registered {
            id,
            history: sent,
            owners,
            queue: from,
            queued,
        }
    }

    fn status(&self, info: &Info) -> serde_json::Value {
        serde_json::json!({
            "program": "dbuskeep",
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "bus": info.target,
            "bus_id": info.bus_id,
            "window_ms": u64::try_from(info.window.as_millis()).unwrap_or(u64::MAX),
            "held_messages": self.history.len(),
            "held_bytes": self.held_bytes,
            "oldest_ns": self.history.front().map(|i| i.arrival_ns),
            "messages_read": self.messages_read,
            "aged_out": self.aged_out,
            "readers": self.readers.len(),
            "listening_since_ns": info.hello.service.as_ref().map(|s| s.listening_since_ns),
            "monitor": info.hello.unique_name,
        })
    }
}

/// The keeper thread: Each message into the history and to the readers.
fn keep(from: &Receiver<Taken>, held: &AtomicU64, state: &Mutex<State>, settings: &Settings) {
    loop {
        let got = from.recv_timeout(Duration::from_millis(500));
        let now = timing::monotonic_now_ns();
        let mut st = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match got {
            Ok(taken) => {
                let size = taken.bytes;
                let item = Item {
                    arrival_ns: taken.arrival_ns,
                    position: taken.position,
                    change: change_of(&taken),
                    bytes: Arc::new(taken.data().to_vec()),
                };
                drop(taken);
                held.fetch_sub(size, Ordering::AcqRel);
                st.take(item);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                st.stopping = true;
                st.readers.clear();
                return;
            }
        }
        st.age(now, settings.window, settings.held_cap_bytes);
    }
}

fn answer(stream: &mut UnixStream, a: &Answer) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(a).map_err(std::io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)
}

/// Says why a connection isn't taken, and nothing more.
fn refuse(stream: &mut UnixStream, why: String) {
    let _ = answer(
        stream,
        &Answer {
            refused: Some(why),
            ..Answer::default()
        },
    );
}

/// One reader, from its first line to its last.
fn serve(mut stream: UnixStream, state: &Mutex<State>, info: &Info) {
    let creds = rustix::net::sockopt::socket_peercred(&stream);
    let allowed = match &creds {
        Ok(c) => may_ask(
            c.uid.as_raw(),
            u32::try_from(c.pid.as_raw_nonzero().get()).unwrap_or(0),
            info.own_uid,
        ),
        Err(e) => Err(format!("the reader's credentials couldn't be read: {e}")),
    };
    if let Err(why) = allowed {
        let _ = answer(
            &mut stream,
            &Answer {
                refused: Some(why),
                ..Answer::default()
            },
        );
        return;
    }
    let (line, lines) = match request::read_request(&stream) {
        Ok(read) => read,
        Err(why) => {
            let _ = answer(
                &mut stream,
                &Answer {
                    refused: Some(why),
                    ..Answer::default()
                },
            );
            return;
        }
    };
    let request: Request = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(e) => {
            let _ = answer(
                &mut stream,
                &Answer {
                    refused: Some(format!("the request isn't one this service reads: {e}")),
                    ..Answer::default()
                },
            );
            return;
        }
    };
    match request.ask.as_str() {
        "status" => {
            let status = state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .status(info);
            let _ = answer(
                &mut stream,
                &Answer {
                    ok: true,
                    status: Some(status),
                    ..Answer::default()
                },
            );
        }
        "follow" => match reader_rules(&request, info) {
            Ok(rules) => follow(
                stream,
                lines,
                state,
                info,
                request.from_ns,
                request
                    .budget_bytes
                    .unwrap_or(DEFAULT_BUDGET)
                    .min(MAX_BUDGET),
                rules,
            ),
            Err(why) => {
                let _ = answer(
                    &mut stream,
                    &Answer {
                        refused: Some(why),
                        ..Answer::default()
                    },
                );
            }
        },
        other => {
            let _ = answer(
                &mut stream,
                &Answer {
                    refused: Some(format!(
                        "`{other}` isn't something this service answers: follow or status"
                    )),
                    ..Answer::default()
                },
            );
        }
    }
}

/// A reader's rules, read as its bus reads them or as the specification
/// does when it asks; none for everything. A rule that can't be read refuses
/// the reader.
fn reader_rules(request: &Request, info: &Info) -> Result<Option<Vec<Rule>>, String> {
    let reading = match request.reading.as_deref() {
        None => info.reading,
        Some("specification") => Reading::Specification,
        Some(other) => {
            return Err(format!(
                "`reading: {other}` isn't one this service knows: specification, or none for the bus's"
            ));
        }
    };
    request
        .rules
        .as_ref()
        .map(|r| r.iter().map(|t| Rule::parse(t, reading)).collect())
        .transpose()
}

fn follow(
    mut stream: UnixStream,
    mut lines: std::io::BufReader<UnixStream>,
    state: &Mutex<State>,
    info: &Info,
    from_ns: Option<u64>,
    budget: u64,
    rules: Option<Vec<Rule>>,
) {
    let started_ns = timing::monotonic_now_ns();
    let from = from_ns.unwrap_or(started_ns);
    let Registered {
        id,
        history,
        owners,
        queue,
        queued,
    } = {
        let mut st = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if st.stopping {
            let _ = answer(
                &mut stream,
                &Answer {
                    refused: Some("the service is stopping".to_owned()),
                    ..Answer::default()
                },
            );
            return;
        }
        st.register(from, budget, rules)
    };
    // The reader closing its side is how it says it's done.
    let closed = Arc::new(AtomicBool::new(false));
    let seen_close = Arc::clone(&closed);
    std::thread::spawn(move || {
        let mut rest = Vec::new();
        let _ = std::io::Read::read_to_end(&mut lines, &mut rest);
        seen_close.store(true, Ordering::Release);
    });
    let mut out = std::io::BufWriter::new(&stream);
    let mut sent = Sent::default();
    let opened = open_reader(&mut out, info, &history, owners, from, &mut sent).is_ok();
    let _ = out.flush();
    let end = if opened {
        live(&mut out, &queue, &queued, &closed, state, id, &mut sent)
    } else {
        None
    };
    let (sent, bytes) = (sent.messages, sent.bytes);
    if let Some((ended, detail, held)) = end {
        let _ = helper::write_end(
            &mut out,
            &Ending {
                ended: ended.to_owned(),
                detail,
                messages: sent,
                bytes,
                // What waited for this reader when it was cut off, as the
                // helper's end gives what waited when it let go.
                high_water_bytes: held,
                started_ns,
                ended_ns: timing::monotonic_now_ns(),
            },
        );
    }
    let _ = out.flush();
    drop(out);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    let mut st = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    st.readers.retain(|r| r.id != id);
    st.cut_off.remove(&id);
}

/// What a reader has been sent.
#[derive(Default)]
struct Sent {
    messages: u64,
    bytes: u64,
}

/// The first line, the hello, the owners and the history.
fn open_reader(
    out: &mut std::io::BufWriter<&UnixStream>,
    info: &Info,
    history: &[Item],
    owners: BTreeMap<String, String>,
    from: u64,
    sent: &mut Sent,
) -> std::io::Result<()> {
    let as_of = history.first().map_or(from, |i| i.arrival_ns);
    answer(
        &mut out.get_ref().try_clone()?,
        &Answer {
            ok: true,
            ..Answer::default()
        },
    )?;
    helper::write_hello(out, &info.hello)?;
    helper::write_owners(
        out,
        &Owners {
            as_of_ns: as_of,
            names: owners.into_iter().collect(),
            history_messages: history.len() as u64,
            basis: "The service's snapshot when it began, with the bus's owner changes since, to the first message \
                    sent"
                .to_owned(),
        },
    )?;
    for item in history {
        helper::write_message(out, item.arrival_ns, item.position, &item.bytes)?;
        sent.messages += 1;
        sent.bytes += item.bytes.len() as u64;
    }
    Ok(())
}

/// The live messages, until the reader closes, a write fails, or the
/// service stops or cuts the reader off: Then the end to tell it.
fn live(
    out: &mut std::io::BufWriter<&UnixStream>,
    queue: &Receiver<Item>,
    queued: &AtomicU64,
    closed: &AtomicBool,
    state: &Mutex<State>,
    id: u64,
    sent: &mut Sent,
) -> Option<(&'static str, String, u64)> {
    loop {
        match queue.recv_timeout(Duration::from_millis(200)) {
            Ok(item) => {
                let size = item.bytes.len() as u64;
                let written =
                    helper::write_message(out, item.arrival_ns, item.position, &item.bytes);
                queued.fetch_sub(size, Ordering::AcqRel);
                if written.is_err() {
                    return None;
                }
                sent.messages += 1;
                sent.bytes += item.bytes.len() as u64;
            }
            Err(RecvTimeoutError::Timeout) => {
                if out.flush().is_err() || closed.load(Ordering::Acquire) {
                    return None;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let st = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                return Some(match st.cut_off.get(&id) {
                    Some((why, queued)) => (
                        "detached",
                        format!("The service cut this reader off: {why}"),
                        *queued,
                    ),
                    None => ("stopped", "The service stopped".to_owned(), 0),
                });
            }
        }
    }
}

/// Binds the socket in a directory only its owner may enter, for a user's
/// service, or one everyone may, for the system service, which checks each
/// reader itself.
///
/// `--socket` can name any path, so what's changed there is kept to what the
/// service made. The mode of a directory is set only when the service created
/// it or it's the service's own (`own_dir`), never on a directory the user
/// named that was already there, since that could be `/tmp` or a shared one.
/// A directory some other user owns is refused, since that user could
/// replace the socket. An existing path is removed only when it's a socket of
/// this user's that nobody answers on, and never a file of any other kind.
pub(crate) fn bind(path: &Path) -> Result<UnixListener, Fault> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    let dir = path
        .parent()
        .ok_or_else(|| Fault::failed("the socket has no directory"))?;
    let me = rustix::process::geteuid();
    let system = me.is_root();
    let created = !dir.exists();
    std::fs::create_dir_all(dir)
        .map_err(|e| Fault::failed(format!("making {}: {e}", dir.display())))?;
    if created || own_dir().as_deref() == Some(dir) {
        let _ = std::fs::set_permissions(
            dir,
            std::fs::Permissions::from_mode(if system { 0o755 } else { 0o700 }),
        );
    }
    let owner = std::fs::metadata(dir)
        .map_err(|e| Fault::failed(format!("looking at {}: {e}", dir.display())))?
        .uid();
    if owner != me.as_raw() {
        return Err(Fault::refused(format!(
            "{} belongs to user {owner}, who could replace the socket in it; give a directory of your own",
            dir.display()
        )));
    }
    if let Ok(found) = std::fs::symlink_metadata(path) {
        if !found.file_type().is_socket() {
            return Err(Fault::refused(format!(
                "{} exists and isn't a socket, so it isn't replaced",
                path.display()
            )));
        }
        if found.uid() != me.as_raw() {
            return Err(Fault::refused(format!(
                "{} is a socket of user {}, so it isn't replaced",
                path.display(),
                found.uid()
            )));
        }
        if UnixStream::connect(path).is_ok() {
            return Err(Fault::refused(format!(
                "another service already answers at {}",
                path.display()
            )));
        }
        std::fs::remove_file(path).map_err(|e| {
            Fault::failed(format!("removing the old socket {}: {e}", path.display()))
        })?;
    }
    let listener = UnixListener::bind(path)
        .map_err(|e| Fault::failed(format!("binding {}: {e}", path.display())))?;
    let _ = std::fs::set_permissions(
        path,
        std::fs::Permissions::from_mode(if system { 0o666 } else { 0o600 }),
    );
    Ok(listener)
}

/// The owners of the bus's well-known names, from its names records.
fn owners_of(records: &[crate::record::Record]) -> BTreeMap<String, String> {
    records
        .iter()
        .filter(|r| r.mechanism_id == "bus-names" && r.member == "name")
        .filter_map(|r| {
            let name = r.field("name").and_then(Native::as_str)?.to_owned();
            let owner = r
                .field("owner")?
                .get("value")
                .and_then(Native::as_str)?
                .to_owned();
            Some((name, owner))
        })
        .collect()
}

/// Runs the service until SIGINT or SIGTERM. Says on standard output where
/// it answers once it does.
/// What the service learns of the bus before it listens: Its id, the
/// bus program's command line for the budget, and the snapshot connection,
/// once a system bus with the flaw of BUS-003 has been refused.
async fn look(settings: &Settings) -> Result<Looked, Fault> {
    let snapshot = Bus::connect(settings.target.clone()).await?;
    let bus_id = snapshot.id().await?;
    let identity = crate::mechanism::identity::observe(&snapshot).await;
    let cmdline: Option<Vec<String>> = identity
        .iter()
        .find(|r| r.member == "driver_process")
        .and_then(|r| r.field("cmdline"))
        .and_then(Native::as_list)
        .map(|a| {
            a.iter()
                .filter_map(Native::as_str)
                .map(str::to_owned)
                .collect()
        });
    let mut capture = crate::listen::header("dbuskeep", timing::Stamp::instrument_now("started"));
    capture.records.extend(identity.clone());
    let facts = crate::lens::bus::read(&capture);
    let reading = match facts.implementation {
        crate::lens::bus::Implementation::Daemon => Reading::DbusDaemon,
        // A dbus-broker whose version can't be read is taken as 37's.
        crate::lens::bus::Implementation::Broker
            if facts
                .version
                .as_deref()
                .is_some_and(|v| crate::lens::bus::version_numbers(v) < vec![37]) =>
        {
            Reading::DbusBrokerBefore37
        }
        crate::lens::bus::Implementation::Broker => Reading::DbusBroker,
        _ => Reading::Specification,
    };
    if settings.target == Target::System && !settings.accept_known_flaw {
        let (facts, _) = crate::lens::health::of(&capture);
        if let Some(version) = crate::lens::findings::known_flaw(&facts) {
            return Err(Fault::refused(format!(
                "this system bus is dbus-daemon {version}, with the monitoring flaw fixed in 1.16.4 (finding BUS-003). \
                 Give --accept-known-flaw to go on"
            )));
        }
        if crate::lens::findings::daemon_version_unread(&facts) {
            return Err(Fault::refused(
                "this system bus is a dbus-daemon whose version couldn't be read, and before 1.16.4 it has a monitoring \
                 flaw (finding BUS-003). A daemon not restarted since an upgrade runs the old program. Restart the \
                 bus, or give --accept-known-flaw to go on",
            ));
        }
    }
    Ok((snapshot, bus_id, cmdline, reading))
}

/// What the service learns of its bus before it listens: A connection for
/// the snapshot, the bus's id and command line, and how it reads a rule.
type Looked = (Bus, String, Option<Vec<String>>, Reading);

pub(crate) async fn run(settings: Settings) -> Result<(), Fault> {
    let (snapshot, bus_id, cmdline, reading) = look(&settings).await?;
    let names = crate::mechanism::names::observe(&snapshot).await;
    let monitor_bus = Bus::connect(settings.target.clone()).await?;
    drop(snapshot);
    let path = match &settings.socket {
        Some(p) => p.clone(),
        None => own_dir()
            .ok_or_else(|| {
                Fault::not_available(
                    "there's no runtime directory for the socket: XDG_RUNTIME_DIR isn't set",
                )
            })?
            .join(socket_name(&bus_id)),
    };
    let listener = bind(&path)?;
    let budget = monitor::budget(cmdline.as_deref(), None);
    let state = Arc::new(Mutex::new(State {
        history: VecDeque::new(),
        held_bytes: 0,
        owners_at_oldest: owners_of(&names),
        readers: Vec::new(),
        next_reader: 0,
        cut_off: BTreeMap::new(),
        messages_read: 0,
        aged_out: 0,
        stopping: false,
    }));
    let unique_name = monitor_bus.unique_name();
    let (to, from) = std::sync::mpsc::channel::<Taken>();
    let held = Arc::new(AtomicU64::new(0));
    let keeper = {
        let (state, held, settings) = (Arc::clone(&state), Arc::clone(&held), settings.clone());
        std::thread::spawn(move || keep(&from, &held, &state, &settings))
    };
    // Readers are answered, and the service says it's ready, only once the
    // bus has made it a monitor: Until then nothing is kept, and a reader
    // answered earlier would be told the history starts before it does. A
    // reader that connects meanwhile waits in the socket's backlog.
    let attached = {
        let (state, budget, path, bus_id, settings) = (
            Arc::clone(&state),
            budget.clone(),
            path.clone(),
            bus_id.clone(),
            settings.clone(),
        );
        move |listening_since_ns: u64| {
            let info = Arc::new(Info {
                hello: Hello {
                    unique_name,
                    rules: Vec::new(),
                    budget_bytes: budget.bytes,
                    budget_basis: budget.basis.clone(),
                    pid: std::process::id(),
                    privileged: rustix::process::geteuid().is_root(),
                    service: Some(Service {
                        program: "dbuskeep".to_owned(),
                        version: env!("CARGO_PKG_VERSION").to_owned(),
                        socket: path.display().to_string(),
                        window_ms: u64::try_from(settings.window.as_millis()).unwrap_or(u64::MAX),
                        held_cap_bytes: settings.held_cap_bytes,
                        listening_since_ns,
                    }),
                },
                bus_id: bus_id.clone(),
                target: settings.target.label(),
                window: settings.window,
                own_uid: rustix::process::geteuid().as_raw(),
                reading,
            });
            std::thread::spawn(move || {
                request::accept_within(
                    &listener,
                    (request::MAX_CONNECTIONS, request::MAX_PER_USER),
                    refuse,
                    move |stream| serve(stream, &state, &info),
                );
            });
            println!(
                "dbuskeep: keeping {} of bus {bus_id} ({}), answering at {}",
                crate::lens::calls::span(nanos(settings.window)),
                settings.target.label(),
                path.display()
            );
            let _ = std::io::stdout().flush();
        }
    };
    let stop = async {
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => Stop::Interrupt,
            Some(()) = async { match term.as_mut() { Some(t) => t.recv().await, None => std::future::pending().await } } => Stop::Interrupt,
        }
    };
    let ended =
        monitor::listen_announcing(monitor_bus, Vec::new(), &budget, &to, &held, stop, attached)
            .await;
    drop(to);
    let _ = keeper.join();
    let _ = std::fs::remove_file(&path);
    ended.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lamco-dbus-bind-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a directory");
        dir
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o7777
    }

    #[test]
    fn a_socket_in_a_directory_that_was_there_leaves_its_mode_alone() {
        let dir = scratch("mode");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o1755)).expect("mode");
        let listener = bind(&dir.join("k.sock")).expect("bound");
        assert_eq!(
            mode(&dir),
            0o1755,
            "a shared directory keeps its mode and its sticky bit"
        );
        drop(listener);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_directory_the_service_makes_is_made_private() {
        let dir = scratch("made");
        let inner = dir.join("new");
        let listener = bind(&inner.join("k.sock")).expect("bound");
        let want = if rustix::process::geteuid().is_root() {
            0o755
        } else {
            0o700
        };
        assert_eq!(mode(&inner), want);
        drop(listener);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_at_the_path_is_not_deleted() {
        let dir = scratch("file");
        let path = dir.join("k.sock");
        std::fs::write(&path, "precious").expect("a file");
        let refused = bind(&path).expect_err("refused");
        assert!(
            refused.message.contains("isn't a socket"),
            "{}",
            refused.message
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("still there"),
            "precious"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_socket_is_replaced_and_a_live_one_is_not() {
        let dir = scratch("stale");
        let path = dir.join("k.sock");
        let live = bind(&path).expect("bound");
        let refused = bind(&path).expect_err("another answers");
        assert!(
            refused.message.contains("already answers"),
            "{}",
            refused.message
        );
        // The listener's socket file stays when it's dropped: Stale now.
        drop(live);
        assert!(path.exists());
        drop(bind(&path).expect("a stale socket is replaced"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_directory_of_another_user_is_refused_and_not_changed() {
        if rustix::process::geteuid().is_root() {
            return;
        }
        // /usr belongs to root, and a user can't change it either way.
        let before = mode(Path::new("/usr"));
        let refused = bind(Path::new("/usr/lamco-dbus-tools-test.sock")).expect_err("refused");
        assert!(
            refused.message.contains("belongs to user 0"),
            "{}",
            refused.message
        );
        assert_eq!(mode(Path::new("/usr")), before);
    }
}
