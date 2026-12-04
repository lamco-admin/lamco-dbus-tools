//! `dbusdo policy probe`: A policy file probed on each real daemon, each
//! answer held to the evaluator.

use std::path::PathBuf;

use crate::drive::act::Ctx;
use crate::policy::grammar::Implementation;
use crate::policy::probe::{self, Base, Probe};
use crate::record::Native;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PolicyAsk {
    pub file: PathBuf,
    pub base: Base,
    pub which: Vec<Implementation>,
    pub probes: Vec<Probe>,
}

pub(crate) fn probe(ctx: &mut Ctx, ask: &PolicyAsk, quiet: bool) -> Result<(), String> {
    if ask.probes.is_empty() {
        return Err("`policy probe` needs at least one --probe or --probes file".to_owned());
    }
    let work = crate::drive::relay::socket_dir()?;
    let report = probe::run(&ask.file, ask.base, &ask.which, &ask.probes, &work);
    let _ = std::fs::remove_dir_all(&work);
    let report = report?;
    let mut r = crate::drive::act::DESCRIPTOR.record(
        "policy_probe",
        Native::Map(vec![(
            "report".to_owned(),
            Native::from_json(&serde_json::to_value(&report).unwrap_or_default()),
        )]),
    );
    r.stamps = vec![crate::timing::Stamp::instrument_now("probed")];
    ctx.records.push(r);
    if !quiet {
        print!("{}", probe::text(&report));
    }
    if report.disagree > 0 {
        Err(format!("{} probes disagreed", report.disagree))
    } else {
        Ok(())
    }
}
