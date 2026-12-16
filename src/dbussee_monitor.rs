//! The `dbussee-monitor` program: The helper that becomes a monitor, does
//! the reading and the guard itself in a process of its own, and passes
//! each message to the recorder through its standard output.
//!
//! A recorder stopped by SIGSTOP or a debugger stops only the far end of the
//! pipe. The helper goes on reading, sees what waits to be written pass its
//! budget, and closes its own connection before the bus has to act. It
//! stops when its standard input closes, which is how the recorder tells
//! it to, and which happens by itself when the recorder dies.

use std::io::{Read, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};

use crate::layer::Program;
use crate::privilege::{self, Plan};
use crate::program::{EXIT_FAILED, EXIT_OK, Flags, run_help, usage_error};
use crate::transport::bus::{Bus, Target};
use crate::transport::helper::{self, Ending, Hello};
use crate::transport::monitor::{self, Budget, End, Stop, Taken};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BusChoice {
    Session,
    System,
}

#[derive(Debug, Parser)]
#[command(disable_help_subcommand = true)]
struct Monitor {
    #[command(flatten)]
    flags: Flags,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Become a monitor and pass each message to standard output, until standard input closes
    Listen(ListenArgs),
    /// Every command in detail, or one command or group in full
    Help {
        /// A command or a group of commands
        topic: Vec<String>,
    },
}

#[derive(Debug, clap::Args)]
struct ListenArgs {
    /// Which bus
    #[arg(long, value_enum, default_value_t = BusChoice::Session)]
    bus: BusChoice,
    /// A bus by its address, in place of --bus. Never with privilege
    #[arg(long, value_name = "ADDRESS")]
    address: Option<String>,
    /// A match rule, as the bus reads it. May be given more than once
    #[arg(long = "match", value_name = "RULE")]
    rules: Vec<String>,
    /// Every message on the bus
    #[arg(long)]
    all: bool,
    /// Bytes that may wait to be written before the helper detaches itself
    #[arg(long, value_name = "BYTES")]
    budget_bytes: Option<u64>,
    /// Listen to a system bus whose dbus-daemon has the monitoring flaw fixed in 1.16.4
    #[arg(long)]
    accept_known_flaw: bool,
}

pub(crate) fn command() -> clap::Command {
    Monitor::command()
}

/// The program's entry point.
pub fn run_cli() -> ExitCode {
    let matches = crate::program::parser(Program::Monitor).get_matches();
    let line = match Monitor::from_arg_matches(&matches) {
        Ok(line) => line,
        Err(error) => error.exit(),
    };
    match &line.action {
        None => usage_error(
            &line.flags,
            "dbussee-monitor was given no command. Run `dbussee-monitor help`; dbussee record --helper runs it.",
        ),
        Some(Action::Help { topic }) => match run_help(Program::Monitor, topic) {
            Ok(()) => ExitCode::from(EXIT_OK),
            Err(message) => usage_error(&line.flags, &message),
        },
        Some(Action::Listen(args)) => listen(&line.flags, args),
    }
}

/// The default budget, as the recorder's.
const BUDGET: u64 = 16 * 1024 * 1024;

/// The most a privileged helper holds, whatever the caller asks: The caller
/// chooses the budget, and with privilege it's root's memory that holds it.
const PRIVILEGED_BUDGET_CAP: u64 = 256 * 1024 * 1024;

fn listen(flags: &Flags, args: &ListenArgs) -> ExitCode {
    // Privilege is settled first, while the helper has only one thread, so
    // that what it changes holds for every thread it starts later.
    let system = args.address.is_none() && args.bus == BusChoice::System;
    let privileged = match privilege::plan(
        rustix::process::getuid(),
        rustix::process::geteuid(),
        system,
        privilege::caller_in_group(),
    ) {
        Plan::Ordinary => false,
        Plan::DropPrivilege => {
            if let Err(e) = privilege::drop_to_caller() {
                eprintln!("dbussee-monitor: giving up privilege failed, so it stops: {e}");
                return ExitCode::from(EXIT_FAILED);
            }
            false
        }
        Plan::Privileged => {
            if let Err(e) = privilege::become_root_wholly() {
                eprintln!("dbussee-monitor: {e}");
                return ExitCode::from(EXIT_FAILED);
            }
            true
        }
        Plan::Refuse(why) => {
            eprintln!("dbussee-monitor: {why}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    if args.rules.is_empty() && !args.all {
        return usage_error(
            flags,
            "listen needs what to listen to: --match RULE, or --all.",
        );
    }
    if let Err(message) = monitor::check_rules(&args.rules) {
        return usage_error(flags, &message);
    }
    // Out of the recorder's session and process group: Ctrl-Z at the
    // recorder's terminal, or a debugger stopping its group, doesn't stop
    // the helper.
    let _ = rustix::process::setsid();
    let target = match (&args.address, args.bus) {
        // With privilege, the system bus at its fixed socket, and never one
        // the environment names.
        _ if privileged => Target::Address(privilege::SYSTEM_BUS.to_owned()),
        (Some(address), _) => Target::Address(address.clone()),
        (None, BusChoice::Session) => Target::Session,
        (None, BusChoice::System) => Target::System,
    };
    let budget = match args.budget_bytes {
        Some(b) if privileged && b > PRIVILEGED_BUDGET_CAP => Budget {
            bytes: PRIVILEGED_BUDGET_CAP,
            basis: format!(
                "256 MiB, the most the helper holds with privilege; the recorder asked {b} bytes"
            ),
        },
        Some(b) => Budget {
            bytes: b,
            basis: format!("{b} bytes, as the recorder asked"),
        },
        None => Budget {
            bytes: BUDGET,
            basis: "16 MiB, the helper's own".to_owned(),
        },
    };
    let rules = if args.all {
        Vec::new()
    } else {
        args.rules.clone()
    };
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    else {
        eprintln!("dbussee-monitor: no runtime");
        return ExitCode::from(EXIT_FAILED);
    };
    runtime.block_on(run(
        target,
        rules,
        budget,
        privileged,
        args.accept_known_flaw,
    ))
}

/// Writes what the reader hands over to standard output, as frames, and the
/// end when there is one.
fn spawn_writer(
    from: std::sync::mpsc::Receiver<Taken>,
    held: Arc<AtomicU64>,
    hello: Hello,
    ending: Arc<Mutex<Option<Ending>>>,
    attached: std::sync::mpsc::Receiver<()>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let stdout = std::io::stdout();
        let mut out = std::io::BufWriter::new(stdout.lock());
        // The hello says the helper listens, so it's written once the bus
        // has made it a monitor; if it never does, when listening has ended,
        // and the end frame says why.
        let _ = attached.recv();
        if helper::write_hello(&mut out, &hello)
            .and_then(|()| out.flush())
            .is_err()
        {
            return;
        }
        for taken in from {
            let bytes = taken.bytes;
            let ok =
                helper::write_message(&mut out, taken.arrival_ns, taken.position, taken.data())
                    .is_ok();
            drop(taken);
            held.fetch_sub(bytes, Ordering::AcqRel);
            if !ok {
                return;
            }
            // A frame waits in the buffer only while more are coming.
            if held.load(Ordering::Acquire) == 0 && out.flush().is_err() {
                return;
            }
        }
        if let Some(end) = ending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = helper::write_end(&mut out, &end);
        }
        let _ = out.flush();
    })
}

/// Resolves when the recorder closes the helper's standard input, or on
/// SIGTERM.
fn stop_when() -> impl std::future::Future<Output = Stop> {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let mut sink = [0_u8; 256];
        let mut stdin = std::io::stdin();
        while matches!(stdin.read(&mut sink), Ok(n) if n > 0) {}
        let _ = tx.send(());
    });
    async move {
        if let Ok(mut term) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {
                _ = rx => Stop::Interrupt,
                _ = term.recv() => Stop::Interrupt,
            }
        } else {
            let _ = rx.await;
            Stop::Interrupt
        }
    }
}

/// Whether the helper refuses a system bus whose dbus-daemon has the
/// monitoring flaw, and says so. A privileged monitor on it is what an
/// unprivileged user could crash it through.
async fn refused_for_known_flaw(bus: &Bus) -> bool {
    let pid = bus
        .credentials(crate::transport::bus::DRIVER)
        .await
        .ok()
        .and_then(|c| c.get("ProcessID").and_then(crate::record::Native::as_u64))
        .and_then(|p| u32::try_from(p).ok());
    match known_flaw_refusal(pid.map(privilege::system_daemon_version)) {
        Some(why) => {
            eprintln!("dbussee-monitor: {why}");
            true
        }
        None => false,
    }
}

/// What the helper says when it won't attach to this daemon, or none when it
/// may. A version it couldn't read refuses like a flawed one: The daemon of
/// a bus not restarted since an upgrade is the old program, and the version
/// on disk isn't its own.
fn known_flaw_refusal(found: Option<privilege::DaemonVersion>) -> Option<String> {
    match found? {
        privilege::DaemonVersion::Version(version) if privilege::has_known_flaw(&version) => {
            Some(format!(
                "This system bus is dbus-daemon {version}. Before 1.16.4 an unprivileged user could crash a system \
                 bus while a privileged monitor was attached to it (finding BUS-003), so the helper doesn't attach \
                 one. A distribution may have patched the flaw without changing the version. Give \
                 --accept-known-flaw to go on."
            ))
        }
        privilege::DaemonVersion::Unreadable(why) => Some(format!(
            "This system bus is a dbus-daemon whose version can't be read: {why}. Before 1.16.4 an unprivileged user \
             could crash a system bus while a privileged monitor was attached to it (finding BUS-003), and a \
             daemon keeps running the old program after an upgrade until it is restarted, so the helper doesn't \
             attach one without knowing the version. Restart the bus, or give --accept-known-flaw to go on."
        )),
        privilege::DaemonVersion::Version(_) | privilege::DaemonVersion::NotADaemon => None,
    }
}

pub(crate) async fn run(
    target: Target,
    rules: Vec<String>,
    budget: Budget,
    privileged: bool,
    accept_known_flaw: bool,
) -> ExitCode {
    let bus = match Bus::connect(target).await {
        Ok(bus) => bus,
        Err(fault) => {
            eprintln!("dbussee-monitor: {}", fault.message);
            return ExitCode::from(EXIT_FAILED);
        }
    };
    if privileged && !accept_known_flaw && refused_for_known_flaw(&bus).await {
        return ExitCode::from(EXIT_FAILED);
    }
    let hello = Hello {
        unique_name: bus.unique_name(),
        rules: rules.clone(),
        budget_bytes: budget.bytes,
        budget_basis: budget.basis.clone(),
        pid: std::process::id(),
        privileged,
        service: None,
    };
    let (to, from) = std::sync::mpsc::channel::<Taken>();
    let held = Arc::new(AtomicU64::new(0));
    let ending = Arc::new(Mutex::new(None));
    let (now_attached, attached) = std::sync::mpsc::channel();
    let writer = spawn_writer(
        from,
        Arc::clone(&held),
        hello,
        Arc::clone(&ending),
        attached,
    );
    let listened =
        monitor::listen_announcing(bus, rules, &budget, &to, &held, stop_when(), move |_| {
            let _ = now_attached.send(());
        })
        .await;
    let (code, end) = match listened {
        Err(fault) => {
            eprintln!("dbussee-monitor: {}", fault.message);
            (
                EXIT_FAILED,
                Ending {
                    ended: "refused".to_owned(),
                    detail: fault.message,
                    ..Ending::default()
                },
            )
        }
        Ok(report) => {
            let (code, ended, detail) = match &report.end {
                End::Stopped(why) => (EXIT_OK, "stopped", why.label()),
                End::Detached {
                    held_bytes,
                    at_position,
                } => (
                    helper::EXIT_DETACHED,
                    "detached",
                    format!(
                        "detached itself at message {at_position}: {} bytes were waiting to be passed on, over \
                         its budget of {} bytes",
                        held_bytes.unwrap_or_default(),
                        budget.bytes
                    ),
                ),
                End::Closed(why) => (helper::EXIT_CLOSED_BY_BUS, "closed_by_bus", why.clone()),
            };
            let end = Ending {
                ended: ended.to_owned(),
                detail,
                messages: report.messages,
                bytes: report.bytes,
                high_water_bytes: report.high_water_bytes,
                started_ns: report.started_ns,
                ended_ns: report.ended_ns,
            };
            (code, end)
        }
    };
    if code == helper::EXIT_DETACHED {
        eprintln!("dbussee-monitor: {}", end.detail);
    }
    *ending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(end);
    drop(to);
    // A writer stuck on a full pipe, behind a stopped recorder, is never
    // waited for: The helper has already left the bus, and exits.
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = writer.join();
        let _ = done_tx.send(());
    });
    let _ = done_rx.recv_timeout(Duration::from_secs(2));
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::privilege::DaemonVersion;

    #[test]
    fn a_daemon_whose_version_can_t_be_read_is_refused_and_so_is_an_old_one() {
        let unread =
            DaemonVersion::Unreadable("its program was replaced after it started".to_owned());
        let said = known_flaw_refusal(Some(unread)).expect("refused");
        assert!(
            said.contains("can't be read") && said.contains("Restart the bus"),
            "{said}"
        );
        let old = known_flaw_refusal(Some(DaemonVersion::Version("1.14.10".to_owned())));
        assert!(old.is_some_and(|s| s.contains("1.14.10")));
    }

    #[test]
    fn a_fixed_daemon_another_bus_and_an_unknown_process_are_not_refused() {
        assert!(known_flaw_refusal(Some(DaemonVersion::Version("1.16.6".to_owned()))).is_none());
        assert!(known_flaw_refusal(Some(DaemonVersion::NotADaemon)).is_none());
        assert!(known_flaw_refusal(None).is_none());
    }
}
