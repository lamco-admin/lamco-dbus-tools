//! The standard capture files, both ways: A pcap or pcapng file of D-Bus
//! messages read into a capture, and a capture's messages written out as
//! pcapng.
//!
//! The toolkit's own capture is the source of truth. A standard file says
//! nothing of which machine or clock its stamps came from, holds no snapshot
//! of who owned which name, and doesn't say what its writer was asked to
//! record. An import says so, and an export says what it couldn't carry.

use std::fmt::Write;
use std::path::Path;

use crate::capture::{CAPTURE_SCHEMA_VERSION, Capture, OutcomeStatus};
use crate::mechanism::instrument;
use crate::mechanism::messages::{self, Bodies, Seen};
use crate::record::{Kind, Native, Record};
use crate::timing::{self, ClockIdentity, ClockSource, MeasuredDuration, Stamp};
use crate::transport::pcap::{self, PcapWriter};
use crate::transport::wire::{self, Field, Header, Order, Value};

/// A record for each packet, and how many packets were cut short.
fn records_of(read: &pcap::Read, bodies: Bodies) -> (Vec<Record>, u64) {
    let mut records = Vec::with_capacity(read.packets.len());
    let mut truncated = 0_u64;
    for (i, packet) in read.packets.iter().enumerate() {
        let position = i as u64;
        let seen = Seen {
            bytes: &packet.bytes,
            position,
            live: None,
            packet: Some(position),
        };
        let mut payload = messages::payload(&seen, bodies);
        if packet.truncated {
            truncated += 1;
            if let Native::Map(fields) = &mut payload {
                fields.push(("truncated".to_owned(), Native::Bool(true)));
            }
        }
        let mut record = Record::observed_at(
            (messages::DESCRIPTOR.id, messages::DESCRIPTOR.prefix),
            "message",
            Kind::Event,
            payload,
            timing::monotonic_now_ns(),
        );
        record.stamps = packet
            .wall_ns
            .map(|ns| Stamp {
                clock: ClockSource::Wall,
                value_ns: ns,
                role: "written by the capturing tool".to_owned(),
            })
            .into_iter()
            .collect();
        records.push(record);
    }
    (records, truncated)
}

/// Reads a pcap or pcapng file of D-Bus messages into a capture.
pub(crate) fn import(path: &Path, bodies: Bodies) -> Result<Capture, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    import_bytes(&bytes, path, bodies)
}

/// Reads the bytes of a pcap or pcapng file into a capture. `path` names
/// where they came from, for the capture and its messages.
pub(crate) fn import_bytes(bytes: &[u8], path: &Path, bodies: Bodies) -> Result<Capture, String> {
    let read = pcap::read(bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let began = Stamp::instrument_now("started");
    let (mut records, truncated) = records_of(&read, bodies);
    let stamps: Vec<u64> = read.packets.iter().filter_map(|p| p.wall_ns).collect();
    let window = match (stamps.first(), stamps.last()) {
        (Some(&first), Some(&last)) => MeasuredDuration::between(
            Stamp {
                clock: ClockSource::Wall,
                value_ns: first,
                role: "first packet".to_owned(),
            },
            Stamp {
                clock: ClockSource::Wall,
                value_ns: last,
                role: "last packet".to_owned(),
            },
        ),
        _ => MeasuredDuration::between(began.clone(), began.clone()),
    };
    let application = read
        .application
        .clone()
        .unwrap_or_else(|| "a writer the file doesn't name".to_owned());
    let mut detail = format!(
        "Imported from {} ({}, written by {application}): {} messages. Their stamps are that writer's wall clock, \
         which can jump, and the file says nothing of which machine it ran on. It holds no snapshot of who owned \
         which name and doesn't say what its writer was asked to record.",
        path.display(),
        read.form,
        records.len(),
    );
    if read.other_links > 0 {
        let _ = write!(
            detail,
            " {} packets of another link type were left out.",
            read.other_links
        );
    }
    if truncated > 0 {
        let _ = write!(
            detail,
            " {truncated} were cut short by the writer's length limit, and their bodies are partial."
        );
    }
    records.push(instrument::DESCRIPTOR.record(
        "import",
        Native::Map(vec![
            ("file".to_owned(), Native::Str(path.display().to_string())),
            ("form".to_owned(), Native::Str(read.form.to_owned())),
            (
                "application".to_owned(),
                read.application.map_or(Native::Null, Native::Str),
            ),
            ("messages".to_owned(), Native::U64(stamps.len() as u64)),
            ("other_links".to_owned(), Native::U64(read.other_links)),
            ("truncated".to_owned(), Native::U64(truncated)),
            ("bodies".to_owned(), Native::Str(bodies.label().to_owned())),
        ]),
    ));
    let count = records.len() - 1;
    Ok(Capture {
        schema_version: CAPTURE_SCHEMA_VERSION.to_owned(),
        tool: "dbustell".to_owned(),
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        timestamp: Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, false)),
        host: None,
        // The file's stamps are its writer's wall clock, on a machine the
        // file doesn't name: This machine's identity would tell a lens they
        // could be set against its own recordings, which they can't.
        clock: ClockIdentity {
            machine_id: None,
            boot_id: None,
            instrument_clock_id: None,
        },
        window,
        instrument: None,
        environment: None,
        dissectors: vec![messages::DESCRIPTOR.outcome(
            OutcomeStatus::Ran,
            count,
            Some(detail),
            began,
        )],
        records,
        stream: None,
    })
}

/// What an export wrote and what it couldn't.
#[derive(Debug, Default)]
pub(crate) struct Exported {
    pub written: u64,
    /// Messages whose bodies weren't kept as bytes, left out.
    pub no_body: u64,
    /// Messages whose header the capture couldn't give, left out.
    pub no_header: u64,
    /// Header fields of a type this build doesn't know, left out.
    pub fields_left_out: u64,
    /// What the stamps are.
    pub stamps: String,
    /// The recording also wrote a file beside it, which holds the exact bytes.
    pub had_file_beside: bool,
}

fn u32_at(payload: &Native, key: &str) -> Option<u32> {
    payload
        .get(key)
        .and_then(Native::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

fn raw_at(payload: &Native, key: &str) -> Option<u32> {
    payload
        .get(key)
        .and_then(|v| v.get("raw"))
        .and_then(Native::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

/// The header a message record states, its fields in the specification's order.
fn header_of(payload: &Native) -> Option<Header> {
    let order = match payload.get("byte_order").and_then(Native::as_str) {
        Some("big") => Order::Big,
        _ => Order::Little,
    };
    let mut fields = Vec::new();
    for (code, name, sig) in wire::KNOWN {
        let value = match *sig {
            "u" => u32_at(payload, name).map(Value::U32),
            _ => payload
                .get(name)
                .and_then(Native::as_str)
                .filter(|t| !(*name == "signature" && t.is_empty()))
                .map(|t| Value::Text(t.to_owned())),
        };
        if let Some(value) = value {
            fields.push(Field {
                code: *code,
                signature: (*sig).to_owned(),
                value,
            });
        }
    }
    Some(Header {
        order,
        kind: u8::try_from(raw_at(payload, "type")?).ok()?,
        flags: u8::try_from(raw_at(payload, "flags")?).ok()?,
        version: u8::try_from(u32_at(payload, "protocol_version").unwrap_or(1)).ok()?,
        body_len: u32_at(payload, "body_bytes")?,
        serial: u32_at(payload, "serial")?,
        fields,
        body_offset: 0,
    })
}

/// The wall clock less the instrument's clock, from the capture's own end:
/// Its timestamp, on the wall clock, and its window's end, on the
/// instrument's. One offset for the whole capture.
fn wall_offset(capture: &Capture) -> Option<i128> {
    let end = chrono::DateTime::parse_from_rfc3339(capture.timestamp.as_deref()?).ok()?;
    let end_ns = i128::from(end.timestamp_nanos_opt()?);
    (capture.window.end.clock == ClockSource::InstrumentArrival)
        .then(|| end_ns - i128::from(capture.window.end.value_ns))
}

/// Writes a capture's messages to a pcapng file.
pub(crate) fn export(capture: &Capture, out: &Path) -> Result<Exported, String> {
    let offset = wall_offset(capture);
    let mut file = PcapWriter::create(
        out,
        &format!("dbustell {}", env!("CARGO_PKG_VERSION")),
        "Exported by dbustell from a capture in its own format, which is the source of truth. Each message was \
         rebuilt from its record: The header from its fields, in the order the specification numbers them, and the \
         body from its bytes. A sender may have written the fields in another order, so the bytes can differ from \
         the ones sent while every value is the same.",
    )
    .map_err(|e| format!("creating {}: {e}", out.display()))?;
    let mut done = Exported::default();
    for record in capture
        .records
        .iter()
        .filter(|r| r.mechanism_id == messages::DESCRIPTOR.id)
    {
        let payload = &record.payload;
        done.had_file_beside |= payload.get("packet").is_some();
        let Some(header) = header_of(payload) else {
            done.no_header += 1;
            continue;
        };
        let body = match payload.get("body_raw") {
            Some(Native::Bytes(bytes)) => bytes.clone(),
            _ if header.body_len == 0 => Vec::new(),
            _ => {
                done.no_body += 1;
                continue;
            }
        };
        let (bytes, left_out) = wire::build(&header, &body)?;
        done.fields_left_out += left_out as u64;
        let wall = record
            .stamps
            .iter()
            .find(|s| s.clock == ClockSource::Wall)
            .map(|s| s.value_ns)
            .or_else(|| {
                offset
                    .and_then(|o| u64::try_from(i128::from(record.instrument_arrival_ns) + o).ok())
            })
            .unwrap_or(0);
        let position = payload
            .get("position")
            .and_then(Native::as_u64)
            .unwrap_or(done.written);
        file.packet(wall, &bytes, &format!("position {position}"))
            .map_err(|e| format!("writing {}: {e}", out.display()))?;
        done.written += 1;
    }
    file.flush()
        .map_err(|e| format!("writing {}: {e}", out.display()))?;
    done.stamps = match offset {
        Some(_) => "Each message's arrival on the recorder's clock, turned into the wall clock with the one offset the \
                    capture's own end gives."
            .to_owned(),
        None => "The stamps the capture holds on the wall clock, or none.".to_owned(),
    };
    Ok(done)
}
