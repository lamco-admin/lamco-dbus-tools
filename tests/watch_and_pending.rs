//! `dbussee watch` shows traffic as it happens, and `dbussee pending` finds
//! the calls left waiting and who waits on whom, on both bus implementations.

use std::process::{Command, Stdio};
use std::time::Duration;

use crate::harness::{BusKind, PrivateBus};

async fn shows_a_call_as_it_happens(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "wtch") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--address",
            &bus.address,
            "watch",
            "--service",
            "com.example.Echo",
            "--duration",
            "2",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let caller = bus.connect().await;
    caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Say",
            &("hello",),
        )
        .await
        .expect("an answer");
    let out = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends");
    let shown = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        shown
            .lines()
            .any(|l| l.contains("call") && l.contains("com.example.Echo.Say")),
        "{shown}"
    );
    assert!(shown.lines().any(|l| l.contains("return")), "{shown}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("messages shown"));
    assert!(!bus.starter_was_started());
    println!("RAN: watch on {}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watch_on_dbus_daemon() {
    shows_a_call_as_it_happens(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watch_on_dbus_broker() {
    shows_a_call_as_it_happens(BusKind::Broker).await;
}

/// A caller asks the relay, the relay asks echo, and echo takes 4 s. Two
/// seconds in, both calls wait and the chain is caller, relay, echo.
async fn finds_a_wait_chain(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "pend") else {
        return;
    };
    let echo = bus.echo_service().await;
    let relay = bus.relay_service().await;
    let caller = bus.connect().await;
    let names: Vec<String> = [&caller, &relay, &echo]
        .iter()
        .map(|c| c.unique_name().expect("a unique name").to_string())
        .collect();
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--json",
            "--address",
            &bus.address,
            "pending",
            "--all",
            "--duration",
            "2",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let waiting = tokio::spawn(async move {
        caller
            .call_method(
                Some("com.example.Relay"),
                "/relay",
                Some("com.example.Relay"),
                "Relay",
                &(4000_u64,),
            )
            .await
            .map(|_| ())
    });
    let out = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let calls = found["pending"].as_array().expect("pending");
    assert_eq!(calls.len(), 2, "{found:#}");
    let relayed = calls
        .iter()
        .find(|c| c["member"] == "Relay")
        .expect("the call to the relay");
    assert_eq!(relayed["caller"], names[0].as_str());
    assert_eq!(relayed["destination"], "com.example.Relay");
    assert_eq!(
        relayed["callee"],
        names[1].as_str(),
        "the well-known name is resolved to its owner"
    );
    let chain: Vec<&str> = found["chains"][0]
        .as_array()
        .expect("a chain")
        .iter()
        .filter_map(|n| n.as_str())
        .collect();
    assert_eq!(
        chain,
        names.iter().map(String::as_str).collect::<Vec<_>>(),
        "{found:#}"
    );
    assert!(found["cycles"].as_array().is_some_and(Vec::is_empty));
    waiting
        .await
        .expect("joined")
        .expect("the relay answers in the end");
    assert!(!bus.starter_was_started());
    println!("RAN: pending on {}: caller -> relay -> echo", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_on_dbus_daemon() {
    finds_a_wait_chain(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_on_dbus_broker() {
    finds_a_wait_chain(BusKind::Broker).await;
}
