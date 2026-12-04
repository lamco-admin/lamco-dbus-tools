//! Taking a capture: The mechanisms a command wants are run in order and
//! their records put in one document with the header that makes its times
//! usable.

use crate::capture::{
    CAPTURE_SCHEMA_VERSION, Capture, Environment, InstrumentCost, Need, OutcomeStatus,
};
use crate::mechanism::{identity, instrument, names};
use crate::timing::{self, ClockIdentity, MeasuredDuration, Stamp};
use crate::transport::bus::{Bus, Target};

/// Which mechanisms a command wants.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wanted {
    pub identity: bool,
    pub names: bool,
}

fn environment() -> Environment {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok();
    let mut present = Vec::new();
    let session = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || runtime
            .as_ref()
            .is_some_and(|dir| std::path::Path::new(dir).join("bus").exists());
    if session {
        present.push(Need::SessionBus);
    }
    if std::path::Path::new("/run/dbus/system_bus_socket").exists() {
        present.push(Need::SystemBus);
    }
    Environment {
        wayland_display: None,
        xdg_runtime_dir: runtime,
        present,
    }
}

/// Runs the wanted mechanisms against `target` and returns the capture. A bus
/// that isn't there is a capture too: Each mechanism then says it was not
/// available, and why.
pub(crate) async fn take(tool: &str, target: Target, wanted: Wanted) -> Capture {
    let start = Stamp::instrument_now("started");
    let mut dissectors = Vec::new();
    let mut records = Vec::new();
    let label = target.label();
    match Bus::connect(target).await {
        Ok(bus) => {
            if wanted.identity {
                let began = Stamp::instrument_now("started");
                let found = identity::observe(&bus).await;
                dissectors.push(identity::DESCRIPTOR.outcome(
                    OutcomeStatus::Ran,
                    found.len(),
                    None,
                    began,
                ));
                records.extend(found);
            }
            if wanted.names {
                let began = Stamp::instrument_now("started");
                let found = names::observe(&bus).await;
                dissectors.push(names::DESCRIPTOR.outcome(
                    OutcomeStatus::Ran,
                    found.len(),
                    None,
                    began,
                ));
                records.extend(found);
            }
            let began = Stamp::instrument_now("started");
            let found = instrument::observe(&bus);
            dissectors.push(instrument::DESCRIPTOR.outcome(
                OutcomeStatus::Ran,
                found.len(),
                None,
                began,
            ));
            records.extend(found);
        }
        Err(fault) => {
            let began = Stamp::instrument_now("started");
            if wanted.identity {
                dissectors.push(identity::DESCRIPTOR.fell_short(&fault, began.clone()));
            }
            if wanted.names {
                dissectors.push(names::DESCRIPTOR.fell_short(&fault, began.clone()));
            }
            dissectors.push(instrument::DESCRIPTOR.fell_short(&fault, began));
            records.push(instrument::attempt(&label, &fault));
        }
    }
    Capture {
        schema_version: CAPTURE_SCHEMA_VERSION.to_owned(),
        tool: tool.to_owned(),
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        timestamp: Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, false)),
        host: std::fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|h| h.trim().to_owned()),
        clock: ClockIdentity::read(),
        window: MeasuredDuration::between(start, Stamp::instrument_now("ended")),
        instrument: Some(InstrumentCost {
            process_cpu_ns: timing::process_cpu_ns(),
            pixel_reading: None,
        }),
        environment: Some(environment()),
        dissectors,
        records,
        stream: None,
    }
}
