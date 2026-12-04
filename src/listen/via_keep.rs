//! Listening through `dbuskeep`: The service's monitor did the reading, and
//! it sends this recorder the helper's frames over its own socket, from the
//! time asked for, then live until this side closes.

use std::io::{BufRead, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;

use crate::fault::Fault;
use crate::keep::{Answer, Request};
use crate::listen::via_helper::read_frames;
use crate::listen::writer::Shared;
use crate::transport::helper::Owners;
use crate::transport::monitor::{End, Report, Stop, Taken};

/// The socket of a service keeping the bus `bus_id` that answers, when one
/// does.
pub(crate) fn find(bus_id: &str) -> Option<PathBuf> {
    crate::keep::candidates(bus_id)
        .into_iter()
        .find(|p| UnixStream::connect(p).is_ok())
}

/// Asks the service at `path` for the messages from `from_ns` on, those its
/// `rules` take if any (with whether they're to be read as the specification
/// reads them), and reads
/// them until `stop`. Gives the report and the service's owners as of the
/// first message.
/// A stream read only while what waits for the writer is within the budget:
/// Past it, the reading pauses, the socket fills, and the service cuts this
/// reader off by its own budget, as a recorder's own monitor would let go.
struct Paced<R> {
    inner: R,
    shared: Arc<Shared>,
    budget: u64,
}

impl<R: std::io::Read> std::io::Read for Paced<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.shared.held.load(Ordering::Acquire) > self.budget {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.inner.read(buf)
    }
}

pub(crate) async fn listen(
    path: &Path,
    from_ns: Option<u64>,
    budget_bytes: u64,
    rules: Option<(Vec<String>, bool)>,
    to: &Sender<Taken>,
    shared: &Arc<Shared>,
    stop: impl std::future::Future<Output = Stop>,
) -> Result<(Report, Option<Owners>), Fault> {
    let mut stream = UnixStream::connect(path).map_err(|e| {
        Fault::not_available(format!("reaching the service at {}: {e}", path.display()))
    })?;
    let mut request = serde_json::to_vec(&Request {
        ask: "follow".to_owned(),
        from_ns,
        budget_bytes: Some(budget_bytes),
        reading: rules
            .as_ref()
            .and_then(|(_, specified)| specified.then(|| "specification".to_owned())),
        rules: rules.map(|(r, _)| r),
    })
    .map_err(|e| Fault::failed(e.to_string()))?;
    request.push(b'\n');
    stream
        .write_all(&request)
        .map_err(|e| Fault::failed(format!("asking the service: {e}")))?;
    let mut reading = std::io::BufReader::new(
        stream
            .try_clone()
            .map_err(|e| Fault::failed(e.to_string()))?,
    );
    let mut first = String::new();
    reading
        .read_line(&mut first)
        .map_err(|e| Fault::failed(format!("reading the service: {e}")))?;
    let answer: Answer = serde_json::from_str(first.trim()).map_err(|e| {
        Fault::failed(format!(
            "the service answered something this version doesn't read: {e}"
        ))
    })?;
    if let Some(why) = answer.refused {
        return Err(Fault::refused(format!(
            "the service at {} refused: {why}",
            path.display()
        )));
    }
    let (to, frames_shared) = (to.clone(), Arc::clone(shared));
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let reader = std::thread::spawn(move || {
        let paced = Paced {
            inner: reading,
            shared: Arc::clone(&frames_shared),
            budget: budget_bytes,
        };
        let read = read_frames(paced, &to, &frames_shared.held, &|o: &Owners| {
            frames_shared
                .history
                .store(o.history_messages, Ordering::Release);
        });
        let _ = done_tx.send(());
        read
    });
    let started_ns = crate::timing::monotonic_now_ns();
    let asked_to_stop = tokio::select! {
        why = stop => Some(why),
        _ = done_rx => None,
    };
    // Closing this side tells the service this reader is done.
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let read = tokio::task::spawn_blocking(move || reader.join())
        .await
        .map_err(|_| Fault::failed("the service's reader failed"))?
        .map_err(|_| Fault::failed("the service's reader failed"))?;
    let hello = read.hello.clone().unwrap_or_default();
    let end = match (&read.end, asked_to_stop) {
        (Some(e), _) if e.ended == "detached" => End::Detached {
            held_bytes: Some(e.high_water_bytes),
            at_position: read.last_position.map_or(0, |p| p + 1),
        },
        (Some(e), None) => End::Closed(e.detail.clone()),
        (_, Some(why)) => End::Stopped(why),
        (None, None) if read.hello.is_none() => {
            return Err(Fault::failed(read.fault.unwrap_or_else(|| {
                "the service closed before it began to send".to_owned()
            })));
        }
        (None, None) => End::Closed("the service closed its socket".to_owned()),
    };
    Ok((
        Report {
            rules: hello.rules.clone(),
            unique_name: hello.unique_name.clone(),
            messages: read.messages,
            bytes: read.bytes,
            high_water_bytes: 0,
            end,
            started_ns,
            ended_ns: crate::timing::monotonic_now_ns(),
            helper: None,
            service: hello.service.clone().map(|s| (s, hello.pid)),
        },
        read.owners,
    ))
}
