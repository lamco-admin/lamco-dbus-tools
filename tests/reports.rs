//! `dbustell` on the reference captures: Each reading is held to a stored
//! one, so a change in what a report says is a change made on purpose. Store
//! a deliberate change with `LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS=1`.

use std::path::Path;
use std::process::Command;

fn dbustell(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_dbustell"))
        .args(args)
        .output()
        .expect("dbustell runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn each_reference_capture_reads_as_its_stored_report() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut read = 0;
    for entry in
        std::fs::read_dir(root.join("tests/fixtures/captures")).expect("the reference captures")
    {
        let capture = entry.expect("an entry").path();
        let stem = capture
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("a name")
            .to_owned();
        for (form, args) in [("txt", vec!["health"]), ("json", vec!["--json", "health"])] {
            let mut full = args.clone();
            let path = capture.display().to_string();
            full.push(&path);
            let (code, now) = dbustell(&full);
            assert_eq!(code, 0, "dbustell {} {path}", args.join(" "));
            let stored = root.join(format!("tests/snapshots/fixtures/{stem}.health.{form}"));
            if std::env::var_os("LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(&stored, &now).expect("writing a stored report");
            }
            let before = std::fs::read_to_string(&stored).unwrap_or_default();
            assert!(
                before == now,
                "the report of {stem} differs from {}",
                stored.display()
            );
        }
        read += 1;
    }
    assert!(read >= 3, "the reference captures are there");
}

#[test]
fn a_document_that_is_not_a_capture_is_refused_whole() {
    let dir = std::env::temp_dir().join(format!("dbustell-refuse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let not = dir.join("not.json");
    std::fs::write(&not, "{\"schema_version\": \"v9\", \"records\": []}").expect("a file");
    let (code, _) = dbustell(&["health", &not.display().to_string()]);
    assert_eq!(code, 2);
    let (code, _) = dbustell(&["health", &dir.join("missing.json").display().to_string()]);
    assert_eq!(code, 2);
    let _ = std::fs::remove_dir_all(&dir);
}
