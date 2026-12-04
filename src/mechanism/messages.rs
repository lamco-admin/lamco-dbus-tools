//! `bus-messages`: One record for each message a monitor read, with its
//! header as the bus sent it and its body only as asked.
//!
//! The record's one stamp is the instrument's arrival: A D-Bus message
//! carries no time of its own, and the record says so.

use std::fmt::Write;

use sha2::{Digest, Sha256};

use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Kind, Native, Record};
use crate::transport::bus::native_of;
use crate::transport::monitor::Taken;
use crate::transport::wire;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "bus-messages",
    prefix: "bus.messages",
    layer: Layer::Listen,
    transport: "dbus",
};

/// The message types as the specification numbers them.
const TYPES: &[(u32, &str)] = &[
    (1, "method_call"),
    (2, "method_return"),
    (3, "error"),
    (4, "signal"),
];
/// The header flags as the specification numbers them.
const FLAGS: &[(u32, &str)] = &[
    (1, "no_reply_expected"),
    (2, "no_auto_start"),
    (4, "allow_interactive_authorization"),
];

/// The bus's own name, as the sender of what it says itself.
const BUS: &str = "org.freedesktop.DBus";

/// How much of a message's body is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bodies {
    /// Its length. A body can hold a password or a secret.
    Length,
    /// Its length and its SHA-256, which says whether two bodies are the same
    /// and nothing of what's in them.
    Hash,
    /// Its values, decoded.
    Decoded,
    /// Its bytes as the bus sent them, with the byte order they're in. Kept
    /// whole so a reader can decode what this version can't.
    Raw,
}

impl Bodies {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Hash => "hash",
            Self::Decoded => "decoded",
            Self::Raw => "raw",
        }
    }
}

fn text(value: Option<&str>) -> Native {
    value.map_or(Native::Null, |v| Native::Str(v.to_owned()))
}

/// One message as it was seen: Its bytes, where it stood in what was read,
/// and the live message when there is one, whose file descriptors a decoded
/// body needs.
pub(crate) struct Seen<'a> {
    pub bytes: &'a [u8],
    pub position: u64,
    pub live: Option<&'a zbus::Message>,
    /// Its packet in the standard capture file written beside, from 0.
    pub packet: Option<u64>,
}

/// The record of one message a monitor read.
pub(crate) fn record_of(taken: &Taken, bodies: Bodies, packet: Option<u64>) -> Record {
    let seen = Seen {
        bytes: taken.data(),
        position: taken.position,
        live: taken.live(),
        packet,
    };
    Record::observed_at(
        (DESCRIPTOR.id, DESCRIPTOR.prefix),
        "message",
        Kind::Event,
        payload(&seen, bodies),
        taken.arrival_ns,
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// What a message record holds, from the message's own bytes.
pub(crate) fn payload(seen: &Seen<'_>, bodies: Bodies) -> Native {
    let mut fields = vec![
        (
            "message_bytes".to_owned(),
            Native::U64(seen.bytes.len() as u64),
        ),
        ("position".to_owned(), Native::U64(seen.position)),
    ];
    if let Some(packet) = seen.packet {
        fields.push(("packet".to_owned(), Native::U64(packet)));
    }
    let header = match wire::parse(seen.bytes) {
        Ok(header) => header,
        Err(why) => {
            fields.push((
                "header".to_owned(),
                Native::not_read(format!("reading the header: {why}")),
            ));
            return Native::Map(fields);
        }
    };
    let end = header
        .body_offset
        .saturating_add(usize::try_from(header.body_len).unwrap_or(usize::MAX));
    let body = seen
        .bytes
        .get(header.body_offset..end.min(seen.bytes.len()))
        .unwrap_or_default();
    let signature = header.text(8).unwrap_or("");
    let mut head = vec![
        (
            "type".to_owned(),
            Native::enumerated(u32::from(header.kind), TYPES),
        ),
        (
            "flags".to_owned(),
            Native::bitmask(u32::from(header.flags), FLAGS),
        ),
        ("serial".to_owned(), Native::U32(header.serial)),
        (
            "reply_serial".to_owned(),
            header.number(5).map_or(Native::Null, Native::U32),
        ),
        ("sender".to_owned(), text(header.text(7))),
        ("destination".to_owned(), text(header.text(6))),
        ("path".to_owned(), text(header.text(1))),
        ("interface".to_owned(), text(header.text(2))),
        ("member".to_owned(), text(header.text(3))),
        ("error_name".to_owned(), text(header.text(4))),
        ("signature".to_owned(), Native::Str(signature.to_owned())),
        (
            "unix_fds".to_owned(),
            header.number(9).map_or(Native::Null, Native::U32),
        ),
        ("body_bytes".to_owned(), Native::U32(header.body_len)),
        (
            "protocol_version".to_owned(),
            Native::U32(u32::from(header.version)),
        ),
        (
            "byte_order".to_owned(),
            Native::Str(header.order.label().to_owned()),
        ),
        // The protocol gives no time: The only stamp is the one it was seen at.
        ("protocol_time".to_owned(), Native::Null),
    ];
    if let Some(unknown) = unknown_fields(&header) {
        head.push(("unknown_fields".to_owned(), unknown));
    }
    head.append(&mut fields);
    // The bus's own owner changes, and requests to start a service, hold
    // only names, never data, and are decoded whatever was asked: Without
    // them a reader can't follow who owned a name, or what was started.
    let owners = (header.text(7) == Some(BUS) && header.text(3) == Some("NameOwnerChanged"))
        || (header.text(6) == Some(BUS) && header.text(3) == Some("StartServiceByName"));
    if owners && !matches!(bodies, Bodies::Decoded) {
        head.push((
            "body".to_owned(),
            decoded(seen, body, signature, header.order),
        ));
    }
    // What a session sets in the activation environment: The variables'
    // names, never their values, which can hold tokens and paths. Without
    // them a reader can't tell what a service started earlier lacks.
    if header.text(6) == Some(BUS) && header.text(3) == Some("UpdateActivationEnvironment") {
        head.push(activation_variables(seen, body, signature, header.order));
    }
    match bodies {
        Bodies::Length => {}
        Bodies::Hash => head.push((
            "body_sha256".to_owned(),
            Native::Str(hex(&Sha256::digest(body))),
        )),
        Bodies::Raw => head.push(("body_raw".to_owned(), Native::Bytes(body.to_vec()))),
        Bodies::Decoded if body.is_empty() => {
            head.push(("body".to_owned(), Native::List(Vec::new())));
        }
        Bodies::Decoded => head.push((
            "body".to_owned(),
            decoded(seen, body, signature, header.order),
        )),
    }
    Native::Map(head)
}

/// The header fields this build doesn't know, as they were sent.
fn unknown_fields(header: &wire::Header) -> Option<Native> {
    let unknown: Vec<Native> = header
        .unknown()
        .map(|f| {
            Native::Map(vec![
                ("code".to_owned(), Native::U32(u32::from(f.code))),
                ("signature".to_owned(), Native::Str(f.signature.clone())),
                (
                    "value".to_owned(),
                    match &f.value {
                        wire::Value::Text(t) => Native::Str(t.clone()),
                        wire::Value::U32(n) => Native::U32(*n),
                        wire::Value::Other(b) => Native::Bytes(b.clone()),
                    },
                ),
            ])
        })
        .collect();
    (!unknown.is_empty()).then_some(Native::List(unknown))
}

/// A body's values. A live message is decoded with its file descriptors; a
/// message read from a file has none, and a descriptor in it is not read.
fn decoded(seen: &Seen<'_>, body: &[u8], signature: &str, order: wire::Order) -> Native {
    let structure = |s: zbus::Structure<'_>| native_of(&zbus::Variant::Structure(s));
    let fault = |e: zbus::Error| Native::not_read(format!("decoding the body: {e}"));
    if let Some(message) = seen.live {
        return message
            .body()
            .deserialize::<zbus::Structure<'_>>()
            .map_or_else(fault, structure);
    }
    let endian = match order {
        wire::Order::Little => zbus::wire::Endian::Little,
        wire::Order::Big => zbus::wire::Endian::Big,
    };
    let data =
        zbus::wire::serialized::Data::new(body, zbus::wire::serialized::Context::new(endian, 0));
    data.deserialize_for_dynamic_signature::<_, zbus::Structure<'_>>(
        format!("({signature})").as_str(),
    )
    .map_or_else(fault, |(s, _)| structure(s))
}

fn activation_variables(
    seen: &Seen<'_>,
    body: &[u8],
    signature: &str,
    order: wire::Order,
) -> (String, Native) {
    (
        "activation_variables".to_owned(),
        Native::List(variable_names(&decoded(seen, body, signature, order))),
    )
}

/// The keys of the first argument, a dictionary of strings, as text.
fn variable_names(body: &Native) -> Vec<Native> {
    match body {
        Native::List(args) => match args.first() {
            Some(Native::Map(pairs)) => pairs.iter().map(|(k, _)| Native::Str(k.clone())).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// One message as a line of text, for `watch`: Its time since `origin_ns`,
/// its type, who sent it to whom, and what it is.
pub(crate) fn line_of(payload: &Native, seen_ns: u64, origin_ns: u64) -> String {
    let field = |key: &str| {
        payload
            .get(key)
            .and_then(Native::as_str)
            .unwrap_or("-")
            .to_owned()
    };
    let number = |key: &str| {
        payload
            .get(key)
            .and_then(Native::as_u64)
            .map_or_else(|| "-".to_owned(), |n| n.to_string())
    };
    let secs = seen_ns.saturating_sub(origin_ns) as f64 / 1e9;
    let kind = payload
        .get("type")
        .and_then(|t| t.get("raw"))
        .and_then(Native::as_u64);
    let what = |with_serial: bool| {
        let serial = if with_serial {
            format!(", serial {}", number("serial"))
        } else {
            String::new()
        };
        format!(
            "{} {}.{}({}){serial}",
            field("path"),
            field("interface"),
            field("member"),
            field("signature")
        )
    };
    let (label, detail) = match kind {
        Some(1) => ("call", what(true)),
        Some(2) => ("return", format!("reply to {}", number("reply_serial"))),
        Some(3) => (
            "error",
            format!(
                "{}, reply to {}",
                field("error_name"),
                number("reply_serial")
            ),
        ),
        Some(4) => ("signal", what(false)),
        _ => ("?", field("header")),
    };
    let mut line = format!(
        "{secs:>10.3}  {label:<6}  {} -> {}  {detail}",
        field("sender"),
        field("destination")
    );
    if let Some(body) = payload.get("body") {
        let text = body.to_text();
        let cut: String = text.chars().take(160).collect();
        line.push_str("  ");
        line.push_str(&cut);
        if cut.len() < text.len() {
            line.push_str("...");
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(body: &(impl serde::Serialize + zbus::wire::Type)) -> zbus::Message {
        zbus::Message::method_call("/o", "M")
            .destination("a.b")
            .build(body)
            .expect("a message")
    }

    #[test]
    fn a_body_read_from_its_bytes_decodes_as_the_live_one() {
        for m in [
            message(&("one",)),
            message(&("text", 7_u32, vec![("k", zbus::Variant::from(1_i32))])),
        ] {
            let live = Seen {
                bytes: m.data().bytes(),
                position: 0,
                live: Some(&m),
                packet: None,
            };
            let file = Seen { live: None, ..live };
            let (a, b) = (
                payload(
                    &Seen {
                        live: Some(&m),
                        ..file
                    },
                    Bodies::Decoded,
                ),
                payload(&file, Bodies::Decoded),
            );
            assert_eq!(
                serde_json::to_string(&a.get("body")).ok(),
                serde_json::to_string(&b.get("body")).ok()
            );
            assert!(
                b.get("body").is_some_and(|v| v.why_not_read().is_none()),
                "{b:?}"
            );
        }
    }

    #[test]
    fn the_header_is_in_the_record() {
        let m = message(&("x",));
        let p = payload(
            &Seen {
                bytes: m.data().bytes(),
                position: 3,
                live: None,
                packet: Some(1),
            },
            Bodies::Raw,
        );
        assert_eq!(p.get("member").and_then(Native::as_str), Some("M"));
        assert_eq!(p.get("destination").and_then(Native::as_str), Some("a.b"));
        assert_eq!(p.get("position").and_then(Native::as_u64), Some(3));
        assert_eq!(p.get("packet").and_then(Native::as_u64), Some(1));
        assert!(matches!(p.get("body_raw"), Some(Native::Bytes(b)) if !b.is_empty()));
        let broken = payload(
            &Seen {
                bytes: b"lx",
                position: 0,
                live: None,
                packet: None,
            },
            Bodies::Length,
        );
        assert!(
            broken
                .get("header")
                .is_some_and(|h| h.why_not_read().is_some())
        );
    }
}
