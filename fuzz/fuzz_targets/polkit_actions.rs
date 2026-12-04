#![no_main]

use std::sync::OnceLock;

/// One directory for the whole run, so each input costs a file write and
/// not a directory made and removed.
fn dir() -> &'static std::path::Path {
    static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("lamco-dbus-fuzz-polkit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory for the action file");
        dir
    })
}

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    lamco_dbus_tools::fuzzing::polkit_actions(data, dir());
});
