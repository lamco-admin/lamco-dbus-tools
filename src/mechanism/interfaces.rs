//! `service-interfaces`: A running service's object tree and interfaces, as
//! it describes them, asked of it with the no-start flag.
//!
//! Layer 3: The service itself is called, `Introspect` at each object, from
//! the path asked down. A service that isn't running isn't started; its
//! name is answered as having no owner.

use std::collections::VecDeque;

use crate::capture::{DissectorOutcome, OutcomeStatus};
use crate::interface::{Node, parse};
use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Native, Record};
use crate::timing::Stamp;
use crate::transport::bus::Bus;

pub(crate) const DESCRIPTOR: Descriptor = Descriptor {
    id: "service-interfaces",
    prefix: "service.interfaces",
    layer: Layer::AskService,
    transport: "dbus",
};

/// The most objects one walk asks: A service with more, such as a file
/// index, is cut off there and says so.
pub(crate) const MAX_OBJECTS: usize = 2000;

/// What a walk found: The objects with interfaces, the paths that failed
/// and why, how many it asked, and whether it stopped at its limit.
struct Walked {
    nodes: Vec<Node>,
    failed: Vec<Native>,
    asked: usize,
    truncated: bool,
}

async fn walk(bus: &Bus, service: &str, root: &str, max: usize) -> Walked {
    let mut failed: Vec<Native> = Vec::new();
    let mut asked = 0usize;
    let mut queue: VecDeque<String> = VecDeque::from([root.to_owned()]);
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut nodes: Vec<Node> = Vec::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if asked >= max {
            queue.push_front(path);
            break;
        }
        asked += 1;
        let why = match bus.introspect(service, &path).await {
            Ok(xml) => match parse(&xml, &path) {
                Ok(parsed) => {
                    queue.extend(parsed.children.into_iter().filter(|c| !seen.contains(c)));
                    nodes.extend(
                        parsed
                            .nodes
                            .into_iter()
                            .filter(|n| !n.interfaces.is_empty()),
                    );
                    continue;
                }
                Err(why) => why,
            },
            Err(fault) => fault.message,
        };
        failed.push(Native::Map(vec![
            ("path".to_owned(), Native::Str(path)),
            ("why".to_owned(), Native::Str(why)),
        ]));
    }
    Walked {
        nodes,
        failed,
        asked,
        truncated: !queue.is_empty(),
    }
}

/// The records of a walk: One `object` for each with interfaces, and one
/// `walk` with what was asked and what failed.
pub(crate) async fn observe(
    bus: &Bus,
    service: &str,
    root: &str,
    max: usize,
) -> (Vec<Record>, DissectorOutcome) {
    let began = Stamp::instrument_now("started");
    let owner = bus.owner(service).await;
    let mut records = Vec::new();
    let w = if owner.is_ok() {
        walk(bus, service, root, max).await
    } else {
        Walked {
            nodes: Vec::new(),
            failed: Vec::new(),
            asked: 0,
            truncated: false,
        }
    };
    let (nodes, failed, asked, truncated) = (w.nodes, w.failed, w.asked, w.truncated);
    for n in &nodes {
        records.push(DESCRIPTOR.record(
            "object",
            Native::Map(vec![
                ("service".to_owned(), Native::Str(service.to_owned())),
                ("path".to_owned(), Native::Str(n.path.clone())),
                (
                    "json".to_owned(),
                    Native::Str(serde_json::to_string(n).unwrap_or_default()),
                ),
            ]),
        ));
    }
    let objects = nodes.len();
    let own = nodes
        .iter()
        .filter(|n| {
            n.interfaces
                .iter()
                .any(|i| !crate::interface::is_standard(&i.name))
        })
        .count();
    records.push(DESCRIPTOR.record(
        "walk",
        Native::Map(vec![
            ("service".to_owned(), Native::Str(service.to_owned())),
            (
                "owner".to_owned(),
                match &owner {
                    Ok(o) => Native::Str(o.clone()),
                    Err(f) => Native::not_read(f.message.clone()),
                },
            ),
            ("from".to_owned(), Native::Str(root.to_owned())),
            ("asked".to_owned(), Native::U64(asked as u64)),
            ("objects".to_owned(), Native::U64(objects as u64)),
            ("failed".to_owned(), Native::List(failed.clone())),
            ("truncated".to_owned(), Native::Bool(truncated)),
            ("max_objects".to_owned(), Native::U64(max as u64)),
        ]),
    ));
    let (status, detail) = match &owner {
        Err(f) => (
            OutcomeStatus::NotAvailable,
            format!(
                "{service} isn't running, so nothing was asked: {}",
                f.message
            ),
        ),
        Ok(o) => (
            OutcomeStatus::Ran,
            format!(
                "{service} ({o}) asked at {asked} objects from {root}, with the no-start flag: {own} with interfaces of its own, {} failed{}",
                failed.len(),
                if truncated {
                    format!("; stopped at {max}, more were named")
                } else {
                    String::new()
                }
            ),
        ),
    };
    (
        records,
        DESCRIPTOR.outcome(status, objects, Some(detail), began),
    )
}

/// The objects of `service` in a capture, or of its only service when none
/// is named.
pub(crate) fn nodes_of(records: &[Record], service: Option<&str>) -> Vec<Node> {
    records
        .iter()
        .filter(|r| r.mechanism_id == DESCRIPTOR.id && r.member == "object")
        .filter(|r| service.is_none_or(|s| r.field("service").and_then(Native::as_str) == Some(s)))
        .filter_map(|r| r.field("json").and_then(Native::as_str))
        .filter_map(|j| serde_json::from_str(j).ok())
        .collect()
}
