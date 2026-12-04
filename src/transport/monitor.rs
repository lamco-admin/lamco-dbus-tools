//! The monitor: A connection of its own that asks the bus to copy messages
//! to it, and a reader that does nothing but read, stamp and hand off.
//!
//! Layer 2. The guard is here because the harm is here. A monitor that
//! stops reading makes dbus-daemon stall the sender and makes dbus-broker
//! cut the monitor, the sender and unrelated programs of the same user off
//! the bus (measured 2026-11-27 and 28, `docs/explanation/doing-no-harm.md`).
//! So the reader never waits on whoever takes its messages. It counts the
//! bytes handed off and not yet taken, and past its budget it closes the
//! connection itself, long before the bus's own limit, and says so.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use futures_util::StreamExt;
use zbus::MessageStream;

use crate::fault::Fault;
use crate::timing;
use crate::transport::bus::Bus;

/// The library's queue in front of the reader. Its default of 64 is far too
/// small: When it is full the library stops reading the socket, and that is
/// the stall the guard exists to prevent.
pub(crate) const QUEUE: usize = 16 * 1024;

/// A message as the reader took it: A live one from the library, or the
/// bytes the helper passed on through its pipe.
pub(crate) enum Carried {
    Live(zbus::Message),
    Bytes(Vec<u8>),
}

/// One message as the reader took it.
pub(crate) struct Taken {
    pub arrival_ns: u64,
    /// The message's place in what this connection read, from 0.
    pub position: u64,
    pub message: Carried,
    pub bytes: u64,
}

impl Taken {
    /// The message's bytes as the bus sent them.
    pub(crate) fn data(&self) -> &[u8] {
        match &self.message {
            Carried::Live(m) => m.data().bytes(),
            Carried::Bytes(b) => b,
        }
    }

    /// The live message, whose file descriptors a decoded body needs.
    pub(crate) fn live(&self) -> Option<&zbus::Message> {
        match &self.message {
            Carried::Live(m) => Some(m),
            Carried::Bytes(_) => None,
        }
    }
}

/// What may be held between the reader and whoever takes its messages.
#[derive(Debug, Clone)]
pub(crate) struct Budget {
    pub bytes: u64,
    /// Where the figure came from, for the capture.
    pub basis: String,
}

/// Why a recording was told to stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stop {
    /// `--duration` ran out.
    Duration,
    /// SIGINT or SIGTERM.
    Interrupt,
    /// SIGTSTP, as Ctrl-Z sends it. A monitor that is stopped stops reading,
    /// which harms the bus, so it ends instead of stopping.
    Suspended,
    /// `--max-messages` were recorded.
    MessageCap,
    /// The stream reached `--size-cap`.
    SizeCap,
    /// The file named with `--until-file` appeared.
    UntilFile,
    /// A ring fired, and its `--after` has passed.
    Triggered,
    /// The stream could not be written.
    WriteFailed(String),
    /// The writer went away, which only a failed writer does.
    WriterGone,
    /// Whoever read the output closed it, as `head` does.
    OutputClosed,
}

impl Stop {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Duration => "the duration ran out".to_owned(),
            Self::Interrupt => "it was interrupted (SIGINT or SIGTERM)".to_owned(),
            Self::Suspended => {
                "it was suspended (SIGTSTP, as Ctrl-Z sends), and a monitor that stops reading \
                                harms the bus, so it ended instead"
                    .to_owned()
            }
            Self::MessageCap => "the cap on messages was reached".to_owned(),
            Self::SizeCap => "the stream reached its size cap".to_owned(),
            Self::UntilFile => "the file named with --until-file appeared".to_owned(),
            Self::Triggered => "the ring fired, and the time after it has passed".to_owned(),
            Self::WriteFailed(why) => why.clone(),
            Self::WriterGone => "the writer went away".to_owned(),
            Self::OutputClosed => "whoever read the output closed it".to_owned(),
        }
    }

    /// Whether the recording did what it was asked when it stopped this way.
    pub(crate) fn is_done(&self) -> bool {
        !matches!(self, Self::WriteFailed(_) | Self::WriterGone)
    }

    /// How a stream that stopped this way says it ended.
    pub(crate) fn ended(&self) -> crate::capture_stream::Ended {
        use crate::capture_stream::Ended;
        match self {
            Self::Duration | Self::Triggered => Ended::RanItsLength,
            Self::Interrupt | Self::Suspended | Self::OutputClosed => Ended::CutShort,
            Self::MessageCap | Self::SizeCap => Ended::SizeCap,
            Self::UntilFile => Ended::UntilFile,
            Self::WriteFailed(_) | Self::WriterGone => Ended::FellShort,
        }
    }
}

/// Why the reader stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    /// It was told to: The duration ran out, a signal came, or a trigger fired.
    Stopped(Stop),
    /// It closed its own connection because more than its budget was held.
    /// `held_bytes` is `None` when the reader that let go was the helper
    /// and its last frame, which carries the figure, never arrived.
    Detached {
        held_bytes: Option<u64>,
        at_position: u64,
    },
    /// The bus closed the connection.
    Closed(String),
}

/// What the reader did, for the capture.
#[derive(Debug, Clone)]
pub(crate) struct Report {
    pub rules: Vec<String>,
    pub unique_name: Option<String>,
    pub messages: u64,
    pub bytes: u64,
    /// The most bytes held at once between the reader and its taker.
    pub high_water_bytes: u64,
    pub end: End,
    pub started_ns: u64,
    pub ended_ns: u64,
    /// The helper that did the reading, when one did: Its process, and
    /// whether it ran with privilege.
    pub helper: Option<(u32, bool)>,
    /// `dbuskeep`, when its monitor did the reading: What it said of itself,
    /// and its process.
    pub service: Option<(crate::transport::helper::Service, u32)>,
}

/// Checks each rule before anything is sent, as `listen::rule` reads one:
/// Its quoting, its keys, a key given twice, the message type, the object
/// paths and the argument indexes. Names aren't judged: The library's own
/// parser refuses a well-known name as a destination, which the bus accepts
/// and `busctl` sends. A rule the bus still refuses comes back as its error.
pub(crate) fn check_rules(rules: &[String]) -> Result<(), String> {
    // Read as the specification gives a rule, since which bus it's for isn't
    // known yet: The bus, or dbuskeep reading it as its bus does, judges it
    // again when it's given.
    for rule in rules {
        crate::listen::rule::Rule::parse(rule, crate::listen::rule::Reading::Specification)?;
    }
    Ok(())
}

/// Becomes a monitor on `bus` with `rules` and reads until `stop` resolves,
/// the budget is exceeded, or the bus closes the connection. Each message is
/// handed to `to`. `held` is the count of bytes handed and not yet taken,
/// which the taker lowers.
pub(crate) async fn listen(
    bus: Bus,
    rules: Vec<String>,
    budget: &Budget,
    to: &Sender<Taken>,
    held: &AtomicU64,
    stop: impl std::future::Future<Output = Stop>,
) -> Result<Report, Fault> {
    listen_announcing(bus, rules, budget, to, held, stop, |_| {}).await
}

/// As [`listen`], and `attached` is called once the bus has made the
/// connection a monitor, with the moment it did, before any message is read:
/// What's sent from then on is taken, and nothing before it can be.
pub(crate) async fn listen_announcing(
    bus: Bus,
    rules: Vec<String>,
    budget: &Budget,
    to: &Sender<Taken>,
    held: &AtomicU64,
    stop: impl std::future::Future<Output = Stop>,
    attached: impl FnOnce(u64),
) -> Result<Report, Fault> {
    let mut conn = bus.into_connection();
    conn.set_max_queued(NonZeroUsize::new(QUEUE).expect("not zero"));
    let unique_name = conn.unique_name().map(ToString::to_string);
    let mut stream = MessageStream::from(&conn);
    stream.set_max_queued(NonZeroUsize::new(QUEUE).expect("not zero"));
    let asked: Vec<&str> = rules.iter().map(String::as_str).collect();
    conn.call_method(
        Some(crate::transport::bus::DRIVER),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus.Monitoring"),
        "BecomeMonitor",
        &(asked, 0_u32),
    )
    .await
    .map_err(|e| {
        crate::transport::bus::fault_of(&e, "org.freedesktop.DBus.Monitoring.BecomeMonitor")
    })?;
    let started_ns = timing::monotonic_now_ns();
    attached(started_ns);
    let (mut messages, mut bytes, mut high_water) = (0_u64, 0_u64, 0_u64);
    tokio::pin!(stop);
    let end = loop {
        tokio::select! {
            why = &mut stop => break End::Stopped(why),
            next = stream.next() => match next {
                None => break End::Closed("the bus ended the stream".to_owned()),
                Some(Err(error)) => break End::Closed(error.to_string()),
                Some(Ok(message)) => {
                    let arrival_ns = timing::monotonic_now_ns();
                    let size = message.data().bytes().len() as u64;
                    let now_held = held.load(Ordering::Acquire);
                    if now_held + size > budget.bytes {
                        break End::Detached {
                            held_bytes: Some(now_held),
                            at_position: messages,
                        };
                    }
                    held.fetch_add(size, Ordering::AcqRel);
                    high_water = high_water.max(now_held + size);
                    let taken = Taken { arrival_ns, position: messages, message: Carried::Live(message), bytes: size };
                    messages += 1;
                    bytes += size;
                    if to.send(taken).is_err() {
                        break End::Stopped(Stop::WriterGone);
                    }
                }
            },
        }
    };
    // Dropping the stream and the connection closes the socket: A monitor
    // that has stopped reading must not stay on the bus.
    drop(stream);
    drop(conn);
    Ok(Report {
        rules,
        unique_name,
        messages,
        bytes,
        high_water_bytes: high_water,
        end,
        started_ns,
        ended_ns: timing::monotonic_now_ns(),
        service: None,
        helper: None,
    })
}

/// What dbus-daemon allows by default to wait in the queue to one
/// connection, when its configuration doesn't say: 127 MiB, as its own
/// system.conf states in a comment.
const DAEMON_DEFAULT_OUTGOING: u64 = 127 * 1024 * 1024;

/// The configuration file a dbus-daemon was started with, from its command line.
fn daemon_config(args: &[String]) -> Option<std::path::PathBuf> {
    let standard = |name: &str| {
        ["/usr/share/dbus-1", "/etc/dbus-1"]
            .iter()
            .map(|dir| std::path::Path::new(dir).join(name))
            .find(|p| p.exists())
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(path) = arg.strip_prefix("--config-file=") {
            return Some(path.into());
        }
        match arg.as_str() {
            "--config-file" => return iter.next().map(Into::into),
            "--session" => return standard("session.conf"),
            "--system" => return standard("system.conf"),
            _ => {}
        }
    }
    None
}

/// Strips `<!-- -->` comments from a configuration file.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        rest = rest[start..]
            .find("-->")
            .map_or("", |end| &rest[start + end + 3..]);
    }
    out.push_str(rest);
    out
}

/// The text between `<tag ...>` and `</tag>` at each place, in order, with
/// the tag's attributes.
fn elements<'a>(text: &'a str, tag: &str) -> Vec<(usize, &'a str, &'a str)> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(&open).map(|i| i + from) {
        let after = &text[at + open.len()..];
        // `<limit` must not match `<limits`.
        if !after.starts_with(['>', ' ', '\t', '\n']) {
            from = at + open.len();
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        let attributes = &after[..gt];
        let body_start = at + open.len() + gt + 1;
        let Some(end) = text[body_start..].find(&close) else {
            break;
        };
        found.push((at, attributes, text[body_start..body_start + end].trim()));
        from = body_start + end + close.len();
    }
    found
}

/// The last `max_outgoing_bytes` a configuration file and what it includes
/// set, in the order the daemon reads them. `Err` when the file can't be read.
fn outgoing_limit(path: &std::path::Path, depth: u8) -> Result<Option<u64>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = without_comments(&text);
    let dir = path.parent().unwrap_or(std::path::Path::new("/"));
    let resolve = |p: &str| {
        let p = std::path::Path::new(p);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            dir.join(p)
        }
    };
    let mut items: Vec<(usize, Option<u64>)> = Vec::new();
    for (at, attributes, body) in elements(&text, "limit") {
        if attributes.contains("name=\"max_outgoing_bytes\"") {
            items.push((at, body.parse().ok()));
        }
    }
    if depth < 4 {
        for (at, _, body) in elements(&text, "include") {
            // A missing include is allowed, as the daemon allows it.
            items.push((at, outgoing_limit(&resolve(body), depth + 1).ok().flatten()));
        }
        for (at, _, body) in elements(&text, "includedir") {
            let mut files: Vec<_> = std::fs::read_dir(resolve(body))
                .map(|entries| {
                    entries
                        .filter_map(Result::ok)
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|x| x == "conf"))
                        .collect()
                })
                .unwrap_or_default();
            files.sort();
            let last = files
                .iter()
                .filter_map(|f| outgoing_limit(f, depth + 1).ok().flatten())
                .next_back();
            items.push((at, last));
        }
    }
    items.sort_by_key(|(at, _)| *at);
    Ok(items.into_iter().filter_map(|(_, limit)| limit).next_back())
}

/// The bus's own limit on what may wait for one connection, and where the
/// figure came from. dbus-broker states its limit as `--max-bytes`, and
/// dbus-daemon's is `max_outgoing_bytes` in its configuration.
fn bus_limit(args: &[String]) -> Option<(u64, String)> {
    if let Some(limit) = args
        .windows(2)
        .find(|w| w[0] == "--max-bytes")
        .and_then(|w| w[1].parse::<u64>().ok())
    {
        return Some((
            limit,
            format!("the bus's own limit of {limit} bytes (its --max-bytes)"),
        ));
    }
    let config = daemon_config(args)?;
    match outgoing_limit(&config, 0) {
        Ok(Some(limit)) => Some((
            limit,
            format!(
                "the bus's own limit of {limit} bytes (max_outgoing_bytes in {})",
                config.display()
            ),
        )),
        Ok(None) => Some((
            DAEMON_DEFAULT_OUTGOING,
            format!(
                "dbus-daemon's built-in limit of {DAEMON_DEFAULT_OUTGOING} bytes, since {} sets none",
                config.display()
            ),
        )),
        Err(_) => None,
    }
}

/// The default budget: 16 MiB, or an eighth of the bus's own limit for what
/// may wait for one connection, whichever is smaller.
pub(crate) fn budget(bus_cmdline: Option<&[String]>, asked_mib: Option<u64>) -> Budget {
    const DEFAULT: u64 = 16 * 1024 * 1024;
    if let Some(mib) = asked_mib {
        return Budget {
            bytes: mib * 1024 * 1024,
            basis: format!("--budget {mib} MiB, as asked"),
        };
    }
    match bus_cmdline.and_then(bus_limit) {
        Some((limit, basis)) if limit / 8 < DEFAULT => Budget {
            bytes: limit / 8,
            basis: format!("an eighth of {basis}"),
        },
        Some((_, basis)) => Budget {
            bytes: DEFAULT,
            basis: format!("16 MiB, under {basis}"),
        },
        None => Budget {
            bytes: DEFAULT,
            basis: "16 MiB; the bus's own limit was not read".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_is_under_the_bus_limit_and_says_why() {
        let args: Vec<String> = ["dbus-broker", "--max-bytes", "536870912"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(budget(Some(&args), None).bytes, 16 * 1024 * 1024);
        let small: Vec<String> = ["dbus-broker", "--max-bytes", "16777216"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let b = budget(Some(&small), None);
        assert_eq!(b.bytes, 2 * 1024 * 1024);
        assert!(b.basis.contains("an eighth"));
        assert_eq!(budget(None, Some(4)).bytes, 4 * 1024 * 1024);
    }

    #[test]
    fn the_daemon_limit_is_read_from_its_configuration_and_what_it_includes() {
        let dir = std::env::temp_dir().join(format!("lamco-dbus-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("d")).expect("a directory");
        std::fs::write(
            dir.join("bus.conf"),
            "<busconfig>\n<!-- <limit name=\"max_outgoing_bytes\">1</limit> -->\n\
             <limit name=\"max_outgoing_bytes\">800000000</limit>\n<includedir>d</includedir>\n</busconfig>",
        )
        .expect("written");
        let args = vec![
            "dbus-daemon".to_owned(),
            format!("--config-file={}", dir.join("bus.conf").display()),
        ];
        assert_eq!(bus_limit(&args).map(|(l, _)| l), Some(800_000_000));
        std::fs::write(
            dir.join("d/x.conf"),
            "<busconfig><limit name=\"max_outgoing_bytes\">8000000</limit></busconfig>",
        )
        .expect("written");
        let b = budget(Some(&args), None);
        assert_eq!(b.bytes, 1_000_000, "{}", b.basis);
        std::fs::write(dir.join("bus.conf"), "<busconfig><limits/></busconfig>").expect("written");
        std::fs::remove_file(dir.join("d/x.conf")).expect("removed");
        assert_eq!(
            bus_limit(&args).map(|(l, _)| l),
            Some(DAEMON_DEFAULT_OUTGOING)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rule_that_cannot_be_read_is_refused_before_anything_is_sent() {
        assert!(check_rules(&["type='signal'".to_owned()]).is_ok());
        assert!(check_rules(&["sender='a.b',destination='c.d'".to_owned()]).is_ok());
        // Unquoted values are the specification's too.
        assert!(check_rules(&["type=signal".to_owned()]).is_ok());
        assert!(check_rules(&["type=bogus".to_owned()]).is_err());
        assert!(check_rules(&["type='signal".to_owned()]).is_err());
        assert!(check_rules(&["type='signal'sender='x'".to_owned()]).is_err());
    }
}
