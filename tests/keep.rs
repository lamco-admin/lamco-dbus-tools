//! Stage 9: `dbuskeep`, the optional service. A ring asked for at once
//! returns what the service kept from before the recorder started; without
//! a service, at once means from the recorder's own start; `--no-keep`
//! takes the recorder's own monitor whatever is running.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::harness::{BusKind, PrivateBus};

fn monitor(capture: &serde_json::Value) -> serde_json::Value {
    capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|r| r["mechanism_id"] == "instrument" && r["member"] == "monitor")
        .map(|r| r["payload"].clone())
        .expect("the monitor's record")
}

fn field(payload: &serde_json::Value, key: &str) -> serde_json::Value {
    payload["map"]
        .as_array()
        .and_then(|m| m.iter().find(|p| p[0] == key))
        .map(|p| p[1].clone())
        .unwrap_or_default()
}

/// Takes the name for a moment and lets it go: Two of the bus's owner
/// changes, before anything records.
async fn take_and_release(bus: &PrivateBus, name: &str) {
    let c = zbus::connection::Builder::address(bus.address.as_str())
        .name(name.to_owned())
        .build()
        .await
        .expect("the name taken");
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(c);
    tokio::time::sleep(Duration::from_millis(200)).await;
}

fn ring_now(bus: &PrivateBus, extra: &[&str]) -> (serde_json::Value, Duration) {
    let out = bus.dir().join("now.json");
    let started = Instant::now();
    let ran = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--no-host",
        ])
        .args([
            "--ring",
            "60",
            "--now",
            "--after",
            "0",
            "--duration",
            "20",
            "--out",
        ])
        .arg(&out)
        .args(extra)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("dbussee runs");
    let took = started.elapsed();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let capture = serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
    (capture, took)
}

fn owner_changes_of(capture: &serde_json::Value, name: &str) -> usize {
    capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| r["mechanism_id"] == "bus-messages")
        .filter(|r| r.to_string().contains("NameOwnerChanged") && r.to_string().contains(name))
        .count()
}

async fn with_the_service_now_is_the_last_minutes(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "keepnow") else {
        return;
    };
    let mut keeper = (!bus.kept_for_every_test()).then(|| bus.keeper());
    take_and_release(&bus, "com.example.Before").await;
    let (capture, took) = ring_now(&bus, &[]);
    let service = field(&monitor(&capture), "service");
    assert_eq!(field(&service, "program")["str"], "dbuskeep", "{service}");
    assert_eq!(
        owner_changes_of(&capture, "com.example.Before"),
        2,
        "the name taken and let go before the recorder started"
    );
    assert!(took < Duration::from_secs(5), "at once: {took:?}");
    if let Some(k) = keeper.take() {
        crate::harness::stop_keeper(k);
    }
    println!(
        "RAN: --now with the service on {}: the history from before, in {took:.2?}",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn now_with_the_service_on_dbus_daemon() {
    with_the_service_now_is_the_last_minutes(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn now_with_the_service_on_dbus_broker() {
    with_the_service_now_is_the_last_minutes(BusKind::Broker).await;
}

/// A ring at once on `bus` holds nothing from before the recorder began.
async fn now_from_the_start(bus: &PrivateBus, why: &str, extra: &[&str]) {
    take_and_release(bus, "com.example.Before").await;
    let (capture, took) = ring_now(bus, extra);
    let service = field(&monitor(&capture), "service");
    assert!(service == "null" || service.is_null(), "{why}: {service}");
    assert_eq!(owner_changes_of(&capture, "com.example.Before"), 0, "{why}");
    assert!(took < Duration::from_secs(5), "at once: {took:?}");
    println!("RAN: --now {why} on {}, in {took:.2?}", bus.kind.name());
}

async fn without_it_now_is_from_the_start(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "keepnone") else {
        return;
    };
    now_from_the_start(&bus, "without a service", &[]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn now_without_a_service_on_dbus_daemon() {
    if std::env::var_os("LAMCO_DBUS_TOOLS_TEST_KEEP").is_none() {
        without_it_now_is_from_the_start(BusKind::Daemon).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn now_without_a_service_on_dbus_broker() {
    if std::env::var_os("LAMCO_DBUS_TOOLS_TEST_KEEP").is_none() {
        without_it_now_is_from_the_start(BusKind::Broker).await;
    }
}

async fn no_keep_takes_its_own_monitor(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "keepno") else {
        return;
    };
    let mut keeper = (!bus.kept_for_every_test()).then(|| bus.keeper());
    now_from_the_start(&bus, "with --no-keep beside a service", &["--no-keep"]).await;
    if let Some(k) = keeper.take() {
        crate::harness::stop_keeper(k);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_keep_on_dbus_daemon() {
    no_keep_takes_its_own_monitor(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_keep_on_dbus_broker() {
    no_keep_takes_its_own_monitor(BusKind::Broker).await;
}

async fn status_says_what_it_holds(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "keepstat") else {
        return;
    };
    let mut keeper = (!bus.kept_for_every_test()).then(|| bus.keeper());
    take_and_release(&bus, "com.example.Counted").await;
    let out = Command::new(env!("CARGO_BIN_EXE_dbuskeep"))
        .args(["--json", "--address", &bus.address, "status"])
        .output()
        .expect("dbuskeep runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(s["program"], "dbuskeep");
    assert!(s["held_messages"].as_u64().unwrap_or(0) >= 2, "{s}");
    if let Some(k) = keeper.take() {
        crate::harness::stop_keeper(k);
    }
    let none = Command::new(env!("CARGO_BIN_EXE_dbuskeep"))
        .args(["--address", &bus.address, "status"])
        .output()
        .expect("dbuskeep runs");
    if !bus.kept_for_every_test() {
        assert_eq!(none.status.code(), Some(1), "no service any more");
    }
    println!(
        "RAN: dbuskeep status on {}: {} messages held",
        kind.name(),
        s["held_messages"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_on_dbus_daemon() {
    status_says_what_it_holds(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_on_dbus_broker() {
    status_says_what_it_holds(BusKind::Broker).await;
}
