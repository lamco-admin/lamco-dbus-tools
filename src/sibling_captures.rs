//! The capture format is one format in two toolkits. This build reads every
//! reference capture of lamco-dsi-tools, which owns the format's code.
//!
//! The captures are read where that repository is checked out, named by
//! `LAMCO_DSI_TOOLS_DIR`. Without it the test prints that it was not run, and
//! the gate repeats that line. The other half, that toolkit reading this
//! one's captures, starts with the first capture this toolkit writes.

use std::path::{Path, PathBuf};

use crate::capture;

fn captures_under(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            captures_under(&path, found);
        } else if path
            .extension()
            .is_some_and(|e| e == "json" || e == "jsonl")
        {
            found.push(path);
        }
    }
}

#[test]
fn every_reference_capture_of_the_owning_toolkit_is_read() {
    let Some(repository) = std::env::var_os("LAMCO_DSI_TOOLS_DIR") else {
        println!(
            "NOT RUN: reading lamco-dsi-tools reference captures: LAMCO_DSI_TOOLS_DIR is not set"
        );
        return;
    };
    let mut paths = Vec::new();
    captures_under(
        &Path::new(&repository).join("tests/fixtures/captures"),
        &mut paths,
    );
    assert!(
        !paths.is_empty(),
        "no reference capture under {}",
        Path::new(&repository).display()
    );
    paths.sort();
    let scratch = std::env::temp_dir().join(format!("dbus-tools-sibling-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let mut records = 0;
    for path in &paths {
        let read = capture::read(path)
            .unwrap_or_else(|fault| panic!("{}: {}", path.display(), fault.kind()));
        assert_eq!(read.schema_version, "v1", "{}", path.display());
        records += read.records.len();
        // Written by this build and read again, a capture is the same capture.
        let written = serde_json::to_string(&read).expect("a capture serializes");
        let copy = scratch
            .join(path.file_name().expect("a file name"))
            .with_extension("json");
        std::fs::write(&copy, &written).expect("writing a copy");
        let again = capture::read(&copy)
            .unwrap_or_else(|fault| panic!("{} written back: {}", path.display(), fault.kind()));
        assert_eq!(
            serde_json::to_value(&again).expect("a capture serializes"),
            serde_json::to_value(&read).expect("a capture serializes"),
            "{} changed on being written and read again",
            path.display()
        );
    }
    let _ = std::fs::remove_dir_all(&scratch);
    println!(
        "RAN: read {} reference captures of lamco-dsi-tools holding {records} records",
        paths.len()
    );
}
