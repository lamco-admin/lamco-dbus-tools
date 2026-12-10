//! Stage 14 against real buses: A recording with match rules read through
//! `dbuskeep`, which applies them itself, holds the same messages as one the
//! bus filtered, message for message, for rules covering every key.
//!
//! For each rule two recordings run at once beside the same traffic: One
//! with a monitor of its own given the rule (`--no-keep`), so the bus
//! filters; one through the service, which filters by `listen::rule`. The
//! traffic is made to test each key: Paths in and out of a namespace,
//! arguments of each kind, calls, answers and errors, what the bus sends, a
//! well-known name changing hands, a call to a name being started, and the
//! one spelling the two implementations read differently.

use std::collections::{BTreeMap, BTreeSet};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use zbus::ObjectPath;

use crate::harness::{BusKind, PrivateBus, Recorder, stop_keeper};

/// Every key of a match rule, alone and together.
const RULES: &[&str] = &[
    "type='signal'",
    "type='method_call'",
    "type='method_return'",
    "type='error'",
    "sender='com.example.Feed'",
    "sender='org.freedesktop.DBus'",
    "destination='com.example.Echo'",
    "destination='com.example.Sleeper'",
    "destination='org.freedesktop.DBus'",
    "interface='com.example.Feed'",
    "member='Tick'",
    "path='/feed/a'",
    "path_namespace='/feed'",
    "path_namespace='/'",
    "arg0='alpha'",
    "arg1='beta'",
    "arg0path='/aa/bb/'",
    "arg1path='/x/'",
    "arg0namespace='com.example.backend1'",
    "type='signal',interface='com.example.Feed',arg0='alpha'",
    "eavesdrop='true',type='method_call'",
    r"arg0=''\'''",
    // dbus-daemon keeps the comma after an unquoted backslash: There this is
    // one key, arg0, whose value runs on; on dbus-broker, arg0 is a backslash
    // and member is Tick.
    r"arg0=\,member='Tick'",
];

/// One message as both recordings see it: Its type, sender, serial,
/// destination, member and path. The bus's own messages don't have serials
/// of their own (dbus-broker gives each 4294967295, dbus-daemon numbers them
/// for each recipient), so the rest is needed, and messages are counted.
type Key = (String, String, u64, String, String, String);

/// The traffic's messages a recording holds, with how many of each. Only
/// what the traffic's own connections sent or were sent, and the bus's
/// broadcasts, count: A recorder slow to start could still be asking the bus
/// about itself.
fn held(
    capture: &std::path::Path,
    from_ns: u64,
    to_ns: u64,
    names: &BTreeSet<String>,
) -> BTreeMap<Key, usize> {
    let c: serde_json::Value =
        serde_json::from_slice(&std::fs::read(capture).expect("written")).expect("JSON");
    let field = |r: &serde_json::Value, key: &str| -> serde_json::Value {
        r["payload"]["map"]
            .as_array()
            .and_then(|m| m.iter().find(|p| p[0] == key))
            .map_or(serde_json::Value::Null, |p| p[1].clone())
    };
    let mut out = BTreeMap::new();
    c["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| r["mechanism_id"] == "bus-messages")
        .filter(|r| {
            let at = r["instrument_arrival_ns"].as_u64().unwrap_or(0);
            at >= from_ns && at <= to_ns
        })
        .filter(|r| {
            let sender = field(r, "sender")["str"].as_str().unwrap_or("").to_owned();
            let to = field(r, "destination")["str"].as_str().map(str::to_owned);
            names.contains(&sender)
                || to.as_ref().is_some_and(|t| names.contains(t))
                || (sender == "org.freedesktop.DBus" && to.is_none())
        })
        .map(|r| {
            let kind = field(r, "type")["map"]
                .as_array()
                .and_then(|m| m.iter().find(|p| p[0] == "name"))
                .and_then(|p| p[1]["str"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let text = |k: &str| field(r, k)["str"].as_str().unwrap_or("").to_owned();
            let serial = field(r, "serial")["u32"].as_u64().unwrap_or(0);
            (
                kind,
                text("sender"),
                serial,
                text("destination"),
                text("member"),
                text("path"),
            )
        })
        .for_each(|k| *out.entry(k).or_insert(0) += 1);
    out
}

/// What one holds and the other doesn't, with the counts.
fn apart(a: &BTreeMap<Key, usize>, b: &BTreeMap<Key, usize>) -> Vec<String> {
    a.iter()
        .filter(|(k, n)| b.get(*k) != Some(*n))
        .map(|(k, n)| format!("{k:?} x{n} against x{}", b.get(k).copied().unwrap_or(0)))
        .collect()
}

async fn recorder(
    bus: &PrivateBus,
    rule: &str,
    through_service: bool,
    out: &std::path::Path,
) -> Child {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dbussee"));
    c.args([
        "--quiet",
        "--address",
        &bus.address,
        "record",
        "--match",
        rule,
    ]);
    if !through_service {
        c.arg("--no-keep");
    }
    c.args(["--no-host", "--duration", "6", "--out"])
        .arg(out)
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(out.with_extension("err")).expect("its log"))
        .recording()
        .await
}

fn now() -> u64 {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(ts.tv_sec).unwrap_or(0) * 1_000_000_000 + u64::try_from(ts.tv_nsec).unwrap_or(0)
}

/// The traffic every rule is tested against; the unique names it used.
async fn traffic(bus: &PrivateBus) -> BTreeSet<String> {
    let echo = bus.echo_service().await;
    let caller = bus.connect().await;
    let feed = bus.connect().await;
    feed.request_name("com.example.Feed")
        .await
        .expect("the name");
    let tick = |c: &zbus::Connection, path: &'static str, body| {
        let c = c.clone();
        async move {
            c.emit_signal(None::<&str>, path, "com.example.Feed", "Tick", &body)
                .await
                .expect("emitted");
        }
    };
    tick(&feed, "/feed/a", ("alpha", "beta")).await;
    tick(&feed, "/feed/b/c", ("gamma", "beta")).await;
    tick(&feed, "/feedx", ("alpha", "delta")).await;
    tick(&feed, "/feed/a", ("com.example.backend1.x", "/x/y")).await;
    tick(&feed, "/feed/a", ("com.example.backend10", "/x")).await;
    tick(&feed, "/feed/a", ("/aa/bb/cc", "beta")).await;
    tick(&feed, "/feed/a", ("/aa/b", "beta")).await;
    tick(&feed, "/feed/a", ("'", "x")).await;
    tick(&feed, "/feed/a", ("\\", "x")).await;
    tick(&feed, "/feed/a", ("\\,member=Tick", "x")).await;
    feed.emit_signal(
        None::<&str>,
        "/feed/a",
        "com.example.Feed",
        "Tick",
        &(ObjectPath::try_from("/aa/bb/cc").expect("a path"), "beta"),
    )
    .await
    .expect("emitted");
    feed.emit_signal(
        None::<&str>,
        "/other",
        "com.example.Other",
        "Tock",
        &("alpha",),
    )
    .await
    .expect("emitted");
    // A call answered, a call refused, and a call to the bus itself.
    let _ = caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Say",
            &("x",),
        )
        .await;
    let _ = caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Missing",
            &(),
        )
        .await;
    let _ = caller
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetId",
            &(),
        )
        .await;
    // The name changes hands: Who it stands for changes with it.
    feed.release_name("com.example.Feed")
        .await
        .expect("released");
    let second = bus.connect().await;
    second
        .request_name("com.example.Feed")
        .await
        .expect("the name again");
    tick(&second, "/feed/a", ("alpha", "beta")).await;
    tick(&feed, "/feed/a", ("alpha", "beta")).await;
    // A call to a name nobody owns yet, which the bus starts: No answer.
    let ping = zbus::Message::method_call("/", "Ping")
        .destination("com.example.Sleeper")
        .interface("com.example.Sleeper")
        .with_flags(zbus::message::Flags::NO_REPLY_EXPECTED)
        .build(&())
        .expect("built");
    caller.send(&ping).await.expect("sent");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let names = [&echo, &caller, &feed, &second]
        .iter()
        .filter_map(|c| c.unique_name().map(ToString::to_string))
        .collect();
    drop((echo, caller, feed, second));
    names
}

/// The rules tested at once: Twelve recorders, so the test doesn't load the
/// machine enough to upset the timing tests beside it in the suite.
const BATCH: usize = 6;

/// One batch of rules: Their recorders beside one run of the traffic, and
/// each rule's messages from the bus and through the service compared.
async fn batch(bus: &PrivateBus, kind: BusKind, first: usize, rules: &[&str]) -> Vec<String> {
    let dir = bus.dir().to_path_buf();
    let mut running = Vec::new();
    for (k, rule) in rules.iter().enumerate() {
        for through in [false, true] {
            let out = dir.join(format!(
                "r{}-{}.json",
                first + k,
                if through { "keep" } else { "bus" }
            ));
            running.push((recorder(bus, rule, through, &out).await, out));
            // Started a little apart, to spread the load on the machine. Their
            // snapshots once got every connection's process descriptor, which
            // many at once on dbus-broker took past one user's quota; since
            // 2026-12-02 they don't (`many_recorders_at_once` in record.rs).
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
    }
    let from = now();
    let names = traffic(bus).await;
    // Messages of the traffic can be read a little after it ends: The
    // connections it drops last were once read past 500 ms through the
    // service, so the window gives them 1.5 s.
    let to = now() + 1_500_000_000;
    for (child, out) in running {
        let status = tokio::task::spawn_blocking(move || {
            let mut c = child;
            c.wait()
        })
        .await
        .expect("joined")
        .expect("ends");
        assert!(
            status.success(),
            "{} on {}: {status}: {}",
            out.display(),
            kind.name(),
            std::fs::read_to_string(out.with_extension("err")).unwrap_or_default()
        );
    }
    let mut counts = Vec::new();
    for (k, rule) in rules.iter().enumerate() {
        let i = first + k;
        let by_bus = held(&dir.join(format!("r{i}-bus.json")), from, to, &names);
        let by_service = held(&dir.join(format!("r{i}-keep.json")), from, to, &names);
        assert_eq!(
            by_bus,
            by_service,
            "{} on {}: the bus took {} and the service {}; the bus's apart: {:?}; the service's apart: {:?}",
            rule,
            kind.name(),
            by_bus.values().sum::<usize>(),
            by_service.values().sum::<usize>(),
            apart(&by_bus, &by_service),
            apart(&by_service, &by_bus)
        );
        counts.push(format!("{rule} {}", by_bus.values().sum::<usize>()));
    }
    counts
}

async fn every_rule_agrees(kind: BusKind) {
    let Ok(bus) = PrivateBus::start_with_services(kind, "f", &[("com.example.Sleeper", "sleep 3")])
    else {
        return;
    };
    let keeper = (!bus.kept_for_every_test()).then(|| bus.keeper());
    let mut counts = Vec::new();
    for (n, rules) in RULES.chunks(BATCH).enumerate() {
        counts.extend(batch(&bus, kind, n * BATCH, rules).await);
    }
    if let Some(k) = keeper {
        stop_keeper(k);
    }
    println!(
        "RAN: {} rules on {}, each the same messages from the bus and through the service: {}",
        RULES.len(),
        kind.name(),
        counts.join("; ")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_agree_on_dbus_daemon() {
    every_rule_agrees(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_agree_on_dbus_broker() {
    every_rule_agrees(BusKind::Broker).await;
}

/// A ring with a rule fires on what the service already kept, filtered:
/// The messages sent before the recorder began, and only those it takes.
async fn a_ring_with_a_rule_starts_from_the_history(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "fring") else {
        return;
    };
    let keeper = (!bus.kept_for_every_test()).then(|| bus.keeper());
    let feed = bus.connect().await;
    for i in 0..5u32 {
        for member in ["Tick", "Tock"] {
            feed.emit_signal(None::<&str>, "/feed/a", "com.example.Feed", member, &(i,))
                .await
                .expect("emitted");
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let out = bus.dir().join("ring.json");
    let ran = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--match",
            "member='Tick'",
            "--ring",
            "30",
            "--now",
            "--after",
            "0",
            "--no-host",
            "--out",
        ])
        .arg(&out)
        .output()
        .expect("dbussee runs");
    if let Some(k) = keeper {
        stop_keeper(k);
    }
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let c: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
    let records = c["records"].as_array().expect("records");
    let members: Vec<String> = records
        .iter()
        .filter(|r| r["mechanism_id"] == "bus-messages")
        .filter_map(|r| {
            r["payload"]["map"]
                .as_array()
                .and_then(|m| m.iter().find(|p| p[0] == "member"))
                .and_then(|p| p[1]["str"].as_str().map(str::to_owned))
        })
        .filter(|m| m != "NameOwnerChanged")
        .collect();
    assert_eq!(
        members.len(),
        5,
        "the five Ticks from the history: {members:?}"
    );
    assert!(members.iter().all(|m| m == "Tick"), "{members:?}");
    let filtered = records
        .iter()
        .find(|r| r["mechanism_id"] == "instrument" && r["member"] == "monitor")
        .and_then(|r| r["payload"]["map"].as_array())
        .and_then(|m| m.iter().find(|p| p[0] == "filtered_by"))
        .map(|p| p[1]["str"].clone());
    assert_eq!(filtered, Some(serde_json::json!("the service")));
    println!(
        "RAN: a ring with a rule on {}: the 5 matching of 10 signals, from the service's history",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ring_with_a_rule_on_dbus_daemon() {
    a_ring_with_a_rule_starts_from_the_history(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ring_with_a_rule_on_dbus_broker() {
    a_ring_with_a_rule_starts_from_the_history(BusKind::Broker).await;
}

/// CPU time of processes, user and system, in milliseconds.
fn cpu_ms(pids: &[u32]) -> u64 {
    let ticks: u64 = pids
        .iter()
        .filter_map(|p| std::fs::read_to_string(format!("/proc/{p}/stat")).ok())
        .filter_map(|stat| {
            let rest = stat.rsplit_once(") ")?.1.to_owned();
            let f: Vec<&str> = rest.split_whitespace().collect();
            Some(f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)
        })
        .sum();
    // /proc gives these in USER_HZ, which Linux fixes at 100 for user space.
    ticks * 10
}

/// What a filtered recording costs the bus: With a monitor of its own, and
/// through the service, which is running in every case, as when it keeps
/// the bus anyway. 100,000 signals at 20,000 a second, with a rule that
/// takes none of them and one that takes them all. Run on demand:
/// `cargo test --release --test integration filter::cost -- --ignored --nocapture`.
/// One case: The bus's and the service's CPU over the load, in ms, with a
/// recorder taking `rule` from the bus (`own monitor`), through the service,
/// or none.
async fn one_case(
    bus: &PrivateBus,
    keep_pid: u32,
    rule: &str,
    case: &str,
    out: &std::path::Path,
) -> (u64, u64) {
    let rec = match case {
        "none" => None,
        own => Some(recorder(bus, rule, own == "through the service", out).await),
    };
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (b0, k0) = (cpu_ms(&bus.processes()), cpu_ms(&[keep_pid]));
    let ran = Command::new(env!("CARGO_BIN_EXE_dbusdo"))
        .args(["--quiet", "--address", &bus.address, "load", "20000", "5"])
        .output()
        .expect("dbusdo runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let (b1, k1) = (cpu_ms(&bus.processes()), cpu_ms(&[keep_pid]));
    if let Some(child) = rec {
        let _ = tokio::task::spawn_blocking(move || {
            let mut c = child;
            c.wait()
        })
        .await;
    }
    (b1 - b0, k1 - k0)
}

async fn what_filtering_costs(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "fcost") else {
        return;
    };
    let keeper = bus.keeper();
    let keep_pid = keeper.id();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut lines = Vec::new();
    for (width, rule) in [
        ("narrow", "member='NeverSent'"),
        ("broad", "interface='io.lamco.DbusTools.Load'"),
    ] {
        for round in 0..3 {
            for case in ["none", "own monitor", "through the service"] {
                let out = bus.dir().join(format!(
                    "cost-{width}-{round}-{}.json",
                    case.replace(' ', "-")
                ));
                let (b, k) = one_case(&bus, keep_pid, rule, case, &out).await;
                lines.push(format!(
                    "{width} {round} {case}: bus {b} ms, dbuskeep {k} ms"
                ));
            }
        }
    }
    stop_keeper(keeper);
    println!(
        "RAN: the cost of a filtered recording on {}, CPU over 100,000 signals: {}",
        kind.name(),
        lines.join("; ")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "a measurement, run on demand"]
async fn cost_on_dbus_daemon() {
    what_filtering_costs(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "a measurement, run on demand"]
async fn cost_on_dbus_broker() {
    what_filtering_costs(BusKind::Broker).await;
}

/// What a recording of `--service` took: The senders and destinations of its
/// messages other than the bus's own, its `filtered_by`, and its BUS-
/// findings.
fn service_recording(out: &std::path::Path) -> (BTreeSet<String>, String, Vec<String>) {
    let c: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out).expect("written")).expect("JSON");
    let records = c["records"].as_array().expect("records");
    let field = |r: &serde_json::Value, key: &str| -> String {
        r["payload"]["map"]
            .as_array()
            .and_then(|m| m.iter().find(|p| p[0] == key))
            .and_then(|p| p[1]["str"].as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    let parties = records
        .iter()
        .filter(|r| r["mechanism_id"] == "bus-messages")
        .filter(|r| field(r, "sender") != "org.freedesktop.DBus")
        .map(|r| format!("{} > {}", field(r, "sender"), field(r, "destination")))
        .collect();
    let filtered = records
        .iter()
        .find(|r| r["mechanism_id"] == "instrument" && r["member"] == "monitor")
        .map(|r| field(r, "filtered_by"))
        .unwrap_or_default();
    let findings = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "findings"])
        .arg(out)
        .output()
        .expect("dbustell runs");
    let doc: serde_json::Value = serde_json::from_slice(&findings.stdout).expect("JSON");
    let ids = doc["findings"]
        .as_array()
        .map(|f| {
            f.iter()
                .filter_map(|x| x["id"].as_str().map(str::to_owned))
                .filter(|id| id.starts_with("BUS-"))
                .collect()
        })
        .unwrap_or_default();
    (parties, filtered, ids)
}

/// On dbus-broker, `--service` takes everything, says so, and with
/// `--rules-as-specified` through the service takes the service's traffic.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn service_on_dbus_broker_as_the_bus_and_as_specified() {
    let Ok(bus) = PrivateBus::start(BusKind::Broker, "fsvc") else {
        return;
    };
    let keeper = (!bus.kept_for_every_test()).then(|| bus.keeper());
    let echo = bus.echo_service().await;
    let echo_name = echo.unique_name().map(ToString::to_string).expect("a name");
    let record = |extra: &[&str], out: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_dbussee"))
            .args([
                "--quiet",
                "--address",
                &bus.address,
                "record",
                "--service",
                "com.example.Echo",
            ])
            .args(extra)
            .args(["--no-host", "--duration", "4", "--out"])
            .arg(out)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("dbussee runs")
    };
    let (as_bus, as_spec) = (
        bus.dir().join("as-bus.json"),
        bus.dir().join("as-spec.json"),
    );
    let first = record(&[], &as_bus);
    let second = record(&["--rules-as-specified"], &as_spec);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let caller = bus.connect().await;
    let other = bus.connect().await;
    let _ = caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Say",
            &("x",),
        )
        .await;
    for i in 0..3u32 {
        other
            .emit_signal(None::<&str>, "/other", "com.example.Other", "Tock", &(i,))
            .await
            .expect("emitted");
    }
    let (a, b) = tokio::task::spawn_blocking(move || {
        (
            first.wait_with_output().expect("ends"),
            second.wait_with_output().expect("ends"),
        )
    })
    .await
    .expect("joined");
    assert!(a.status.success() && b.status.success());
    let note = String::from_utf8_lossy(&a.stderr);
    assert!(
        note.contains("never applies a rule's destination"),
        "{note}"
    );
    assert!(!String::from_utf8_lossy(&b.stderr).contains("never applies"));
    let (bus_parties, bus_by, bus_ids) = service_recording(&as_bus);
    let (spec_parties, spec_by, spec_ids) = service_recording(&as_spec);
    assert!(
        bus_parties
            .iter()
            .any(|p| !p.contains(&echo_name) && !p.contains("com.example.Echo")),
        "the bus's reading takes others' messages: {bus_parties:?}"
    );
    assert!(
        spec_parties
            .iter()
            .all(|p| p.contains(&echo_name) || p.contains("com.example.Echo")),
        "as specified, only the service's traffic: {spec_parties:?}"
    );
    assert_eq!(bus_ids, ["BUS-004"]);
    assert!(spec_ids.is_empty(), "{spec_ids:?}");
    assert!(spec_by.contains("specification"), "{spec_by}");
    assert!(!bus_by.contains("specification"), "{bus_by}");
    // Without a service keeping the bus, the option is refused.
    if let Some(k) = keeper {
        stop_keeper(k);
        refused_without_the_service(&bus);
    }
    drop((echo, caller, other));
    println!(
        "RAN: --service on dbus-broker: {} kinds of traffic as the bus applies it, with BUS-004 and the note; {} \
         as specified, the service's own",
        bus_parties.len(),
        spec_parties.len()
    );
}

fn refused_without_the_service(bus: &PrivateBus) {
    let refused = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--service",
            "x.y",
            "--rules-as-specified",
        ])
        .args(["--no-host", "--duration", "1", "--out"])
        .arg(bus.dir().join("refused.json"))
        .output()
        .expect("dbussee runs");
    assert!(!refused.status.success());
}
