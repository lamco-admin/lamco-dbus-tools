//! The acts of `dbusdo`, each sent on one connection the chain keeps, and
//! each recorded with its stamps at the caller: When it was sent, and when
//! its answer came.
//!
//! A call's figure at the caller runs from just before it was sent to just
//! after its answer was read. It holds both trips across the socket, the
//! bus's work and the service's, and is never pooled with a monitor's.

use std::time::Duration;

use futures_util::StreamExt;
use zbus::message::{Flags, Type};
use zbus::{Message, MessageStream};

use crate::drive::args;
use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Kind, Native, Record};
use crate::timing::{self, ClockSource, Stamp};
use crate::transport::bus::{Bus, Target, native_of};

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "driver-acts",
    prefix: "driver.acts",
    layer: Layer::Drive,
    transport: "dbus",
};

/// A call as the chain gives it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CallAsk {
    pub destination: String,
    pub path: String,
    pub interface: Option<String>,
    pub member: String,
    pub signature: String,
    pub args: Vec<String>,
    pub repeat: u32,
    pub interval: Duration,
    pub timeout: Duration,
    pub no_auto_start: bool,
    /// The call fails when the 99th percentile at the caller is over this.
    pub max_p99: Option<Duration>,
}

/// What the chain's acts share: The bus, its connection, the runtime, and
/// the records.
pub(crate) struct Ctx {
    pub target: Target,
    runtime: Option<tokio::runtime::Runtime>,
    bus: Option<Bus>,
    pub records: Vec<Record>,
    pub started: Stamp,
}

impl Ctx {
    pub(crate) fn new(target: Target) -> Self {
        Self {
            target,
            runtime: None,
            bus: None,
            records: Vec::new(),
            started: Stamp::instrument_now("started"),
        }
    }

    /// The runtime and the connection, made the first time an act needs them.
    pub(crate) fn ready(&mut self) -> Result<(&tokio::runtime::Runtime, &Bus), String> {
        if self.runtime.is_none() {
            self.runtime = Some(
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?,
            );
        }
        let runtime = self.runtime.as_ref().expect("made above");
        if self.bus.is_none() {
            self.bus = Some(
                runtime
                    .block_on(Bus::connect(self.target.clone()))
                    .map_err(|f| f.message)?,
            );
        }
        Ok((runtime, self.bus.as_ref().expect("made above")))
    }

    /// Sends `msg` and waits for its answer, by its serial.
    pub(crate) fn send_and_wait(
        &mut self,
        msg: &Message,
        timeout: Duration,
    ) -> Result<Exchange, String> {
        let (runtime, bus) = self.ready()?;
        let conn = bus.connection().clone();
        runtime.block_on(send_and_wait(&conn, msg, timeout))
    }

    /// Sends `msg`, which has no answer.
    pub(crate) fn send(&mut self, msg: &Message) -> Result<(), String> {
        let (runtime, bus) = self.ready()?;
        runtime
            .block_on(bus.connection().send(msg))
            .map_err(|e| format!("sending: {e}"))
    }

    /// The connection's unique name, when it has one.
    pub(crate) fn unique_name(&self) -> Option<String> {
        self.bus.as_ref().and_then(Bus::unique_name)
    }
}

/// How one call ended.
#[derive(Debug, Clone)]
pub(crate) enum Answer {
    Reply(Native),
    Error(String, String),
    TimedOut,
}

/// One call sent and answered.
#[derive(Debug, Clone)]
pub(crate) struct Exchange {
    pub serial: u32,
    pub sent_ns: u64,
    pub answered_ns: Option<u64>,
    pub answer: Answer,
    /// Messages that carried the call's serial as a reply serial and weren't
    /// its answer: Not a method return or an error, or not from the
    /// connection called. Each was left, as libdbus 1.16.6 leaves them
    /// (CVE-2026-143951), and counted.
    pub not_answers: u32,
}

fn builder(ask: &CallAsk) -> zbus::message::Builder<'_> {
    let mut b = Message::method_call(ask.path.as_str(), ask.member.as_str())
        .destination(ask.destination.as_str());
    if let Some(i) = &ask.interface {
        b = b.interface(i.as_str());
    }
    if ask.no_auto_start {
        b = b.with_flags(Flags::NO_AUTO_START);
    }
    b
}

fn build(ask: &CallAsk) -> Result<Message, String> {
    let b = builder(ask);
    let msg = if ask.signature.is_empty() {
        b.build(&())
    } else {
        let (values, _) = args::values(&ask.signature, &ask.args)?;
        b.build(&args::body(&ask.signature, values)?)
    };
    msg.map_err(|e| format!("building the call: {e}"))
}

/// Whether a message from `from` may answer a call to `destination`, where
/// that can be known without asking the bus: The bus answers for itself and a
/// unique name for itself. A well-known name's owner isn't asked, since that
/// would be another call; the bus routes the answer, and every bus measured
/// (dbus-daemon 1.16.2 and 1.16.6, dbus-broker 37) drops a return from any
/// connection but the one called. libdbus 1.16.6 checks no more than that.
fn from_the_called(destination: Option<&str>, from: Option<&str>) -> bool {
    match destination {
        Some(d) if d == crate::transport::bus::DRIVER || d.starts_with(':') => from == Some(d),
        _ => true,
    }
}

/// Sends `msg` and waits for its answer: A method return or an error that
/// carries its serial and comes from the connection called. Anything else
/// carrying the serial is counted and left, as libdbus 1.16.6 leaves it.
async fn send_and_wait(
    conn: &zbus::Connection,
    msg: &Message,
    timeout: Duration,
) -> Result<Exchange, String> {
    let serial = msg.primary_header().serial_num().get();
    let destination = msg.header().destination().map(ToString::to_string);
    let mut stream = MessageStream::from(conn);
    let mut not_answers = 0_u32;
    let sent_ns = timing::monotonic_now_ns();
    conn.send(msg).await.map_err(|e| format!("sending: {e}"))?;
    let wait = async {
        while let Some(next) = stream.next().await {
            let Ok(m) = next else { continue };
            let h = m.header();
            if h.reply_serial().map(std::num::NonZeroU32::get) != Some(serial) {
                continue;
            }
            let answered_ns = timing::monotonic_now_ns();
            if !matches!(h.message_type(), Type::MethodReturn | Type::Error)
                || !from_the_called(
                    destination.as_deref(),
                    h.sender().map(zbus::names::UniqueName::as_str),
                )
            {
                not_answers += 1;
                continue;
            }
            return if h.message_type() == Type::Error {
                let name = h.error_name().map(ToString::to_string).unwrap_or_default();
                let text = m.body().deserialize::<String>().unwrap_or_default();
                Some((answered_ns, Answer::Error(name, text)))
            } else {
                let body = m.body();
                let value = if body.is_empty() {
                    Native::List(Vec::new())
                } else {
                    body.deserialize::<zbus::Structure<'_>>().map_or_else(
                        |e| Native::not_read(e.to_string()),
                        |s| native_of(&zbus::Variant::Structure(s)),
                    )
                };
                Some((answered_ns, Answer::Reply(value)))
            };
        }
        None
    };
    Ok(match tokio::time::timeout(timeout, wait).await {
        Ok(Some((answered_ns, answer))) => Exchange {
            serial,
            sent_ns,
            answered_ns: Some(answered_ns),
            answer,
            not_answers,
        },
        Ok(None) | Err(_) => Exchange {
            serial,
            sent_ns,
            answered_ns: None,
            answer: Answer::TimedOut,
            not_answers,
        },
    })
}

fn text(v: Option<&str>) -> Native {
    v.map_or(Native::Null, |s| Native::Str(s.to_owned()))
}

/// The record of one sent call.
fn call_record(
    member: &str,
    ask: &CallAsk,
    sender: Option<&str>,
    sent: &Exchange,
    index: u32,
) -> Record {
    let (outcome, error, reply) = match &sent.answer {
        Answer::Reply(v) => ("reply", Native::Null, v.clone()),
        Answer::Error(name, message) => (
            "error",
            Native::Map(vec![
                ("name".to_owned(), Native::Str(name.clone())),
                ("message".to_owned(), Native::Str(message.clone())),
            ]),
            Native::Null,
        ),
        Answer::TimedOut => ("timed_out", Native::Null, Native::Null),
    };
    let mut r = Record::observed_at(
        (DESCRIPTOR.id, DESCRIPTOR.prefix),
        member,
        Kind::Event,
        Native::Map(vec![
            (
                "destination".to_owned(),
                Native::Str(ask.destination.clone()),
            ),
            ("path".to_owned(), Native::Str(ask.path.clone())),
            ("interface".to_owned(), text(ask.interface.as_deref())),
            ("member".to_owned(), Native::Str(ask.member.clone())),
            ("signature".to_owned(), Native::Str(ask.signature.clone())),
            ("sender".to_owned(), text(sender)),
            // The process that sent it, which the kernel's stamps name.
            ("pid".to_owned(), Native::U32(std::process::id())),
            ("serial".to_owned(), Native::U32(sent.serial)),
            ("repeat_index".to_owned(), Native::U32(index)),
            ("no_auto_start".to_owned(), Native::Bool(ask.no_auto_start)),
            ("outcome".to_owned(), Native::Str(outcome.to_owned())),
            ("error".to_owned(), error),
            ("reply".to_owned(), reply),
            (
                "took_ns".to_owned(),
                sent.answered_ns.map_or(Native::Null, |a| {
                    Native::U64(a.saturating_sub(sent.sent_ns))
                }),
            ),
            ("not_answers".to_owned(), Native::U32(sent.not_answers)),
        ]),
        sent.sent_ns,
    );
    r.stamps = std::iter::once(Stamp {
        clock: ClockSource::InstrumentArrival,
        value_ns: sent.sent_ns,
        role: "sent".to_owned(),
    })
    .chain(sent.answered_ns.map(|a| Stamp {
        clock: ClockSource::InstrumentArrival,
        value_ns: a,
        role: "answered".to_owned(),
    }))
    .collect();
    r
}

/// Runs a call, `repeat` times, and prints its answer or its distribution.
pub(crate) fn call(ctx: &mut Ctx, ask: &CallAsk, quiet: bool) -> Result<(), String> {
    let (runtime, bus) = ctx.ready()?;
    let sender = bus.unique_name();
    let conn = bus.connection().clone();
    let mut records = Vec::new();
    let mut lengths = Vec::new();
    let mut last = None;
    let mut failures = 0;
    for i in 0..ask.repeat.max(1) {
        if i > 0 && !ask.interval.is_zero() {
            std::thread::sleep(ask.interval);
        }
        let msg = build(ask)?;
        let sent = runtime.block_on(send_and_wait(&conn, &msg, ask.timeout))?;
        if let Some(a) = sent.answered_ns {
            lengths.push(a.saturating_sub(sent.sent_ns));
        }
        if !matches!(sent.answer, Answer::Reply(_)) {
            failures += 1;
        }
        records.push(call_record("call", ask, sender.as_deref(), &sent, i));
        last = Some(sent);
    }
    ctx.records.extend(records);
    let last = last.expect("at least one call");
    if !quiet {
        if ask.repeat <= 1 {
            match &last.answer {
                Answer::Reply(v) => println!("{}", v.to_text()),
                Answer::Error(name, message) => println!("{name}: {message}"),
                Answer::TimedOut => println!("no answer in {} s", ask.timeout.as_secs_f64()),
            }
            if let Some(a) = last.answered_ns {
                eprintln!(
                    "answered in {} at the caller",
                    crate::lens::calls::span(a.saturating_sub(last.sent_ns))
                );
            }
        } else if let Some(d) = timing::Distribution::of_lengths(&lengths) {
            use crate::lens::calls::span;
            println!(
                "{} calls, {} answered, {failures} not with a reply. At the caller: min {}, median {}, 95th {}, 99th {}, \
                 max {}",
                ask.repeat,
                lengths.len(),
                span(d.min_ns),
                span(d.median_ns),
                span(d.p95_ns),
                span(d.p99_ns),
                span(d.max_ns)
            );
        }
    }
    match (&last.answer, failures) {
        (_, 0) => over_the_limit(ask, &lengths),
        (Answer::Error(name, message), _) => Err(format!("{name}: {message}")),
        (Answer::TimedOut, _) => Err(format!("no answer in {} s", ask.timeout.as_secs_f64())),
        (Answer::Reply(_), n) => Err(format!(
            "{n} of the {} calls weren't answered with a reply",
            ask.repeat
        )),
    }
}

/// The call's failure when its 99th percentile at the caller is over the
/// limit it was given.
fn over_the_limit(ask: &CallAsk, lengths: &[u64]) -> Result<(), String> {
    use crate::lens::calls::span;
    let (Some(limit), Some(d)) = (ask.max_p99, timing::Distribution::of_lengths(lengths)) else {
        return Ok(());
    };
    let limit_ns = u64::try_from(limit.as_nanos()).unwrap_or(u64::MAX);
    if d.p99_ns > limit_ns {
        Err(format!(
            "the 99th percentile at the caller, {}, is over the limit of {} ({} calls)",
            span(d.p99_ns),
            span(limit_ns),
            lengths.len()
        ))
    } else {
        Ok(())
    }
}

/// A signal as the chain gives it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EmitAsk {
    pub destination: Option<String>,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub signature: String,
    pub args: Vec<String>,
}

pub(crate) fn emit(ctx: &mut Ctx, ask: &EmitAsk) -> Result<(), String> {
    let (runtime, bus) = ctx.ready()?;
    let sender = bus.unique_name();
    let mut b = Message::signal(
        ask.path.as_str(),
        ask.interface.as_str(),
        ask.member.as_str(),
    );
    if let Some(d) = &ask.destination {
        b = b.destination(d.as_str());
    }
    let msg = if ask.signature.is_empty() {
        b.build(&())
    } else {
        let (values, _) = args::values(&ask.signature, &ask.args)?;
        b.build(&args::body(&ask.signature, values)?)
    }
    .map_err(|e| format!("building the signal: {e}"))?;
    let serial = msg.primary_header().serial_num().get();
    let sent_ns = timing::monotonic_now_ns();
    runtime
        .block_on(bus.connection().send(&msg))
        .map_err(|e| format!("sending: {e}"))?;
    let mut r = DESCRIPTOR.record(
        "emit",
        Native::Map(vec![
            ("destination".to_owned(), text(ask.destination.as_deref())),
            ("path".to_owned(), Native::Str(ask.path.clone())),
            ("interface".to_owned(), Native::Str(ask.interface.clone())),
            ("member".to_owned(), Native::Str(ask.member.clone())),
            ("signature".to_owned(), Native::Str(ask.signature.clone())),
            ("sender".to_owned(), text(sender.as_deref())),
            ("serial".to_owned(), Native::U32(serial)),
        ]),
    );
    r.stamps = vec![Stamp {
        clock: ClockSource::InstrumentArrival,
        value_ns: sent_ns,
        role: "sent".to_owned(),
    }];
    ctx.records.push(r);
    Ok(())
}

/// Sets a property through `org.freedesktop.DBus.Properties.Set`.
pub(crate) fn set(
    ctx: &mut Ctx,
    destination: &str,
    path: &str,
    interface: &str,
    property: &str,
    signature: &str,
    value: &[String],
) -> Result<(), String> {
    let mut words = vec![
        interface.to_owned(),
        property.to_owned(),
        signature.to_owned(),
    ];
    words.extend(value.iter().cloned());
    let ask = CallAsk {
        destination: destination.to_owned(),
        path: path.to_owned(),
        interface: Some("org.freedesktop.DBus.Properties".to_owned()),
        member: "Set".to_owned(),
        signature: "ssv".to_owned(),
        args: words,
        repeat: 1,
        interval: Duration::ZERO,
        timeout: Duration::from_secs(25),
        no_auto_start: false,
        max_p99: None,
    };
    let (runtime, bus) = ctx.ready()?;
    let sender = bus.unique_name();
    let conn = bus.connection().clone();
    let sent = runtime.block_on(send_and_wait(&conn, &build(&ask)?, ask.timeout))?;
    ctx.records
        .push(call_record("set", &ask, sender.as_deref(), &sent, 0));
    match sent.answer {
        Answer::Reply(_) => Ok(()),
        Answer::Error(name, message) => Err(format!("{name}: {message}")),
        Answer::TimedOut => Err("no answer in 25 s".to_owned()),
    }
}

/// The bus's answer to `RequestName`, by its number.
fn request_name_reply(code: u32) -> &'static str {
    match code {
        1 => "primary_owner",
        2 => "in_queue",
        3 => "exists",
        4 => "already_owner",
        _ => "unknown",
    }
}

/// Holds a name for a time, then gives it up.
pub(crate) fn own(ctx: &mut Ctx, name: &str, hold: Duration, replace: bool) -> Result<(), String> {
    let (runtime, bus) = ctx.ready()?;
    let conn = bus.connection().clone();
    let flags: u32 = if replace { 2 } else { 0 } | 4;
    let asked_ns = timing::monotonic_now_ns();
    let reply = runtime.block_on(conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "RequestName",
        &(name, flags),
    ));
    let code: u32 = match reply {
        Ok(m) => m.body().deserialize().map_err(|e| e.to_string())?,
        Err(e) => return Err(format!("RequestName {name}: {e}")),
    };
    let taken = code == 1 || code == 4;
    if taken {
        std::thread::sleep(hold);
        let _ = runtime.block_on(conn.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ReleaseName",
            &(name,),
        ));
    }
    let mut r = DESCRIPTOR.record(
        "own",
        Native::Map(vec![
            ("name".to_owned(), Native::Str(name.to_owned())),
            ("replace".to_owned(), Native::Bool(replace)),
            (
                "reply".to_owned(),
                Native::Str(request_name_reply(code).to_owned()),
            ),
            (
                "held_ns".to_owned(),
                if taken {
                    Native::U64(u64::try_from(hold.as_nanos()).unwrap_or(u64::MAX))
                } else {
                    Native::Null
                },
            ),
        ]),
    );
    r.stamps = vec![Stamp {
        clock: ClockSource::InstrumentArrival,
        value_ns: asked_ns,
        role: "asked".to_owned(),
    }];
    ctx.records.push(r);
    if taken {
        Ok(())
    } else {
        Err(format!(
            "{name} wasn't taken: the bus answered {}",
            request_name_reply(code)
        ))
    }
}

/// Starts a service by its name and times it from the request to the name
/// having an owner.
pub(crate) fn start(
    ctx: &mut Ctx,
    name: &str,
    timeout: Duration,
    quiet: bool,
) -> Result<(), String> {
    let (runtime, bus) = ctx.ready()?;
    let conn = bus.connection().clone();
    let rule = format!(
        "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{name}'"
    );
    let outcome = runtime.block_on(async {
        let owners = MessageStream::for_match_rule(rule.as_str(), &conn, None)
            .await
            .map_err(|e| e.to_string())?;
        // The name's owner, stamped as its change arrives. The bus answers
        // StartServiceByName once the name is taken, so the change usually
        // comes first, and it's watched for while the call is out.
        let owned = async move {
            let mut owners = owners;
            while let Some(Ok(m)) = owners.next().await {
                if let Ok((_, _, new)) = m.body().deserialize::<(String, String, String)>()
                    && !new.is_empty()
                {
                    return Some(timing::monotonic_now_ns());
                }
            }
            None
        };
        tokio::pin!(owned);
        let asked_ns = timing::monotonic_now_ns();
        let call = async {
            let reply = conn
                .call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "StartServiceByName",
                    &(name, 0_u32),
                )
                .await;
            (reply, timing::monotonic_now_ns())
        };
        tokio::pin!(call);
        let mut owned_ns = None;
        let (reply, replied_ns) = tokio::select! {
            answered = &mut call => answered,
            seen = &mut owned => {
                owned_ns = seen;
                call.await
            }
        };
        let code: Result<u32, String> = reply
            .map_err(|e| e.to_string())
            .and_then(|m| m.body().deserialize().map_err(|e| e.to_string()));
        // A service already running answers 2, and no change comes.
        if owned_ns.is_none() && code == Ok(1) {
            let left =
                timeout.saturating_sub(Duration::from_nanos(replied_ns.saturating_sub(asked_ns)));
            owned_ns = tokio::time::timeout(left, owned).await.ok().flatten();
        }
        Ok::<_, String>((asked_ns, replied_ns, code, owned_ns))
    })?;
    let (asked_ns, replied_ns, code, owned_ns) = outcome;
    let mut r = DESCRIPTOR.record(
        "start",
        Native::Map(vec![
            ("name".to_owned(), Native::Str(name.to_owned())),
            (
                "reply".to_owned(),
                match &code {
                    Ok(1) => Native::Str("started".to_owned()),
                    Ok(2) => Native::Str("already_running".to_owned()),
                    Ok(n) => Native::U32(*n),
                    Err(e) => Native::Map(vec![("error".to_owned(), Native::Str(e.clone()))]),
                },
            ),
            (
                "to_reply_ns".to_owned(),
                Native::U64(replied_ns.saturating_sub(asked_ns)),
            ),
            (
                "to_owner_ns".to_owned(),
                owned_ns.map_or(Native::Null, |o| Native::U64(o.saturating_sub(asked_ns))),
            ),
        ]),
    );
    r.stamps = vec![Stamp {
        clock: ClockSource::InstrumentArrival,
        value_ns: asked_ns,
        role: "asked".to_owned(),
    }];
    ctx.records.push(r);
    if !quiet && let (Ok(1), Some(o)) = (&code, owned_ns) {
        println!(
            "{name} started; its name had an owner {} after the request",
            crate::lens::calls::span(o.saturating_sub(asked_ns))
        );
    }
    match code {
        Ok(1 | 2) => Ok(()),
        Ok(n) => Err(format!("StartServiceByName {name} answered {n}")),
        Err(e) => Err(format!("StartServiceByName {name}: {e}")),
    }
}
