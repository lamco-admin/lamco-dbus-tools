//! A connection to a bus that sends messages as bytes, written here, and
//! reads them as bytes.
//!
//! The library builds only messages the specification allows. A probe of a
//! filter needs others too, such as a method call carrying a reply serial,
//! so this client builds each message itself from the library's bytes and
//! the toolkit's own header reader and writer. It's synchronous and holds
//! one socket; it negotiates no file descriptors.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::transport::wire::{self, Field, Header, Value};

/// One message read, with its header read.
#[derive(Debug, Clone)]
pub(crate) struct Got {
    pub header: Header,
    pub bytes: Vec<u8>,
}

impl Got {
    pub(crate) fn body(&self) -> &[u8] {
        &self.bytes[self.header.body_offset..]
    }

    pub(crate) fn error_name(&self) -> Option<&str> {
        self.header.text(4)
    }

    pub(crate) fn reply_serial(&self) -> Option<u32> {
        self.header.number(5)
    }
}

pub(crate) struct RawBus {
    stream: UnixStream,
    buf: Vec<u8>,
    next_serial: u32,
    /// The name the bus gave this connection.
    pub unique: String,
    /// Messages read while waiting for something else: Signals, and calls
    /// from peers.
    pub other: Vec<Got>,
}

impl RawBus {
    /// Connects to the socket at `path`, authenticates as this user and says
    /// Hello.
    pub(crate) fn connect(path: &Path, timeout: Duration) -> Result<Self, String> {
        let stream = UnixStream::connect(path)
            .map_err(|e| format!("connecting to {}: {e}", path.display()))?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        let mut me = Self {
            stream,
            buf: Vec::new(),
            next_serial: 1,
            unique: String::new(),
            other: Vec::new(),
        };
        let uid = rustix::process::getuid().as_raw().to_string();
        let hex: String = uid.bytes().fold(String::new(), |mut h, b| {
            let _ = std::fmt::Write::write_fmt(&mut h, format_args!("{b:02x}"));
            h
        });
        me.stream
            .write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())
            .map_err(|e| format!("authenticating: {e}"))?;
        let line = me.line()?;
        if !line.starts_with("OK ") {
            return Err(format!("the bus refused authentication: {line}"));
        }
        me.stream
            .write_all(b"BEGIN\r\n")
            .map_err(|e| e.to_string())?;
        let hello = me.method_call(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "Hello",
            &(),
        )?;
        let got = me.call(&hello, timeout)?;
        let (name,): (String,) = decode(&got)?;
        me.unique = name;
        Ok(me)
    }

    fn line(&mut self) -> Result<String, String> {
        let mut out = Vec::new();
        let mut byte = [0_u8; 1];
        while !out.ends_with(b"\r\n") {
            match self.stream.read(&mut byte) {
                Ok(1) => out.push(byte[0]),
                Ok(_) => {
                    return Err("the bus closed the connection while authenticating".to_owned());
                }
                Err(e) => return Err(format!("reading the bus's answer: {e}")),
            }
        }
        out.truncate(out.len() - 2);
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// A method call as bytes, with this connection's next serial.
    pub(crate) fn method_call<B: serde::Serialize + zbus::zvariant::DynamicType>(
        &mut self,
        destination: Option<&str>,
        path: &str,
        interface: Option<&str>,
        member: &str,
        body: &B,
    ) -> Result<Vec<u8>, String> {
        let mut b = zbus::Message::method_call(path, member);
        if let Some(d) = destination {
            b = b.destination(d);
        }
        if let Some(i) = interface {
            b = b.interface(i);
        }
        let m = b
            .build(body)
            .map_err(|e| format!("building {member}: {e}"))?;
        self.reserial(m.data().bytes(), &[])
    }

    /// A signal as bytes, broadcast or to one destination.
    pub(crate) fn signal<B: serde::Serialize + zbus::zvariant::DynamicType>(
        &mut self,
        destination: Option<&str>,
        path: &str,
        interface: &str,
        member: &str,
        body: &B,
    ) -> Result<Vec<u8>, String> {
        let mut b = zbus::Message::signal(path, interface, member);
        if let Some(d) = destination {
            b = b.destination(d);
        }
        let m = b
            .build(body)
            .map_err(|e| format!("building {member}: {e}"))?;
        self.reserial(m.data().bytes(), &[])
    }

    /// The message given as bytes, with this connection's next serial and
    /// the extra header fields added, and flags or'd in.
    pub(crate) fn reserial(&mut self, bytes: &[u8], extra: &[Field]) -> Result<Vec<u8>, String> {
        let mut h = wire::parse(bytes)?;
        h.serial = self.next_serial;
        self.next_serial += 1;
        for f in extra {
            h.fields.retain(|x| x.code != f.code);
            h.fields.push(f.clone());
        }
        let body = bytes[h.body_offset..].to_vec();
        wire::build(&h, &body).map(|(b, _)| b)
    }

    /// The same, with header flags set.
    pub(crate) fn with_flags(bytes: &[u8], flags: u8) -> Result<Vec<u8>, String> {
        let mut h = wire::parse(bytes)?;
        h.flags |= flags;
        let body = bytes[h.body_offset..].to_vec();
        wire::build(&h, &body).map(|(b, _)| b)
    }

    /// A field saying a message answers the message of serial `serial`.
    pub(crate) fn reply_serial_field(serial: u32) -> Field {
        Field {
            code: 5,
            signature: "u".to_owned(),
            value: Value::U32(serial),
        }
    }

    /// Sends a message, and gives its serial.
    pub(crate) fn send(&mut self, bytes: &[u8]) -> Result<u32, String> {
        let serial = wire::parse(bytes)?.serial;
        self.stream
            .write_all(bytes)
            .map_err(|e| format!("sending: {e}"))?;
        Ok(serial)
    }

    /// The next message, or `None` when none comes by `deadline`.
    pub(crate) fn read(&mut self, deadline: Instant) -> Result<Option<Got>, String> {
        loop {
            if let Some(n) = wire::length(&self.buf)
                && self.buf.len() >= n
            {
                let bytes: Vec<u8> = self.buf.drain(..n).collect();
                let header = wire::parse(&bytes)?;
                return Ok(Some(Got { header, bytes }));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.stream
                .set_read_timeout(Some(left))
                .map_err(|e| e.to_string())?;
            let mut chunk = [0_u8; 16 << 10];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err("the bus closed the connection".to_owned()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(format!("reading: {e}")),
            }
        }
    }

    /// Sends a call and waits for its answer, keeping anything else read
    /// meanwhile in `other`.
    pub(crate) fn call(&mut self, bytes: &[u8], timeout: Duration) -> Result<Got, String> {
        let serial = self.send(bytes)?;
        let deadline = Instant::now() + timeout;
        loop {
            match self.read(deadline)? {
                Some(got)
                    if got.reply_serial() == Some(serial) && matches!(got.header.kind, 2 | 3) =>
                {
                    return Ok(got);
                }
                Some(got) => self.other.push(got),
                None => return Err(format!("no answer in {:.1} s", timeout.as_secs_f64())),
            }
        }
    }
}

/// A message's body, decoded as `T`.
pub(crate) fn decode<T: serde::de::DeserializeOwned + zbus::zvariant::Type>(
    got: &Got,
) -> Result<T, String> {
    let endian = match got.header.order {
        wire::Order::Little => zbus::wire::Endian::Little,
        wire::Order::Big => zbus::wire::Endian::Big,
    };
    let data = zbus::wire::serialized::Data::new(
        got.body(),
        zbus::wire::serialized::Context::new(endian, 0),
    );
    data.deserialize::<T>()
        .map(|(v, _)| v)
        .map_err(|e| format!("reading the answer: {e}"))
}
