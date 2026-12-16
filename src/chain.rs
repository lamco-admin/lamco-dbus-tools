//! The chain: What `dbusdo` is given after its flags, as `rdpdo` takes it.
//!
//! Words are read left to right into commands. `retry <N>` and `soft` are
//! not commands of their own: Each changes the command that follows it.
//!
//! A chain can also come from a file. A script (`.dbusdo-script`) is chains,
//! one on each line. A recording (`.dbusdo`) is what `--record` writes: The
//! commands of a run, each with the moment it started.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The modifiers, which change the next command. The tests hold the help
/// registry to this list.
#[cfg(test)]
pub(crate) const MODIFIERS: &[&str] = &["retry", "soft"];

/// The commands a chain may hold in this version, with their other names.
pub(crate) const VERBS: &[(&str, &[&str])] = &[
    ("pause", &[]),
    ("session", &["repl", "interactive"]),
    ("run", &[]),
    ("play", &[]),
    ("convert", &[]),
    ("call", &[]),
    ("emit", &[]),
    ("set", &[]),
    ("own", &[]),
    ("start", &[]),
    ("replay", &[]),
    ("load", &[]),
    ("relay", &[]),
    ("sandbox", &[]),
    ("policy", &[]),
    ("help", &[]),
];

/// The first line of a recording.
const RECORDING_HEADER: &str = "# dbusdo recording, version 1";

/// One thing a chain can do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Verb {
    /// Wait.
    Pause(Duration),
    /// Read chains from standard input.
    Session,
    /// Run a script: A file of chains, one on each line.
    Run(PathBuf),
    /// Play a recording back with its timing, at a speed.
    Play(PathBuf, f64),
    /// Write a recording as a script, or a script as a recording.
    Convert(PathBuf, PathBuf),
    /// Help on what follows, to the end of the chain.
    Help(Vec<String>),
    /// A method call, once or repeated.
    Call(Box<crate::drive::act::CallAsk>),
    /// A signal.
    Emit(Box<crate::drive::act::EmitAsk>),
    /// A property set: Destination, path, interface, property, signature, value.
    Set(Box<SetAsk>),
    /// A name held for a time.
    Own {
        name: String,
        hold: Duration,
        replace: bool,
    },
    /// A service started by name.
    Start(String),
    /// A recording's calls sent again.
    Replay(Box<crate::drive::replay::ReplayAsk>),
    /// A grant asked of the host's proxy, with the rest of the chain as its
    /// options.
    SandboxProbe(Box<crate::drive::sandbox::ProbeAsk>),
    /// A policy file probed on each real daemon.
    PolicyProbe(Box<crate::drive::policy::PolicyAsk>),
    /// A program run behind a recording relay.
    Relay(Box<crate::drive::relay::RelayAsk>),
    /// Signals at a rate a second, for seconds, each of a size in bytes.
    Load {
        rate: f64,
        length: Duration,
        size: usize,
    },
}

/// A property to set.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SetAsk {
    pub destination: String,
    pub path: String,
    pub interface: String,
    pub property: String,
    pub signature: String,
    pub value: Vec<String>,
}

/// One command of a chain with what `retry` and `soft` made of it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    pub verb: Verb,
    /// The command as it was written, for reports.
    pub text: String,
    /// The command with its modifiers, as a line that reads back to this step.
    pub written: String,
    /// The most attempts, the first included.
    pub attempts: u32,
    /// Its failure doesn't end the chain.
    pub soft: bool,
}

/// Whether `word` starts a command or is a modifier.
#[cfg(test)]
pub(crate) fn knows(word: &str) -> bool {
    MODIFIERS.contains(&word)
        || VERBS
            .iter()
            .any(|(name, aliases)| *name == word || aliases.contains(&word))
}

fn canonical(word: &str) -> Option<&'static str> {
    VERBS
        .iter()
        .find(|(name, aliases)| *name == word || aliases.contains(&word))
        .map(|(name, _)| *name)
}

/// A line as words. A part in double quotes is one word, and inside quotes a
/// backslash keeps the next character as it is.
pub(crate) fn split_line(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => word.push(chars.next().ok_or("a backslash ends the line")?),
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return Err("a double quote is never closed".to_owned());
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// Words as one line that [`split_line`] reads back to the same words.
fn join_words<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let mut line = String::new();
    for word in words {
        if !line.is_empty() {
            line.push(' ');
        }
        if word.is_empty()
            || word
                .chars()
                .any(|c| c.is_whitespace() || c == '"' || c == '\\')
        {
            let _ = write!(
                line,
                "\"{}\"",
                word.replace('\\', "\\\\").replace('"', "\\\"")
            );
        } else {
            line.push_str(word);
        }
    }
    line
}

/// A number of seconds, 0 or more and no more than a year.
fn seconds(word: &str, what: &str) -> Result<f64, String> {
    word.parse::<f64>()
        .ok()
        .filter(|s| crate::span::from_seconds(*s).is_some())
        .ok_or_else(|| {
            format!(
                "`{what} {word}`: The length is a number of seconds, 0 or more and at most a year ({})",
                crate::span::MAX_SECONDS
            )
        })
}

/// [`seconds`] as the `Duration` it names.
fn duration(word: &str, what: &str) -> Result<Duration, String> {
    let s = seconds(word, what)?;
    crate::span::from_seconds(s).ok_or_else(|| format!("`{what} {word}`: That length is too long"))
}

/// A speed to play a recording at, as a multiple of its own pace.
fn speed(word: &str, what: &str) -> Result<f64, String> {
    word.parse::<f64>()
        .ok()
        .filter(|s| (crate::span::MIN_SPEED..=crate::span::MAX_SPEED).contains(s))
        .ok_or_else(|| {
            format!(
                "`{what} {word}`: The speed is a number from {} to {}",
                crate::span::MIN_SPEED,
                crate::span::MAX_SPEED
            )
        })
}

fn milliseconds(word: &str, what: &str) -> Result<f64, String> {
    word.parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s > 0.0 && *s / 1000.0 <= crate::span::MAX_SECONDS)
        .ok_or_else(|| {
            format!(
                "`{what} {word}`: The limit is a number of milliseconds, more than 0 and at most a year"
            )
        })
}

/// Whether a word starts a command or is a modifier, so it can't be a
/// signature.
fn is_command(word: &str) -> bool {
    canonical(word).is_some() || word == "retry" || word == "soft"
}

/// The signature and values at the head of `rest`, when one comes before
/// the next command: `(signature, values)` and every word taken.
fn read_values<'a>(
    rest: &mut (impl Iterator<Item = &'a str> + Clone),
    taken: &mut Vec<&'a str>,
) -> Result<(String, Vec<String>), String> {
    let Some(next) = rest.clone().next().filter(|w| !is_command(w)) else {
        return Ok((String::new(), Vec::new()));
    };
    let signature = next.to_owned();
    rest.next();
    taken.push(next);
    let ahead: Vec<String> = rest.clone().map(str::to_owned).collect();
    let (_, n) = crate::drive::args::values(&signature, &ahead)
        .map_err(|e| format!("`{signature}`: {e}"))?;
    for _ in 0..n {
        taken.push(rest.next().unwrap_or_default());
    }
    Ok((signature, ahead.into_iter().take(n).collect()))
}

/// `interface.member`, split at its last dot.
fn split_member(word: &str) -> (Option<String>, String) {
    match word.rsplit_once('.') {
        Some((i, m)) => (Some(i.to_owned()), m.to_owned()),
        None => (None, word.to_owned()),
    }
}

/// The next word, for `name`, which needs `what` there.
fn need<'a>(
    rest: &mut impl Iterator<Item = &'a str>,
    taken: &mut Vec<&'a str>,
    name: &str,
    what: &str,
) -> Result<&'a str, String> {
    let w = rest
        .next()
        .ok_or_else(|| format!("`{name}` needs {what}"))?;
    taken.push(w);
    Ok(w)
}

fn read_call<'a>(
    rest: &mut (impl Iterator<Item = &'a str> + Clone),
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    let mut ask = crate::drive::act::CallAsk {
        destination: String::new(),
        path: String::new(),
        interface: None,
        member: String::new(),
        signature: String::new(),
        args: Vec::new(),
        repeat: 1,
        interval: Duration::ZERO,
        timeout: Duration::from_secs(25),
        no_auto_start: false,
        max_p99: None,
    };
    ask.destination = loop {
        match need(rest, taken, "call", "a destination, a path and a method")? {
            "--repeat" => {
                let n = need(rest, taken, "call", "a count after --repeat")?;
                ask.repeat = n
                    .parse()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or("`--repeat` takes a whole number, 1 or more")?;
            }
            "--interval" => {
                let n = need(rest, taken, "call", "seconds after --interval")?;
                ask.interval = duration(n, "--interval")?;
            }
            "--timeout" => {
                let n = need(rest, taken, "call", "seconds after --timeout")?;
                ask.timeout = duration(n, "--timeout")?;
            }
            "--no-auto-start" => ask.no_auto_start = true,
            "--max-p99" => {
                let n = need(rest, taken, "call", "milliseconds after --max-p99")?;
                ask.max_p99 = Some(
                    crate::span::from_seconds(milliseconds(n, "--max-p99")? / 1000.0)
                        .ok_or("`--max-p99` is too long")?,
                );
            }
            other if other.starts_with("--") => {
                return Err(format!("`call` doesn't take `{other}`"));
            }
            other => break other.to_owned(),
        }
    };
    need(rest, taken, "call", "a path")?.clone_into(&mut ask.path);
    (ask.interface, ask.member) =
        split_member(need(rest, taken, "call", "a method, as interface.member")?);
    (ask.signature, ask.args) = read_values(rest, taken)?;
    Ok(Verb::Call(Box::new(ask)))
}

fn read_emit<'a>(
    rest: &mut (impl Iterator<Item = &'a str> + Clone),
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    let destination = need(
        rest,
        taken,
        "emit",
        "a destination or -, a path and a signal",
    )?;
    let path = need(rest, taken, "emit", "a path")?.to_owned();
    let (interface, member) =
        split_member(need(rest, taken, "emit", "a signal, as interface.member")?);
    let interface = interface.ok_or("a signal needs its interface: interface.member")?;
    let (signature, args) = read_values(rest, taken)?;
    let destination = (destination != "-").then(|| destination.to_owned());
    Ok(Verb::Emit(Box::new(crate::drive::act::EmitAsk {
        destination,
        path,
        interface,
        member,
        signature,
        args,
    })))
}

fn read_set<'a>(
    rest: &mut (impl Iterator<Item = &'a str> + Clone),
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    let destination = need(
        rest,
        taken,
        "set",
        "a destination, a path, a property and a value",
    )?
    .to_owned();
    let path = need(rest, taken, "set", "a path")?.to_owned();
    let (interface, property) = split_member(need(
        rest,
        taken,
        "set",
        "a property, as interface.property",
    )?);
    let interface = interface.ok_or("a property needs its interface: interface.property")?;
    let (signature, value) = read_values(rest, taken)?;
    if crate::drive::args::types(&signature).map(|t| t.len()) != Ok(1) {
        return Err("`set` takes one value: Its signature, then the value".to_owned());
    }
    Ok(Verb::Set(Box::new(SetAsk {
        destination,
        path,
        interface,
        property,
        signature,
        value,
    })))
}

fn read_own<'a>(
    rest: &mut impl Iterator<Item = &'a str>,
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    let mut replace = false;
    let name = loop {
        match need(rest, taken, "own", "a name and how many seconds to hold it")? {
            "--replace" => replace = true,
            other => break other.to_owned(),
        }
    };
    let hold = duration(
        need(rest, taken, "own", "how many seconds to hold it")?,
        "own",
    )?;
    Ok(Verb::Own {
        name,
        hold,
        replace,
    })
}

fn read_replay<'a>(
    rest: &mut impl Iterator<Item = &'a str>,
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    let mut ask = crate::drive::replay::ReplayAsk {
        path: PathBuf::new(),
        speed: None,
        service: None,
    };
    ask.path = loop {
        match need(rest, taken, "replay", "a capture")? {
            "--speed" => {
                let n = need(rest, taken, "replay", "a speed after --speed")?;
                ask.speed = Some(speed(n, "--speed")?);
            }
            "--service" => {
                ask.service =
                    Some(need(rest, taken, "replay", "a name after --service")?.to_owned());
            }
            other if other.starts_with("--") => {
                return Err(format!("`replay` doesn't take `{other}`"));
            }
            other => break PathBuf::from(other),
        }
    };
    Ok(Verb::Replay(Box::new(ask)))
}

fn read_load<'a>(
    rest: &mut impl Iterator<Item = &'a str>,
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    let mut size = 0_usize;
    let rate = loop {
        match need(rest, taken, "load", "a rate a second and how many seconds")? {
            "--size" => {
                let n = need(rest, taken, "load", "a number of bytes after --size")?;
                size = n
                    .parse()
                    .ok()
                    .filter(|n| *n <= 1 << 20)
                    .ok_or("`--size` takes a number of bytes, up to 1048576")?;
            }
            other if other.starts_with("--") => {
                return Err(format!("`load` doesn't take `{other}`"));
            }
            other => {
                break other
                    .parse::<f64>()
                    .ok()
                    .filter(|r| r.is_finite())
                    .ok_or_else(|| format!("`load {other}`: The rate is a number a second"))?;
            }
        }
    };
    if !(1.0 / crate::span::MAX_SECONDS..=1_000_000.0).contains(&rate) {
        return Err(
            "`load` takes a rate of at least one a year and up to 1000000 a second".to_owned(),
        );
    }
    let length = duration(need(rest, taken, "load", "how many seconds")?, "load")?;
    Ok(Verb::Load { rate, length, size })
}

/// `relay` takes the rest of the chain as the program and its arguments.
fn read_relay<'a>(
    rest: &mut impl Iterator<Item = &'a str>,
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    use crate::mechanism::messages::Bodies;
    let mut bodies = Bodies::Length;
    let first = loop {
        match need(rest, taken, "relay", "a program to run")? {
            "--bodies" => {
                bodies = match need(
                    rest,
                    taken,
                    "relay",
                    "length, hash, decoded or raw after --bodies",
                )? {
                    "length" => Bodies::Length,
                    "hash" => Bodies::Hash,
                    "decoded" => Bodies::Decoded,
                    "raw" => Bodies::Raw,
                    other => {
                        return Err(format!(
                            "`--bodies` takes length, hash, decoded or raw, not `{other}`"
                        ));
                    }
                };
            }
            "--" => break need(rest, taken, "relay", "a program to run")?,
            other => break other,
        }
    };
    let mut program = vec![first.to_owned()];
    for w in rest.by_ref() {
        taken.push(w);
        program.push(w.to_owned());
    }
    Ok(Verb::Relay(Box::new(crate::drive::relay::RelayAsk {
        program,
        bodies,
    })))
}

/// `sandbox probe` takes the rest of the chain as the proxy's options.
fn read_sandbox<'a>(
    rest: &mut impl Iterator<Item = &'a str>,
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    use crate::drive::sandbox::{NamesFrom, ProbeAsk};
    match need(rest, taken, "sandbox", "what to do: probe")? {
        "probe" => {}
        other => return Err(format!("`sandbox` doesn't do `{other}`: it does probe")),
    }
    let mut ask = ProbeAsk {
        names_from: NamesFrom::Bus,
        proxy: "xdg-dbus-proxy".into(),
        stand_ins: Vec::new(),
        on_bus: false,
        app: None,
        instance: None,
        options: Vec::new(),
    };
    let mut stand_in_next = false;
    let mut app_next = false;
    let mut instance_next = false;
    let mut started = false;
    let mut proxy_next = false;
    for w in rest.by_ref() {
        taken.push(w);
        if proxy_next {
            ask.proxy = w.into();
            proxy_next = false;
            continue;
        }
        if app_next {
            ask.app = Some(w.to_owned());
            app_next = false;
            continue;
        }
        if instance_next {
            ask.instance = Some(w.to_owned());
            instance_next = false;
            continue;
        }
        if stand_in_next {
            ask.stand_ins
                .push(w.split(',').map(str::to_owned).collect());
            stand_in_next = false;
            continue;
        }
        match w {
            "--" if !started => started = true,
            "--proxy" if !started => proxy_next = true,
            "--stand-in" if !started => stand_in_next = true,
            "--app" if !started => app_next = true,
            "--instance" if !started => instance_next = true,
            "--on-bus" if !started => {
                ask.on_bus = true;
                ask.names_from = NamesFrom::None;
            }
            "--no-names" if !started => ask.names_from = NamesFrom::None,
            other => {
                started = true;
                ask.options.push(other.to_owned());
            }
        }
    }
    if ask.options.is_empty() && ask.app.is_none() && ask.instance.is_none() {
        return Err(
            "`sandbox probe` needs the proxy's options, such as --filter --talk=org.example.Name"
                .to_owned(),
        );
    }
    Ok(Verb::SandboxProbe(Box::new(ask)))
}

/// `policy probe [--base open|system] [--implementation daemon|broker|both]
/// [--probe LINE]... [--probes FILE] FILE`.
fn read_policy<'a>(
    rest: &mut impl Iterator<Item = &'a str>,
    taken: &mut Vec<&'a str>,
) -> Result<Verb, String> {
    use crate::policy::grammar::Implementation;
    use crate::policy::probe::{Base, Probe};
    match need(rest, taken, "policy", "what to do: probe")? {
        "probe" => {}
        other => return Err(format!("`policy` doesn't do `{other}`: it does probe")),
    }
    let mut base = Base::Open;
    let mut which = vec![Implementation::Daemon, Implementation::Broker];
    let mut probes = Vec::new();
    let file = loop {
        match need(rest, taken, "policy probe", "a policy file")? {
            "--base" => {
                base = match need(rest, taken, "policy probe", "open or system after --base")? {
                    "open" => Base::Open,
                    "system" => Base::System,
                    other => return Err(format!("`--base` takes open or system, not `{other}`")),
                };
            }
            "--implementation" => {
                which = match need(
                    rest,
                    taken,
                    "policy probe",
                    "daemon, broker or both after --implementation",
                )? {
                    "daemon" => vec![Implementation::Daemon],
                    "broker" => vec![Implementation::Broker],
                    "both" => vec![Implementation::Daemon, Implementation::Broker],
                    other => {
                        return Err(format!(
                            "`--implementation` takes daemon, broker or both, not `{other}`"
                        ));
                    }
                };
            }
            "--probe" => probes.push(Probe::parse(need(
                rest,
                taken,
                "policy probe",
                "a probe after --probe",
            )?)?),
            "--probes" => {
                let path = need(rest, taken, "policy probe", "a file after --probes")?;
                let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
                for l in text
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                {
                    probes.push(Probe::parse(l)?);
                }
            }
            other if other.starts_with("--") => {
                return Err(format!("`policy probe` doesn't take `{other}`"));
            }
            other => break PathBuf::from(other),
        }
    };
    Ok(Verb::PolicyProbe(Box::new(
        crate::drive::policy::PolicyAsk {
            file,
            base,
            which,
            probes,
        },
    )))
}

/// Reads one of the commands that act on a bus, or `None` for any other.
fn read_act<'a>(
    name: &str,
    rest: &mut (impl Iterator<Item = &'a str> + Clone),
) -> Result<Option<(Verb, Vec<&'a str>)>, String> {
    let first = match name {
        "call" => "call",
        "emit" => "emit",
        "set" => "set",
        "own" => "own",
        "start" => "start",
        "replay" => "replay",
        "load" => "load",
        "relay" => "relay",
        "sandbox" => "sandbox",
        "policy" => "policy",
        _ => return Ok(None),
    };
    let mut taken = vec![first];
    let verb = match first {
        "call" => read_call(rest, &mut taken)?,
        "emit" => read_emit(rest, &mut taken)?,
        "set" => read_set(rest, &mut taken)?,
        "own" => read_own(rest, &mut taken)?,
        "replay" => read_replay(rest, &mut taken)?,
        "load" => read_load(rest, &mut taken)?,
        "relay" => read_relay(rest, &mut taken)?,
        "sandbox" => read_sandbox(rest, &mut taken)?,
        "policy" => read_policy(rest, &mut taken)?,
        _ => Verb::Start(need(rest, &mut taken, "start", "the name of a service")?.to_owned()),
    };
    Ok(Some((verb, taken)))
}

/// Reads one command, whose name is `name`, with its arguments from `rest`.
fn read_verb<'a>(
    name: &str,
    word: &'a str,
    rest: &mut (impl Iterator<Item = &'a str> + Clone),
) -> Result<(Verb, Vec<&'a str>), String> {
    if let Some(acted) = read_act(name, rest)? {
        return Ok(acted);
    }
    let mut need = |what: &str| rest.next().ok_or_else(|| format!("`{name}` needs {what}"));
    Ok(match name {
        "pause" => {
            let length = need("a number of seconds")?;
            (
                Verb::Pause(duration(length, "pause")?),
                vec!["pause", length],
            )
        }
        "session" => (Verb::Session, vec![word]),
        "run" => {
            let path = need("the path of a script")?;
            (Verb::Run(PathBuf::from(path)), vec!["run", path])
        }
        "play" => {
            let path = need("the path of a recording")?;
            (Verb::Play(PathBuf::from(path), 1.0), vec!["play", path])
        }
        "convert" => {
            let input = need("an input file and an output file")?;
            let output = need("an output file")?;
            (
                Verb::Convert(PathBuf::from(input), PathBuf::from(output)),
                vec!["convert", input, output],
            )
        }
        _ => {
            let topic: Vec<&str> = rest.collect();
            let verb = Verb::Help(topic.iter().map(|t| (*t).to_owned()).collect());
            (verb, std::iter::once("help").chain(topic).collect())
        }
    })
}

/// Reads the words after the flags into steps.
///
/// An error is a usage error and is worded for the person who typed the chain.
pub(crate) fn parse(words: &[String]) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    let mut attempts = 1;
    let mut soft = false;
    let mut pending: Vec<&str> = Vec::new();
    let mut rest = words.iter().map(String::as_str).peekable();
    while let Some(word) = rest.next() {
        match word {
            "soft" => {
                soft = true;
                pending.push(word);
            }
            "retry" => {
                let count = rest
                    .next()
                    .ok_or("`retry` needs a count and a command after it")?;
                attempts = count
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| {
                        format!("`retry {count}`: The count is a whole number, at least 1")
                    })?;
                pending.extend([word, count]);
            }
            _ => {
                let name = canonical(word).ok_or_else(|| format!("unknown command `{word}`"))?;
                let (mut verb, mut written) = read_verb(name, word, &mut rest)?;
                // `play` takes a speed when a number follows the path.
                if let Verb::Play(_, speed) = &mut verb
                    && let Some(factor) = rest.peek().and_then(|next| next.parse::<f64>().ok())
                {
                    if !(crate::span::MIN_SPEED..=crate::span::MAX_SPEED).contains(&factor) {
                        return Err(format!(
                            "`play ... {factor}`: The speed is a number from {} to {}",
                            crate::span::MIN_SPEED,
                            crate::span::MAX_SPEED
                        ));
                    }
                    *speed = factor;
                    written.push(rest.next().unwrap_or_default());
                }
                let text = join_words(written.iter().copied());
                let line = join_words(pending.iter().copied().chain(written));
                steps.push(Step {
                    verb,
                    text,
                    written: line,
                    attempts,
                    soft,
                });
                attempts = 1;
                soft = false;
                pending.clear();
            }
        }
    }
    if let Some(last) = pending.first() {
        return Err(format!(
            "`{last}` changes the command after it, and none follows"
        ));
    }
    Ok(steps)
}

/// One line of a script or a recording.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FileLine {
    /// The line's number in the file, from 1.
    pub number: usize,
    /// When the line's chain started, from the start of the run. Only a
    /// recording has it.
    pub at: Option<Duration>,
    pub words: Vec<String>,
}

/// `{env:NAME}` in a word is the value of that environment variable.
fn expand(word: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = word;
    while let Some(start) = rest.find("{env:") {
        let end = rest[start..]
            .find('}')
            .ok_or_else(|| format!("`{word}`: `{{env:` is never closed"))?
            + start;
        let name = &rest[start + 5..end];
        let value =
            std::env::var(name).map_err(|_| format!("`{{env:{name}}}`: The variable isn't set"))?;
        out.push_str(&rest[..start]);
        out.push_str(&value);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Reads a script or a recording. Empty lines and lines that start with `#`
/// are passed over. A line of a recording starts with `@<seconds>`.
pub(crate) fn read_file(text: &str) -> Result<Vec<FileLine>, String> {
    let mut lines = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut words = split_line(trimmed).map_err(|e| format!("line {number}: {e}"))?;
        let at = match words.first().and_then(|w| w.strip_prefix('@')) {
            Some(offset) => {
                let at = duration(offset, "@").map_err(|e| format!("line {number}: {e}"))?;
                words.remove(0);
                Some(at)
            }
            None => None,
        };
        let words = words
            .iter()
            .map(|w| expand(w))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("line {number}: {e}"))?;
        lines.push(FileLine { number, at, words });
    }
    Ok(lines)
}

/// A recording: Each command a run made, with the moment it started.
pub(crate) fn recording(entries: &[(f64, &str)]) -> String {
    let mut text = format!("{RECORDING_HEADER}\n");
    for (at, line) in entries {
        let _ = writeln!(text, "@{at:.3} {line}");
    }
    text
}

fn is_recording(path: &Path) -> Result<bool, String> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("dbusdo") => Ok(true),
        Some("dbusdo-script") => Ok(false),
        _ => Err(format!(
            "{}: The name ends in neither `.dbusdo` (a recording) nor `.dbusdo-script` (a script)",
            path.display()
        )),
    }
}

/// Writes a recording as a script, or a script as a recording, by what the
/// two names end in. A script made from a recording loses the timing. A
/// recording made from a script has every line at the start, so it plays
/// back with no waits.
pub(crate) fn convert(input: &Path, output: &Path) -> Result<(), String> {
    let (from_recording, to_recording) = (is_recording(input)?, is_recording(output)?);
    if from_recording == to_recording {
        return Err(
            "the two files are of one kind: Convert between `.dbusdo` and `.dbusdo-script`"
                .to_owned(),
        );
    }
    let text = std::fs::read_to_string(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let lines = read_file(&text)?;
    let written: Vec<String> = lines
        .iter()
        .map(|line| join_words(line.words.iter().map(String::as_str)))
        .collect();
    let out = if to_recording {
        recording(
            &written
                .iter()
                .map(|line| (0.0, line.as_str()))
                .collect::<Vec<_>>(),
        )
    } else {
        let mut script = format!("# dbusdo script, from {}\n", input.display());
        for line in &written {
            let _ = writeln!(script, "{line}");
        }
        script
    };
    std::fs::write(output, out).map_err(|e| format!("{}: {e}", output.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        split_line(line).unwrap()
    }

    #[test]
    fn a_chain_is_read_left_to_right() {
        let steps = parse(&words("pause 1 pause 0.25 session")).unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].verb, Verb::Pause(Duration::from_secs(1)));
        assert_eq!(steps[1].verb, Verb::Pause(Duration::from_millis(250)));
        assert_eq!(steps[2].verb, Verb::Session);
    }

    #[test]
    fn retry_and_soft_change_the_next_command_and_no_other() {
        let steps = parse(&words("soft retry 3 pause 1 pause 2")).unwrap();
        assert_eq!((steps[0].attempts, steps[0].soft), (3, true));
        assert_eq!((steps[1].attempts, steps[1].soft), (1, false));
        let steps = parse(&words("retry 2 soft pause 1")).unwrap();
        assert_eq!((steps[0].attempts, steps[0].soft), (2, true));
    }

    #[test]
    fn a_step_is_written_as_a_line_that_reads_back_to_it() {
        for line in [
            "soft retry 3 pause 1",
            "play \"my file.dbusdo\" 2",
            "convert a.dbusdo b.dbusdo-script",
            "repl",
        ] {
            let step = parse(&words(line)).unwrap().remove(0);
            let again = parse(&words(&step.written)).unwrap().remove(0);
            assert_eq!(again, step, "{line}");
        }
    }

    #[test]
    fn play_takes_a_speed_when_a_number_follows() {
        let steps = parse(&words("play a.dbusdo 2.0 pause 1")).unwrap();
        assert_eq!(steps[0].verb, Verb::Play(PathBuf::from("a.dbusdo"), 2.0));
        assert_eq!(steps[1].verb, Verb::Pause(Duration::from_secs(1)));
        let steps = parse(&words("play a.dbusdo pause 1")).unwrap();
        assert_eq!(steps[0].verb, Verb::Play(PathBuf::from("a.dbusdo"), 1.0));
    }

    #[test]
    fn a_length_that_a_duration_can_t_hold_is_a_usage_error_everywhere_one_is_read() {
        for line in [
            "pause 1e300",
            "pause 99999999999999999999",
            "pause inf",
            "pause nan",
            "call --timeout 1e300 a /b c.d.E",
            "call --interval 1e300 --repeat 2 a /b c.d.E",
            "call --max-p99 1e300 a /b c.d.E",
            "own n 1e300",
            "load 10 1e300",
            "load 1e-320 1",
            "replay --speed 1e-30 rec.json",
            "play a.dbusdo 1e-30",
            "play a.dbusdo 1e300",
        ] {
            let outcome = std::panic::catch_unwind(|| parse(&words(line)));
            let parsed = outcome.unwrap_or_else(|_| panic!("`{line}` panicked"));
            assert!(parsed.is_err(), "`{line}` should be refused");
        }
        let at = read_file("@6666666666666666666666666666666666666666666666666 pause 0\n");
        assert!(at.is_err(), "an @ offset of that size is refused");
        // A year is still a length, and the slowest sensible rate a rate.
        assert!(parse(&words("pause 31557600")).is_ok());
        assert!(parse(&words("load 0.0000004 1")).is_ok());
    }

    #[test]
    fn help_takes_the_rest_of_the_chain_as_its_topic() {
        let steps = parse(&words("pause 0 help retry")).unwrap();
        assert_eq!(steps[1].verb, Verb::Help(vec!["retry".to_owned()]));
        assert_eq!(steps[1].text, "help retry");
    }

    #[test]
    fn another_name_of_a_command_is_the_same_command() {
        for name in ["session", "repl", "interactive"] {
            assert_eq!(
                parse(&words(name)).unwrap()[0].verb,
                Verb::Session,
                "{name}"
            );
        }
    }

    #[test]
    fn what_cannot_be_read_is_refused_with_its_reason() {
        for (line, part) in [
            ("frobnicate", "unknown command `frobnicate`"),
            ("pause", "needs a number of seconds"),
            ("pause soon", "number of seconds"),
            ("pause -1", "0 or more"),
            ("retry", "needs a count"),
            ("retry 0 pause 1", "at least 1"),
            ("retry x pause 1", "whole number"),
            ("pause 1 soft", "none follows"),
            ("retry 2", "none follows"),
            ("run", "path of a script"),
            ("convert a.dbusdo", "an output file"),
            ("play a.dbusdo 0", "number from 0.000001"),
        ] {
            let error = parse(&words(line)).unwrap_err();
            assert!(error.contains(part), "`{line}` gave `{error}`");
        }
    }

    #[test]
    fn a_line_splits_at_spaces_outside_quotes() {
        assert_eq!(
            words("a  \"b c\" d\"e f\"g \"\""),
            ["a", "b c", "de fg", ""]
        );
        assert_eq!(words(r#""a \"quoted\" \\ word""#), [r#"a "quoted" \ word"#]);
        assert!(split_line("\"open").unwrap_err().contains("never closed"));
    }

    #[test]
    fn a_file_is_read_with_its_comments_passed_over_and_its_times_kept() {
        let lines =
            read_file("# a recording\n\n@0.000 pause 1\n@1.250 soft pause 2\npause 3\n").unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[0].number, lines[0].at), (3, Some(Duration::ZERO)));
        assert_eq!(lines[1].at, Some(Duration::from_millis(1250)));
        assert_eq!(lines[1].words, ["soft", "pause", "2"]);
        assert_eq!(lines[2].at, None);
        assert!(
            read_file("pause {env:LAMCO_DBUS_TOOLS_NO_SUCH_VARIABLE}")
                .unwrap_err()
                .contains("line 1")
        );
    }

    #[test]
    fn a_recording_becomes_a_script_and_a_script_a_recording() {
        let dir = std::env::temp_dir().join(format!("dbusdo-convert-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (rec, script, back) = (
            dir.join("a.dbusdo"),
            dir.join("a.dbusdo-script"),
            dir.join("b.dbusdo"),
        );
        std::fs::write(&rec, recording(&[(0.0, "pause 1"), (1.5, "soft pause 2")])).unwrap();
        convert(&rec, &script).unwrap();
        let lines = read_file(&std::fs::read_to_string(&script).unwrap()).unwrap();
        assert_eq!(lines.iter().map(|l| l.at).collect::<Vec<_>>(), [None, None]);
        convert(&script, &back).unwrap();
        let lines = read_file(&std::fs::read_to_string(&back).unwrap()).unwrap();
        assert_eq!(lines[1].words, ["soft", "pause", "2"]);
        assert_eq!(lines[1].at, Some(Duration::ZERO));
        assert!(convert(&rec, &back).unwrap_err().contains("one kind"));
        assert!(
            convert(&rec, &dir.join("x.txt"))
                .unwrap_err()
                .contains("ends in neither")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_chain_is_no_steps() {
        let steps = parse(&[]).unwrap();
        assert!(steps.is_empty(), "{steps:?}");
    }
}
