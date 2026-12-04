//! Match rules read and applied as a bus applies them to a monitor.
//!
//! The text of a rule is read as the specification's "Match Rules" section
//! gives it: Inside single quotes a backslash is itself and a quote ends the
//! quoting; outside them `\'` is a quote, any other backslash is itself, and
//! a comma ends the value. dbus-broker's `match_copy_value` reads it so.
//! dbus-daemon's `find_value` doesn't, in one case: An unquoted backslash
//! followed by a comma keeps the comma in the value, so the specification's
//! own `arg1=\,` is a different rule there. A rule is read as the bus it's
//! applied for reads it.
//!
//! A rule is applied with a monitor's meaning, which both implementations
//! give the rules of `BecomeMonitor`: The monitor eavesdrops, so a rule with
//! no `destination` takes a message to anyone, not only broadcasts. A
//! well-known name in `sender` or `destination` stands for whoever owned it
//! when the message passed, as dbus-daemon's `connection_is_primary_owner`
//! asks; the caller gives the owners as of that message. A message to a name
//! nobody owns, such as one being started, matches a `destination` of that
//! name as text. Argument keys read the body's top-level values: `argN`
//! a string, `argNpath` a string or object path, `arg0namespace` a string.

use std::collections::BTreeMap;

use crate::transport::wire::{self, Order};

/// The highest argument index a rule may name.
const MAX_ARG: u8 = 63;

/// The bus's own name: The sender of what the bus itself sends.
const BUS: &str = "org.freedesktop.DBus";

/// What a rule asks of one argument.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ArgTest {
    /// `argN`: A string equal to this.
    Equal(String),
    /// `argNpath`: A string or object path equal to this, or either a prefix
    /// of the other that ends in `/`.
    Path(String),
    /// `arg0namespace`: A string that is this, or this then `.` and more.
    Namespace(String),
}

/// One rule, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule {
    reading: Reading,
    kind: Option<u8>,
    sender: Option<String>,
    interface: Option<String>,
    member: Option<String>,
    path: Option<String>,
    path_namespace: Option<String>,
    destination: Option<String>,
    args: BTreeMap<u8, ArgTest>,
}

/// Whose reading of a rule: The specification's, or a bus's where it
/// differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reading {
    /// As the specification gives it, for a rule whose bus isn't known.
    Specification,
    /// dbus-daemon 1.16's: An unquoted backslash keeps what follows it, a
    /// comma too (`find_value`), and the `NameAcquired` for a name nobody
    /// owned is sent before its owner is recorded, so it isn't to the name
    /// (`bus_service_add_owner`).
    DbusDaemon,
    /// dbus-broker 37's: Its text read as the specification gives it;
    /// `destination` read but never tested (`match_keys_match_metadata`
    /// tests every key but it), so a rule with one takes messages to anyone;
    /// and `path_namespace='/'` holding only `/` itself, since
    /// `match_string_prefix` has no case for the root as dbus-daemon has.
    DbusBroker,
    /// dbus-broker's before 37, as dbus-broker 37's, and with the flaw its
    /// commit f805f41 fixed: For every `argN` it checked the type of the
    /// zeroth argument and compared the Nth, and for `argNpath` it compared
    /// the rule's path as a start of the Nth argument or the zeroth argument
    /// as a start of the rule's path. Ubuntu 24.04 ships dbus-broker 35.
    DbusBrokerBefore37,
}

impl Reading {
    /// dbus-broker's, of any version.
    fn is_broker(self) -> bool {
        matches!(self, Self::DbusBroker | Self::DbusBrokerBefore37)
    }
}

/// Each `key=value` of a rule's text, values unquoted.
fn pairs(text: &str, reading: Reading) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let (key, after) = rest
            .split_once('=')
            .ok_or_else(|| format!("`{rest}` has no value: A rule is key=value pairs"))?;
        let key = key.trim();
        if key.is_empty() {
            return Err("a pair has no key before its `=`".to_owned());
        }
        let mut value = String::new();
        let mut quoted = false;
        let mut escaped = false;
        let mut end = after.len();
        for (i, c) in after.char_indices() {
            if escaped {
                escaped = false;
                // A backslash counts only before a quote; otherwise it's
                // itself. dbus-daemon then keeps whatever follows as it is;
                // dbus-broker and the specification read it afresh, so a
                // comma ends the value and a backslash may escape a quote.
                if c == '\'' {
                    value.push(c);
                    continue;
                }
                value.push('\\');
                if reading == Reading::DbusDaemon {
                    value.push(c);
                    continue;
                }
                match c {
                    ',' => {
                        end = i + 1;
                        break;
                    }
                    '\\' => escaped = true,
                    _ => value.push(c),
                }
            } else if quoted {
                if c == '\'' {
                    quoted = false;
                } else {
                    value.push(c);
                }
            } else {
                match c {
                    '\'' => quoted = true,
                    '\\' => escaped = true,
                    ',' => {
                        end = i + 1;
                        break;
                    }
                    _ => value.push(c),
                }
            }
        }
        if quoted {
            return Err(format!("the value of `{key}` has an unclosed quote"));
        }
        if escaped {
            value.push('\\');
        }
        out.push((key.to_owned(), value));
        rest = after[end.min(after.len())..].trim_start();
    }
    Ok(out)
}

fn kind_of(value: &str) -> Result<u8, String> {
    match value {
        "method_call" => Ok(1),
        "method_return" => Ok(2),
        "error" => Ok(3),
        "signal" => Ok(4),
        other => Err(format!(
            "`type='{other}'` isn't a message type: signal, method_call, method_return or error"
        )),
    }
}

/// An object path as the specification defines one.
fn is_path(p: &str) -> bool {
    p == "/"
        || (p.starts_with('/')
            && !p.ends_with('/')
            && p[1..].split('/').all(|e| {
                !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            }))
}

/// `argN`, `argNpath` and the index, or none for another key.
fn arg_key(key: &str) -> Option<(u8, bool)> {
    let digits = key.strip_prefix("arg")?;
    let (digits, path) = match digits.strip_suffix("path") {
        Some(d) => (d, true),
        None => (digits, false),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.len() > 2 {
        return None;
    }
    digits.parse().ok().map(|n| (n, path))
}

impl Rule {
    /// A rule from its text, refused as the bus would refuse it: An unknown
    /// key, a key given twice, a value that isn't what its key takes, both
    /// `path` and `path_namespace`, or an argument past 63 or tested twice.
    pub(crate) fn parse(text: &str, reading: Reading) -> Result<Self, String> {
        let mut rule = Self {
            reading,
            kind: None,
            sender: None,
            interface: None,
            member: None,
            path: None,
            path_namespace: None,
            destination: None,
            args: BTreeMap::new(),
        };
        let bad = |why: String| format!("the match rule `{text}`: {why}");
        for (key, value) in pairs(text, reading).map_err(bad)? {
            let once = |slot: &mut Option<String>, value: String| {
                if slot.is_some() {
                    return Err(bad(format!("`{key}` is given twice")));
                }
                *slot = Some(value);
                Ok(())
            };
            match key.as_str() {
                "type" => {
                    if rule.kind.is_some() {
                        return Err(bad("`type` is given twice".to_owned()));
                    }
                    rule.kind = Some(kind_of(&value).map_err(bad)?);
                }
                "sender" => once(&mut rule.sender, value)?,
                "interface" => once(&mut rule.interface, value)?,
                "member" => once(&mut rule.member, value)?,
                "destination" => once(&mut rule.destination, value)?,
                "path" | "path_namespace" => {
                    if !is_path(&value) {
                        return Err(bad(format!("`{value}` isn't an object path")));
                    }
                    if key == "path" {
                        once(&mut rule.path, value)?;
                    } else {
                        once(&mut rule.path_namespace, value)?;
                    }
                }
                "eavesdrop" => {
                    // A monitor eavesdrops whatever the rule says.
                    if value != "true" && value != "false" {
                        return Err(bad(format!(
                            "`eavesdrop='{value}'` is neither true nor false"
                        )));
                    }
                }
                "arg0namespace" => {
                    if rule.args.insert(0, ArgTest::Namespace(value)).is_some() {
                        return Err(bad("argument 0 is tested twice".to_owned()));
                    }
                }
                other => {
                    let (n, path) = arg_key(other)
                        .ok_or_else(|| bad(format!("`{other}` isn't a key a rule takes")))?;
                    if n > MAX_ARG {
                        return Err(bad(format!("`{other}`: An argument's index is 0 to 63")));
                    }
                    let check = if path {
                        ArgTest::Path(value)
                    } else {
                        ArgTest::Equal(value)
                    };
                    if rule.args.insert(n, check).is_some() {
                        return Err(bad(format!("argument {n} is tested twice")));
                    }
                }
            }
        }
        if rule.path.is_some() && rule.path_namespace.is_some() {
            return Err(bad(
                "`path` and `path_namespace` can't both be given".to_owned()
            ));
        }
        Ok(rule)
    }

    /// How many of a body's top-level values this rule reads.
    /// Whether the rule names a `destination`, which dbus-broker never
    /// applies.
    pub(crate) fn has_destination(&self) -> bool {
        self.destination.is_some()
    }

    pub(crate) fn reading(&self) -> Reading {
        self.reading
    }

    pub(crate) fn args_needed(&self) -> usize {
        self.args
            .keys()
            .next_back()
            .map_or(0, |n| usize::from(*n) + 1)
    }

    /// Whether this rule takes `m`. `owner` gives the unique name that
    /// owned a well-known name when `m` passed, if any did.
    pub(crate) fn takes(&self, m: &Seen, owner: &dyn Fn(&str) -> Option<String>) -> bool {
        if self.kind.is_some_and(|k| k != m.kind) {
            return false;
        }
        let equal = |want: &Option<String>, got: &Option<String>| match want {
            None => true,
            Some(w) => got.as_deref() == Some(w.as_str()),
        };
        if !equal(&self.interface, &m.interface)
            || !equal(&self.member, &m.member)
            || !equal(&self.path, &m.path)
        {
            return false;
        }
        if let Some(sender) = &self.sender
            && !names_one(sender, m.sender.as_deref(), owner)
        {
            return false;
        }
        if let Some(destination) = &self.destination
            && !self.reading.is_broker()
            && !addressed_to(destination, m.destination.as_deref(), owner)
        {
            return false;
        }
        if let Some(ns) = &self.path_namespace
            && !m
                .path
                .as_deref()
                .is_some_and(|p| within(p, ns, self.reading))
        {
            return false;
        }
        if self.reading == Reading::DbusBrokerBefore37 {
            return self.args.iter().all(|(n, test)| {
                arg_passes_before_37(test, m.args.first(), m.args.get(usize::from(*n)))
            });
        }
        self.args
            .iter()
            .all(|(n, test)| arg_passes(test, m.args.get(usize::from(*n))))
    }
}

fn arg_passes(test: &ArgTest, arg: Option<&Arg>) -> bool {
    let Some(a) = arg else { return false };
    let value = a.text.as_deref();
    match test {
        ArgTest::Equal(want) => a.code == 's' && value == Some(want.as_str()),
        ArgTest::Path(want) => {
            (a.code == 's' || a.code == 'o') && value.is_some_and(|got| arg_path(got, want))
        }
        ArgTest::Namespace(want) => {
            a.code == 's'
                && value.is_some_and(|got| {
                    got == want
                        || got
                            .strip_prefix(want.as_str())
                            .is_some_and(|r| r.starts_with('.'))
                })
        }
    }
}

/// An argument test as dbus-broker before 37 made it
/// (`match_keys_match_metadata`): The type looked at is the zeroth
/// argument's, whatever argument the rule names, and a path's prefix is
/// taken one way from the named argument and the other way from the zeroth.
fn arg_passes_before_37(test: &ArgTest, zeroth: Option<&Arg>, arg: Option<&Arg>) -> bool {
    let Some(a) = arg else { return false };
    match test {
        ArgTest::Equal(want) => {
            zeroth.is_some_and(|z| z.code == 's') && a.text.as_deref() == Some(want.as_str())
        }
        ArgTest::Path(want) => {
            a.text.as_deref().is_some_and(|got| path_prefix(got, want))
                || zeroth
                    .and_then(|z| z.text.as_deref())
                    .is_some_and(|z| path_prefix(want, z))
        }
        ArgTest::Namespace(_) => arg_passes(test, arg),
    }
}

/// `prefix` is all of `string`, or a start of it that ends in `/`: dbus-broker's
/// `match_string_prefix` with `/` as the delimiter, included.
fn path_prefix(string: &str, prefix: &str) -> bool {
    string == prefix || (prefix.ends_with('/') && string.starts_with(prefix))
}

/// Whether a message to `to` is addressed to what the rule's `destination`
/// names. To the bus, or to a name nobody owns, it's compared as text.
fn addressed_to(want: &str, to: Option<&str>, owner: &dyn Fn(&str) -> Option<String>) -> bool {
    let Some(to) = to else { return false };
    let recipient = if to == BUS || to.starts_with(':') {
        Some(to.to_owned())
    } else {
        owner(to)
    };
    match recipient.as_deref() {
        None | Some(BUS) => want == to,
        Some(unique) => names_one(want, Some(unique), owner),
    }
}

/// Whether the rule's name `want` names the connection `unique`: The same
/// unique name, or a well-known name `unique` owned then. What the bus
/// sends itself is named only by the bus's name.
fn names_one(want: &str, unique: Option<&str>, owner: &dyn Fn(&str) -> Option<String>) -> bool {
    match unique {
        None | Some(BUS) => want == BUS,
        Some(u) if want.starts_with(':') => want == u,
        Some(u) => want != BUS && owner(want).as_deref() == Some(u),
    }
}

/// `path` is `ns`, or under it. `/` holds every path, as the specification
/// and dbus-daemon have it, except on dbus-broker.
fn within(path: &str, ns: &str, reading: Reading) -> bool {
    (ns == "/" && !reading.is_broker())
        || path
            .strip_prefix(ns)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `argNpath`: Equal, or one a prefix of the other where the shorter ends
/// in `/`.
fn arg_path(got: &str, want: &str) -> bool {
    match got.len().cmp(&want.len()) {
        std::cmp::Ordering::Less => got.ends_with('/') && want.starts_with(got),
        std::cmp::Ordering::Greater => want.ends_with('/') && got.starts_with(want),
        std::cmp::Ordering::Equal => got == want,
    }
}

/// One top-level value of a body: Its type's first character, and its text
/// when it's a string, object path or signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Arg {
    pub code: char,
    pub text: Option<String>,
}

/// What a rule reads of a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub kind: u8,
    pub sender: Option<String>,
    pub destination: Option<String>,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub args: Vec<Arg>,
}

impl Seen {
    /// A message from its bytes, with its first `args` top-level values.
    pub(crate) fn of(bytes: &[u8], args: usize) -> Option<Self> {
        let h = wire::parse(bytes).ok()?;
        let text = |code: u8| h.text(code).map(ToOwned::to_owned);
        let mut seen = Self {
            kind: h.kind,
            sender: text(7),
            destination: text(6),
            path: text(1),
            interface: text(2),
            member: text(3),
            args: Vec::new(),
        };
        if args > 0 {
            let body = bytes.get(h.body_offset..)?;
            let signature = h.text(8).unwrap_or("");
            seen.args = top_level(body, signature, h.order, args);
        }
        Some(seen)
    }
}

/// The first `want` top-level values of a body. A value that can't be read
/// ends the list there, and the rules asking for it don't match.
fn top_level(body: &[u8], signature: &str, order: Order, want: usize) -> Vec<Arg> {
    let sig = signature.as_bytes();
    let mut out = Vec::new();
    let (mut si, mut pos) = (0usize, 0usize);
    while out.len() < want && si < sig.len() {
        let code = char::from(sig[si]);
        let text = match code {
            's' | 'o' => string_at(body, &mut pos, order),
            'g' => signature_at(body, &mut pos),
            _ => None,
        };
        if text.is_some() {
            si += 1;
        } else if matches!(code, 's' | 'o' | 'g')
            || skip(sig, &mut si, body, &mut pos, order, 0).is_none()
        {
            break;
        }
        out.push(Arg { code, text });
    }
    out
}

fn align(pos: usize, to: usize) -> usize {
    pos.div_ceil(to) * to
}

fn u32_at(body: &[u8], at: usize, order: Order) -> Option<u32> {
    let b: [u8; 4] = body.get(at..at + 4)?.try_into().ok()?;
    Some(match order {
        Order::Little => u32::from_le_bytes(b),
        Order::Big => u32::from_be_bytes(b),
    })
}

fn string_at(body: &[u8], pos: &mut usize, order: Order) -> Option<String> {
    let at = align(*pos, 4);
    let len = usize::try_from(u32_at(body, at, order)?).ok()?;
    let text = body.get(at + 4..at + 4 + len)?;
    *pos = at + 4 + len + 1;
    String::from_utf8(text.to_vec()).ok()
}

fn signature_at(body: &[u8], pos: &mut usize) -> Option<String> {
    let len = usize::from(*body.get(*pos)?);
    let text = body.get(*pos + 1..*pos + 1 + len)?;
    *pos += len + 2;
    String::from_utf8(text.to_vec()).ok()
}

/// The alignment of a type by its first character.
fn alignment(code: u8) -> usize {
    match code {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

/// Moves `si` past one complete type of `sig` without reading data.
fn skip_signature(sig: &[u8], si: &mut usize, depth: u8) -> Option<()> {
    if depth > 64 {
        return None;
    }
    let c = *sig.get(*si)?;
    *si += 1;
    match c {
        b'a' => skip_signature(sig, si, depth + 1),
        b'(' | b'{' => {
            let close = if c == b'(' { b')' } else { b'}' };
            while *sig.get(*si)? != close {
                skip_signature(sig, si, depth + 1)?;
            }
            *si += 1;
            Some(())
        }
        _ => Some(()),
    }
}

/// Moves `si` past one complete type and `pos` past its value.
fn skip(
    sig: &[u8],
    si: &mut usize,
    body: &[u8],
    pos: &mut usize,
    order: Order,
    depth: u8,
) -> Option<()> {
    if depth > 64 {
        return None;
    }
    let c = *sig.get(*si)?;
    let fixed = |size: usize, pos: &mut usize| -> Option<()> {
        let at = align(*pos, size);
        body.get(at..at + size)?;
        *pos = at + size;
        Some(())
    };
    match c {
        b'y' => fixed(1, pos)?,
        b'n' | b'q' => fixed(2, pos)?,
        b'b' | b'i' | b'u' | b'h' => fixed(4, pos)?,
        b'x' | b't' | b'd' => fixed(8, pos)?,
        b's' | b'o' => {
            string_at(body, pos, order)?;
        }
        b'g' => {
            signature_at(body, pos)?;
        }
        b'v' => {
            let inner = signature_at(body, pos)?;
            let mut isi = 0;
            skip(inner.as_bytes(), &mut isi, body, pos, order, depth + 1)?;
        }
        b'a' => {
            let at = align(*pos, 4);
            let len = usize::try_from(u32_at(body, at, order)?).ok()?;
            let element = *sig.get(*si + 1)?;
            let start = align(at + 4, alignment(element));
            body.get(start..start + len)?;
            *pos = start + len;
            *si += 1;
            return skip_signature(sig, si, depth + 1);
        }
        b'(' | b'{' => {
            *pos = align(*pos, 8);
            let close = if c == b'(' { b')' } else { b'}' };
            *si += 1;
            while *sig.get(*si)? != close {
                skip(sig, si, body, pos, order, depth + 1)?;
            }
        }
        _ => return None,
    }
    *si += 1;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(code: char, text: &str) -> Arg {
        Arg {
            code,
            text: Some(text.to_owned()),
        }
    }

    fn signal(path: &str, args: Vec<Arg>) -> Seen {
        Seen {
            kind: 4,
            sender: Some(":1.5".to_owned()),
            path: Some(path.to_owned()),
            interface: Some("com.example.Feed".to_owned()),
            member: Some("Tick".to_owned()),
            args,
            ..Seen::default()
        }
    }

    fn nobody(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn values_are_unquoted_as_the_specification_gives_them() {
        // The specification's own two spellings of one rule.
        for text in [
            r"arg0=''\''',arg1='\',arg2=',',arg3='\\'",
            r"arg0=\',arg1=\,arg2=',',arg3=\\",
        ] {
            let p = pairs(text, Reading::Specification).expect("pairs");
            let values: Vec<&str> = p.iter().map(|(_, v)| v.as_str()).collect();
            assert_eq!(values, ["'", "\\", ",", "\\\\"], "{text}");
        }
    }

    #[test]
    fn dbus_daemon_keeps_what_follows_an_unquoted_backslash() {
        // find_value in dbus-daemon's bus/signals.c: The backslash escapes
        // only a quote, and whatever else follows it is kept, a comma too.
        let p = pairs(r"arg0=\',arg1=\,arg2=',',arg3=\\", Reading::DbusDaemon).expect("pairs");
        let values: Vec<&str> = p.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["'", r"\,arg2=,", r"\\"]);
        // Quoted, the specification's first spelling reads the same on both.
        let quoted = pairs(
            r"arg0=''\''',arg1='\',arg2=',',arg3='\\'",
            Reading::DbusDaemon,
        )
        .expect("pairs");
        let values: Vec<&str> = quoted.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["'", "\\", ",", r"\\"]);
        // A second backslash: dbus-daemon keeps it, so the quote after it
        // opens a quoted part; read afresh, it escapes the quote.
        let daemon = pairs(r"arg0=\\'x'", Reading::DbusDaemon).expect("pairs");
        assert_eq!(daemon[0].1, r"\\x");
        let spec = pairs(r"arg0=\\'x", Reading::Specification).expect("pairs");
        assert_eq!(spec[0].1, r"\'x");
    }

    #[test]
    fn a_rule_the_bus_would_refuse_is_refused() {
        for text in [
            "type='bogus'",
            "flavour='x'",
            "sender='a',sender='b'",
            "path='/a',path_namespace='/a'",
            "path='a/b'",
            "arg64='x'",
            "arg0='x',arg0path='/x/'",
            "arg0namespace='a',arg0='a'",
            "member='x",
            "eavesdrop='maybe'",
        ] {
            assert!(Rule::parse(text, Reading::Specification).is_err(), "{text}");
        }
        assert!(
            Rule::parse(
                "type='signal',eavesdrop='true',arg63='x'",
                Reading::Specification
            )
            .is_ok()
        );
    }

    #[test]
    fn dbus_broker_before_37_looks_at_the_zeroth_argument_s_type_for_every_arg() {
        // The signal the filter test sends: An object path, then a string.
        let tick = signal("/feed/a", vec![arg('o', "/aa/bb/cc"), arg('s', "beta")]);
        let rule = |reading| Rule::parse("arg1='beta'", reading).expect("a rule");
        assert!(rule(Reading::DbusBroker).takes(&tick, &nobody));
        assert!(rule(Reading::DbusDaemon).takes(&tick, &nobody));
        assert!(!rule(Reading::DbusBrokerBefore37).takes(&tick, &nobody));
        // A string first, and every version takes it.
        let plain = signal("/feed/a", vec![arg('s', "alpha"), arg('s', "beta")]);
        assert!(rule(Reading::DbusBrokerBefore37).takes(&plain, &nobody));
        // And the Nth argument's own type isn't looked at: An object path
        // second, after a string, is compared as text.
        let as_path = signal("/feed/a", vec![arg('s', "alpha"), arg('o', "/x")]);
        let path_rule = Rule::parse("arg1='/x'", Reading::DbusBrokerBefore37).expect("a rule");
        assert!(path_rule.takes(&as_path, &nobody));
        assert!(
            !Rule::parse("arg1='/x'", Reading::DbusBroker)
                .expect("a rule")
                .takes(&as_path, &nobody)
        );
    }

    #[test]
    fn dbus_broker_before_37_takes_an_arg_path_from_the_zeroth_argument_one_way() {
        let rule = |reading| Rule::parse("arg1path='/aa/bb/'", reading).expect("a rule");
        // The rule's path starts the first argument: Every version.
        let under = signal("/feed/a", vec![arg('s', "x"), arg('s', "/aa/bb/cc")]);
        assert!(rule(Reading::DbusBroker).takes(&under, &nobody));
        assert!(rule(Reading::DbusBrokerBefore37).takes(&under, &nobody));
        // The first argument starts the rule's path: 37 compares the first
        // argument, before 37 the zeroth.
        let above = signal("/feed/a", vec![arg('s', "x"), arg('s', "/aa/")]);
        assert!(rule(Reading::DbusBroker).takes(&above, &nobody));
        assert!(!rule(Reading::DbusBrokerBefore37).takes(&above, &nobody));
        let zeroth_above = signal("/feed/a", vec![arg('s', "/aa/"), arg('s', "x")]);
        assert!(!rule(Reading::DbusBroker).takes(&zeroth_above, &nobody));
        assert!(rule(Reading::DbusBrokerBefore37).takes(&zeroth_above, &nobody));
    }

    #[test]
    fn path_namespace_holds_the_path_and_what_is_under_it_only() {
        // The specification's example.
        let rule = Rule::parse("path_namespace='/com/example/foo'", Reading::Specification)
            .expect("a rule");
        assert!(rule.takes(&signal("/com/example/foo", vec![]), &nobody));
        assert!(rule.takes(&signal("/com/example/foo/bar", vec![]), &nobody));
        assert!(!rule.takes(&signal("/com/example/foobar", vec![]), &nobody));
        let all = Rule::parse("path_namespace='/'", Reading::Specification).expect("a rule");
        assert!(all.takes(&signal("/a/b", vec![]), &nobody));
    }

    #[test]
    fn an_argument_path_matches_as_the_specification_gives_it() {
        // The specification's example: arg0path='/aa/bb/'.
        let rule = Rule::parse("arg0path='/aa/bb/'", Reading::Specification).expect("a rule");
        for yes in ["/", "/aa/", "/aa/bb/", "/aa/bb/cc/", "/aa/bb/cc"] {
            assert!(
                rule.takes(&signal("/x", vec![arg('s', yes)]), &nobody),
                "{yes}"
            );
        }
        for no in ["/aa/b", "/aa", "/aa/bb"] {
            assert!(
                !rule.takes(&signal("/x", vec![arg('s', no)]), &nobody),
                "{no}"
            );
        }
        assert!(rule.takes(&signal("/x", vec![arg('o', "/aa/bb/cc")]), &nobody));
        // argN alone takes only a string.
        let plain = Rule::parse("arg0='/aa'", Reading::Specification).expect("a rule");
        assert!(!plain.takes(&signal("/x", vec![arg('o', "/aa")]), &nobody));
    }

    #[test]
    fn a_namespace_argument_takes_the_name_and_those_under_it() {
        let rule = Rule::parse(
            "arg0namespace='com.example.backend1'",
            Reading::Specification,
        )
        .expect("a rule");
        let takes = |s: &str| rule.takes(&signal("/x", vec![arg('s', s)]), &nobody);
        assert!(takes("com.example.backend1"));
        assert!(takes("com.example.backend1.foo"));
        assert!(!takes("com.example.backend10"));
        assert!(!rule.takes(&signal("/x", vec![]), &nobody));
    }

    #[test]
    fn a_well_known_name_stands_for_its_owner_when_the_message_passed() {
        let rule =
            Rule::parse("sender='com.example.Feed'", Reading::Specification).expect("a rule");
        let owned = |n: &str| (n == "com.example.Feed").then(|| ":1.5".to_owned());
        assert!(rule.takes(&signal("/x", vec![]), &owned));
        assert!(!rule.takes(&signal("/x", vec![]), &nobody));
        let mut call = signal("/x", vec![]);
        call.kind = 1;
        call.destination = Some("com.example.Feed".to_owned());
        let to = Rule::parse("destination=':1.5'", Reading::Specification).expect("a rule");
        assert!(to.takes(&call, &owned));
        // Nobody owns it, as while it's being started: Compared as text.
        let by_name =
            Rule::parse("destination='com.example.Feed'", Reading::Specification).expect("a rule");
        assert!(by_name.takes(&call, &nobody));
        assert!(!to.takes(&call, &nobody));
        // What the bus sends is named only by the bus's name.
        let mut from_bus = signal("/org/freedesktop/DBus", vec![]);
        from_bus.sender = Some(BUS.to_owned());
        let bus_rule =
            Rule::parse("sender='org.freedesktop.DBus'", Reading::Specification).expect("a rule");
        assert!(bus_rule.takes(&from_bus, &nobody));
    }

    #[test]
    fn a_monitor_s_rule_without_a_destination_takes_unicast_messages_too() {
        let rule =
            Rule::parse("interface='com.example.Feed'", Reading::Specification).expect("a rule");
        let mut call = signal("/x", vec![]);
        call.kind = 1;
        call.destination = Some(":1.9".to_owned());
        assert!(rule.takes(&call, &nobody));
    }

    #[test]
    fn top_level_values_are_read_past_values_of_other_types() {
        // (u a{sv} s o), little-endian: A number, a dictionary holding a
        // variant, then a string and a path.
        let mut b: Vec<u8> = Vec::new();
        b.extend(7u32.to_le_bytes());
        let len_at = b.len();
        b.extend(0u32.to_le_bytes());
        let start = b.len().div_ceil(8) * 8;
        b.resize(start, 0);
        b.extend(1u32.to_le_bytes());
        b.extend(b"k\0");
        b.push(1);
        b.extend(b"u\0");
        b.resize(b.len().div_ceil(4) * 4, 0);
        b.extend(9u32.to_le_bytes());
        let array_len = u32::try_from(b.len() - start).expect("small");
        b[len_at..len_at + 4].copy_from_slice(&array_len.to_le_bytes());
        b.resize(b.len().div_ceil(4) * 4, 0);
        b.extend(3u32.to_le_bytes());
        b.extend(b"abc\0");
        b.extend(2u32.to_le_bytes());
        b.extend(b"/p\0");
        let args = top_level(&b, "ua{sv}so", Order::Little, 4);
        assert_eq!(args.len(), 4);
        assert_eq!(args[0].text, None);
        assert_eq!(args[2], arg('s', "abc"));
        assert_eq!(args[3], arg('o', "/p"));
    }
}
