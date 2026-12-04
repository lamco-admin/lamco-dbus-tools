//! A service's interfaces: The introspection data model, read from a
//! service's answer or from the XML files a project keeps, and compared
//! by the drift rules.

pub(crate) mod drift;

use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};

/// One object: Its path and the interfaces it has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Node {
    pub path: String,
    pub interfaces: Vec<Interface>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Interface {
    pub name: String,
    pub methods: Vec<Member>,
    pub signals: Vec<Member>,
    pub properties: Vec<Property>,
    pub annotations: Vec<(String, String)>,
}

/// A method or a signal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Member {
    pub name: String,
    pub args: Vec<Arg>,
    pub annotations: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Arg {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub ty: String,
    /// `in` or `out` for a method's; a signal's are always out.
    pub direction: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Property {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    /// `read`, `write` or `readwrite`.
    pub access: String,
    pub annotations: Vec<(String, String)>,
}

impl Member {
    /// A method's arguments in one direction, by type: `in` is the default.
    pub(crate) fn args_in(&self, direction: &str) -> Vec<&Arg> {
        self.args
            .iter()
            .filter(|a| a.direction.as_deref().unwrap_or("in") == direction)
            .collect()
    }
}

/// The value of an annotation, when it's there.
pub(crate) fn annotation<'a>(annotations: &'a [(String, String)], name: &str) -> Option<&'a str> {
    annotations
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// The standard interfaces the D-Bus libraries put on every object, which a
/// project's own XML files leave out.
pub(crate) fn is_standard(name: &str) -> bool {
    matches!(
        name,
        "org.freedesktop.DBus.Introspectable"
            | "org.freedesktop.DBus.Peer"
            | "org.freedesktop.DBus.Properties"
            | "org.freedesktop.DBus.ObjectManager"
    )
}

/// A child's path from its parent's and its `name`, which may be absolute.
pub(crate) fn join(parent: &str, name: &str) -> String {
    if name.starts_with('/') {
        name.to_owned()
    } else if parent == "/" {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

fn attrs(e: &BytesStart<'_>) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .map(|a| {
            (
                String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map(std::borrow::Cow::into_owned)
                    .unwrap_or_default(),
            )
        })
        .collect()
}

fn attr(a: &[(String, String)], key: &str) -> Option<String> {
    a.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

/// What the parser is inside of.
enum Open {
    Node,
    Interface,
    Method,
    Signal,
    Property,
    Arg,
    Other,
}

/// What a document says: The nodes with interfaces, the root's first, and
/// every child node's path, for a walk to ask in turn.
#[derive(Debug, Default)]
pub(crate) struct Parsed {
    pub nodes: Vec<Node>,
    pub children: Vec<String>,
}

/// The parser's state: What it has read, and what it's inside of.
struct Parser {
    out: Parsed,
    stack: Vec<Open>,
    /// The node each open node element stands for: Its index in
    /// `out.nodes`, and its path.
    nodes: Vec<(usize, String)>,
    root: String,
}

impl Parser {
    fn interface(&mut self) -> Option<&mut Interface> {
        let &(n, _) = self.nodes.last()?;
        self.out.nodes[n].interfaces.last_mut()
    }

    fn node(&mut self, name: Option<&str>) -> Open {
        let here = match (self.nodes.last(), name) {
            (None, Some(n)) if n.starts_with('/') => n.to_owned(),
            (None, _) => self.root.clone(),
            (Some((_, parent)), Some(n)) => join(parent, n),
            (Some((_, parent)), None) => parent.clone(),
        };
        if !self.nodes.is_empty() {
            self.out.children.push(here.clone());
        }
        self.out.nodes.push(Node {
            path: here.clone(),
            interfaces: Vec::new(),
        });
        self.nodes.push((self.out.nodes.len() - 1, here));
        Open::Node
    }

    fn member(&mut self, name: Option<String>, signal: bool) -> Open {
        if let Some(i) = self.interface() {
            let m = Member {
                name: name.unwrap_or_default(),
                ..Member::default()
            };
            if signal {
                i.signals.push(m);
            } else {
                i.methods.push(m);
            }
        }
        if signal { Open::Signal } else { Open::Method }
    }

    fn arg(&mut self, arg: Arg) {
        let inside = match self.stack.last() {
            Some(Open::Method) => false,
            Some(Open::Signal) => true,
            _ => return,
        };
        if let Some(i) = self.interface() {
            let list = if inside {
                &mut i.signals
            } else {
                &mut i.methods
            };
            if let Some(m) = list.last_mut() {
                m.args.push(arg);
            }
        }
    }

    fn annotation(&mut self, pair: (String, String)) {
        let on = match self.stack.last() {
            Some(Open::Method) => 0,
            Some(Open::Signal) => 1,
            Some(Open::Property) => 2,
            Some(Open::Interface) => 3,
            _ => return,
        };
        let Some(i) = self.interface() else { return };
        let list = match on {
            0 => i.methods.last_mut().map(|m| &mut m.annotations),
            1 => i.signals.last_mut().map(|m| &mut m.annotations),
            2 => i.properties.last_mut().map(|p| &mut p.annotations),
            _ => Some(&mut i.annotations),
        };
        if let Some(list) = list {
            list.push(pair);
        }
    }

    fn element(&mut self, e: &BytesStart<'_>) -> Open {
        let a = attrs(e);
        let name = attr(&a, "name");
        match e.name().as_ref() {
            b"node" => self.node(name.as_deref()),
            b"interface" => {
                if let Some(&(n, _)) = self.nodes.last() {
                    self.out.nodes[n].interfaces.push(Interface {
                        name: name.unwrap_or_default(),
                        ..Interface::default()
                    });
                }
                Open::Interface
            }
            b"method" => self.member(name, false),
            b"signal" => self.member(name, true),
            b"property" => {
                if let Some(i) = self.interface() {
                    i.properties.push(Property {
                        name: name.unwrap_or_default(),
                        ty: attr(&a, "type").unwrap_or_default(),
                        access: attr(&a, "access").unwrap_or_default(),
                        annotations: Vec::new(),
                    });
                }
                Open::Property
            }
            b"arg" => {
                self.arg(Arg {
                    name,
                    ty: attr(&a, "type").unwrap_or_default(),
                    direction: attr(&a, "direction"),
                });
                Open::Arg
            }
            b"annotation" => {
                self.annotation((
                    name.unwrap_or_default(),
                    attr(&a, "value").unwrap_or_default(),
                ));
                Open::Other
            }
            _ => Open::Other,
        }
    }
}

/// Reads an introspection document for the object at `path`. A root
/// `<node name="...">` with an absolute name gives the path itself.
pub(crate) fn parse(xml: &str, path: &str) -> Result<Parsed, String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut p = Parser {
        out: Parsed::default(),
        stack: Vec::new(),
        nodes: Vec::new(),
        root: path.to_owned(),
    };
    loop {
        match reader
            .read_event()
            .map_err(|e| format!("reading the introspection data: {e}"))?
        {
            Event::Start(e) => {
                let open = p.element(&e);
                p.stack.push(open);
            }
            Event::Empty(e) => {
                if let Open::Node = p.element(&e) {
                    p.nodes.pop();
                }
            }
            Event::End(_) => {
                if let Some(Open::Node) = p.stack.pop() {
                    p.nodes.pop();
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut out = p.out;
    // A child node with nothing inline is only a name to ask for.
    let root = out.nodes.first().map(|n| n.path.clone());
    out.nodes
        .retain(|n| Some(&n.path) == root.as_ref() || !n.interfaces.is_empty());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="com.example.Catalog">
    <annotation name="org.freedesktop.DBus.Property.EmitsChangedSignal" value="false"/>
    <method name="Lookup">
      <arg name="key" type="s" direction="in"/>
      <arg name="value" type="s" direction="out"/>
      <annotation name="org.freedesktop.DBus.Deprecated" value="true"/>
    </method>
    <signal name="Changed"><arg name="key" type="s"/></signal>
    <property name="Size" type="u" access="read">
      <annotation name="org.freedesktop.DBus.Property.EmitsChangedSignal" value="true"/>
    </property>
  </interface>
  <node name="items"/>
  <node name="inline"><interface name="com.example.Item"/></node>
</node>"#;

    #[test]
    fn an_introspection_document_reads_whole() {
        let p = parse(DOC, "/com/example").expect("parsed");
        assert_eq!(p.children, ["/com/example/items", "/com/example/inline"]);
        assert_eq!(p.nodes.len(), 2, "{p:?}");
        let root = &p.nodes[0];
        assert_eq!(root.path, "/com/example");
        let i = &root.interfaces[0];
        assert_eq!(i.name, "com.example.Catalog");
        assert_eq!(
            annotation(
                &i.annotations,
                "org.freedesktop.DBus.Property.EmitsChangedSignal"
            ),
            Some("false")
        );
        let m = &i.methods[0];
        assert_eq!(m.args_in("in")[0].ty, "s");
        assert_eq!(m.args_in("out")[0].name.as_deref(), Some("value"));
        assert_eq!(
            annotation(&m.annotations, "org.freedesktop.DBus.Deprecated"),
            Some("true")
        );
        assert_eq!(i.signals[0].args[0].ty, "s");
        assert_eq!(i.properties[0].access, "read");
        assert_eq!(
            annotation(
                &i.properties[0].annotations,
                "org.freedesktop.DBus.Property.EmitsChangedSignal"
            ),
            Some("true")
        );
        assert_eq!(p.nodes[1].path, "/com/example/inline");
    }

    #[test]
    fn a_root_with_an_absolute_name_is_at_it() {
        let p =
            parse(r#"<node name="/org/x"><interface name="a.B"/></node>"#, "/").expect("parsed");
        assert_eq!(p.nodes[0].path, "/org/x");
    }
}
