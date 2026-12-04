//! `bus-counters`: The bus's own counters, polled, with what waits to be
//! read by each connection.
//!
//! Layer 1. dbus-daemon gives its totals in `GetStats` and each
//! connection's in `GetConnectionStats`, one question for each. dbus-broker
//! gives every peer's in its `GetStats` answer and has no
//! `GetConnectionStats`. Either way each poll records, for each connection,
//! the bytes the bus holds for it to read, `OutgoingBytes`: A connection
//! whose queue grows is a program not reading.

use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Kind, Native, Record};
use crate::transport::bus::Bus;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "bus-counters",
    prefix: "bus.counters",
    layer: Layer::AskBus,
    transport: "dbus",
};

fn u64_of(v: Option<&Native>) -> Option<u64> {
    v.and_then(Native::as_u64)
}

/// One connection's counts.
fn peer(unique: &str, counts: &Native) -> Native {
    let get = |k: &str| u64_of(counts.get(k)).map_or(Native::Null, Native::U64);
    Native::Map(vec![
        ("unique_name".to_owned(), Native::Str(unique.to_owned())),
        ("outgoing_bytes".to_owned(), get("OutgoingBytes")),
        ("outgoing_messages".to_owned(), get("OutgoingMessages")),
        ("peak_outgoing_bytes".to_owned(), get("PeakOutgoingBytes")),
        ("incoming_bytes".to_owned(), get("IncomingBytes")),
        (
            "match_rules".to_owned(),
            counts
                .get("MatchRules")
                .or_else(|| counts.get("Matches"))
                .and_then(Native::as_u64)
                .map_or(Native::Null, Native::U64),
        ),
    ])
}

/// The peers in dbus-broker's `GetStats` answer.
fn broker_peers(stats: &Native) -> Option<Vec<Native>> {
    let list = stats
        .get("org.bus1.DBus.Debug.Stats.PeerAccounting")?
        .as_list()?;
    Some(
        list.iter()
            .filter_map(|entry| {
                let parts = entry.as_list()?;
                let unique = parts.first()?.as_str()?;
                Some(peer(unique, parts.get(2)?))
            })
            .collect(),
    )
}

/// One poll: The totals, and each connection's counts.
pub(crate) async fn poll(bus: &Bus) -> Record {
    let stats = bus.stats().await;
    let (totals, peers, how) = match &stats {
        Ok(stats) => {
            if let Some(peers) = broker_peers(stats) {
                (
                    stats.clone(),
                    Native::List(peers),
                    "GetStats, which lists every peer",
                )
            } else {
                let mut peers = Vec::new();
                if let Ok(names) = bus.names().await {
                    for unique in names.iter().filter(|n| n.starts_with(':')) {
                        if let Ok(counts) = bus.connection_stats(unique).await {
                            peers.push(peer(unique, &counts));
                        }
                    }
                }
                (
                    stats.clone(),
                    Native::List(peers),
                    "GetStats, and GetConnectionStats for each connection",
                )
            }
        }
        Err(fault) => (
            Native::not_read(fault.message.clone()),
            Native::List(Vec::new()),
            "nothing: The bus refused its statistics",
        ),
    };
    let totals = match totals {
        Native::Map(pairs) => Native::Map(
            pairs
                .into_iter()
                .filter(|(k, _)| !k.starts_with("org.bus1."))
                .collect(),
        ),
        other => other,
    };
    Record::observed_now(
        (DESCRIPTOR.id, DESCRIPTOR.prefix),
        "poll",
        Kind::Snapshot,
        Native::Map(vec![
            ("totals".to_owned(), totals),
            ("peers".to_owned(), peers),
            ("asked_with".to_owned(), Native::Str(how.to_owned())),
        ]),
    )
}
