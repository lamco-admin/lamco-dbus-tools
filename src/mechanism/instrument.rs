//! `instrument`: What the instrument itself did, in the capture it made.

use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Native, Record};
use crate::transport::bus::Bus;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "instrument",
    prefix: "instrument",
    layer: Layer::AskBus,
    transport: "dbus",
};

/// The instrument's own connection and what it asked through it. Called last,
/// so the count is the whole run's.
pub(crate) fn observe(bus: &Bus) -> Vec<Record> {
    let service_calls = bus.resolution.as_ref().map_or(0, |r| r.service_calls);
    let highest = if service_calls > 0 {
        Layer::AskService
    } else {
        Layer::AskBus
    };
    let asked_of = if service_calls > 0 {
        "the bus itself, and one service on the session bus to find this bus's address"
    } else {
        "the bus itself, and no service"
    };
    let mut fields = vec![
        ("bus".to_owned(), Native::Str(bus.target.label())),
        ("connected".to_owned(), Native::Bool(true)),
        (
            "unique_name".to_owned(),
            bus.unique_name().map_or(Native::Null, Native::Str),
        ),
        ("questions_asked".to_owned(), Native::U64(bus.asked())),
        ("service_calls".to_owned(), Native::U64(service_calls)),
        ("asked_of".to_owned(), Native::Str(asked_of.to_owned())),
        (
            "no_start_flag_on_every_message".to_owned(),
            Native::Bool(true),
        ),
        ("highest_layer".to_owned(), Native::U32(highest as u32)),
    ];
    if let Some(found) = &bus.resolution {
        fields.push(("address".to_owned(), Native::Str(found.address.clone())));
        fields.push((
            "address_from".to_owned(),
            Native::Str(found.from.to_owned()),
        ));
    }
    vec![DESCRIPTOR.record("connection", Native::Map(fields))]
}

/// The connection the instrument tried to make and could not, with why.
pub(crate) fn attempt(bus: &str, fault: &crate::fault::Fault) -> Record {
    DESCRIPTOR.record(
        "connection",
        Native::Map(vec![
            ("bus".to_owned(), Native::Str(bus.to_owned())),
            ("unique_name".to_owned(), Native::Null),
            ("questions_asked".to_owned(), Native::U64(0)),
            ("connected".to_owned(), Native::Bool(false)),
            ("fault".to_owned(), Native::Str(fault.message.clone())),
        ]),
    )
}
