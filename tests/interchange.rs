//! The standard capture files: What `dbussee record --pcap` writes beside a
//! recording, what `dbustell export` rebuilds from one, and what busctl and
//! dbus-monitor write, all read back by `dbustell import`.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::harness::{BusKind, PrivateBus};

/// The messages of a capture, each as its values, without what says where it
/// was stored.
fn values(capture: &Path) -> Vec<String> {
    let capture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(capture).expect("read")).expect("JSON");
    capture["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| r["mechanism_id"] == "bus-messages")
        .map(|r| {
            let mut pairs: Vec<serde_json::Value> =
                r["payload"]["map"].as_array().expect("a map").clone();
            pairs.retain(|p| p[0] != "packet" && p[0] != "message_bytes");
            serde_json::to_string(&pairs).expect("JSON")
        })
        .collect()
}

fn tell(args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(args)
        .output()
        .expect("dbustell runs");
    assert!(
        out.status.success(),
        "dbustell {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

async fn calls(bus: &PrivateBus) {
    let caller = bus.connect().await;
    for i in 0..4 {
        let text = format!("call {i}");
        caller
            .call_method(
                Some("com.example.Echo"),
                "/echo",
                Some("com.example.Echo"),
                "Say",
                &(text.as_str(),),
            )
            .await
            .expect("an answer");
    }
}

async fn round_trip(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "pcap") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = std::env::temp_dir().join(format!(
        "lamco-dbus-pcap-{}-{}",
        kind.name(),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("a directory");
    let at = |name: &str| dir.join(name).to_str().expect("a path").to_owned();
    let child = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--address",
            &bus.address,
            "record",
            "--all",
            "--duration",
            "2",
            "--bodies",
            "raw",
        ])
        .args(["--pcap", &at("beside.pcapng"), "--out", &at("rec.json")])
        .stdout(Stdio::null())
        .spawn()
        .expect("dbussee runs");
    tokio::time::sleep(Duration::from_millis(700)).await;
    calls(&bus).await;
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success());

    tell(&["export", &at("rec.json"), "--out", &at("rebuilt.pcapng")]);
    tell(&[
        "import",
        &at("beside.pcapng"),
        "--bodies",
        "decoded",
        "--out",
        &at("beside.json"),
    ]);
    tell(&[
        "import",
        &at("rebuilt.pcapng"),
        "--bodies",
        "decoded",
        "--out",
        &at("rebuilt.json"),
    ]);
    let (sent, rebuilt) = (
        values(&dir.join("beside.json")),
        values(&dir.join("rebuilt.json")),
    );
    assert!(sent.len() >= 8, "every call and its reply: {}", sent.len());
    assert_eq!(
        sent, rebuilt,
        "a rebuilt message holds every value of the one the bus sent"
    );
    assert_eq!(
        values(&dir.join("rec.json")).len(),
        sent.len(),
        "a packet for every record"
    );
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "RAN: pcap beside, export and import on {}: {} messages the same",
        kind.name(),
        sent.len()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pcap_on_dbus_daemon() {
    round_trip(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pcap_on_dbus_broker() {
    round_trip(BusKind::Broker).await;
}

/// What busctl (pcapng) and dbus-monitor (classic pcap) write is read, where
/// they're installed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_other_tools_write_are_imported() {
    let Ok(bus) = PrivateBus::start(BusKind::Daemon, "othr") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = std::env::temp_dir().join(format!("lamco-dbus-other-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let address = bus.address.clone();
    let tools: [(&str, Vec<String>); 2] = [
        (
            "busctl",
            vec![format!("--address={address}"), "capture".to_owned()],
        ),
        (
            "dbus-monitor",
            vec!["--address".to_owned(), address.clone(), "--pcap".to_owned()],
        ),
    ];
    let mut ran = Vec::new();
    for (tool, args) in tools {
        let path = dir.join(format!("{tool}.cap"));
        let Ok(file) = std::fs::File::create(&path) else {
            continue;
        };
        let Ok(mut child) = Command::new(tool)
            .args(&args)
            .stdout(file)
            .stderr(Stdio::null())
            .spawn()
        else {
            println!("NOT RUN: {tool} isn't installed");
            continue;
        };
        tokio::time::sleep(Duration::from_millis(500)).await;
        calls(&bus).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = Command::new("kill")
            .arg("-INT")
            .arg(child.id().to_string())
            .status();
        let _ = child.wait();
        let out = dir.join(format!("{tool}.json"));
        tell(&[
            "import",
            path.to_str().expect("a path"),
            "--bodies",
            "decoded",
            "--out",
            out.to_str().expect("a path"),
        ]);
        let said = values(&out)
            .iter()
            .filter(|v| v.contains("\"Say\""))
            .count();
        assert_eq!(said, 4, "{tool}: every call");
        // The file's stamps are another tool's wall clock on a machine it
        // doesn't name, so the capture names no machine or boot, and says so.
        let doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
        assert!(
            doc["clock"]["machine_id"].is_null(),
            "{tool}: {}",
            doc["clock"]
        );
        assert!(
            doc["clock"]["boot_id"].is_null(),
            "{tool}: {}",
            doc["clock"]
        );
        let findings = std::process::Command::new(env!("CARGO_BIN_EXE_dbustell"))
            .args(["findings"])
            .arg(&out)
            .output()
            .expect("dbustell runs");
        let text = String::from_utf8_lossy(&findings.stdout);
        assert!(
            text.contains("INS-001") && text.contains("INS-004"),
            "{tool}: {text}"
        );
        ran.push(tool);
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("RAN: import of {}", ran.join(" and "));
}
