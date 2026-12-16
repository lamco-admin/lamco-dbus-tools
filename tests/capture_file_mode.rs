//! Who can read the files the tools write. A recording of a bus holds what
//! crossed it, so each file that holds one is created readable by its owner
//! only (mode 0600), and `dbustell scrub` and `dbustell bundle`, which write
//! what is made to be attached to a report, keep the ordinary mode.
//!
//! Each program runs under a shell that sets the umask to 022 first, which is
//! what most accounts have. The umask belongs to a process, so it is set in
//! the child and no test here changes its own.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::harness::{BusKind, PrivateBus, Recorder, scratch_root};

/// `program` with `args`, started by a shell whose umask is 022.
fn under_umask_022(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", "umask 022; exec \"$0\" \"$@\""])
        .arg(program)
        .args(args);
    command
}

fn run(program: &str, args: &[&str]) {
    let out = under_umask_022(program, args)
        .output()
        .expect("the program runs");
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .permissions()
        .mode()
        & 0o777
}

fn scratch(name: &str) -> PathBuf {
    let dir = scratch_root().join(format!("filemode-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a directory");
    dir
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a path")
}

#[test]
fn what_needs_no_bus_is_written_for_its_owner_alone() {
    let dir = scratch("nobus");
    let empty_root = dir.join("root");
    std::fs::create_dir_all(&empty_root).expect("a directory");

    let audit = dir.join("audit.json");
    run(
        env!("CARGO_BIN_EXE_dbussee"),
        &[
            "audit",
            "collect",
            "--no-bus",
            "--root",
            text(&empty_root),
            "--out",
            text(&audit),
        ],
    );
    assert_eq!(mode_of(&audit), 0o600, "dbussee audit collect --out");

    let sandbox = dir.join("sandbox.json");
    run(
        env!("CARGO_BIN_EXE_dbussee"),
        &["sandbox", "list", "--out", text(&sandbox)],
    );
    assert_eq!(mode_of(&sandbox), 0o600, "dbussee sandbox list --out");

    // The acts of a run of dbusdo are a capture, and hold the replies of calls.
    let acts = dir.join("acts.json");
    run(
        env!("CARGO_BIN_EXE_dbusdo"),
        &["--out", text(&acts), "pause", "0.01"],
    );
    assert_eq!(mode_of(&acts), 0o600, "dbusdo --out");

    // A scrubbed copy and a bundle are made to be attached to a report.
    let scrubbed = dir.join("scrubbed.json");
    run(
        env!("CARGO_BIN_EXE_dbustell"),
        &["scrub", text(&acts), "--out", text(&scrubbed)],
    );
    assert_eq!(mode_of(&scrubbed), 0o644, "dbustell scrub --out");

    let bundle = dir.join("bundle");
    run(
        env!("CARGO_BIN_EXE_dbustell"),
        &["bundle", text(&acts), "--out", text(&bundle)],
    );
    assert_eq!(
        mode_of(&bundle.join("capture.json")),
        0o644,
        "dbustell bundle, capture.json"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

async fn calls(bus: &PrivateBus) {
    let caller = bus.connect().await;
    for i in 0..3 {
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

/// `dbussee record` with `extra`, under umask 022, while three calls cross the bus.
async fn record(bus: &PrivateBus, extra: &[&str]) {
    let mut command = under_umask_022(
        env!("CARGO_BIN_EXE_dbussee"),
        &[
            "--address",
            &bus.address,
            "record",
            "--all",
            "--duration",
            "2",
            "--bodies",
            "raw",
        ],
    );
    let child = command.args(extra).stdout(Stdio::null()).recording().await;
    calls(bus).await;
    let status = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .expect("joined")
        .expect("ends")
        .status;
    assert!(status.success(), "dbussee record {extra:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_of_a_bus_is_written_for_its_owner_alone() {
    let Ok(bus) = PrivateBus::start(BusKind::Daemon, "fmode") else {
        println!("NOT RUN: no private bus could be started");
        return;
    };
    let _echo = bus.echo_service().await;
    let dir = scratch("record");
    let at = |name: &str| dir.join(name);

    // The capture, and the pcapng beside it.
    record(
        &bus,
        &[
            "--pcap",
            text(&at("beside.pcapng")),
            "--out",
            text(&at("rec.json")),
        ],
    )
    .await;
    assert_eq!(mode_of(&at("rec.json")), 0o600, "dbussee record --out");
    assert_eq!(
        mode_of(&at("beside.pcapng")),
        0o600,
        "dbussee record --pcap"
    );

    // The same capture as lines of JSON, written as it is taken.
    record(&bus, &["--stream", "--out", text(&at("rec.jsonl"))]).await;
    assert_eq!(
        mode_of(&at("rec.jsonl")),
        0o600,
        "dbussee record --stream --out"
    );

    // What is made from a recording is as private as the recording.
    run(
        env!("CARGO_BIN_EXE_dbustell"),
        &[
            "export",
            text(&at("rec.json")),
            "--out",
            text(&at("rebuilt.pcapng")),
        ],
    );
    assert_eq!(mode_of(&at("rebuilt.pcapng")), 0o600, "dbustell export");
    run(
        env!("CARGO_BIN_EXE_dbustell"),
        &[
            "import",
            text(&at("beside.pcapng")),
            "--bodies",
            "decoded",
            "--out",
            text(&at("imported.json")),
        ],
    );
    assert_eq!(mode_of(&at("imported.json")), 0o600, "dbustell import");

    // The scrubbed copy of the same recording is the exception.
    run(
        env!("CARGO_BIN_EXE_dbustell"),
        &[
            "scrub",
            text(&at("rec.json")),
            "--out",
            text(&at("scrubbed.json")),
        ],
    );
    assert_eq!(mode_of(&at("scrubbed.json")), 0o644, "dbustell scrub --out");
    println!("RAN: the files of a recording on a private bus, under umask 022");
    let _ = std::fs::remove_dir_all(&dir);
}
