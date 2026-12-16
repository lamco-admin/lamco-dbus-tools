//! Stage 6 against real buses: `dbusdo` acts, each recorded at the caller,
//! and a call repeated beside a recording gives caller-side and bus-side
//! figures that agree within the stated uncertainty.

use std::process::{Command, Stdio};
use std::time::Duration;

use crate::harness::{BusKind, PrivateBus, Recorder};

fn dbusdo(bus: &PrivateBus, out: &std::path::Path, chain: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dbusdo"))
        .args(["--quiet", "--address", &bus.address, "--out"])
        .arg(out)
        .args(chain)
        .output()
        .expect("dbusdo runs")
}

fn acts(out: &std::path::Path) -> Vec<serde_json::Value> {
    let c: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out).expect("written")).expect("JSON");
    c["records"].as_array().expect("records").clone()
}

fn field<'a>(r: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
    r["payload"]["map"]
        .as_array()
        .and_then(|m| m.iter().find(|p| p[0] == key))
        .map_or(&serde_json::Value::Null, |p| &p[1])
}

async fn each_act_is_a_record(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "acts") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let out = bus.dir().join("acts.json");
    let ran = tokio::task::spawn_blocking({
        let address = bus.address.clone();
        let out = out.clone();
        move || {
            Command::new(env!("CARGO_BIN_EXE_dbusdo"))
                .args(["--quiet", "--address", &address, "--out"])
                .arg(&out)
                .args([
                    "call",
                    "com.example.Echo",
                    "/echo",
                    "com.example.Echo.Say",
                    "s",
                    "hello",
                ])
                .args([
                    "set",
                    "com.example.Echo",
                    "/echo",
                    "com.example.Echo.Level",
                    "u",
                    "7",
                ])
                .args([
                    "call",
                    "com.example.Echo",
                    "/echo",
                    "org.freedesktop.DBus.Properties.Get",
                    "ss",
                    "com.example.Echo",
                    "Level",
                ])
                .args(["emit", "-", "/x", "com.example.X.Ping", "s", "hi"])
                .args(["own", "com.example.Held", "0.2"])
                .args(["soft", "start", "no.such.Service"])
                .output()
                .expect("dbusdo runs")
        }
    })
    .await
    .expect("joined");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let records = acts(&out);
    let members: Vec<&str> = records
        .iter()
        .filter_map(|r| r["member"].as_str())
        .collect();
    assert_eq!(
        members,
        ["call", "set", "call", "emit", "own", "start"],
        "{records:#?}"
    );
    assert_eq!(field(&records[0], "reply")["list"][0]["str"], "hello");
    assert_eq!(
        field(&records[2], "reply")["list"][0]["u32"],
        7,
        "the property was set: {}",
        records[2]
    );
    assert_eq!(field(&records[4], "reply")["str"], "primary_owner");
    assert!(
        records[0]["stamps"]
            .as_array()
            .is_some_and(|s| s.len() == 2),
        "sent and answered"
    );
    assert!(!bus.starter_was_started());
    println!("RAN: each act a record on {}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acts_on_dbus_daemon() {
    each_act_is_a_record(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acts_on_dbus_broker() {
    each_act_is_a_record(BusKind::Broker).await;
}

/// The done criterion: `dbusdo call --repeat` beside `dbussee record`.
async fn both_ends_agree(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "legs") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let rec = bus.dir().join("rec.json");
    let recorder = Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--no-host",
            "--duration",
            "4",
            "--out",
        ])
        .arg(&rec)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .recording()
        .await;
    let out = bus.dir().join("acts.json");
    let ran = dbusdo(
        &bus,
        &out,
        &[
            "call",
            "--repeat",
            "200",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Say",
            "s",
            "x",
        ],
    );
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
        .arg(&out)
        .output()
        .expect("dbustell runs");
    assert!(
        told.status.success(),
        "{}",
        String::from_utf8_lossy(&told.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&told.stdout).expect("JSON");
    let legs = &doc["legs"];
    assert_eq!(
        legs["joined"], 200,
        "every call is in the recording: {legs:#}"
    );
    assert_eq!(legs["distributions_agree"], true, "{legs:#}");
    let caller = legs["caller"]["median_ns"].as_u64().expect("a figure");
    let at_bus = legs["bus"]["median_ns"].as_u64().expect("a figure");
    assert!(caller >= at_bus, "the caller's span holds the bus's");
    println!(
        "RAN: both ends of 200 calls on {}: median {:.1} µs at the caller, {:.1} µs at the bus, ± {:.1} µs; \
         distributions agree to the {}th; {} single calls over, by up to {:.1} µs",
        kind.name(),
        caller as f64 / 1e3,
        at_bus as f64 / 1e3,
        legs["uncertainty_ns"].as_u64().unwrap_or(0) as f64 / 1e3,
        legs["judged_to"],
        legs["disagree"],
        legs["worst_excess_ns"].as_u64().unwrap_or(0) as f64 / 1e3
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legs_on_dbus_daemon() {
    both_ends_agree(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legs_on_dbus_broker() {
    both_ends_agree(BusKind::Broker).await;
}

async fn record_beside(
    bus: &PrivateBus,
    rec: &std::path::Path,
    seconds: &str,
    extra: &[&str],
) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args([
            "--quiet",
            "--address",
            &bus.address,
            "record",
            "--all",
            "--no-host",
            "--duration",
            seconds,
        ])
        .args(extra)
        .arg("--out")
        .arg(rec)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .recording()
        .await
}

async fn ended(child: std::process::Child) {
    let status = tokio::task::spawn_blocking(move || {
        let mut c = child;
        c.wait()
    })
    .await
    .expect("joined")
    .expect("ends");
    assert!(status.success());
}

/// A recording's calls, sent again, end as they did: Replies as replies, an
/// error as the same error.
async fn replayed(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "replay") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let rec = bus.dir().join("rec.json");
    let recorder = record_beside(&bus, &rec, "3", &["--bodies", "raw"]).await;
    let first = bus.dir().join("first.json");
    let ran = dbusdo(
        &bus,
        &first,
        &[
            "call",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Say",
            "s",
            "again",
            "call",
            "--repeat",
            "3",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Slow",
            "t",
            "5",
            "set",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Level",
            "u",
            "9",
            "soft",
            "call",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Fail",
        ],
    );
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    ended(recorder).await;
    let again = bus.dir().join("again.json");
    let out = Command::new(env!("CARGO_BIN_EXE_dbusdo"))
        .args(["--address", &bus.address, "--out"])
        .arg(&again)
        .arg("replay")
        .arg(&rec)
        .output()
        .expect("dbusdo runs");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let records = acts(&again);
    assert_eq!(records.len(), 6, "{records:#?}");
    for r in &records {
        assert_eq!(field(r, "then"), field(r, "now"), "{r}");
    }
    assert!(
        records.iter().any(|r| field(r, "now")["str"]
            .as_str()
            .is_some_and(|e| e.ends_with(".Failed"))),
        "{records:#?}"
    );
    println!("RAN: replay on {}: {}", kind.name(), said.trim());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_on_dbus_daemon() {
    replayed(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_on_dbus_broker() {
    replayed(BusKind::Broker).await;
}

/// Traffic made at a stated rate and size reaches the bus at that rate.
async fn loaded(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "load") else {
        return;
    };
    let rec = bus.dir().join("rec.json");
    let recorder = record_beside(&bus, &rec, "3", &[]).await;
    let out = bus.dir().join("acts.json");
    let ran = dbusdo(&bus, &out, &["load", "--size", "512", "400", "1"]);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    ended(recorder).await;
    let act = &acts(&out)[0];
    let sent = field(act, "sent")["u64"].as_u64().expect("a count");
    let achieved = field(act, "achieved_per_second")["f64"]
        .as_f64()
        .expect("a rate");
    assert!(
        (360.0..=440.0).contains(&achieved),
        "within a tenth of the rate asked: {act}"
    );
    let c: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&rec).expect("recorded")).expect("JSON");
    let ticks: Vec<&serde_json::Value> = c["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| field(r, "member")["str"] == "Tick")
        .collect();
    assert_eq!(ticks.len() as u64, sent, "every signal reached the bus");
    assert!(
        ticks
            .iter()
            .all(|r| field(r, "body_bytes")["u32"].as_u64() == Some(512 + 8 + 4)),
        "a count, then 512 bytes"
    );
    println!(
        "RAN: load on {}: {sent} signals, {achieved:.0} a second, all recorded",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn load_on_dbus_daemon() {
    loaded(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn load_on_dbus_broker() {
    loaded(BusKind::Broker).await;
}

/// A client's arguments, with the bus given as `address`, or as its session
/// bus when there's none: busctl takes that first, gdbus after its command.
fn client_args(cmd: &[&str], address: Option<&str>) -> Vec<String> {
    let bus: Vec<String> = match (cmd[0], address) {
        ("busctl", Some(a)) => vec![format!("--address={a}")],
        ("busctl", None) => vec!["--user".to_owned()],
        (_, Some(a)) => vec!["--address".to_owned(), a.to_owned()],
        (_, None) => vec!["--session".to_owned()],
    };
    let rest = cmd[1..].iter().map(|s| (*s).to_owned());
    if cmd[0] == "gdbus" {
        std::iter::once(cmd[1].to_owned())
            .chain(bus)
            .chain(rest.skip(1))
            .collect()
    } else {
        bus.into_iter().chain(rest).collect()
    }
}

/// Ordinary calls by two clients: A method, a property, an error, an
/// answer holding a file descriptor.
const RELAYED_CALLS: &[&str] = &[
    "busctl call com.example.Echo /echo com.example.Echo Say s through",
    "busctl get-property com.example.Echo /echo com.example.Echo Level",
    "busctl call com.example.Echo /echo com.example.Echo Fail",
    "busctl call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetConnectionCredentials s org.freedesktop.DBus",
    "gdbus call --dest com.example.Echo --object-path /echo --method com.example.Echo.Say gdbus",
    "gdbus call --dest com.example.Echo --object-path /echo --method com.example.Echo.Fail",
];

/// One call made directly and through the relay, which must end the same;
/// gives the descriptors the relay passed back.
async fn compared(bus: &PrivateBus, i: usize, call: &[&str]) -> u64 {
    let address = bus.address.clone();
    let out = bus.dir().join(format!("relay{i}.json"));
    let direct = Command::new(call[0])
        .args(client_args(call, Some(&address)))
        .output()
        .expect("the client runs");
    let through = tokio::task::spawn_blocking({
        let (program, args) = (call[0].to_owned(), client_args(call, None));
        let out = out.clone();
        move || {
            Command::new(env!("CARGO_BIN_EXE_dbusdo"))
                .args(["--quiet", "--address", &address, "--out"])
                .arg(&out)
                .arg("relay")
                .arg(program)
                .args(args)
                .output()
                .expect("dbusdo runs")
        }
    })
    .await
    .expect("joined");
    let fails = call.iter().any(|w| w.ends_with("Fail"));
    assert_eq!(
        direct.status.success(),
        !fails,
        "{call:?} direct: {}",
        String::from_utf8_lossy(&direct.stderr)
    );
    assert!(fails || !direct.stdout.is_empty(), "{call:?} answered");
    assert_eq!(
        (
            direct.status.success(),
            String::from_utf8_lossy(&direct.stdout)
        ),
        (
            through.status.success(),
            String::from_utf8_lossy(&through.stdout)
        ),
        "{call:?}: {}",
        String::from_utf8_lossy(&through.stderr)
    );
    let records = acts(&out);
    let act = records
        .iter()
        .find(|r| r["member"] == "relay")
        .expect("the relay's act");
    assert!(
        records.iter().any(|r| r["member"] == "auth"),
        "{call:?}: the authentication is recorded"
    );
    assert!(
        field(act, "lost")["list"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "{act}"
    );
    field(act, "fds_to_program")["u64"].as_u64().unwrap_or(0)
}

/// The same calls direct and through the relay give the same answers.
async fn relayed_like_direct(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "relay") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let mut fds = 0;
    for (i, call) in RELAYED_CALLS.iter().enumerate() {
        let words: Vec<&str> = call.split(' ').collect();
        fds += compared(&bus, i, &words).await;
    }
    println!(
        "RAN: relay on {}: {} calls by busctl and gdbus answered the same through it; {fds} descriptors passed",
        kind.name(),
        RELAYED_CALLS.len()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_on_dbus_daemon() {
    relayed_like_direct(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_on_dbus_broker() {
    relayed_like_direct(BusKind::Broker).await;
}

/// The bus sees the relay's process, as the capture says.
async fn identity_stated(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "identity") else {
        return;
    };
    let out = bus.dir().join("relay.json");
    let me = env!("CARGO_BIN_EXE_dbusdo");
    let relay = Command::new(me)
        .args(["--quiet", "--address", &bus.address, "--out"])
        .arg(&out)
        .args(["relay", me, "--quiet", "own", "com.example.Relayed", "1.5"])
        .spawn()
        .expect("dbusdo runs");
    let conn = zbus::connection::Builder::address(bus.address.as_str())
        .build()
        .await
        .expect("connected");
    let proxy = zbus::fdo::DBusProxy::new(&conn).await.expect("a proxy");
    let name = zbus::names::BusName::try_from("com.example.Relayed").expect("a name");
    let mut pid = None;
    for _ in 0..50 {
        if let Ok(p) = proxy.get_connection_unix_process_id(name.clone()).await {
            pid = Some(p);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    ended(relay).await;
    let pid = pid.expect("the relayed program took the name");
    let records = acts(&out);
    let act = records
        .iter()
        .find(|r| r["member"] == "relay")
        .expect("the relay's act");
    assert_eq!(
        Some(u64::from(pid)),
        field(act, "relay_pid")["u64"].as_u64(),
        "the bus names the relay"
    );
    assert_ne!(
        Some(u64::from(pid)),
        field(act, "program_pid")["u64"].as_u64()
    );
    println!(
        "RAN: identity on {}: The bus gave process {pid} for the relayed program's name, the relay's, as stated",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_identity_on_dbus_daemon() {
    identity_stated(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_identity_on_dbus_broker() {
    identity_stated(BusKind::Broker).await;
}

/// `start` times a service from the request to its name having an owner,
/// against the test's own moment of taking the name.
async fn start_is_timed(kind: BusKind) {
    let name = "com.example.DriverStart";
    let Ok(bus) = PrivateBus::start_with_services(
        kind,
        "dstart",
        &[(name, "sleep 1; touch {dir}/ready; sleep 20")],
    ) else {
        return;
    };
    let out = bus.dir().join("acts.json");
    let started = tokio::task::spawn_blocking({
        let (address, out) = (bus.address.clone(), out.clone());
        move || {
            Command::new(env!("CARGO_BIN_EXE_dbusdo"))
                .args(["--quiet", "--address", &address, "--out"])
                .arg(&out)
                .args(["start", name])
                .output()
                .expect("dbusdo runs")
        }
    });
    // A bus that died never starts the service, and without a deadline the
    // test would wait for it forever instead of failing.
    let ready = bus.dir().join("ready");
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !ready.exists() {
        if std::time::Instant::now() > deadline || started.is_finished() {
            let ran = started.await.expect("joined");
            panic!(
                "the service wasn't started within 30 s; dbusdo exited {:?}: {}",
                ran.status.code(),
                String::from_utf8_lossy(&ran.stderr)
            );
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let _owner = zbus::connection::Builder::address(bus.address.as_str())
        .name(name)
        .build()
        .await
        .expect("the name taken");
    let taken_ns = crate::activation::monotonic_ns();
    let ran = started.await.expect("joined");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let act = acts(&out)
        .into_iter()
        .find(|r| r["member"] == "start")
        .expect("the start's act");
    assert_eq!(field(&act, "reply")["str"], "started", "{act}");
    let asked = act["stamps"][0]["value_ns"].as_u64().expect("asked");
    let to_owner = field(&act, "to_owner_ns")["u64"]
        .as_u64()
        .expect("the owner was seen");
    let to_reply = field(&act, "to_reply_ns")["u64"]
        .as_u64()
        .expect("answered");
    let truth = taken_ns.saturating_sub(asked);
    assert!(
        to_owner >= 1_000_000_000,
        "the service took a second: {to_owner}"
    );
    assert!(
        to_owner.abs_diff(truth) < 5_000_000,
        "within 5 ms of the test's own figure: {to_owner} and {truth}"
    );
    println!(
        "RAN: start on {}: Owner after {:.1} ms, the test's own {:.1} ms; the bus answered after {:.1} ms",
        kind.name(),
        to_owner as f64 / 1e6,
        truth as f64 / 1e6,
        to_reply as f64 / 1e6
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_on_dbus_daemon() {
    start_is_timed(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_on_dbus_broker() {
    start_is_timed(BusKind::Broker).await;
}

/// `call --repeat --max-p99`: A run within its limit passes, and one over it
/// fails and says by how much.
async fn a_limit_on_the_99th_percentile(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "limit") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let out = bus.dir().join("acts.json");
    let within = dbusdo(
        &bus,
        &out,
        &[
            "call",
            "--repeat",
            "50",
            "--max-p99",
            "1000",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Say",
            "s",
            "x",
        ],
    );
    assert!(
        within.status.success(),
        "{}",
        String::from_utf8_lossy(&within.stderr)
    );
    let over = dbusdo(
        &bus,
        &out,
        &[
            "call",
            "--repeat",
            "5",
            "--max-p99",
            "50",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Slow",
            "t",
            "100",
        ],
    );
    let said = String::from_utf8_lossy(&over.stderr);
    assert_eq!(over.status.code(), Some(1), "{said}");
    assert!(
        said.contains("is over the limit of 50.00 ms (5 calls)"),
        "{said}"
    );
    println!(
        "RAN: a limit on the 99th percentile on {}: {}",
        kind.name(),
        said.trim()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn limit_on_dbus_daemon() {
    a_limit_on_the_99th_percentile(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn limit_on_dbus_broker() {
    a_limit_on_the_99th_percentile(BusKind::Broker).await;
}

/// A service that answers `Ask` truly, after the caller has been sent three
/// messages carrying the call's serial that aren't its answer: A signal and a
/// method call from the service, and a method return from another connection. libdbus before
/// 1.16.6 took either as the answer (CVE-2026-143951).
async fn forging_service(bus: &PrivateBus) -> (zbus::Connection, tokio::task::JoinHandle<()>) {
    use futures_util::StreamExt;
    use zbus::message::Type;
    let service = zbus::connection::Builder::address(bus.address.as_str())
        .name("com.example.Forged")
        .build()
        .await
        .expect("the forging service");
    let other = zbus::connection::Builder::address(bus.address.as_str())
        .build()
        .await
        .expect("the forger's second connection");
    let mut calls = zbus::MessageStream::from(&service);
    let answering = service.clone();
    let task = tokio::spawn(async move {
        while let Some(Ok(call)) = calls.next().await {
            let h = call.header();
            if h.message_type() != Type::MethodCall || h.member().is_none_or(|m| m != "Ask") {
                continue;
            }
            let caller = h.sender().expect("a sender").to_string();
            let serial = h.primary().serial_num();
            let signal = zbus::Message::signal("/forged", "com.example.Forged", "Answer")
                .destination(caller.as_str())
                .reply_serial(Some(serial))
                .build(&("forged signal",))
                .expect("built");
            answering.send(&signal).await.expect("the signal sent");
            let call = zbus::Message::method_call("/forged", "Answer")
                .destination(caller.as_str())
                .reply_serial(Some(serial))
                .with_flags(zbus::message::Flags::NO_REPLY_EXPECTED)
                .build(&("forged call",))
                .expect("built");
            answering.send(&call).await.expect("the call sent");
            let forged = zbus::Message::method_return(&h)
                .build(&("forged return",))
                .expect("built");
            other.send(&forged).await.expect("the forged return sent");
            tokio::time::sleep(Duration::from_millis(200)).await;
            let true_answer = zbus::Message::method_return(&h)
                .build(&("true",))
                .expect("built");
            answering.send(&true_answer).await.expect("answered");
        }
    });
    (service, task)
}

/// `dbusdo call` takes as the answer only a method return or an error from
/// the connection called, and counts what else carried the call's serial.
///
/// What reaches the caller depends on the bus, measured 2026-12-09:
/// dbus-daemon 1.16.6 drops both forged messages and delivers the true
/// answer. dbus-broker 37 delivers the signal and drops the forged return.
/// dbus-daemon before 1.16.6 delivers the signal and takes it as the reply,
/// so drops the true answer as unrequested (CVE-2026-143952), and the call
/// times out. On none is a forged message the answer.
async fn only_the_true_answer(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "forged") else {
        return;
    };
    let (_service, task) = forging_service(&bus).await;
    let out = bus.dir().join("forged.json");
    let ran = tokio::task::spawn_blocking({
        let address = bus.address.clone();
        let out = out.clone();
        move || {
            Command::new(env!("CARGO_BIN_EXE_dbusdo"))
                .args(["--quiet", "--address", &address, "--out"])
                .arg(&out)
                .args([
                    "call",
                    "--timeout",
                    "2",
                    "com.example.Forged",
                    "/forged",
                    "com.example.Forged.Ask",
                ])
                .output()
                .expect("dbusdo runs")
        }
    })
    .await
    .expect("joined");
    task.abort();
    let said = String::from_utf8_lossy(&ran.stderr);
    let records = acts(&out);
    let outcome = field(&records[0], "outcome")["str"]
        .as_str()
        .expect("an outcome");
    let not_answers = field(&records[0], "not_answers")["u32"]
        .as_u64()
        .expect("counted");
    match outcome {
        "reply" => {
            assert!(ran.status.success(), "{said}");
            assert_eq!(
                field(&records[0], "reply")["list"][0]["str"],
                "true",
                "{records:#?}"
            );
        }
        "timed_out" => {
            assert!(!ran.status.success(), "{said}");
            assert!(
                not_answers >= 1,
                "a call times out here only when the bus took a forged message as its reply: {records:#?}"
            );
        }
        other => panic!("taken as the answer: {other}: {records:#?}"),
    }
    println!(
        "RAN: no forged answer taken on {}: {outcome}, {not_answers} messages carrying the call's serial left",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn true_answer_on_dbus_daemon() {
    only_the_true_answer(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn true_answer_on_dbus_broker() {
    only_the_true_answer(BusKind::Broker).await;
}

/// A recording beside the forged exchange holds each message posing as the
/// answer, whether the bus then delivers it or not, and CALL-006 says so and
/// what this bus does with such a message.
async fn posing_recorded(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "posed") else {
        return;
    };
    let (_service, task) = forging_service(&bus).await;
    let rec = bus.dir().join("rec.json");
    let recorder = record_beside(&bus, &rec, "3", &[]).await;
    let out = bus.dir().join("acts.json");
    tokio::task::spawn_blocking({
        let address = bus.address.clone();
        move || {
            Command::new(env!("CARGO_BIN_EXE_dbusdo"))
                .args(["--quiet", "--address", &address, "--out"])
                .arg(&out)
                .args([
                    "call",
                    "--timeout",
                    "1",
                    "com.example.Forged",
                    "/forged",
                    "com.example.Forged.Ask",
                ])
                .output()
                .expect("dbusdo runs")
        }
    })
    .await
    .expect("joined");
    ended(recorder).await;
    task.abort();
    let told = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "findings"])
        .arg(&rec)
        .output()
        .expect("dbustell runs");
    let findings: serde_json::Value = serde_json::from_slice(&told.stdout).expect("JSON");
    let posed = findings["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|f| f["id"] == "CALL-006")
        .unwrap_or_else(|| panic!("CALL-006: {findings:#}"));
    let detail = posed["detail"].as_str().expect("a detail");
    // The three come from two connections, so the bus may pass them on in
    // any order, and the first named is any of them.
    assert!(detail.starts_with("3, the first, "), "{detail}");
    let posed = findings["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|f| f["id"] == "CALL-006")
        .and_then(|f| f["records"].as_array())
        .map_or(0, Vec::len);
    assert_eq!(posed, 4, "the call and its three posing messages: {detail}");
    println!(
        "RAN: a message posing as an answer recorded on {}: {detail}",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn posing_on_dbus_daemon() {
    posing_recorded(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn posing_on_dbus_broker() {
    posing_recorded(BusKind::Broker).await;
}

/// What a call's answer and its error said can't stay in a capture meant to be
/// attached to a report: `dbustell scrub` removes both from a `dbusdo` capture.
async fn a_dbusdo_capture_scrubs_clean(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "actscrub") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let out = bus.dir().join("act.json");
    let clean = bus.dir().join("act.clean.json");
    let ran = dbusdo(
        &bus,
        &out,
        &[
            "call",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Say",
            "s",
            "reply-secret-4711",
            "soft",
            "call",
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus.GetNameOwner",
            "s",
            "error-secret-hunter2",
        ],
    );
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let raw = std::fs::read_to_string(&out).expect("written");
    // dbus-daemon repeats the argument in the error text of GetNameOwner, so the
    // raw capture holds the error secret. dbus-broker's error text doesn't repeat
    // it, so there the reply secret is the only one to scrub, and the check after
    // the scrub still covers both.
    let mut present = vec!["reply-secret-4711"];
    if kind == BusKind::Daemon {
        present.push("error-secret-hunter2");
    }
    for secret in present {
        assert!(raw.contains(secret), "the capture holds {secret} first");
    }
    let scrubbed = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["scrub"])
        .arg(&out)
        .arg("--out")
        .arg(&clean)
        .output()
        .expect("dbustell runs");
    assert!(
        scrubbed.status.success(),
        "{}",
        String::from_utf8_lossy(&scrubbed.stderr)
    );
    let text = std::fs::read_to_string(&clean).expect("written");
    for secret in ["reply-secret-4711", "error-secret-hunter2"] {
        assert!(!text.contains(secret), "{secret} is still in {text}");
    }
    println!("RAN: scrub of a dbusdo capture on {}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scrubbed_acts_on_dbus_daemon() {
    a_dbusdo_capture_scrubs_clean(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scrubbed_acts_on_dbus_broker() {
    a_dbusdo_capture_scrubs_clean(BusKind::Broker).await;
}

/// A recording made without `--bodies raw` can't be sent again. A replay that
/// sent nothing fails, and says what it left out whether or not it's quiet.
async fn a_replay_that_sent_nothing_fails(kind: BusKind) {
    let Ok(bus) = PrivateBus::start(kind, "replaynone") else {
        return;
    };
    let _echo = bus.echo_service().await;
    let rec = bus.dir().join("rec.json");
    let recorder = record_beside(&bus, &rec, "3", &[]).await;
    let first = bus.dir().join("first.json");
    let ran = dbusdo(
        &bus,
        &first,
        &[
            "call",
            "com.example.Echo",
            "/echo",
            "com.example.Echo.Say",
            "s",
            "hello",
        ],
    );
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    ended(recorder).await;
    for quiet in [false, true] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_dbusdo"));
        cmd.args(["--address", &bus.address]);
        if quiet {
            cmd.arg("--quiet");
        }
        let out = cmd.arg("replay").arg(&rec).output().expect("dbusdo runs");
        let (said, err) = (
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        assert_eq!(out.status.code(), Some(1), "quiet {quiet}: {said}{err}");
        assert!(
            err.contains("no call was sent again"),
            "quiet {quiet}: {err}"
        );
        let left_out = if quiet { &err } else { &said };
        assert!(
            left_out.contains("left out: Their bodies"),
            "what was left out is said, on standard error under -q; quiet {quiet}: {said}{err}"
        );
        if quiet {
            assert!(said.is_empty(), "quiet prints nothing to stdout: {said}");
        }
    }
    println!("RAN: a replay that sent nothing fails on {}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_nothing_on_dbus_daemon() {
    a_replay_that_sent_nothing_fails(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_nothing_on_dbus_broker() {
    a_replay_that_sent_nothing_fails(BusKind::Broker).await;
}

/// A number too big for a length is a usage error with exit 2, with and
/// without `--json`, and never a Rust panic with exit 101.
#[test]
fn a_huge_number_is_a_usage_error_and_not_a_panic() {
    let dir = crate::harness::scratch_root().join(format!("hugenumber-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let script = dir.join("big.dbusdo");
    std::fs::write(
        &script,
        "@66666666666666666666666666666666666666666666666666666 pause 0\n",
    )
    .expect("written");
    let cases: Vec<Vec<&str>> = vec![
        vec!["pause", "1e300"],
        vec!["call", "--timeout", "1e300", "a", "/b", "c.d.E"],
        vec![
            "call",
            "--interval",
            "1e300",
            "--repeat",
            "2",
            "a",
            "/b",
            "c.d.E",
        ],
        vec!["own", "n", "1e300"],
        vec!["load", "1e-320", "1"],
        vec!["load", "1", "1e300"],
        vec!["play", script.to_str().expect("a path"), "1e-30"],
        vec!["run", script.to_str().expect("a path")],
    ];
    for json in [false, true] {
        for case in &cases {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_dbusdo"));
            cmd.args(["--address", "unix:path=/nonexistent/bus"]);
            if json {
                cmd.arg("--json");
            }
            let out = cmd.args(case).output().expect("dbusdo runs");
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(!err.contains("panicked"), "{case:?} json {json}: {err}");
            assert!(
                matches!(out.status.code(), Some(1 | 2)),
                "{case:?} json {json}: exit {:?}: {err}",
                out.status.code()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
