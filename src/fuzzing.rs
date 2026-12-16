//! Entry points for fuzzing the readers of input other people write, built
//! only with the `fuzzing` feature. `fuzz/` holds the targets that call them.
//! Each takes raw bytes, as a file or a socket would give them, and goes as
//! far as the program would with the same input: A capture is read and then
//! summarized, as `dbustell health` does.

use std::path::Path;

use crate::mechanism::messages::Bodies;
use crate::policy::grammar::{self, Accounts, Implementation};

/// A capture file, read as `dbustell` reads one, then its health summary
/// worked out and written as text.
pub fn capture(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(capture) = crate::capture::parse(text, "fuzz") {
        let (facts, summary) = crate::lens::health::of(&capture);
        let _ = crate::lens::health::text(&facts, &summary);
    }
}

/// A pcap or pcapng file, imported as `dbustell import` imports it, every
/// way of keeping bodies, and the result summarized.
pub fn pcap(data: &[u8]) {
    for bodies in [Bodies::Length, Bodies::Hash, Bodies::Decoded, Bodies::Raw] {
        if let Ok(capture) =
            crate::interchange::import_bytes(data, Path::new("fuzz.pcapng"), bodies)
        {
            let (facts, summary) = crate::lens::health::of(&capture);
            let _ = crate::lens::health::text(&facts, &summary);
        }
    }
}

/// A script or a recording of `dbusdo`, read as `run` and `play` read it, and
/// each line parsed; and the text as one chain, as the command line is. A
/// number too large for a length once panicked here (the `@` offset of a
/// recording line).
pub fn chain(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(lines) = crate::chain::read_file(text) {
        for line in &lines {
            let _ = crate::chain::parse(&line.words);
        }
    }
    if let Ok(words) = crate::chain::split_line(text) {
        let _ = crate::chain::parse(&words);
    }
}

/// One D-Bus message's header, as the recorder reads each message.
pub fn wire(data: &[u8]) {
    let _ = crate::transport::wire::parse(data);
}

/// The helper's output, as the recorder reads it from the helper's pipe.
pub fn helper_frames(data: &[u8]) {
    let mut input = data;
    if crate::transport::helper::read_magic(&mut input).is_err() {
        return;
    }
    while let Ok(Some(_)) = crate::transport::helper::read_frame(&mut input) {}
}

/// An interface description, as `dbustell drift` reads one.
pub fn introspection(data: &[u8]) {
    if let Ok(xml) = std::str::from_utf8(data) {
        let _ = crate::interface::parse(xml, "fuzz.xml");
    }
}

/// A sandbox's key file, as Flatpak metadata and overrides are read.
pub fn keyfile(data: &[u8]) {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = crate::sandbox::keyfile::KeyFile::parse(text);
    }
}

/// Accounts for the policy reader: Every name exists, so no rule is
/// dropped for naming a user or group this machine hasn't.
struct Everyone;

impl Accounts for Everyone {
    fn has_user(&self, _: &str) -> bool {
        true
    }
    fn has_group(&self, _: &str) -> bool {
        true
    }
}

/// A bus policy file, read as each implementation reads it, as `dbusdo
/// policy probe` and `dbussee audit collect` do. The reader takes a file, so
/// the bytes are written to one in `dir`, which is also the root that
/// `<include>` and `<includedir>` resolve under.
pub fn policy(data: &[u8], dir: &Path) {
    let path = dir.join("fuzz.conf");
    if std::fs::write(&path, data).is_err() {
        return;
    }
    for implementation in [Implementation::Daemon, Implementation::Broker] {
        let _ = grammar::read(&path, implementation, &Everyone, dir);
    }
}

/// A polkit action file, as `dbussee audit collect` reads each. The reader
/// takes a file, so the bytes are written to one in `dir`.
pub fn polkit_actions(data: &[u8], dir: &Path) {
    let path = dir.join("fuzz.policy");
    if std::fs::write(&path, data).is_err() {
        return;
    }
    let _ = crate::audit::polkit::actions_of(&path);
}
