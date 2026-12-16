//! The `dbuskeep` program: The optional service, and asking it what it
//! holds.

use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::time::Duration;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};

use crate::layer::Program;
use crate::program::{EXIT_FAILED, EXIT_OK, Flags, run_help, usage_error};
use crate::transport::bus::{Bus, Target};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BusChoice {
    Session,
    System,
}

#[derive(Debug, Parser)]
#[command(disable_help_subcommand = true)]
struct Keep {
    #[command(flatten)]
    flags: Flags,
    /// Which bus
    #[arg(long, value_enum, default_value_t = BusChoice::Session, global = true)]
    bus: BusChoice,
    /// A bus by its address, in place of --bus
    #[arg(long, value_name = "ADDRESS", global = true)]
    address: Option<String>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Keep the last minutes of a bus with one monitor, and answer the other programs over a socket of its own
    Run {
        /// How much to keep, in seconds
        #[arg(long, default_value_t = 300, value_name = "SECONDS")]
        window: u64,
        /// The most of it to hold, in MiB, the oldest let go first past it
        #[arg(long, default_value_t = 64, value_name = "MIB")]
        held_cap: u64,
        /// Listen to a system bus whose dbus-daemon has the monitoring flaw fixed in 1.16.4
        #[arg(long)]
        accept_known_flaw: bool,
        /// Answer at this socket, in place of the one named by the bus's id, in a directory you own; an existing file there is replaced only when it's a socket nobody answers on
        #[arg(long, value_name = "PATH")]
        socket: Option<std::path::PathBuf>,
    },
    /// Load the kernel-level hooks, which stamp every message at each bus socket it crosses, and keep their events for the other programs
    Kernel {
        /// How much to keep, in seconds
        #[arg(long, default_value_t = 600, value_name = "SECONDS")]
        window: u64,
        /// The most events to hold, the oldest let go first past it
        #[arg(long, default_value_t = 2_000_000, value_name = "COUNT")]
        max_events: usize,
        /// Refuse connections from a cgroup and those under it to a bus socket
        #[arg(long, value_name = "CGROUP=SOCKET")]
        refuse: Vec<String>,
        /// Answer at this socket, in place of the system's, in a directory you own; an existing file there is replaced only when it's a socket nobody answers on
        #[arg(long, value_name = "PATH")]
        socket: Option<std::path::PathBuf>,
    },
    /// Whether a service keeps this bus, and what it holds
    Status,
    /// Whether the kernel-level part runs, and what it holds
    KernelStatus,
    /// Every command in detail, or one command or group in full
    Help {
        /// A command or a group of commands
        topic: Vec<String>,
    },
}

pub(crate) fn command() -> clap::Command {
    Keep::command()
}

fn target_of(line: &Keep) -> Target {
    match (&line.address, line.bus) {
        (Some(a), _) => Target::Address(a.clone()),
        (None, BusChoice::Session) => Target::Session,
        (None, BusChoice::System) => Target::System,
    }
}

/// The program's entry point.
pub fn run_cli() -> ExitCode {
    let matches = crate::program::parser(Program::Keep).get_matches();
    let line = match Keep::from_arg_matches(&matches) {
        Ok(line) => line,
        Err(error) => error.exit(),
    };
    let target = target_of(&line);
    match &line.action {
        None => usage_error(
            &line.flags,
            "dbuskeep was given no command. Run `dbuskeep help` for the commands of this version.",
        ),
        Some(Action::Help { topic }) => match run_help(Program::Keep, topic) {
            Ok(()) => ExitCode::from(EXIT_OK),
            Err(message) => usage_error(&line.flags, &message),
        },
        Some(Action::Run {
            window,
            held_cap,
            accept_known_flaw,
            socket,
        }) => {
            if *window == 0 {
                return usage_error(
                    &line.flags,
                    "`--window 0`: The window is a number of seconds, 1 or more",
                );
            }
            let settings = crate::keep::server::Settings {
                target,
                window: Duration::from_secs(*window),
                held_cap_bytes: held_cap.saturating_mul(1024 * 1024),
                accept_known_flaw: *accept_known_flaw,
                socket: socket.clone(),
            };
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("dbuskeep: {e}");
                    return ExitCode::from(EXIT_FAILED);
                }
            };
            match runtime.block_on(crate::keep::server::run(settings)) {
                Ok(()) => ExitCode::from(EXIT_OK),
                Err(fault) => {
                    eprintln!("dbuskeep run: {}", fault.message);
                    ExitCode::from(EXIT_FAILED)
                }
            }
        }
        Some(Action::Kernel {
            window,
            max_events,
            refuse,
            socket,
        }) => kernel(&line.flags, *window, *max_events, refuse, socket.clone()),
        Some(Action::Status) => status(&line.flags, &target),
        Some(Action::KernelStatus) => kernel_status(&line.flags),
    }
}

/// Asks the kernel part what it holds.
fn kernel_status(flags: &Flags) -> ExitCode {
    match crate::kernel::status() {
        Ok(s) => {
            if flags.json {
                println!("{}", serde_json::to_string_pretty(&s).unwrap_or_default());
            } else if !flags.quiet {
                println!(
                    "{} {} (process {}) at {}: {} buses watched{}, {} events held of {} read, {} let go past {} s. \
                     The ring was full {} times; a message was due and not found {} times, and a header was split \
                     across two buffers {} times.",
                    s["program"].as_str().unwrap_or("dbuskeep kernel"),
                    s["version"].as_str().unwrap_or("?"),
                    s["process"],
                    crate::kernel::socket_path().display(),
                    s["buses"],
                    if s["refusing"].as_bool() == Some(true) {
                        ", refusing connections by its rules"
                    } else {
                        ""
                    },
                    s["events_held"],
                    s["events_read"],
                    s["aged_out"],
                    s["window_s"],
                    s["ring_full"],
                    s["headers_not_found"],
                    s["headers_split"],
                );
            }
            ExitCode::from(EXIT_OK)
        }
        Err((_, why)) => {
            if !flags.quiet {
                println!("{why}");
            }
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// `CGROUP=SOCKET` read as the cgroup's path and the bus's socket.
fn refusal(spec: &str) -> Result<(std::path::PathBuf, String), String> {
    match spec.split_once('=') {
        Some((cgroup, socket)) if !cgroup.is_empty() && !socket.is_empty() => {
            Ok((std::path::PathBuf::from(cgroup), socket.to_owned()))
        }
        _ => Err(format!(
            "`--refuse {spec}`: A refusal is CGROUP=SOCKET, the cgroup's path under /sys/fs/cgroup \
             and the bus's socket"
        )),
    }
}

#[cfg(feature = "kernel")]
fn kernel(
    flags: &Flags,
    window: u64,
    max_events: usize,
    refuse: &[String],
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    if window == 0 {
        return usage_error(
            flags,
            "`--window 0`: The window is a number of seconds, 1 or more",
        );
    }
    let refuse = match refuse
        .iter()
        .map(|r| refusal(r))
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(r) => r,
        Err(message) => return usage_error(flags, &message),
    };
    let settings = crate::kernel::server::Settings {
        window: Duration::from_secs(window),
        max_events,
        socket,
        refuse,
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("dbuskeep: {e}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    match runtime.block_on(crate::kernel::server::run(settings)) {
        Ok(()) => ExitCode::from(EXIT_OK),
        Err(fault) => {
            eprintln!("dbuskeep kernel: {}", fault.message);
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// Without the feature the action exists, so the help is the same in every
/// build, and says how to get it.
#[cfg(not(feature = "kernel"))]
fn kernel(
    flags: &Flags,
    _window: u64,
    _max_events: usize,
    refuse: &[String],
    _socket: Option<std::path::PathBuf>,
) -> ExitCode {
    if let Some(message) = refuse.iter().find_map(|r| refusal(r).err()) {
        return usage_error(flags, &message);
    }
    eprintln!(
        "dbuskeep kernel: This build hasn't the kernel part. It's built with `--features kernel`, \
         which needs clang with the BPF target"
    );
    ExitCode::from(EXIT_FAILED)
}

/// Asks the service of this bus, when there is one, what it holds.
fn status(flags: &Flags, target: &Target) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("dbuskeep: {e}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    let id = runtime.block_on(async {
        let bus = Bus::connect(target.clone()).await?;
        bus.id().await
    });
    let id = match id {
        Ok(id) => id,
        Err(fault) => {
            eprintln!("dbuskeep status: no bus answered: {}", fault.message);
            return ExitCode::from(EXIT_FAILED);
        }
    };
    let Some(path) = crate::keep::candidates(&id).into_iter().next() else {
        if !flags.quiet {
            println!(
                "No service keeps bus {id} ({}). `dbuskeep run` starts one.",
                target.label()
            );
        }
        return ExitCode::from(EXIT_FAILED);
    };
    let asked = (|| -> std::io::Result<crate::keep::Answer> {
        let mut stream = std::os::unix::net::UnixStream::connect(&path)?;
        stream.write_all(b"{\"ask\":\"status\"}\n")?;
        let mut line = String::new();
        std::io::BufReader::new(stream).read_line(&mut line)?;
        serde_json::from_str(line.trim()).map_err(std::io::Error::other)
    })();
    match asked {
        Ok(a) if a.ok => {
            let s = a.status.unwrap_or_default();
            if flags.json {
                println!("{}", serde_json::to_string_pretty(&s).unwrap_or_default());
            } else if !flags.quiet {
                let oldest = s["oldest_ns"].as_u64().map_or_else(
                    || "nothing yet".to_owned(),
                    |o| {
                        format!(
                            "the oldest from {} ago",
                            crate::lens::calls::span(
                                crate::timing::monotonic_now_ns().saturating_sub(o)
                            )
                        )
                    },
                );
                println!(
                    "dbuskeep {} (process {}) keeps bus {id} ({}), at {}: {} messages, {} bytes, {oldest}; {} read since \
                     it began, {} readers now. It keeps {} s.",
                    s["version"].as_str().unwrap_or("?"),
                    s["pid"],
                    target.label(),
                    path.display(),
                    s["held_messages"],
                    s["held_bytes"],
                    s["messages_read"],
                    s["readers"],
                    s["window_ms"].as_u64().unwrap_or(0) / 1000
                );
            }
            ExitCode::from(EXIT_OK)
        }
        Ok(a) => {
            eprintln!(
                "dbuskeep status: the service at {} refused: {}",
                path.display(),
                a.refused.unwrap_or_default()
            );
            ExitCode::from(EXIT_FAILED)
        }
        Err(e) => {
            eprintln!("dbuskeep status: asking {}: {e}", path.display());
            ExitCode::from(EXIT_FAILED)
        }
    }
}
