//! The key file format of `GLib`, as Flatpak writes metadata, overrides and
//! instance records in it: `[Group]` lines, `key=value` lines, comments
//! starting with `#`, and lists separated by `;`.

/// One file: Its groups in order, each with its keys in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct KeyFile {
    pub groups: Vec<(String, Vec<(String, String)>)>,
}

/// A value with its escapes undone: `\s`, `\n`, `\t`, `\r`, `\\`, and `\;`
/// inside a list, which stays as a semicolon.
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(';') => out.push_str("\\;"),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

impl KeyFile {
    pub(crate) fn parse(text: &str) -> Self {
        let mut kf = Self::default();
        for raw in text.lines() {
            let line = raw.trim_start();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                kf.groups.push((name.to_owned(), Vec::new()));
                continue;
            }
            if let (Some((k, v)), Some(group)) = (line.split_once('='), kf.groups.last_mut()) {
                group
                    .1
                    .push((k.trim_end().to_owned(), unescape(v.trim_start())));
            }
        }
        kf
    }

    pub(crate) fn read(path: &std::path::Path) -> Option<Self> {
        std::fs::read_to_string(path).ok().map(|t| Self::parse(&t))
    }

    /// A group's keys, the last of the groups by that name.
    pub(crate) fn group(&self, name: &str) -> Option<&[(String, String)]> {
        self.groups
            .iter()
            .rev()
            .find(|(g, _)| g == name)
            .map(|(_, keys)| keys.as_slice())
    }

    pub(crate) fn get(&self, group: &str, key: &str) -> Option<&str> {
        self.group(group)?
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// A list value: Split at each `;` that isn't escaped, empty items left out.
    pub(crate) fn list(&self, group: &str, key: &str) -> Vec<String> {
        let Some(v) = self.get(group, key) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut item = String::new();
        let mut chars = v.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' if chars.peek() == Some(&';') => {
                    chars.next();
                    item.push(';');
                }
                ';' => out.push(std::mem::take(&mut item)),
                _ => item.push(c),
            }
        }
        out.push(item);
        out.retain(|i| !i.is_empty());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_keys_and_lists_read_as_glib_writes_them() {
        let kf = KeyFile::parse(
            "# a comment\n[Application]\nname=org.example.App\nruntime=org.gnome.Platform/x86_64/48\n\n\
             [Context]\nsockets=x11;wayland;!session-bus;\nshared=network;ipc;\n\
             [Session Bus Policy]\norg.freedesktop.Notifications=talk\norg.gtk.vfs.*=talk\nlit=a\\;b;c\n",
        );
        assert_eq!(kf.get("Application", "name"), Some("org.example.App"));
        assert_eq!(
            kf.list("Context", "sockets"),
            ["x11", "wayland", "!session-bus"]
        );
        assert_eq!(kf.get("Session Bus Policy", "org.gtk.vfs.*"), Some("talk"));
        assert_eq!(kf.list("Session Bus Policy", "lit"), ["a;b", "c"]);
        assert_eq!(kf.group("Session Bus Policy").map(<[_]>::len), Some(3));
        assert_eq!(kf.get("Nothing", "x"), None);
    }
}
