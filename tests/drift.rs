//! Stage 10 against a running service: `dbussee introspect` reads its
//! interfaces without starting anything, and `dbustell drift` holds a stored
//! description to it, as a service's own CI would.

use std::process::Command;

use crate::harness::{BusKind, PrivateBus};

/// The echo service as a project would keep it, with `extra` inside its
/// interface.
fn stored(extra: &str) -> String {
    format!(
        r#"<node>
  <interface name="com.example.Echo">
    <method name="Say"><arg name="text" type="s" direction="in"/><arg type="s" direction="out"/></method>
    <method name="Slow"><arg name="ms" type="t" direction="in"/><arg type="t" direction="out"/></method>
    <method name="Fail"/>
    <property name="Level" type="u" access="readwrite"/>
    {extra}
  </interface>
</node>"#
    )
}

fn drift(
    bus: &PrivateBus,
    old: &std::path::Path,
    new: &std::path::Path,
    junit: &std::path::Path,
) -> (Option<i32>, serde_json::Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "drift"])
        .arg(old)
        .arg(new)
        .arg("--junit")
        .arg(junit)
        .output()
        .expect("dbustell runs");
    let _ = bus;
    (
        out.status.code(),
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr))),
    )
}

async fn a_running_service_against_its_stored_description(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "drift") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let live = bus.dir().join("live.json");
    let ran = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["--quiet", "--address", &bus.address, "--out"])
        .arg(&live)
        .args(["introspect", "com.example.Echo"])
        .output()
        .expect("dbussee runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let text = std::fs::read_to_string(&live).expect("written");
    assert!(text.contains("com.example.Echo"), "the interface read");
    assert!(!bus.starter_was_started(), "nothing was started");

    let same = bus.dir().join("same.xml");
    std::fs::write(&same, stored("")).expect("written");
    let junit = bus.dir().join("drift.xml");
    let (code, doc) = drift(&bus, &same, &live, &junit);
    let breaking: Vec<&serde_json::Value> = doc["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .filter(|c| c["class"] == "breaking")
        .collect();
    assert_eq!(code, Some(0), "the stored description holds: {doc:#}");
    assert!(breaking.is_empty(), "{doc:#}");

    // A release that drops a method the stored description still names.
    let older = bus.dir().join("older.xml");
    std::fs::write(&older, stored(r#"<method name="Reset"/>"#)).expect("written");
    let (code, doc) = drift(&bus, &older, &live, &junit);
    assert_eq!(code, Some(1), "{doc:#}");
    let ids: Vec<&str> = doc["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    assert_eq!(ids, ["DRIFT-002"], "{doc:#}");
    let report = std::fs::read_to_string(&junit).expect("the report");
    assert!(report.contains(r#"failures="1""#), "{report}");
    println!(
        "RAN: drift of a running service on {}: the stored description holds, a dropped method is DRIFT-002",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drift_on_dbus_daemon() {
    a_running_service_against_its_stored_description(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drift_on_dbus_broker() {
    a_running_service_against_its_stored_description(BusKind::Broker).await;
}
