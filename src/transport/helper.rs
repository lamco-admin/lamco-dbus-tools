//! What `dbussee-monitor` and the recorder say to each other through the
//! helper's standard output: A hello, one frame for each message, and an
//! end. Little-endian throughout.
//!
//! The helper stamps each message when it reads it, on `CLOCK_MONOTONIC`
//! of the machine, which is the recorder's clock too.

use std::io::{Read, Write};

/// The first bytes of the stream, and its version.
pub(crate) const MAGIC: &[u8; 6] = b"LDTM1\n";

/// What the helper says once it is a monitor.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Hello {
    pub unique_name: Option<String>,
    pub rules: Vec<String>,
    pub budget_bytes: u64,
    pub budget_basis: String,
    /// The helper's process, for the record.
    pub pid: u32,
    /// The helper ran with privilege, for the system bus.
    pub privileged: bool,
    /// When `dbuskeep` sends the frames in place of the helper: What it is.
    #[serde(default)]
    pub service: Option<Service>,
}

/// `dbuskeep`, as it describes itself to a reader.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Service {
    pub program: String,
    pub version: String,
    /// The socket the reader reached it on.
    pub socket: String,
    /// How much it keeps: The window and the bytes it may hold.
    pub window_ms: u64,
    pub held_cap_bytes: u64,
    /// When its monitor began, on the machine's monotonic clock.
    pub listening_since_ns: u64,
}

/// Who owned each well-known name as of the first message `dbuskeep` sends
/// a reader, and how many messages it sends from what it kept.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Owners {
    /// The arrival of the first message sent, or the service's start.
    pub as_of_ns: u64,
    /// Each well-known name and its owner.
    pub names: Vec<(String, String)>,
    /// The messages that follow from the service's history, before the live
    /// ones.
    pub history_messages: u64,
    /// How the owners are known.
    pub basis: String,
}

/// How the helper ended, when it could say so.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Ending {
    /// `stopped`, `detached` or `closed_by_bus`.
    pub ended: String,
    pub detail: String,
    pub messages: u64,
    pub bytes: u64,
    pub high_water_bytes: u64,
    pub started_ns: u64,
    pub ended_ns: u64,
}

/// One frame.
#[derive(Debug)]
pub(crate) enum Frame {
    Hello(Hello),
    Owners(Owners),
    Message {
        arrival_ns: u64,
        position: u64,
        bytes: Vec<u8>,
    },
    End(Ending),
}

/// The exit codes the helper gives the recorder.
pub(crate) const EXIT_DETACHED: u8 = 3;
pub(crate) const EXIT_CLOSED_BY_BUS: u8 = 4;

fn json_frame(
    out: &mut impl Write,
    kind: u8,
    value: &impl serde::Serialize,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    out.write_all(&[kind])?;
    out.write_all(
        &u32::try_from(body.len())
            .map_err(std::io::Error::other)?
            .to_le_bytes(),
    )?;
    out.write_all(&body)
}

pub(crate) fn write_hello(out: &mut impl Write, hello: &Hello) -> std::io::Result<()> {
    out.write_all(MAGIC)?;
    json_frame(out, b'H', hello)
}

pub(crate) fn write_message(
    out: &mut impl Write,
    arrival_ns: u64,
    position: u64,
    bytes: &[u8],
) -> std::io::Result<()> {
    out.write_all(b"M")?;
    out.write_all(&arrival_ns.to_le_bytes())?;
    out.write_all(&position.to_le_bytes())?;
    out.write_all(
        &u32::try_from(bytes.len())
            .map_err(std::io::Error::other)?
            .to_le_bytes(),
    )?;
    out.write_all(bytes)
}

pub(crate) fn write_owners(out: &mut impl Write, owners: &Owners) -> std::io::Result<()> {
    json_frame(out, b'O', owners)
}

pub(crate) fn write_end(out: &mut impl Write, end: &Ending) -> std::io::Result<()> {
    json_frame(out, b'E', end)
}

fn u32_of(input: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn u64_of(input: &mut impl Read) -> std::io::Result<u64> {
    let mut b = [0; 8];
    input.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

/// The most a message frame may hold: The specification's limit on a
/// message, 128 MiB.
const MAX_MESSAGE: u32 = 128 * 1024 * 1024;

/// Reads the magic bytes at the start of the stream.
pub(crate) fn read_magic(input: &mut impl Read) -> std::io::Result<()> {
    let mut m = [0; 6];
    input.read_exact(&mut m)?;
    if &m != MAGIC {
        return Err(std::io::Error::other(
            "the helper didn't begin as this version's helper does",
        ));
    }
    Ok(())
}

/// The next frame, or `None` at the end of the stream.
pub(crate) fn read_frame(input: &mut impl Read) -> std::io::Result<Option<Frame>> {
    let mut kind = [0; 1];
    if input.read(&mut kind)? == 0 {
        return Ok(None);
    }
    match kind[0] {
        b'O' => {
            let len = u32_of(input)?;
            if len > 64 * 1024 * 1024 {
                return Err(std::io::Error::other("a frame of owners is too long"));
            }
            let mut body = vec![0; len as usize];
            input.read_exact(&mut body)?;
            Ok(Some(Frame::Owners(
                serde_json::from_slice(&body).map_err(std::io::Error::other)?,
            )))
        }
        b'H' | b'E' => {
            let len = u32_of(input)?;
            if len > 1024 * 1024 {
                return Err(std::io::Error::other("a frame from the helper is too long"));
            }
            let mut body = vec![0; len as usize];
            input.read_exact(&mut body)?;
            if kind[0] == b'H' {
                Ok(Some(Frame::Hello(
                    serde_json::from_slice(&body).map_err(std::io::Error::other)?,
                )))
            } else {
                Ok(Some(Frame::End(
                    serde_json::from_slice(&body).map_err(std::io::Error::other)?,
                )))
            }
        }
        b'M' => {
            let arrival_ns = u64_of(input)?;
            let position = u64_of(input)?;
            let len = u32_of(input)?;
            if len > MAX_MESSAGE {
                return Err(std::io::Error::other(
                    "a message from the helper is longer than any message may be",
                ));
            }
            let mut bytes = vec![0; len as usize];
            input.read_exact(&mut bytes)?;
            Ok(Some(Frame::Message {
                arrival_ns,
                position,
                bytes,
            }))
        }
        other => Err(std::io::Error::other(format!(
            "the helper sent a frame of kind {other:#04x}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_read_back_as_written() {
        let mut out = Vec::new();
        write_hello(
            &mut out,
            &Hello {
                unique_name: Some(":1.9".to_owned()),
                budget_bytes: 7,
                ..Hello::default()
            },
        )
        .expect("w");
        write_message(&mut out, 11, 0, b"lmsg").expect("w");
        write_end(
            &mut out,
            &Ending {
                ended: "stopped".to_owned(),
                messages: 1,
                ..Ending::default()
            },
        )
        .expect("w");
        let mut input = out.as_slice();
        read_magic(&mut input).expect("magic");
        assert!(matches!(read_frame(&mut input), Ok(Some(Frame::Hello(h))) if h.budget_bytes == 7));
        assert!(
            matches!(read_frame(&mut input), Ok(Some(Frame::Message { arrival_ns: 11, ref bytes, .. })) if bytes == b"lmsg")
        );
        assert!(matches!(read_frame(&mut input), Ok(Some(Frame::End(e))) if e.ended == "stopped"));
        assert!(matches!(read_frame(&mut input), Ok(None)));
        assert!(read_frame(&mut &b"Z"[..]).is_err());
    }
}
