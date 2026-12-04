//! The policy evaluator: Whether a sender may send a message, own a name or
//! connect, as one implementation decides, and the rule that decided.
//!
//! Written from dbus-daemon's `bus/policy.c` and dbus-broker's
//! `src/bus/policy.c` as the research read them (T9, sections 1.3 and 1.4),
//! and held to both real daemons by the oracle cases (`dbusdo policy
//! probe`). Both take the last rule that matches; no match is a deny. They
//! differ where the research found them to, and the reading of the file
//! carries most of that: The rules dbus-broker drops or widens. What's left
//! is here: A deny by interface catching a call with no interface, and an
//! exact `own` rule covering the names below it.

use serde::Serialize;

use crate::policy::grammar::{Context, Implementation, Kind, Policy, Rule};

/// Who sends, or asks to own or connect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Peer {
    /// The user, by name or number.
    pub user: String,
    /// Its groups, by name, in the order the machine lists them.
    pub groups: Vec<String>,
    /// Whether it has a seat; `None` when that isn't known, as from files.
    pub at_console: Option<bool>,
    /// The names it owns, for rules on the sender of what it receives.
    pub names: Vec<String>,
}

impl Peer {
    #[cfg(test)]
    pub(crate) fn user(user: &str) -> Self {
        Self {
            user: user.to_owned(),
            groups: Vec::new(),
            at_console: None,
            names: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Type {
    MethodCall,
    Signal,
}

/// A message, by the header fields a rule can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Message {
    pub kind: Type,
    pub destination: Option<String>,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub fds: u32,
}

impl Message {
    #[cfg(test)]
    pub(crate) fn call(destination: &str, interface: Option<&str>, member: &str) -> Self {
        Self {
            kind: Type::MethodCall,
            destination: Some(destination.to_owned()),
            path: Some("/".to_owned()),
            interface: interface.map(str::to_owned),
            member: Some(member.to_owned()),
            fds: 0,
        }
    }

    fn broadcast(&self) -> bool {
        self.kind == Type::Signal && self.destination.is_none()
    }
}

/// A decision, with the rule that made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Verdict {
    pub allowed: bool,
    /// The last rule that matched; `None` when none did and the default
    /// deny decided.
    pub by: Option<Rule>,
    /// What wasn't evaluated, which could change the answer.
    pub not_evaluated: Vec<String>,
}

impl Verdict {
    pub(crate) fn word(&self) -> &'static str {
        if self.allowed { "allowed" } else { "denied" }
    }
}

/// The rules that apply to `peer`, in the order they're consulted: The
/// default context, its groups, its user, the console context, the
/// mandatory context. dbus-daemon takes groups in the order of the user's
/// group list; dbus-broker in the order they're written.
fn rules_for<'a>(
    policy: &'a Policy,
    peer: &Peer,
    not_evaluated: &mut Vec<String>,
) -> Vec<&'a Rule> {
    let live = || policy.blocks.iter().filter(|b| b.dropped.is_none());
    let mut out: Vec<&Rule> = live()
        .filter(|b| b.context == Context::Default)
        .flat_map(|b| &b.rules)
        .collect();
    let in_group = |g: &str| g == "*" || peer.groups.iter().any(|x| x == g);
    match policy.implementation {
        Implementation::Daemon => {
            for g in &peer.groups {
                out.extend(
                    live()
                        .filter(|b| b.context == Context::Group(g.clone()))
                        .flat_map(|b| &b.rules),
                );
            }
            out.extend(
                live()
                    .filter(|b| b.context == Context::Group("*".to_owned()))
                    .flat_map(|b| &b.rules),
            );
        }
        Implementation::Broker => {
            out.extend(
                live()
                    .filter(|b| matches!(&b.context, Context::Group(g) if in_group(g)))
                    .flat_map(|b| &b.rules),
            );
        }
    }
    out.extend(
        live()
            .filter(|b| matches!(&b.context, Context::User(u) if *u == peer.user || u == "*"))
            .flat_map(|b| &b.rules),
    );
    let console: Vec<&crate::policy::grammar::Block> = live()
        .filter(|b| matches!(b.context, Context::AtConsole(_)))
        .collect();
    match peer.at_console {
        Some(v) => out.extend(
            console
                .iter()
                .filter(|b| b.context == Context::AtConsole(v))
                .flat_map(|b| &b.rules),
        ),
        None if console.iter().any(|b| !b.rules.is_empty()) => {
            not_evaluated.push(
                "at_console blocks: Whether this user has a seat isn't known here".to_owned(),
            );
        }
        None => {}
    }
    out.extend(
        live()
            .filter(|b| b.context == Context::Mandatory)
            .flat_map(|b| &b.rules),
    );
    out
}

/// `name` is `prefix` or a name below it, by dot-separated words.
fn under(name: &str, prefix: &str) -> bool {
    name == prefix
        || name
            .strip_prefix(prefix)
            .is_some_and(|r| r.starts_with('.'))
}

/// Whether a send rule matches the message, sent to a recipient that owns
/// `owns`, or to the bus or for activation when `owns` is `None`.
fn send_matches(
    r: &Rule,
    m: &Message,
    owns: Option<&[String]>,
    implementation: Implementation,
) -> bool {
    if let Some(t) = r.get("send_type")
        && t != "*"
        && t != match m.kind {
            Type::MethodCall => "method_call",
            Type::Signal => "signal",
        }
    {
        return false;
    }
    if let (Some(p), Some(mp)) = (r.get("send_path"), &m.path)
        && p != "*"
        && p != mp
    {
        return false;
    }
    if let Some(i) = r.get("send_interface").filter(|i| *i != "*") {
        match &m.interface {
            // dbus-daemon applies a deny by interface to a message with no
            // interface, and skips an allow; dbus-broker skips both.
            None => {
                if implementation == Implementation::Broker || r.allow {
                    return false;
                }
            }
            Some(mi) if mi != i => return false,
            Some(_) => {}
        }
    }
    if let (Some(x), Some(mm)) = (r.get("send_member"), &m.member)
        && x != "*"
        && x != mm
    {
        return false;
    }
    // A call has no error name, so a rule on an error name matches it.
    if let Some(b) = r.get("send_broadcast")
        && (b == "true") != m.broadcast()
    {
        return false;
    }
    if let Some(d) = r.get("send_destination").filter(|d| *d != "*") {
        let hit = match owns {
            Some(names) => names.iter().any(|n| n == d),
            None => m.destination.as_deref() == Some(d),
        };
        if !hit {
            return false;
        }
    }
    if let Some(p) = r.get("send_destination_prefix") {
        let hit = match owns {
            Some(names) => names.iter().any(|n| under(n, p)),
            None => m.destination.as_deref().is_some_and(|d| under(d, p)),
        };
        if !hit {
            return false;
        }
    }
    let fds = |k: &str| r.get(k).and_then(|v| v.parse::<u32>().ok());
    !(fds("min_fds").is_some_and(|n| m.fds < n) || fds("max_fds").is_some_and(|n| m.fds > n))
}

/// Whether `sender` may send `m` to a recipient owning `owns`, or to the bus
/// or for activation when `owns` is `None`. The send rules only: The
/// receive side is `may_receive`.
pub(crate) fn may_send(
    policy: &Policy,
    sender: &Peer,
    m: &Message,
    owns: Option<&[String]>,
) -> Verdict {
    let mut not_evaluated = Vec::new();
    let mut v = Verdict {
        allowed: false,
        by: None,
        not_evaluated: Vec::new(),
    };
    for r in rules_for(policy, sender, &mut not_evaluated)
        .into_iter()
        .filter(|r| r.kind == Kind::Send)
    {
        if send_matches(r, m, owns, policy.implementation) {
            v.allowed = r.allow;
            v.by = Some(r.clone());
        }
    }
    v.not_evaluated = not_evaluated;
    v
}

/// Whether `recipient` may receive `m` from a sender owning `sender_names`,
/// addressed to it, not eavesdropping.
pub(crate) fn may_receive(
    policy: &Policy,
    recipient: &Peer,
    m: &Message,
    sender_names: &[String],
) -> Verdict {
    let mut not_evaluated = Vec::new();
    let mut v = Verdict {
        allowed: false,
        by: None,
        not_evaluated: Vec::new(),
    };
    for r in rules_for(policy, recipient, &mut not_evaluated)
        .into_iter()
        .filter(|r| r.kind == Kind::Receive)
    {
        // A deny for eavesdroppers only doesn't apply to an addressed message.
        if !r.allow && r.get("eavesdrop") == Some("true") {
            continue;
        }
        let field = |k: &str, have: Option<&str>| match (r.get(k), have) {
            (Some(x), Some(h)) => x == "*" || x == h,
            (Some(x), None) => {
                x == "*"
                    || (k == "receive_interface"
                        && !r.allow
                        && policy.implementation == Implementation::Daemon)
            }
            (None, _) => true,
        };
        let sender_ok = r
            .get("receive_sender")
            .is_none_or(|s| s == "*" || sender_names.iter().any(|n| n == s));
        let type_ok = r.get("receive_type").is_none_or(|t| {
            t == "*"
                || t == if m.kind == Type::MethodCall {
                    "method_call"
                } else {
                    "signal"
                }
        });
        if sender_ok
            && type_ok
            && field("receive_interface", m.interface.as_deref())
            && field("receive_member", m.member.as_deref())
            && field("receive_path", m.path.as_deref())
        {
            v.allowed = r.allow;
            v.by = Some(r.clone());
        }
    }
    v.not_evaluated = not_evaluated;
    v
}

/// Whether `peer` may own `name`.
pub(crate) fn may_own(policy: &Policy, peer: &Peer, name: &str) -> Verdict {
    let mut not_evaluated = Vec::new();
    let mut v = Verdict {
        allowed: false,
        by: None,
        not_evaluated: Vec::new(),
    };
    for r in rules_for(policy, peer, &mut not_evaluated)
        .into_iter()
        .filter(|r| r.kind == Kind::Own)
    {
        let hit = match (r.get("own"), r.get("own_prefix")) {
            (Some("*"), _) => true,
            // dbus-broker consults an exact own rule at every dotted prefix of
            // the name, so it covers the names below it too.
            (Some(x), _) => {
                x == name || (policy.implementation == Implementation::Broker && under(name, x))
            }
            (None, Some(p)) => under(name, p),
            (None, None) => false,
        };
        if hit {
            v.allowed = r.allow;
            v.by = Some(r.clone());
        }
    }
    v.not_evaluated = not_evaluated;
    v
}

#[cfg(test)]
/// Whether `peer` may connect. The bus's own user may unless a rule says
/// otherwise; `bus_user` is that user.
pub(crate) fn may_connect(policy: &Policy, peer: &Peer, bus_user: &str) -> Verdict {
    let mut v = Verdict {
        allowed: peer.user == bus_user,
        by: None,
        not_evaluated: Vec::new(),
    };
    let contexts = [Context::Default, Context::Mandatory];
    for ctx in &contexts {
        for r in policy
            .blocks
            .iter()
            .filter(|b| b.dropped.is_none() && b.context == *ctx)
            .flat_map(|b| &b.rules)
            .filter(|r| r.kind == Kind::Connect)
        {
            let hit = match (r.get("user"), r.get("group")) {
                (Some(u), _) => u == "*" || u == peer.user,
                (None, Some(g)) => g == "*" || peer.groups.iter().any(|x| x == g),
                (None, None) => false,
            };
            if hit {
                v.allowed = r.allow;
                v.by = Some(r.clone());
            }
        }
    }
    v
}

/// Whether a construct in the policy has no oracle case, so its verdicts are
/// the evaluator's reading only: Each such rule, by place.
pub(crate) fn unproven(policy: &Policy) -> Vec<String> {
    const UNPROVEN: &[&str] = &[
        "send_requested_reply",
        "receive_requested_reply",
        "eavesdrop",
        "min_fds",
        "max_fds",
        "send_broadcast",
    ];
    policy
        .blocks
        .iter()
        .flat_map(|b| &b.rules)
        .filter_map(|r| {
            let names: Vec<&str> = r
                .attrs
                .keys()
                .map(String::as_str)
                .filter(|k| UNPROVEN.contains(k))
                .collect();
            (!names.is_empty()).then(|| format!("{}: {}", r.place(), names.join(", ")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::grammar::{Accounts, read};

    struct Here;
    impl Accounts for Here {
        fn has_user(&self, n: &str) -> bool {
            n == "root" || n == "alice"
        }
        fn has_group(&self, n: &str) -> bool {
            n == "netdev"
        }
    }

    fn both(policy: &str) -> [Policy; 2] {
        let dir = std::env::temp_dir().join(format!(
            "lamco-eval-{}-{}",
            std::process::id(),
            policy.len()
        ));
        std::fs::create_dir_all(&dir).expect("made");
        let p = dir.join(format!("c{}.conf", policy.len()));
        std::fs::write(&p, format!("<busconfig><policy context=\"default\">\n<allow send_destination=\"*\"/>\n<allow receive_sender=\"*\"/>\n{policy}\n</policy></busconfig>")).expect("written");
        let out = [Implementation::Daemon, Implementation::Broker]
            .map(|i| read(&p, i, &Here, std::path::Path::new("/")));
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    const SVC: &str = "com.example.Svc";

    fn call_verdicts(policy: &str, interface: Option<&str>) -> [bool; 2] {
        both(policy).map(|p| {
            may_send(
                &p,
                &Peer::user("alice"),
                &Message::call(SVC, interface, "Echo"),
                Some(&[SVC.to_owned()]),
            )
            .allowed
        })
    }

    /// The eight cases of 2026-11-28, run on dbus-daemon 1.16.2 and
    /// dbus-broker 37 (docs/measurements/research-2026-11-27/
    /// policy-cases-and-proxy-results.md): `[daemon, broker]`.
    #[test]
    fn the_measured_cases_come_out_as_each_daemon_answered() {
        let own_all = "<allow own=\"*\"/>";
        let deny_iface = format!("{own_all}<deny send_interface=\"{SVC}\"/>");
        assert_eq!(
            call_verdicts(&deny_iface, Some(SVC)),
            [false, false],
            "case 1, with an interface"
        );
        assert_eq!(
            call_verdicts(&deny_iface, None),
            [false, true],
            "case 1, without one"
        );
        let deny_dest = format!("{own_all}<deny send_destination=\"{SVC}\"/>");
        assert_eq!(
            call_verdicts(&deny_dest, Some(SVC)),
            [false, false],
            "case 1b"
        );
        let prefix = format!(
            "{deny_dest}<allow send_destination_prefix=\"com.other\" send_interface=\"{SVC}\"/>"
        );
        assert_eq!(call_verdicts(&prefix, Some(SVC)), [false, true], "case 2");
        let error = format!("{deny_dest}<allow send_error=\"com.example.Err\"/>");
        assert_eq!(call_verdicts(&error, Some(SVC)), [true, true], "case 3");
        let own = both(&format!("<allow own=\"{SVC}\"/>"));
        assert_eq!(
            own.clone()
                .map(|p| may_own(&p, &Peer::user("alice"), "com.example.Svc.Sub").allowed),
            [false, true],
            "case 4, below"
        );
        assert_eq!(
            own.map(|p| may_own(&p, &Peer::user("alice"), "com.example.Other").allowed),
            [false, false],
            "case 4, other"
        );
        let unknown = both(&format!(
            "{own_all}</policy><policy user=\"no-such-user-xyz\"><deny send_destination=\"{SVC}\"/>"
        ));
        assert_eq!(
            unknown.clone().map(|p| may_send(
                &p,
                &Peer::user("no-such-user-xyz"),
                &Message::call(SVC, Some(SVC), "Echo"),
                Some(&[SVC.to_owned()])
            )
            .allowed),
            [true, true],
            "case 5: the block for an unknown user is dropped"
        );
        assert!(
            unknown[0]
                .notes
                .iter()
                .any(|n| n.text.contains("dropped whole"))
        );
    }

    #[test]
    fn a_rule_naming_a_destination_matches_whoever_owns_it_and_the_rule_is_named() {
        let [d, _] = both(&format!("<deny send_destination=\"{SVC}\"/>"));
        let m = Message::call(":1.7", Some("x.Y"), "Z");
        let v = may_send(
            &d,
            &Peer::user("alice"),
            &m,
            Some(&[":1.7".to_owned(), SVC.to_owned()]),
        );
        assert!(
            !v.allowed,
            "the unique name of a connection that owns the denied name is denied too"
        );
        assert!(v.by.is_some_and(|r| r.text.contains("deny send_destination") && r.line == 4));
        let v = may_send(&d, &Peer::user("alice"), &m, Some(&[":1.7".to_owned()]));
        assert!(v.allowed);
    }

    #[test]
    fn contexts_are_consulted_in_order_and_mandatory_wins() {
        let [d, b] = both(
            "</policy><policy group=\"netdev\"><deny send_destination=\"a.B\"/></policy><policy user=\"root\"><allow send_destination=\"a.B\"/></policy><policy context=\"mandatory\"><deny send_destination=\"a.B\" send_member=\"Kill\" send_interface=\"a.B\"/>",
        );
        let mut root = Peer::user("root");
        root.groups = vec!["netdev".to_owned()];
        for p in [&d, &b] {
            let owns = Some(["a.B".to_owned()]);
            let owns = owns.as_ref().map(<[String; 1]>::as_slice);
            assert!(
                may_send(p, &root, &Message::call("a.B", Some("a.B"), "Look"), owns).allowed,
                "user after group"
            );
            assert!(
                !may_send(p, &root, &Message::call("a.B", Some("a.B"), "Kill"), owns).allowed,
                "mandatory last"
            );
            assert!(
                !may_send(
                    p,
                    &Peer {
                        groups: vec!["netdev".to_owned()],
                        ..Peer::user("alice")
                    },
                    &Message::call("a.B", Some("a.B"), "Look"),
                    owns
                )
                .allowed
            );
        }
    }

    #[test]
    fn a_member_with_no_interface_is_refused_by_dbus_daemon_only() {
        let [d, b] = both("<deny send_member=\"Echo\"/>");
        assert!(d.refused.is_some());
        assert!(b.refused.is_none());
    }

    #[test]
    fn who_may_connect_is_the_last_user_or_group_rule() {
        let [d, _] = both("<deny user=\"*\"/>\n<allow group=\"netdev\"/>");
        assert!(!may_connect(&d, &Peer::user("alice"), "messagebus").allowed);
        assert!(
            may_connect(
                &d,
                &Peer {
                    groups: vec!["netdev".to_owned()],
                    ..Peer::user("alice")
                },
                "messagebus"
            )
            .allowed
        );
    }

    #[test]
    fn at_console_is_said_to_be_unknown() {
        let [d, _] = both("</policy><policy at_console=\"true\"><allow send_destination=\"a.B\"/>");
        let v = may_send(
            &d,
            &Peer::user("alice"),
            &Message::call("a.B", None, "M"),
            None,
        );
        assert!(!v.not_evaluated.is_empty(), "{v:?}");
    }
}
