//! Stage 8's oracle: Every case in `tests/oracle` given to each real daemon
//! here, each answer held to the evaluator. With
//! `LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS` set, each daemon's answers are kept
//! under `tests/fixtures/oracle/<daemon version>/`, which the library's
//! own tests hold the evaluator to with no daemon running.

use std::path::{Path, PathBuf};
use std::process::Command;

fn cases() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle");
    let mut v: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("the cases")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "conf"))
        .collect();
    v.sort();
    v
}

fn oracle_on(which: &str) {
    let mut ran = 0;
    let mut probes = 0;
    let mut version = String::new();
    for conf in cases() {
        let list = conf.with_extension("probes");
        let base = if std::fs::read_to_string(&list)
            .unwrap_or_default()
            .contains("base: system")
        {
            "system"
        } else {
            "open"
        };
        let out = std::env::temp_dir().join(format!("oracle-{which}-{}.json", std::process::id()));
        let r = Command::new(env!("CARGO_BIN_EXE_dbusdo"))
            .args(["--quiet", "--out"])
            .arg(&out)
            .args([
                "policy",
                "probe",
                "--implementation",
                which,
                "--base",
                base,
                "--probes",
            ])
            .arg(&list)
            .arg(&conf)
            .output()
            .expect("dbusdo runs");
        let err = String::from_utf8_lossy(&r.stderr);
        if err.contains("can be started here") {
            println!("NOT RUN: {which} isn't here");
            return;
        }
        assert!(r.status.success(), "{}: {err}", conf.display());
        let c: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&out).expect("written")).expect("JSON");
        let _ = std::fs::remove_file(&out);
        let report = c["records"][0]["payload"]["map"][0][1].clone();
        let get = |v: &serde_json::Value, k: &str| -> serde_json::Value {
            v["map"]
                .as_array()
                .and_then(|m| m.iter().find(|p| p[0] == k))
                .map(|p| p[1].clone())
                .unwrap_or_default()
        };
        let runs = get(&report, "runs");
        let run = &runs["list"][0];
        get(run, "version")["str"]
            .as_str()
            .unwrap_or("unknown")
            .clone_into(&mut version);
        let started = get(run, "started")["bool"].as_bool().unwrap_or(false);
        let answers: Vec<serde_json::Value> = get(&report, "answers")["list"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|a| serde_json::json!({ "probe": get(a, "probe")["str"], "observed": get(a, "observed")["str"] }))
            .collect();
        probes += answers.len();
        ran += 1;
        if std::env::var_os("LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS").is_some() {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/oracle")
                .join(
                    version
                        .replace("D-Bus Message Bus Daemon ", "dbus-daemon ")
                        .replace(' ', "-"),
                );
            std::fs::create_dir_all(&dir).expect("made");
            let doc = serde_json::json!({ "implementation": which, "version": version, "base": base, "started": started, "answers": answers });
            std::fs::write(
                dir.join(conf.with_extension("json").file_name().expect("a name")),
                serde_json::to_string_pretty(&doc).expect("JSON") + "\n",
            )
            .expect("written");
        }
    }
    println!(
        "RAN: the oracle on {version}: {ran} cases, {probes} probes, every answer as the evaluator said"
    );
}

#[test]
fn oracle_on_dbus_daemon() {
    oracle_on("daemon");
}

#[test]
fn oracle_on_dbus_broker() {
    oracle_on("broker");
}

/// A machine laid out under a root: The stock system bus configuration, a
/// policy file, a service file and a permission action.
fn machine(root: &Path) {
    let w = |p: &str, text: &str| {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().expect("a parent")).expect("made");
        std::fs::write(f, text).expect("written");
    };
    w(
        "usr/share/dbus-1/system.conf",
        "<busconfig>\n  <type>system</type>\n  <policy context=\"default\">\n    <allow user=\"*\"/>\n    <deny own=\"*\"/>\n    \
       <deny send_type=\"method_call\"/>\n    <allow send_type=\"signal\"/>\n    <allow send_requested_reply=\"true\" send_type=\"method_return\"/>\n    \
       <allow send_destination=\"org.freedesktop.DBus\" send_interface=\"org.freedesktop.DBus\"/>\n  </policy>\n  <includedir>system.d</includedir>\n</busconfig>\n",
    );
    w(
        "usr/share/dbus-1/system.d/com.example.Svc.conf",
        "<busconfig>\n  <policy user=\"root\">\n    <allow own=\"com.example.Svc\"/>\n  </policy>\n  \
       <policy context=\"default\">\n    <allow send_destination=\"com.example.Svc\"/>\n  </policy>\n</busconfig>\n",
    );
    w(
        "usr/share/dbus-1/system-services/com.example.Svc.service",
        "[D-BUS Service]\nName=com.example.Svc\nExec=/usr/libexec/svc\nUser=root\nSystemdService=svc.service\n",
    );
    w(
        "usr/lib/systemd/system/svc.service",
        "[Unit]\nDescription=svc\n[Service]\nType=dbus\nBusName=com.example.Svc\nExecStart=/usr/libexec/svc\n",
    );
    w(
        "usr/share/polkit-1/actions/com.example.Svc.policy",
        "<policyconfig>\n  <action id=\"com.example.Svc.reboot\">\n    <defaults>\n      <allow_any>yes</allow_any>\n      \
       <allow_inactive>yes</allow_inactive>\n      <allow_active>yes</allow_active>\n    </defaults>\n  </action>\n</policyconfig>\n",
    );
    w("etc/passwd", "root:x:0:0::/root:/bin/sh\n");
    w("etc/group", "root:x:0:\n");
}

#[test]
fn a_policy_file_changed_on_purpose_is_one_finding_against_the_baseline() {
    let root = std::env::temp_dir().join(format!("audit-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    machine(&root);
    let collect = |out: &Path| {
        let r = Command::new(env!("CARGO_BIN_EXE_dbussee"))
            .args([
                "--quiet",
                "audit",
                "collect",
                "--no-bus",
                "--no-score",
                "--root",
            ])
            .arg(&root)
            .arg("--out")
            .arg(out)
            .output()
            .expect("dbussee runs");
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    };
    let (base, changed) = (root.join("base.json"), root.join("changed.json"));
    collect(&base);
    let tell = |args: &[&str]| {
        let r = Command::new(env!("CARGO_BIN_EXE_dbustell"))
            .args(args)
            .output()
            .expect("dbustell runs");
        String::from_utf8_lossy(&r.stdout).into_owned()
    };
    let first = tell(&["audit", base.to_str().expect("a path")]);
    assert!(
        first.contains("com.example.Svc") && first.contains("call all"),
        "{first}"
    );
    assert!(
        first.contains("AUD-002") && first.contains("com.example.Svc.reboot"),
        "{first}"
    );
    assert!(
        first.contains("AUD-001"),
        "a root service every user may call, its unit unscored: {first}"
    );
    let verdict = tell(&[
        "policy",
        base.to_str().expect("a path"),
        "--user",
        "nobody",
        "--own",
        "com.example.Svc",
    ]);
    assert!(
        verdict.contains("dbus-daemon: denied") && verdict.contains("<deny own=\"*\"/>"),
        "{verdict}"
    );
    let f = root.join("usr/share/dbus-1/system.d/com.example.Svc.conf");
    let text = std::fs::read_to_string(&f).expect("read");
    std::fs::write(
        &f,
        text.replace(
            "<policy context=\"default\">",
            "<policy context=\"default\">\n    <allow own_prefix=\"com.example.Svc\"/>",
        ),
    )
    .expect("written");
    collect(&changed);
    let sarif = root.join("changed.sarif");
    let out = tell(&[
        "audit",
        changed.to_str().expect("a path"),
        "--baseline",
        base.to_str().expect("a path"),
        "--sarif",
        sarif.to_str().expect("a path"),
    ]);
    let new: Vec<&str> = out.lines().filter(|l| l.contains("[new]")).collect();
    assert_eq!(new.len(), 1, "{out}");
    assert!(new[0].starts_with("POL-003"), "{out}");
    assert!(!out.contains("[absent]"), "{out}");
    let doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&sarif).expect("written")).expect("JSON");
    let results = doc["runs"][0]["results"].as_array().expect("results");
    assert_eq!(
        results
            .iter()
            .filter(|r| r["baselineState"] == "new")
            .count(),
        1
    );
    let _ = std::fs::remove_dir_all(&root);
    println!(
        "RAN: a policy file changed on purpose: {}",
        new[0].split(':').next().unwrap_or_default()
    );
}

/// The processes whose command line names `path`.
fn running_under(path: &Path) -> Vec<String> {
    let needle = path.to_string_lossy().into_owned();
    std::fs::read_dir("/proc")
        .expect("/proc")
        .flatten()
        .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok())
        .map(|c| String::from_utf8_lossy(&c).replace('\0', " "))
        .filter(|c| c.contains(&needle))
        .collect()
}

/// Every process of each private bus a probe starts is gone when it ends.
/// dbus-broker runs as its launcher's child, and the launcher as `bwrap`'s
/// child where the broker is unpacked rather than installed.
fn leaves_nothing_running(which: &str) {
    let runtime = std::env::temp_dir().join(format!("policy-leak-{which}-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).expect("a runtime directory");
    let conf = &cases()[0];
    let r = Command::new(env!("CARGO_BIN_EXE_dbusdo"))
        .env("XDG_RUNTIME_DIR", &runtime)
        .args(["policy", "probe", "--implementation", which, "--probes"])
        .arg(conf.with_extension("probes"))
        .arg(conf)
        .output()
        .expect("dbusdo runs");
    let err = String::from_utf8_lossy(&r.stderr);
    if err.contains("can be started here") {
        let _ = std::fs::remove_dir_all(&runtime);
        println!("NOT RUN: {which} isn't here");
        return;
    }
    assert!(r.status.success(), "{err}");
    // The report is about the file probed: No note on the bus configuration
    // the probe wrote for itself, and the file named from here, as given.
    let said = String::from_utf8_lossy(&r.stdout);
    assert!(!said.contains("/bus.conf:"), "{said}");
    assert!(!said.contains(env!("CARGO_MANIFEST_DIR")), "{said}");
    let mut left = running_under(&runtime);
    for _ in 0..20 {
        if left.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        left = running_under(&runtime);
    }
    let _ = std::fs::remove_dir_all(&runtime);
    assert!(left.is_empty(), "still running after the probe: {left:#?}");
    println!("RAN: a probe on {which} leaves nothing running");
}

#[test]
fn a_probe_leaves_nothing_running_on_dbus_daemon() {
    leaves_nothing_running("daemon");
}

#[test]
fn a_probe_leaves_nothing_running_on_dbus_broker() {
    leaves_nothing_running("broker");
}

/// An unpacked dbus-broker named by `LAMCO_DBUS_BROKER_DIR` is used though
/// its launcher is also on PATH. Run from PATH, the launcher starts the
/// broker from /usr/bin, where on a machine without dbus-broker there is
/// none, and the bus resets every connection.
#[test]
fn an_unpacked_broker_on_path_is_still_run_unpacked() {
    let Some(dir) = std::env::var_os("LAMCO_DBUS_BROKER_DIR") else {
        println!("NOT RUN: no LAMCO_DBUS_BROKER_DIR");
        return;
    };
    if Path::new("/usr/bin/dbus-broker").is_file() {
        println!("NOT RUN: dbus-broker is installed, so PATH's launcher works");
        return;
    }
    let path = format!(
        "{}:{}",
        std::env::var("PATH").unwrap_or_default(),
        Path::new(&dir).display()
    );
    let conf = &cases()[0];
    let r = Command::new(env!("CARGO_BIN_EXE_dbusdo"))
        .env("PATH", path)
        .args([
            "--quiet",
            "policy",
            "probe",
            "--implementation",
            "broker",
            "--probes",
        ])
        .arg(conf.with_extension("probes"))
        .arg(conf)
        .output()
        .expect("dbusdo runs");
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    println!("RAN: an unpacked dbus-broker on PATH");
}

/// A file that isn't well-formed is one POL-007, though both
/// implementations' readings note it.
#[test]
fn a_malformed_file_is_one_finding() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("malformed-{}", std::process::id()));
    let dir = root.join("usr/share/dbus-1/system.d");
    std::fs::create_dir_all(&dir).expect("a tree");
    std::fs::write(
        root.join("usr/share/dbus-1/system.conf"),
        "<busconfig><includedir>system.d</includedir><policy context=\"default\"><deny own=\"*\"/></policy></busconfig>\n",
    )
    .expect("system.conf");
    std::fs::write(
        dir.join("com.example.Broken.conf"),
        "<busconfig>\n  <policy context=\"default\"><allow send_destination=\"com.example.Broken\">\n</busconfig>\n",
    )
    .expect("the broken file");
    let collection = root.join("audit.json");
    let ran = std::process::Command::new(env!("CARGO_BIN_EXE_dbussee"))
        .args(["--quiet", "audit", "collect", "--no-bus", "--root"])
        .arg(&root)
        .arg("--out")
        .arg(&collection)
        .output()
        .expect("dbussee runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let told = std::process::Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "audit"])
        .arg(&collection)
        .output()
        .expect("dbustell runs");
    let doc: serde_json::Value = serde_json::from_slice(&told.stdout).expect("JSON");
    let pol007 = doc["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["finding"]["id"] == "POL-007")
        .count();
    assert_eq!(pol007, 1, "{doc:#}");
    let _ = std::fs::remove_dir_all(&root);
    println!("RAN: a malformed policy file is one POL-007");
}

/// Two trees with the same files in two directories compare file for file:
/// Every finding of one is unchanged against the other.
#[test]
fn two_trees_in_two_directories_compare_file_for_file() {
    let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("two-trees-{}", std::process::id()));
    let mut collections = Vec::new();
    for name in ["one", "two"] {
        let root = base.join(name);
        let dir = root.join("usr/share/dbus-1/system.d");
        std::fs::create_dir_all(&dir).expect("a tree");
        std::fs::write(
            root.join("usr/share/dbus-1/system.conf"),
            "<busconfig><includedir>system.d</includedir><policy context=\"default\"><deny own=\"*\"/></policy></busconfig>\n",
        )
        .expect("system.conf");
        std::fs::write(
            dir.join("com.example.Open.conf"),
            "<busconfig>\n  <policy context=\"default\"><allow send_destination=\"*\"/></policy>\n</busconfig>\n",
        )
        .expect("a file");
        let out = base.join(format!("{name}.json"));
        let ran = std::process::Command::new(env!("CARGO_BIN_EXE_dbussee"))
            .args(["--quiet", "audit", "collect", "--no-bus", "--root"])
            .arg(&root)
            .arg("--out")
            .arg(&out)
            .output()
            .expect("dbussee runs");
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        collections.push(out);
    }
    let told = std::process::Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(["--json", "audit"])
        .arg(&collections[1])
        .arg("--baseline")
        .arg(&collections[0])
        .output()
        .expect("dbustell runs");
    let doc: serde_json::Value = serde_json::from_slice(&told.stdout).expect("JSON");
    let states: Vec<&str> = doc["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter_map(|f| f["baseline_state"].as_str())
        .collect();
    assert!(!states.is_empty(), "{doc:#}");
    assert!(states.iter().all(|s| *s == "unchanged"), "{states:?}");
    let _ = std::fs::remove_dir_all(&base);
    println!(
        "RAN: two trees in two directories compare file for file: {} findings unchanged",
        states.len()
    );
}
