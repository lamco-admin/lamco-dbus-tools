//! Stage 4 against real buses: A service that starts slowly is timed within
//! the stated uncertainty, and one that fails to start is reported with the
//! reason the daemon or the service manager logged.

use std::process::{Command, Stdio};
use std::time::Duration;

use crate::harness::{BusKind, PrivateBus};

pub(crate) fn monotonic_ns() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(t.tv_sec).unwrap_or(0) * 1_000_000_000 + u64::try_from(t.tv_nsec).unwrap_or(0)
}

/// How long a recorder is given to become a monitor before a test acts. The
/// recorder says nothing when it's listening, and under a machine's full load
/// (both of the gate's test runs, and builds beside them) 700 ms was too short
/// for it on dbus-broker: It missed the start the test made and found none.
const SETTLE: Duration = Duration::from_secs(2);

async fn settle() {
    tokio::time::sleep(SETTLE).await;
}

/// Records for `seconds` after the settle, which the recording's length takes
/// in, so a longer settle never shortens what a test has to act in.
fn record(bus: &PrivateBus, out: &std::path::Path, seconds: &str) -> std::process::Child {
    let seconds = (seconds.parse::<u64>().expect("whole seconds") + SETTLE.as_secs()).to_string();
    Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--duration",
            &seconds,
            "--out",
        ])
        .arg(out)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("dbussee runs")
}

fn activation_of(capture: &std::path::Path, name: &str) -> (serde_json::Value, Option<u64>) {
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "activation"])
        .arg(capture)
        .output()
        .expect("dbustell runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let found = doc["activations"]
        .as_array()
        .expect("activations")
        .iter()
        .find(|a| a["name"] == name)
        .unwrap_or_else(|| panic!("an activation of {name}: {doc:#}"))
        .clone();
    (found, doc["uncertainty_ns"].as_u64())
}

async fn a_slow_start_is_timed_within_its_uncertainty(kind: BusKind) {
    if !crate::harness::journal_for(&format!(
        "a slow start against the journal's line on {}",
        kind.name()
    )) {
        return;
    }
    let name = "com.example.SlowStart";
    let Ok(bus) = PrivateBus::start_with_services(
        kind,
        "slws",
        &[(name, "sleep 1; touch {dir}/ready; sleep 20")],
    ) else {
        return;
    };
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "4");
    settle().await;
    let caller = bus.connect().await;
    let requested = monotonic_ns();
    let waiting = tokio::spawn(async move {
        let _ = caller
            .call_method(
                Some(name),
                "/",
                Some("org.freedesktop.DBus.Peer"),
                "Ping",
                &(),
            )
            .await;
    });
    // A deadline, so a bus that never starts the service fails the test
    // instead of holding it forever.
    let ready = bus.dir().join("ready");
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !ready.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "{name} wasn't started within 30 s"
        );
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let asking = monotonic_ns();
    let owner = zbus::connection::Builder::address(bus.address.as_str())
        .name(name)
        .build()
        .await
        .expect("the name taken");
    let taken = monotonic_ns();
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success());
    let (found, uncertainty) = activation_of(&out, name);
    assert_eq!(found["outcome"], "started", "{found:#}");
    let reported = found["to_acquired_ns"].as_u64().expect("a figure");
    let truth = taken - requested;
    let u = uncertainty.expect("an uncertainty");
    // The test knows the name was taken between its asking and its builder
    // returning, which on a loaded machine can be a long while: The builder
    // goes on to set up its connection after the name is granted. The
    // reported figure has to fall in that window, within what it states and
    // the test's own slack, the readings being just before the call is sent.
    let slack = 5_000_000;
    let earliest = asking - requested;
    assert!(
        reported + u + slack >= earliest && reported <= truth + u + slack,
        "reported {reported} ns, the test saw the name taken between {earliest} and {truth} ns, ± {u} ns stated"
    );
    assert!(truth >= 1_000_000_000, "the service took its second");
    let started = found["to_started_ns"]
        .as_u64()
        .expect("the journal's start line");
    assert!(
        started < reported,
        "the start began before the name was taken"
    );
    let found = act_findings(&out);
    assert_eq!(ids(&found), ["ACT-002"], "{found:#?}");
    waiting.abort();
    drop(owner);
    println!(
        "RAN: a slow start on {}: reported {:.1} ms, the test saw {:.1} ms, stated ± {:.3} ms; started {:.1} ms in",
        kind.name(),
        reported as f64 / 1e6,
        truth as f64 / 1e6,
        u as f64 / 1e6,
        started as f64 / 1e6
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_start_on_dbus_daemon() {
    a_slow_start_is_timed_within_its_uncertainty(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_start_on_dbus_broker() {
    a_slow_start_is_timed_within_its_uncertainty(BusKind::Broker).await;
}

async fn a_failed_start_says_why(kind: BusKind) {
    if !crate::harness::journal_for(&format!(
        "a failed start's logged reason on {}",
        kind.name()
    )) {
        return;
    }
    let name = "com.example.WontStart";
    let Ok(bus) = PrivateBus::start_with_services(
        kind,
        "fail",
        &[(name, "echo cannot start: no config >&2; exit 3")],
    ) else {
        return;
    };
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "3");
    settle().await;
    let caller = bus.connect().await;
    let answer = tokio::time::timeout(
        Duration::from_secs(2),
        caller.call_method(
            Some(name),
            "/",
            Some("org.freedesktop.DBus.Peer"),
            "Ping",
            &(),
        ),
    )
    .await
    .expect("an answer in time");
    assert!(answer.is_err(), "a service that exits can't answer");
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success());
    let (found, _) = activation_of(&out, name);
    assert_eq!(found["outcome"], "failed", "{found:#}");
    let why = found["failed"]["why"]
        .as_str()
        .unwrap_or_else(|| panic!("a logged reason: {found:#}"));
    let who = found["failed"]["logged_by"].as_str().unwrap_or("");
    match kind {
        BusKind::Daemon => {
            assert_eq!(who, "the bus");
            assert!(why.contains("exited with status 3"), "{why}");
            let said: Vec<&str> = found["service_said"]
                .as_array()
                .expect("a list")
                .iter()
                .filter_map(|s| s.as_str())
                .collect();
            assert!(said.contains(&"cannot start: no config"), "{found:#}");
        }
        BusKind::Broker => {
            assert_eq!(who, "the service manager");
            assert!(why.contains("status=3"), "{why}");
        }
    }
    let found = act_findings(&out);
    assert_eq!(ids(&found), ["ACT-001"], "{found:#?}");
    println!(
        "RAN: a failed start on {}: {who} logged \"{why}\"",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_start_on_dbus_daemon() {
    a_failed_start_says_why(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_start_on_dbus_broker() {
    a_failed_start_says_why(BusKind::Broker).await;
}

/// A program that stops reading: `gdbus monitor`, which subscribes with an
/// ordinary match rule, stopped while 2 MiB of the signals it asked for are
/// sent. A monitor of the bus's own kind gives up its unique name, so the
/// bus's counters can't name one. The counters show the queue, and the
/// findings name it.
async fn a_stopped_reader_is_found(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "queu") else {
        return;
    };
    let flooder = zbus::connection::Builder::address(bus.address.as_str())
        .name("com.example.Flood")
        .build()
        .await
        .expect("the flooder");
    let Ok(mut monitor) = Command::new("gdbus")
        .args([
            "monitor",
            "--address",
            &bus.address,
            "--dest",
            "com.example.Flood",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        println!(
            "NOT RUN: a stopped reader on {}: gdbus isn't installed",
            kind.name()
        );
        return;
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    let _ = Command::new("kill")
        .arg("-STOP")
        .arg(monitor.id().to_string())
        .status();
    let blob = vec![1_u8; 64 * 1024];
    for _ in 0..32 {
        flooder
            .emit_signal(
                None::<&str>,
                "/flood",
                "com.example.Flood",
                "Blob",
                &(blob.as_slice(),),
            )
            .await
            .expect("sent");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let out = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--json",
            "--address",
            &bus.address,
            "stats",
            "--count",
            "3",
            "--every",
            "0.2",
        ])
        .output()
        .expect("dbussee runs");
    let _ = Command::new("kill")
        .arg("-CONT")
        .arg(monitor.id().to_string())
        .status();
    let _ = monitor.kill();
    let _ = monitor.wait();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let path = bus.dir().join("stats.json");
    std::fs::write(&path, &out.stdout).expect("written");
    let findings = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "findings"])
        .arg(&path)
        .output()
        .expect("dbustell runs");
    let doc: serde_json::Value = serde_json::from_slice(&findings.stdout).expect("JSON");
    let stuck: Vec<&serde_json::Value> = doc["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["id"] == "NAME-005")
        .collect();
    assert_eq!(stuck.len(), 1, "{doc:#}");
    println!(
        "RAN: a stopped reader on {}: {}",
        kind.name(),
        stuck[0]["detail"].as_str().unwrap_or("")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopped_reader_on_dbus_daemon() {
    a_stopped_reader_is_found(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopped_reader_on_dbus_broker() {
    a_stopped_reader_is_found(BusKind::Broker).await;
}

/// A refused call is joined to the bus's own log line about it.
async fn a_refusal_names_its_log_line(kind: BusKind) {
    if !crate::harness::journal_for(&format!("a refusal's log line on {}", kind.name())) {
        return;
    }
    let deny = r#"<deny send_destination="com.example.Echo" send_interface="com.example.Echo" send_member="Fail"/>"#;
    let Ok(bus) = PrivateBus::start_with_policy(kind, "rfus", &[], deny) else {
        return;
    };
    let _echo = bus.echo_service().await;
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "2");
    settle().await;
    let caller = bus.connect().await;
    let refused = caller
        .call_method(
            Some("com.example.Echo"),
            "/echo",
            Some("com.example.Echo"),
            "Fail",
            &(),
        )
        .await;
    assert!(
        format!("{refused:?}").contains("AccessDenied"),
        "{refused:?}"
    );
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success());
    let errors = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "errors"])
        .arg(&out)
        .output()
        .expect("dbustell runs");
    let doc: serde_json::Value = serde_json::from_slice(&errors.stdout).expect("JSON");
    let row = doc["errors"]
        .as_array()
        .expect("errors")
        .iter()
        .find(|r| {
            r["error_name"]
                .as_str()
                .is_some_and(|n| n.ends_with(".AccessDenied"))
        })
        .unwrap_or_else(|| panic!("the refusal: {doc:#}"))
        .clone();
    assert_eq!(row["by_bus"], true);
    let logged = row["logged"].as_str().map(str::to_owned);
    if kind == BusKind::Daemon {
        let line = logged.clone().expect("dbus-daemon logs a refusal");
        assert!(
            line.contains("Rejected") && line.contains("member=\"Fail\""),
            "{line}"
        );
    }
    println!(
        "RAN: a refusal on {}: logged {}",
        kind.name(),
        logged.as_deref().unwrap_or("nothing the lens joins to")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refusal_on_dbus_daemon() {
    a_refusal_names_its_log_line(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refusal_on_dbus_broker() {
    a_refusal_names_its_log_line(BusKind::Broker).await;
}

/// The `ACT-` findings of a capture: Each identifier and its detail.
fn act_findings(capture: &std::path::Path) -> Vec<(String, String)> {
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "findings"])
        .arg(capture)
        .output()
        .expect("dbustell runs");
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    doc["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter_map(|f| {
            let id = f["id"].as_str()?;
            id.starts_with("ACT-")
                .then(|| (id.to_owned(), f["detail"].as_str().unwrap_or("").to_owned()))
        })
        .collect()
}

fn ids(found: &[(String, String)]) -> Vec<&str> {
    found.iter().map(|(id, _)| id.as_str()).collect()
}

/// Waits for a started service's program to say it's running, then takes
/// its name for it, as the program itself would.
async fn take_when_ready(bus: &PrivateBus, name: &str) -> zbus::Connection {
    let ready = bus.dir().join("ready");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !ready.exists() {
        assert!(std::time::Instant::now() < deadline, "{name} never ran");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    zbus::connection::Builder::address(bus.address.as_str())
        .name(name.to_owned())
        .build()
        .await
        .expect("the name taken")
}

/// Asks for `name` as a client would, which starts it, and takes the name
/// for the started program. The call gets no answer: The connection taking
/// the name serves nothing, so it ends at its time limit.
async fn start_and_take(
    bus: &PrivateBus,
    caller: &zbus::Connection,
    name: &str,
) -> zbus::Connection {
    let caller = caller.clone();
    let asked = name.to_owned();
    let call = tokio::spawn(async move {
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            caller.call_method(
                Some(asked.as_str()),
                "/",
                Some("org.freedesktop.DBus.Peer"),
                "Ping",
                &(),
            ),
        )
        .await;
    });
    let owner = take_when_ready(bus, name).await;
    let _ = call.await;
    owner
}

fn ended(child: std::process::Child) {
    let out = child.wait_with_output().expect("the recorder ends");
    assert!(out.status.success(), "the recorder failed");
}

/// A service that starts at once and is answered: Nothing to find.
async fn a_clean_start_shows_none(kind: BusKind) {
    let name = "com.example.Clean";
    let Ok(bus) = PrivateBus::start_with_services(
        kind,
        "actclean",
        &[
            (name, "touch {dir}/ready; sleep 5"),
            ("com.example.Running", "sleep 5"),
        ],
    ) else {
        return;
    };
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "5");
    settle().await;
    let caller = bus.connect().await;
    let owner = start_and_take(&bus, &caller, name).await;
    // Asking for a running service to be started starts nothing, so a caller
    // that leaves after asking left no start behind. The name was taken
    // before anyone asked, as a service already running has it.
    let running = zbus::connection::Builder::address(bus.address.as_str())
        .name("com.example.Running")
        .build()
        .await
        .expect("the name taken");
    let late = bus.connect().await;
    let reply: u32 = late
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "StartServiceByName",
            &("com.example.Running", 0u32),
        )
        .await
        .expect("an answer")
        .body()
        .deserialize()
        .expect("a number");
    assert_eq!(reply, 2, "the bus says it's already running");
    drop(late);
    tokio::time::sleep(Duration::from_millis(100)).await;
    tokio::task::spawn_blocking(move || ended(child))
        .await
        .expect("joined");
    let found = act_findings(&out);
    assert!(found.is_empty(), "{found:#?}");
    let (a, _) = activation_of(&out, name);
    assert_eq!(a["outcome"], "started", "{a:#}");
    drop(owner);
    drop(running);
    println!(
        "RAN: a clean start on {} shows no ACT- finding",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clean_start_on_dbus_daemon() {
    a_clean_start_shows_none(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clean_start_on_dbus_broker() {
    a_clean_start_shows_none(BusKind::Broker).await;
}

/// ACT-003: A call to a name no one owns and no file provides.
async fn an_unknown_name_is_found(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "actunknown") else {
        return;
    };
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "2");
    settle().await;
    let caller = bus.connect().await;
    let answer = caller
        .call_method(
            Some("com.example.Nobody"),
            "/",
            Some("org.freedesktop.DBus.Peer"),
            "Ping",
            &(),
        )
        .await;
    assert!(answer.is_err());
    tokio::task::spawn_blocking(move || ended(child))
        .await
        .expect("joined");
    let found = act_findings(&out);
    assert_eq!(ids(&found), ["ACT-003"], "{found:#?}");
    assert!(found[0].1.contains("com.example.Nobody"), "{found:#?}");
    println!("RAN: ACT-003 on {}: {}", kind.name(), found[0].1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_name_on_dbus_daemon() {
    an_unknown_name_is_found(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_name_on_dbus_broker() {
    an_unknown_name_is_found(BusKind::Broker).await;
}

/// ACT-004: The caller leaves before the service it asked for takes its name.
async fn a_caller_that_left_is_found(kind: BusKind) {
    let name = "com.example.Abandoned";
    let Ok(bus) = PrivateBus::start_with_services(
        kind,
        "actleft",
        &[(name, "sleep 0.5; touch {dir}/ready; sleep 5")],
    ) else {
        return;
    };
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "3");
    settle().await;
    let caller = bus.connect().await;
    let waiting = tokio::spawn(async move {
        let _ = caller
            .call_method(
                Some(name),
                "/",
                Some("org.freedesktop.DBus.Peer"),
                "Ping",
                &(),
            )
            .await;
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    // The caller gives up: Its only connection closes.
    waiting.abort();
    let _ = waiting.await;
    let owner = take_when_ready(&bus, name).await;
    tokio::task::spawn_blocking(move || ended(child))
        .await
        .expect("joined");
    let found = act_findings(&out);
    assert_eq!(ids(&found), ["ACT-004"], "{found:#?}");
    drop(owner);
    println!("RAN: ACT-004 on {}: {}", kind.name(), found[0].1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn caller_left_on_dbus_daemon() {
    a_caller_that_left_is_found(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn caller_left_on_dbus_broker() {
    a_caller_that_left_is_found(BusKind::Broker).await;
}

/// dbus-broker's launcher hands an activation environment update on to the
/// user's service manager, so a test that makes one unsets it when it ends.
struct Unset(String);

impl Drop for Unset {
    fn drop(&mut self) {
        let _ = Command::new("systemctl")
            .args(["--user", "unset-environment", &self.0])
            .status();
    }
}

/// ACT-005: The activation environment changes after a service has started.
async fn an_environment_set_too_late_is_found(kind: BusKind) {
    let name = "com.example.EarlyBird";
    let Ok(bus) =
        PrivateBus::start_with_services(kind, "actenv", &[(name, "touch {dir}/ready; sleep 5")])
    else {
        return;
    };
    let variable = format!("LAMCO_DBUS_TOOLS_TEST_{}", std::process::id());
    let _unset = Unset(variable.clone());
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "3");
    settle().await;
    let caller = bus.connect().await;
    let owner = start_and_take(&bus, &caller, name).await;
    let env = std::collections::HashMap::from([(variable.as_str(), "dark")]);
    caller
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "UpdateActivationEnvironment",
            &(env,),
        )
        .await
        .expect("the bus takes the update");
    tokio::task::spawn_blocking(move || ended(child))
        .await
        .expect("joined");
    let found = act_findings(&out);
    assert_eq!(ids(&found), ["ACT-005"], "{found:#?}");
    assert!(found[0].1.contains(&variable), "{found:#?}");
    let text = std::fs::read_to_string(&out).expect("the capture");
    assert!(
        !text.contains("\"dark\""),
        "the variable's value was recorded"
    );
    drop(owner);
    println!("RAN: ACT-005 on {}: {}", kind.name(), found[0].1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn environment_too_late_on_dbus_daemon() {
    an_environment_set_too_late_is_found(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn environment_too_late_on_dbus_broker() {
    an_environment_set_too_late_is_found(BusKind::Broker).await;
}

/// Stops a transient unit when the test ends.
struct StopUnit(String);

impl Drop for StopUnit {
    fn drop(&mut self) {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", &self.0])
            .status();
    }
}

/// ACT-006: The user's service manager has a unit for a name, and the bus
/// starts the name's program without it.
async fn a_start_around_its_unit_is_found(kind: BusKind) {
    // Each implementation's test runs at once with the other's, so each
    // asks for a unit of its own.
    let name = format!(
        "com.example.Bypass{}.{}",
        std::process::id(),
        kind.name().replace('-', "_")
    );
    let unit = format!("dbus-{name}.service");
    let made = Command::new("systemd-run")
        .args([
            "--user",
            "--quiet",
            "--collect",
            "--unit",
            &unit,
            "sleep",
            "60",
        ])
        .status();
    if !made.is_ok_and(|s| s.success()) {
        println!(
            "NOT RUN: ACT-006 on {}: the user's service manager wouldn't make a unit",
            kind.name()
        );
        return;
    }
    let _stop = StopUnit(unit.clone());
    let Ok(bus) =
        PrivateBus::start_with_services(kind, "actunit", &[(&name, "touch {dir}/ready; sleep 5")])
    else {
        return;
    };
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "3");
    settle().await;
    let caller = bus.connect().await;
    let owner = start_and_take(&bus, &caller, &name).await;
    tokio::task::spawn_blocking(move || ended(child))
        .await
        .expect("joined");
    let found = act_findings(&out);
    assert_eq!(ids(&found), ["ACT-006"], "{found:#?}");
    assert!(found[0].1.contains(&unit), "{found:#?}");
    drop(owner);
    println!("RAN: ACT-006 on {}: {}", kind.name(), found[0].1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn around_its_unit_on_dbus_daemon() {
    a_start_around_its_unit_is_found(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn around_its_unit_on_dbus_broker() {
    a_start_around_its_unit_is_found(BusKind::Broker).await;
}

/// A service started, gone, and started again is two starts.
async fn a_restart_is_two_starts(kind: BusKind) {
    let name = "com.example.Again";
    let Ok(bus) =
        PrivateBus::start_with_services(kind, "actagain", &[(name, "touch {dir}/ready; sleep 5")])
    else {
        return;
    };
    let out = bus.dir().join("rec.json");
    let child = record(&bus, &out, "6");
    settle().await;
    let caller = bus.connect().await;
    let first = start_and_take(&bus, &caller, name).await;
    drop(first);
    std::fs::remove_file(bus.dir().join("ready")).expect("the first start's mark");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let second = start_and_take(&bus, &caller, name).await;
    tokio::task::spawn_blocking(move || ended(child))
        .await
        .expect("joined");
    let doc: serde_json::Value = serde_json::from_slice(
        &Command::new(env!("CARGO_BIN_EXE_dbustell"))
            .args(["--json", "activation"])
            .arg(&out)
            .output()
            .expect("dbustell runs")
            .stdout,
    )
    .expect("JSON");
    let outcomes: Vec<&str> = doc["activations"]
        .as_array()
        .expect("activations")
        .iter()
        .filter(|a| a["name"] == name)
        .filter_map(|a| a["outcome"].as_str())
        .collect();
    assert_eq!(outcomes, ["started", "started"], "{doc:#}");
    drop(second);
    println!("RAN: a restart on {} is two starts", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_on_dbus_daemon() {
    a_restart_is_two_starts(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_on_dbus_broker() {
    a_restart_is_two_starts(BusKind::Broker).await;
}

/// A recording from a run of `around_its_unit_on_dbus_daemon` that failed
/// once in eight: The recorder read the request 5.57 ms after dbus-daemon
/// had logged starting it, and the lens took no journal line from before the
/// request, so the start had no starter and ACT-006 wasn't found.
#[test]
fn a_start_logged_before_the_recorder_read_its_request_is_still_found() {
    let capture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/late-read/start-logged-first.json");
    assert_eq!(ids(&act_findings(&capture)), ["ACT-006"]);
    let text = String::from_utf8(
        Command::new(env!("CARGO_BIN_EXE_dbustell"))
            .arg("activation")
            .arg(&capture)
            .output()
            .expect("dbustell runs")
            .stdout,
    )
    .expect("text");
    assert!(
        text.contains("started 5.57 ms before the recorder read the request"),
        "{text}"
    );
    println!("RAN: a start logged 5.57 ms before its request was read is found, with ACT-006");
}

/// A start through the service manager in a unit not named after the bus
/// name, as a desktop service's often is: Recorded on Debian 13's GNOME
/// session, its unit `com-example-previewer.service` named by the service
/// file's `SystemdService=` and by dbus-daemon's own line. The start's report
/// names that unit and what the service wrote, which it found by the unit.
#[test]
fn a_start_in_a_unit_of_another_name_is_followed_by_that_unit() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/activation/systemd-unit.json");
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .arg("activation")
        .arg(&fixture)
        .output()
        .expect("dbustell runs");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("com.example.Previewer: started")
            && text.contains("the service manager ran its unit"),
        "{text}"
    );
    assert!(
        text.contains("the service manager has a unit for it: com-example-previewer.service"),
        "the unit the bus named: {text}"
    );
    assert!(
        text.contains("the service wrote: cache loaded"),
        "the service's own line, found by its unit: {text}"
    );
}
