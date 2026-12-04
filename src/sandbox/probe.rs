//! `dbusdo sandbox probe`: The host's own xdg-dbus-proxy, started with a
//! grant in front of a private bus of stand-ins, asked by probes, and held to
//! the evaluator.
//!
//! The proxy runs with `--log`, which names each message the client sent by
//! its serial and marks what the filter did with it. That is the real
//! filter's decision, read directly, so a probe never has to guess it from an
//! error name: A name that's granted but has no owner and a hidden name both
//! answer `ServiceUnknown`.

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::sandbox::filter::{BUS, Call, Decision, Evaluator, Grant, Kinds, Level, Verdict};
use crate::sandbox::mirror::{PrivateBus, StandIn};
use crate::transport::rawbus::{self, RawBus};

const WAIT: Duration = Duration::from_secs(5);
/// The flag a call carries to forbid starting a service.
const NO_AUTO_START: u8 = 2;
const PROBE_IFACE: &str = "io.lamco.DbusTools.Probe";

/// The host's proxy, running.
pub(crate) struct ProxyRun {
    child: Child,
    ready: std::io::PipeReader,
    /// The log, read as it's written: A pipe left unread fills after about
    /// 64 KiB, and the proxy then stops at its next log line, everything else
    /// with it.
    log: std::thread::JoinHandle<String>,
    pub socket: PathBuf,
}

/// Starts `xdg-dbus-proxy ADDRESS SOCKET --fd=0 --log OPTIONS...`. The
/// proxy writes a byte to its `--fd` once it listens, and ends when that
/// descriptor's far end closes, which also writes out its log.
pub(crate) fn start_proxy(
    program: &Path,
    address: &str,
    socket: &Path,
    options: &[String],
) -> Result<ProxyRun, String> {
    let (mut ready, write) = std::io::pipe().map_err(|e| e.to_string())?;
    let child = Command::new(program)
        .arg(address)
        .arg(socket)
        .arg("--fd=0")
        .arg("--log")
        .args(options)
        .stdin(write)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("starting xdg-dbus-proxy: {e}"))?;
    let mut child = child;
    let mut stdout = child.stdout.take().ok_or("the proxy's log wasn't piped")?;
    let log = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let mut byte = [0_u8; 1];
    if let Ok(1) = ready.read(&mut byte) {
        Ok(ProxyRun {
            child,
            ready,
            log,
            socket: socket.to_owned(),
        })
    } else {
        {
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            Err(format!(
                "xdg-dbus-proxy didn't start: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }
}

impl ProxyRun {
    /// Ends the proxy and gives its log.
    pub(crate) fn stop(self) -> String {
        drop(self.ready);
        let mut child = self.child;
        let deadline = Instant::now() + WAIT;
        while child.try_wait().ok().flatten().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
        self.log.join().unwrap_or_default()
    }
}

/// Whether the proxy renumbers the client's messages: Before 0.1.6, each
/// message it made up itself took the next serial, and every later client
/// message went to the bus, and into the log, that many higher.
pub(crate) fn renumbers_serials(version: Option<&str>) -> bool {
    let Some(numbers) = version.and_then(|v| v.split_whitespace().last()) else {
        return false;
    };
    let parts: Vec<u32> = numbers.split('.').map_while(|p| p.parse().ok()).collect();
    parts.len() >= 3 && parts.as_slice() < [0, 1, 6].as_slice()
}

/// The filter's decision on each message the client sent, by the client's
/// serial, from the proxy's log: A `C<serial>: -> ...` line, then a marker
/// when the message wasn't passed on. With `renumbers`, a proxy before
/// 0.1.6: Each `fake` line is a message it made up, and the serials logged
/// after it are one higher than the client's.
pub(crate) fn decisions(log: &str, renumbers: bool) -> HashMap<u32, Verdict> {
    let mut out = HashMap::new();
    let mut current: Option<u32> = None;
    let mut made_up: u32 = 0;
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix('C')
            && let Some((n, what)) = rest.split_once(": -> ")
        {
            if what.contains(" fake ") {
                made_up += 1;
                current = None;
                continue;
            }
            current = n.parse::<u32>().ok().map(|n| {
                if renumbers {
                    n.saturating_sub(made_up)
                } else {
                    n
                }
            });
            if let Some(s) = current {
                out.insert(s, Verdict::Pass);
            }
            continue;
        }
        let Some(s) = current else { continue };
        if line.starts_with("*HIDDEN*") {
            out.insert(s, Verdict::Hide);
        } else if line.starts_with("*DENIED*") {
            out.insert(s, Verdict::Deny);
        } else if line.starts_with("Filtering message due to arg0") {
            out.insert(s, Verdict::MadeUp);
        }
    }
    out
}

/// The version the proxy prints, which doesn't say which fixes it carries.
pub(crate) fn proxy_version(program: &Path) -> Option<String> {
    let out = Command::new(program).arg("--version").output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned()).filter(|v| !v.is_empty())
}

/// One probe's result.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Row {
    pub label: String,
    pub expected: Decision,
    /// What the proxy's log says it did; `None` when the log didn't name the
    /// message.
    pub observed: Option<Verdict>,
    /// What the client was answered: `reply`, an error name, `true` or
    /// `false`.
    pub answer: String,
    pub agree: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Broadcast {
    pub from: String,
    pub path: String,
    pub signal: String,
    pub expected: bool,
    pub reached: bool,
}

/// A behavior probe for one of the proxy's known flaws.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Flaw {
    pub id: &'static str,
    pub what: &'static str,
    /// `fixed`, `flawed`, or `not_known` with why.
    pub result: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Report {
    pub proxy_version: Option<String>,
    pub options: Vec<String>,
    pub names_mirrored: usize,
    pub rows: Vec<Row>,
    pub names_expected: Vec<String>,
    pub names_shown: Vec<String>,
    pub broadcasts: Vec<Broadcast>,
    pub disagree: usize,
    pub flaws: Vec<Flaw>,
}

/// The connections of a real bus as stand-ins see them: Each unique name
/// with the well-known names it owns.
pub(crate) fn groups(owners: &HashMap<String, String>) -> Vec<Vec<String>> {
    let mut by: HashMap<&str, Vec<String>> = HashMap::new();
    for (name, owner) in owners {
        if name != BUS && !name.starts_with(':') {
            by.entry(owner.as_str()).or_default().push(name.clone());
        }
    }
    let mut out: Vec<Vec<String>> = by
        .into_values()
        .map(|mut v| {
            v.sort();
            v
        })
        .collect();
    out.sort();
    out
}

fn plain(destination: &str, path: &str, interface: &str, member: &str) -> Call {
    Call {
        destination: Some(destination.to_owned()),
        path: path.to_owned(),
        interface: Some(interface.to_owned()),
        member: member.to_owned(),
        arg0: None,
        no_auto_start: true,
        no_reply: false,
    }
}

fn to_bus(member: &str, arg0: Option<&str>) -> Call {
    Call {
        destination: Some(BUS.to_owned()),
        path: "/org/freedesktop/DBus".to_owned(),
        interface: Some(BUS.to_owned()),
        member: member.to_owned(),
        arg0: arg0.map(str::to_owned),
        no_auto_start: false,
        no_reply: false,
    }
}

/// The calls a grant is probed with, on a bus where `owners` own the names.
/// None of them can start a service: Calls to services carry the flag that
/// forbids it, and every name is already owned by a stand-in.
pub(crate) fn calls_for(grant: &Grant, owners: &HashMap<String, String>) -> Vec<(String, Call)> {
    let mut out = Vec::new();
    let mut names: Vec<&String> = owners
        .keys()
        .filter(|n| !n.starts_with(':') && *n != BUS)
        .collect();
    names.sort();
    for n in &names {
        out.push((
            format!("Ping {n}"),
            plain(n, "/", "org.freedesktop.DBus.Peer", "Ping"),
        ));
    }
    let mut uniques: Vec<&String> = owners
        .values()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    uniques.retain(|u| u.starts_with(':'));
    for u in &uniques {
        out.push((
            format!("Ping {u}"),
            plain(u, "/", "org.freedesktop.DBus.Peer", "Ping"),
        ));
    }
    out.push((
        "Ping a unique name nobody has".to_owned(),
        plain(":1.999999", "/", "org.freedesktop.DBus.Peer", "Ping"),
    ));
    for f in grant
        .filters
        .iter()
        .filter(|f| f.kinds == Kinds::Call && !f.subtree && owners.contains_key(&f.name))
    {
        let path = f.path.clone().unwrap_or_else(|| "/".to_owned());
        let iface = f
            .interface
            .clone()
            .unwrap_or_else(|| PROBE_IFACE.to_owned());
        let member = f.member.clone().unwrap_or_else(|| "Any".to_owned());
        out.push((
            format!("{} {iface}.{member} at {path}, as its rule says", f.name),
            plain(&f.name, &path, &iface, &member),
        ));
        out.push((
            format!("{} {iface}.NotInTheRule at {path}", f.name),
            plain(&f.name, &path, &iface, "NotInTheRule"),
        ));
        let other = if f.path.is_some() {
            "/io/lamco/elsewhere"
        } else {
            "/"
        };
        out.push((
            format!("{} {iface}.{member} at {other}", f.name),
            plain(&f.name, other, &iface, &member),
        ));
    }
    out.extend(calls_to_the_bus(grant, &names));
    out
}

/// The calls to the bus itself: Each name asked about, names requested and
/// started, the match rules, and the bus's other methods.
fn calls_to_the_bus(grant: &Grant, names: &[&String]) -> Vec<(String, Call)> {
    let mut out = Vec::new();
    let mut asked: BTreeSet<String> = names.iter().map(|n| (*n).clone()).collect();
    for f in &grant.filters {
        if f.name != BUS && !f.name.is_empty() {
            asked.insert(f.name.clone());
        }
    }
    asked.insert("io.lamco.DbusTools.Probe.NotGranted".to_owned());
    for n in &asked {
        for m in ["NameHasOwner", "GetNameOwner", "GetConnectionUnixProcessID"] {
            out.push((format!("{m} {n}"), to_bus(m, Some(n))));
        }
    }
    for f in grant
        .filters
        .iter()
        .filter(|f| f.level == Level::Own && !f.subtree)
    {
        out.push((
            format!("RequestName {}", f.name),
            to_bus("RequestName", Some(&f.name)),
        ));
    }
    out.push((
        "RequestName a name not granted".to_owned(),
        to_bus("RequestName", Some("io.lamco.DbusTools.Probe.NotGranted")),
    ));
    for f in grant
        .filters
        .iter()
        .filter(|f| f.level == Level::Talk && !f.subtree && f.kinds == Kinds::All && f.name != BUS)
    {
        out.push((
            format!("StartServiceByName {}", f.name),
            to_bus("StartServiceByName", Some(&f.name)),
        ));
    }
    out.push((
        "StartServiceByName a name not granted".to_owned(),
        to_bus(
            "StartServiceByName",
            Some("io.lamco.DbusTools.Probe.NotGranted"),
        ),
    ));
    for (label, rule) in [
        (
            "AddMatch for signals",
            "type='signal',interface='io.lamco.DbusTools.Probe.None'",
        ),
        ("AddMatch eavesdrop=true", "type='signal',eavesdrop=true"),
        (
            "AddMatch eavesdrop = 'true', with a space",
            "type='signal',eavesdrop = 'true'",
        ),
    ] {
        out.push((label.to_owned(), to_bus("AddMatch", Some(rule))));
    }
    out.push(("GetId".to_owned(), to_bus("GetId", None)));
    out.push((
        "UpdateActivationEnvironment, empty".to_owned(),
        to_bus("UpdateActivationEnvironment", None),
    ));
    out.push((
        "A bus method that doesn't exist".to_owned(),
        to_bus("NoSuchMethod", None),
    ));
    let mut ping = to_bus("Ping", None);
    ping.interface = Some("org.freedesktop.DBus.Peer".to_owned());
    out.push(("Ping the bus".to_owned(), ping));
    let mut intro = to_bus("Introspect", None);
    intro.interface = Some("org.freedesktop.DBus.Introspectable".to_owned());
    out.push(("Introspect the bus".to_owned(), intro));
    out
}

/// The bytes of one probe's call, with its body: A string argument when it
/// has one, the empty forms the two bus methods without one take.
fn bytes_of(bus: &mut RawBus, c: &Call) -> Result<Vec<u8>, String> {
    let d = c.destination.as_deref();
    let i = c.interface.as_deref();
    let bytes = match (c.member.as_str(), &c.arg0) {
        ("UpdateActivationEnvironment", _) => bus.method_call(
            d,
            &c.path,
            i,
            &c.member,
            &(HashMap::<String, String>::new(),),
        )?,
        ("RequestName", Some(a)) => {
            bus.method_call(d, &c.path, i, &c.member, &(a.as_str(), 4_u32))?
        }
        ("StartServiceByName", Some(a)) => {
            bus.method_call(d, &c.path, i, &c.member, &(a.as_str(), 0_u32))?
        }
        (_, Some(a)) => bus.method_call(d, &c.path, i, &c.member, &(a.as_str(),))?,
        (_, None) => bus.method_call(d, &c.path, i, &c.member, &())?,
    };
    if c.no_auto_start {
        RawBus::with_flags(&bytes, NO_AUTO_START)
    } else {
        Ok(bytes)
    }
}

fn answer_of(got: &rawbus::Got, member: &str) -> String {
    if let Some(e) = got.error_name() {
        return e.to_owned();
    }
    if member == "NameHasOwner"
        && let Ok((b,)) = rawbus::decode::<(bool,)>(got)
    {
        return b.to_string();
    }
    "reply".to_owned()
}

/// Whether what was seen is what the evaluator said, from the log's verdict
/// and, for what the proxy answers itself, the answer.
fn agrees(expected: &Decision, observed: Option<Verdict>, answer: &str) -> bool {
    observed == Some(expected.verdict)
        && match expected.answer {
            Some(a) => a == answer,
            None => true,
        }
}

/// Starts stand-ins for `groups` on the bus at `socket`, and gives them with
/// the owner table they make.
pub(crate) fn stand_ins(
    socket: &Path,
    groups: &[Vec<String>],
) -> Result<(Vec<StandIn>, HashMap<String, String>), String> {
    let mut ins = Vec::new();
    let mut owners = HashMap::new();
    for g in groups {
        let s = StandIn::start(socket, g)
            .map_err(|e| format!("a stand-in for {}: {e}", g.join(", ")))?;
        for n in g {
            owners.insert(n.clone(), s.unique.clone());
        }
        ins.push(s);
    }
    Ok((ins, owners))
}

/// The broadcasts each stand-in sends: One on a path no rule names, and one
/// for each broadcast rule on a name it owns.
fn broadcasts_of(grant: &Grant, s: &StandIn) -> Vec<(String, String, String)> {
    let mut out = vec![(
        "/io/lamco/DbusTools/Probe".to_owned(),
        PROBE_IFACE.to_owned(),
        "Tick".to_owned(),
    )];
    for f in grant
        .filters
        .iter()
        .filter(|f| f.kinds == Kinds::Broadcast && s.names.contains(&f.name))
    {
        out.push((
            f.path
                .clone()
                .unwrap_or_else(|| "/io/lamco/DbusTools/Probe".to_owned()),
            f.interface
                .clone()
                .unwrap_or_else(|| PROBE_IFACE.to_owned()),
            f.member.clone().unwrap_or_else(|| "Ruled".to_owned()),
        ));
    }
    out
}

/// Matches every signal, has each stand-in send its own, and sees which
/// reach the client.
fn broadcasts(
    client: &mut RawBus,
    grant: &Grant,
    ins: &[StandIn],
    evaluator: &Evaluator,
) -> Result<Vec<Broadcast>, String> {
    let m = client.method_call(
        Some(BUS),
        "/org/freedesktop/DBus",
        Some(BUS),
        "AddMatch",
        &("type='signal'",),
    )?;
    client.call(&m, WAIT)?;
    client.other.clear();
    let mut planned = Vec::new();
    for s in ins {
        for (path, iface, member) in broadcasts_of(grant, s) {
            s.emit(&path, &iface, &member);
            planned.push((s.unique.clone(), s.names.join(", "), path, iface, member));
        }
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    while let Some(g) = client.read(deadline)? {
        client.other.push(g);
    }
    Ok(planned
        .into_iter()
        .map(|(unique, names, path, iface, member)| {
            let reached = client.other.iter().any(|g| {
                g.header.kind == 4
                    && g.header.text(7) == Some(unique.as_str())
                    && g.header.text(1) == Some(path.as_str())
                    && g.header.text(3) == Some(member.as_str())
            });
            Broadcast {
                from: names,
                expected: evaluator.broadcast(&unique, &path, &iface, &member),
                reached,
                path,
                signal: format!("{iface}.{member}"),
            }
        })
        .collect())
}

/// Probes a grant: Stand-ins for `groups` on the bus at `socket`, the host's
/// proxy in front of it with `options`, and every probe through it.
pub(crate) fn probe(
    program: &Path,
    socket: &Path,
    work: &Path,
    options: &[String],
    groups: &[Vec<String>],
) -> Result<Report, String> {
    let grant = Grant::parse(options)?;
    let (ins, owners) = stand_ins(socket, groups)?;
    let address = format!("unix:path={}", socket.display());
    let run = start_proxy(program, &address, &work.join("proxy.sock"), options)?;
    let mut client = RawBus::connect(&run.socket, WAIT)?;
    let evaluator = Evaluator::new(&grant, &owners, &client.unique);
    let mut sent = Vec::new();
    for (label, c) in calls_for(&grant, &owners) {
        let bytes = bytes_of(&mut client, &c)?;
        let got = match client.call(&bytes, WAIT) {
            Ok(g) => g,
            Err(e) => {
                drop(client);
                let log = run.stop();
                let tail: Vec<&str> = log.lines().rev().take(8).collect();
                return Err(format!(
                    "probe {label}: {e}. The proxy's log ended:\n  {}",
                    tail.into_iter().rev().collect::<Vec<_>>().join("\n  ")
                ));
            }
        };
        let serial = crate::transport::wire::parse(&bytes)?.serial;
        sent.push((label, c.clone(), serial, answer_of(&got, &c.member)));
    }
    let list = client.method_call(
        Some(BUS),
        "/org/freedesktop/DBus",
        Some(BUS),
        "ListNames",
        &(),
    )?;
    let (shown,): (Vec<String>,) = rawbus::decode(&client.call(&list, WAIT)?)?;
    let mut all = owners.keys().cloned().collect::<Vec<_>>();
    all.extend(owners.values().cloned());
    all.push(BUS.to_owned());
    all.push(client.unique.clone());
    all.sort();
    all.dedup();
    let mut names_expected: Vec<String> = evaluator.visible(&all).into_iter().cloned().collect();
    names_expected.sort();
    let mut names_shown: Vec<String> = shown.into_iter().filter(|n| all.contains(n)).collect();
    names_shown.sort();
    let broadcasts = broadcasts(&mut client, &grant, &ins, &evaluator)?;
    drop(client);
    let log = run.stop();
    let verdicts = decisions(&log, renumbers_serials(proxy_version(program).as_deref()));
    let rows: Vec<Row> = sent
        .into_iter()
        .map(|(label, c, serial, answer)| {
            let expected = evaluator.call(&c);
            let observed = verdicts.get(&serial).copied();
            Row {
                agree: agrees(&expected, observed, &answer),
                label,
                expected,
                observed,
                answer,
            }
        })
        .collect();
    let disagree = rows.iter().filter(|r| !r.agree).count()
        + broadcasts
            .iter()
            .filter(|b| b.expected != b.reached)
            .count()
        + usize::from(names_expected != names_shown);
    drop(ins);
    Ok(Report {
        proxy_version: proxy_version(program),
        options: grant.args.clone(),
        names_mirrored: owners.len(),
        rows,
        names_expected,
        names_shown,
        broadcasts,
        disagree,
        flaws: Vec::new(),
    })
}

const TALKED: &str = "io.lamco.DbusTools.Probe.Talked";
const RULED: &str = "io.lamco.DbusTools.Probe.Ruled";
const HIDDEN: &str = "io.lamco.DbusTools.Probe.Hidden";

/// The behavior probes for the three flaws fixed in 2026, each on a test
/// grant: What the installed proxy does, whatever its version says.
pub(crate) fn flaws(program: &Path, socket: &Path, work: &Path) -> Result<Vec<Flaw>, String> {
    let options: Vec<String> = [
        "--filter".to_owned(),
        format!("--talk={TALKED}"),
        format!("--call={RULED}={PROBE_IFACE}.Allowed@/allowed"),
    ]
    .to_vec();
    let groups = vec![
        vec![TALKED.to_owned()],
        vec![RULED.to_owned()],
        vec![HIDDEN.to_owned()],
    ];
    let (ins, _) = stand_ins(socket, &groups)?;
    let address = format!("unix:path={}", socket.display());
    let run = start_proxy(program, &address, &work.join("flaws.sock"), &options)?;
    let mut client = RawBus::connect(&run.socket, WAIT)?;
    let mut out = Vec::new();

    // CVE-2026-34080: An AddMatch asking to eavesdrop, with a space before
    // the equals sign.
    let m = client.method_call(
        Some(BUS),
        "/org/freedesktop/DBus",
        Some(BUS),
        "AddMatch",
        &("type='signal',eavesdrop = 'true'",),
    )?;
    let serial = crate::transport::wire::parse(&m)?.serial;
    let got = client.call(&m, WAIT)?;
    let denied = got.error_name() == Some("org.freedesktop.DBus.Error.AccessDenied");

    // CVE-2026-93676: A broadcast from a name with only a call rule, on a path
    // and member no broadcast rule names.
    let m = client.method_call(
        Some(BUS),
        "/org/freedesktop/DBus",
        Some(BUS),
        "AddMatch",
        &("type='signal'",),
    )?;
    client.call(&m, WAIT)?;
    client.other.clear();
    ins[1].emit("/elsewhere", PROBE_IFACE, "NotRuled");
    let deadline = Instant::now() + Duration::from_millis(500);
    while client
        .read(deadline)?
        .map(|g| client.other.push(g))
        .is_some()
    {}
    let leaked = client
        .other
        .iter()
        .any(|g| g.header.kind == 4 && g.header.text(3) == Some("NotRuled"));

    // CVE-2026-94422: A peer calls the client, and the client sends a method
    // call, not a reply, carrying that call's serial as its reply serial, to a
    // name it isn't granted.
    let to_me = ins[0]
        .call(&client.unique, "/", PROBE_IFACE, "Ask")
        .ok_or("the peer's call wasn't sent")?;
    let deadline = Instant::now() + Duration::from_millis(500);
    while client
        .read(deadline)?
        .map(|g| client.other.push(g))
        .is_some()
    {}
    let base = client.method_call(Some(HIDDEN), "/", Some(PROBE_IFACE), "Smuggled", &())?;
    let smuggled = client.reserial(&base, &[RawBus::reply_serial_field(to_me)])?;
    let answered = client.call(&smuggled, WAIT);
    std::thread::sleep(Duration::from_millis(200));
    let reached = ins[2].calls_reached("Smuggled");
    drop(client);
    let log = run.stop();
    let verdicts = decisions(&log, renumbers_serials(proxy_version(program).as_deref()));

    out.push(Flaw {
        id: "CVE-2026-34080",
        what: "An AddMatch with eavesdrop = 'true', a space before the equals sign, is refused",
        result: if denied && verdicts.get(&serial) == Some(&Verdict::Deny) {
            "fixed".to_owned()
        } else if denied {
            "not_known: Refused, but the proxy's log didn't say it was the filter".to_owned()
        } else {
            "flawed".to_owned()
        },
    });
    out.push(Flaw {
        id: "CVE-2026-93676",
        what: "A broadcast from a name with only a call rule, on a path and member no broadcast rule names, is filtered",
        result: if leaked { "flawed".to_owned() } else { "fixed".to_owned() },
    });
    out.push(Flaw {
        id: "CVE-2026-94422",
        what: "A method call carrying a reply serial, to a name not granted, isn't passed on as if it were a reply",
        result: match (reached, &answered) {
            (0, Ok(g)) if g.error_name().is_some() => "fixed".to_owned(),
            (0, _) => "not_known: No answer came, and the call didn't reach the name".to_owned(),
            _ => "flawed".to_owned(),
        },
    });
    drop(ins);
    Ok(out)
}

/// A probe on a private bus the probe starts itself, and the flaws on
/// another.
pub(crate) fn run(
    program: &Path,
    work: &Path,
    options: &[String],
    groups: &[Vec<String>],
) -> Result<Report, String> {
    let bus = PrivateBus::start(&work.join("grant"))?;
    let mut report = probe(program, &bus.socket, work, options, groups)?;
    drop(bus);
    let bus = PrivateBus::start(&work.join("flaws"))?;
    report.flaws = flaws(program, &bus.socket, work)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_gives_each_serial_its_decision() {
        let log = "C1: -> org.freedesktop.DBus call org.freedesktop.DBus.Hello at /org/freedesktop/DBus\n\
                   C2: -> org.a call org.freedesktop.DBus.Peer.Ping at /\n*HIDDEN* (ping)\n\
                   C3: -> org.b call org.freedesktop.DBus.Peer.Ping at /\n*DENIED* (ping)\n\
                   C4: -> org.freedesktop.DBus call org.freedesktop.DBus.NameHasOwner at /org/freedesktop/DBus\n\
                   Filtering message due to arg0 org.a, policy: 0 (required 1)\n\
                   C5: -> org.freedesktop.DBus call org.freedesktop.DBus.GetConnectionUnixProcessID at /\n\
                   Filtering message due to arg0 org.b, policy: 1 (required 1)\n*DENIED* (ping)\n\
                   B6: <- org.freedesktop.DBus return from C1\n";
        let d = decisions(log, false);
        assert_eq!(d.get(&1), Some(&Verdict::Pass));
        assert_eq!(d.get(&2), Some(&Verdict::Hide));
        assert_eq!(d.get(&3), Some(&Verdict::Deny));
        assert_eq!(d.get(&4), Some(&Verdict::MadeUp));
        assert_eq!(d.get(&5), Some(&Verdict::Deny));
    }

    /// xdg-dbus-proxy 0.1.5's log of the same kind of run: Two messages it
    /// made up for the granted name after the client's Hello, so the
    /// client's serials 2 and 3 are logged as 4 and 5.
    #[test]
    fn a_proxy_before_0_1_6_has_its_renumbering_undone() {
        let log = "C1: -> org.freedesktop.DBus call org.freedesktop.DBus.Hello at /org/freedesktop/DBus\n\
                   C1: -> org.freedesktop.DBus fake AddMatch for org.a\n\
                   C2: -> org.freedesktop.DBus fake GetNameOwner for org.a\n\
                   C4: -> org.a call org.freedesktop.DBus.Peer.Ping at /\n\
                   C5: -> org.b call org.freedesktop.DBus.Peer.Ping at /\n*HIDDEN* (ping)\n";
        let d = decisions(log, true);
        assert_eq!(d.get(&1), Some(&Verdict::Pass));
        assert_eq!(d.get(&2), Some(&Verdict::Pass));
        assert_eq!(d.get(&3), Some(&Verdict::Hide));
        assert_eq!(d.len(), 3, "{d:?}");
        assert!(renumbers_serials(Some("xdg-dbus-proxy 0.1.5")));
        assert!(!renumbers_serials(Some("xdg-dbus-proxy 0.1.6")));
        assert!(!renumbers_serials(Some("xdg-dbus-proxy 0.1.9")));
        assert!(!renumbers_serials(None));
    }
}
