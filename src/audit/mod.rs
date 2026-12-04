pub(crate) mod collect;
pub(crate) mod polkit;
pub(crate) mod services;

use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::Native;

pub(crate) const COLLECTION: Descriptor = Descriptor {
    id: "audit-collection",
    prefix: "audit.collection",
    layer: Layer::Files,
    transport: "host",
};

/// Writes a collection as a capture: One record, holding the collection
/// whole as JSON and its counts as fields.
pub(crate) fn write(
    path: &std::path::Path,
    c: &collect::Collection,
    started: crate::timing::Stamp,
) -> anyhow::Result<()> {
    use crate::capture::{CAPTURE_SCHEMA_VERSION, Capture, InstrumentCost, OutcomeStatus};
    let n = |x: usize| Native::U64(x as u64);
    let record = COLLECTION.record(
        "collection",
        Native::Map(vec![
            (
                "bus".to_owned(),
                Native::Str(
                    if c.bus == collect::Which::System {
                        "system"
                    } else {
                        "session"
                    }
                    .to_owned(),
                ),
            ),
            ("root".to_owned(), Native::Str(c.root.display().to_string())),
            (
                "policy_files".to_owned(),
                n(c.policies.first().map_or(0, |p| p.files.len())),
            ),
            ("service_files".to_owned(), n(c.services.len())),
            ("units".to_owned(), n(c.units.len())),
            ("polkit_actions".to_owned(), n(c.actions.len())),
            ("apparmor_profiles".to_owned(), n(c.apparmor.len())),
            ("json".to_owned(), Native::Str(serde_json::to_string(c)?)),
        ]),
    );
    let capture = Capture {
        schema_version: CAPTURE_SCHEMA_VERSION.to_owned(),
        tool: "dbussee".to_owned(),
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        timestamp: Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, false)),
        host: std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|h| h.trim().to_owned()),
        clock: crate::timing::ClockIdentity::read(),
        window: crate::timing::MeasuredDuration::between(started.clone(), crate::timing::Stamp::instrument_now("ended")),
        instrument: Some(InstrumentCost { process_cpu_ns: crate::timing::process_cpu_ns(), pixel_reading: None }),
        environment: None,
        dissectors: vec![COLLECTION.outcome(
            OutcomeStatus::Ran,
            1,
            Some(format!(
                "Read under {}: {} policy files, {} service files, {} units, {} polkit actions, {} AppArmor profiles with D-Bus rules{}.",
                c.root.display(),
                c.policies.first().map_or(0, |p| p.files.len()),
                c.services.len(),
                c.units.len(),
                c.actions.len(),
                c.apparmor.len(),
                c.live_not.as_ref().map_or(String::new(), |w| format!("; the live bus wasn't asked: {w}"))
            )),
            started,
        )],
        records: vec![record],
        stream: None,
    };
    let file = std::fs::File::create(path)?;
    let mut w = std::io::BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, &capture)?;
    std::io::Write::write_all(&mut w, b"\n")?;
    Ok(())
}

/// The collection a capture holds.
pub(crate) fn of(capture: &crate::capture::Capture) -> Option<collect::Collection> {
    let r = capture
        .records
        .iter()
        .find(|r| r.mechanism_id == COLLECTION.id)?;
    serde_json::from_str(r.field("json")?.as_str()?).ok()
}
