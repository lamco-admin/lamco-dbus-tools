//! The health summary: What was examined, what it showed, and the findings.
//! Built only from the facts and the findings, which are built only from
//! records.

use std::fmt::Write;

use serde::Serialize;

use crate::capture::Capture;
use crate::lens::bus::{self, BusFacts};
use crate::lens::findings::{self, Finding, Severity};

/// A capture's summary as a document.
#[derive(Debug, Serialize)]
pub(crate) struct Health {
    pub schema_version: &'static str,
    pub capture_tool: String,
    pub capture_version: String,
    pub bus: Option<String>,
    pub examined: bool,
    pub implementation: String,
    pub version: Option<String>,
    pub well_known_names: usize,
    pub connections: usize,
    pub activatable_names: Option<usize>,
    /// Messages in the capture, when it's a recording.
    pub messages: usize,
    pub problems: usize,
    pub notices: usize,
    pub findings: Vec<Finding>,
}

pub(crate) fn of(capture: &Capture) -> (BusFacts, Health) {
    let facts = bus::read(capture);
    let findings = findings::of(capture, &facts);
    let health = Health {
        schema_version: "v1",
        capture_tool: capture.tool.clone(),
        capture_version: capture.tool_version.clone(),
        bus: facts.target.clone(),
        examined: facts.not_examined.is_none(),
        implementation: facts.implementation.label(),
        version: facts.version.clone(),
        well_known_names: facts.names.len(),
        connections: facts.connections.len(),
        activatable_names: facts.activatable,
        messages: crate::lens::traffic::read(capture).msgs.len(),
        problems: findings
            .iter()
            .filter(|f| f.severity == Severity::Problem)
            .count(),
        notices: findings
            .iter()
            .filter(|f| f.severity == Severity::Notice)
            .count(),
        findings,
    };
    (facts, health)
}

/// The findings, one to a paragraph.
pub(crate) fn findings_text(findings: &[Finding]) -> String {
    if findings.is_empty() {
        return "No findings.\n".to_owned();
    }
    let mut out = String::new();
    for f in findings {
        let kind = if f.severity == Severity::Problem {
            "problem"
        } else {
            "notice"
        };
        let _ = writeln!(out, "{} ({kind}): {}\n    {}", f.id, f.title, f.detail);
        if !f.records.is_empty() {
            let shown: Vec<String> = f.records.iter().take(8).map(ToString::to_string).collect();
            let more = if f.records.len() > 8 {
                format!(" and {} more", f.records.len() - 8)
            } else {
                String::new()
            };
            let _ = writeln!(out, "    Records: {}{more}", shown.join(", "));
        }
    }
    out
}

pub(crate) fn text(facts: &BusFacts, health: &Health) -> String {
    let mut out = String::new();
    let bus = health.bus.as_deref().unwrap_or("not named");
    if let Some(why) = &facts.not_examined {
        let _ = writeln!(out, "Bus ({bus}): Not examined.\n    {why}");
    } else {
        let version = health
            .version
            .as_deref()
            .map(|v| format!(" {v}"))
            .unwrap_or_default();
        let _ = writeln!(out, "Bus ({bus}): {}{version}", health.implementation);
        let _ = writeln!(out, "    {}", facts.basis);
        if let Some(package) = facts.packaged.said() {
            let _ = writeln!(out, "    {package}");
        }
        let _ = writeln!(
            out,
            "Names: {} well-known, {} connections{}",
            health.well_known_names,
            health.connections,
            health
                .activatable_names
                .map(|n| format!(", {n} names that can be started"))
                .unwrap_or_default()
        );
    }
    if let Some(asked) = facts
        .questions_asked
        .filter(|_| facts.not_examined.is_none())
    {
        if facts.service_calls > 0 {
            let _ = writeln!(
                out,
                "Instrument: {asked} questions to the bus itself, and {} to org.a11y.Bus on the session bus to \
                 find this bus. None able to start a service",
                facts.service_calls
            );
        } else {
            let _ = writeln!(
                out,
                "Instrument: {asked} questions, all to the bus itself and none able to start a service"
            );
        }
        match facts.address_from.as_deref() {
            Some("environment") => {
                let _ = writeln!(out, "Address: From AT_SPI_BUS_ADDRESS");
            }
            Some("service") => {
                let _ = writeln!(out, "Address: Asked of org.a11y.Bus on the session bus");
            }
            _ => {}
        }
    }
    if health.messages > 0 {
        let _ = writeln!(
            out,
            "Traffic: {} messages. dbustell timing, pending, names, errors and signals read them",
            health.messages
        );
    }
    let _ = writeln!(
        out,
        "Findings: {} problems, {} notices",
        health.problems, health.notices
    );
    if !health.findings.is_empty() {
        out.push('\n');
        out.push_str(&findings_text(&health.findings));
    }
    out
}
