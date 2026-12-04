//! Stage 5 against real buses: `dbussee record --helper` records through
//! `dbussee-monitor`, and a recorder held stopped by SIGSTOP behind it is
//! detached by the helper before either bus acts, with no other program
//! disturbed.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::harness::{BusKind, PrivateBus};

fn monitor_of(capture: &serde_json::Value) -> serde_json::Value {
    let r = capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|r| r["mechanism_id"] == "instrument" && r["member"] == "monitor")
        .expect("the monitor's record");
    let pairs = r["payload"]["map"].as_array().expect("a map");
    serde_json::Value::Object(
        pairs
            .iter()
            .map(|p| (p[0].as_str().unwrap_or("").to_owned(), p[1].clone()))
            .collect(),
    )
}

async fn records_through_the_helper(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "hlpr") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--json",
            "--address",
            &bus.address,
            "record",
            "--helper",
            "--no-host",
            "--service",
            "com.example.Echo",
            "--duration",
            "2",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let caller = bus.connect().await;
    for i in 0..5 {
        caller
            .call_method(
                Some("com.example.Echo"),
                "/echo",
                Some("com.example.Echo"),
                "Say",
                &(format!("{i}"),),
            )
            .await
            .expect("an answer");
    }
    let out = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends");
    assert!(out.status.success());
    let capture: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let says = capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| {
            r["mechanism_id"] == "bus-messages"
                && r["payload"]["map"]
                    .as_array()
                    .is_some_and(|m| m.iter().any(|p| p[0] == "member" && p[1]["str"] == "Say"))
        });
    assert_eq!(says.count(), 5);
    let m = monitor_of(&capture);
    assert_eq!(m["helper"]["map"][0][1]["str"], "dbussee-monitor", "{m}");
    assert_eq!(m["ended"]["str"], "stopped");
    println!("RAN: record through the helper on {}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn helper_records_on_dbus_daemon() {
    records_through_the_helper(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn helper_records_on_dbus_broker() {
    records_through_the_helper(BusKind::Broker).await;
}

/// What waited for the stopped recorder when the helper let go, as the
/// capture carries it, or that it says the figure wasn't read.
fn held_when_let_go(m: &serde_json::Value, kind: BusKind) -> String {
    let detail = m["ended_detail"]["map"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let entry = |key: &str| detail.iter().find(|p| p[0] == key).map(|p| p[1].clone());
    match (entry("held_bytes"), entry("held_bytes_not_read")) {
        (Some(held), None) => {
            let held = held["u64"].as_u64().unwrap_or(0);
            assert!(held > 0, "the bytes held when the helper let go: {m}");
            format!("{held} bytes held, carried from the helper")
        }
        (None, Some(why)) => {
            assert!(why["str"].as_str().is_some_and(|w| !w.is_empty()), "{m}");
            println!(
                "NOT RUN: the held figure carried from the helper on {}: the recorder was resumed after the helper's wait, and the capture says the figure wasn't read",
                kind.name()
            );
            "the held figure recorded as not read".to_owned()
        }
        _ => panic!("the held figure, or why it's missing, exactly one: {m}"),
    }
}

/// The recorder is stopped with SIGSTOP while a sender floods 64 KiB
/// signals. Without the helper, measured in stage 2, dbus-daemon stalled
/// the sender and dbus-broker cut it off. Behind the helper, the helper
/// detaches, the sender finishes, an unrelated service still answers, and
/// the recorder, run again, says the helper detached.
async fn a_stopped_recorder_is_detached_by_the_helper(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "hstp") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let out = bus.dir().join("rec.json");
    let mut recorder = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--helper",
            "--no-host",
            "--all",
            "--budget",
            "2",
            "--duration",
            "20",
            "--out",
        ])
        .arg(&out)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let _ = Command::new("kill")
        .arg("-STOP")
        .arg(recorder.id().to_string())
        .status();

    let flooder = bus.connect().await;
    let blob = vec![7_u8; 64 * 1024];
    let started = Instant::now();
    for _ in 0..300 {
        flooder
            .emit_signal(
                None::<&str>,
                "/flood",
                "com.example.Flood",
                "Blob",
                &(blob.as_slice(),),
            )
            .await
            .expect("the sender is never cut off");
    }
    let flood_took = started.elapsed();
    let caller = bus.connect().await;
    let said: String = caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Say",
            &("still here",),
        )
        .await
        .expect("the unrelated service still answers")
        .body()
        .deserialize()
        .expect("a string");
    assert_eq!(said, "still here");
    assert!(
        flood_took < Duration::from_secs(10),
        "the sender took {flood_took:?}"
    );

    let _ = Command::new("kill")
        .arg("-CONT")
        .arg(recorder.id().to_string())
        .status();
    let _ = Command::new("kill")
        .arg("-INT")
        .arg(recorder.id().to_string())
        .status();
    let status = tokio::task::spawn_blocking(move || recorder.wait())
        .await
        .expect("joined")
        .expect("ends");
    assert_eq!(
        status.code(),
        Some(1),
        "a recording the helper cut short didn't do all it was asked"
    );
    let capture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
    let m = monitor_of(&capture);
    assert_eq!(m["ended"]["str"], "detached", "{m}");
    // What waited for the stopped recorder when the helper let go, carried
    // from the helper's last frame into the capture. The helper waits two
    // seconds for that frame to be read; on a machine slow enough that the
    // recorder is resumed later, the frame is lost, and the capture must say
    // the figure wasn't read rather than give one.
    let carried = held_when_let_go(&m, kind);
    println!(
        "RAN: a stopped recorder behind the helper on {}: detached, sender done in {flood_took:?}, others unharmed, {carried}",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopped_recorder_on_dbus_daemon() {
    a_stopped_recorder_is_detached_by_the_helper(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopped_recorder_on_dbus_broker() {
    a_stopped_recorder_is_detached_by_the_helper(BusKind::Broker).await;
}
