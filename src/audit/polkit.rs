//! polkit's action files and its rules files, as files.
//!
//! An action's implicit authorizations say who is granted it without a
//! rule deciding: Any client, one in an inactive local session, one in an
//! active local session. Rules are JavaScript, which only polkit itself
//! evaluates exactly, so they're listed with whether they could be read,
//! not evaluated (T9, sections 4.1 and 4.2).

use std::path::{Path, PathBuf};

use quick_xml::events::Event;

use crate::policy::grammar::{find_byte, line_of};
use serde::{Deserialize, Serialize};

/// The directories polkit 126 and later read actions from.
pub(crate) const ACTION_DIRS: &[&str] = &[
    "etc/polkit-1/actions",
    "run/polkit-1/actions",
    "usr/local/share/polkit-1/actions",
    "usr/share/polkit-1/actions",
];

/// The directories rules are read from, in polkit's order.
pub(crate) const RULE_DIRS: &[&str] = &[
    "etc/polkit-1/rules.d",
    "run/polkit-1/rules.d",
    "usr/local/share/polkit-1/rules.d",
    "usr/share/polkit-1/rules.d",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Action {
    pub id: String,
    /// `no`, `yes`, `auth_self`, `auth_admin` or a `_keep` form; `None` when
    /// the file doesn't say.
    pub allow_any: Option<String>,
    pub allow_inactive: Option<String>,
    pub allow_active: Option<String>,
    pub annotations: Vec<(String, String)>,
    pub file: PathBuf,
    pub line: u32,
}

/// A rules file: Whether it could be read, and the action ids it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RulesFile {
    pub path: PathBuf,
    pub readable: bool,
    pub lines: usize,
    /// Each `action.id == "..."` it compares against.
    pub names_actions: Vec<String>,
    /// Whether it calls `polkit.spawn`, which runs a program to decide.
    pub spawns: bool,
}

/// A directory that exists but couldn't be listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Unreadable {
    pub path: PathBuf,
    pub why: String,
}

/// The actions of one `.policy` file.
pub(crate) fn actions_of(path: &Path) -> Vec<Action> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut r = quick_xml::Reader::from_str(&text);
    let mut out = Vec::new();
    let mut current: Option<Action> = None;
    let mut field: Option<String> = None;
    loop {
        let start = usize::try_from(r.buffer_position()).unwrap_or(0);
        let Ok(ev) = r.read_event() else { break };
        match ev {
            Event::Eof => break,
            Event::Start(e) if e.name().as_ref() == b"action" => {
                let id = e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref() == b"id")
                    .map(|a| String::from_utf8_lossy(&a.value).into_owned())
                    .unwrap_or_default();
                let at = find_byte(&text, start, b'<').unwrap_or(start);
                current = Some(Action {
                    id,
                    file: path.to_owned(),
                    line: line_of(&text, at),
                    ..Action::default()
                });
            }
            Event::End(e) if e.name().as_ref() == b"action" => {
                if let Some(a) = current.take() {
                    out.push(a);
                }
            }
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if name == "annotate" {
                    let key = e
                        .attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == b"key")
                        .map(|a| String::from_utf8_lossy(&a.value).into_owned());
                    field = key.map(|k| format!("annotate:{k}"));
                } else {
                    field = Some(name);
                }
            }
            Event::Text(t) => {
                if let (Some(a), Some(f)) = (current.as_mut(), field.as_deref()) {
                    let v = String::from_utf8_lossy(t.as_ref()).trim().to_owned();
                    match f {
                        "allow_any" => a.allow_any = Some(v),
                        "allow_inactive" => a.allow_inactive = Some(v),
                        "allow_active" => a.allow_active = Some(v),
                        k if k.starts_with("annotate:") => {
                            a.annotations.push((k["annotate:".len()..].to_owned(), v));
                        }
                        _ => {}
                    }
                }
            }
            Event::End(_) => field = None,
            _ => {}
        }
    }
    out
}

fn files_in(dir: &Path, ext: &str) -> Result<Vec<PathBuf>, String> {
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            let mut v: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == ext))
                .collect();
            v.sort();
            Ok(v)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Every action under `root`, a directory listed first winning for an id
/// another also has, and the directories that couldn't be listed.
pub(crate) fn actions(root: &Path) -> (Vec<Action>, Vec<Unreadable>) {
    let mut out: Vec<Action> = Vec::new();
    let mut unreadable = Vec::new();
    for d in ACTION_DIRS {
        let dir = root.join(d);
        match files_in(&dir, "policy") {
            Ok(files) => {
                for f in files {
                    for a in actions_of(&f) {
                        if !out.iter().any(|x| x.id == a.id) {
                            out.push(a);
                        }
                    }
                }
            }
            Err(why) => unreadable.push(Unreadable { path: dir, why }),
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    (out, unreadable)
}

/// Every rules file under `root`, in polkit's order, with whether it could
/// be read.
pub(crate) fn rules(root: &Path) -> (Vec<RulesFile>, Vec<Unreadable>) {
    let mut out = Vec::new();
    let mut unreadable = Vec::new();
    for d in RULE_DIRS {
        let dir = root.join(d);
        match files_in(&dir, "rules") {
            Ok(files) => {
                for f in files {
                    match std::fs::read_to_string(&f) {
                        Ok(text) => {
                            let mut names = Vec::new();
                            let mut rest = text.as_str();
                            while let Some(i) = rest.find("action.id") {
                                rest = &rest[i + "action.id".len()..];
                                let after = rest
                                    .trim_start()
                                    .trim_start_matches("==")
                                    .trim_start_matches('=')
                                    .trim_start();
                                if let Some(q) =
                                    after.chars().next().filter(|c| *c == '"' || *c == '\'')
                                    && let Some(end) = after[1..].find(q)
                                {
                                    names.push(after[1..=end].to_owned());
                                }
                            }
                            names.sort();
                            names.dedup();
                            out.push(RulesFile {
                                lines: text.lines().count(),
                                spawns: text.contains("polkit.spawn"),
                                names_actions: names,
                                path: f,
                                readable: true,
                            });
                        }
                        Err(_) => out.push(RulesFile {
                            path: f,
                            readable: false,
                            lines: 0,
                            names_actions: Vec::new(),
                            spawns: false,
                        }),
                    }
                }
            }
            Err(why) => unreadable.push(Unreadable { path: dir, why }),
        }
    }
    (out, unreadable)
}

/// How loose an implicit authorization is: Higher grants more.
pub(crate) fn looseness(v: Option<&str>) -> u8 {
    match v {
        Some("yes") => 5,
        Some("auth_self_keep") => 4,
        Some("auth_self") => 3,
        Some("auth_admin_keep") => 2,
        Some("auth_admin") => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_file_reads_with_its_defaults_and_annotations() {
        let dir = std::env::temp_dir().join(format!("lamco-polkit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("made");
        let p = dir.join("x.policy");
        std::fs::write(&p, "<?xml version=\"1.0\"?>\n<policyconfig>\n  <vendor>x</vendor>\n  <action id=\"org.example.set\">\n    <description>Set</description>\n    \
            <defaults>\n      <allow_any>no</allow_any>\n      <allow_inactive>auth_admin</allow_inactive>\n      <allow_active>yes</allow_active>\n    </defaults>\n    \
            <annotate key=\"org.freedesktop.policykit.imply\">org.example.read</annotate>\n  </action>\n  <action id=\"org.example.read\">\n    <defaults><allow_active>yes</allow_active></defaults>\n  </action>\n</policyconfig>\n").expect("written");
        let a = actions_of(&p);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(a.len(), 2);
        assert_eq!(
            (
                a[0].id.as_str(),
                a[0].allow_any.as_deref(),
                a[0].allow_active.as_deref(),
                a[0].line
            ),
            ("org.example.set", Some("no"), Some("yes"), 4)
        );
        assert_eq!(
            a[0].annotations,
            [(
                "org.freedesktop.policykit.imply".to_owned(),
                "org.example.read".to_owned()
            )]
        );
        assert_eq!(a[1].allow_any, None, "not stated");
        assert!(looseness(Some("yes")) > looseness(Some("auth_admin_keep")));
    }
}
