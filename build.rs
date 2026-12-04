//! With the `kernel` feature, the in-kernel programs are compiled with clang
//! for the BPF target and carried in the binary. Without it, nothing is done.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=kernel");
    println!("cargo::rerun-if-env-changed=LAMCO_BPF_CLANG");
    if std::env::var_os("CARGO_FEATURE_KERNEL").is_none() {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("dbus_hooks.bpf.o");
    let clang = std::env::var("LAMCO_BPF_CLANG").unwrap_or_else(|_| "clang".to_owned());
    // One object serves x86_64 and 64-bit ARM: Both are little-endian, the
    // programs read their arguments the same way on each, and every kernel
    // type is relocated against the running kernel's when it loads.
    let status = Command::new(&clang)
        .args(["-O2", "-g", "-target", "bpfel", "-Wall", "-Werror", "-c"])
        .arg("kernel/dbus_hooks.bpf.c")
        .arg("-o")
        .arg(&out)
        .status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("{clang} couldn't compile kernel/dbus_hooks.bpf.c: {s}"),
        Err(e) => panic!(
            "the kernel feature compiles its in-kernel programs with clang ({clang}), which couldn't \
             be run: {e}. Install clang and libbpf's headers, or set LAMCO_BPF_CLANG"
        ),
    }
}
