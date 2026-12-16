//! Taking a request from whoever connects to a service's socket: The line
//! is bounded in length and in time, and the number of connections open at
//! once is capped, as a whole and for each user.
//!
//! The kernel service's socket is open to every local user, and its answer
//! to `status` needs no right, so it can't refuse a connection before it
//! has read the request. What it can do is make that read cost little: A
//! request is one short line of JSON, so a line past [`MAX_REQUEST_BYTES`]
//! or one that takes longer than [`REQUEST_WAIT`] is refused, and a user
//! who holds [`MAX_PER_USER`] connections is refused a further one before a
//! thread is started for it. The keep service shares all of it.

use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::time::Duration;

/// The longest request line read. The longest a real one is, a list of match
/// rules, is a few kilobytes.
pub(crate) const MAX_REQUEST_BYTES: usize = 64 * 1024;

/// How long a connection has to send its request line.
pub(crate) const REQUEST_WAIT: Duration = Duration::from_secs(10);

/// The most connections open at once, for all users.
pub(crate) const MAX_CONNECTIONS: usize = 64;

/// The most connections open at once for one user other than root: A few
/// recorders and a status check, and not the whole of [`MAX_CONNECTIONS`].
pub(crate) const MAX_PER_USER: usize = 16;

/// One line of at most `max` bytes, without its end. A line that is longer,
/// that isn't text, or whose reader fails or runs out of time is an error
/// that says why, for the refusal the asker is sent. The reader is left
/// where the line ended, so what follows can be read from it.
pub(crate) fn read_line_within<R: BufRead>(reader: &mut R, max: usize) -> Result<String, String> {
    let mut line = Vec::new();
    // One byte past the limit, so a line of exactly `max` bytes and its end
    // is told from one that goes on.
    let mut limited = reader.by_ref().take(max as u64 + 1);
    match limited.read_until(b'\n', &mut line) {
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            return Err("no request came in time".to_owned());
        }
        Err(e) => return Err(format!("the request couldn't be read: {e}")),
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    } else if line.len() > max {
        return Err(format!("the request is longer than {max} bytes"));
    }
    String::from_utf8(line).map_err(|_| "the request isn't text".to_owned())
}

/// The request line from a connection, within [`MAX_REQUEST_BYTES`] and
/// `wait`, and the reader it came from. The wait is lifted once the line is
/// read, since a reader that follows the service has nothing more to say.
pub(crate) fn read_request_within(
    stream: &UnixStream,
    max: usize,
    wait: Duration,
) -> Result<(String, BufReader<UnixStream>), String> {
    let read_side = stream
        .try_clone()
        .map_err(|e| format!("the connection couldn't be read: {e}"))?;
    read_side
        .set_read_timeout(Some(wait))
        .map_err(|e| format!("the connection couldn't be given a time limit: {e}"))?;
    let mut reader = BufReader::new(read_side);
    let line = read_line_within(&mut reader, max)?;
    reader
        .get_ref()
        .set_read_timeout(None)
        .map_err(|e| format!("the connection's time limit couldn't be lifted: {e}"))?;
    Ok((line, reader))
}

/// [`read_request_within`] with the service's limits.
pub(crate) fn read_request(stream: &UnixStream) -> Result<(String, BufReader<UnixStream>), String> {
    read_request_within(stream, MAX_REQUEST_BYTES, REQUEST_WAIT)
}

/// Answers each connection on a thread of its own with `serve`, within the
/// limits, and says to one that doesn't fit why with `refuse` before closing
/// it, with no thread started. Returns when the listener fails.
pub(crate) fn accept_within<R, S>(
    listener: &UnixListener,
    (total, per_user): (usize, usize),
    refuse: R,
    serve: S,
) where
    R: Fn(&mut UnixStream, String),
    S: Fn(UnixStream) + Send + Sync + 'static,
{
    let slots = Connections::default();
    let serve = Arc::new(serve);
    for mut stream in listener.incoming().flatten() {
        let admitted = match rustix::net::sockopt::socket_peercred(&stream) {
            Ok(c) => slots.admit(c.uid.as_raw(), total, per_user),
            Err(e) => Err(format!("the asker's credentials couldn't be read: {e}")),
        };
        match admitted {
            Ok(place) => {
                let serve = Arc::clone(&serve);
                std::thread::spawn(move || {
                    serve(stream);
                    drop(place);
                });
            }
            Err(why) => {
                // The refusal is a short line into an empty buffer, but a
                // peer that never reads mustn't hold this thread.
                let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                refuse(&mut stream, why);
            }
        }
    }
}

/// The connections open now, counted as a whole and for each user.
#[derive(Debug, Clone, Default)]
pub(crate) struct Connections {
    open: Arc<std::sync::Mutex<Open>>,
}

#[derive(Debug, Default)]
struct Open {
    total: usize,
    by_user: std::collections::BTreeMap<u32, usize>,
}

/// A place held among the open connections, given back when it is dropped.
#[derive(Debug)]
pub(crate) struct Place {
    open: Arc<std::sync::Mutex<Open>>,
    uid: u32,
}

impl Connections {
    /// A place for a connection of `uid`, or why there is none. Root has no
    /// limit of its own, only the whole's.
    pub(crate) fn admit(&self, uid: u32, total: usize, per_user: usize) -> Result<Place, String> {
        let mut open = self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if open.total >= total {
            return Err(format!(
                "the service has {total} connections open, the most it takes at once"
            ));
        }
        let mine = open.by_user.get(&uid).copied().unwrap_or(0);
        if uid != 0 && mine >= per_user {
            return Err(format!(
                "user {uid} has {mine} connections open, the most one user may"
            ));
        }
        open.total += 1;
        *open.by_user.entry(uid).or_default() += 1;
        drop(open);
        Ok(Place {
            open: Arc::clone(&self.open),
            uid,
        })
    }

    /// How many connections are open.
    #[cfg(test)]
    fn count(&self) -> usize {
        self.open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .total
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        open.total = open.total.saturating_sub(1);
        if let Some(n) = open.by_user.get_mut(&self.uid) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                open.by_user.remove(&self.uid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_line_is_read_without_its_end_and_what_follows_is_left() {
        let mut r = BufReader::new(&b"{\"ask\":\"status\"}\nnext\n"[..]);
        assert_eq!(
            read_line_within(&mut r, 100).as_deref(),
            Ok("{\"ask\":\"status\"}")
        );
        assert_eq!(read_line_within(&mut r, 100).as_deref(), Ok("next"));
    }

    #[test]
    fn a_line_of_exactly_the_limit_is_read_and_one_byte_more_is_not() {
        let mut ok = BufReader::new(&b"aaaa\n"[..]);
        assert_eq!(read_line_within(&mut ok, 4).as_deref(), Ok("aaaa"));
        let mut over = BufReader::new(&b"aaaaa\n"[..]);
        assert!(read_line_within(&mut over, 4).is_err());
    }

    #[test]
    fn a_stream_that_never_ends_a_line_is_refused_at_the_limit_and_not_read_on() {
        // Endless input with no newline: Without a limit this would never
        // return, and would grow the buffer until memory ran out.
        let mut endless = BufReader::new(std::io::repeat(b'x'));
        let refused = read_line_within(&mut endless, MAX_REQUEST_BYTES).expect_err("refused");
        assert!(refused.contains("longer than 65536"), "{refused}");
    }

    #[test]
    fn a_line_cut_off_at_the_end_of_the_input_is_still_read() {
        let mut r = BufReader::new(&b"{\"ask\":\"status\"}"[..]);
        assert_eq!(
            read_line_within(&mut r, 100).as_deref(),
            Ok("{\"ask\":\"status\"}")
        );
    }

    #[test]
    fn what_isn_t_text_is_refused() {
        let mut r = BufReader::new(&b"\xff\xfe\n"[..]);
        assert_eq!(
            read_line_within(&mut r, 10),
            Err("the request isn't text".to_owned())
        );
    }

    #[test]
    fn a_connection_that_sends_nothing_runs_out_of_time() {
        let (ours, _theirs) = UnixStream::pair().expect("a pair");
        let started = std::time::Instant::now();
        let refused = read_request_within(&ours, 100, Duration::from_millis(100))
            .map(|(line, _)| line)
            .expect_err("no request came");
        assert!(refused.contains("in time"), "{refused}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_connection_that_sends_a_line_is_read_and_its_wait_lifted() {
        let (ours, mut theirs) = UnixStream::pair().expect("a pair");
        theirs.write_all(b"hello\n").expect("written");
        let (line, reader) =
            read_request_within(&ours, 100, Duration::from_millis(100)).expect("read");
        assert_eq!(line, "hello");
        assert_eq!(reader.get_ref().read_timeout().expect("asked"), None);
    }

    #[test]
    fn a_connection_past_the_limit_is_refused_with_its_reason_and_no_thread() {
        use std::sync::mpsc;
        let dir = std::env::temp_dir().join(format!("lamco-dbus-accept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let path = dir.join("s.sock");
        let listener = UnixListener::bind(&path).expect("bound");
        let (held_tx, held_rx) = mpsc::channel::<()>();
        let held_rx = std::sync::Mutex::new(held_rx);
        let (started_tx, started_rx) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            accept_within(
                &listener,
                (2, 2),
                |stream, why| {
                    let _ = writeln!(stream, "refused: {why}");
                },
                move |_stream| {
                    let _ = started_tx.send(());
                    // Held open until the test lets go.
                    let _ = held_rx.lock().expect("lock").recv();
                },
            );
        });
        let first = UnixStream::connect(&path).expect("first");
        let second = UnixStream::connect(&path).expect("second");
        // Both are held by the serving closure; the third gets its reason.
        for _ in 0..2 {
            started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("a connection is being served");
        }
        let third = UnixStream::connect(&path).expect("third connects");
        third
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut said = String::new();
        BufReader::new(&third)
            .read_line(&mut said)
            .expect("told why");
        assert!(said.starts_with("refused"), "{said}");
        assert!(said.contains("2 connections"), "{said}");
        drop((held_tx, first, second));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_user_is_held_to_its_share_and_every_user_to_the_whole() {
        let slots = Connections::default();
        let a = slots.admit(1000, 4, 2).expect("first");
        let _b = slots.admit(1000, 4, 2).expect("second");
        let refused = slots.admit(1000, 4, 2).expect_err("a third of one user");
        assert!(refused.contains("user 1000"), "{refused}");
        let _c = slots.admit(1001, 4, 2).expect("another user's");
        // Root has no share of its own, only the whole.
        let _d = slots.admit(0, 4, 2).expect("root's");
        let full = slots.admit(0, 4, 2).expect_err("the whole is taken");
        assert!(full.contains("4 connections"), "{full}");
        assert_eq!(slots.count(), 4);
        drop(a);
        assert_eq!(slots.count(), 3);
        slots.admit(1000, 4, 2).expect("a place came free");
    }
}
