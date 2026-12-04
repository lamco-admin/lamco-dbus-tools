//! The ring: The last part of a recording kept in memory, and written only
//! when something worth keeping happens.
//!
//! A problem on a bus is usually seen after it has happened. A ring keeps
//! the last `--ring` seconds of what the monitor read and lets the rest go,
//! so it can run for days in little memory. A trigger fires on an error
//! name, on a call left without a reply past a threshold, or on SIGUSR1. The
//! ring then keeps `--after` seconds more and the recording ends with what
//! led up to the trigger and what followed it.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use crate::mechanism::instrument;
use crate::record::{Native, Record};
use crate::transport::monitor::{Stop, Taken};

/// What a ring was asked for.
#[derive(Debug, Clone)]
pub(crate) struct RingAsk {
    pub window: Duration,
    pub after: Duration,
    /// Fire on an error reply.
    pub on_error: Option<OnError>,
    /// Fire on a call that has had no reply for this long.
    pub on_pending: Option<Duration>,
    /// Fire at once, as soon as what `dbuskeep` kept has all been taken:
    /// The last `window` seconds with a service, what came since the start
    /// without one.
    pub now: bool,
}

/// Which error replies fire a ring.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OnError {
    Any,
    Named(String),
}

impl RingAsk {
    fn triggers(&self) -> Vec<String> {
        let mut out = Vec::new();
        match &self.on_error {
            Some(OnError::Named(name)) => out.push(format!("the error {name}")),
            Some(OnError::Any) => out.push("any error".to_owned()),
            None => {}
        }
        if self.now {
            out.push("at once (--now)".to_owned());
        }
        if let Some(after) = self.on_pending {
            out.push(format!(
                "a call with no reply after {} ms",
                after.as_millis()
            ));
        }
        out.push("SIGUSR1".to_owned());
        out
    }
}

/// What fired the ring.
#[derive(Debug, Clone)]
struct Fired {
    by: String,
    at_position: u64,
    at_ns: u64,
}

/// The calls a ring waits on, past which it stops counting: A bus with this
/// many calls unanswered at once has a problem the ring has already seen.
const PENDING_TRACKED: usize = 65_536;

/// A call still waiting for its reply.
struct Waiting {
    arrival_ns: u64,
    what: String,
}

pub(crate) struct Ring {
    ask: RingAsk,
    cap: u64,
    /// Each record as compact JSON, about a tenth of its size in memory as
    /// a record (measured), and its arrival.
    kept: VecDeque<(u64, Vec<u8>)>,
    after: Vec<Vec<u8>>,
    fired: Option<Fired>,
    aged_out: u64,
    not_kept: u64,
    last_position: u64,
    pending: HashMap<(String, u32), Waiting>,
    pending_untracked: u64,
}

/// A record as the bytes the ring holds.
fn compact(record: &Record) -> Vec<u8> {
    serde_json::to_vec(record).unwrap_or_default()
}

fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

impl Ring {
    pub(crate) fn new(ask: RingAsk, cap: u64) -> Self {
        Self {
            ask,
            cap,
            kept: VecDeque::new(),
            after: Vec::new(),
            fired: None,
            aged_out: 0,
            not_kept: 0,
            last_position: 0,
            pending: HashMap::new(),
            pending_untracked: 0,
        }
    }

    pub(crate) fn fired(&self) -> bool {
        self.fired.is_some()
    }

    /// Messages the ring held and let go, or had no room for.
    pub(crate) fn not_kept(&self) -> u64 {
        self.aged_out + self.not_kept
    }

    pub(crate) fn held(&self) -> u64 {
        (self.kept.len() + self.after.len()) as u64
    }

    /// Takes one message and its record.
    pub(crate) fn take(&mut self, taken: &Taken, record: &Record) {
        self.last_position = taken.position;
        if self.fired.is_some() {
            if self.held() < self.cap {
                self.after.push(compact(record));
            } else {
                self.not_kept += 1;
            }
            return;
        }
        self.kept.push_back((taken.arrival_ns, compact(record)));
        let oldest = taken.arrival_ns.saturating_sub(nanos(self.ask.window));
        while self.kept.front().is_some_and(|(at, _)| *at < oldest) || self.held() > self.cap {
            self.kept.pop_front();
            self.aged_out += 1;
        }
        let Ok(h) = crate::transport::wire::parse(taken.data()) else {
            return;
        };
        let text = |code: u8| h.text(code).map(str::to_owned);
        match h.kind {
            1 if h.flags & 1 == 0 => {
                if let Some(sender) = text(7) {
                    if self.pending.len() < PENDING_TRACKED {
                        let what = format!(
                            "{}.{} on {}",
                            text(2).unwrap_or_default(),
                            text(3).unwrap_or_default(),
                            text(6).unwrap_or_else(|| "no destination".to_owned()),
                        );
                        self.pending.insert(
                            (sender, h.serial),
                            Waiting {
                                arrival_ns: taken.arrival_ns,
                                what,
                            },
                        );
                    } else {
                        self.pending_untracked += 1;
                    }
                }
            }
            2 | 3 => {
                if let (Some(to), Some(serial)) = (text(6), h.number(5)) {
                    self.pending.remove(&(to, serial));
                }
                if h.kind == 3 {
                    let name = text(4).unwrap_or_default();
                    let fires = match &self.ask.on_error {
                        Some(OnError::Any) => true,
                        Some(OnError::Named(wanted)) => *wanted == name,
                        None => false,
                    };
                    if fires {
                        let from = text(7).unwrap_or_else(|| "?".to_owned());
                        let to = text(6).unwrap_or_else(|| "?".to_owned());
                        self.fire(
                            format!("the error {name} from {from} to {to}"),
                            taken.position,
                            taken.arrival_ns,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn fire(&mut self, by: String, at_position: u64, at_ns: u64) {
        if self.fired.is_none() {
            self.fired = Some(Fired {
                by,
                at_position,
                at_ns,
            });
        }
    }

    /// Looks at the time: Fires on a call pending too long or on SIGUSR1, and
    /// ends the recording once `--after` has passed since it fired.
    pub(crate) fn tick(
        &mut self,
        now_ns: u64,
        dump_asked: bool,
        history_done: bool,
    ) -> Option<Stop> {
        if self.fired.is_none() {
            if self.ask.now && history_done {
                self.fire("at once (--now)".to_owned(), self.last_position, now_ns);
            } else if dump_asked {
                self.fire("SIGUSR1".to_owned(), self.last_position, now_ns);
            } else if let Some(limit) = self.ask.on_pending {
                let late = self
                    .pending
                    .iter()
                    .filter(|(_, w)| now_ns.saturating_sub(w.arrival_ns) > nanos(limit))
                    .min_by_key(|(_, w)| w.arrival_ns);
                if let Some(((caller, serial), w)) = late {
                    let waited = now_ns.saturating_sub(w.arrival_ns) / 1_000_000;
                    let by = format!(
                        "the call {} from {caller} (serial {serial}), with no reply after {waited} ms",
                        w.what
                    );
                    self.fire(by, self.last_position, now_ns);
                }
            }
        }
        let fired = self.fired.as_ref()?;
        (now_ns >= fired.at_ns.saturating_add(nanos(self.ask.after))).then_some(Stop::Triggered)
    }

    /// The ring's own record, for the capture.
    pub(crate) fn report(&self) -> Record {
        let fired = self.fired.as_ref();
        instrument::DESCRIPTOR.record(
            "ring",
            Native::Map(vec![
                (
                    "window_ms".to_owned(),
                    Native::U64(nanos(self.ask.window) / 1_000_000),
                ),
                (
                    "after_ms".to_owned(),
                    Native::U64(nanos(self.ask.after) / 1_000_000),
                ),
                (
                    "triggers".to_owned(),
                    Native::List(self.ask.triggers().into_iter().map(Native::Str).collect()),
                ),
                ("fired".to_owned(), Native::Bool(fired.is_some())),
                (
                    "fired_by".to_owned(),
                    fired.map_or(Native::Null, |f| Native::Str(f.by.clone())),
                ),
                (
                    "fired_at_position".to_owned(),
                    fired.map_or(Native::Null, |f| Native::U64(f.at_position)),
                ),
                (
                    "messages_before".to_owned(),
                    Native::U64(self.kept.len() as u64),
                ),
                (
                    "messages_after".to_owned(),
                    Native::U64(self.after.len() as u64),
                ),
                ("aged_out".to_owned(), Native::U64(self.aged_out)),
                ("no_room".to_owned(), Native::U64(self.not_kept)),
                (
                    "calls_waiting".to_owned(),
                    Native::U64(self.pending.len() as u64),
                ),
                (
                    "calls_not_tracked".to_owned(),
                    Native::U64(self.pending_untracked),
                ),
            ]),
        )
    }

    /// What the ring kept, in the order read: What led up to the trigger,
    /// then what followed it. Nothing when it never fired.
    pub(crate) fn into_records(self) -> Vec<Record> {
        if self.fired.is_none() {
            return Vec::new();
        }
        self.kept
            .into_iter()
            .map(|(_, r)| r)
            .chain(self.after)
            .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
            .collect()
    }
}
