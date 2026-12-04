//! Scrubbing a capture for someone else to read: Bodies out, and the
//! machine's and its users' names replaced wherever they appear.
//!
//! What it can find: The host name the capture names, every user name in a
//! home directory's path, anything shaped like an email address, and the
//! machine's and boot's ids, which become a hash so two scrubbed captures of
//! one machine still say they are. What it can't: A person's name written
//! somewhere else, in a well-known name or an object path, isn't known to
//! be one. Bodies, where such things usually are, are removed whole.

use std::collections::BTreeSet;
use std::fmt::Write;

use sha2::{Digest, Sha256};

use crate::capture::Capture;
use crate::record::Native;

/// What a scrub did, in counts, never the values.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub(crate) struct Scrubbed {
    pub bodies_removed: usize,
    pub bytes_removed: usize,
    pub strings_changed: usize,
    pub user_names: usize,
    pub host_name: bool,
    pub emails: usize,
}

fn hashed(id: &str) -> String {
    let digest = Sha256::digest(id.as_bytes());
    let hex = digest.iter().take(8).fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });
    format!("scrubbed-{hex}")
}

/// The user names in home directories' paths anywhere in the capture.
fn users(capture: &Capture) -> BTreeSet<String> {
    let text = serde_json::to_string(capture).unwrap_or_default();
    let mut out = BTreeSet::new();
    for prefix in ["/home/", "/var/home/", "/Users/"] {
        for (at, _) in text.match_indices(prefix) {
            let name: String = text[at + prefix.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                .collect();
            if name.len() >= 2 && name != "user" {
                out.insert(name);
            }
        }
    }
    out
}

struct Tokens {
    host: Option<String>,
    users: Vec<String>,
}

fn emails(text: &str, done: &mut Scrubbed) -> String {
    text.split_inclusive(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ','))
        .map(|word| {
            let core = word.trim_end_matches(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ',')
            });
            match core.split_once('@') {
                Some((who, domain))
                    if !who.is_empty() && domain.contains('.') && !domain.starts_with('.') =>
                {
                    done.emails += 1;
                    word.replacen(core, "<email>", 1)
                }
                _ => word.to_owned(),
            }
        })
        .collect()
}

fn text(s: &mut String, t: &Tokens, done: &mut Scrubbed) {
    let before = s.clone();
    if let Some(host) = &t.host {
        *s = s.replace(host.as_str(), "<host>");
    }
    for (i, user) in t.users.iter().enumerate() {
        *s = s.replace(user.as_str(), &format!("<user{}>", i + 1));
    }
    if s.contains('@') {
        *s = emails(s, done);
    }
    if *s != before {
        done.strings_changed += 1;
    }
}

fn value(v: &mut Native, t: &Tokens, done: &mut Scrubbed) {
    match v {
        Native::Str(s) => text(s, t, done),
        Native::Bytes(b) => {
            done.bytes_removed += 1;
            *v = Native::not_read(format!("scrubbed: {} bytes", b.len()));
        }
        Native::List(items) => items.iter_mut().for_each(|i| value(i, t, done)),
        Native::Map(pairs) => pairs.iter_mut().for_each(|(_, i)| value(i, t, done)),
        Native::OpaqueRes { meta, .. } => meta.iter_mut().for_each(|(_, i)| value(i, t, done)),
        _ => {}
    }
}

/// The bus's own announcement of a change of owner, which holds only names.
fn owner_change(payload: &Native) -> bool {
    payload.get("sender").and_then(Native::as_str) == Some("org.freedesktop.DBus")
        && payload.get("member").and_then(Native::as_str) == Some("NameOwnerChanged")
}

pub(crate) fn scrub(capture: &mut Capture) -> Scrubbed {
    let mut done = Scrubbed::default();
    let users: Vec<String> = users(capture).into_iter().collect();
    done.user_names = users.len();
    let tokens = Tokens {
        host: capture.host.clone().filter(|h| h.len() > 1),
        users,
    };
    if capture.host.take().is_some() {
        done.host_name = true;
    }
    capture.clock.machine_id = capture.clock.machine_id.as_deref().map(hashed);
    capture.clock.boot_id = capture.clock.boot_id.as_deref().map(hashed);
    for record in &mut capture.records {
        if record.mechanism_id == "bus-messages"
            && let Native::Map(fields) = &mut record.payload
        {
            let keep = owner_change(&Native::Map(fields.clone()));
            let before = fields.len();
            fields.retain(|(k, _)| {
                keep || !matches!(k.as_str(), "body" | "body_raw" | "body_sha256")
            });
            if fields.len() < before {
                done.bodies_removed += 1;
                fields.push(("body".to_owned(), Native::not_read("scrubbed")));
            }
        }
        value(&mut record.payload, &tokens, &mut done);
    }
    for outcome in &mut capture.dissectors {
        if let Some(detail) = &mut outcome.detail {
            text(detail, &tokens, &mut done);
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_email_is_replaced_and_an_ordinary_at_sign_is_not() {
        let mut d = Scrubbed::default();
        assert_eq!(
            emails("mail ann@example.org now", &mut d),
            "mail <email> now"
        );
        assert_eq!(emails("a @ b and x@y", &mut d), "a @ b and x@y");
        assert_eq!(d.emails, 1);
    }

    #[test]
    fn an_id_hashes_the_same_way_twice() {
        assert_eq!(hashed("abc"), hashed("abc"));
        assert_ne!(hashed("abc"), hashed("abd"));
    }
}
