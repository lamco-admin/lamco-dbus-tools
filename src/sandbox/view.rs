//! `dbussee sandbox list` and `show`: What each sandbox is granted, from
//! files, and each running Flatpak application's proxy and connections.

use std::collections::BTreeSet;
use std::fmt::Write;

use serde::Serialize;

use crate::sandbox::flatpak::{self, App, Bus, Reach};
use crate::sandbox::instance::{self, Instance};
use crate::sandbox::{firejail, snap};
use crate::transport::bus::{Bus as Connection, Target};

/// A running instance's session-bus connections: Those whose process the bus
/// names as the instance's proxy.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Tied {
    pub instance: String,
    pub app: Option<String>,
    pub proxy_pid: u32,
    pub connections: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct Inventory {
    pub flatpak: Vec<App>,
    pub instances: Vec<Instance>,
    pub tied: Vec<Tied>,
    /// Why the connections weren't tied, when they weren't.
    pub tied_not: Option<String>,
    pub snap: Vec<snap::Profile>,
    pub firejail: Vec<firejail::Profile>,
}

/// Each connection of the bus whose process is one of the proxies. A question
/// for each connection, each to the bus itself, with the no-start flag.
async fn tie(target: Target, instances: &[Instance]) -> Result<Vec<Tied>, String> {
    let bus = Connection::connect(target)
        .await
        .map_err(|f| f.to_string())?;
    let names = bus.names().await.map_err(|f| f.to_string())?;
    let me = bus.unique_name();
    let mut by_pid: Vec<(u32, String)> = Vec::new();
    for n in names
        .iter()
        .filter(|n| n.starts_with(':') && Some(n.as_str()) != me.as_deref())
    {
        if let Ok(pid) = bus.pid(n).await {
            by_pid.push((pid, n.clone()));
        }
    }
    let mut out = Vec::new();
    for i in instances {
        for p in &i.proxies {
            let connections: Vec<String> = by_pid
                .iter()
                .filter(|(pid, _)| *pid == p.pid)
                .map(|(_, n)| n.clone())
                .collect();
            out.push(Tied {
                instance: i.id.clone(),
                app: i.app.clone(),
                proxy_pid: p.pid,
                connections,
            });
        }
    }
    Ok(out)
}

pub(crate) fn inventory(target: Option<Target>) -> Inventory {
    let instances = instance::instances();
    let (tied, tied_not) = match target {
        Some(t) if instances.iter().any(|i| !i.proxies.is_empty()) => {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match rt
                .map_err(|e| e.to_string())
                .and_then(|rt| rt.block_on(tie(t, &instances)))
            {
                Ok(t) => (t, None),
                Err(why) => (Vec::new(), Some(why)),
            }
        }
        Some(_) => (Vec::new(), None),
        None => (Vec::new(), Some("asked not to ask the bus".to_owned())),
    };
    Inventory {
        flatpak: flatpak::apps(),
        instances,
        tied,
        tied_not,
        snap: snap::profiles(std::path::Path::new(snap::PROFILES)),
        firejail: firejail::profiles(),
    }
}

fn reach_word(r: &Reach) -> String {
    match r {
        Reach::Whole => "the whole bus".to_owned(),
        Reach::None => "none".to_owned(),
        Reach::Filtered(a) => format!("filtered, {} options", a.len()),
    }
}

pub(crate) fn list_text(inv: &Inventory) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Flatpak: {} applications", inv.flatpak.len());
    for a in &inv.flatpak {
        let _ = writeln!(
            out,
            "  {:<44} {:<7} session: {:<22} system: {}",
            a.id,
            a.installation,
            reach_word(&flatpak::reach(a, Bus::Session)),
            reach_word(&flatpak::reach(a, Bus::System))
        );
    }
    let running: Vec<&Instance> = inv.instances.iter().filter(|i| i.running).collect();
    let _ = writeln!(out, "Running: {} instances", running.len());
    for i in running {
        let conns: Vec<String> = inv
            .tied
            .iter()
            .filter(|t| t.instance == i.id)
            .flat_map(|t| t.connections.clone())
            .collect();
        let _ = writeln!(
            out,
            "  {:<12} {:<44} proxy {}  connections {}",
            i.id,
            i.app.as_deref().unwrap_or("?"),
            i.proxies
                .iter()
                .map(|p| p.pid.to_string())
                .collect::<Vec<_>>()
                .join(","),
            if conns.is_empty() {
                "-".to_owned()
            } else {
                conns.join(" ")
            }
        );
    }
    if let Some(why) = &inv.tied_not {
        let _ = writeln!(out, "  Connections not tied: {why}");
    }
    let with_rules = inv.snap.iter().filter(|p| !p.rules.is_empty()).count();
    let _ = writeln!(
        out,
        "Snap: {} profiles, {with_rules} with D-Bus rules",
        inv.snap.len()
    );
    let count = |f: fn(&firejail::Mode) -> bool| inv.firejail.iter().filter(|p| f(&p.user)).count();
    let _ = writeln!(
        out,
        "Firejail: {} profiles; the session bus filtered in {}, closed in {}, left whole in {}",
        inv.firejail.len(),
        count(|m| matches!(m, firejail::Mode::Filter(_))),
        count(|m| matches!(m, firejail::Mode::None)),
        count(|m| matches!(m, firejail::Mode::Unfiltered))
    );
    out
}

/// The live options set against the computed ones, as sets: Flatpak writes
/// the names in its hash table's order.
pub(crate) fn same_options(a: &[String], b: &[String]) -> bool {
    a.iter().collect::<BTreeSet<_>>() == b.iter().collect::<BTreeSet<_>>()
}

/// A Flatpak application's running instances: Each proxy's live options
/// set against the files, and its connections.
fn show_running(inv: &Inventory, a: &App, name: &str) -> String {
    let mut out = String::new();
    for i in inv
        .instances
        .iter()
        .filter(|i| i.app.as_deref() == Some(name) && i.running)
    {
        let _ = writeln!(
            out,
            "\nRunning: instance {}, application pid {}",
            i.id,
            i.child_pid.map_or("?".to_owned(), |p| p.to_string())
        );
        for p in &i.proxies {
            if let Some(why) = &p.unread {
                let _ = writeln!(out, "  proxy {}: Its options weren't read: {why}", p.pid);
            }
            for (n, b) in p.buses.iter().enumerate() {
                let computed = match (
                    n,
                    flatpak::reach(a, Bus::Session),
                    flatpak::reach(a, Bus::System),
                ) {
                    (_, Reach::Filtered(s), _) if b.socket.contains("session-bus-proxy") => Some(s),
                    (_, _, Reach::Filtered(s)) if b.socket.contains("system-bus-proxy") => Some(s),
                    _ => None,
                };
                let verdict = match &computed {
                    Some(c) if same_options(c, &b.options) => {
                        "the same as read from the files".to_owned()
                    }
                    Some(c) => {
                        format!("not as read from the files, which give {}", c.join(" "))
                    }
                    None => "a bus the files' reading doesn't cover".to_owned(),
                };
                let _ = writeln!(
                    out,
                    "  proxy {} for {}: {}: {}",
                    p.pid,
                    b.address,
                    b.options.join(" "),
                    verdict
                );
            }
            for t in inv.tied.iter().filter(|t| t.proxy_pid == p.pid) {
                let _ = writeln!(
                    out,
                    "  its connections on the session bus: {}",
                    if t.connections.is_empty() {
                        "none now".to_owned()
                    } else {
                        t.connections.join(" ")
                    }
                );
            }
        }
    }
    out
}

/// One Flatpak application in full.
fn show_flatpak(inv: &Inventory, a: &App, name: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} ({}, {}/{}), runtime {}",
        a.id,
        a.installation,
        a.arch,
        a.branch,
        a.runtime.as_deref().unwrap_or("none")
    );
    let _ = writeln!(out, "\nLayers, merged in this order:");
    for l in &a.layers {
        let bus_parts = !l.context.session.is_empty()
            || !l.context.system.is_empty()
            || l.context.sockets.keys().any(|s| s.ends_with("-bus"));
        let _ = writeln!(
            out,
            "  {:<24} {}{}",
            l.source,
            l.path.display(),
            if bus_parts {
                ""
            } else {
                "  (nothing about the buses)"
            }
        );
        for (n, v) in &l.context.session {
            let _ = writeln!(out, "      session  {n}={v}");
        }
        for (n, v) in &l.context.system {
            let _ = writeln!(out, "      system   {n}={v}");
        }
        for (s, on) in l
            .context
            .sockets
            .iter()
            .filter(|(s, _)| s.ends_with("-bus"))
        {
            let _ = writeln!(out, "      socket   {}{s}", if *on { "" } else { "!" });
        }
    }
    for (label, bus) in [("session", Bus::Session), ("system", Bus::System)] {
        match flatpak::reach(a, bus) {
            Reach::Whole => {
                let _ = writeln!(
                    out,
                    "\nThe {label} bus: The real socket, unfiltered: Everything this user may do."
                );
            }
            Reach::None => {
                let _ = writeln!(out, "\nThe {label} bus: None.");
            }
            Reach::Filtered(args) => {
                let _ = writeln!(
                    out,
                    "\nThe {label} bus, through the proxy with:\n  {}",
                    args.join("\n  ")
                );
            }
        }
    }
    match flatpak::flatpak_says(a) {
        Some(Ok(c)) if flatpak::same_on_the_buses(&c, &a.effective) => {
            let _ = writeln!(
                out,
                "\nFlatpak's own reading (flatpak info --show-permissions) is the same on the buses."
            );
        }
        Some(Ok(c)) => {
            let _ = writeln!(
                out,
                "\nFlatpak's own reading differs on the buses:\n  flatpak: {c:?}\n  here:    {:?}",
                a.effective
            );
        }
        Some(Err(why)) => {
            let _ = writeln!(out, "\nflatpak info failed: {why}");
        }
        None => {
            let _ = writeln!(
                out,
                "\nFlatpak isn't installed here, so its own reading wasn't asked."
            );
        }
    }
    out.push_str(&show_running(inv, a, name));

    out
}

/// Whether the profile `label`, `snap.NAME.APP` or `snap.NAME.hook.HOOK`,
/// is `name`'s: The profile itself by its label, or every profile of the
/// snap by the snap's name.
pub(crate) fn is_of_snap(label: &str, name: &str) -> bool {
    label == name
        || label
            .strip_prefix("snap.")
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| rest.starts_with('.'))
}

/// The Snap profiles `name` asks for, by a profile's label or a snap's name.
pub(crate) fn snap_profiles_of<'a>(
    inv: &'a Inventory,
    name: &str,
) -> Vec<&'a crate::sandbox::snap::Profile> {
    inv.snap
        .iter()
        .filter(|p| is_of_snap(&p.label, name))
        .collect()
}

pub(crate) fn show_text(inv: &Inventory, name: &str) -> Option<String> {
    let mut out = String::new();
    if let Some(a) = inv.flatpak.iter().find(|a| a.id == name) {
        return Some(show_flatpak(inv, a, name));
    }
    let snaps = snap_profiles_of(inv, name);
    if !snaps.is_empty() {
        for p in snaps {
            let _ = writeln!(
                out,
                "{} ({}), {} D-Bus rules:",
                p.label,
                p.path.display(),
                p.rules.len()
            );
            for r in &p.rules {
                let _ = writeln!(out, "  {}", r.text);
            }
        }
        return Some(out);
    }
    if let Some(p) = inv.firejail.iter().find(|p| p.name == name) {
        let _ = writeln!(
            out,
            "{} ({}), with {} files read",
            p.name,
            p.path.display(),
            p.read.len()
        );
        for (label, m) in [("session", &p.user), ("system", &p.system)] {
            let words = match m {
                firejail::Mode::Unfiltered => "the real socket, unfiltered".to_owned(),
                firejail::Mode::None => "none".to_owned(),
                firejail::Mode::Filter(a) => format!("through the proxy with {}", a.join(" ")),
            };
            let _ = writeln!(out, "  The {label} bus: {words}");
        }
        return Some(out);
    }
    None
}

use crate::layer::Layer;
use crate::mechanism::Descriptor;
use crate::record::{Native, Record};

pub(crate) const GRANTS: Descriptor = Descriptor {
    id: "sandbox-grants",
    prefix: "sandbox.grants",
    layer: Layer::Files,
    transport: "host",
};

pub(crate) const INSTANCES: Descriptor = Descriptor {
    id: "sandbox-instances",
    prefix: "sandbox.instances",
    layer: Layer::AskBus,
    transport: "host",
};

fn strs(v: &[String]) -> Native {
    Native::List(v.iter().cloned().map(Native::Str).collect())
}

fn reach_fields(prefix: &str, r: &Reach) -> Vec<(String, Native)> {
    let (word, options) = match r {
        Reach::Whole => ("whole", Native::Null),
        Reach::None => ("none", Native::Null),
        Reach::Filtered(a) => ("filtered", strs(a)),
    };
    vec![
        (format!("{prefix}_reach"), Native::Str(word.to_owned())),
        (format!("{prefix}_options"), options),
    ]
}

fn escapes_native(e: &[crate::sandbox::exposure::Escape]) -> Native {
    Native::List(
        e.iter()
            .map(|x| {
                Native::Map(vec![
                    ("granted".to_owned(), Native::Str(x.granted.clone())),
                    ("level".to_owned(), Native::Str(x.level.clone())),
                    ("reaches".to_owned(), Native::Str(x.reaches.clone())),
                    ("lets".to_owned(), Native::Str(x.lets.clone())),
                ])
            })
            .collect(),
    )
}

/// The escapes of an application: The two sockets, and the names of both
/// policies.
pub(crate) fn escapes_of(a: &App) -> Vec<crate::sandbox::exposure::Escape> {
    use crate::sandbox::exposure::{Escape, escapes};
    let mut out = Vec::new();
    for (socket, what) in [
        ("session-bus", "the whole session bus, as this user"),
        ("system-bus", "the whole system bus, as this user"),
    ] {
        if a.effective.socket(socket) {
            out.push(Escape {
                granted: format!("--socket={socket}"),
                level: "socket".to_owned(),
                reaches: socket.to_owned(),
                lets: what.to_owned(),
            });
        }
    }
    out.extend(escapes(a.effective.session.iter()));
    out.extend(escapes(a.effective.system.iter()));
    out
}

/// The inventory as records: One for each grant, one for each instance.
fn app_record(a: &App) -> Record {
    let mut f = vec![
        ("id".to_owned(), Native::Str(a.id.clone())),
        (
            "installation".to_owned(),
            Native::Str(a.installation.clone()),
        ),
        (
            "layers".to_owned(),
            Native::List(
                a.layers
                    .iter()
                    .map(|l| Native::Str(format!("{}: {}", l.source, l.path.display())))
                    .collect(),
            ),
        ),
        ("escapes".to_owned(), escapes_native(&escapes_of(a))),
    ];
    f.extend(reach_fields("session", &flatpak::reach(a, Bus::Session)));
    f.extend(reach_fields("system", &flatpak::reach(a, Bus::System)));
    f.push((
        "reading".to_owned(),
        Native::from_json(&serde_json::to_value(a).unwrap_or_default()),
    ));
    GRANTS.record("flatpak_app", Native::Map(f))
}

fn instance_record(inv: &Inventory, i: &Instance) -> Record {
    let app = inv.flatpak.iter().find(|a| Some(&a.id) == i.app.as_ref());
    let computed = app.map(|a| flatpak::reach(a, Bus::Session));
    let live: Option<&Vec<String>> = i
        .proxies
        .iter()
        .flat_map(|p| &p.buses)
        .find(|b| b.socket.contains("session-bus-proxy"))
        .map(|b| &b.options);
    let same = match (&computed, live) {
        (Some(Reach::Filtered(c)), Some(l)) => Native::Bool(same_options(c, l)),
        _ => Native::Null,
    };
    let tied: Vec<String> = inv
        .tied
        .iter()
        .filter(|t| t.instance == i.id)
        .flat_map(|t| t.connections.clone())
        .collect();
    INSTANCES.record(
        "flatpak_instance",
        Native::Map(vec![
            ("id".to_owned(), Native::Str(i.id.clone())),
            (
                "app".to_owned(),
                i.app.clone().map_or(Native::Null, Native::Str),
            ),
            ("running".to_owned(), Native::Bool(i.running)),
            (
                "child_pid".to_owned(),
                i.child_pid
                    .map_or(Native::Null, |p| Native::U64(u64::from(p))),
            ),
            (
                "proxy_pids".to_owned(),
                Native::List(
                    i.proxies
                        .iter()
                        .map(|p| Native::U64(u64::from(p.pid)))
                        .collect(),
                ),
            ),
            (
                "session_options_live".to_owned(),
                live.map_or(Native::Null, |l| strs(l)),
            ),
            (
                "session_options_files".to_owned(),
                match &computed {
                    Some(Reach::Filtered(c)) => strs(c),
                    _ => Native::Null,
                },
            ),
            ("same_as_files".to_owned(), same),
            (
                "unread".to_owned(),
                Native::List(
                    i.proxies
                        .iter()
                        .filter_map(|p| p.unread.clone())
                        .map(Native::Str)
                        .collect(),
                ),
            ),
            ("connections".to_owned(), strs(&tied)),
        ]),
    )
}

pub(crate) fn records(inv: &Inventory) -> Vec<Record> {
    let mut out = Vec::new();
    for a in &inv.flatpak {
        out.push(app_record(a));
    }
    for p in &inv.snap {
        out.push(GRANTS.record(
            "snap_profile",
            Native::Map(vec![
                    ("label".to_owned(), Native::Str(p.label.clone())),
                    (
                        "rules".to_owned(),
                        Native::List(
                            p.rules
                                .iter()
                                .map(|r| Native::Str(r.text.clone()))
                                .collect(),
                        ),
                    ),
                ]),
        ));
    }
    for p in &inv.firejail {
        let mode = |m: &firejail::Mode| match m {
            firejail::Mode::Unfiltered => (Native::Str("whole".to_owned()), Native::Null),
            firejail::Mode::None => (Native::Str("none".to_owned()), Native::Null),
            firejail::Mode::Filter(a) => (Native::Str("filtered".to_owned()), strs(a)),
        };
        let (ur, uo) = mode(&p.user);
        let (sr, so) = mode(&p.system);
        out.push(GRANTS.record(
            "firejail_profile",
            Native::Map(vec![
                ("name".to_owned(), Native::Str(p.name.clone())),
                ("session_reach".to_owned(), ur),
                ("session_options".to_owned(), uo),
                ("system_reach".to_owned(), sr),
                ("system_options".to_owned(), so),
            ]),
        ));
    }
    for i in &inv.instances {
        out.push(instance_record(inv, i));
    }
    out
}

/// Writes the inventory as a capture.
pub(crate) fn write(
    path: &std::path::Path,
    inv: &Inventory,
    started: crate::timing::Stamp,
) -> anyhow::Result<()> {
    use crate::capture::{CAPTURE_SCHEMA_VERSION, Capture, InstrumentCost, OutcomeStatus};
    let records = records(inv);
    let grants = records
        .iter()
        .filter(|r| r.mechanism_id == GRANTS.id)
        .count();
    let instances = records.len() - grants;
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
        dissectors: vec![
            GRANTS.outcome(OutcomeStatus::Ran, grants, Some(format!(
                "{} Flatpak applications, {} Snap profiles, {} Firejail profiles, read from their files.",
                inv.flatpak.len(), inv.snap.len(), inv.firejail.len()
            )), started.clone()),
            INSTANCES.outcome(OutcomeStatus::Ran, instances, Some(match &inv.tied_not {
                Some(why) => format!("{instances} Flatpak instances; their connections weren't tied: {why}."),
                None => format!("{instances} Flatpak instances, each proxy's connections found by asking the bus for each connection's process."),
            }), started),
        ],
        records,
        stream: None,
    };
    let file = std::fs::File::create(path)?;
    let mut w = std::io::BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, &capture)?;
    std::io::Write::write_all(&mut w, b"\n")?;
    Ok(())
}

/// What a program sees from where it runs: Meant to be run inside a sandbox.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Inside {
    pub environment: Vec<(String, Option<String>)>,
    /// `/.flatpak-info`'s application and instance, when there is one.
    pub flatpak_app: Option<String>,
    pub flatpak_instance: Option<String>,
    /// The bus's id, when it answered: That a bus is there at all.
    pub bus_id: Option<String>,
    pub fault: Option<String>,
    /// The well-known names it's shown.
    pub names: Vec<String>,
    /// The bus answered but wouldn't list its names: A Snap's profile
    /// allows no `ListNames`. Why, as the bus said.
    pub names_refused: Option<String>,
    /// The security label this process runs under, `snap.NAME.APP` for a
    /// Snap application, from `/proc/self/attr/current`.
    pub security_label: Option<String>,
    /// Of the names that amount to leaving a sandbox, those it's shown.
    pub escapes_shown: Vec<String>,
}

pub(crate) fn inside(target: Target) -> Inside {
    let environment = [
        "DBUS_SESSION_BUS_ADDRESS",
        "DBUS_SYSTEM_BUS_ADDRESS",
        "AT_SPI_BUS_ADDRESS",
        "container",
        "FLATPAK_ID",
        "SNAP_INSTANCE_NAME",
    ]
    .into_iter()
    .map(|k| (k.to_owned(), std::env::var(k).ok()))
    .collect();
    let info = crate::sandbox::keyfile::KeyFile::read(std::path::Path::new("/.flatpak-info"));
    let mut me = Inside {
        environment,
        flatpak_app: info
            .as_ref()
            .and_then(|k| k.get("Application", "name").map(str::to_owned)),
        flatpak_instance: info
            .as_ref()
            .and_then(|k| k.get("Instance", "instance-id").map(str::to_owned)),
        bus_id: None,
        fault: None,
        names: Vec::new(),
        names_refused: None,
        // A kernel that stacks security modules gives AppArmor's label in
        // its own file; an older one in the shared one.
        security_label: [
            "/proc/self/attr/apparmor/current",
            "/proc/self/attr/current",
        ]
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .map(|l| l.trim_end_matches(['\0', '\n']).to_owned())
        .find(|l| !l.is_empty() && l != "unconfined"),
        escapes_shown: Vec::new(),
    };
    let asked = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
        .and_then(|rt| {
            rt.block_on(async {
                let bus = Connection::connect(target)
                    .await
                    .map_err(|f| f.to_string())?;
                let id = bus.id().await.map_err(|f| f.to_string())?;
                // A sandbox may answer the one and refuse the other.
                let names = bus.names().await.map_err(|f| f.to_string());
                Ok::<_, String>((id, names))
            })
        });
    match asked {
        Ok((id, Err(why))) => {
            me.bus_id = Some(id);
            me.names_refused = Some(why);
        }
        Ok((id, Ok(names))) => {
            me.bus_id = Some(id);
            me.names = names.into_iter().filter(|n| !n.starts_with(':')).collect();
            me.names.sort();
            me.escapes_shown = crate::sandbox::exposure::ESCAPES
                .iter()
                .filter(|(n, _)| {
                    me.names
                        .iter()
                        .any(|v| v == n || (*n == "org.gtk.vfs" && v.starts_with("org.gtk.vfs")))
                })
                .map(|(n, _)| (*n).to_owned())
                .collect();
        }
        Err(why) => me.fault = Some(why),
    }
    me
}

pub(crate) fn inside_text(i: &Inside) -> String {
    let mut out = String::new();
    match (&i.flatpak_app, &i.flatpak_instance) {
        (Some(a), inst) => {
            let _ = writeln!(
                out,
                "Inside Flatpak: {a}, instance {}",
                inst.as_deref().unwrap_or("?")
            );
        }
        (None, _) => {
            let _ = writeln!(
                out,
                "No /.flatpak-info here: Not inside Flatpak, or it isn't mounted."
            );
        }
    }
    if let Some(label) = &i.security_label {
        let _ = writeln!(out, "Running under the security label {label}");
    }
    for (k, v) in &i.environment {
        let _ = writeln!(out, "  {k}={}", v.as_deref().unwrap_or("(unset)"));
    }
    match (&i.bus_id, &i.fault) {
        (Some(id), _) if i.names_refused.is_some() => {
            let _ = writeln!(
                out,
                "The bus answered, id {id}, and wouldn't list its names: {}",
                i.names_refused.as_deref().unwrap_or_default()
            );
            let in_a_snap = i
                .security_label
                .as_deref()
                .is_some_and(|l| l.starts_with("snap."))
                || i.environment
                    .iter()
                    .any(|(k, v)| k == "SNAP_INSTANCE_NAME" && v.is_some());
            if in_a_snap {
                let _ = writeln!(
                    out,
                    "A Snap's profile allows no ListNames; what it may reach is in its profile, `dbussee sandbox show` outside."
                );
            }
        }
        (Some(id), _) => {
            let _ = writeln!(
                out,
                "The bus answered, id {id}. It shows {} well-known names:",
                i.names.len()
            );
            for n in &i.names {
                let _ = writeln!(out, "  {n}");
            }
            if i.escapes_shown.is_empty() {
                let _ = writeln!(
                    out,
                    "None of the names that amount to leaving a sandbox is shown."
                );
            } else {
                let _ = writeln!(
                    out,
                    "Shown, and amounting to leaving a sandbox: {}",
                    i.escapes_shown.join(", ")
                );
            }
        }
        (None, Some(why)) => {
            let _ = writeln!(out, "No bus answered: {why}");
        }
        (None, None) => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::is_of_snap;

    #[test]
    fn a_snap_is_asked_for_by_its_name_or_one_profile_s_label() {
        assert!(is_of_snap("snap.firefox.firefox", "firefox"));
        assert!(is_of_snap("snap.firefox.hook.install", "firefox"));
        assert!(is_of_snap(
            "snap.firefox.geckodriver",
            "snap.firefox.geckodriver"
        ));
        assert!(!is_of_snap(
            "snap.firefox.geckodriver",
            "snap.firefox.firefox"
        ));
        assert!(!is_of_snap("snap.firefox-beta.firefox", "firefox"));
        assert!(!is_of_snap("snap-update-ns.firefox", "firefox"));
    }
}
