//! Stage 11 against a real bus and real hooks: A call's time split at every
//! socket it crossed, and the cost of the hooks to sockets that aren't a
//! bus's.
//!
//! The hooks need `dbuskeep kernel` running with `CAP_BPF` and `CAP_PERFMON`,
//! which the gate hasn't, so these run only where
//! `LAMCO_DBUS_TOOLS_TEST_KERNEL_SOCKET` names its socket, and otherwise
//! say they didn't run. `docs/measurements/stage-11/run.sh` runs them so.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::harness::{BusKind, PrivateBus};

fn kernel_socket() -> Option<String> {
    std::env::var("LAMCO_DBUS_TOOLS_TEST_KERNEL_SOCKET").ok()
}

/// Every call followed, and each one's figures adding up.
fn check(split: &serde_json::Value) {
    let followed = split["split"].as_array().expect("calls").len();
    assert_eq!(
        followed, 200,
        "every call is followed through eight stamps: {split:#}"
    );
    for s in split["split"].as_array().expect("calls") {
        let gaps: i64 = s["gaps_ns"]
            .as_array()
            .expect("gaps")
            .iter()
            .map(|g| g.as_i64().expect("a gap"))
            .sum();
        assert_eq!(
            gaps,
            s["kernel_ns"].as_i64().expect("a span"),
            "the seven gaps sum to the kernel's span: {s:#}"
        );
        let whole = s["kernel_whole_ns"].as_u64().expect("a span");
        let own = s["own_ns"].as_u64().expect("a figure");
        assert_eq!(
            whole + own,
            s["caller_ns"].as_u64().expect("a figure"),
            "the kernel's span and the caller's own time are the caller's figure: {s:#}"
        );
    }
}

/// The run script keeps the two captures for the measurements' pages.
fn keep_captures(kind: BusKind, rec: &std::path::Path, acts: &std::path::Path) {
    if let Ok(keep) = std::env::var("LAMCO_DBUS_TOOLS_TEST_KEEP_DIR") {
        let keep = std::path::Path::new(&keep);
        let _ = std::fs::copy(rec, keep.join(format!("split-{}-rec.json", kind.name())));
        let _ = std::fs::copy(acts, keep.join(format!("split-{}-acts.json", kind.name())));
    }
}

/// `credentials`: The service's socket asks for its peer's credentials
/// before it connects, as sd-bus does, and so has an address of its own.
async fn split_at_every_socket(kind: BusKind, credentials: bool) {
    let what = format!(
        "the split at every socket on {}{}",
        kind.name(),
        if credentials {
            ", a service passing credentials"
        } else {
            ""
        }
    );
    let Some(socket) = kernel_socket() else {
        println!("NOT RUN: {what}: LAMCO_DBUS_TOOLS_TEST_KERNEL_SOCKET names no dbuskeep kernel");
        return;
    };
    let Ok(bus) = PrivateBus::start(kind, "k") else {
        return;
    };
    let _echo = if credentials {
        bus.echo_service_passing_credentials().await
    } else {
        bus.echo_service().await
    };
    let rec = bus.dir().join("rec.json");
    let recorder = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .env("LAMCO_DBUS_TOOLS_KERNEL_SOCKET", &socket)
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--no-host",
            "--kernel",
            "--duration",
            "4",
            "--out",
        ])
        .arg(&rec)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let acts = bus.dir().join("acts.json");
    let ran = Command::new(env!("CARGO_BIN_EXE_dbusdo"))
        .args(["--quiet", "--address", &bus.address, "--out"])
        .arg(&acts)
        .args([
            "call",
            "--repeat",
            "200",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Say",
            "s",
            "x",
        ])
        .output()
        .expect("dbusdo runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let status = tokio::task::spawn_blocking(move || {
        let mut r = recorder;
        r.wait()
    })
    .await
    .expect("joined")
    .expect("ends");
    assert!(status.success());
    let told = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "timing"])
        .arg(&rec)
        .arg("--caller")
        .arg(&acts)
        .arg("--split")
        .output()
        .expect("dbustell runs");
    assert!(
        told.status.success(),
        "{}",
        String::from_utf8_lossy(&told.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&told.stdout).expect("JSON");
    let split = &doc["split"];
    assert_eq!(split["acts"], 200, "{split:#}");
    assert_eq!(
        split["outside"], 0,
        "no call's stamps fall outside its caller's span: {split:#}"
    );
    check(split);
    if !credentials {
        keep_captures(kind, &rec, &acts);
    }
    ran_report(&what, split);
}

fn ran_report(what: &str, split: &serde_json::Value) {
    let median = |k: &str| split[k]["median_ns"].as_u64().unwrap_or(0) as f64 / 1e3;
    println!(
        "RAN: {what}: 200 of 200 calls followed; median {:.1} µs at the caller, of it \
         {:.1} µs in the bus, {:.1} µs in the service, {:.1} µs across the sockets and {:.1} µs the caller's own; \
         writes up to {:.1} µs long",
        median("caller"),
        median("bus"),
        median("service"),
        median("sockets"),
        median("own"),
        split["most_write_ns"].as_u64().unwrap_or(0) as f64 / 1e3
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_on_dbus_daemon() {
    split_at_every_socket(BusKind::Daemon, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_on_dbus_daemon_with_a_service_passing_credentials() {
    split_at_every_socket(BusKind::Daemon, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_on_dbus_broker() {
    split_at_every_socket(BusKind::Broker, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_on_dbus_broker_with_a_service_passing_credentials() {
    split_at_every_socket(BusKind::Broker, true).await;
}

/// One byte written to one end and read from the other, on one thread, the
/// median of five runs, in nanoseconds: One pass through each of the four
/// hooks, and no waiting on another thread, so what's measured is the two
/// system calls the hooks sit on.
fn write_and_read(mut a: UnixStream, mut b: UnixStream, n: usize) -> f64 {
    let mut runs = Vec::new();
    let mut byte = [7u8; 1];
    for _ in 0..5 {
        let started = Instant::now();
        for _ in 0..n {
            a.write_all(&byte).expect("written");
            b.read_exact(&mut byte).expect("read");
        }
        runs.push(started.elapsed().as_nanos() as f64 / n as f64);
    }
    runs.sort_by(f64::total_cmp);
    runs[2]
}

/// What the hooks cost a socket that isn't a bus's: Run with the hooks
/// loaded and without, and compared by the run script.
#[test]
fn write_and_read_on_sockets_that_are_not_a_bus() {
    // Fewer under emulation, where each pass is about 70 times as long.
    let n = std::env::var("LAMCO_DBUS_TOOLS_TEST_COST_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200_000);
    let (a, b) = UnixStream::pair().expect("a pair");
    let unnamed = write_and_read(a, b, n);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cost-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("not-a-bus.sock");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).expect("bound");
    let client = UnixStream::connect(&path).expect("connected");
    let (server, _) = listener.accept().expect("accepted");
    let named = write_and_read(client, server, n);
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "RAN: a byte written and read on a socket that isn't a bus's, median of 5 runs of {n}: {unnamed:.0} ns \
         unnamed (a pair), {named:.0} ns named (bound to a path); hooks {}",
        if kernel_socket().is_some() {
            "loaded"
        } else {
            "as the machine has them"
        }
    );
}
