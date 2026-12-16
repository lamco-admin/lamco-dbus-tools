//! What a capture's records say of the bus and of who is on it, read back
//! into facts a report can print. Every fact here is derived, and says from
//! what.

use crate::capture::{Capture, OutcomeStatus};
use crate::record::Native;

/// Which program is the bus, as far as the records show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Implementation {
    Daemon,
    Broker,
    /// A process whose name this build doesn't know as a bus.
    Other(String),
    /// The process behind the bus could not be read. The reason.
    Unknown(String),
}

impl Implementation {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Daemon => "dbus-daemon".to_owned(),
            Self::Broker => "dbus-broker".to_owned(),
            Self::Other(name) => format!("{name} (not a bus this build knows)"),
            Self::Unknown(why) => format!("not known ({why})"),
        }
    }
}

/// A well-known name with who owns it and who waits for it.
#[derive(Debug, Clone)]
pub(crate) struct NameRow {
    pub name: String,
    pub owner: Option<String>,
    /// Connections queued for the name behind its owner.
    pub waiting: Vec<String>,
}

/// A connection with what the bus and `/proc` said of its process.
#[derive(Debug, Clone)]
pub(crate) struct ConnectionRow {
    pub unique_name: String,
    pub pid: Option<u64>,
    pub uid: Option<u64>,
    pub comm: Option<String>,
    pub cgroup: Option<String>,
    /// The bus's error name, when it would not say.
    pub refused: Option<String>,
    /// The record's index in the capture.
    pub record: usize,
}

/// Where the bus's program came from, as its package manager says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Packaged {
    /// A package owns it: A distribution's build, which may carry fixes its
    /// upstream version predates.
    Owned {
        manager: String,
        name: String,
        version: String,
    },
    /// The package managers here were asked and none owns it: Built from
    /// upstream's sources, or copied in.
    Unowned,
    /// Not read: An older capture, or no package manager this build knows.
    NotRead,
}

impl Packaged {
    /// Where the program came from, in words for a report, when it was read.
    pub(crate) fn said(&self) -> Option<String> {
        match self {
            Self::Owned {
                manager,
                name,
                version,
            } => Some(format!("Its package: {name} {version} ({manager}).")),
            Self::Unowned => {
                Some("No package owns its program: An upstream build, or one copied in.".to_owned())
            }
            Self::NotRead => None,
        }
    }

    fn of(record: Option<&Native>) -> Self {
        let text = |r: &Native, k: &str| r.get(k).and_then(Native::as_str).map(str::to_owned);
        match record {
            Some(r) => match (text(r, "manager"), text(r, "package"), text(r, "version")) {
                (Some(manager), Some(name), Some(version)) => Self::Owned {
                    manager,
                    name,
                    version,
                },
                _ if r.get("asked").is_some() => Self::Unowned,
                _ => Self::NotRead,
            },
            None => Self::NotRead,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BusFacts {
    /// Why the bus was not examined, when it wasn't.
    pub not_examined: Option<String>,
    pub target: Option<String>,
    pub id: Option<String>,
    pub implementation: Implementation,
    pub version: Option<String>,
    /// How the program and its version were found, in words for a report.
    pub basis: &'static str,
    pub packaged: Packaged,
    pub features: Vec<String>,
    /// `answered`, or the bus's error name.
    pub stats: Option<String>,
    pub activatable: Option<usize>,
    pub process: Option<String>,
    pub names: Vec<NameRow>,
    pub connections: Vec<ConnectionRow>,
    pub questions_asked: Option<u64>,
    /// Calls to a service made to find this bus's address, and where it came from.
    pub service_calls: u64,
    pub address_from: Option<String>,
    /// The connection the instrument itself had. It isn't counted among the
    /// bus's connections.
    pub own_connection: Option<String>,
}

/// The value of an answered question, or `None` when it was answered with a fault.
fn value(answer: &Native) -> Option<&Native> {
    answer.get("value")
}

fn fault_name(answer: &Native) -> Option<String> {
    answer
        .get("error_name")
        .or_else(|| answer.get("fault"))
        .and_then(Native::as_str)
        .map(str::to_owned)
}

fn text_list(value: Option<&Native>) -> Vec<String> {
    value
        .and_then(Native::as_list)
        .map(|items| {
            items
                .iter()
                .filter_map(Native::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The version a program printed: The last word of the first line that has a digit.
fn version_of(output: &Native) -> Option<String> {
    let stdout = output.get("stdout")?.as_str()?;
    stdout
        .lines()
        .next()?
        .split_whitespace()
        .rev()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_owned)
}

/// A version as numbers, for comparing: `1.16.2` is `[1, 16, 2]`.
pub(crate) fn version_numbers(version: &str) -> Vec<u32> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect()
}

/// The rows of the names and of the connections, leaving out the instrument's own.
fn rows(capture: &Capture, own_connection: Option<&str>) -> (Vec<NameRow>, Vec<ConnectionRow>) {
    let mut names = Vec::new();
    let mut connections = Vec::new();
    for (index, record) in capture
        .records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.mechanism_id == "bus-names")
    {
        let p = &record.payload;
        match record.member.as_str() {
            "name" => names.push(NameRow {
                name: p
                    .get("name")
                    .and_then(Native::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                owner: p
                    .get("owner")
                    .and_then(value)
                    .and_then(Native::as_str)
                    .map(str::to_owned),
                waiting: text_list(p.get("queued_owners").and_then(value))
                    .into_iter()
                    .skip(1)
                    .collect(),
            }),
            "connection" if p.get("unique_name").and_then(Native::as_str) != own_connection => {
                let credentials = p.get("credentials");
                let known = credentials.and_then(value);
                connections.push(ConnectionRow {
                    unique_name: p
                        .get("unique_name")
                        .and_then(Native::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    pid: known
                        .and_then(|c| c.get("ProcessID"))
                        .and_then(Native::as_u64),
                    uid: known
                        .and_then(|c| c.get("UnixUserID"))
                        .and_then(Native::as_u64),
                    comm: p
                        .at(&["process", "comm"])
                        .and_then(Native::as_str)
                        .map(str::to_owned),
                    cgroup: p
                        .at(&["process", "cgroup"])
                        .and_then(Native::as_str)
                        .map(str::to_owned),
                    refused: credentials
                        .filter(|c| value(c).is_none())
                        .and_then(fault_name),
                    record: index,
                });
            }
            _ => {}
        }
    }
    (names, connections)
}

/// Which program is the bus, from the process the bus named for itself.
fn implementation_of(process: Option<&Native>, credentials: Option<&Native>) -> Implementation {
    // The program's own file name where `/proc` gave it, else the kernel's
    // short name, which is cut at 15 characters: dbus-broker-launch is
    // `dbus-broker-lau` there.
    let program = process.and_then(|p| {
        p.get("exe")
            .and_then(Native::as_str)
            .and_then(|exe| exe.rsplit('/').next())
            // The kernel marks the link of a program replaced since the
            // process started, as an upgrade does, with this suffix.
            .map(|name| name.strip_suffix(" (deleted)").unwrap_or(name))
            .or_else(|| p.get("comm").and_then(Native::as_str))
    });
    match (program, process.and_then(|p| p.get("comm"))) {
        (Some("dbus-daemon"), _) => Implementation::Daemon,
        // dbus-broker answers for itself with the process of its launcher.
        (Some("dbus-broker" | "dbus-broker-launch" | "dbus-broker-lau"), _) => {
            Implementation::Broker
        }
        (Some(other), _) => Implementation::Other(other.to_owned()),
        (None, Some(comm)) => Implementation::Unknown(comm.to_text()),
        (None, None) => Implementation::Unknown(credentials.and_then(fault_name).map_or_else(
            || "the bus gave no process id for itself".to_owned(),
            |name| format!("the bus answered {name}"),
        )),
    }
}

/// How the program and its version were found, in words for a report.
fn basis_of(version_record: Option<&Native>) -> &'static str {
    match version_record
        .and_then(|v| v.get("program_from"))
        .and_then(Native::as_str)
    {
        _ if version_record.and_then(version_of).is_none() => {
            "Read from the process behind the bus. Its version could not be read: The program named \
                 for it printed none, or couldn't be run from here."
        }
        Some("exe") => {
            "Read from the process behind the bus, and what its program prints for --version."
        }
        Some("cmdline") => {
            "Read from the process behind the bus. Its program is closed to this user, so the version is what \
                 the file its command line names prints for --version: A file on disk, which an upgrade since \
                 the bus started may have replaced."
        }
        Some("path") => {
            "Read from the process behind the bus. Neither its program nor its command line named a \
             file, so the version is what the program of its name on this user's PATH prints for \
             --version: The weakest evidence of the three, since another program of that name could \
             be running."
        }
        _ => "Read from the process behind the bus. Its version could not be read.",
    }
}

pub(crate) fn read(capture: &Capture) -> BusFacts {
    let identity = capture.dissector("bus-identity");
    let names_outcome = capture.dissector("bus-names");
    let not_examined = [identity, names_outcome]
        .into_iter()
        .flatten()
        .find(|o| o.status != OutcomeStatus::Ran)
        .map(|o| {
            o.detail
                .clone()
                .unwrap_or_else(|| o.status.label().to_owned())
        })
        .or_else(|| {
            // A capture with no reading of the bus at all, as an imported
            // standard file is, says so rather than reading as a bus that
            // wouldn't answer.
            (identity.is_none() && names_outcome.is_none()).then(|| {
                "This capture holds no reading of the bus itself, only what was on it: It was not \
                 taken by asking the bus, as an imported capture file isn't."
                    .to_owned()
            })
        });
    let of = |mechanism: &str, member: &str| {
        capture
            .records
            .iter()
            .find(|r| r.mechanism_id == mechanism && r.member == member)
            .map(|r| &r.payload)
    };
    let process = of("bus-identity", "driver_process");
    let implementation = implementation_of(process, of("bus-identity", "driver_credentials"));
    let own_connection = of("instrument", "connection")
        .and_then(|c| c.get("unique_name"))
        .and_then(Native::as_str)
        .map(str::to_owned);
    let (mut names, connections) = rows(capture, own_connection.as_deref());
    names.sort_by(|a, b| a.name.cmp(&b.name));
    BusFacts {
        not_examined,
        target: of("bus-identity", "bus")
            .or_else(|| of("instrument", "connection"))
            .and_then(|b| b.get("target").or_else(|| b.get("bus")))
            .and_then(Native::as_str)
            .map(str::to_owned),
        id: of("bus-identity", "id")
            .and_then(value)
            .and_then(Native::as_str)
            .map(str::to_owned),
        implementation,
        version: of("bus-identity", "driver_version").and_then(version_of),
        basis: basis_of(of("bus-identity", "driver_version")),
        packaged: Packaged::of(of("bus-identity", "driver_package")),
        features: text_list(of("bus-identity", "features").and_then(value)),
        stats: of("bus-identity", "stats").map(|a| {
            if value(a).is_some() {
                "answered".to_owned()
            } else {
                fault_name(a).unwrap_or_else(|| "not answered".to_owned())
            }
        }),
        activatable: of("bus-identity", "activatable_names")
            .and_then(value)
            .and_then(Native::as_list)
            .map(<[Native]>::len),
        process: process.map(|p| {
            let pid = p.get("pid").map_or_else(|| "?".to_owned(), Native::to_text);
            let started_as = p
                .get("cmdline")
                .and_then(Native::as_list)
                .and_then(|args| args.first())
                .and_then(Native::as_str);
            match (p.get("exe").and_then(Native::as_str), started_as) {
                (Some(exe), _) => format!("pid {pid}, {exe}"),
                (None, Some(first)) => {
                    format!("pid {pid}, started as {first} (its program is closed to this user)")
                }
                (None, None) => format!("pid {pid}, program not read"),
            }
        }),
        names,
        connections,
        questions_asked: of("instrument", "connection")
            .and_then(|c| c.get("questions_asked"))
            .and_then(Native::as_u64),
        service_calls: of("instrument", "connection")
            .and_then(|c| c.get("service_calls"))
            .and_then(Native::as_u64)
            .unwrap_or(0),
        address_from: of("instrument", "connection")
            .and_then(|c| c.get("address_from"))
            .and_then(Native::as_str)
            .map(str::to_owned),
        own_connection,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_the_last_numbered_word_of_the_first_line() {
        let out =
            |text: &str| Native::Map(vec![("stdout".to_owned(), Native::Str(text.to_owned()))]);
        assert_eq!(
            version_of(&out("D-Bus Message Bus Daemon 1.16.2\nCopyright ...")).as_deref(),
            Some("1.16.2")
        );
        assert_eq!(version_of(&out("dbus-broker 37")).as_deref(), Some("37"));
        assert_eq!(version_of(&out("")), None);
        assert!(version_numbers("1.16.2") < version_numbers("1.16.4"));
        assert!(version_numbers("1.16.10") > version_numbers("1.16.4"));
    }

    #[test]
    fn a_daemon_whose_program_was_replaced_is_still_a_daemon_and_its_version_is_unread() {
        let process = Native::Map(vec![
            ("pid".to_owned(), Native::U32(1)),
            ("comm".to_owned(), Native::Str("dbus-daemon".to_owned())),
            (
                "exe".to_owned(),
                Native::Str("/usr/bin/dbus-daemon (deleted)".to_owned()),
            ),
        ]);
        assert_eq!(
            implementation_of(Some(&process), None),
            Implementation::Daemon
        );
        let mut facts = read(&crate::listen::header(
            "test",
            crate::timing::Stamp::instrument_now("started"),
        ));
        facts.implementation = Implementation::Daemon;
        facts.version = None;
        assert!(crate::lens::findings::daemon_version_unread(&facts));
        facts.version = Some("1.16.6".to_owned());
        assert!(!crate::lens::findings::daemon_version_unread(&facts));
        facts.implementation = Implementation::Broker;
        facts.version = None;
        assert!(!crate::lens::findings::daemon_version_unread(&facts));
    }
}
