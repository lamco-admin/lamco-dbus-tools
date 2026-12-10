//! Stage 7 against real buses: The evaluator held to the host's own
//! xdg-dbus-proxy, on both bus implementations.

use std::process::Command;

use crate::harness::{BusKind, PrivateBus, Recorder};

/// The research's argument set (T10, section 1.5), with its connections:
/// One owning a granted and an ungranted name, and one owning a name under a
/// granted subtree and a name outside it.
const GRANT: &[&str] = &[
    "--filter",
    "--see=org.t10.Seeonly",
    "--talk=org.t10.Open",
    "--own=org.t10.Mine",
    "--call=org.t10.Rule=org.t10.I.Echo@/org/t10/rule/*",
    "--broadcast=org.t10.Rule=org.t10.I.Sig@/org/t10/rule/x",
    "--talk=org.t10.Ns.*",
    "--talk=org.t10.Mixed.Granted",
    "--call=org.freedesktop.portal.*=*",
    "--broadcast=org.freedesktop.portal.*=@/org/freedesktop/portal/*",
];

fn has_proxy() -> bool {
    Command::new("xdg-dbus-proxy")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

async fn evaluator_and_proxy_agree(kind: BusKind) {
    if !has_proxy() {
        println!("NOT RUN: no xdg-dbus-proxy on this machine");
        return;
    }
    let Ok(bus) = PrivateBus::start(kind, "sbx") else {
        return;
    };
    let out = bus.dir().join("probe.json");
    let ran = tokio::task::spawn_blocking({
        let (address, out) = (bus.address.clone(), out.clone());
        move || {
            Command::new(env!("CARGO_BIN_EXE_dbusdo"))
                .args(["--address", &address, "--out"])
                .arg(&out)
                .args(["sandbox", "probe", "--on-bus"])
                .args(["--stand-in", "org.t10.Secret"])
                .args([
                    "--stand-in",
                    "org.t10.Mixed.Granted,org.t10.Mixed.NotGranted",
                ])
                .args(["--stand-in", "org.t10.Ns.One,org.t10x.Other"])
                .args(["--stand-in", "org.freedesktop.portal.Desktop"])
                .arg("--")
                .args(GRANT)
                .output()
                .expect("dbusdo runs")
        }
    })
    .await
    .expect("joined");
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(
        said.contains("The evaluator and the proxy agree on every probe."),
        "{said}"
    );
    let c: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
    let report = c["records"][0]["payload"]["map"][0][1].to_string();
    for flaw in ["CVE-2026-34080", "CVE-2026-93676", "CVE-2026-94422"] {
        assert!(report.contains(flaw), "{flaw} probed");
    }
    let probes = said.lines().nth(1).unwrap_or_default().to_owned();
    println!(
        "RAN: the evaluator and the proxy on {}: {probes} All agreed; every flaw probe answered",
        kind.name()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn probe_on_dbus_daemon() {
    evaluator_and_proxy_agree(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn probe_on_dbus_broker() {
    evaluator_and_proxy_agree(BusKind::Broker).await;
}

/// bwrap's arguments for a root like Flatpak's: A tmpfs with the host's
/// programs and libraries, `/.flatpak-info` mounted from `info`, and the
/// directories the test works in bound where they are.
fn sandbox_root(info: &std::path::Path, binds: &[&std::path::Path]) -> Vec<String> {
    let mut a: Vec<String> = [
        "--die-with-parent",
        "--tmpfs",
        "/",
        "--ro-bind",
        "/usr",
        "/usr",
        "--symlink",
        "usr/lib",
        "/lib",
        "--symlink",
        "usr/lib64",
        "/lib64",
        "--symlink",
        "usr/bin",
        "/bin",
        "--symlink",
        "usr/sbin",
        "/sbin",
        "--ro-bind",
        "/etc",
        "/etc",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ]
    .map(str::to_owned)
    .to_vec();
    a.extend([
        "--ro-bind".to_owned(),
        info.display().to_string(),
        "/.flatpak-info".to_owned(),
    ]);
    for b in binds {
        a.extend([
            "--bind".to_owned(),
            b.display().to_string(),
            b.display().to_string(),
        ]);
    }
    a
}

fn has_bwrap() -> bool {
    Command::new("bwrap")
        .args(["--ro-bind", "/", "/", "true"])
        .status()
        .is_ok_and(|s| s.success())
}

/// A Flatpak application laid out as Flatpak lays it out, its proxy run in a
/// sandbox with its `/.flatpak-info`, a connection held through it, and the
/// inventory, the findings and the inside view of it.
async fn a_running_application_is_tied_to_its_grant(kind: BusKind) {
    use std::io::Read;
    if !has_proxy() || !has_bwrap() {
        println!("NOT RUN: no xdg-dbus-proxy or no bwrap here");
        return;
    }
    let Ok(bus) = PrivateBus::start(kind, "fpk") else {
        return;
    };
    let root = bus.dir().join("fpk");
    let app = "org.example.App";
    let meta = root.join(format!(
        "data/flatpak/app/{app}/x86_64/stable/active/metadata"
    ));
    std::fs::create_dir_all(meta.parent().expect("a parent")).expect("made");
    std::fs::write(&meta, format!("[Application]\nname={app}\n\n[Session Bus Policy]\norg.example.Granted=talk\norg.freedesktop.Flatpak=talk\n")).expect("written");
    std::os::unix::fs::symlink(
        "x86_64/stable",
        root.join(format!("data/flatpak/app/{app}/current")),
    )
    .expect("linked");
    let run = root.join("run");
    let id = if kind.name() == "dbus-daemon" {
        "77"
    } else {
        "78"
    };
    let inst = run.join(format!(".flatpak/{id}"));
    std::fs::create_dir_all(&inst).expect("made");
    let info = inst.join("info");
    std::fs::write(
        &info,
        format!(
            "[Application]\nname={app}\n\n[Instance]\ninstance-id={id}\nsession-bus-proxy=true\n"
        ),
    )
    .expect("written");
    std::fs::write(
        inst.join("bwrapinfo.json"),
        format!("{{\"child-pid\": {}}}", std::process::id()),
    )
    .expect("written");
    let stand_ins: Vec<zbus::Connection> = {
        let mut v = Vec::new();
        for n in [
            "org.example.Granted",
            "org.freedesktop.Flatpak",
            "org.example.Hidden",
        ] {
            v.push(
                zbus::connection::Builder::address(bus.address.as_str())
                    .name(n)
                    .build()
                    .await
                    .expect("connected"),
            );
        }
        v
    };
    let socket = root.join("session-bus-proxy-test");
    // A socket's path holds 107 bytes at most, and the proxy cuts a longer
    // one short without a word, so no application reaches the bus through it.
    assert!(
        socket.as_os_str().len() < 108,
        "the proxy's socket path {} is too long for a socket; name a shorter directory with \
         LAMCO_DBUS_TOOLS_TEST_DIR",
        socket.display()
    );
    let options = [
        "--filter".to_owned(),
        format!("--own={app}.*"),
        format!("--own=org.mpris.MediaPlayer2.{app}.*"),
        "--talk=org.example.Granted".to_owned(),
        "--talk=org.freedesktop.Flatpak".to_owned(),
        "--talk=org.example.Extra".to_owned(),
        "--call=org.freedesktop.portal.*=*".to_owned(),
        "--broadcast=org.freedesktop.portal.*=@/org/freedesktop/portal/*".to_owned(),
    ];
    let mut words = vec![bus.address.clone(), socket.display().to_string()];
    words.extend(options.iter().cloned());
    let args = root.join("args");
    std::fs::write(&args, words.join("\0") + "\0").expect("written");
    let busdir = bus.dir().to_path_buf();
    let mut proxy = Command::new("bwrap")
        .args(sandbox_root(&info, &[&busdir]))
        .args(["xdg-dbus-proxy", "--fd=1", "--args=0"])
        .stdin(std::fs::File::open(&args).expect("opened"))
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("bwrap runs");
    let mut ready = proxy.stdout.take().expect("a pipe");
    let mut byte = [0_u8; 1];
    assert_eq!(ready.read(&mut byte).expect("read"), 1, "the proxy listens");
    let sock = format!("unix:path={}", socket.display());
    let rec = root.join("rec.json");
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
        .recording()
        .await;
    // The application calls one of its three granted names, by the name and
    // by its owner's unique name, and holds one of its own.
    let granted_unique = stand_ins[0]
        .unique_name()
        .expect("a unique name")
        .to_string();
    let holder = Command::new(env!("CARGO_BIN_EXE_dbusdo"))
        .args(["--quiet", "--address", &sock])
        .args([
            "soft",
            "call",
            "--timeout",
            "1",
            "org.example.Granted",
            "/",
            "org.freedesktop.DBus.Peer.Ping",
        ])
        .args([
            "soft",
            "call",
            "--timeout",
            "1",
            &granted_unique,
            "/",
            "org.freedesktop.DBus.Peer.Ping",
        ])
        .args(["own", &format!("{app}.Held"), "3"])
        .spawn()
        .expect("dbusdo runs");
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    let inv = root.join("inventory.json");
    let env = |c: &mut Command| {
        c.env("XDG_DATA_HOME", root.join("data"))
            .env("FLATPAK_SYSTEM_DIR", root.join("nosystem"))
            .env("XDG_RUNTIME_DIR", &run)
            .env("HOME", &root);
    };
    let mut list = Command::new(env!("CARGO_BIN_EXE_dbussee"));
    list.args(["--address", &bus.address, "sandbox", "list", "--out"])
        .arg(&inv);
    env(&mut list);
    let listed = tokio::task::spawn_blocking(move || list.output().expect("dbussee runs"))
        .await
        .expect("joined");
    let said = String::from_utf8_lossy(&listed.stdout).into_owned();
    assert!(
        listed.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let mut show = Command::new(env!("CARGO_BIN_EXE_dbussee"));
    show.args(["--address", &bus.address, "sandbox", "show", app]);
    env(&mut show);
    let shown = String::from_utf8_lossy(
        &tokio::task::spawn_blocking(move || show.output().expect("dbussee runs"))
            .await
            .expect("joined")
            .stdout,
    )
    .into_owned();
    let mut inside = Command::new("bwrap");
    inside
        .args(sandbox_root(
            &info,
            &[
                &busdir,
                std::path::Path::new(env!("CARGO_BIN_EXE_dbussee"))
                    .parent()
                    .expect("a dir"),
            ],
        ))
        .args([
            "--setenv",
            "DBUS_SESSION_BUS_ADDRESS",
            &sock,
            "--unsetenv",
            "XDG_RUNTIME_DIR",
        ])
        .args([env!("CARGO_BIN_EXE_dbussee"), "--json", "sandbox", "inside"]);
    let from_inside = tokio::task::spawn_blocking(move || inside.output().expect("bwrap runs"))
        .await
        .expect("joined");
    let _ = tokio::task::spawn_blocking(move || {
        let mut h = holder;
        h.wait()
    })
    .await;
    drop(ready);
    let _ = proxy.kill();
    let _ = proxy.wait();
    let _ = tokio::task::spawn_blocking(move || {
        let mut r = recorder;
        r.wait()
    })
    .await;
    let lens = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "sandbox"])
        .arg(&inv)
        .arg("--traffic")
        .arg(&rec)
        .output()
        .expect("dbustell runs");
    let l = String::from_utf8_lossy(&lens.stdout);
    let doc: serde_json::Value = serde_json::from_str(&l)
        .unwrap_or_else(|_| panic!("{l}{}", String::from_utf8_lossy(&lens.stderr)));
    let used = &doc["sandbox"]["used"][0];
    let unused: Vec<&str> = used["unused"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    assert_eq!(
        unused,
        ["org.example.Extra", "org.freedesktop.Flatpak"],
        "{doc:#}"
    );
    assert!(l.contains("SBX-004"), "{l}");
    // A unique destination is named by the well-known name its owner held.
    assert_eq!(
        used["names_of"][&granted_unique][0], "org.example.Granted",
        "{doc:#}"
    );
    let findings = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "findings"])
        .arg(&inv)
        .output()
        .expect("dbustell runs");
    let f = String::from_utf8_lossy(&findings.stdout);
    assert!(
        f.contains("SBX-001") && f.contains("org.freedesktop.Flatpak"),
        "{f}"
    );
    assert!(
        f.contains("SBX-002") && f.contains("--talk=org.example.Extra"),
        "{f}"
    );
    assert!(
        said.contains(id) && said.contains(":1."),
        "the instance and its connection: {said}"
    );
    assert!(shown.contains("not as read from the files"), "{shown}");
    let i: serde_json::Value = serde_json::from_slice(&from_inside.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&from_inside.stderr)));
    let names: Vec<&str> = i["names"]
        .as_array()
        .expect("names")
        .iter()
        .filter_map(|n| n.as_str())
        .collect();
    for n in [
        "org.example.Granted",
        "org.freedesktop.DBus",
        "org.freedesktop.Flatpak",
    ] {
        assert!(names.contains(&n), "{n} is granted, so shown: {i:#}");
    }
    assert!(
        !names.contains(&"org.example.Hidden"),
        "not granted, so hidden: {i:#}"
    );
    assert!(
        names.iter().all(|n| [
            "org.example.Granted",
            "org.freedesktop.DBus",
            "org.freedesktop.Flatpak",
            "org.example.App.Held"
        ]
        .contains(n)),
        "{i:#}"
    );
    assert_eq!(i["flatpak_app"], app);
    assert_eq!(i["escapes_shown"][0], "org.freedesktop.Flatpak");
    let line = said
        .lines()
        .find(|l| l.contains("connections"))
        .unwrap_or_default()
        .trim()
        .to_owned();
    println!(
        "RAN: a running application on {}: {line}; SBX-001 and SBX-002; from inside, {} names",
        kind.name(),
        names.len()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn running_app_on_dbus_daemon() {
    a_running_application_is_tied_to_its_grant(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn running_app_on_dbus_broker() {
    a_running_application_is_tied_to_its_grant(BusKind::Broker).await;
}

/// A probe long enough that the proxy's log passes a pipe's 64 KiB: Read
/// only at the end, the log once filled the pipe and stopped the proxy at
/// about the 395th message.
async fn a_long_probe_doesnt_stall(kind: BusKind) {
    if !has_proxy() {
        println!("NOT RUN: no xdg-dbus-proxy on this machine");
        return;
    }
    let Ok(bus) = PrivateBus::start(kind, "long") else {
        return;
    };
    let mut c = Command::new(env!("CARGO_BIN_EXE_dbusdo"));
    c.args(["--address", &bus.address, "sandbox", "probe", "--on-bus"]);
    for i in 0..150 {
        c.args(["--stand-in", &format!("org.example.Many.N{i}")]);
    }
    c.args(["--", "--filter", "--talk=org.example.Many.N1"]);
    let ran = tokio::task::spawn_blocking(move || c.output().expect("dbusdo runs"))
        .await
        .expect("joined");
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let first = said.lines().nth(1).unwrap_or_default().to_owned();
    assert!(said.contains("agree on every probe"), "{said}");
    println!("RAN: a long probe on {}: {first}", kind.name());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_probe_on_dbus_daemon() {
    a_long_probe_doesnt_stall(BusKind::Daemon).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_probe_on_dbus_broker() {
    a_long_probe_doesnt_stall(BusKind::Broker).await;
}
