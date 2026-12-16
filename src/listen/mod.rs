//! A recording: A snapshot of who owns what, taken on one connection, then a
//! monitor on another, with a writer that may fall behind without ever
//! making the reader wait.

pub(crate) mod ring;
pub(crate) mod rule;
mod via_helper;
mod via_keep;
mod writer;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::capture::{CAPTURE_SCHEMA_VERSION, Capture, InstrumentCost, OutcomeStatus};
use crate::capture_stream::{Asked, ClosedBy, Ended, Opened, StreamWriter};
use crate::fault::Fault;
use crate::mechanism::messages::{self, Bodies};
use crate::mechanism::{Descriptor, identity, instrument, names};
use crate::record::{Native, Record};
use crate::timing::{self, ClockIdentity, MeasuredDuration, Stamp};
use crate::transport::bus::{Bus, Target};
use crate::transport::monitor::{self, End, QUEUE, Stop, Taken};
use ring::{Ring, RingAsk};
use writer::{Shared, Sink, Written};

impl Form {
    /// The most messages a recording of this form keeps unless told: What
    /// fits in memory for the forms that hold their records, measured at
    /// about 3.7 KiB a record at its peak in a document and 0.9 KiB in a ring
    /// (docs/measurements/stage-2), and no cap
    /// where the records go out as they come.
    pub(crate) fn default_cap(&self) -> u64 {
        match self {
            Self::Document => 20_000,
            Self::Ring(_) => 200_000,
            Self::Stream { .. } | Self::Watch { .. } => u64::MAX,
        }
    }
}

/// What a standard capture file written beside a recording says of itself.
const PCAP_NOTE: &str = "Written by dbussee beside a capture in its own format, which is the source of truth. \
    Each packet is one message's bytes as the bus sent them. Its stamp is the wall clock at the message's \
    arrival, converted from the recorder's CLOCK_MONOTONIC with one offset read when it started, so a \
    change of the wall clock during the recording doesn't move the stamps. Each packet's comment gives its \
    position, and the capture's record of that message names the packet.";

/// The rule every recording adds, so the record of who owns which name stays
/// current while it runs.
pub(crate) const OWNERS_RULE: &str = "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged'";

/// What a recording was asked for.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one yes-or-no the command line gives"
)]
pub(crate) struct Ask {
    pub target: Target,
    /// The rules as the command line gave them. An empty list with `all` is
    /// everything.
    pub rules: Vec<String>,
    pub all: bool,
    pub duration: Duration,
    pub bodies: Bodies,
    pub budget_mib: Option<u64>,
    pub max_messages: u64,
    pub form: Form,
    pub until_file: Option<PathBuf>,
    /// The standard capture file to write the messages' bytes to, beside.
    pub pcap: Option<PathBuf>,
    /// Go on although the bus is a system bus with a known monitoring flaw.
    pub accept_known_flaw: bool,
    /// Also read the host's journal for the recording's span.
    pub host: bool,
    /// Poll the bus's counters this often while recording.
    pub stats_every: Option<Duration>,
    /// Have `dbussee-monitor` read in a process of its own.
    pub helper: bool,
    /// Read through `dbuskeep` when one keeps this bus, for a recording of
    /// everything.
    pub keep: bool,
    /// Also take the kernel's stamps of the recording's span from
    /// `dbuskeep kernel`.
    pub kernel: bool,
    /// Have `dbuskeep` apply the rules as the specification reads them, not
    /// as its bus does: On dbus-broker, which never applies `destination`.
    pub as_specified: bool,
}

/// How the records are kept.
#[derive(Debug, Clone)]
pub(crate) enum Form {
    /// In memory, written as one document at the end.
    Document,
    /// Written to a file as they come. Zero is no cap on its size.
    Stream { path: PathBuf, size_cap_bytes: u64 },
    /// The last part in memory, kept only when a trigger fires.
    Ring(RingAsk),
    /// Each message printed as it comes, and none kept.
    Watch { json: bool },
}

impl Ask {
    /// The options as the command was given them, for the capture.
    fn as_json(&self) -> serde_json::Value {
        serde_json::json!({
            "bus": self.target.label(),
            "rules": self.rules,
            "all": self.all,
            "duration_ms": u64::try_from(self.duration.as_millis()).unwrap_or(u64::MAX),
            "bodies": self.bodies.label(),
            "budget_mib": self.budget_mib,
            "max_messages": self.max_messages,
            "form": match &self.form {
                Form::Document => serde_json::json!("document"),
                Form::Watch { .. } => serde_json::json!("watch"),
                Form::Stream { path, size_cap_bytes } => serde_json::json!({
                    "stream": path.display().to_string(),
                    "size_cap_bytes": size_cap_bytes,
                }),
                Form::Ring(ring) => serde_json::json!({
                    "ring_ms": u64::try_from(ring.window.as_millis()).unwrap_or(u64::MAX),
                    "after_ms": u64::try_from(ring.after.as_millis()).unwrap_or(u64::MAX),
                    "on_error": ring.on_error,
                    "on_pending_ms": ring.on_pending.map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
                }),
            },
            "until_file": self.until_file.as_ref().map(|p| p.display().to_string()),
            "pcap": self.pcap.as_ref().map(|p| p.display().to_string()),
            "accept_known_flaw": self.accept_known_flaw,
            "host": self.host,
            "helper": self.helper,
            "rules_as_specified": self.as_specified,
            "stats_every_ms": self.stats_every.map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
        })
    }
}

/// The rules the bus is sent: The command's, and the instrument's own.
pub(crate) fn rules_for(ask: &Ask) -> Vec<String> {
    if ask.all {
        return Vec::new();
    }
    let mut rules = ask.rules.clone();
    rules.push(OWNERS_RULE.to_owned());
    rules
}

/// The two rules that take a service's traffic both ways: What it sends, and
/// what is sent to it. The bus matches a well-known name in either against
/// whoever owns it.
pub(crate) fn service_rules(name: &str) -> [String; 2] {
    [format!("sender='{name}'"), format!("destination='{name}'")]
}

/// How a recording ended, for the command's exit code and its text.
pub(crate) struct Outcome {
    /// The capture. For a stream, only what the file's header and closing
    /// line hold: The records are in the file.
    pub capture: Capture,
    /// It did what it was asked: It stopped as asked, and a ring fired.
    pub done: bool,
    /// One line on what was recorded and how it ended.
    pub summary: String,
    pub stream: Option<Streamed>,
    /// Why nothing was recorded, when the bus or this command refused.
    pub refused: Option<String>,
}

/// What a recording written as a stream wrote.
pub(crate) struct Streamed {
    pub path: PathBuf,
    pub records: u64,
    pub bytes: u64,
    pub ended: Ended,
}

/// A detached recording's detail: What was waiting and at which message, or
/// why what was waiting wasn't read.
fn detached_detail(held_bytes: Option<u64>, at_position: u64) -> Native {
    let held = held_bytes.map_or_else(
        || {
            (
                "held_bytes_not_read".to_owned(),
                Native::Str(HELD_NOT_READ.to_owned()),
            )
        },
        |held| ("held_bytes".to_owned(), Native::U64(held)),
    );
    Native::Map(vec![
        held,
        ("at_position".to_owned(), Native::U64(at_position)),
    ])
}

fn monitor_record(
    report: &monitor::Report,
    budget: &monitor::Budget,
    written: &Written,
    bodies: Bodies,
    asked: &serde_json::Value,
) -> Record {
    let (end, detail) = match &report.end {
        End::Stopped(why) => ("stopped", Native::Str(why.label())),
        End::Detached {
            held_bytes,
            at_position,
        } => ("detached", detached_detail(*held_bytes, *at_position)),
        End::Closed(why) => ("closed_by_bus", Native::Str(why.clone())),
    };
    instrument::DESCRIPTOR.record(
        "monitor",
        Native::Map(vec![
            (
                "unique_name".to_owned(),
                report.unique_name.clone().map_or(Native::Null, Native::Str),
            ),
            (
                "rules".to_owned(),
                Native::List(report.rules.iter().cloned().map(Native::Str).collect()),
            ),
            ("queue_messages".to_owned(), Native::U64(QUEUE as u64)),
            ("budget_bytes".to_owned(), Native::U64(budget.bytes)),
            ("budget_basis".to_owned(), Native::Str(budget.basis.clone())),
            ("messages_read".to_owned(), Native::U64(report.messages)),
            ("bytes_read".to_owned(), Native::U64(report.bytes)),
            (
                "high_water_bytes".to_owned(),
                Native::U64(report.high_water_bytes),
            ),
            ("writer_lag_ns".to_owned(), Native::U64(written.lag_ns)),
            ("messages_kept".to_owned(), Native::U64(written.kept)),
            (
                "read_after_stop".to_owned(),
                Native::U64(written.after_stop),
            ),
            ("pcap_packets".to_owned(), Native::U64(written.packets)),
            ("ended".to_owned(), Native::Str(end.to_owned())),
            ("ended_detail".to_owned(), detail),
            ("bodies".to_owned(), Native::Str(bodies.label().to_owned())),
            ("asked".to_owned(), Native::from_json(asked)),
            (
                "listened_ns".to_owned(),
                Native::U64(report.ended_ns.saturating_sub(report.started_ns)),
            ),
            (
                "service".to_owned(),
                report.service.as_ref().map_or(Native::Null, |(s, pid)| {
                    Native::Map(vec![
                        ("program".to_owned(), Native::Str(s.program.clone())),
                        ("version".to_owned(), Native::Str(s.version.clone())),
                        ("pid".to_owned(), Native::U64(u64::from(*pid))),
                        ("socket".to_owned(), Native::Str(s.socket.clone())),
                        ("window_ms".to_owned(), Native::U64(s.window_ms)),
                        (
                            "listening_since_ns".to_owned(),
                            Native::U64(s.listening_since_ns),
                        ),
                    ])
                }),
            ),
            (
                "filtered_by".to_owned(),
                match (
                    asked["all"].as_bool().unwrap_or(false),
                    report.service.is_some(),
                    asked["rules_as_specified"].as_bool().unwrap_or(false),
                ) {
                    (true, _, _) => Native::Null,
                    (false, true, true) => {
                        Native::Str("the service, as the specification reads rules".to_owned())
                    }
                    (false, true, false) => Native::Str("the service".to_owned()),
                    (false, false, _) => Native::Str("the bus".to_owned()),
                },
            ),
            (
                "helper".to_owned(),
                report.helper.map_or(Native::Null, |(pid, privileged)| {
                    Native::Map(vec![
                        (
                            "program".to_owned(),
                            Native::Str("dbussee-monitor".to_owned()),
                        ),
                        ("pid".to_owned(), Native::U64(u64::from(pid))),
                        ("privileged".to_owned(), Native::Bool(privileged)),
                    ])
                }),
            ),
            // A monitor that sends is cut off by the bus; this one sent nothing.
            ("sent_messages".to_owned(), Native::U64(0)),
        ]),
    )
}

pub(crate) fn header(tool: &str, start: Stamp) -> Capture {
    Capture {
        schema_version: CAPTURE_SCHEMA_VERSION.to_owned(),
        tool: tool.to_owned(),
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        timestamp: None,
        host: std::fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|h| h.trim().to_owned()),
        clock: ClockIdentity::read(),
        window: MeasuredDuration::between(start.clone(), start),
        instrument: None,
        environment: None,
        dissectors: Vec::new(),
        records: Vec::new(),
        stream: None,
    }
}

fn outcome_of(
    d: &Descriptor,
    status: OutcomeStatus,
    count: usize,
    detail: Option<String>,
    began: Stamp,
) -> crate::capture::DissectorOutcome {
    d.outcome(status, count, detail, began)
}

/// The snapshot of the bus and of who owns what, before the monitor starts.
/// Returns the bus's command line, for the budget.
async fn take_snapshot(snapshot: &Bus, capture: &mut Capture) -> Snapshot {
    let began = Stamp::instrument_now("started");
    let found = identity::observe(snapshot).await;
    capture.dissectors.push(outcome_of(
        &identity::DESCRIPTOR,
        OutcomeStatus::Ran,
        found.len(),
        None,
        began,
    ));
    let cmdline: Option<Vec<String>> = found
        .iter()
        .find(|r| r.member == "driver_process")
        .and_then(|r| r.field("cmdline"))
        .and_then(Native::as_list)
        .map(|args| {
            args.iter()
                .filter_map(Native::as_str)
                .map(str::to_owned)
                .collect()
        });
    capture.records.extend(found);
    let began = Stamp::instrument_now("started");
    let found = names::observe(snapshot).await;
    capture.dissectors.push(outcome_of(
        &names::DESCRIPTOR,
        OutcomeStatus::Ran,
        found.len(),
        None,
        began,
    ));
    capture.records.extend(found);
    capture.records.extend(instrument::observe(snapshot));
    let of = |member: &str| {
        capture
            .records
            .iter()
            .find(|r| r.mechanism_id == "bus-identity" && r.member == member)
    };
    let driver_pid = of("driver_process")
        .and_then(|r| r.field("pid"))
        .and_then(Native::as_u64);
    let activatable = of("activatable_names")
        .and_then(|r| r.field("value"))
        .and_then(Native::as_list)
        .map(|l| {
            l.iter()
                .filter_map(Native::as_str)
                .filter(|n| !n.starts_with(':'))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Snapshot {
        cmdline,
        driver_pid,
        activatable,
    }
}

/// Polls the bus's counters on `bus` every `every` until aborted.
fn poll_counters(
    bus: Bus,
    every: Duration,
) -> (
    tokio::task::JoinHandle<()>,
    Arc<std::sync::Mutex<Vec<Record>>>,
) {
    let polls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = Arc::clone(&polls);
    let task = tokio::spawn(async move {
        loop {
            let record = crate::mechanism::counters::poll(&bus).await;
            kept.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(record);
            tokio::time::sleep(every).await;
        }
    });
    (task, polls)
}

/// What the snapshot gives the rest of a recording.
struct Snapshot {
    /// The bus's command line, for the budget.
    cmdline: Option<Vec<String>>,
    /// The process the bus named for itself, for the journal.
    driver_pid: Option<u64>,
    /// The names the bus can start, for the journal.
    activatable: std::collections::BTreeSet<String>,
}

/// On dbus-broker, a rule naming a destination takes messages to anyone, by
/// the bus or by the service reading rules as the bus does: Said before the
/// recording begins, as BUS-004 says it of the capture after.
fn warn_destinations(ask: &Ask, capture: &Capture) {
    if ask.all
        || ask.as_specified
        || crate::lens::bus::read(capture).implementation
            != crate::lens::bus::Implementation::Broker
    {
        return;
    }
    let named: Vec<&String> = ask
        .rules
        .iter()
        .filter(|t| {
            rule::Rule::parse(t, rule::Reading::Specification).is_ok_and(|r| r.has_destination())
        })
        .collect();
    if !named.is_empty() {
        eprintln!(
            "Note: This bus is dbus-broker, which never applies a rule's destination, so {} will take messages \
             sent to anyone, and --service everything. With dbuskeep keeping the bus, --rules-as-specified applies \
             it as the specification says.",
            named
                .iter()
                .map(|r| format!("`{r}`"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
}

/// For the tests only: The file `LAMCO_DBUS_TOOLS_TEST_READY_FILE` names is
/// written once the recording listens, so a test calls when it's sure to be
/// recorded rather than after a guessed wait, which under a full test run
/// was sometimes too short.
pub(crate) fn listening_for_tests() {
    if let Some(path) = std::env::var_os("LAMCO_DBUS_TOOLS_TEST_READY_FILE") {
        let _ = std::fs::write(path, b"");
    }
}

/// With `--kernel`, the kernel part told to watch this bus before the
/// recording begins, since it keeps only the buses it's told of. The bus's
/// socket when it agreed; otherwise why not, as the mechanism's outcome.
fn watch_kernel(ask: &Ask, capture: &mut Capture) -> Option<String> {
    if !ask.kernel {
        return None;
    }
    let started = Stamp::instrument_now("started");
    let Some(socket) = crate::kernel::socket_of_target(&ask.target) else {
        capture.dissectors.push(crate::kernel::DESCRIPTOR.outcome(
            OutcomeStatus::NotAvailable,
            0,
            Some(format!(
                "the {} bus has no local socket this recorder can name for the kernel's hooks",
                ask.target.label()
            )),
            started,
        ));
        return None;
    };
    match crate::kernel::watch(&socket) {
        Ok(()) => Some(socket),
        Err((status, why)) => {
            capture.dissectors.push(crate::kernel::DESCRIPTOR.outcome(
                status,
                0,
                Some(why),
                started,
            ));
            None
        }
    }
}

/// What the counters' polling took, once it's stopped.
/// The counters' polling task and what it has taken.
type Polling = (
    tokio::task::JoinHandle<()>,
    Arc<std::sync::Mutex<Vec<Record>>>,
);

fn polled(polling: Option<Polling>) -> Vec<Record> {
    let Some((task, polls)) = polling else {
        return Vec::new();
    };
    task.abort();
    std::mem::take(
        &mut *polls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// The kernel's events of the recording's span, when it was told to watch.
fn kernel_events(socket: Option<&str>, since: &Stamp, capture: &mut Capture) -> Vec<Record> {
    let Some(socket) = socket else {
        return Vec::new();
    };
    let (records, outcome) = crate::kernel::collect(
        socket,
        since.value_ns,
        timing::monotonic_now_ns(),
        Stamp::instrument_now("started"),
    );
    capture.dissectors.push(outcome);
    records
}

/// The journal's lines for the recording's span, when it reads the host.
fn host_lines(ask: &Ask, snap: &Snapshot, start: &Stamp, capture: &mut Capture) -> Vec<Record> {
    use crate::mechanism::journal;
    if !ask.host {
        return Vec::new();
    }
    let interest = journal::Interest {
        bus_pids: journal::bus_pids(snap.driver_pid),
        names: snap.activatable.clone(),
        manager_pid: journal::manager_pid(ask.target != Target::System),
        units: std::collections::BTreeSet::new(),
    };
    // A line about the last messages can reach journald a little after them.
    std::thread::sleep(Duration::from_millis(300));
    let (mut records, outcome) =
        journal::observe(&interest, start.value_ns, timing::monotonic_now_ns());
    capture.dissectors.push(outcome);
    let units = crate::mechanism::units::named_in(&records);
    let started = crate::mechanism::units::started_in(&records);
    let activated = crate::mechanism::units::activated_units(
        records
            .iter()
            .filter(|r| r.field("from").and_then(crate::record::Native::as_str) == Some("the bus"))
            .filter_map(|r| r.field("message").and_then(crate::record::Native::as_str)),
    );
    if !units.is_empty() || !started.is_empty() {
        let (states, outcome) = crate::mechanism::units::observe(
            &units,
            &started,
            &activated,
            ask.target != Target::System,
        );
        capture.dissectors.push(outcome);
        records.extend(states);
    }
    records
}

/// What a recording that could not connect to its bus holds.
fn not_connected(capture: &mut Capture, target: &Target, fault: &Fault) {
    for d in [
        &identity::DESCRIPTOR,
        &names::DESCRIPTOR,
        &messages::DESCRIPTOR,
        &instrument::DESCRIPTOR,
    ] {
        capture
            .dissectors
            .push(d.fell_short(fault, Stamp::instrument_now("started")));
    }
    capture
        .records
        .push(instrument::attempt(&target.label(), fault));
}

/// Why a detached recording through the helper has no figure for what was
/// waiting: The helper's last frame carries it, and the helper doesn't wait
/// on a recorder that's still stopped.
const HELD_NOT_READ: &str = "How many bytes were waiting wasn't read: The helper's last frame, which carries it, \
                             didn't arrive, since the helper waits two seconds for a stopped recorder and then exits";

/// How the reader stopped, in words for the capture's outcome.
fn end_detail(end: &End, budget: &monitor::Budget) -> String {
    match end {
        End::Stopped(why) => format!("stopped: {}", why.label()),
        End::Detached {
            held_bytes,
            at_position,
        } => match held_bytes {
            Some(held) => format!(
                "detached itself at message {at_position}: {held} bytes were waiting to be written, over its \
                 budget of {} bytes. The capture is whole up to there",
                budget.bytes
            ),
            None => format!(
                "the helper detached itself at message {at_position}, over its budget of {} bytes. {HELD_NOT_READ}. \
                 The capture is whole up to there",
                budget.bytes
            ),
        },
        End::Closed(why) => format!("the bus closed the connection: {why}"),
    }
}

/// Takes a recording. Blocks until it has ended.
pub(crate) fn record(tool: &str, ask: &Ask) -> anyhow::Result<Outcome> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    runtime.block_on(record_async(tool, ask))
}

async fn record_async(tool: &str, ask: &Ask) -> anyhow::Result<Outcome> {
    let start = Stamp::instrument_now("started");
    let mut capture = header(tool, start.clone());

    // The snapshot, on a connection of its own: A monitor can't ask.
    let snapshot = match Bus::connect(ask.target.clone()).await {
        Ok(bus) => bus,
        Err(fault) => {
            not_connected(&mut capture, &ask.target, &fault);
            return Ok(finished(
                capture,
                &start,
                false,
                "Nothing recorded: There was no bus to listen to".to_owned(),
                None,
                None,
            ));
        }
    };
    let snap = take_snapshot(&snapshot, &mut capture).await;
    // With --stats the snapshot's connection stays to poll the counters on,
    // beside the monitor; otherwise it closes before the monitor begins.
    let polling = ask.stats_every.map(|every| poll_counters(snapshot, every));

    warn_destinations(ask, &capture);
    let kernel_socket = watch_kernel(ask, &mut capture);
    let began = Stamp::instrument_now("started");
    let keeper = match keeper_or_refusal(ask, &capture) {
        Ok(k) => k,
        Err(refusal) => {
            let fault = Fault::refused(refusal.clone());
            capture
                .dissectors
                .push(messages::DESCRIPTOR.fell_short(&fault, began));
            return Ok(finished(
                capture,
                &start,
                false,
                "Nothing recorded".to_owned(),
                None,
                Some(refusal),
            ));
        }
    };
    let budget = monitor::budget(snap.cmdline.as_deref(), ask.budget_mib);
    let sink = open_sink(ask, &capture, &start)?;
    let monitor_bus = match monitor_connection(ask, keeper.is_some()).await {
        Ok(bus) => bus,
        Err(fault) => {
            capture
                .dissectors
                .push(messages::DESCRIPTOR.fell_short(&fault, began));
            let written = Written::untouched(sink);
            return Ok(close(
                capture,
                &start,
                ask,
                None,
                &budget,
                written,
                Some(fault.message),
            ));
        }
    };

    let (listened, mut written, owners) =
        listen_and_write(ask, monitor_bus, keeper.as_deref(), &budget, sink).await?;
    let since = with_history(&mut capture, owners.as_ref(), &start);
    let mut polls = polled(polling);
    polls.extend(host_lines(ask, &snap, &since, &mut capture));
    polls.extend(kernel_events(
        kernel_socket.as_deref(),
        &since,
        &mut capture,
    ));
    written.host = polls;
    Ok(match listened {
        Ok(report) => {
            let detail = end_detail(&report.end, &budget);
            capture.dissectors.push(messages::DESCRIPTOR.outcome(
                OutcomeStatus::Ran,
                usize::try_from(written.kept).unwrap_or(usize::MAX),
                Some(detail),
                began,
            ));
            close(capture, &start, ask, Some(&report), &budget, written, None)
        }
        Err(fault) => {
            capture
                .dissectors
                .push(messages::DESCRIPTOR.fell_short(&fault, began));
            close(
                capture,
                &start,
                ask,
                None,
                &budget,
                written,
                Some(fault.message),
            )
        }
    })
}

/// A service already keeping this bus, for a recording of everything:
/// Its monitor is read in place of a new one, which also adds none for the
/// flaw of BUS-003 to matter to. Without one, the refusal of that flaw.
fn keeper_or_refusal(ask: &Ask, capture: &Capture) -> Result<Option<PathBuf>, String> {
    let keeper = ask
        .keep
        .then(|| bus_id_of(capture).and_then(|id| via_keep::find(&id)))
        .flatten();
    if ask.as_specified && keeper.is_none() {
        return Err(
            "--rules-as-specified needs dbuskeep keeping this bus: Only the service can apply a rule otherwise \
             than the bus does. Start `dbuskeep run`, or record without it"
                .to_owned(),
        );
    }
    match (&keeper, known_flaw_refusal(ask, capture)) {
        (None, Some(refusal)) => Err(refusal),
        _ => Ok(keeper),
    }
}

/// The bus's id, from the snapshot.
fn bus_id_of(capture: &Capture) -> Option<String> {
    capture
        .records
        .iter()
        .find(|r| r.mechanism_id == "bus-identity" && r.member == "id")
        .and_then(|r| r.field("value"))
        .and_then(Native::as_str)
        .map(str::to_owned)
}

/// With `dbuskeep`'s history: The capture's owners set to its first
/// message's, and the start of what the journal is read for moved back to
/// it.
fn with_history(
    capture: &mut Capture,
    owners: Option<&crate::transport::helper::Owners>,
    start: &Stamp,
) -> Stamp {
    match owners.filter(|o| o.history_messages > 0) {
        Some(o) => {
            names_as_of(capture, o);
            Stamp {
                value_ns: o.as_of_ns.min(start.value_ns),
                ..start.clone()
            }
        }
        None => start.clone(),
    }
}

/// Sets who owned each well-known name to what `dbuskeep` said for its
/// first message, which came before this recording's own snapshot.
fn names_as_of(capture: &mut Capture, owners: &crate::transport::helper::Owners) {
    capture
        .records
        .retain(|r| !(r.mechanism_id == "bus-names" && r.member == "name"));
    for (name, owner) in &owners.names {
        capture.records.push(names::DESCRIPTOR.record(
            "name",
            Native::Map(vec![
                ("name".to_owned(), Native::Str(name.clone())),
                (
                    "owner".to_owned(),
                    Native::Map(vec![("value".to_owned(), Native::Str(owner.clone()))]),
                ),
                (
                    "queued_owners".to_owned(),
                    Native::not_read("dbuskeep keeps who owns each name, not who waits for one"),
                ),
                ("as_of_ns".to_owned(), Native::U64(owners.as_of_ns)),
                ("basis".to_owned(), Native::Str(owners.basis.clone())),
            ]),
        ));
    }
}

/// The recorder's own monitor connection, or none when the helper or
/// `dbuskeep` reads in its place.
async fn monitor_connection(ask: &Ask, keeper: bool) -> Result<Option<Bus>, Fault> {
    if ask.helper || keeper {
        return Ok(None);
    }
    Bus::connect(ask.target.clone()).await.map(Some)
}

/// What the reading gave: Its report, the writer's account, and
/// `dbuskeep`'s owners when it did the reading.
type Listened = (
    Result<monitor::Report, Fault>,
    Written,
    Option<crate::transport::helper::Owners>,
);

/// The monitor and its writer, from the first message to the last.
async fn listen_and_write(
    ask: &Ask,
    monitor_bus: Option<Bus>,
    keeper: Option<&std::path::Path>,
    budget: &monitor::Budget,
    sink: Sink,
) -> anyhow::Result<Listened> {
    let (to, from) = std::sync::mpsc::channel::<Taken>();
    let shared = Arc::new(Shared::new(keeper.is_none()));
    let pcap = match &ask.pcap {
        None => None,
        Some(path) => Some(
            crate::transport::pcap::PcapWriter::create(
                path,
                &format!("dbussee {}", env!("CARGO_PKG_VERSION")),
                PCAP_NOTE,
            )
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", path.display()))?,
        ),
    };
    let writer = writer::spawn(
        from,
        Arc::clone(&shared),
        ask.bodies,
        ask.max_messages,
        sink,
        pcap,
    );
    let ring_signal = matches!(ask.form, Form::Ring(_))
        .then(|| listen_for_dump(Arc::clone(&shared)))
        .transpose()?;
    let stop = stop_when(ask, Arc::clone(&shared))?;
    let mut owners = None;
    // Through dbuskeep the recording reaches back to its start, so it's
    // said to be listening as it asks for it. The helper says so itself,
    // with its hello.
    if keeper.is_some() {
        listening_for_tests();
    }
    let listened = match (keeper, monitor_bus) {
        (Some(path), _) => {
            // A ring asks for what the service kept of its window.
            let from_ns = match &ask.form {
                Form::Ring(r) => Some(
                    timing::monotonic_now_ns()
                        .saturating_sub(u64::try_from(r.window.as_nanos()).unwrap_or(u64::MAX)),
                ),
                _ => None,
            };
            let rules = (!ask.all).then(|| (rules_for(ask), ask.as_specified));
            via_keep::listen(path, from_ns, budget.bytes, rules, &to, &shared, stop)
                .await
                .map(|(report, o)| {
                    owners = o;
                    report
                })
        }
        (None, Some(bus)) => {
            monitor::listen_announcing(bus, rules_for(ask), budget, &to, &shared.held, stop, |_| {
                listening_for_tests();
            })
            .await
        }
        (None, None) => crate::listen::via_helper::listen(ask, budget, &to, &shared, stop).await,
    };
    drop(to);
    if let Some(task) = ring_signal {
        task.abort();
    }
    let written = writer
        .join()
        .map_err(|_| anyhow::anyhow!("the writer thread failed"))?;
    Ok((listened, written, owners))
}

/// Where the writer puts the records. A stream is created here, and the
/// snapshot written to it first.
fn open_sink(ask: &Ask, capture: &Capture, start: &Stamp) -> anyhow::Result<Sink> {
    Ok(match &ask.form {
        Form::Document => Sink::Keep(Vec::new()),
        Form::Watch { json } => Sink::Print {
            json: *json,
            origin_ns: timing::monotonic_now_ns(),
        },
        Form::Ring(ring) => Sink::Ring(Box::new(Ring::new(ring.clone(), ask.max_messages))),
        Form::Stream {
            path,
            size_cap_bytes,
        } => {
            let opened = Opened {
                tool: capture.tool.clone(),
                tool_version: capture.tool_version.clone(),
                host: capture.host.clone(),
                clock: capture.clock.clone(),
                started: start.clone(),
                environment: None,
                soak: Asked {
                    command: "record".to_owned(),
                    duration_ms: u64::try_from(ask.duration.as_millis()).unwrap_or(u64::MAX),
                    size_cap_bytes: *size_cap_bytes,
                },
            };
            let mut writer = StreamWriter::create(path, &opened).map_err(anyhow::Error::msg)?;
            writer.append(&capture.records)?;
            Sink::Stream {
                writer,
                size_cap_bytes: *size_cap_bytes,
            }
        }
    })
}

/// The refusal to monitor a system bus whose dbus-daemon has the flaw of
/// BUS-003, unless the command accepted it.
fn known_flaw_refusal(ask: &Ask, capture: &Capture) -> Option<String> {
    if ask.accept_known_flaw || ask.target != Target::System {
        return None;
    }
    let (facts, _) = crate::lens::health::of(capture);
    if crate::lens::findings::daemon_version_unread(&facts) {
        return Some(
            "This system bus is a dbus-daemon whose version couldn't be read. Before 1.16.4 an unprivileged user could \
             crash a system bus while a privileged monitor was attached to it (finding BUS-003), and a daemon not \
             restarted since an upgrade runs the old program, so record doesn't attach one without knowing the \
             version. Restart the bus, or give --accept-known-flaw to go on."
                .to_owned(),
        );
    }
    let version = crate::lens::findings::known_flaw(&facts)?;
    Some(format!(
        "This system bus is dbus-daemon {version}. Before 1.16.4 an unprivileged user could crash a system bus while a \
         privileged monitor was attached to it (finding BUS-003), so record doesn't attach one. A distribution may \
         have patched the flaw without changing the version. Give --accept-known-flaw to go on."
    ))
}

/// SIGUSR1 asks a ring to fire.
fn listen_for_dump(shared: Arc<Shared>) -> std::io::Result<tokio::task::JoinHandle<()>> {
    let mut signal = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::user_defined1())?;
    Ok(tokio::spawn(async move {
        while signal.recv().await.is_some() {
            shared.dump.store(true, Ordering::Release);
        }
    }))
}

/// Resolves with why the recording should end: Its duration, SIGINT or
/// SIGTERM, the file named with `--until-file`, or the writer asking.
fn stop_when(
    ask: &Ask,
    shared: Arc<Shared>,
) -> std::io::Result<impl std::future::Future<Output = Stop> + use<>> {
    let duration = ask.duration;
    let until = ask.until_file.clone();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    // Ctrl-Z would stop the whole process, the guard with it, and leave a
    // monitor on the bus that reads nothing. Taking the signal ends the
    // recording instead, whole. SIGSTOP can't be taken, and there the bus's
    // own limits are all that's left.
    let mut suspend = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::from_raw(
        rustix::process::Signal::TSTP.as_raw(),
    ))?;
    Ok(async move {
        let time = async {
            if duration.is_zero() {
                std::future::pending::<()>().await;
            } else {
                tokio::time::sleep(duration).await;
            }
        };
        let appeared = async {
            match until {
                None => std::future::pending::<()>().await,
                Some(path) => {
                    while !path.exists() {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                }
            }
        };
        tokio::select! {
            () = time => Stop::Duration,
            _ = tokio::signal::ctrl_c() => Stop::Interrupt,
            _ = term.recv() => Stop::Interrupt,
            _ = suspend.recv() => Stop::Suspended,
            () = appeared => Stop::UntilFile,
            why = shared.stopped() => why,
        }
    })
}

/// The text with its first letter capitalized, to stand as a sentence.
pub(crate) fn sentence_case(text: &str) -> String {
    sentence(text)
}

/// The text with its first letter capitalized, to stand as a sentence.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Stamps the end of a capture.
fn finished(
    mut capture: Capture,
    start: &Stamp,
    done: bool,
    summary: String,
    stream: Option<Streamed>,
    refused: Option<String>,
) -> Outcome {
    capture.timestamp = Some(crate::wall_time::now_rfc3339());
    capture.window = MeasuredDuration::between(start.clone(), Stamp::instrument_now("ended"));
    capture.instrument = Some(InstrumentCost {
        process_cpu_ns: timing::process_cpu_ns(),
        pixel_reading: None,
    });
    Outcome {
        capture,
        done,
        summary,
        stream,
        refused,
    }
}

/// Puts what the writer kept into the capture, or closes the stream.
fn close(
    mut capture: Capture,
    start: &Stamp,
    ask: &Ask,
    report: Option<&monitor::Report>,
    budget: &monitor::Budget,
    written: Written,
    refused: Option<String>,
) -> Outcome {
    let stopped = report.and_then(|r| match &r.end {
        End::Stopped(why) => Some(why.clone()),
        _ => None,
    });
    let mut done = refused.is_none()
        && stopped.as_ref().is_some_and(Stop::is_done)
        && written.write_error.is_none();
    let detail = report.map_or_else(
        || "it never listened".to_owned(),
        |r| end_detail(&r.end, budget),
    );
    let monitor = report.map(|r| monitor_record(r, budget, &written, ask.bodies, &ask.as_json()));
    let (kept, write_error) = (written.kept, written.write_error.clone());
    let extra = written.host;
    let mut summary = format!("{kept} messages recorded. {}", sentence(&detail));
    let mut stream = None;
    match written.sink {
        Sink::Keep(records) => {
            capture.records.extend(records);
            capture.records.extend(extra);
        }
        Sink::Print { .. } => summary = format!("{kept} messages shown. {}", sentence(&detail)),
        Sink::Ring(ring) => {
            if !ring.fired() {
                done = false;
                summary = format!(
                    "Nothing kept: No trigger fired, and {} messages passed through the ring. {}",
                    ring.not_kept() + ring.held(),
                    sentence(&detail)
                );
            }
            let report = ring.report();
            capture.records.extend(ring.into_records());
            capture.records.push(report);
            capture.records.extend(extra);
        }
        Sink::Stream { mut writer, .. } => {
            let mut tail: Vec<Record> = extra;
            tail.extend(monitor.clone());
            let appended = writer.append(&tail);
            let ended = if let Some(why) = &stopped {
                why.ended()
            } else {
                Ended::FellShort
            };
            let ended = if write_error.is_some() || appended.is_err() {
                Ended::FellShort
            } else {
                ended
            };
            let outcome = finished(capture.clone(), start, done, summary.clone(), None, None);
            let closed = writer.close(&ClosedBy {
                timestamp: outcome.capture.timestamp.clone(),
                window: outcome.capture.window.clone(),
                instrument: outcome.capture.instrument.clone(),
                dissectors: outcome.capture.dissectors.clone(),
                ended,
            });
            if let Form::Stream { path, .. } = &ask.form {
                match closed {
                    Ok((records, bytes)) => {
                        stream = Some(Streamed {
                            path: path.clone(),
                            records,
                            bytes,
                            ended,
                        });
                    }
                    Err(error) => {
                        done = false;
                        summary = format!("{summary}. Closing the stream failed: {error}");
                    }
                }
            }
            return finished(
                capture,
                start,
                done && appended.is_ok(),
                summary,
                stream,
                refused,
            );
        }
    }
    capture.records.extend(monitor);
    finished(capture, start, done, summary, stream, refused)
}
