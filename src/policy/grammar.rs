//! Bus policy files, read as each implementation reads them.
//!
//! Written from dbus-daemon 1.16's `bus/config-parser.c` and dbus-broker
//! 37's `src/launch/config.c` and `policy.c`, as the research read them
//! (T9, sections 1.2 to 1.4). One reading for each implementation: They
//! order an `<includedir>` differently, and dbus-broker drops or changes
//! some rules dbus-daemon keeps. Each rule keeps its file and line, so a
//! verdict can name the rule that decided it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use quick_xml::events::{BytesStart, Event};
use serde::Serialize;

/// Which program reads the policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Implementation {
    Daemon,
    Broker,
}

impl Implementation {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Daemon => "dbus-daemon",
            Self::Broker => "dbus-broker",
        }
    }
}

/// The context a `<policy>` block applies in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Context {
    Default,
    Group(String),
    User(String),
    AtConsole(bool),
    Mandatory,
}

/// What a rule is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Send,
    Receive,
    Own,
    /// Who may connect: `user=` and `group=` rules.
    Connect,
}

/// One `<allow>` or `<deny>`, as it was written and as this implementation
/// takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) struct Rule {
    pub allow: bool,
    pub kind: Kind,
    /// The attributes this implementation uses, by name.
    pub attrs: BTreeMap<String, String>,
    /// Attributes it read and doesn't use, which widen the rule.
    pub ignored: Vec<String>,
    pub file: PathBuf,
    pub line: u32,
    /// The element as written.
    pub text: String,
}

impl Rule {
    pub(crate) fn get(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    pub(crate) fn place(&self) -> String {
        format!("{}:{}", self.file.display(), self.line)
    }
}

/// A `<policy>` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) struct Block {
    pub context: Context,
    pub rules: Vec<Rule>,
    /// Why the whole block was dropped, when it was: A user or group the
    /// machine doesn't have.
    pub dropped: Option<String>,
    pub file: PathBuf,
    pub line: u32,
}

/// A note about the reading: A file skipped, a rule dropped or changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) struct Note {
    pub file: PathBuf,
    pub line: u32,
    pub text: String,
}

/// A bus configuration as one implementation reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) struct Policy {
    pub implementation: Implementation,
    /// The files read, in the order read.
    pub files: Vec<PathBuf>,
    pub blocks: Vec<Block>,
    pub notes: Vec<Note>,
    /// Whether the implementation would refuse to start on it, and why.
    pub refused: Option<String>,
}

const SEND: &[&str] = &[
    "send_interface",
    "send_member",
    "send_error",
    "send_destination",
    "send_destination_prefix",
    "send_path",
    "send_type",
    "send_broadcast",
    "send_requested_reply",
];
const RECEIVE: &[&str] = &[
    "receive_interface",
    "receive_member",
    "receive_error",
    "receive_sender",
    "receive_path",
    "receive_type",
    "receive_requested_reply",
];

/// Whether a user or group exists on this machine, by name.
pub(crate) trait Accounts {
    fn has_user(&self, name: &str) -> bool;
    fn has_group(&self, name: &str) -> bool;
}

/// This machine's accounts, from `/etc/passwd` and `/etc/group`, under
/// a root.
pub(crate) struct Files(pub PathBuf);

fn names_in(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split(':').next())
        .filter(|n| !n.is_empty() && !n.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

impl Accounts for Files {
    fn has_user(&self, name: &str) -> bool {
        name.parse::<u32>().is_ok()
            || names_in(&self.0.join("etc/passwd"))
                .iter()
                .any(|n| n == name)
    }
    fn has_group(&self, name: &str) -> bool {
        name.parse::<u32>().is_ok()
            || names_in(&self.0.join("etc/group"))
                .iter()
                .any(|n| n == name)
    }
}

/// Where the ASCII `byte` is first found at or after `from`. Searched in the
/// bytes, since `from` is the XML reader's offset and may fall inside a
/// character; an ASCII byte is always a character's own, so what's found
/// can cut the text.
pub(crate) fn find_byte(text: &str, from: usize, byte: u8) -> Option<usize> {
    text.as_bytes()
        .get(from..)?
        .iter()
        .position(|b| *b == byte)
        .map(|i| from + i)
}

/// The line `offset` falls on. The offset is the XML reader's, in bytes,
/// and may fall inside a character (a byte-order mark first, for one), so
/// lines are counted in the bytes and the text is never cut there.
pub(crate) fn line_of(text: &str, offset: usize) -> u32 {
    // The pieces between newlines up to the offset: One more than the
    // newlines before it, which is the line's number.
    let line = text.as_bytes()[..offset.min(text.len())]
        .split(|b| *b == b'\n')
        .count();
    u32::try_from(line).unwrap_or(u32::MAX)
}

fn attrs_of(e: &BytesStart<'_>) -> Vec<(String, String)> {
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

struct Reader<'a> {
    implementation: Implementation,
    accounts: &'a dyn Accounts,
    /// Where an absolute path in a file is read from: `/` for this machine,
    /// or a copy of one.
    root: PathBuf,
    out: Policy,
    depth: u32,
    /// The files being read, the outermost first: A file that includes one
    /// of them, itself or through a directory, would be read again and
    /// again, so it's refused, as dbus-daemon refuses a circular inclusion.
    chain: Vec<PathBuf>,
}

impl Reader<'_> {
    fn note(&mut self, file: &Path, line: u32, text: String) {
        self.out.notes.push(Note {
            file: file.to_owned(),
            line,
            text,
        });
    }

    /// A path as the file names it, under the root.
    fn resolve(&self, from: &Path, named: &str) -> PathBuf {
        let p = Path::new(named);
        if p.is_absolute() {
            self.root.join(p.strip_prefix("/").unwrap_or(p))
        } else {
            from.parent().unwrap_or(Path::new("/")).join(p)
        }
    }

    /// What a rule's attributes make it.
    fn kind_of(attrs: &mut BTreeMap<String, String>) -> Option<Kind> {
        let send = attrs.keys().any(|n| SEND.contains(&n.as_str()));
        let receive = attrs.keys().any(|n| RECEIVE.contains(&n.as_str()));
        if send {
            Some(Kind::Send)
        } else if receive {
            Some(Kind::Receive)
        } else if attrs.len() == 1 && attrs.contains_key("eavesdrop") {
            // `<allow eavesdrop="true"/>` alone is a receive rule for every sender.
            attrs.insert("receive_sender".to_owned(), "*".to_owned());
            Some(Kind::Receive)
        } else if attrs.contains_key("own") || attrs.contains_key("own_prefix") {
            Some(Kind::Own)
        } else if attrs.contains_key("user") || attrs.contains_key("group") {
            Some(Kind::Connect)
        } else {
            None
        }
    }

    /// What dbus-broker does to a rule: Drops it, or drops attributes it
    /// doesn't use. `None` when it drops the rule.
    fn as_broker_takes(
        &mut self,
        file: &Path,
        line: u32,
        allow: bool,
        kind: Kind,
        attrs: &mut BTreeMap<String, String>,
    ) -> Option<Vec<String>> {
        let t = attrs
            .get("send_type")
            .or_else(|| attrs.get("receive_type"))
            .map(String::as_str);
        if matches!(t, Some("method_return" | "error")) {
            self.note(
                file,
                line,
                "a rule on replies or errors, which dbus-broker drops".to_owned(),
            );
            return None;
        }
        if !allow && attrs.get("eavesdrop").map(String::as_str) == Some("true") {
            self.note(
                file,
                line,
                "a deny for eavesdroppers, which dbus-broker drops".to_owned(),
            );
            return None;
        }
        let mut ignored = Vec::new();
        for k in [
            "send_destination_prefix",
            "send_error",
            "receive_error",
            "log",
        ] {
            if attrs.remove(k).is_some() {
                ignored.push(k.to_owned());
            }
        }
        let left = attrs
            .keys()
            .any(|k| SEND.contains(&k.as_str()) || RECEIVE.contains(&k.as_str()));
        if !left
            && matches!(kind, Kind::Send | Kind::Receive)
            && ignored.iter().any(|k| k == "send_destination_prefix")
        {
            self.note(
                file,
                line,
                "a rule with only send_destination_prefix, which dbus-broker doesn't know, dropped"
                    .to_owned(),
            );
            return None;
        }
        if !ignored.is_empty() {
            self.note(
                file,
                line,
                format!(
                    "dbus-broker doesn't use {}, so the rest of the rule applies without it",
                    ignored.join(", ")
                ),
            );
        }
        Some(ignored)
    }

    /// The rule of one `<allow>` or `<deny>`, or `None` when this
    /// implementation drops it.
    fn rule(
        &mut self,
        file: &Path,
        line: u32,
        allow: bool,
        given: Vec<(String, String)>,
        text: String,
    ) -> Option<Rule> {
        let mut attrs: BTreeMap<String, String> = given.into_iter().collect();
        let mixes = attrs.keys().any(|n| SEND.contains(&n.as_str()))
            && attrs.keys().any(|n| RECEIVE.contains(&n.as_str()));
        if mixes {
            self.out.refused.get_or_insert_with(|| {
                format!("{}:{line}: a rule mixes send and receive", file.display())
            });
            return None;
        }
        let Some(kind) = Self::kind_of(&mut attrs) else {
            self.note(
                file,
                line,
                "a rule with no attribute either implementation knows, dropped".to_owned(),
            );
            return None;
        };
        let member_alone = |m: &str, i: &str, p: &str| {
            attrs.contains_key(m) && !attrs.contains_key(i) && !attrs.contains_key(p)
        };
        if self.implementation == Implementation::Daemon
            && (member_alone("send_member", "send_interface", "send_path")
                || member_alone("receive_member", "receive_interface", "receive_path"))
        {
            self.out.refused.get_or_insert_with(|| {
                format!("{}:{line}: a member with no interface or path, which dbus-daemon refuses to start on", file.display())
            });
            return None;
        }
        let ignored = if self.implementation == Implementation::Broker {
            self.as_broker_takes(file, line, allow, kind, &mut attrs)?
        } else {
            Vec::new()
        };
        Some(Rule {
            allow,
            kind,
            attrs,
            ignored,
            file: file.to_owned(),
            line,
            text,
        })
    }

    fn context_of(attrs: &[(String, String)]) -> Result<Context, String> {
        let mut found = Vec::new();
        for (k, v) in attrs {
            found.push(match k.as_str() {
                "context" => match v.as_str() {
                    "default" => Context::Default,
                    "mandatory" => Context::Mandatory,
                    other => return Err(format!("context=\"{other}\" isn't default or mandatory")),
                },
                "user" => Context::User(v.clone()),
                "group" => Context::Group(v.clone()),
                "at_console" => Context::AtConsole(v == "true"),
                other => return Err(format!("<policy> doesn't take {other}")),
            });
        }
        match found.as_slice() {
            [one] => Ok(one.clone()),
            _ => {
                Err("<policy> takes exactly one of context, user, group and at_console".to_owned())
            }
        }
    }

    fn open_block(&mut self, path: &Path, line: u32, e: &BytesStart<'_>) -> Option<Block> {
        match Self::context_of(&attrs_of(e)) {
            Ok(context) => {
                let dropped = match &context {
                    Context::User(u) if u != "*" && !self.accounts.has_user(u) => {
                        Some(format!("no user {u} here"))
                    }
                    Context::Group(g) if g != "*" && !self.accounts.has_group(g) => {
                        Some(format!("no group {g} here"))
                    }
                    _ => None,
                };
                Some(Block {
                    context,
                    rules: Vec::new(),
                    dropped,
                    file: path.to_owned(),
                    line,
                })
            }
            Err(why) => {
                self.out
                    .refused
                    .get_or_insert_with(|| format!("{}:{line}: {why}", path.display()));
                None
            }
        }
    }

    fn close_block(&mut self, b: Block) {
        if let Some(why) = &b.dropped {
            self.note(
                &b.file.clone(),
                b.line,
                format!("a block for {why}, dropped whole with its rules"),
            );
        }
        self.out.blocks.push(b);
    }

    /// The text of a file to read, and it put on the chain; or nothing, with
    /// a note of why, when it's too deep, includes itself or can't be read.
    fn enter(&mut self, path: &Path, missing_ok: bool) -> Option<String> {
        if self.depth > 32 {
            self.note(path, 0, "includes nested too deep, not read".to_owned());
            return None;
        }
        let same = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        if self.chain.contains(&same) {
            self.note(
                path,
                0,
                "includes itself, through the files that include it, so it isn't read again"
                    .to_owned(),
            );
            return None;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            if !missing_ok {
                self.note(path, 0, "couldn't be read".to_owned());
            }
            return None;
        };
        self.out.files.push(path.to_owned());
        self.depth += 1;
        self.chain.push(same);
        Some(text)
    }

    fn read_file(&mut self, path: &Path, missing_ok: bool) {
        let Some(text) = self.enter(path, missing_ok) else {
            return;
        };
        let mut reader = quick_xml::Reader::from_str(&text);
        let mut block: Option<Block> = None;
        // An include waiting for its path: Whether it's a directory, and
        // whether a missing file is fine.
        let mut include: Option<(bool, bool)> = None;
        loop {
            let start = usize::try_from(reader.buffer_position()).unwrap_or(0);
            let ev = match reader.read_event() {
                Ok(ev) => ev,
                Err(e) => {
                    self.note(
                        path,
                        line_of(&text, start),
                        format!("not well-formed, the rest skipped: {e}"),
                    );
                    break;
                }
            };
            let at = find_byte(&text, start, b'<').unwrap_or(start);
            let line = line_of(&text, at);
            match ev {
                Event::Eof => break,
                Event::Start(e) if e.name().as_ref() == b"policy" => {
                    block = self.open_block(path, line, &e);
                }
                Event::Empty(e) if e.name().as_ref() == b"policy" => {
                    if let Some(b) = self.open_block(path, line, &e) {
                        self.close_block(b);
                    }
                }
                Event::End(e) if e.name().as_ref() == b"policy" => {
                    if let Some(b) = block.take() {
                        self.close_block(b);
                    }
                }
                Event::Start(e) | Event::Empty(e)
                    if matches!(e.name().as_ref(), b"allow" | b"deny") =>
                {
                    let allow = e.name().as_ref() == b"allow";
                    let end = find_byte(&text, at, b'>').map_or(text.len(), |i| i + 1);
                    let raw = text
                        .get(at..end)
                        .unwrap_or_default()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if let Some(r) = self.rule(path, line, allow, attrs_of(&e), raw)
                        && let Some(b) = block.as_mut()
                    {
                        b.rules.push(r);
                    }
                }
                Event::Start(e) if matches!(e.name().as_ref(), b"include" | b"includedir") => {
                    let attrs = attrs_of(&e);
                    let ignore_missing = attrs
                        .iter()
                        .any(|(k, v)| k == "ignore_missing" && v == "yes");
                    // SELinux's contexts file holds no bus policy.
                    let selinux = attrs
                        .iter()
                        .any(|(k, v)| k == "if_selinux_enabled" && v == "yes");
                    include =
                        (!selinux).then_some((e.name().as_ref() == b"includedir", ignore_missing));
                }
                Event::Text(t) => {
                    if let Some((dir, ignore_missing)) = include.take() {
                        let named = String::from_utf8_lossy(t.as_ref()).trim().to_owned();
                        let target = self.resolve(path, &named);
                        if dir {
                            self.read_dir(&target);
                        } else {
                            self.read_file(&target, ignore_missing);
                        }
                    }
                }
                Event::End(e) if matches!(e.name().as_ref(), b"include" | b"includedir") => {
                    include = None;
                }
                _ => {}
            }
        }
        if let Some(b) = block.take() {
            self.close_block(b);
        }
        self.chain.pop();
        self.depth -= 1;
    }

    /// The `.conf` files of a directory: dbus-broker sorts them; dbus-daemon
    /// takes them as the directory lists them, an order its manual calls
    /// undefined.
    fn read_dir(&mut self, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut names: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| x == "conf")
                    && p.file_name().is_some_and(|n| n.len() > ".conf".len())
            })
            .collect();
        if self.implementation == Implementation::Broker {
            names.sort();
        }
        for p in names {
            self.read_file(&p, false);
        }
    }
}

/// The configuration rooted at `path` as `implementation` reads it, with
/// absolute paths in it read under `root`.
pub(crate) fn read(
    path: &Path,
    implementation: Implementation,
    accounts: &dyn Accounts,
    root: &Path,
) -> Policy {
    let mut r = Reader {
        implementation,
        accounts,
        root: root.to_owned(),
        out: Policy {
            implementation,
            files: Vec::new(),
            blocks: Vec::new(),
            notes: Vec::new(),
            refused: None,
        },
        depth: 0,
        chain: Vec::new(),
    };
    r.read_file(path, false);
    r.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_found_for_an_offset_inside_a_character() {
        // The XML reader's offset can fall inside a byte-order mark.
        assert_eq!(line_of("\u{feff}o<fi", 1), 1);
        assert_eq!(line_of("a\n\u{feff}b", 3), 2);
        assert_eq!(line_of("a\nb", 99), 2);
    }

    /// Found by fuzzing the policy reader: A file that begins with a
    /// byte-order mark and isn't well formed after it.
    #[test]
    fn a_file_with_a_byte_order_mark_and_broken_xml_is_read_without_a_panic() {
        let dir = std::env::temp_dir().join(format!("lamco-dbus-bom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let path = dir.join("bom.conf");
        std::fs::write(&path, b"\xef\xbb\xbfo<fi").expect("written");
        for implementation in [Implementation::Daemon, Implementation::Broker] {
            let _ = read(&path, implementation, &Files(dir.clone()), &dir);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Found by fuzzing again: A rule after a byte-order mark and a broken
    /// element, where the search for `<` started inside the mark.
    #[test]
    fn a_rule_after_a_byte_order_mark_is_read_without_a_panic() {
        let dir = std::env::temp_dir().join(format!("lamco-dbus-bom2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let path = dir.join("bom2.conf");
        std::fs::write(
            &path,
            b"\xef\xbb\xbf  <policy cont\x08xt=\"default\"\n>  <allow own=\"b*\"/>\n</policy>\n",
        )
        .expect("written");
        for implementation in [Implementation::Daemon, Implementation::Broker] {
            let _ = read(&path, implementation, &Files(dir.clone()), &dir);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Found by fuzzing: A file whose `<includedir>` is its own directory,
    /// twice, which read itself again at every level, doubling each time.
    #[test]
    fn a_file_that_includes_itself_is_read_once() {
        let dir = std::env::temp_dir().join(format!("lamco-dbus-self-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let path = dir.join("self.conf");
        let text = format!(
            "<busconfig>\n  <includedir>{d}</includedir>\n  <includedir>{d}</includedir>\n  \
             <policy context=\"default\"><allow own=\"*\"/></policy>\n</busconfig>\n",
            d = dir.display()
        );
        std::fs::write(&path, text).expect("written");
        let started = std::time::Instant::now();
        let policy = read(
            &path,
            Implementation::Daemon,
            &Files(PathBuf::from("/")),
            Path::new("/"),
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(policy.files.len(), 1, "{:?}", policy.files);
        assert!(
            policy
                .notes
                .iter()
                .any(|n| n.text.contains("includes itself")),
            "{:?}",
            policy.notes
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_byte_is_found_from_an_offset_inside_a_character() {
        assert_eq!(find_byte("\u{feff}<a>", 1, b'<'), Some(3));
        assert_eq!(find_byte("abc", 9, b'<'), None);
    }
}
