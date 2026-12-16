//! `dbussee`: The commands that watch and read.
//!
//! In this version they ask the bus about itself (layer 1) and read `/proc`
//! (layer 0). Nothing here calls a service, and nothing can start one.

use std::fmt::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};

use crate::capture::{Capture, CaptureSink};
use crate::layer::Program;
use crate::lens::bus::BusFacts;
use crate::lens::health;
use crate::observe::{self, Wanted};
use crate::program::{EXIT_FAILED, EXIT_OK, Flags, run_help, usage_error};
use crate::span;
use crate::transport::bus::Target;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BusChoice {
    Session,
    System,
    /// The accessibility bus.
    #[value(name = "a11y", alias = "accessibility")]
    A11y,
}

#[derive(Debug, Parser)]
#[command(disable_help_subcommand = true)]
struct See {
    #[command(flatten)]
    flags: Flags,
    /// Which bus to look at
    #[arg(long, global = true, value_enum, default_value_t = BusChoice::Session, value_name = "BUS")]
    bus: BusChoice,
    /// A bus by its address, in place of `--bus`
    #[arg(long, global = true, value_name = "ADDRESS")]
    address: Option<String>,
    /// Write the capture to this file
    #[arg(long, global = true, value_name = "PATH")]
    out: Option<PathBuf>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Which bus this is, which program is the bus, and what it says of itself
    Bus,
    /// Who owns which name, who waits for one, and the process behind each connection
    Names,
    /// Everything this version can read of a bus, as one capture
    Observe,
    /// Observe, then the health summary of that capture
    Check,
    /// Listen to the bus's traffic for a time and record each message
    Record(RecordArgs),
    /// Show the bus's traffic as it happens, a line for each message
    Watch(WatchArgs),
    /// Listen a short time, then show the calls still waiting for a reply and who waits on whom
    Pending(PendingArgs),
    /// The bus's counters, polled, and what each connection has waiting to be read
    Stats {
        /// How many polls
        #[arg(long, default_value_t = 1, value_name = "N")]
        count: u32,
        /// Seconds between polls
        #[arg(long, default_value_t = 1.0, value_name = "SECONDS")]
        every: f64,
        /// The most connections to show, the most held for first
        #[arg(long, default_value_t = 20, value_name = "N")]
        top: usize,
    },
    /// A running service's objects and interfaces, asked with the flag that forbids starting it
    Introspect {
        /// The service: Its well-known or unique name
        service: String,
        /// Where in its tree to start
        #[arg(long, default_value = "/", value_name = "PATH")]
        path: String,
        /// The most objects to ask
        #[arg(long, default_value_t = crate::mechanism::interfaces::MAX_OBJECTS, value_name = "N")]
        max_objects: usize,
    },
    /// The bus's and the service manager's journal lines for the last while
    Journal {
        /// How far back: 90s, 30m, 2h
        #[arg(long, default_value = "10m", value_name = "SPAN")]
        since: String,
    },
    /// What each sandbox is granted on the buses, and each running Flatpak application's proxy and connections
    Sandbox {
        #[command(subcommand)]
        what: SandboxWhat,
    },
    /// The bus's policy, service files, units, permission actions and profiles, read from files, for an audit
    Audit {
        #[command(subcommand)]
        what: AuditWhat,
    },
    /// Every command in detail, or one command or group in full
    Help {
        /// A command or a group of commands
        topic: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
enum AuditWhat {
    /// Read everything an audit needs, and the table and findings of it
    Collect {
        /// Audit the session bus; the system bus otherwise
        #[arg(long)]
        session: bool,
        /// Read a copy of a machine under this directory instead of this one
        #[arg(long, value_name = "DIR")]
        root: Option<std::path::PathBuf>,
        /// Don't ask the live bus who owns each name
        #[arg(long)]
        no_bus: bool,
        /// Don't score units with systemd-analyze, which takes a moment for each
        #[arg(long)]
        no_score: bool,
        /// Write the collection as a capture to this file
        #[arg(long, value_name = "FILE")]
        out: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand, Debug)]
enum SandboxWhat {
    /// Every Flatpak application, running instance, Snap profile and Firejail profile, in brief
    List {
        /// Write the inventory as a capture to this file
        #[arg(long, value_name = "FILE")]
        out: Option<std::path::PathBuf>,
    },
    /// What a program sees from here: Run it inside a sandbox, for its bus, its names and its environment
    Inside,
    /// One in full: A Flatpak application's id, a Snap profile's label, or a Firejail profile's name
    Show {
        /// What to show
        name: String,
    },
}

/// How much of each message body to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BodiesChoice {
    Length,
    Hash,
    Decoded,
    Raw,
}

/// What every command that listens takes: What to listen to, how much of
/// each body to keep, and the guard's budget.
#[derive(Debug, clap::Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent flag of the command line"
)]
struct ListenArgs {
    /// A name whose traffic to take, both ways. May be given more than once
    #[arg(long, value_name = "NAME")]
    service: Vec<String>,
    /// A match rule, as the bus reads it. May be given more than once
    #[arg(long = "match", value_name = "RULE")]
    rules: Vec<String>,
    /// Every message on the bus
    #[arg(long)]
    all: bool,
    /// How much of each body to keep
    #[arg(long, value_enum, default_value_t = BodiesChoice::Length)]
    bodies: BodiesChoice,
    /// Bytes that may wait between reading and writing, in MiB, past which the listener detaches itself
    #[arg(long, value_name = "MIB")]
    budget: Option<u64>,
    /// Listen to a system bus whose dbus-daemon has the monitoring flaw fixed in 1.16.4
    #[arg(long)]
    accept_known_flaw: bool,
    /// Have dbussee-monitor read and guard in a process of its own. On by itself for the system bus without root
    #[arg(long)]
    helper: bool,
    /// Read with this command's own monitor, even when dbuskeep keeps the bus
    #[arg(long)]
    no_keep: bool,
    /// Have dbuskeep apply --service and --match as the specification reads them, where this bus reads them otherwise
    #[arg(long, conflicts_with_all = ["no_keep", "helper", "all"])]
    rules_as_specified: bool,
}

#[derive(Debug, clap::Args)]
struct WatchArgs {
    #[command(flatten)]
    listen: ListenArgs,
    /// How long to watch, in seconds. 0, the default, is until Ctrl-C
    #[arg(long, default_value_t = 0, value_name = "SECONDS")]
    duration: u64,
}

#[derive(Debug, clap::Args)]
struct PendingArgs {
    #[command(flatten)]
    listen: ListenArgs,
    /// How long to listen before reading what's waiting, in seconds
    #[arg(long, default_value_t = 5, value_name = "SECONDS")]
    duration: u64,
}

#[derive(Debug, clap::Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent flag of the command line"
)]
struct RecordArgs {
    #[command(flatten)]
    listen: ListenArgs,
    /// How long to listen, in seconds
    #[arg(long, default_value_t = 10, value_name = "SECONDS")]
    duration: u64,
    /// The most messages to record. Default: 20000 kept in memory, 200000 in a ring, none in a stream
    #[arg(long, value_name = "N")]
    max_messages: Option<u64>,
    /// Write the capture to `--out` as it is taken, a line for each record
    #[arg(long, conflicts_with = "ring")]
    stream: bool,
    /// The size at which a stream ends itself, in MiB. 0 is no cap
    #[arg(long, default_value_t = 1024, value_name = "MIB", requires = "stream")]
    size_cap: u64,
    /// End when this file appears
    #[arg(long, value_name = "PATH")]
    until_file: Option<PathBuf>,
    /// Keep only the last this many seconds, and write them when a trigger fires
    #[arg(long, value_name = "SECONDS")]
    ring: Option<u64>,
    /// Seconds to keep recording after a ring fires
    #[arg(long, default_value_t = 5, value_name = "SECONDS", requires = "ring")]
    after: u64,
    /// Fire the ring on an error reply: Any, or the one named
    #[arg(long, value_name = "NAME", num_args = 0..=1, require_equals = true, requires = "ring")]
    #[expect(
        clippy::option_option,
        reason = "clap's form for a flag whose value may be left out"
    )]
    on_error: Option<Option<String>>,
    /// Fire the ring on a call with no reply after this many milliseconds
    #[arg(long, value_name = "MS", requires = "ring")]
    on_pending: Option<u64>,
    /// Fire the ring at once: With dbuskeep keeping the bus, on the last --ring seconds it kept
    #[arg(long, requires = "ring")]
    now: bool,
    /// Don't read the host's journal for the recording's span
    #[arg(long)]
    no_host: bool,
    /// Also take the kernel's stamps at every bus socket from dbuskeep kernel, for the recording's span
    #[arg(long, conflicts_with = "ring")]
    kernel: bool,
    /// Poll the bus's counters every this many seconds while recording
    #[arg(long, value_name = "SECONDS")]
    stats: Option<f64>,
    /// Also write each message's bytes to this file, in the standard capture format (pcapng)
    #[arg(long, value_name = "PATH", conflicts_with = "ring")]
    pcap: Option<PathBuf>,
}

pub(crate) fn command() -> clap::Command {
    See::command()
}

fn target_of(line: &See) -> Target {
    match (&line.address, line.bus) {
        (Some(address), _) => Target::Address(address.clone()),
        (None, BusChoice::Session) => Target::Session,
        (None, BusChoice::System) => Target::System,
        (None, BusChoice::A11y) => Target::Accessibility,
    }
}

/// The rules a listening command sends, or why it can't run.
fn rules_of(line: &See, listen: &ListenArgs, command: &str) -> Result<Vec<String>, ExitCode> {
    let mut rules: Vec<String> = listen
        .service
        .iter()
        .flat_map(|s| crate::listen::service_rules(s))
        .collect();
    rules.extend(listen.rules.iter().cloned());
    if rules.is_empty() && !listen.all {
        return Err(usage_error(
            &line.flags,
            &format!(
                "{command} needs what to listen to: --service NAME, --match RULE, or --all for every message. \
                 Listening to everything costs the bus a copy of every message, so it is never the default."
            ),
        ));
    }
    crate::transport::monitor::check_rules(&rules)
        .map_err(|message| usage_error(&line.flags, &message))?;
    Ok(rules)
}

/// What a listening command asks of the recorder.
fn ask_of(
    line: &See,
    listen: &ListenArgs,
    rules: Vec<String>,
    duration: u64,
    form: crate::listen::Form,
) -> crate::listen::Ask {
    use crate::mechanism::messages::Bodies;
    crate::listen::Ask {
        target: target_of(line),
        rules,
        all: listen.all,
        duration: std::time::Duration::from_secs(duration),
        bodies: match listen.bodies {
            BodiesChoice::Length => Bodies::Length,
            BodiesChoice::Hash => Bodies::Hash,
            BodiesChoice::Decoded => Bodies::Decoded,
            BodiesChoice::Raw => Bodies::Raw,
        },
        budget_mib: listen.budget,
        max_messages: form.default_cap(),
        form,
        until_file: None,
        pcap: None,
        accept_known_flaw: listen.accept_known_flaw,
        host: false,
        stats_every: None,
        // Only a privileged connection may monitor the system bus, so an
        // ordinary user's recording of it goes through the helper.
        helper: listen.helper
            || (target_of(line) == Target::System && !rustix::process::geteuid().is_root()),
        keep: !listen.no_keep && !listen.helper,
        kernel: false,
        as_specified: listen.rules_as_specified,
    }
}

/// Runs `record`, and gives its exit code.
fn record(line: &See, args: &RecordArgs) -> anyhow::Result<ExitCode> {
    use crate::listen;
    let rules = match rules_of(line, &args.listen, "record") {
        Ok(rules) => rules,
        Err(code) => return Ok(code),
    };
    let Some(form) = form_of(line, args) else {
        return Ok(usage_error(
            &line.flags,
            "--stream writes the capture as it is taken, so it needs --out <file> to write it to.",
        ));
    };
    if let Some(path) = args.until_file.as_ref().filter(|p| p.exists()) {
        return Ok(usage_error(
            &line.flags,
            &format!(
                "--until-file {} already exists, so the recording would end at once. Remove it first.",
                path.display()
            ),
        ));
    }
    if args
        .stats
        .is_some_and(|s| s > 0.0 && span::from_seconds(s).is_none())
    {
        return Ok(usage_error(
            &line.flags,
            "--stats takes a number of seconds, at most a year.",
        ));
    }
    let cap = args.max_messages.unwrap_or_else(|| form.default_cap());
    let ask = listen::Ask {
        max_messages: cap,
        until_file: args.until_file.clone(),
        pcap: args.pcap.clone(),
        host: !args.no_host,
        kernel: args.kernel,
        stats_every: args.stats.filter(|s| *s > 0.0).and_then(span::from_seconds),
        ..ask_of(line, &args.listen, rules, args.duration, form)
    };
    let outcome = listen::record(Program::See.bin(), &ask)?;
    if let Some(stream) = &outcome.stream {
        if line.flags.json {
            let summary = serde_json::json!({
                "schema_version": crate::capture::CAPTURE_SCHEMA_VERSION,
                "stream": stream.path.display().to_string(),
                "records_written": stream.records,
                "bytes_written": stream.bytes,
                "ended": stream.ended.label(),
                "summary": outcome.summary,
                "done": outcome.done,
            });
            println!("{summary}");
        } else if !line.flags.quiet {
            println!("{}.", outcome.summary);
            println!(
                "Written as a stream to {}: {} records, {} bytes. It ended because {}.",
                stream.path.display(),
                stream.records,
                stream.bytes,
                stream.ended.label()
            );
        }
    } else {
        let sink = DocumentSink {
            json: line.flags.json,
            out: line.out.clone(),
        };
        let printed = sink.emit(&outcome.capture)?;
        if !printed && !line.flags.quiet {
            println!("{}.", outcome.summary);
            if line.out.is_none() {
                println!(
                    "Nothing was written: Give `--out <file>` or `--json` to keep the capture."
                );
            }
        }
    }
    if let Some(why) = &outcome.refused {
        eprintln!("{why}");
    }
    // A recorder that detached itself, a ring that never fired, or a stream
    // that couldn't be written didn't do what it was asked, and says why.
    Ok(ExitCode::from(if outcome.done {
        EXIT_OK
    } else {
        EXIT_FAILED
    }))
}

/// Runs `watch`, and gives its exit code.
fn watch(line: &See, args: &WatchArgs) -> anyhow::Result<ExitCode> {
    let rules = match rules_of(line, &args.listen, "watch") {
        Ok(rules) => rules,
        Err(code) => return Ok(code),
    };
    let form = crate::listen::Form::Watch {
        json: line.flags.json,
    };
    let outcome = crate::listen::record(
        Program::See.bin(),
        &ask_of(line, &args.listen, rules, args.duration, form),
    )?;
    if line.out.is_some() {
        DocumentSink {
            json: false,
            out: line.out.clone(),
        }
        .emit(&outcome.capture)?;
    }
    // The messages are on standard output, and what happened is on standard
    // error, so the output can be piped whole.
    if !line.flags.quiet {
        eprintln!("{}.", outcome.summary);
    }
    if let Some(why) = &outcome.refused {
        eprintln!("{why}");
    }
    Ok(ExitCode::from(if outcome.done {
        EXIT_OK
    } else {
        EXIT_FAILED
    }))
}

/// Runs `pending`, and gives its exit code.
fn pending(line: &See, args: &PendingArgs) -> anyhow::Result<ExitCode> {
    use crate::lens::{
        bus,
        pending::{self, LIMITS},
    };
    let rules = match rules_of(line, &args.listen, "pending") {
        Ok(rules) => rules,
        Err(code) => return Ok(code),
    };
    let form = crate::listen::Form::Document;
    let outcome = crate::listen::record(
        Program::See.bin(),
        &ask_of(line, &args.listen, rules, args.duration, form),
    )?;
    if line.out.is_some() {
        DocumentSink {
            json: false,
            out: line.out.clone(),
        }
        .emit(&outcome.capture)?;
    }
    if let Some(why) = &outcome.refused {
        eprintln!("{why}");
        return Ok(ExitCode::from(EXIT_FAILED));
    }
    let found = pending::of(&outcome.capture);
    let facts = bus::read(&outcome.capture);
    if line.flags.json {
        let calls: Vec<serde_json::Value> = found
            .calls
            .iter()
            .map(|c| {
                serde_json::json!({
                    "caller": c.caller, "destination": c.destination, "callee": c.callee,
                    "interface": c.interface, "member": c.member, "path": c.path,
                    "serial": c.serial, "waited_ns": c.waited_ns, "record": c.record,
                })
            })
            .collect();
        let document = serde_json::json!({
            "schema_version": crate::capture::CAPTURE_SCHEMA_VERSION,
            "messages": found.messages,
            "pending": calls,
            "chains": found.chains,
            "cycles": found.cycles,
            "limits": LIMITS,
            "recording": outcome.summary,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else if !line.flags.quiet {
        print!("{}", pending::text(&found, &facts, Some(args.duration)));
    }
    if !outcome.done {
        eprintln!("{}.", outcome.summary);
    }
    Ok(ExitCode::from(if outcome.done {
        EXIT_OK
    } else {
        EXIT_FAILED
    }))
}

/// Runs `stats`, and gives its exit code.
fn stats(line: &See, count: u32, every: f64, top: usize) -> anyhow::Result<ExitCode> {
    use crate::lens::{ownership, queues, traffic};
    let Some(every) = span::from_seconds(every).filter(|e| !e.is_zero()) else {
        return Ok(usage_error(
            &line.flags,
            "stats needs --count 1 or more and --every more than 0 and at most a year.",
        ));
    };
    if count == 0 {
        return Ok(usage_error(
            &line.flags,
            "stats needs --count 1 or more and --every more than 0 and at most a year.",
        ));
    }
    let target = target_of(line);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut capture = runtime.block_on(observe::take(
        Program::See.bin(),
        target.clone(),
        Wanted {
            identity: true,
            names: true,
        },
    ));
    let polled = runtime.block_on(async {
        let bus = crate::transport::bus::Bus::connect(target).await?;
        let mut polls = Vec::new();
        for i in 0..count {
            if i > 0 {
                tokio::time::sleep(every).await;
            }
            polls.push(crate::mechanism::counters::poll(&bus).await);
        }
        Ok::<_, crate::fault::Fault>(polls)
    });
    let examined = match polled {
        Ok(polls) => {
            capture.records.extend(polls);
            true
        }
        Err(fault) => {
            eprintln!("{}", fault.message);
            false
        }
    };
    let printed = DocumentSink {
        json: line.flags.json,
        out: line.out.clone(),
    }
    .emit(&capture)?;
    if !printed && !line.flags.quiet {
        let t = traffic::read(&capture);
        print!(
            "{}",
            queues::text(&queues::of(&capture), &|u| ownership::label(&t, u), top)
        );
    }
    Ok(ExitCode::from(if examined { EXIT_OK } else { EXIT_FAILED }))
}

/// Runs `journal`, and gives its exit code.
fn audit(line: &See, what: &AuditWhat) -> anyhow::Result<ExitCode> {
    let AuditWhat::Collect {
        session,
        root,
        no_bus,
        no_score,
        out,
    } = what;
    let started = crate::timing::Stamp::instrument_now("started");
    let bus = if *session {
        crate::audit::collect::Which::Session
    } else {
        crate::audit::collect::Which::System
    };
    let root = root
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("/"));
    let c = crate::audit::collect::collect(&root, bus, !no_bus, !no_score);
    if let Some(path) = out {
        crate::audit::write(path, &c, started)?;
    }
    let (rows, found) = crate::lens::audit::findings(&c);
    if line.flags.json {
        let doc = serde_json::json!({ "schema_version": "v1", "table": rows, "findings": found });
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else if !line.flags.quiet {
        let with: Vec<_> = found.into_iter().map(|f| (f, None)).collect();
        print!("{}", crate::lens::audit::text(&c, &rows, &with, &[]));
    }
    Ok(ExitCode::from(EXIT_OK))
}

fn sandbox(line: &See, what: &SandboxWhat) -> anyhow::Result<ExitCode> {
    use crate::sandbox::view;
    let started = crate::timing::Stamp::instrument_now("started");
    let inv = if matches!(what, SandboxWhat::Inside) {
        view::Inventory::default()
    } else {
        view::inventory(Some(target_of(line)))
    };
    match what {
        SandboxWhat::List { out } => {
            if let Some(path) = out {
                view::write(path, &inv, started)?;
            }
            if line.flags.json {
                println!("{}", serde_json::to_string_pretty(&inv)?);
            } else if !line.flags.quiet {
                print!("{}", view::list_text(&inv));
            }
            Ok(ExitCode::from(EXIT_OK))
        }
        SandboxWhat::Inside => {
            let i = view::inside(target_of(line));
            if line.flags.json {
                println!("{}", serde_json::to_string_pretty(&i)?);
            } else if !line.flags.quiet {
                print!("{}", view::inside_text(&i));
            }
            Ok(ExitCode::from(if i.bus_id.is_some() {
                EXIT_OK
            } else {
                EXIT_FAILED
            }))
        }
        SandboxWhat::Show { name } => {
            let Some(text) = view::show_text(&inv, name) else {
                eprintln!(
                    "{name}: No Flatpak application, Snap profile or Firejail profile of that name here."
                );
                return Ok(ExitCode::from(EXIT_FAILED));
            };
            if line.flags.json {
                let one = serde_json::json!({
                    "flatpak": inv.flatpak.iter().find(|a| &a.id == name),
                    "reach": inv.flatpak.iter().find(|a| &a.id == name).map(|a| serde_json::json!({
                        "session": crate::sandbox::flatpak::reach(a, crate::sandbox::flatpak::Bus::Session),
                        "system": crate::sandbox::flatpak::reach(a, crate::sandbox::flatpak::Bus::System),
                    })),
                    "instances": inv.instances.iter().filter(|i| i.app.as_deref() == Some(name)).collect::<Vec<_>>(),
                    "tied": inv.tied.iter().filter(|t| t.app.as_deref() == Some(name)).collect::<Vec<_>>(),
                    "snap": view::snap_profiles_of(&inv, name),
                    "firejail": inv.firejail.iter().find(|p| &p.name == name),
                });
                println!("{}", serde_json::to_string_pretty(&one)?);
            } else if !line.flags.quiet {
                print!("{text}");
            }
            Ok(ExitCode::from(EXIT_OK))
        }
    }
}

fn introspect(line: &See, service: &str, path: &str, max: usize) -> anyhow::Result<ExitCode> {
    use crate::mechanism::interfaces;
    let target = target_of(line);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut capture = runtime.block_on(observe::take(
        Program::See.bin(),
        target.clone(),
        Wanted {
            identity: true,
            names: false,
        },
    ));
    let walked = runtime.block_on(async {
        let bus = crate::transport::bus::Bus::connect(target).await?;
        Ok::<_, crate::fault::Fault>(interfaces::observe(&bus, service, path, max).await)
    });
    let (records, outcome) = match walked {
        Ok(w) => w,
        Err(fault) => {
            eprintln!("dbussee introspect: no bus answered: {}", fault.message);
            return Ok(ExitCode::from(EXIT_FAILED));
        }
    };
    let ran = outcome.status == crate::capture::OutcomeStatus::Ran;
    let detail = outcome.detail.clone().unwrap_or_default();
    capture.dissectors.push(outcome);
    capture.records.extend(records);
    let printed = DocumentSink {
        json: line.flags.json,
        out: line.out.clone(),
    }
    .emit(&capture)?;
    if !printed && !line.flags.quiet {
        use std::fmt::Write as _;
        let mut text = String::new();
        for n in interfaces::nodes_of(&capture.records, Some(service)) {
            let own: Vec<_> = n
                .interfaces
                .iter()
                .filter(|i| !crate::interface::is_standard(&i.name))
                .collect();
            if own.is_empty() {
                continue;
            }
            let _ = writeln!(text, "{}", n.path);
            for i in own {
                let _ = writeln!(
                    text,
                    "  {}: {} methods, {} signals, {} properties",
                    i.name,
                    i.methods.len(),
                    i.signals.len(),
                    i.properties.len()
                );
            }
        }
        let _ = writeln!(text, "{detail}");
        print!("{text}");
    }
    Ok(ExitCode::from(if ran { EXIT_OK } else { EXIT_FAILED }))
}

fn journal(line: &See, since: &str) -> anyhow::Result<ExitCode> {
    use crate::mechanism::journal;
    use crate::record::Native;
    let span = match crate::timing::parse_span(since) {
        Ok(span) => span,
        Err(message) => return Ok(usage_error(&line.flags, &message)),
    };
    let target = target_of(line);
    let session = target != Target::System;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut capture = runtime.block_on(observe::take(
        Program::See.bin(),
        target,
        Wanted {
            identity: true,
            names: false,
        },
    ));
    let of = |member: &str| {
        capture
            .records
            .iter()
            .find(|r| r.mechanism_id == "bus-identity" && r.member == member)
    };
    let driver = of("driver_process")
        .and_then(|r| r.field("pid"))
        .and_then(Native::as_u64);
    let names = of("activatable_names")
        .and_then(|r| r.field("value"))
        .and_then(Native::as_list)
        .map(|l| {
            l.iter()
                .filter_map(Native::as_str)
                .filter(|n| !n.starts_with(':'))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let interest = journal::Interest {
        bus_pids: journal::bus_pids(driver),
        names,
        manager_pid: journal::manager_pid(session),
        units: std::collections::BTreeSet::new(),
    };
    let now = crate::timing::monotonic_now_ns();
    let start = now.saturating_sub(u64::try_from(span.as_nanos()).unwrap_or(u64::MAX));
    let (records, outcome) = journal::observe(&interest, start, now);
    let ran = outcome.status == crate::capture::OutcomeStatus::Ran;
    let detail = outcome.detail.clone().unwrap_or_default();
    capture.dissectors.push(outcome);
    capture.records.extend(records);
    let printed = DocumentSink {
        json: line.flags.json,
        out: line.out.clone(),
    }
    .emit(&capture)?;
    if !printed && !line.flags.quiet {
        for r in capture
            .records
            .iter()
            .filter(|r| r.mechanism_id == "host-journal")
        {
            let at = r.stamps.first().map_or(0, |s| s.value_ns);
            let ago = now.saturating_sub(at) as f64 / 1e9;
            let field = |k: &str| {
                r.field(k)
                    .and_then(Native::as_str)
                    .unwrap_or("-")
                    .to_owned()
            };
            println!(
                "{ago:>9.3} s ago  {:<26}  {}",
                field("from"),
                field("message")
            );
        }
        println!("{detail}");
    }
    Ok(ExitCode::from(if ran { EXIT_OK } else { EXIT_FAILED }))
}

/// How a recording keeps its records. `None` for a stream with no file.
fn form_of(line: &See, args: &RecordArgs) -> Option<crate::listen::Form> {
    use crate::listen::{
        Form,
        ring::{OnError, RingAsk},
    };
    use std::time::Duration;
    if args.stream {
        return line.out.clone().map(|path| Form::Stream {
            path,
            size_cap_bytes: args.size_cap * 1024 * 1024,
        });
    }
    Some(args.ring.map_or(Form::Document, |seconds| {
        Form::Ring(RingAsk {
            window: Duration::from_secs(seconds),
            after: Duration::from_secs(args.after),
            on_error: args
                .on_error
                .clone()
                .map(|name| name.map_or(OnError::Any, OnError::Named)),
            on_pending: args.on_pending.map(Duration::from_millis),
            now: args.now,
        })
    }))
}

/// Writes a recording's capture as the capture sink does, but streamed to
/// the file rather than built in memory first: A recording of many messages
/// would otherwise hold its text twice over on top of its records.
struct DocumentSink {
    json: bool,
    out: Option<PathBuf>,
}

impl DocumentSink {
    fn emit(&self, capture: &Capture) -> anyhow::Result<bool> {
        use std::io::Write as _;
        if let Some(path) = &self.out {
            let file = crate::capture::create_private(path)
                .map_err(|e| anyhow::anyhow!("writing the capture to '{}': {e}", path.display()))?;
            let mut writer = std::io::BufWriter::new(file);
            serde_json::to_writer_pretty(&mut writer, capture)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
            if !self.json {
                eprintln!("capture written to {}", path.display());
            }
        }
        if self.json {
            let mut stdout = std::io::stdout().lock();
            serde_json::to_writer_pretty(&mut stdout, capture)?;
            writeln!(stdout)?;
        }
        Ok(self.json)
    }
}

fn bus_text(facts: &BusFacts) -> String {
    let mut out = String::new();
    let target = facts.target.as_deref().unwrap_or("not named");
    if let Some(why) = &facts.not_examined {
        let _ = writeln!(out, "Bus ({target}): Not examined.\n    {why}");
        return out;
    }
    let version = facts
        .version
        .as_deref()
        .map(|v| format!(" {v}"))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "Bus ({target}): {}{version}",
        facts.implementation.label()
    );
    let _ = writeln!(out, "    {}", facts.basis);
    if let Some(package) = facts.packaged.said() {
        let _ = writeln!(out, "    {package}");
    }
    let _ = writeln!(out, "Id: {}", facts.id.as_deref().unwrap_or("not read"));
    let _ = writeln!(
        out,
        "Process: {}",
        facts.process.as_deref().unwrap_or("not read")
    );
    let features = if facts.features.is_empty() {
        "none listed".to_owned()
    } else {
        facts.features.join(", ")
    };
    let _ = writeln!(out, "Features the bus lists: {features}");
    let _ = writeln!(
        out,
        "Statistics: {}",
        facts.stats.as_deref().unwrap_or("not asked")
    );
    if let Some(count) = facts.activatable {
        let _ = writeln!(out, "Names that can be started: {count}");
    }
    out
}

fn names_text(facts: &BusFacts) -> String {
    let mut out = String::new();
    if let Some(why) = &facts.not_examined {
        let _ = writeln!(out, "Not examined.\n    {why}");
        return out;
    }
    let width = facts
        .names
        .iter()
        .map(|n| n.name.len())
        .max()
        .unwrap_or(4)
        .clamp(4, 48);
    let _ = writeln!(
        out,
        "{:<width$}  {:<8}  {:>7}  {:>6}  {:<16}  UNIT",
        "NAME", "OWNER", "PID", "UID", "PROCESS"
    );
    for name in &facts.names {
        // The bus owns its own name, and has no connection of its own.
        let owner = match name.owner.as_deref() {
            Some(crate::transport::bus::DRIVER) => "the bus",
            Some(owner) => owner,
            None => "-",
        };
        let connection = facts
            .connections
            .iter()
            .find(|c| Some(c.unique_name.as_str()) == name.owner.as_deref());
        let pid = connection
            .and_then(|c| c.pid)
            .map_or_else(|| "-".to_owned(), |p| p.to_string());
        let uid = connection
            .and_then(|c| c.uid)
            .map_or_else(|| "-".to_owned(), |u| u.to_string());
        let process = connection.and_then(|c| c.comm.as_deref()).unwrap_or("-");
        // The last part of the control group names the unit or scope.
        let unit = connection
            .and_then(|c| c.cgroup.as_deref())
            .and_then(|g| g.rsplit('/').next())
            .filter(|u| !u.is_empty())
            .unwrap_or("-");
        let waiting = if name.waiting.is_empty() {
            String::new()
        } else {
            format!("  (waiting: {})", name.waiting.join(", "))
        };
        let _ = writeln!(
            out,
            "{:<width$}  {owner:<8}  {pid:>7}  {uid:>6}  {process:<16}  {unit}{waiting}",
            name.name
        );
    }
    let own = facts
        .own_connection
        .as_deref()
        .map(|n| format!(", and this tool's own ({n})"))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "\n{} well-known names. {} connections{own}.",
        facts.names.len(),
        facts.connections.len()
    );
    out
}

/// Runs one action that looks at a bus. `Ok(true)` when the bus was examined.
fn look(line: &See, action: &Action) -> anyhow::Result<bool> {
    let target = target_of(line);
    let wanted = match action {
        Action::Bus => Wanted {
            identity: true,
            names: false,
        },
        Action::Names => Wanted {
            identity: false,
            names: true,
        },
        _ => Wanted {
            identity: true,
            names: true,
        },
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let capture: Capture = runtime.block_on(observe::take(Program::See.bin(), target, wanted));
    let (facts, summary) = health::of(&capture);
    let sink = CaptureSink {
        json: line.flags.json,
        out: line.out.clone(),
        shareable: false,
    };
    let printed = if matches!(action, Action::Check) {
        sink.emit(&capture.with_summary(&summary))?
    } else {
        sink.emit(&capture)?
    };
    if !printed && !line.flags.quiet {
        match action {
            Action::Bus => print!("{}", bus_text(&facts)),
            Action::Names => print!("{}", names_text(&facts)),
            Action::Check => print!("{}", health::text(&facts, &summary)),
            _ => {
                println!(
                    "{} records from {} mechanisms.",
                    capture.records.len(),
                    capture.dissectors.len()
                );
                if line.out.is_none() {
                    println!(
                        "Nothing was written: Give `--out <file>` or `--json` to keep the capture."
                    );
                }
            }
        }
    }
    Ok(facts.not_examined.is_none())
}

pub(crate) fn run() -> ExitCode {
    let matches = crate::program::parser(Program::See).get_matches();
    let line = match See::from_arg_matches(&matches) {
        Ok(line) => line,
        Err(error) => error.exit(),
    };
    let Some(action) = &line.action else {
        return usage_error(
            &line.flags,
            "dbussee was given no command. Run `dbussee help` for the commands of this version.",
        );
    };
    if let Action::Help { topic } = action {
        return match run_help(Program::See, topic) {
            Ok(()) => ExitCode::from(EXIT_OK),
            Err(message) => usage_error(&line.flags, &message),
        };
    }
    let listened = match action {
        Action::Record(args) => Some(record(&line, args)),
        Action::Watch(args) => Some(watch(&line, args)),
        Action::Pending(args) => Some(pending(&line, args)),
        Action::Journal { since } => Some(journal(&line, since)),
        Action::Introspect {
            service,
            path,
            max_objects,
        } => Some(introspect(&line, service, path, *max_objects)),
        Action::Sandbox { what } => Some(sandbox(&line, what)),
        Action::Audit { what } => Some(audit(&line, what)),
        Action::Stats { count, every, top } => Some(stats(&line, *count, *every, *top)),
        _ => None,
    };
    if let Some(result) = listened {
        return result.unwrap_or_else(|error| {
            eprintln!("{error:#}");
            ExitCode::from(EXIT_FAILED)
        });
    }
    match look(&line, action) {
        // `bus` and `names` exist to show a bus. Without one they didn't do
        // their job. `observe` and `check` report that there is none, which
        // is their job.
        Ok(examined) => ExitCode::from(
            if examined || matches!(action, Action::Observe | Action::Check) {
                EXIT_OK
            } else {
                EXIT_FAILED
            },
        ),
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}
