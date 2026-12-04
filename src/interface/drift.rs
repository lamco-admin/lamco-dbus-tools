//! The drift rules: What changed between two descriptions of a service's
//! interfaces, and whether it breaks a client written for the old one.
//!
//! Taken from dbus-deviation's comparator (`dbusdeviation/interfacecomparator.py`,
//! read at its commit of 2024-02-05), the one published set of rules for a
//! D-Bus interface break, with two of its property signal rules turned
//! round: Its own table says a property that stops emitting
//! `PropertiesChanged` leaves old clients waiting and one that starts
//! doesn't harm them, and its code reports the reverse. These follow what an
//! old client sees. An object that's gone is added, which a pair of XML
//! files can't show and a live tree can.

use serde::Serialize;

use super::{Interface, Member, Node, Property, annotation, is_standard};

/// Whom a change affects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Class {
    /// A client written for the old description can fail against the new.
    Breaking,
    /// Old clients are unaffected; a client written for the new description
    /// can fail against an old service.
    NewClients,
    /// Nothing on the wire changes.
    Info,
}

impl Class {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Breaking => "breaking",
            Self::NewClients => "new clients only",
            Self::Info => "information",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Change {
    /// The finding it belongs to.
    pub id: &'static str,
    pub class: Class,
    /// The object, when the change is to the tree.
    pub path: Option<String>,
    pub interface: String,
    /// `method Name`, `signal Name`, `property Name`, or none for the whole
    /// interface.
    pub member: Option<String>,
    pub detail: String,
}

const ECS: &str = "org.freedesktop.DBus.Property.EmitsChangedSignal";
const NO_REPLY: &str = "org.freedesktop.DBus.Method.NoReply";
const DEPRECATED: &str = "org.freedesktop.DBus.Deprecated";
const C_SYMBOL: &str = "org.freedesktop.DBus.GLib.CSymbol";

struct Out<'a> {
    changes: Vec<Change>,
    interface: &'a str,
}

impl Out<'_> {
    fn push(&mut self, id: &'static str, class: Class, member: Option<String>, detail: String) {
        self.changes.push(Change {
            id,
            class,
            path: None,
            interface: self.interface.to_owned(),
            member,
            detail,
        });
    }
}

fn types(args: &[&super::Arg]) -> String {
    args.iter()
        .map(|a| a.ty.as_str())
        .collect::<Vec<_>>()
        .join("")
}

fn shown(sig: &str) -> String {
    if sig.is_empty() {
        "nothing".to_owned()
    } else {
        format!("({sig})")
    }
}

fn is_true(annotations: &[(String, String)], name: &str) -> bool {
    annotation(annotations, name).is_some_and(|v| v == "true")
}

/// What's said of a method, a signal or a property alike: Deprecation and
/// the C symbol.
fn annotations(out: &mut Out<'_>, what: &str, old: &[(String, String)], new: &[(String, String)]) {
    match (is_true(old, DEPRECATED), is_true(new, DEPRECATED)) {
        (false, true) => out.push(
            "DRIFT-012",
            Class::Info,
            Some(what.to_owned()),
            "deprecated".to_owned(),
        ),
        (true, false) => out.push(
            "DRIFT-012",
            Class::Info,
            Some(what.to_owned()),
            "no longer deprecated".to_owned(),
        ),
        _ => {}
    }
    let (a, b) = (annotation(old, C_SYMBOL), annotation(new, C_SYMBOL));
    if a != b {
        out.push(
            "DRIFT-012",
            Class::Info,
            Some(what.to_owned()),
            format!(
                "its C symbol changed from {} to {}",
                a.unwrap_or("none"),
                b.unwrap_or("none")
            ),
        );
    }
}

/// Renamed arguments: Only where both sides name one, since a name is
/// optional and a library fills one in, as `GLib`'s `arg_1`, where a file
/// leaves it out. `which` is `in `, `out ` or nothing, for a signal's.
fn arg_names(out: &mut Out<'_>, what: &str, which: &str, old: &[&super::Arg], new: &[&super::Arg]) {
    for (i, (a, b)) in old.iter().zip(new).enumerate() {
        if let (Some(x), Some(y)) = (&a.name, &b.name)
            && x != y
        {
            out.push(
                "DRIFT-012",
                Class::Info,
                Some(what.to_owned()),
                format!("{which}argument {} renamed from {x} to {y}", i + 1),
            );
        }
    }
}

fn method(out: &mut Out<'_>, old: &Member, new: &Member) {
    let what = format!("method {}", old.name);
    for dir in ["in", "out"] {
        let (a, b) = (old.args_in(dir), new.args_in(dir));
        if types(&a) == types(&b) {
            arg_names(out, &what, &format!("{dir} "), &a, &b);
        } else {
            out.push(
                "DRIFT-005",
                Class::Breaking,
                Some(what.clone()),
                format!(
                    "it {} {} where it {} {}",
                    if dir == "in" { "takes" } else { "returns" },
                    shown(&types(&b)),
                    if dir == "in" { "took" } else { "returned" },
                    shown(&types(&a))
                ),
            );
        }
    }
    match (
        is_true(&old.annotations, NO_REPLY),
        is_true(&new.annotations, NO_REPLY),
    ) {
        (true, false) => out.push(
            "DRIFT-008",
            Class::Breaking,
            Some(what.clone()),
            "it now replies, where callers sent it without waiting for one".to_owned(),
        ),
        (false, true) => out.push(
            "DRIFT-008",
            Class::Breaking,
            Some(what.clone()),
            "it no longer replies, so callers waiting for one wait until their timeout".to_owned(),
        ),
        _ => {}
    }
    annotations(out, &what, &old.annotations, &new.annotations);
}

fn signal(out: &mut Out<'_>, old: &Member, new: &Member) {
    let what = format!("signal {}", old.name);
    let (a, b): (Vec<_>, Vec<_>) = (old.args.iter().collect(), new.args.iter().collect());
    if types(&a) == types(&b) {
        arg_names(out, &what, "", &a, &b);
    } else {
        out.push(
            "DRIFT-005",
            Class::Breaking,
            Some(what.clone()),
            format!(
                "it carries {} where it carried {}",
                shown(&types(&b)),
                shown(&types(&a))
            ),
        );
    }
    annotations(out, &what, &old.annotations, &new.annotations);
}

/// A property's `EmitsChangedSignal`, its own or its interface's, `true` by
/// default as the specification gives it.
fn ecs<'a>(p: &'a Property, i: &'a Interface) -> &'a str {
    annotation(&p.annotations, ECS)
        .or_else(|| annotation(&i.annotations, ECS))
        .unwrap_or("true")
}

/// How a change of `EmitsChangedSignal` reaches an old client.
fn ecs_change(old: &str, new: &str) -> Option<(Class, &'static str)> {
    let notifies = |v: &str| matches!(v, "true" | "invalidates");
    match (old, new) {
        (a, b) if a == b => None,
        (a, b) if notifies(a) && !notifies(b) => Some((
            Class::Breaking,
            "it stopped emitting PropertiesChanged, so a client waiting for a change never hears of one",
        )),
        ("const", b) if notifies(b) => Some((
            Class::Breaking,
            "it was a constant and now changes, so a client that read it once holds an old value",
        )),
        ("false", b) if notifies(b) => Some((
            Class::NewClients,
            "it started emitting PropertiesChanged: An old client that asks again still works",
        )),
        ("true", "invalidates") => Some((
            Class::Breaking,
            "PropertiesChanged no longer carries its value, only that it changed",
        )),
        ("invalidates", "true") => Some((
            Class::Breaking,
            "PropertiesChanged carries its value among the changed ones instead of naming it as invalidated, \
             where a client may look only at the invalidated list",
        )),
        ("const", "false") => Some((
            Class::Breaking,
            "it was a constant and now changes without saying so",
        )),
        ("false", "const") => Some((Class::NewClients, "it became a constant")),
        _ => Some((Class::Info, "its EmitsChangedSignal changed")),
    }
}

fn property(out: &mut Out<'_>, old: &Property, oi: &Interface, new: &Property, ni: &Interface) {
    let what = format!("property {}", old.name);
    if old.ty != new.ty {
        out.push(
            "DRIFT-006",
            Class::Breaking,
            Some(what.clone()),
            format!("its type is {} where it was {}", new.ty, old.ty),
        );
    }
    if old.access != new.access {
        let widened = new.access == "readwrite" && matches!(old.access.as_str(), "read" | "write");
        out.push(
            if widened { "DRIFT-011" } else { "DRIFT-007" },
            if widened {
                Class::NewClients
            } else {
                Class::Breaking
            },
            Some(what.clone()),
            format!("its access is {} where it was {}", new.access, old.access),
        );
    }
    let (a, b) = (ecs(old, oi), ecs(new, ni));
    if let Some((class, why)) = ecs_change(a, b) {
        out.push(
            if class == Class::Breaking {
                "DRIFT-009"
            } else if class == Class::NewClients {
                "DRIFT-011"
            } else {
                "DRIFT-012"
            },
            class,
            Some(what.clone()),
            format!("EmitsChangedSignal {a} to {b}: {why}"),
        );
    }
    annotations(out, &what, &old.annotations, &new.annotations);
}

fn interface(old: &Interface, new: &Interface) -> Vec<Change> {
    let mut out = Out {
        changes: Vec::new(),
        interface: &old.name,
    };
    for m in &old.methods {
        match new.methods.iter().find(|n| n.name == m.name) {
            Some(n) => method(&mut out, m, n),
            None => out.push(
                "DRIFT-002",
                Class::Breaking,
                Some(format!("method {}", m.name)),
                "removed".to_owned(),
            ),
        }
    }
    for n in new
        .methods
        .iter()
        .filter(|n| !old.methods.iter().any(|m| m.name == n.name))
    {
        out.push(
            "DRIFT-011",
            Class::NewClients,
            Some(format!("method {}", n.name)),
            "added".to_owned(),
        );
    }
    for s in &old.signals {
        match new.signals.iter().find(|n| n.name == s.name) {
            Some(n) => signal(&mut out, s, n),
            None => out.push(
                "DRIFT-003",
                Class::Breaking,
                Some(format!("signal {}", s.name)),
                "removed".to_owned(),
            ),
        }
    }
    for n in new
        .signals
        .iter()
        .filter(|n| !old.signals.iter().any(|s| s.name == n.name))
    {
        out.push(
            "DRIFT-011",
            Class::NewClients,
            Some(format!("signal {}", n.name)),
            "added".to_owned(),
        );
    }
    for p in &old.properties {
        match new.properties.iter().find(|n| n.name == p.name) {
            Some(n) => property(&mut out, p, old, n, new),
            None => out.push(
                "DRIFT-004",
                Class::Breaking,
                Some(format!("property {}", p.name)),
                "removed".to_owned(),
            ),
        }
    }
    for n in new
        .properties
        .iter()
        .filter(|n| !old.properties.iter().any(|p| p.name == n.name))
    {
        out.push(
            "DRIFT-011",
            Class::NewClients,
            Some(format!("property {}", n.name)),
            "added".to_owned(),
        );
    }
    annotations(
        &mut out,
        "the interface",
        &old.annotations,
        &new.annotations,
    );
    out.changes
}

/// Each interface by name, from its first object: An interface is a type,
/// the same wherever it's implemented. The standard ones are left out.
fn by_name(nodes: &[Node]) -> Vec<&Interface> {
    let mut seen: Vec<&Interface> = Vec::new();
    for i in nodes.iter().flat_map(|n| &n.interfaces) {
        if !is_standard(&i.name) && !seen.iter().any(|s| s.name == i.name) {
            seen.push(i);
        }
    }
    seen
}

/// Every difference between `old` and `new`. With `objects`, also the
/// objects that are gone or new, which two live trees can show.
pub(crate) fn compare(old: &[Node], new: &[Node], objects: bool) -> Vec<Change> {
    let (a, b) = (by_name(old), by_name(new));
    let mut changes = Vec::new();
    for i in &a {
        match b.iter().find(|n| n.name == i.name) {
            Some(n) => changes.extend(interface(i, n)),
            None => changes.push(Change {
                id: "DRIFT-001",
                class: Class::Breaking,
                path: None,
                interface: i.name.clone(),
                member: None,
                detail: "removed".to_owned(),
            }),
        }
    }
    for n in b.iter().filter(|n| !a.iter().any(|i| i.name == n.name)) {
        changes.push(Change {
            id: "DRIFT-011",
            class: Class::NewClients,
            path: None,
            interface: n.name.clone(),
            member: None,
            detail: "added".to_owned(),
        });
    }
    if objects {
        let own = |n: &Node| {
            n.interfaces
                .iter()
                .filter(|i| !is_standard(&i.name))
                .map(|i| i.name.clone())
                .collect::<Vec<_>>()
        };
        for o in old.iter().filter(|o| !own(o).is_empty()) {
            if !new.iter().any(|n| n.path == o.path) {
                changes.push(Change {
                    id: "DRIFT-010",
                    class: Class::Breaking,
                    path: Some(o.path.clone()),
                    interface: own(o).join(", "),
                    member: None,
                    detail: "the object is gone, so a client that calls it at its path finds nothing there".to_owned(),
                });
            }
        }
        for n in new.iter().filter(|n| !own(n).is_empty()) {
            if !old.iter().any(|o| o.path == n.path) {
                changes.push(Change {
                    id: "DRIFT-011",
                    class: Class::NewClients,
                    path: Some(n.path.clone()),
                    interface: own(n).join(", "),
                    member: None,
                    detail: "a new object".to_owned(),
                });
            }
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interface::parse;

    fn nodes(xml: &str) -> Vec<Node> {
        parse(xml, "/o").expect("parsed").nodes
    }

    fn one(old: &str, new: &str) -> Vec<(&'static str, Class, String)> {
        let wrap = |body: &str| format!(r#"<node><interface name="a.B">{body}</interface></node>"#);
        compare(&nodes(&wrap(old)), &nodes(&wrap(new)), false)
            .into_iter()
            .map(|c| (c.id, c.class, c.detail))
            .collect()
    }

    #[test]
    fn removals_break_and_additions_need_new_clients() {
        let m = r#"<method name="M"/>"#;
        assert_eq!(one(m, "")[0].0, "DRIFT-002");
        assert_eq!(one("", m)[0].1, Class::NewClients);
        let s = r#"<signal name="S"/>"#;
        assert_eq!(one(s, "")[0].0, "DRIFT-003");
        let p = r#"<property name="P" type="s" access="read"/>"#;
        assert_eq!(one(p, "")[0].0, "DRIFT-004");
        let gone = compare(
            &nodes(r#"<node><interface name="a.B"/></node>"#),
            &nodes("<node/>"),
            false,
        );
        assert_eq!(gone[0].id, "DRIFT-001");
    }

    #[test]
    fn arguments_that_change_break_and_names_dont() {
        let old = r#"<method name="M"><arg name="a" type="s" direction="in"/><arg type="u" direction="out"/></method>"#;
        let renamed = r#"<method name="M"><arg name="b" type="s" direction="in"/><arg type="u" direction="out"/></method>"#;
        let retyped = r#"<method name="M"><arg name="a" type="i" direction="in"/><arg type="u" direction="out"/></method>"#;
        let added = r#"<method name="M"><arg name="a" type="s" direction="in"/><arg type="s" direction="in"/><arg type="u" direction="out"/></method>"#;
        let moved = r#"<method name="M"><arg name="a" type="s" direction="out"/><arg type="u" direction="out"/></method>"#;
        assert_eq!(
            one(old, renamed),
            [(
                "DRIFT-012",
                Class::Info,
                "in argument 1 renamed from a to b".to_owned()
            )]
        );
        // A name on one side only is a library's filling in, not a rename.
        let named_out = r#"<method name="M"><arg name="a" type="s" direction="in"/><arg name="arg_1" type="u" direction="out"/></method>"#;
        let found = one(old, named_out);
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(one(old, retyped)[0].0, "DRIFT-005");
        assert_eq!(one(old, added)[0].0, "DRIFT-005");
        assert_eq!(
            one(old, moved)
                .iter()
                .filter(|c| c.0 == "DRIFT-005")
                .count(),
            2
        );
        let sig = r#"<signal name="S"><arg type="s"/></signal>"#;
        assert_eq!(
            one(
                sig,
                r#"<signal name="S"><arg type="s"/><arg type="b"/></signal>"#
            )[0]
            .0,
            "DRIFT-005"
        );
    }

    #[test]
    fn a_property_s_type_and_access() {
        let p = |t: &str, a: &str| format!(r#"<property name="P" type="{t}" access="{a}"/>"#);
        assert_eq!(one(&p("s", "read"), &p("u", "read"))[0].0, "DRIFT-006");
        assert_eq!(
            one(&p("s", "read"), &p("s", "readwrite"))[0].1,
            Class::NewClients
        );
        assert_eq!(one(&p("s", "readwrite"), &p("s", "read"))[0].0, "DRIFT-007");
        assert_eq!(one(&p("s", "read"), &p("s", "write"))[0].0, "DRIFT-007");
    }

    #[test]
    fn a_reply_that_comes_or_goes_breaks() {
        let quiet = r#"<method name="M"><annotation name="org.freedesktop.DBus.Method.NoReply" value="true"/></method>"#;
        let plain = r#"<method name="M"/>"#;
        assert_eq!(one(plain, quiet)[0].0, "DRIFT-008");
        assert_eq!(one(quiet, plain)[0].0, "DRIFT-008");
    }

    #[test]
    fn the_change_signal_by_what_an_old_client_sees() {
        let p = |v: &str| {
            format!(
                r#"<property name="P" type="s" access="read"><annotation name="org.freedesktop.DBus.Property.EmitsChangedSignal" value="{v}"/></property>"#
            )
        };
        let class = |a: &str, b: &str| one(&p(a), &p(b)).first().map(|c| c.1);
        assert_eq!(class("true", "false"), Some(Class::Breaking));
        assert_eq!(class("invalidates", "const"), Some(Class::Breaking));
        assert_eq!(class("false", "true"), Some(Class::NewClients));
        assert_eq!(class("const", "true"), Some(Class::Breaking));
        assert_eq!(class("true", "invalidates"), Some(Class::Breaking));
        assert_eq!(class("invalidates", "true"), Some(Class::Breaking));
        assert_eq!(class("const", "false"), Some(Class::Breaking));
        assert_eq!(class("false", "const"), Some(Class::NewClients));
        assert_eq!(class("true", "true"), None);
        // The interface's annotation is the property's default.
        let on_interface = |v: &str| {
            format!(
                r#"<node><interface name="a.B"><annotation name="org.freedesktop.DBus.Property.EmitsChangedSignal" value="{v}"/><property name="P" type="s" access="read"/></interface></node>"#
            )
        };
        let c = compare(
            &nodes(&on_interface("true")),
            &nodes(&on_interface("const")),
            false,
        );
        assert_eq!(c[0].id, "DRIFT-009");
    }

    #[test]
    fn deprecation_is_information() {
        let m = r#"<method name="M"/>"#;
        let d = r#"<method name="M"><annotation name="org.freedesktop.DBus.Deprecated" value="true"/></method>"#;
        assert_eq!(
            one(m, d),
            [("DRIFT-012", Class::Info, "deprecated".to_owned())]
        );
    }

    #[test]
    fn a_gone_object_breaks_only_when_trees_are_compared() {
        let old = nodes(
            r#"<node><interface name="a.B"/><node name="x"><interface name="a.C"/></node></node>"#,
        );
        let new = nodes(r#"<node><interface name="a.B"/><interface name="a.C"/></node>"#);
        assert!(compare(&old, &new, false).is_empty());
        let c = compare(&old, &new, true);
        assert_eq!(c[0].id, "DRIFT-010");
        assert_eq!(c[0].path.as_deref(), Some("/o/x"));
    }

    #[test]
    fn the_standard_interfaces_are_left_out() {
        let old = nodes("<node/>");
        let new = nodes(r#"<node><interface name="org.freedesktop.DBus.Peer"/></node>"#);
        assert!(compare(&old, &new, true).is_empty());
    }
}
