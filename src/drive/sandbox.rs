//! `dbusdo sandbox probe`: A grant asked of the host's own proxy, in front of
//! a private bus of stand-ins for the real bus's names.

use std::collections::HashMap;
use std::fmt::Write;

use crate::drive::act::Ctx;
use crate::record::Native;
use crate::sandbox::filter::Verdict;
use crate::sandbox::probe::{self, Report};

/// Where the names to mirror come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NamesFrom {
    /// The bus the chain is on.
    Bus,
    /// None: Only the stand-ins a grant's own names need.
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProbeAsk {
    pub names_from: NamesFrom,
    /// The proxy to ask; the one on `PATH` by default.
    pub proxy: std::path::PathBuf,
    /// Connections to stand in for, each owning the names given.
    pub stand_ins: Vec<Vec<String>>,
    /// Run the stand-ins and the proxy on the chain's own bus, which has to
    /// leave the names free: For tests.
    pub on_bus: bool,
    /// Take the grant from an installed Flatpak application's files.
    pub app: Option<String>,
    /// Take the grant from a running Flatpak instance's proxy.
    pub instance: Option<String>,
    pub options: Vec<String>,
}

/// Each well-known name of the chain's bus with its owner. Only questions to
/// the bus.
fn owners_of(ctx: &mut Ctx) -> Result<HashMap<String, String>, String> {
    let (runtime, bus) = ctx.ready()?;
    let conn = bus.connection().clone();
    runtime.block_on(async {
        let proxy = zbus::fdo::DBusProxy::new(&conn)
            .await
            .map_err(|e| e.to_string())?;
        let mut out = HashMap::new();
        for n in proxy.list_names().await.map_err(|e| e.to_string())? {
            if n.starts_with(':') || n.as_str() == "org.freedesktop.DBus" {
                continue;
            }
            if let Ok(owner) = proxy.get_name_owner(n.inner().clone()).await {
                out.insert(n.to_string(), owner.to_string());
            }
        }
        Ok(out)
    })
}

fn verdict_word(v: Option<Verdict>) -> &'static str {
    match v {
        Some(Verdict::Pass) => "passed",
        Some(Verdict::Hide) => "hidden",
        Some(Verdict::Deny) => "denied",
        Some(Verdict::MadeUp) => "made up",
        None => "not in the log",
    }
}

pub(crate) fn text(r: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} with: {}",
        r.proxy_version
            .as_deref()
            .unwrap_or("xdg-dbus-proxy, its version unknown"),
        r.options.join(" ")
    );
    let _ = writeln!(
        out,
        "{} probes, {} names mirrored by stand-ins on a private bus. The proxy's own log gives each decision.",
        r.rows.len(),
        r.names_mirrored
    );
    let agree = r.rows.iter().filter(|x| x.agree).count();
    let _ = writeln!(
        out,
        "\n{agree} of {} calls as the evaluator said:",
        r.rows.len()
    );
    for row in &r.rows {
        let mark = if row.agree { " " } else { "!" };
        let _ = writeln!(
            out,
            "{mark} {:<62} {:<14} answered {}",
            row.label,
            verdict_word(row.observed),
            row.answer
        );
        if !row.agree {
            let _ = writeln!(
                out,
                "    the evaluator said {}{}",
                verdict_word(Some(row.expected.verdict)),
                row.expected
                    .answer
                    .map(|a| format!(", answered {a}"))
                    .unwrap_or_default()
            );
        }
    }
    let same = r.names_expected == r.names_shown;
    let _ = writeln!(
        out,
        "\nNames shown: {} of the bus's{}",
        r.names_shown.len(),
        if same {
            ", as the evaluator said".to_owned()
        } else {
            format!("; the evaluator said {}", r.names_expected.len())
        }
    );
    if !same {
        let _ = writeln!(out, "  shown:    {}", r.names_shown.join(" "));
        let _ = writeln!(out, "  expected: {}", r.names_expected.join(" "));
    }
    let reached = r.broadcasts.iter().filter(|b| b.reached).count();
    let _ = writeln!(
        out,
        "Broadcasts: {reached} of {} reached the client",
        r.broadcasts.len()
    );
    for b in r.broadcasts.iter().filter(|b| b.expected != b.reached) {
        let _ = writeln!(
            out,
            "! {} from {} at {}: {}, the evaluator said {}",
            b.signal,
            b.from,
            b.path,
            if b.reached { "reached" } else { "filtered" },
            if b.expected { "reached" } else { "filtered" }
        );
    }
    let _ = writeln!(out, "\nThe proxy's known flaws, by behavior:");
    for f in &r.flaws {
        let _ = writeln!(out, "  {:<16} {:<10} {}", f.id, f.result, f.what);
    }
    if r.disagree == 0 {
        let _ = writeln!(out, "\nThe evaluator and the proxy agree on every probe.");
    } else {
        let _ = writeln!(
            out,
            "\nThe evaluator and the proxy disagree on {} probes, marked !.",
            r.disagree
        );
    }
    out
}

/// The grant to probe: As given, or from an application's files, or from a
/// running instance's proxy.
fn options_of(ask: &ProbeAsk) -> Result<Vec<String>, String> {
    use crate::sandbox::flatpak::{self, Bus, Reach};
    if let Some(id) = &ask.app {
        let app = flatpak::apps()
            .into_iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| format!("no Flatpak application {id} is installed here"))?;
        return match flatpak::reach(&app, Bus::Session) {
            Reach::Filtered(o) => Ok(o),
            Reach::Whole => Err(format!(
                "{id} is given the whole session bus, so there's no filter to probe"
            )),
            Reach::None => Err(format!("{id} has no session bus")),
        };
    }
    if let Some(id) = &ask.instance {
        let i = crate::sandbox::instance::instances()
            .into_iter()
            .find(|i| &i.id == id)
            .ok_or_else(|| format!("no Flatpak instance {id} is recorded here"))?;
        let p = i
            .proxies
            .iter()
            .find(|p| p.unread.is_none())
            .ok_or_else(|| {
                format!(
                    "instance {id}'s proxy options weren't read: {}",
                    i.proxies
                        .first()
                        .and_then(|p| p.unread.clone())
                        .unwrap_or_else(|| "it has no proxy".to_owned())
                )
            })?;
        let bus = p
            .buses
            .iter()
            .find(|b| b.socket.contains("session-bus-proxy"))
            .ok_or("the proxy has no session bus")?;
        return Ok(bus.options.clone());
    }
    Ok(ask.options.clone())
}

pub(crate) fn probe(ctx: &mut Ctx, ask: &ProbeAsk, quiet: bool) -> Result<(), String> {
    let options = options_of(ask)?;
    let owners = match ask.names_from {
        NamesFrom::Bus => owners_of(ctx)?,
        NamesFrom::None => HashMap::new(),
    };
    let mut groups = probe::groups(&owners);
    for g in &ask.stand_ins {
        for v in &mut groups {
            v.retain(|n| !g.contains(n));
        }
        groups.retain(|v| !v.is_empty());
        groups.push(g.clone());
    }
    // Every name the grant names exactly gets a stand-in, so it can be asked.
    let grant = crate::sandbox::filter::Grant::parse(&options)?;
    for f in &grant.filters {
        if !f.subtree
            && f.name != "org.freedesktop.DBus"
            && !groups.iter().flatten().any(|n| *n == f.name)
        {
            groups.push(vec![f.name.clone()]);
        }
    }
    let work = crate::drive::relay::socket_dir()?;
    let report = if ask.on_bus {
        let crate::transport::bus::Target::Address(a) = &ctx.target else {
            return Err("`--on-bus` needs a bus given by --address".to_owned());
        };
        let socket = std::path::PathBuf::from(
            a.strip_prefix("unix:path=")
                .and_then(|p| p.split(',').next())
                .ok_or("`--on-bus` needs a unix:path= address")?,
        );
        probe::probe(&ask.proxy, &socket, &work, &options, &groups).and_then(|mut r| {
            r.flaws = probe::flaws(&ask.proxy, &socket, &work)?;
            Ok(r)
        })
    } else {
        probe::run(&ask.proxy, &work, &options, &groups)
    };
    let _ = std::fs::remove_dir_all(&work);
    let report = report?;
    let mut r = crate::drive::act::DESCRIPTOR.record(
        "sandbox_probe",
        Native::Map(vec![(
            "report".to_owned(),
            Native::from_json(&serde_json::to_value(&report).unwrap_or_default()),
        )]),
    );
    r.stamps = vec![crate::timing::Stamp::instrument_now("probed")];
    ctx.records.push(r);
    if !quiet {
        print!("{}", text(&report));
    }
    if report.disagree > 0 || report.flaws.iter().any(|f| f.result == "flawed") {
        Err(format!(
            "{} probes disagreed, {} flaws found",
            report.disagree,
            report.flaws.iter().filter(|f| f.result == "flawed").count()
        ))
    } else {
        Ok(())
    }
}
