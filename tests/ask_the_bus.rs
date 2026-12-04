//! Stage 1 against real buses: `dbussee` asks a bus about itself, records what
//! it's told, and starts nothing.

use std::process::Command;

use crate::harness::{BusKind, PrivateBus, STARTER};

/// Runs `dbussee` on the private bus and returns its JSON document.
fn dbussee(bus: &PrivateBus, command: &str) -> serde_json::Value {
    let out = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["--json", "--address", &bus.address, command])
        .output()
        .expect("dbussee runs");
    assert!(
        out.status.success(),
        "dbussee {command}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("dbussee prints JSON")
}

/// A member of a record value that is a map, by its name.
fn field<'a>(value: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
    value["map"]
        .as_array()
        .and_then(|pairs| pairs.iter().find(|pair| pair[0] == key))
        .map_or(&serde_json::Value::Null, |pair| &pair[1])
}

fn records<'a>(
    capture: &'a serde_json::Value,
    mechanism: &str,
    member: &str,
) -> Vec<&'a serde_json::Value> {
    capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| r["mechanism_id"] == mechanism && r["member"] == member)
        .map(|r| &r["payload"])
        .collect()
}

async fn sees_the_bus_and_starts_nothing(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "ask") else {
        return;
    };
    let _echo = bus.echo_service().await;

    let started = std::time::Instant::now();
    let capture = dbussee(&bus, "check");
    let took = started.elapsed();
    assert!(
        took < std::time::Duration::from_secs(5),
        "check took {took:?} on {}",
        kind.name()
    );

    // Which program is the bus, from the process behind it.
    let process = records(&capture, "bus-identity", "driver_process");
    // dbus-broker answers for itself with the process of its launcher.
    let program = match kind {
        BusKind::Daemon => "dbus-daemon",
        BusKind::Broker => "dbus-broker-launch",
    };
    let exe = process.first().map(|p| field(p, "exe")["str"].clone());
    let exe = exe
        .and_then(|e| e.as_str().map(str::to_owned))
        .unwrap_or_default();
    assert!(
        exe.ends_with(&format!("/{program}")),
        "{}: {exe}",
        kind.name()
    );
    assert_eq!(
        capture["summary"]["implementation"],
        kind.name(),
        "{}",
        kind.name()
    );

    // The echo service's name and its owner.
    let echo = records(&capture, "bus-names", "name")
        .into_iter()
        .find(|n| field(n, "name")["str"] == "com.example.Echo")
        .expect("the echo service's name is recorded");
    assert!(
        echo.to_string().contains("\":1."),
        "an owner is recorded: {echo}"
    );

    // The service the bus could start is listed as such, and was not started.
    let activatable = records(&capture, "bus-identity", "activatable_names");
    assert!(
        activatable[0].to_string().contains(STARTER),
        "{STARTER} is listed: {}",
        activatable[0]
    );
    assert!(
        !bus.starter_was_started(),
        "dbussee started {STARTER} on {}",
        kind.name()
    );

    // The instrument says what it did.
    let instrument = records(&capture, "instrument", "connection");
    assert!(
        instrument[0].to_string().contains("questions_asked"),
        "{}",
        instrument[0]
    );

    // The capture's own summary was written by the same build.
    assert_eq!(capture["summary"]["examined"], true);
    for outcome in capture["dissectors"].as_array().expect("dissectors") {
        assert_eq!(outcome["status"], "ran", "{outcome}");
    }
    println!("RAN: ask the bus on {}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_dbus_daemon() {
    sees_the_bus_and_starts_nothing(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_dbus_broker() {
    sees_the_bus_and_starts_nothing(BusKind::Broker).await;
}

/// The other side of the test above: An ordinary call does start the
/// service, so the test can see a start when there is one. It runs on
/// dbus-daemon, which starts the service itself. dbus-broker's launcher has
/// the user's service manager start it as a transient unit, which
/// `tests/activation.rs` covers on both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ordinary_call_would_have_started_it() {
    let Ok(bus) = PrivateBus::start(BusKind::Daemon, "control") else {
        return;
    };
    let caller = bus.connect().await;
    // The service never takes its name, so the call is never answered: The
    // start is all that's wanted from it.
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        caller.call_method(
            Some(STARTER),
            "/",
            Some("org.freedesktop.DBus.Peer"),
            "Ping",
            &(),
        ),
    )
    .await;
    for _ in 0..50 {
        if bus.starter_was_started() {
            println!("RAN: the start control on dbus-daemon");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("an ordinary call did not start {STARTER}, so the no-start test proves nothing");
}

/// A bus that isn't there is a capture that says so, and `check` still did
/// its job.
#[test]
fn no_bus_is_reported_as_not_examined() {
    let out = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--json",
            "--address",
            "unix:path=/nonexistent/lamco-dbus-tools-test",
            "check",
        ])
        .output()
        .expect("dbussee runs");
    assert!(out.status.success());
    let capture: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(capture["summary"]["examined"], false);
    assert_eq!(capture["summary"]["findings"][0]["id"], "BUS-001");
    let names = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--address",
            "unix:path=/nonexistent/lamco-dbus-tools-test",
            "names",
        ])
        .output()
        .expect("dbussee runs");
    assert_eq!(
        names.status.code(),
        Some(1),
        "`names` with no bus didn't do its job"
    );
}

/// Runs `dbussee --bus a11y` with `session` as its session bus and no
/// `AT_SPI_BUS_ADDRESS`.
fn dbussee_a11y(session: &PrivateBus) -> serde_json::Value {
    let out = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["--json", "--bus", "a11y", "check"])
        .env("DBUS_SESSION_BUS_ADDRESS", &session.address)
        .env_remove("AT_SPI_BUS_ADDRESS")
        .output()
        .expect("dbussee runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("JSON")
}

/// The accessibility bus is found by asking its launcher on the session bus,
/// and that one call is recorded as a call to a service.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_accessibility_bus_is_found_through_its_launcher() {
    let Ok(session) = PrivateBus::start(BusKind::Daemon, "a11y-session") else {
        return;
    };
    let Ok(a11y) = PrivateBus::start(BusKind::Daemon, "a11y-bus") else {
        return;
    };
    let _launcher = crate::harness::a11y_launcher(&session, &a11y.address).await;
    let _echo = a11y.echo_service().await;

    let capture = dbussee_a11y(&session);
    assert_eq!(capture["summary"]["examined"], true);
    assert_eq!(capture["summary"]["bus"], "accessibility");
    let names = records(&capture, "bus-names", "name");
    assert!(
        names
            .iter()
            .any(|n| field(n, "name")["str"] == "com.example.Echo"),
        "the names are the accessibility bus's"
    );
    let instrument = records(&capture, "instrument", "connection")[0];
    assert_eq!(field(instrument, "service_calls")["u64"], 1);
    assert_eq!(field(instrument, "address_from")["str"], "service");
    assert_eq!(field(instrument, "highest_layer")["u32"], 3);
    println!("RAN: the accessibility bus through its launcher");
}

/// With no launcher on the session bus, the accessibility bus is reported as
/// not there, and nothing is started to find it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_launcher_is_reported_and_nothing_is_started() {
    let Ok(session) = PrivateBus::start(BusKind::Daemon, "a11y-none") else {
        return;
    };
    let capture = dbussee_a11y(&session);
    assert_eq!(capture["summary"]["examined"], false);
    assert_eq!(capture["summary"]["findings"][0]["id"], "BUS-001");
    assert!(!session.starter_was_started());
    println!("RAN: no accessibility launcher");
}
