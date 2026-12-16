//! `replay` and `load`: A recording's calls sent again, and traffic made at
//! a stated rate.

use std::time::{Duration, Instant};

use zbus::Message;

use crate::capture::Capture;
use crate::drive::act::{Answer, Ctx};
use crate::lens::traffic::{self, BUS, Kind};
use crate::record::Native;
use crate::timing::{self, ClockSource, Stamp};

/// What `replay` was asked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReplayAsk {
    pub path: std::path::PathBuf,
    /// A divisor of the recorded gaps; `None` sends one after another.
    pub speed: Option<f64>,
    /// Only the calls to this destination.
    pub service: Option<String>,
}

/// One recorded call, ready to send again.
struct Recorded {
    record: usize,
    at_ns: u64,
    destination: String,
    path: String,
    interface: Option<String>,
    member: String,
    flags: u64,
    signature: String,
    body: Vec<u8>,
    big_endian: bool,
    /// How the original ended: `reply`, an error name, or nothing seen.
    then: Option<String>,
}

fn recorded_calls(capture: &Capture, only: Option<&str>) -> (Vec<Recorded>, usize, usize) {
    let t = traffic::read(capture);
    let calls = crate::lens::calls::of(&t);
    let (mut out, mut no_body, mut unique) = (Vec::new(), 0, 0);
    for p in &calls.pairs {
        let m = p.call;
        let Some(dest) = m.destination.clone() else {
            continue;
        };
        if dest == BUS || only.is_some_and(|o| o != dest) {
            continue;
        }
        if dest.starts_with(':') {
            unique += 1;
            continue;
        }
        let r = &capture.records[m.record];
        let body = match r.field("body_raw") {
            Some(Native::Bytes(b)) => b.clone(),
            _ if m.body_bytes == Some(0) => Vec::new(),
            _ => {
                no_body += 1;
                continue;
            }
        };
        let then = p.answer.map(|a| {
            if a.kind == Kind::Error {
                a.error_name.clone().unwrap_or_default()
            } else {
                "reply".to_owned()
            }
        });
        out.push(Recorded {
            record: m.record,
            at_ns: m.at_ns,
            destination: dest,
            path: m.path.clone().unwrap_or_else(|| "/".to_owned()),
            interface: m.interface.clone(),
            member: m.member.clone().unwrap_or_default(),
            flags: m.flags,
            signature: r
                .field("signature")
                .and_then(Native::as_str)
                .unwrap_or("")
                .to_owned(),
            body,
            big_endian: r.field("byte_order").and_then(Native::as_str) == Some("big"),
            then,
        });
    }
    (out, no_body, unique)
}

/// The recorded body as values to send again.
fn values_of(c: &Recorded) -> Result<Option<crate::drive::args::Body>, String> {
    if c.signature.is_empty() {
        return Ok(None);
    }
    let endian = if c.big_endian {
        zbus::wire::Endian::Big
    } else {
        zbus::wire::Endian::Little
    };
    let data = zbus::wire::serialized::Data::new(
        c.body.as_slice(),
        zbus::wire::serialized::Context::new(endian, 0),
    );
    let (s, _): (zbus::Structure<'_>, usize) = data
        .deserialize_for_dynamic_signature(format!("({})", c.signature).as_str())
        .map_err(|e| format!("reading the recorded body: {e}"))?;
    let fields: Vec<zbus::Variant<'static>> = s
        .fields()
        .iter()
        .map(|v| v.try_to_owned().map(Into::into).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    crate::drive::args::body(&c.signature, fields).map(Some)
}

fn message_of(c: &Recorded) -> Result<Message, String> {
    let mut b = Message::method_call(c.path.as_str(), c.member.as_str())
        .destination(c.destination.as_str());
    if let Some(i) = &c.interface {
        b = b.interface(i.as_str());
    }
    if c.flags & 2 != 0 {
        b = b.with_flags(zbus::message::Flags::NO_AUTO_START);
    }
    match values_of(c)? {
        Some(body) => b.build(&body),
        None => b.build(&()),
    }
    .map_err(|e| format!("building the call: {e}"))
}

pub(crate) fn replay(ctx: &mut Ctx, ask: &ReplayAsk, quiet: bool) -> Result<(), String> {
    let capture = crate::capture::read(&ask.path).map_err(|f| format!("{f}"))?;
    let (calls, no_body, unique) = recorded_calls(&capture, ask.service.as_deref());
    let began = Instant::now();
    let first = calls.first().map_or(0, |c| c.at_ns);
    let (mut same, mut differ, mut unanswered) = (0, 0, 0);
    for c in &calls {
        if let Some(speed) = ask.speed {
            let due =
                crate::span::at_speed(Duration::from_nanos(c.at_ns.saturating_sub(first)), speed)
                    .ok_or_else(|| format!("The speed {speed} is outside what a replay runs at"))?;
            std::thread::sleep(due.saturating_sub(began.elapsed()));
        }
        let msg = message_of(c)?;
        let exchange = ctx.send_and_wait(&msg, Duration::from_secs(25))?;
        let now = match &exchange.answer {
            Answer::Reply(_) => Some("reply".to_owned()),
            Answer::Error(name, _) => Some(name.clone()),
            Answer::TimedOut => None,
        };
        match (&now, &c.then) {
            (None, _) => unanswered += 1,
            (a, b) if a == b => same += 1,
            _ => differ += 1,
        }
        let mut r = crate::drive::act::DESCRIPTOR.record(
            "replay",
            Native::Map(vec![
                ("recorded".to_owned(), Native::U64(c.record as u64)),
                ("destination".to_owned(), Native::Str(c.destination.clone())),
                ("member".to_owned(), Native::Str(c.member.clone())),
                ("serial".to_owned(), Native::U32(exchange.serial)),
                (
                    "then".to_owned(),
                    c.then.clone().map_or(Native::Null, Native::Str),
                ),
                (
                    "now".to_owned(),
                    now.clone().map_or(Native::Null, Native::Str),
                ),
            ]),
        );
        r.stamps = std::iter::once(Stamp {
            clock: ClockSource::InstrumentArrival,
            value_ns: exchange.sent_ns,
            role: "sent".to_owned(),
        })
        .chain(exchange.answered_ns.map(|a| Stamp {
            clock: ClockSource::InstrumentArrival,
            value_ns: a,
            role: "answered".to_owned(),
        }))
        .collect();
        ctx.records.push(r);
    }
    if !quiet {
        println!(
            "{} calls sent again: {same} ended as they did, {differ} differently, {unanswered} had no answer.",
            calls.len()
        );
    }
    // What was left out is said where it's seen even under -q: Standard error
    // is where a script looks, and it's the reason a replay did less than
    // asked.
    for line in left_out(no_body, unique) {
        if quiet {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }
    if calls.is_empty() {
        return Err(nothing_replayed(ask.service.as_deref(), no_body, unique));
    }
    if differ + unanswered > 0 {
        Err(format!(
            "{} of the calls didn't end as they did",
            differ + unanswered
        ))
    } else {
        Ok(())
    }
}

/// The calls of a recording that were not sent again, and why.
fn left_out(no_body: usize, unique: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if no_body > 0 {
        lines.push(format!(
            "{no_body} left out: Their bodies weren't kept as bytes. Record with --bodies raw to send every call again."
        ));
    }
    if unique > 0 {
        lines.push(format!(
            "{unique} left out: They went to a unique name of the recording's, which no longer exists."
        ));
    }
    lines
}

/// Why a replay that sent nothing is a failure: A replay used as a check
/// that passes without sending a call checks nothing.
fn nothing_replayed(service: Option<&str>, no_body: usize, unique: usize) -> String {
    let why = match (service, no_body + unique) {
        (Some(name), 0) => format!("the recording holds no call to {name}"),
        (None, 0) => "the recording holds no call to a service by name".to_owned(),
        (_, left_out) => format!(
            "the recording's {left_out} call{} couldn't be sent again",
            if left_out == 1 { "" } else { "s" }
        ),
    };
    format!("no call was sent again: {why}")
}

/// Signals at `rate` a second for `length`, each with a body of `size`
/// bytes.
pub(crate) fn load(
    ctx: &mut Ctx,
    rate: f64,
    length: Duration,
    size: usize,
    quiet: bool,
) -> Result<(), String> {
    let blob = vec![0x5a_u8; size];
    let gap = crate::span::from_seconds(1.0 / rate)
        .ok_or_else(|| format!("A rate of {rate} a second is too slow to send at"))?;
    let began_ns = timing::monotonic_now_ns();
    let start = Instant::now();
    let (mut sent, mut late) = (0_u64, 0_u64);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a rate and a length both bounded above 0"
    )]
    let total = (rate * length.as_secs_f64()).round() as u64;
    while sent < total {
        let due = gap.mul_f64(sent as f64);
        let now = start.elapsed();
        if now < due {
            std::thread::sleep(due.saturating_sub(now));
        } else if now > due + gap {
            late += 1;
        }
        let msg = Message::signal(
            "/io/lamco/DbusTools/Load",
            "io.lamco.DbusTools.Load",
            "Tick",
        )
        .build(&(sent, blob.as_slice()))
        .map_err(|e| e.to_string())?;
        ctx.send(&msg)?;
        sent += 1;
    }
    std::thread::sleep(length.saturating_sub(start.elapsed()));
    let took = start.elapsed();
    let achieved = sent as f64 / took.as_secs_f64();
    let mut r = crate::drive::act::DESCRIPTOR.record(
        "load",
        Native::Map(vec![
            ("asked_per_second".to_owned(), Native::F64(rate)),
            ("achieved_per_second".to_owned(), Native::F64(achieved)),
            ("sent".to_owned(), Native::U64(sent)),
            ("body_bytes".to_owned(), Native::U64(size as u64)),
            ("late".to_owned(), Native::U64(late)),
            (
                "took_ns".to_owned(),
                Native::U64(u64::try_from(took.as_nanos()).unwrap_or(u64::MAX)),
            ),
            (
                "interface".to_owned(),
                Native::Str("io.lamco.DbusTools.Load".to_owned()),
            ),
        ]),
    );
    r.stamps = vec![Stamp {
        clock: ClockSource::InstrumentArrival,
        value_ns: began_ns,
        role: "started".to_owned(),
    }];
    ctx.records.push(r);
    if !quiet {
        println!(
            "{sent} signals of {size} bytes in {:.2} s: {achieved:.0} a second, asked {rate:.0}; {late} sent more than a gap late",
            took.as_secs_f64()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replay_that_sent_nothing_says_why() {
        let by_body = nothing_replayed(None, 3, 0);
        assert!(
            by_body.contains("3 calls couldn't be sent again"),
            "{by_body}"
        );
        assert!(nothing_replayed(None, 1, 0).contains("1 call couldn't"));
        assert!(nothing_replayed(Some("com.example.X"), 0, 0).contains("no call to com.example.X"));
        assert!(nothing_replayed(None, 0, 0).contains("no call to a service by name"));
    }

    #[test]
    fn what_was_left_out_is_counted_by_reason() {
        assert_eq!(left_out(0, 0).len(), 0);
        let both = left_out(2, 1);
        assert_eq!(both.len(), 2);
        assert!(both[0].starts_with("2 left out: Their bodies"));
        assert!(both[1].starts_with("1 left out: They went to a unique name"));
    }
}
