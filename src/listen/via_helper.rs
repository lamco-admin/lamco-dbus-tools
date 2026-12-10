//! Listening through `dbussee-monitor`: The helper becomes the monitor and
//! guards the bus in a process of its own, and the recorder reads its
//! frames from a pipe.
//!
//! The recorder stops the helper by closing its standard input. When the
//! recorder is stopped instead, the pipe fills, the helper detaches itself
//! and exits, and the recorder reads what came before when it runs again.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use crate::fault::Fault;
use crate::listen::{Ask, rules_for};
use crate::transport::bus::Target;
use crate::transport::helper::{
    self, EXIT_CLOSED_BY_BUS, EXIT_DETACHED, Ending, Frame, Hello, Owners,
};
use crate::transport::monitor::{Budget, Carried, End, Report, Stop, Taken};

/// Where the installed helper is.
pub(crate) const INSTALLED: &str = "/usr/libexec/lamco-dbus-tools/dbussee-monitor";

/// Where the helper is. For the system bus the installed one first, which
/// alone has the right to listen there; otherwise the one beside this
/// program first, which is of the same build. Then `PATH`.
pub(crate) fn helper_path(system: bool) -> PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("dbussee-monitor")));
    let installed = Some(PathBuf::from(INSTALLED));
    let order = if system {
        [installed, beside]
    } else {
        [beside, installed]
    };
    order
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("dbussee-monitor"))
}

/// What the reader thread brings back.
#[derive(Default)]
pub(crate) struct Read {
    pub hello: Option<Hello>,
    /// `dbuskeep`'s owners as of its first message, when it sent them.
    pub owners: Option<Owners>,
    pub end: Option<Ending>,
    pub messages: u64,
    pub bytes: u64,
    pub last_position: Option<u64>,
    pub fault: Option<String>,
}

/// Reads the frames of the helper, or of `dbuskeep`, which sends the same,
/// until the stream ends. `owners` is told of `dbuskeep`'s owners frame as
/// soon as it comes, before the messages that follow it.
pub(crate) fn read_frames(
    stream: impl std::io::Read,
    to: &Sender<Taken>,
    held: &AtomicU64,
    owners: &dyn Fn(&Owners),
) -> Read {
    let mut input = std::io::BufReader::new(stream);
    let mut read = Read::default();
    if let Err(e) = helper::read_magic(&mut input) {
        read.fault = Some(format!("reading the helper: {e}"));
        return read;
    }
    loop {
        match helper::read_frame(&mut input) {
            Ok(None) => break,
            Err(e) => {
                read.fault = Some(format!("reading the helper: {e}"));
                break;
            }
            Ok(Some(Frame::Hello(h))) => {
                crate::listen::listening_for_tests();
                read.hello = Some(h);
            }
            Ok(Some(Frame::Owners(o))) => {
                owners(&o);
                read.owners = Some(o);
            }
            Ok(Some(Frame::End(e))) => read.end = Some(e),
            Ok(Some(Frame::Message {
                arrival_ns,
                position,
                bytes,
            })) => {
                let size = bytes.len() as u64;
                held.fetch_add(size, Ordering::AcqRel);
                read.messages += 1;
                read.bytes += size;
                read.last_position = Some(position);
                let taken = Taken {
                    arrival_ns,
                    position,
                    message: Carried::Bytes(bytes),
                    bytes: size,
                };
                if to.send(taken).is_err() {
                    break;
                }
            }
        }
    }
    read
}

/// The helper's command line for what the recording asked.
fn helper_command(
    ask: &Ask,
    budget: &Budget,
    path: &std::path::Path,
    rules: &[String],
) -> Result<Command, Fault> {
    let mut cmd = Command::new(path);
    cmd.arg("listen");
    match &ask.target {
        Target::Session => cmd.args(["--bus", "session"]),
        Target::System => cmd.args(["--bus", "system"]),
        Target::Address(a) => cmd.args(["--address", a.as_str()]),
        Target::Accessibility => {
            return Err(Fault::not_available(
                "the helper doesn't listen to the accessibility bus; give --address",
            ));
        }
    };
    if rules.is_empty() {
        cmd.arg("--all");
    }
    for rule in rules {
        cmd.arg("--match").arg(rule);
    }
    cmd.arg("--budget-bytes").arg(budget.bytes.to_string());
    if ask.accept_known_flaw {
        cmd.arg("--accept-known-flaw");
    }
    Ok(cmd)
}

pub(crate) async fn listen(
    ask: &Ask,
    budget: &Budget,
    to: &Sender<Taken>,
    shared: &std::sync::Arc<super::writer::Shared>,
    stop: impl std::future::Future<Output = Stop>,
) -> Result<Report, Fault> {
    let path = helper_path(ask.target == Target::System);
    let rules = rules_for(ask);
    let mut cmd = helper_command(ask, budget, &path, &rules)?;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| Fault::not_available(format!("running the helper {}: {e}", path.display())))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Fault::failed("the helper has no output"))?;
    let stdin = child.stdin.take();
    let (to, shared) = (to.clone(), std::sync::Arc::clone(shared));
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let reader = std::thread::spawn(move || {
        let read = read_frames(stdout, &to, &shared.held, &|_| {});
        let _ = done_tx.send(());
        read
    });
    let started_ns = crate::timing::monotonic_now_ns();
    let asked_to_stop = tokio::select! {
        why = stop => Some(why),
        _ = done_rx => None,
    };
    // Closing its standard input tells the helper to stop.
    drop(stdin);
    let read = tokio::task::spawn_blocking(move || reader.join())
        .await
        .map_err(|_| Fault::failed("the helper's reader failed"))?
        .map_err(|_| Fault::failed("the helper's reader failed"))?;
    let status = tokio::task::spawn_blocking(move || child.wait())
        .await
        .map_err(|_| Fault::failed("waiting for the helper failed"))?
        .map_err(|e| Fault::failed(format!("waiting for the helper: {e}")))?;
    let code = status.code().and_then(|c| u8::try_from(c).ok());
    let end = match (&read.end, code) {
        (Some(e), _) if e.ended == "refused" => {
            let unprivileged = !read.hello.as_ref().is_some_and(|h| h.privileged);
            let hint = if ask.target == Target::System && unprivileged {
                format!(
                    ". Only a privileged connection may listen to the system bus. The helper at {} didn't run with \
                     privilege: Install it as root with scripts/install-helper, join the group {}, and log in again",
                    path.display(),
                    crate::privilege::GROUP
                )
            } else {
                String::new()
            };
            return Err(Fault::refused(format!("{}{hint}", e.detail)));
        }
        (Some(e), _) if e.ended == "stopped" => {
            End::Stopped(asked_to_stop.unwrap_or(Stop::Interrupt))
        }
        (Some(e), _) if e.ended == "closed_by_bus" => End::Closed(e.detail.clone()),
        (_, Some(EXIT_DETACHED)) | (Some(_), _) => End::Detached {
            // The most that waited for this side to read, which is what
            // passed the helper's budget. The helper waits two seconds for
            // its last frame to be read and then exits, so a recorder held
            // stopped longer never gets the figure, and it isn't made up.
            held_bytes: read.end.as_ref().map(|e| e.high_water_bytes),
            at_position: read.last_position.map_or(0, |p| p + 1),
        },
        (None, Some(EXIT_CLOSED_BY_BUS)) => {
            End::Closed("the bus closed the helper's connection".to_owned())
        }
        (None, _) if read.hello.is_none() => {
            return Err(Fault::failed(read.fault.unwrap_or_else(|| {
                format!("the helper ended with {status} before listening")
            })));
        }
        (None, _) => End::Closed(format!("the helper ended with {status}")),
    };
    let hello = read.hello.unwrap_or_default();
    Ok(Report {
        rules: if hello.rules.is_empty() {
            rules
        } else {
            hello.rules
        },
        unique_name: hello.unique_name,
        messages: read.messages,
        bytes: read.bytes,
        high_water_bytes: read.end.as_ref().map_or(0, |e| e.high_water_bytes),
        end,
        started_ns: read.end.as_ref().map_or(started_ns, |e| e.started_ns),
        ended_ns: read
            .end
            .as_ref()
            .map_or_else(crate::timing::monotonic_now_ns, |e| e.ended_ns),
        helper: Some((hello.pid, hello.privileged)),
        service: None,
    })
}
