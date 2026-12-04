//! Stage 2 against real buses: `dbussee record` takes a service's traffic
//! both ways, starts nothing, and when its writer falls behind it detaches
//! itself before the bus harms anyone.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::harness::{BusKind, PrivateBus, STARTER};

fn field<'a>(value: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
    value["map"]
        .as_array()
        .and_then(|pairs| pairs.iter().find(|pair| pair[0] == key))
        .map_or(&serde_json::Value::Null, |pair| &pair[1])
}

fn messages(capture: &serde_json::Value) -> Vec<&serde_json::Value> {
    capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| r["mechanism_id"] == "bus-messages")
        .map(|r| &r["payload"])
        .collect()
}

fn monitor(capture: &serde_json::Value) -> &serde_json::Value {
    capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|r| r["mechanism_id"] == "instrument" && r["member"] == "monitor")
        .map(|r| &r["payload"])
        .expect("the monitor's record")
}

async fn takes_a_service_both_ways(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "rec") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--json",
            "--address",
            &bus.address,
            "record",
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
    for i in 0..5 {
        let said = format!("call {i}");
        caller
            .call_method(
                Some("com.example.Echo"),
                "/echo",
                Some("com.example.Echo"),
                "Say",
                &(said.as_str(),),
            )
            .await
            .expect("the echo service answers");
    }
    let out = child.wait_with_output().expect("dbussee ends");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let capture: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");

    let all = messages(&capture);
    let calls: Vec<_> = all
        .iter()
        .filter(|m| field(m, "member")["str"] == "Say")
        .collect();
    assert_eq!(calls.len(), 5, "every call was recorded on {}", kind.name());
    // Each call's reply is there, found by the call's serial.
    for call in &calls {
        let serial = &field(call, "serial")["u32"];
        let caller_name = &field(call, "sender")["str"];
        let replied = all.iter().any(|m| {
            field(m, "reply_serial")["u32"] == *serial
                && field(m, "destination")["str"] == *caller_name
        });
        assert!(
            replied,
            "the reply to serial {serial} was recorded on {}",
            kind.name()
        );
    }
    // Bodies are a length unless asked for.
    assert!(field(calls[0], "body").is_null() && field(calls[0], "body_sha256").is_null());
    assert_eq!(field(monitor(&capture), "ended")["str"], "stopped");
    assert!(!bus.starter_was_started());
    println!("RAN: record a service on {}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn record_on_dbus_daemon() {
    takes_a_service_both_ways(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn record_on_dbus_broker() {
    takes_a_service_both_ways(BusKind::Broker).await;
}

/// The guard. The writer is slowed to fall behind, a sender floods the bus
/// with large signals, and the recorder has to detach itself. Measured
/// without the guard on 2026-11-28: dbus-daemon stalled the sender, and
/// dbus-broker disconnected the sender and an unrelated program. Here the
/// sender finishes, the unrelated program still answers, and the recorder
/// says where it stopped.
async fn detaches_before_the_bus_acts(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "guard") else {
        return;
    };
    let echo = bus.echo_service().await;
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--json",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--duration",
            "20",
            "--budget",
            "1",
        ])
        .env("LAMCO_DBUS_TOOLS_TEST_WRITER_DELAY_MS", "50")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(700)).await;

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

    let out = child.wait_with_output().expect("dbussee ends");
    assert_eq!(
        out.status.code(),
        Some(1),
        "a recorder that detached recorded less than asked"
    );
    let capture: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let m = monitor(&capture);
    assert_eq!(field(m, "ended")["str"], "detached", "{m}");
    let high = field(m, "high_water_bytes")["u64"]
        .as_u64()
        .unwrap_or(u64::MAX);
    assert!(
        high <= 1024 * 1024,
        "never more than the budget was held: {high}"
    );
    // What waited when it detached is in the capture, through the helper as
    // through the recorder's own monitor.
    let held = field(m, "ended_detail")["map"]
        .as_array()
        .and_then(|d| d.iter().find(|p| p[0] == "held_bytes"))
        .and_then(|p| p[1]["u64"].as_u64())
        .unwrap_or(0);
    assert!(held > 0, "the bytes held when it detached: {m}");

    // Nobody else was harmed: The sender was never slowed for long, and the
    // unrelated service and its callers are still on the bus.
    assert!(
        flood_took < Duration::from_secs(10),
        "the sender took {flood_took:?}"
    );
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
    drop(echo);
    println!(
        "RAN: the guard on {}: detached, sender done in {flood_took:?}, others unharmed",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_on_dbus_daemon() {
    detaches_before_the_bus_acts(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_on_dbus_broker() {
    detaches_before_the_bus_acts(BusKind::Broker).await;
}

#[test]
fn record_without_a_filter_is_refused_and_starts_nothing() {
    let out = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["record", "--address", "unix:path=/nonexistent/x"])
        .output()
        .expect("dbussee runs");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--all"));
    let _ = STARTER;
}

/// Runs `dbussee record` on `bus` with `args` while `act` runs, and returns
/// its exit code and what it wrote to `out`.
async fn record_while<F: std::future::Future<Output = ()>>(
    bus: &PrivateBus,
    args: &[&str],
    act: F,
) -> (Option<i32>, String) {
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["--address", &bus.address, "record"])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(700)).await;
    act.await;
    let out = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("dbussee ends");
    (
        out.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn ring_of(capture: &serde_json::Value) -> &serde_json::Value {
    capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|r| r["mechanism_id"] == "instrument" && r["member"] == "ring")
        .map(|r| &r["payload"])
        .expect("the ring's record")
}

async fn the_ring_fires_on_an_error(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "ring") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = std::env::temp_dir().join(format!(
        "lamco-dbus-ring-{}-{}",
        kind.name(),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("a directory");

    let out = dir.join("error.json");
    let (code, said) = record_while(
        &bus,
        &[
            "--service",
            "com.example.Echo",
            "--ring",
            "30",
            "--after",
            "1",
            "--on-error",
            "--duration",
            "15",
            "--out",
            out.to_str().expect("a path"),
        ],
        async {
            let caller = bus.connect().await;
            for i in 0..3 {
                let _ = caller
                    .call_method(
                        Some("com.example.Echo"),
                        "/echo",
                        Some("com.example.Echo"),
                        "Say",
                        &(format!("{i}"),),
                    )
                    .await;
            }
            let failed = caller
                .call_method(
                    Some("com.example.Echo"),
                    "/echo",
                    Some("com.example.Echo"),
                    "Fail",
                    &(),
                )
                .await;
            assert!(failed.is_err());
        },
    )
    .await;
    assert_eq!(code, Some(0), "{said}");
    let capture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
    let ring = ring_of(&capture);
    assert_eq!(field(ring, "fired")["bool"], true);
    assert!(
        field(ring, "fired_by")["str"]
            .as_str()
            .unwrap_or("")
            .contains("org.freedesktop.DBus.Error.Failed"),
        "{ring}"
    );
    let said_calls = messages(&capture)
        .iter()
        .filter(|m| field(m, "member")["str"] == "Say")
        .count();
    assert_eq!(
        said_calls,
        3,
        "what led up to the trigger was kept on {}",
        kind.name()
    );

    let _ = std::fs::remove_dir_all(&dir);
    println!("RAN: the ring on {}: fired on an error", kind.name());
}

async fn the_ring_fires_on_a_call_left_waiting(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "rngp") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = std::env::temp_dir().join(format!(
        "lamco-dbus-ringp-{}-{}",
        kind.name(),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("a directory");
    let out = dir.join("pending.json");
    let (code, said) = record_while(
        &bus,
        &[
            "--service",
            "com.example.Echo",
            "--ring",
            "30",
            "--after",
            "0",
            "--on-pending",
            "500",
            "--duration",
            "15",
            "--out",
            out.to_str().expect("a path"),
        ],
        async {
            let caller = bus.connect().await;
            let _ = caller
                .call_method(
                    Some("com.example.Echo"),
                    "/echo",
                    Some("com.example.Echo"),
                    "Slow",
                    &(2000_u64,),
                )
                .await;
        },
    )
    .await;
    assert_eq!(code, Some(0), "{said}");
    let capture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
    let by = field(ring_of(&capture), "fired_by")["str"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(
        by.contains("com.example.Echo.Slow") && by.contains("no reply after"),
        "{by}"
    );

    // A ring that never fires kept nothing and says so.
    let (code, said) = record_while(
        &bus,
        &[
            "--service",
            "com.example.Echo",
            "--ring",
            "30",
            "--on-error",
            "--duration",
            "1",
        ],
        async {},
    )
    .await;
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("No trigger fired"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!bus.starter_was_started());
    println!(
        "RAN: the ring on {}: fired on a slow call, and kept nothing unfired",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ring_on_dbus_daemon() {
    the_ring_fires_on_an_error(BusKind::Daemon).await;
    the_ring_fires_on_a_call_left_waiting(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ring_on_dbus_broker() {
    the_ring_fires_on_an_error(BusKind::Broker).await;
    the_ring_fires_on_a_call_left_waiting(BusKind::Broker).await;
}

async fn a_stream_is_whole_and_ends_at_its_cap(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "strm") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = std::env::temp_dir().join(format!(
        "lamco-dbus-stream-{}-{}",
        kind.name(),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("a directory");
    let out = dir.join("s.jsonl");
    let (code, said) = record_while(
        &bus,
        &[
            "--service",
            "com.example.Echo",
            "--stream",
            "--size-cap",
            "1",
            "--duration",
            "15",
            "--bodies",
            "raw",
            "--out",
            out.to_str().expect("a path"),
        ],
        async {
            let caller = bus.connect().await;
            let big = "x".repeat(16 * 1024);
            for _ in 0..80 {
                if caller
                    .call_method(
                        Some("com.example.Echo"),
                        "/echo",
                        Some("com.example.Echo"),
                        "Say",
                        &(big.as_str(),),
                    )
                    .await
                    .is_err()
                {
                    break;
                }
            }
        },
    )
    .await;
    assert_eq!(code, Some(0), "{said}");
    let text = std::fs::read_to_string(&out).expect("written");
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("each line is JSON"))
        .collect();
    assert!(lines[0].get("opened").is_some());
    let closed = &lines.last().expect("lines")["closed"];
    assert_eq!(closed["ended"], "size_cap", "{closed}");
    assert!(text.len() as u64 >= 1024 * 1024);
    let raw = lines
        .iter()
        .filter_map(|l| l.get("record"))
        .find(|r| r["mechanism_id"] == "bus-messages")
        .map(|r| field(&r["payload"], "body_raw").clone())
        .expect("a message");
    assert!(!raw.is_null(), "a raw body is kept");
    // The other toolkit reads it as a capture.
    let tell = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .arg("health")
        .arg(&out)
        .output()
        .expect("dbustell runs");
    assert!(
        tell.status.success(),
        "{}",
        String::from_utf8_lossy(&tell.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "RAN: a stream on {}: whole, and ended at its size cap",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_on_dbus_daemon() {
    a_stream_is_whole_and_ends_at_its_cap(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_on_dbus_broker() {
    a_stream_is_whole_and_ends_at_its_cap(BusKind::Broker).await;
}

#[test]
fn a_stream_needs_a_file_and_until_file_must_not_exist_yet() {
    let out = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["record", "--all", "--stream"])
        .output()
        .expect("dbussee runs");
    assert_eq!(out.status.code(), Some(2));
    let out = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["record", "--all", "--until-file", "/"])
        .output()
        .expect("dbussee runs");
    assert_eq!(out.status.code(), Some(2));
}

/// Many recorders of the whole bus starting at once, on a bus with many
/// connections: Each one's snapshot asks the bus about every connection, and
/// on dbus-broker each answer carries the connection's process descriptor.
/// Every monitor gets a copy of every message, those answers among them, so
/// the descriptors in flight grow with the recorders and the connections
/// together, past dbus-broker's descriptors for one user, when it disconnects
/// monitors. Every recorder must end as asked.
async fn many_recorders_at_once(kind: crate::harness::BusKind) {
    use std::process::{Command, Stdio};
    let Ok(bus) = crate::harness::PrivateBus::start(kind, "many") else {
        return;
    };
    let mut idle = Vec::new();
    for _ in 0..30 {
        idle.push(bus.connect().await);
    }
    let dir = bus.dir().to_path_buf();
    let recorders: Vec<_> = (0..40)
        .map(|i| {
            let out = dir.join(format!("m{i}.json"));
            let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
                .args([
                    "--quiet",
                    "--address",
                    &bus.address,
                    "record",
                    "--all",
                    "--no-keep",
                ])
                .args(["--no-host", "--duration", "4", "--out"])
                .arg(&out)
                .stdout(Stdio::null())
                .stderr(std::fs::File::create(out.with_extension("err")).expect("its log"))
                .spawn()
                .expect("dbussee runs");
            (child, out)
        })
        .collect();
    let mut failed = Vec::new();
    for (child, out) in recorders {
        let status = tokio::task::spawn_blocking(move || {
            let mut c = child;
            c.wait()
        })
        .await
        .expect("joined")
        .expect("ends");
        if !status.success() {
            failed.push(format!(
                "{}: {status}: {}",
                out.display(),
                std::fs::read_to_string(out.with_extension("err")).unwrap_or_default()
            ));
        }
    }
    drop(idle);
    assert!(
        failed.is_empty(),
        "{} of 40 recorders on {} didn't end as asked:\n{}",
        failed.len(),
        kind.name(),
        failed.join("\n")
    );
    println!(
        "RAN: 40 recorders of the whole bus at once on {}, 30 other connections: Every one ended as asked",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_recorders_at_once_on_dbus_daemon() {
    many_recorders_at_once(crate::harness::BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_recorders_at_once_on_dbus_broker() {
    many_recorders_at_once(crate::harness::BusKind::Broker).await;
}

/// Whether a monitor is given the descriptors of the messages it sees: A
/// signal carrying one descriptor, sent while a monitor connection that can
/// take descriptors watches. Both buses give them, which is why a snapshot's
/// answers, each with a process descriptor, once ran dbus-broker's monitors out
/// of the user's quota of 64.
async fn a_monitor_s_descriptors(kind: crate::harness::BusKind) -> Option<(u32, usize)> {
    use futures_util::StreamExt;
    let Ok(bus) = crate::harness::PrivateBus::start(kind, "fdm") else {
        return None;
    };
    let monitor = bus.connect().await;
    monitor
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus.Monitoring"),
            "BecomeMonitor",
            &(vec!["interface='com.example.Fd'"], 0_u32),
        )
        .await
        .expect("a monitor");
    let mut stream = zbus::MessageStream::from(&monitor);
    let sender = bus.connect().await;
    let file = std::fs::File::open("/dev/null").expect("/dev/null");
    sender
        .emit_signal(
            None::<()>,
            "/fd",
            "com.example.Fd",
            "Carry",
            &(zbus::Fd::from(&file),),
        )
        .await
        .expect("sent");
    let seen = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(m)) = stream.next().await {
            if m.header().member().is_some_and(|n| n.as_str() == "Carry") {
                return Some((m.header().unix_fds().unwrap_or(0), m.data().fds().len()));
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    let (sent, given) = seen.expect("the monitor saw the signal");
    println!(
        "RAN: a monitor on {} is given {given} of the {sent} descriptor(s) a message it sees carries",
        kind.name()
    );
    Some((sent, given))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_monitor_s_descriptors_on_dbus_daemon() {
    if let Some(seen) = a_monitor_s_descriptors(crate::harness::BusKind::Daemon).await {
        assert_eq!(
            seen,
            (1, 1),
            "dbus-daemon gives a monitor the descriptors it sees"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_monitor_s_descriptors_on_dbus_broker() {
    if let Some((sent, given)) = a_monitor_s_descriptors(crate::harness::BusKind::Broker).await {
        assert_eq!(
            (sent, given),
            (1, 1),
            "dbus-broker gives a monitor the descriptors it sees"
        );
    }
}
