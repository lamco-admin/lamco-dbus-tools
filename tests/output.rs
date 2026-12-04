//! Standard output whose reader has gone: Each program ends quietly with the
//! status a shell gives a program `SIGPIPE` ended, never a panic.

use std::process::{Command, Stdio};

#[test]
fn a_closed_pipe_ends_each_program_quietly() {
    for bin in [
        env!("CARGO_BIN_EXE_dbussee"),
        env!("CARGO_BIN_EXE_dbusdo"),
        env!("CARGO_BIN_EXE_dbustell"),
        env!("CARGO_BIN_EXE_dbuskeep"),
    ] {
        // The reading end is closed before the program starts, so its first
        // write fails for certain.
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let out = Command::new(bin)
            .arg("help")
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()
            .expect("it runs");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(141), "{bin}: {err}");
        assert!(!err.contains("panicked"), "{bin}: {err}");
    }
    println!("RAN: a closed pipe ends dbussee, dbusdo, dbustell and dbuskeep with status 141");
}
