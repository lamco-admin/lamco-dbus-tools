//! Stage 3 against real recordings: A slow method in the right percentile,
//! and a deadlock among three services reported as a ring and a chain.

use std::process::{Command, Stdio};
use std::time::Duration;

use crate::harness::{BusKind, PrivateBus, Recorder};

/// What a recorded call to the 150 ms method must measure at least. Ten
/// milliseconds under its sleep, because the recorder and the service see the
/// call and the reply at slightly different instants.
const SLOW_FLOOR_NS: u64 = 140_000_000;

fn scratch(kind: BusKind, what: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lamco-dbus-{what}-{}-{}",
        kind.name(),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("a directory");
    dir
}

async fn start_recording(
    bus: &PrivateBus,
    seconds: &str,
    out: &std::path::Path,
) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--duration",
            seconds,
            "--out",
        ])
        .arg(out)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .recording()
        .await
}

fn tell_json(args: &[&str]) -> serde_json::Value {
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .arg("--json")
        .args(args)
        .output()
        .expect("dbustell runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("JSON")
}

/// `dbustell timing --max-p99` on the recording of a slow method and a quick one.
fn a_limit_between_them_fails_only_the_slow_method(out: &std::path::Path, dir: &std::path::Path) {
    // A limit between the two: The slow method fails it, in the exit status
    // and in the JUnit report, and the quick one passes.
    let junit = dir.join("timing.xml");
    let limited = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args([
            "timing",
            out.to_str().expect("a path"),
            "--max-p99",
            "100",
            "--junit",
        ])
        .arg(&junit)
        .output()
        .expect("dbustell runs");
    assert_eq!(
        limited.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&limited.stdout)
    );
    let text = String::from_utf8_lossy(&limited.stdout);
    assert!(
        text.contains("Over the limit of 100.00 ms at the 99th percentile"),
        "{text}"
    );
    let report = std::fs::read_to_string(&junit).expect("the report");
    let failed: Vec<&str> = report
        .lines()
        .filter(|l| l.contains("<testcase") && !l.ends_with("/>"))
        .collect();
    assert_eq!(failed.len(), 1, "{report}");
    assert!(failed[0].contains("com.example.Echo.Slow"), "{report}");
    assert!(
        report.contains("<testcase name=\"com.example.Echo com.example.Echo.Say\"/>"),
        "{report}"
    );
    let roomy = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args([
            "--quiet",
            "timing",
            out.to_str().expect("a path"),
            "--max-p99",
            "1000",
        ])
        .status()
        .expect("dbustell runs");
    assert!(roomy.success(), "every group is within a second");
}

async fn a_slow_method_shows_in_the_99th_percentile(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "slow") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = scratch(kind, "slow");
    let out = dir.join("rec.json");
    let child = start_recording(&bus, "6", &out).await;
    let caller = bus.connect().await;
    for i in 0..100 {
        // Four calls in a hundred take 150 ms; the rest answer at once.
        if i % 25 == 0 {
            caller
                .call_method(
                    Some("com.example.Echo"),
                    "/echo",
                    Some("com.example.Echo"),
                    "Slow",
                    &(150_u64,),
                )
                .await
                .expect("an answer");
        } else {
            caller
                .call_method(
                    Some("com.example.Echo"),
                    "/echo",
                    Some("com.example.Echo"),
                    "Say",
                    &("x",),
                )
                .await
                .expect("an answer");
        }
    }
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success());
    let timing = tell_json(&["timing", out.to_str().expect("a path"), "--by", "both"]);
    let groups = timing["groups"].as_array().expect("groups");
    let row = |member: &str| {
        groups
            .iter()
            .find(|g| {
                g["destination"] == "com.example.Echo"
                    && g["method"] == format!("com.example.Echo.{member}")
            })
            .unwrap_or_else(|| panic!("a row for {member}: {timing:#}"))
    };
    let (slow, say) = (row("Slow"), row("Say"));
    assert_eq!(slow["calls"], 4);
    assert_eq!(say["calls"], 96);
    // The service sleeps 150 ms, but the recorder and the service see the call and
    // the reply at slightly different instants. On a loaded runner the measured
    // time read 149 ms once, so the check leaves 10 ms of slack. It still tells
    // a slow method from a fast one, which answers in a few milliseconds.
    assert!(
        slow["distribution"]["min_ns"].as_u64().expect("a figure") >= SLOW_FLOOR_NS,
        "{slow}"
    );
    assert!(
        say["distribution"]["p99_ns"].as_u64().expect("a figure") < 50_000_000,
        "{say}"
    );
    // Of all 100 calls to the service, the slow four are past the 95th
    // percentile and at the 99th.
    let all: Vec<u64> = groups
        .iter()
        .filter(|g| g["destination"] == "com.example.Echo")
        .map(|g| g["calls"].as_u64().unwrap_or(0))
        .collect();
    assert_eq!(all.iter().sum::<u64>(), 100);
    let by_dest = tell_json(&[
        "timing",
        out.to_str().expect("a path"),
        "--by",
        "destination",
    ]);
    let echo = by_dest["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .find(|g| g["destination"] == "com.example.Echo")
        .expect("echo");
    assert!(
        echo["distribution"]["p95_ns"].as_u64().expect("p95") < 50_000_000,
        "{echo}"
    );
    assert!(
        echo["distribution"]["p99_ns"].as_u64().expect("p99") >= SLOW_FLOOR_NS,
        "{echo}"
    );
    assert!(
        timing["floor_ns"].as_u64().is_some(),
        "the bus answered Hello itself"
    );
    a_limit_between_them_fails_only_the_slow_method(&out, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "RAN: a slow method in the 99th percentile on {}",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_method_on_dbus_daemon() {
    a_slow_method_shows_in_the_99th_percentile(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_method_on_dbus_broker() {
    a_slow_method_shows_in_the_99th_percentile(BusKind::Broker).await;
}

async fn a_deadlock_of_three_is_a_ring_and_a_chain(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "dead") else {
        return;
    };
    let ring = bus.ring_services().await;
    let names: Vec<String> = ring
        .iter()
        .map(|c| c.unique_name().expect("a name").to_string())
        .collect();
    let dir = scratch(kind, "dead");
    let out = dir.join("rec.json");
    let child = start_recording(&bus, "3", &out).await;
    let caller = bus.connect().await;
    let me = caller.unique_name().expect("a name").to_string();
    let stuck = tokio::spawn(async move {
        let _ = caller
            .call_method(
                Some("com.example.RingA"),
                "/ring",
                Some("com.example.Ring"),
                "Forward",
                &(),
            )
            .await;
    });
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success());
    let found = tell_json(&["pending", out.to_str().expect("a path")]);
    let mut ring_names = names.clone();
    ring_names.sort();
    let low = ring_names[0].clone();
    let at = names.iter().position(|n| *n == low).expect("in the ring");
    let mut expected = names.clone();
    expected.rotate_left(at);
    let cycles: Vec<Vec<String>> = serde_json::from_value(found["cycles"].clone()).expect("cycles");
    assert_eq!(cycles, vec![expected], "{found:#}");
    let chains: Vec<Vec<String>> = serde_json::from_value(found["chains"].clone()).expect("chains");
    let mine: Vec<String> = std::iter::once(me).chain(names.iter().cloned()).collect();
    assert!(
        chains.contains(&mine),
        "the caller waits on A, A on B, B on C: {found:#}"
    );
    assert_eq!(
        found["pending"].as_array().map(Vec::len),
        Some(4),
        "{found:#}"
    );
    let findings = tell_json(&["findings", out.to_str().expect("a path")]);
    let ids: Vec<&str> = findings["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter_map(|f| f["id"].as_str())
        .collect();
    assert!(
        ids.contains(&"CALL-001") && ids.contains(&"CALL-002"),
        "{findings:#}"
    );
    stuck.abort();
    drop(ring);
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "RAN: a deadlock of three on {}: one ring, and the caller's chain into it",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deadlock_on_dbus_daemon() {
    a_deadlock_of_three_is_a_ring_and_a_chain(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deadlock_on_dbus_broker() {
    a_deadlock_of_three_is_a_ring_and_a_chain(BusKind::Broker).await;
}

fn observe(bus: &PrivateBus, out: &std::path::Path) {
    let status = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["--quiet", "--address", &bus.address, "observe", "--out"])
        .arg(out)
        .status()
        .expect("dbussee runs");
    assert!(status.success());
}

/// Two readings of one bus, with one service taken away and another
/// started between them: The comparison holds those two and nothing else.
async fn two_readings_differ_by_what_was_changed(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "cmp") else {
        return;
    };
    let dir = scratch(kind, "cmp");
    let (first, second) = (dir.join("before.json"), dir.join("after.json"));
    let echo = bus.echo_service().await;
    let _other = bus.connect().await;
    observe(&bus, &first);
    drop(echo);
    let _relay = bus.relay_service().await;
    let _another = bus.connect().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    observe(&bus, &second);
    let found = tell_json(&[
        "compare",
        first.to_str().expect("a path"),
        second.to_str().expect("a path"),
    ]);
    let c = &found["comparison"];
    assert_eq!(c["same_machine"], true);
    let diffs: Vec<(String, String)> = c["differences"]
        .as_array()
        .expect("differences")
        .iter()
        .map(|d| {
            (
                d["kind"].as_str().unwrap_or("").to_owned(),
                d["subject"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect();
    assert_eq!(
        diffs,
        vec![
            ("name".to_owned(), "com.example.Echo".to_owned()),
            ("name".to_owned(), "com.example.Relay".to_owned())
        ],
        "{found:#}"
    );
    let junit = dir.join("compare.xml");
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args([
            "compare",
            first.to_str().expect("a path"),
            second.to_str().expect("a path"),
            "--junit",
        ])
        .arg(&junit)
        .output()
        .expect("dbustell runs");
    assert!(out.status.success());
    let xml = std::fs::read_to_string(&junit).expect("written");
    assert!(xml.contains("tests=\"2\" failures=\"2\""), "{xml}");
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "RAN: compare on {}: the two changes made and no others",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn compare_on_dbus_daemon() {
    two_readings_differ_by_what_was_changed(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn compare_on_dbus_broker() {
    two_readings_differ_by_what_was_changed(BusKind::Broker).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scrubbed_capture_holds_no_secret_no_host_and_no_user() {
    let Ok(bus) = PrivateBus::start(BusKind::Daemon, "scrb") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = scratch(BusKind::Daemon, "scrb");
    let (rec, clean) = (dir.join("rec.json"), dir.join("clean.json"));
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--bodies",
            "decoded",
            "--duration",
            "2",
            "--out",
        ])
        .arg(&rec)
        .stdout(Stdio::null())
        .recording()
        .await;
    let caller = bus.connect().await;
    caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Say",
            &("the password is hunter2, ask ann@example.org",),
        )
        .await
        .expect("an answer");
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success());
    let raw = std::fs::read_to_string(&rec).expect("written");
    let user = std::env::var("USER").unwrap_or_default();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trim()
        .to_owned();
    assert!(
        raw.contains("hunter2"),
        "the recording holds the body before scrubbing"
    );
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args([
            "scrub",
            rec.to_str().expect("a path"),
            "--out",
            clean.to_str().expect("a path"),
        ])
        .output()
        .expect("dbustell runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&clean).expect("written");
    for secret in ["hunter2", "ann@example.org"] {
        assert!(!text.contains(secret), "{secret} is gone");
    }
    if raw.contains(&format!("/home/{user}/")) && user.len() >= 2 {
        assert!(
            !text.contains(&format!("/home/{user}/")),
            "the user's home is replaced"
        );
    }
    if host.len() >= 2 {
        assert!(
            !text.contains(&format!("\"{host}\"")),
            "the host name is gone"
        );
    }
    // The owner changes are still read, and the capture still reads.
    let names = tell_json(&["names", clean.to_str().expect("a path")]);
    assert!(
        names["ownership"]["joined"].as_u64().unwrap_or(0) >= 1,
        "{names:#}"
    );
    bundle_holds_no_secret(&rec, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    println!("RAN: scrub and bundle: no secret, email, host or home path left");
}

/// A bundle of `rec` holds its reports, and none of them the secret.
fn bundle_holds_no_secret(rec: &std::path::Path, dir: &std::path::Path) {
    let bundle = dir.join("bundle");
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["bundle", rec.to_str().expect("a path"), "--out"])
        .arg(&bundle)
        .output()
        .expect("dbustell runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for file in ["capture.json", "health.txt", "timing.txt", "README.txt"] {
        let body = std::fs::read_to_string(bundle.join(file))
            .unwrap_or_else(|_| panic!("{file} in the bundle"));
        assert!(!body.contains("hunter2"), "{file}");
    }
}
