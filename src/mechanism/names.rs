//! `bus-names`: Who is on the bus, who owns which name, who is waiting for
//! one, and what the bus and `/proc` say of the process behind each
//! connection.

use crate::layer::Layer;
use crate::mechanism::{Descriptor, answer, strings};
use crate::record::{Native, Record};
use crate::transport::bus::Bus;
use crate::transport::proc;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "bus-names",
    prefix: "bus.names",
    layer: Layer::AskBus,
    transport: "dbus",
};

pub(crate) async fn observe(bus: &Bus) -> Vec<Record> {
    let d = &DESCRIPTOR;
    let listed = bus.names().await;
    let names = listed.clone().unwrap_or_default();
    let mut records = vec![d.record("names", answer(listed.map(strings)))];
    for name in names.iter().filter(|n| !n.starts_with(':')) {
        records.push(d.record(
            "name",
            Native::Map(vec![
                ("name".to_owned(), Native::Str(name.clone())),
                (
                    "owner".to_owned(),
                    answer(bus.owner(name).await.map(Native::Str)),
                ),
                (
                    "queued_owners".to_owned(),
                    answer(bus.queued_owners(name).await.map(strings)),
                ),
            ]),
        ));
    }
    let broker = is_broker(bus).await;
    for unique in names.iter().filter(|n| n.starts_with(':')) {
        let credentials = if broker {
            process_and_user(bus, unique).await
        } else {
            bus.credentials(unique).await
        };
        let pid = credentials
            .as_ref()
            .ok()
            .and_then(|c| c.get("ProcessID"))
            .and_then(Native::as_u64)
            .and_then(|p| u32::try_from(p).ok());
        let mut fields = vec![
            ("unique_name".to_owned(), Native::Str(unique.clone())),
            ("credentials".to_owned(), answer(credentials)),
        ];
        if broker {
            fields.push((
                "credentials_from".to_owned(),
                Native::Str(BROKER_CREDENTIALS.to_owned()),
            ));
        }
        if let Some(pid) = pid {
            fields.push((
                "process".to_owned(),
                Native::Map(vec![
                    ("comm".to_owned(), proc::comm(pid)),
                    ("cgroup".to_owned(), proc::cgroup(pid)),
                ]),
            ));
        }
        records.push(d.record("connection", Native::Map(fields)));
    }
    records
}

/// What a connection's credentials are read from on dbus-broker, and why.
const BROKER_CREDENTIALS: &str = "GetConnectionUnixProcessID and GetConnectionUnixUser: dbus-broker sends a \
    process descriptor with every GetConnectionCredentials answer, and every monitor is sent a copy of each with \
    its descriptor, so a snapshot asking it of every connection, beside other recorders, passes the user's quota of \
    64 descriptors and the bus disconnects monitors. The groups and the security label aren't read here.";

/// Whether the bus is dbus-broker, by the process it names for itself, as
/// the bus's identity reads it: dbus-broker answers with its launcher.
async fn is_broker(bus: &Bus) -> bool {
    let Ok(pid) = bus.pid(crate::transport::bus::DRIVER).await else {
        return false;
    };
    proc::comm(pid)
        .as_str()
        .is_some_and(|c| c.starts_with("dbus-broker"))
}

/// A connection's process and user, by the two methods that carry no
/// descriptor, in the fields `GetConnectionCredentials` gives them.
async fn process_and_user(bus: &Bus, unique: &str) -> Result<Native, crate::fault::Fault> {
    let pid = bus.pid(unique).await?;
    let uid = bus.unix_user(unique).await?;
    Ok(Native::Map(vec![
        ("ProcessID".to_owned(), Native::U32(pid)),
        ("UnixUserID".to_owned(), Native::U32(uid)),
    ]))
}
