//! The writer: It takes what the reader hands off, at its own pace, and
//! lowers the count of what's held as it goes. It keeps every record, writes
//! them to a stream, or holds them in a ring.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::capture_stream::StreamWriter;
use crate::listen::ring::Ring;
use crate::mechanism::messages::{self, Bodies};
use crate::record::Record;
use crate::timing;
use crate::transport::monitor::{Stop, Taken};
use crate::transport::pcap::PcapWriter;

/// What the reader, the writer and the signals share.
#[derive(Default)]
pub(crate) struct Shared {
    /// Bytes handed to the writer and not yet taken.
    pub held: AtomicU64,
    /// Why the writer asked the recording to end, once it has.
    stop: Mutex<Option<Stop>>,
    notify: tokio::sync::Notify,
    /// SIGUSR1 came, for a ring to fire on.
    pub dump: AtomicBool,
    /// How many of the first messages are `dbuskeep`'s history: `u64::MAX`
    /// until it's known, zero for a recorder's own monitor.
    pub history: AtomicU64,
}

impl Shared {
    pub(crate) fn new(history_known: bool) -> Self {
        Self {
            history: AtomicU64::new(if history_known { 0 } else { u64::MAX }),
            ..Self::default()
        }
    }
}

impl Shared {
    fn ask_stop(&self, why: Stop) {
        let mut stop = self
            .stop
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if stop.is_none() {
            *stop = Some(why);
            self.notify.notify_one();
        }
    }

    /// Resolves when the writer asks the recording to end.
    pub(crate) async fn stopped(&self) -> Stop {
        loop {
            if let Some(why) = self
                .stop
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
            {
                return why;
            }
            self.notify.notified().await;
        }
    }
}

/// Where the records go.
pub(crate) enum Sink {
    Keep(Vec<Record>),
    Stream {
        writer: StreamWriter,
        size_cap_bytes: u64,
    },
    Ring(Box<Ring>),
    /// Each message printed as it comes, as text or as a line of JSON, and
    /// nothing kept.
    Print {
        json: bool,
        origin_ns: u64,
    },
}

/// What the writer did.
pub(crate) struct Written {
    pub sink: Sink,
    /// The longest any message waited between its arrival and its record.
    pub lag_ns: u64,
    /// Messages recorded.
    pub kept: u64,
    /// Messages read after the writer had asked the recording to end.
    pub after_stop: u64,
    pub write_error: Option<String>,
    /// Packets written to the standard capture file beside.
    pub packets: u64,
    /// The host's records for the recording's span, read once it ended.
    pub host: Vec<Record>,
}

impl Written {
    /// What a writer that never ran leaves.
    pub(crate) fn untouched(sink: Sink) -> Self {
        Self {
            sink,
            lag_ns: 0,
            kept: 0,
            after_stop: 0,
            write_error: None,
            packets: 0,
            host: Vec::new(),
        }
    }
}

/// Records written to a stream at once. The file is flushed after each.
const BATCH: usize = 256;
/// How often a stream is flushed and a ring looks at the time, at the least.
const TICK: Duration = Duration::from_millis(50);

/// The writer's delay for each message, for the test of the guard only.
fn test_delay() -> Option<Duration> {
    std::env::var("LAMCO_DBUS_TOOLS_TEST_WRITER_DELAY_MS")
        .ok()?
        .parse()
        .ok()
        .map(Duration::from_millis)
}

struct State {
    shared: Arc<Shared>,
    written: Written,
    batch: Vec<Record>,
    stopped: bool,
    cap: u64,
    /// The standard capture file, and the offset from the monotonic clock
    /// to the wall clock its stamps are on.
    pcap: Option<(PcapWriter, i128)>,
    /// Messages taken so far, to know when the history has all been.
    taken: u64,
}

impl State {
    fn stop(&mut self, why: Stop) {
        if !self.stopped {
            self.stopped = true;
            self.shared.ask_stop(why);
        }
    }

    /// Writes the message to the standard capture file. Returns its packet.
    fn packet(&mut self, taken: &Taken) -> Option<u64> {
        if self.stopped {
            return None;
        }
        let (pcap, offset) = self.pcap.as_mut()?;
        let wall = u64::try_from(i128::from(taken.arrival_ns) + *offset).unwrap_or(0);
        match pcap.packet(wall, taken.data(), &format!("position {}", taken.position)) {
            Ok(n) => {
                self.written.packets = n + 1;
                Some(n)
            }
            Err(error) => {
                let text = format!("writing the capture file beside: {error}");
                self.written.write_error = Some(text.clone());
                self.stop(Stop::WriteFailed(text));
                None
            }
        }
    }

    fn flush(&mut self) {
        if let Some((pcap, _)) = self.pcap.as_mut()
            && let Err(error) = pcap.flush()
        {
            let text = format!("writing the capture file beside: {error}");
            self.written.write_error = Some(text.clone());
            self.stop(Stop::WriteFailed(text));
        }
        let Sink::Stream {
            writer,
            size_cap_bytes,
        } = &mut self.written.sink
        else {
            return;
        };
        if self.batch.is_empty() {
            return;
        }
        let result = writer.append(&self.batch);
        self.batch.clear();
        let full = *size_cap_bytes > 0 && writer.bytes_written() >= *size_cap_bytes;
        match result {
            Err(error) => {
                let text = format!("writing the stream: {error}");
                self.written.write_error = Some(text.clone());
                self.stop(Stop::WriteFailed(text));
            }
            Ok(()) if full => self.stop(Stop::SizeCap),
            Ok(()) => {}
        }
    }

    fn take(&mut self, taken: &Taken, record: Record) {
        if self.stopped {
            self.written.after_stop += 1;
            return;
        }
        match &mut self.written.sink {
            Sink::Keep(records) => records.push(record),
            Sink::Print { json, origin_ns } => {
                let line = if *json {
                    serde_json::to_string(&serde_json::json!({ "record": record }))
                        .unwrap_or_default()
                } else {
                    messages::line_of(&record.payload, record.instrument_arrival_ns, *origin_ns)
                };
                let mut out = std::io::stdout().lock();
                if let Err(error) = writeln!(out, "{line}") {
                    let why = if error.kind() == std::io::ErrorKind::BrokenPipe {
                        Stop::OutputClosed
                    } else {
                        Stop::WriteFailed(format!("writing to standard output: {error}"))
                    };
                    self.stop(why);
                    return;
                }
            }
            Sink::Stream { .. } => self.batch.push(record),
            Sink::Ring(ring) => {
                ring.take(taken, &record);
                return;
            }
        }
        self.written.kept += 1;
        if self.batch.len() >= BATCH {
            self.flush();
        }
        if self.written.kept == self.cap {
            self.stop(Stop::MessageCap);
        }
    }

    fn tick(&mut self) {
        self.flush();
        if self.stopped {
            return;
        }
        let dump = self.shared.dump.swap(false, Ordering::AcqRel);
        let history_done = self.taken >= self.shared.history.load(Ordering::Acquire);
        if let Sink::Ring(ring) = &mut self.written.sink
            && let Some(why) = ring.tick(timing::monotonic_now_ns(), dump, history_done)
        {
            self.stop(why);
        }
    }
}

pub(crate) fn spawn(
    from: Receiver<Taken>,
    shared: Arc<Shared>,
    bodies: Bodies,
    cap: u64,
    sink: Sink,
    pcap: Option<PcapWriter>,
) -> std::thread::JoinHandle<Written> {
    std::thread::spawn(move || {
        let delay = test_delay();
        let mut state = State {
            shared,
            written: Written::untouched(sink),
            batch: Vec::with_capacity(BATCH),
            stopped: false,
            cap,
            pcap: pcap.map(|p| (p, wall_offset_ns())),
            taken: 0,
        };
        let mut last_tick = timing::monotonic_now_ns();
        loop {
            match from.recv_timeout(TICK) {
                Ok(taken) => {
                    if let Some(delay) = delay {
                        std::thread::sleep(delay);
                    }
                    let packet = state.packet(&taken);
                    let record = messages::record_of(&taken, bodies, packet);
                    state.written.lag_ns = state
                        .written
                        .lag_ns
                        .max(timing::monotonic_now_ns().saturating_sub(taken.arrival_ns));
                    state.take(&taken, record);
                    state.taken += 1;
                    let bytes = taken.bytes;
                    drop(taken);
                    state.shared.held.fetch_sub(bytes, Ordering::AcqRel);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let now = timing::monotonic_now_ns();
            if now.saturating_sub(last_tick) >= u64::try_from(TICK.as_nanos()).unwrap_or(u64::MAX) {
                last_tick = now;
                state.tick();
            }
        }
        state.flush();
        if let Sink::Ring(ring) = &state.written.sink {
            state.written.kept = if ring.fired() { ring.held() } else { 0 };
        }
        state.written
    })
}

/// The wall clock less the monotonic clock, read once: What turns an arrival
/// stamp into the wall-clock stamp a standard capture file holds.
fn wall_offset_ns() -> i128 {
    let wall = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i128::try_from(d.as_nanos()).unwrap_or(0));
    wall - i128::from(timing::monotonic_now_ns())
}
