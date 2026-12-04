//! The filter of xdg-dbus-proxy, evaluated without running it.
//!
//! Written from the proxy's 0.1.9 source (`flatpak-proxy.c`: The rule
//! parser, the policy lookup, the handler for each message from the
//! application, and the filtering of what reaches it), and held to captures
//! of the real proxy by `dbusdo sandbox probe`. What it models is the fixed
//! filter. A proxy that answers otherwise has a flaw or a change this
//! version doesn't know, and the probe says which probe differed.

use std::collections::HashMap;

use serde::Serialize;

/// The bus's own name. Every client may talk to it; the proxy gives it TALK
/// from the start.
pub(crate) const BUS: &str = "org.freedesktop.DBus";

/// What a name is granted, each level holding the ones below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Level {
    None,
    /// In name lists, its owner can be asked, its owner changes are seen.
    See,
    /// Calls to it, as its rules allow; its broadcasts, as its rules allow.
    Talk,
    /// It may be requested and released, and every call to it passes.
    Own,
}

/// Which messages a filter's rule covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kinds {
    All,
    Call,
    Broadcast,
}

/// One filter, as the proxy keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Filter {
    /// The name, without a trailing `.*`.
    pub name: String,
    /// The name ended in `.*`: It covers the name and every name below it.
    pub subtree: bool,
    pub level: Level,
    pub kinds: Kinds,
    pub path: Option<String>,
    /// The path ended in `/*`: It covers the path and everything below it.
    pub path_subtree: bool,
    pub interface: Option<String>,
    pub member: Option<String>,
}

impl Filter {
    fn of(name: &str, subtree: bool, level: Level) -> Self {
        Self {
            name: name.to_owned(),
            subtree,
            level,
            kinds: Kinds::All,
            path: None,
            path_subtree: false,
            interface: None,
            member: None,
        }
    }

    /// A `--call` or `--broadcast` rule: `[*|INTERFACE.[MEMBER|*]][@PATH[/*]]`.
    fn of_rule(name: &str, subtree: bool, kinds: Kinds, rule: &str) -> Self {
        let mut f = Self::of(name, subtree, Level::Talk);
        f.kinds = kinds;
        let at = rule.find('@');
        if let Some(i) = at
            && rule.len() > i + 1
        {
            let path = &rule[i + 1..];
            if let Some(p) = path.strip_suffix("/*") {
                f.path = Some(p.to_owned());
                f.path_subtree = true;
            } else {
                f.path = Some(path.to_owned());
            }
        }
        let method = &rule[..at.unwrap_or(rule.len())];
        if !method.is_empty() && !method.starts_with('*') {
            match method.rfind('.') {
                Some(dot) => {
                    f.interface = Some(method[..dot].to_owned());
                    let member = &method[dot + 1..];
                    if member != "*" {
                        f.member = Some(member.to_owned());
                    }
                }
                None => f.interface = Some(method.to_owned()),
            }
        }
        f
    }

    fn matches(
        &self,
        kind: Kinds,
        path: Option<&str>,
        interface: Option<&str>,
        member: Option<&str>,
    ) -> bool {
        if self.level < Level::Talk || (self.kinds != Kinds::All && self.kinds != kind) {
            return false;
        }
        if let Some(fp) = &self.path {
            let Some(p) = path else { return false };
            if self.path_subtree {
                let rest = p.strip_prefix(fp.as_str());
                if !rest.is_some_and(|r| r.is_empty() || r.starts_with('/')) {
                    return false;
                }
            } else if fp != p {
                return false;
            }
        }
        if self
            .interface
            .as_deref()
            .is_some_and(|i| Some(i) != interface)
        {
            return false;
        }
        if self.member.as_deref().is_some_and(|m| Some(m) != member) {
            return false;
        }
        true
    }
}

/// A proxy's grant: The policy options of its command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Grant {
    /// Without `--filter` the proxy passes everything.
    pub filter: bool,
    pub sloppy_names: bool,
    pub filters: Vec<Filter>,
    /// The options as given, for running the real proxy with them.
    pub args: Vec<String>,
}

/// A name the proxy accepts for `--see`, `--talk` and `--own`: A valid
/// well-known name, with an optional `.*`.
fn checked_name(name: &str) -> Result<(&str, bool), String> {
    let (base, subtree) = name.strip_suffix(".*").map_or((name, false), |b| (b, true));
    let ok = !base.starts_with(':') && zbus::names::WellKnownName::try_from(base).is_ok();
    if ok {
        Ok((base, subtree))
    } else {
        Err(format!("`{name}` isn't a name the proxy takes"))
    }
}

impl Grant {
    /// Reads the policy options of a proxy's command line: Those after the
    /// address and the socket path of one bus.
    pub(crate) fn parse(args: &[String]) -> Result<Self, String> {
        let mut g = Self {
            filter: false,
            sloppy_names: false,
            filters: vec![Filter::of(BUS, false, Level::Talk)],
            args: Vec::new(),
        };
        for a in args {
            let (opt, value) = a
                .split_once('=')
                .map_or((a.as_str(), None), |(o, v)| (o, Some(v)));
            let need = || value.ok_or_else(|| format!("`{opt}` needs a value"));
            match opt {
                "--filter" => g.filter = true,
                "--sloppy-names" => g.sloppy_names = true,
                "--log" => {}
                "--see" | "--talk" | "--own" => {
                    let (name, subtree) = checked_name(need()?)?;
                    let level = match opt {
                        "--see" => Level::See,
                        "--talk" => Level::Talk,
                        _ => Level::Own,
                    };
                    g.filters.push(Filter::of(name, subtree, level));
                }
                "--call" | "--broadcast" => {
                    let (name, rule) = need()?
                        .split_once('=')
                        .ok_or_else(|| format!("`{a}` needs NAME=RULE"))?;
                    let (name, subtree) =
                        name.strip_suffix(".*").map_or((name, false), |b| (b, true));
                    let kinds = if opt == "--call" {
                        Kinds::Call
                    } else {
                        Kinds::Broadcast
                    };
                    g.filters.push(Filter::of_rule(name, subtree, kinds, rule));
                }
                _ => return Err(format!("`{a}` isn't a policy option of xdg-dbus-proxy")),
            }
            if opt != "--log" {
                g.args.push(a.clone());
            }
        }
        Ok(g)
    }
}

/// How the proxy treats one message from the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Verdict {
    /// Passed on to the bus.
    Pass,
    /// Not passed on. The application gets `ServiceUnknown` or
    /// `NameHasNoOwner`, or nothing when no reply is expected.
    Hide,
    /// Not passed on. The application gets `AccessDenied`, or nothing.
    Deny,
    /// Not passed on. The application gets an answer the proxy made up:
    /// `false` to `NameHasOwner`, `NameHasNoOwner` to `GetNameOwner`.
    MadeUp,
}

/// The verdict and what the application is answered when the proxy answers
/// it itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Decision {
    pub verdict: Verdict,
    /// The error name, or `false`, the proxy answers with; `None` when the
    /// message passes or no reply is expected.
    pub answer: Option<&'static str>,
}

/// One method call from the application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Call {
    pub destination: Option<String>,
    pub path: String,
    pub interface: Option<String>,
    pub member: String,
    /// The first argument, when it's a string.
    pub arg0: Option<String>,
    pub no_auto_start: bool,
    pub no_reply: bool,
}

/// The filter as one client of the proxy meets it.
#[derive(Debug, Clone)]
pub(crate) struct Evaluator {
    grant: Grant,
    unique_level: HashMap<String, Level>,
    owned: HashMap<String, Vec<String>>,
}

const SEE_METHODS: &[&str] = &[
    "GetConnectionUnixProcessID",
    "GetConnectionCredentials",
    "GetAdtAuditSessionData",
    "GetConnectionSELinuxSecurityContext",
    "GetConnectionUnixUser",
];

/// An `AddMatch` rule that asks to eavesdrop: `eavesdrop` followed by any
/// whitespace and `=`.
fn is_eavesdrop(rule: &str) -> bool {
    rule.match_indices("eavesdrop").any(|(i, w)| {
        rule[i + w.len()..]
            .trim_start_matches([' ', '\t', '\n', '\r'])
            .starts_with('=')
    })
}

impl Evaluator {
    /// The filter for a client whose unique name is `me`, on a bus where each
    /// well-known name in `owners` has that owner. At its start the proxy asks
    /// the bus for the owner of every name it has a filter for, and of every
    /// name below a `.*` filter, and remembers them.
    pub(crate) fn new(grant: &Grant, owners: &HashMap<String, String>, me: &str) -> Self {
        let mut e = Self {
            grant: grant.clone(),
            unique_level: HashMap::new(),
            owned: HashMap::new(),
        };
        e.unique_level.insert(me.to_owned(), Level::Talk);
        let mut names: Vec<&String> = owners.keys().collect();
        names.sort();
        for name in names {
            let covered = grant.filters.iter().any(|f| {
                f.name == *name
                    || (f.subtree
                        && name
                            .strip_prefix(f.name.as_str())
                            .is_some_and(|r| r.starts_with('.')))
            });
            if covered {
                e.owned
                    .entry(owners[name].clone())
                    .or_default()
                    .push(name.clone());
            }
        }
        e
    }

    /// The level of a name, and the filters that matched it.
    pub(crate) fn policy(&self, name: Option<&str>) -> (Level, Vec<Filter>) {
        let Some(name) = name else {
            return (Level::Talk, vec![Filter::of("", false, Level::Talk)]);
        };
        let mut matched = Vec::new();
        if name.starts_with(':') {
            let mut level = self.unique_level.get(name).copied().unwrap_or(Level::None);
            if level > Level::None {
                matched.push(Filter::of("", false, level));
            }
            for owned in self.owned.get(name).into_iter().flatten() {
                let (l, m) = self.policy(Some(owned));
                level = level.max(l);
                matched.extend(m);
            }
            return (level, matched);
        }
        let mut level = Level::None;
        let mut candidate = name;
        let mut exact = true;
        loop {
            for f in self.grant.filters.iter().filter(|f| f.name == candidate) {
                if exact || f.subtree {
                    level = level.max(f.level);
                    matched.push(f.clone());
                }
            }
            exact = false;
            match candidate.rfind('.') {
                Some(dot) => candidate = &candidate[..dot],
                None => break,
            }
        }
        (level, matched)
    }

    fn level_of(&self, name: Option<&str>) -> Level {
        self.policy(name).0
    }

    fn hide(c: &Call) -> Decision {
        let answer = (!c.no_reply).then_some(
            if c.destination.as_deref().is_some_and(|d| d.starts_with(':')) || c.no_auto_start {
                "org.freedesktop.DBus.Error.NameHasNoOwner"
            } else {
                "org.freedesktop.DBus.Error.ServiceUnknown"
            },
        );
        Decision {
            verdict: Verdict::Hide,
            answer,
        }
    }

    fn deny(c: &Call) -> Decision {
        Decision {
            verdict: Verdict::Deny,
            answer: (!c.no_reply).then_some("org.freedesktop.DBus.Error.AccessDenied"),
        }
    }

    const PASS: Decision = Decision {
        verdict: Verdict::Pass,
        answer: None,
    };

    /// What the proxy does with a method call from the client.
    pub(crate) fn call(&self, c: &Call) -> Decision {
        if !self.grant.filter {
            return Self::PASS;
        }
        let (level, filters) = self.policy(c.destination.as_deref());
        if level < Level::See {
            return Self::hide(c);
        }
        if level < Level::Talk {
            return Self::deny(c);
        }
        if c.destination.as_deref() != Some(BUS) {
            let allowed = level == Level::Own
                || filters.iter().any(|f| {
                    f.matches(
                        Kinds::Call,
                        Some(&c.path),
                        c.interface.as_deref(),
                        Some(&c.member),
                    )
                });
            return if allowed { Self::PASS } else { Self::deny(c) };
        }
        match c.interface.as_deref() {
            Some("org.freedesktop.DBus.Introspectable") => return Self::PASS,
            Some(BUS) => {}
            _ => return Self::deny(c),
        }
        let arg0 = c.arg0.as_deref();
        let needs = |required: Level| {
            let l = arg0.map_or(Level::None, |n| self.level_of(Some(n)));
            if arg0.is_some() && l >= required {
                Self::PASS
            } else if l < Level::See {
                Self::hide(c)
            } else {
                Self::deny(c)
            }
        };
        match c.member.as_str() {
            "AddMatch" => {
                if arg0.is_some_and(is_eavesdrop) {
                    Self::deny(c)
                } else {
                    Self::PASS
                }
            }
            "Hello" | "RemoveMatch" | "GetId" | "ListNames" | "ListActivatableNames" => Self::PASS,
            "UpdateActivationEnvironment" | "BecomeMonitor" => Self::deny(c),
            "RequestName" | "ReleaseName" | "ListQueuedOwners" => needs(Level::Own),
            "StartServiceByName" => needs(Level::Talk),
            m if SEE_METHODS.contains(&m) => needs(Level::See),
            "NameHasOwner" | "GetNameOwner" => {
                if arg0.is_some_and(|n| self.level_of(Some(n)) >= Level::See) {
                    Self::PASS
                } else {
                    Decision {
                        verdict: Verdict::MadeUp,
                        answer: Some(if c.member == "NameHasOwner" {
                            "false"
                        } else {
                            "org.freedesktop.DBus.Error.NameHasNoOwner"
                        }),
                    }
                }
            }
            _ => Self::deny(c),
        }
    }

    /// The names a client is shown of `names`: Those it may see.
    pub(crate) fn visible<'a>(&self, names: &'a [String]) -> Vec<&'a String> {
        names
            .iter()
            .filter(|n| !self.grant.filter || self.level_of(Some(n)) >= Level::See)
            .collect()
    }

    /// Whether a broadcast signal from `sender`, a unique name, reaches the
    /// client.
    pub(crate) fn broadcast(
        &self,
        sender: &str,
        path: &str,
        interface: &str,
        member: &str,
    ) -> bool {
        if !self.grant.filter {
            return true;
        }
        let (level, filters) = self.policy(Some(sender));
        level == Level::Own
            || (level == Level::Talk
                && filters.iter().any(|f| {
                    f.matches(Kinds::Broadcast, Some(path), Some(interface), Some(member))
                }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The argument set of the research's run of the real proxy (T10,
    /// section 1.5), whose outcomes these tests repeat.
    fn research_grant() -> Grant {
        let args: Vec<String> = [
            "--filter",
            "--see=org.t10.Seeonly",
            "--talk=org.t10.Open",
            "--own=org.t10.Mine",
            "--call=org.t10.Rule=org.t10.I.Echo@/org/t10/rule/*",
            "--broadcast=org.t10.Rule=org.t10.I.Sig@/org/t10/rule/x",
            "--talk=org.t10.Ns.*",
            "--talk=org.t10.Mixed.Granted",
            "--talk=org.t10.Activatable",
            "--call=org.freedesktop.portal.*=*",
            "--broadcast=org.freedesktop.portal.*=@/org/freedesktop/portal/*",
        ]
        .map(str::to_owned)
        .to_vec();
        Grant::parse(&args).expect("parsed")
    }

    fn owners() -> HashMap<String, String> {
        [
            ("org.t10.Open", ":1.1"),
            ("org.t10.Secret", ":1.2"),
            ("org.t10.Seeonly", ":1.3"),
            ("org.t10.Rule", ":1.4"),
            ("org.t10.Ns.One", ":1.5"),
            ("org.t10x.Other", ":1.5"),
            ("org.t10.Mixed.Granted", ":1.6"),
            ("org.t10.Mixed.NotGranted", ":1.6"),
        ]
        .into_iter()
        .map(|(n, o)| (n.to_owned(), o.to_owned()))
        .collect()
    }

    fn call(dest: &str, path: &str, iface: &str, member: &str) -> Call {
        Call {
            destination: Some(dest.to_owned()),
            path: path.to_owned(),
            interface: Some(iface.to_owned()),
            member: member.to_owned(),
            arg0: None,
            no_auto_start: false,
            no_reply: false,
        }
    }

    fn bus(member: &str, arg0: &str) -> Call {
        let mut c = call(BUS, "/org/freedesktop/DBus", BUS, member);
        c.arg0 = Some(arg0.to_owned());
        c
    }

    fn answer(e: &Evaluator, c: &Call) -> Option<&'static str> {
        let d = e.call(c);
        if d.verdict == Verdict::Pass {
            Some("pass")
        } else {
            d.answer
        }
    }

    #[test]
    fn the_research_runs_outcomes_are_repeated() {
        let e = Evaluator::new(&research_grant(), &owners(), ":1.9");
        let echo = |dest: &str, path: &str, iface: &str, member: &str| {
            answer(&e, &call(dest, path, iface, member))
        };
        assert_eq!(
            echo("org.t10.Secret", "/org/t10/a", "org.t10.I", "Echo"),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
        assert_eq!(
            echo("org.t10.Seeonly", "/org/t10/a", "org.t10.I", "Echo"),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert_eq!(
            echo("org.t10.Open", "/org/t10/a", "org.t10.I", "Echo"),
            Some("pass")
        );
        assert_eq!(
            echo(
                "org.t10.Mixed.NotGranted",
                "/org/t10/a",
                "org.t10.I",
                "Echo"
            ),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
        assert_eq!(
            echo(":1.6", "/org/t10/a", "org.t10.I", "Echo"),
            Some("pass"),
            "by its unique name, through the granted name"
        );
        assert_eq!(
            echo("org.t10x.Other", "/org/t10/a", "org.t10.I", "Echo"),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
        assert_eq!(
            echo(":1.5", "/org/t10/a", "org.t10.I", "Echo"),
            Some("pass")
        );
        assert_eq!(
            echo("org.t10.Rule", "/org/t10/rule/x", "org.t10.I", "Echo"),
            Some("pass")
        );
        assert_eq!(
            echo("org.t10.Rule", "/org/t10/rule", "org.t10.I", "Echo"),
            Some("pass"),
            "the subtree holds its root"
        );
        for (path, iface, member) in [
            ("/org/t10/rule/x", "org.t10.J", "Echo"),
            ("/org/t10/rule/x", "org.t10.I", "Secret"),
            ("/org/t10/a", "org.t10.I", "Echo"),
            ("/org/t10/rulex", "org.t10.I", "Echo"),
            ("/org/t10/rule/x", "org.freedesktop.DBus.Peer", "Ping"),
        ] {
            assert_eq!(
                echo("org.t10.Rule", path, iface, member),
                Some("org.freedesktop.DBus.Error.AccessDenied"),
                "{path} {iface}.{member}"
            );
        }
        assert_eq!(
            echo(":1.4", "/org/t10/a", "org.t10.I", "Echo"),
            Some("org.freedesktop.DBus.Error.AccessDenied"),
            "the rules follow the unique name"
        );
        assert_eq!(
            echo(":1.2", "/", "org.t10.I", "Echo"),
            Some("org.freedesktop.DBus.Error.NameHasNoOwner")
        );
        assert_eq!(
            echo(":1.99", "/", "org.t10.I", "Echo"),
            Some("org.freedesktop.DBus.Error.NameHasNoOwner")
        );
    }

    #[test]
    fn the_bus_methods_are_judged_by_their_argument() {
        let e = Evaluator::new(&research_grant(), &owners(), ":1.9");
        let a = |m: &str, arg: &str| answer(&e, &bus(m, arg));
        assert_eq!(a("NameHasOwner", "org.t10.Secret"), Some("false"));
        assert_eq!(
            a("GetNameOwner", "org.t10.Secret"),
            Some("org.freedesktop.DBus.Error.NameHasNoOwner")
        );
        assert_eq!(
            a("GetConnectionUnixProcessID", "org.t10.Secret"),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
        assert_eq!(
            a("GetConnectionUnixProcessID", "org.t10.Seeonly"),
            Some("pass")
        );
        assert_eq!(a("RequestName", "org.t10.Mine"), Some("pass"));
        assert_eq!(
            a("RequestName", "org.t10.Open"),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert_eq!(
            a("RequestName", "org.t10x.Other"),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
        assert_eq!(a("StartServiceByName", "org.t10.Activatable"), Some("pass"));
        assert_eq!(
            a("StartServiceByName", "org.t10.Seeonly"),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert_eq!(
            a("BecomeMonitor", ""),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert_eq!(
            a("UpdateActivationEnvironment", ""),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert_eq!(
            a("AddMatch", "type='signal',eavesdrop=true"),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert_eq!(
            a("AddMatch", "type='signal',eavesdrop = 'true'"),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert_eq!(
            a("AddMatch", "type='signal',interface='org.x'"),
            Some("pass")
        );
        assert_eq!(
            a("NoSuchMethod", ""),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        let mut ping = call(BUS, "/", "org.freedesktop.DBus.Peer", "Ping");
        assert_eq!(
            answer(&e, &ping),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        ping.interface = Some("org.freedesktop.DBus.Introspectable".to_owned());
        ping.member = "Introspect".to_owned();
        assert_eq!(answer(&e, &ping), Some("pass"));
    }

    #[test]
    fn names_are_shown_and_broadcasts_let_through_as_the_research_saw() {
        let e = Evaluator::new(&research_grant(), &owners(), ":1.9");
        let mut names: Vec<String> = owners().into_keys().collect();
        names.extend([
            BUS.to_owned(),
            ":1.1".to_owned(),
            ":1.2".to_owned(),
            ":1.9".to_owned(),
        ]);
        names.sort();
        let shown: Vec<&str> = e.visible(&names).into_iter().map(String::as_str).collect();
        assert_eq!(
            shown,
            [
                ":1.1",
                ":1.9",
                BUS,
                "org.t10.Mixed.Granted",
                "org.t10.Ns.One",
                "org.t10.Open",
                "org.t10.Rule",
                "org.t10.Seeonly"
            ]
        );
        assert!(
            e.broadcast(":1.1", "/org/t10/a", "org.t10.J", "Sig"),
            "everything from a talked-to name"
        );
        assert!(e.broadcast(":1.4", "/org/t10/rule/x", "org.t10.I", "Sig"));
        assert!(!e.broadcast(":1.4", "/org/t10/rule/y", "org.t10.I", "Sig"));
        assert!(!e.broadcast(":1.4", "/org/t10/rule/x", "org.t10.I", "Other"));
        assert!(
            !e.broadcast(":1.3", "/org/t10/a", "org.t10.I", "Sig"),
            "see isn't enough"
        );
        assert!(!e.broadcast(":1.2", "/org/t10/a", "org.t10.I", "Sig"));
    }

    #[test]
    fn no_reply_expected_gets_no_answer_and_no_auto_start_reads_as_no_owner() {
        let e = Evaluator::new(&research_grant(), &owners(), ":1.9");
        let mut c = call("org.t10.Secret", "/", "org.t10.I", "Echo");
        c.no_auto_start = true;
        assert_eq!(
            e.call(&c).answer,
            Some("org.freedesktop.DBus.Error.NameHasNoOwner")
        );
        c.no_reply = true;
        assert_eq!(
            e.call(&c),
            Decision {
                verdict: Verdict::Hide,
                answer: None
            }
        );
    }

    #[test]
    fn a_rule_reads_as_the_proxy_reads_it() {
        let f = Filter::of_rule("n", false, Kinds::Call, "org.foo.*");
        assert_eq!(
            (f.interface.as_deref(), f.member.as_deref()),
            (Some("org.foo"), None),
            "an interface with any member, not a prefix"
        );
        let f = Filter::of_rule("n", false, Kinds::Call, "*@/a/b/*");
        assert_eq!(
            (f.interface, f.path.as_deref(), f.path_subtree),
            (None, Some("/a/b"), true)
        );
        let f = Filter::of_rule("n", false, Kinds::Call, "@");
        assert_eq!(f.path, None, "an empty path is any path");
        assert!(Grant::parse(&["--talk=:1.4".to_owned()]).is_err());
        assert!(Grant::parse(&["--fd=3".to_owned()]).is_err());
        let g = Grant::parse(&["--talk=org.foo.*".to_owned()]).expect("parsed");
        let e = Evaluator::new(&Grant { filter: true, ..g }, &HashMap::new(), ":1.1");
        assert_eq!(e.policy(Some("org.foo")).0, Level::Talk);
        assert_eq!(e.policy(Some("org.foo.bar.baz")).0, Level::Talk);
        assert_eq!(e.policy(Some("org.foobar")).0, Level::None);
    }
}
