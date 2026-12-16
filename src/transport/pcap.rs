//! The standard capture files for D-Bus: pcapng and classic pcap holding
//! raw messages (link type 231, `LINKTYPE_DBUS`).
//!
//! The toolkit writes pcapng beside a recording, with nanosecond stamps and
//! each packet's position in a comment, so Wireshark and Bustle can read the
//! bytes. It reads both forms, as `busctl capture` writes pcapng and
//! `dbus-monitor --pcap` writes classic pcap. Neither form says which clock
//! its stamps are on: They are the writer's wall clock, which can jump.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Raw D-Bus messages, with no header of the link's own.
pub(crate) const LINKTYPE_DBUS: u16 = 231;

/// A pcapng file being written.
pub(crate) struct PcapWriter {
    file: BufWriter<File>,
    packets: u64,
}

fn option(out: &mut Vec<u8>, code: u16, value: &[u8]) {
    out.extend(code.to_le_bytes());
    out.extend(u16::try_from(value.len()).unwrap_or(u16::MAX).to_le_bytes());
    out.extend(value);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn block(kind: u32, body: &[u8]) -> Vec<u8> {
    let total = u32::try_from(12 + body.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(body.len() + 12);
    out.extend(kind.to_le_bytes());
    out.extend(total.to_le_bytes());
    out.extend(body);
    out.extend(total.to_le_bytes());
    out
}

impl PcapWriter {
    /// Creates the file with its section and interface. `comment` says what
    /// the stamps are.
    pub(crate) fn create(path: &Path, application: &str, comment: &str) -> std::io::Result<Self> {
        let mut file = BufWriter::new(crate::capture::create_private(path)?);
        let mut shb = Vec::new();
        shb.extend(0x1A2B_3C4D_u32.to_le_bytes());
        shb.extend(1_u16.to_le_bytes());
        shb.extend(0_u16.to_le_bytes());
        shb.extend((-1_i64).to_le_bytes());
        option(&mut shb, 1, comment.as_bytes());
        option(&mut shb, 4, application.as_bytes());
        option(&mut shb, 0, &[]);
        file.write_all(&block(0x0A0D_0D0A, &shb))?;
        let mut idb = Vec::new();
        idb.extend(LINKTYPE_DBUS.to_le_bytes());
        idb.extend(0_u16.to_le_bytes());
        idb.extend(0_u32.to_le_bytes());
        // Stamps in nanoseconds.
        option(&mut idb, 9, &[9]);
        option(&mut idb, 0, &[]);
        file.write_all(&block(1, &idb))?;
        file.flush()?;
        Ok(Self { file, packets: 0 })
    }

    /// Writes one message. Returns its packet number, from 0.
    pub(crate) fn packet(
        &mut self,
        wall_ns: u64,
        bytes: &[u8],
        comment: &str,
    ) -> std::io::Result<u64> {
        let len = u32::try_from(bytes.len()).map_err(std::io::Error::other)?;
        let mut epb = Vec::with_capacity(bytes.len() + 48);
        epb.extend(0_u32.to_le_bytes());
        epb.extend(
            u32::try_from(wall_ns >> 32)
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        epb.extend(
            u32::try_from(wall_ns & 0xFFFF_FFFF)
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        epb.extend(len.to_le_bytes());
        epb.extend(len.to_le_bytes());
        epb.extend(bytes);
        while epb.len() % 4 != 0 {
            epb.push(0);
        }
        option(&mut epb, 1, comment.as_bytes());
        option(&mut epb, 0, &[]);
        self.file.write_all(&block(6, &epb))?;
        let n = self.packets;
        self.packets += 1;
        Ok(n)
    }

    pub(crate) fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// One packet read from a file.
#[derive(Debug, Clone)]
pub(crate) struct Packet {
    /// The writer's wall clock, in nanoseconds since 1970. None for a packet
    /// form that carries no stamp.
    pub wall_ns: Option<u64>,
    pub bytes: Vec<u8>,
    /// The packet is shorter than the message it came from.
    pub truncated: bool,
}

/// What a file held.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    /// "pcapng" or "pcap".
    pub form: &'static str,
    pub packets: Vec<Packet>,
    /// Packets of a link type other than D-Bus, left out.
    pub other_links: u64,
    /// The writing application, where the file names it.
    pub application: Option<String>,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    big: bool,
}

impl Cursor<'_> {
    fn u16(&self, at: usize) -> Result<u16, String> {
        let b: [u8; 2] = self
            .bytes
            .get(at..at + 2)
            .ok_or("the file ends early")?
            .try_into()
            .map_err(|_| "two")?;
        Ok(if self.big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u32(&self, at: usize) -> Result<u32, String> {
        let b: [u8; 4] = self
            .bytes
            .get(at..at + 4)
            .ok_or("the file ends early")?
            .try_into()
            .map_err(|_| "four")?;
        Ok(if self.big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    }
}

fn usize_of(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// Reads a pcapng or classic pcap file.
pub(crate) fn read(bytes: &[u8]) -> Result<Read, String> {
    match bytes.get(..4) {
        Some([0x0A, 0x0D, 0x0D, 0x0A]) => read_pcapng(bytes),
        Some(magic) => read_classic(bytes, magic),
        None => Err("the file is shorter than any capture file".to_owned()),
    }
}

fn read_classic(bytes: &[u8], magic: &[u8]) -> Result<Read, String> {
    let (big, nanos) = match magic {
        [0xD4, 0xC3, 0xB2, 0xA1] => (false, false),
        [0xA1, 0xB2, 0xC3, 0xD4] => (true, false),
        [0x4D, 0x3C, 0xB2, 0xA1] => (false, true),
        [0xA1, 0xB2, 0x3C, 0x4D] => (true, true),
        _ => {
            return Err(
                "this isn't a pcap or pcapng file: Its first bytes are neither form's".to_owned(),
            );
        }
    };
    let c = Cursor { bytes, big };
    let link = c.u32(20)?;
    if link != u32::from(LINKTYPE_DBUS) {
        return Err(format!(
            "the file's link type is {link}, not D-Bus ({LINKTYPE_DBUS})"
        ));
    }
    let mut packets = Vec::new();
    let mut at = 24;
    while at + 16 <= bytes.len() {
        let (sec, frac, cap, orig) = (c.u32(at)?, c.u32(at + 4)?, c.u32(at + 8)?, c.u32(at + 12)?);
        let data = bytes
            .get(at + 16..at + 16 + usize_of(cap))
            .ok_or("a packet runs past the end of the file")?;
        let frac_ns = if nanos {
            u64::from(frac)
        } else {
            u64::from(frac) * 1000
        };
        packets.push(Packet {
            wall_ns: Some(u64::from(sec) * 1_000_000_000 + frac_ns),
            bytes: data.to_vec(),
            truncated: cap < orig,
        });
        at += 16 + usize_of(cap);
    }
    Ok(Read {
        form: "pcap",
        packets,
        other_links: 0,
        application: None,
    })
}

/// The stamp's unit as an interface states it, in nanoseconds per tick, as
/// a fraction: 10^-n or 2^-n of a second.
fn ticks_to_ns(resolution: u8, ticks: u64) -> u64 {
    let n = u32::from(resolution & 0x7F);
    let per_second: u128 = if resolution & 0x80 == 0 {
        10_u128.pow(n.min(30))
    } else {
        1_u128 << n.min(100)
    };
    u64::try_from(u128::from(ticks) * 1_000_000_000 / per_second.max(1)).unwrap_or(u64::MAX)
}

fn read_pcapng(bytes: &[u8]) -> Result<Read, String> {
    let mut big = false;
    let mut at = 0;
    let mut links: Vec<(u16, u8)> = Vec::new();
    let mut packets = Vec::new();
    let mut other_links = 0;
    let mut application = None;
    while at + 12 <= bytes.len() {
        let kind_le = u32::from_le_bytes(bytes[at..at + 4].try_into().map_err(|_| "four")?);
        if kind_le == 0x0A0D_0D0A {
            let magic = bytes.get(at + 8..at + 12).ok_or("the file ends early")?;
            big = match magic {
                [0x4D, 0x3C, 0x2B, 0x1A] => false,
                [0x1A, 0x2B, 0x3C, 0x4D] => true,
                _ => return Err("a section's byte order mark can't be read".to_owned()),
            };
            links.clear();
        }
        let c = Cursor { bytes, big };
        let kind = c.u32(at)?;
        let total = usize_of(c.u32(at + 4)?);
        if total < 12 || at + total > bytes.len() {
            return Err(format!(
                "a block at byte {at} has a length that doesn't fit the file"
            ));
        }
        let body = at + 8;
        match kind {
            0x0A0D_0D0A => {
                application = options(&c, body + 16, at + total - 4)
                    .into_iter()
                    .find(|(code, _)| *code == 4)
                    .map(|(_, v)| String::from_utf8_lossy(v).into_owned());
            }
            1 => {
                let link = c.u16(body)?;
                let resolution = options(&c, body + 8, at + total - 4)
                    .into_iter()
                    .find(|(code, _)| *code == 9)
                    .and_then(|(_, v)| v.first().copied())
                    .unwrap_or(6);
                links.push((link, resolution));
            }
            6 => {
                let iface = usize_of(c.u32(body)?);
                let &(link, resolution) = links
                    .get(iface)
                    .ok_or("a packet names an interface the file doesn't describe")?;
                let ticks = (u64::from(c.u32(body + 4)?) << 32) | u64::from(c.u32(body + 8)?);
                let (cap, orig) = (c.u32(body + 12)?, c.u32(body + 16)?);
                let data = bytes
                    .get(body + 20..body + 20 + usize_of(cap))
                    .ok_or("a packet runs past its block")?;
                if link == LINKTYPE_DBUS {
                    packets.push(Packet {
                        wall_ns: Some(ticks_to_ns(resolution, ticks)),
                        bytes: data.to_vec(),
                        truncated: cap < orig,
                    });
                } else {
                    other_links += 1;
                }
            }
            3 => {
                let orig = c.u32(body)?;
                let link = links.first().map_or(0, |l| l.0);
                // A block shorter than 16 bytes has no room for the packet length and
                // the trailing length, so its data range would run backwards.
                let data = bytes
                    .get(body + 4..at + total - 4)
                    .ok_or("a simple packet block is too short to hold a packet")?;
                let len = data.len().min(usize_of(orig));
                if link == LINKTYPE_DBUS {
                    packets.push(Packet {
                        wall_ns: None,
                        bytes: data[..len].to_vec(),
                        truncated: false,
                    });
                } else {
                    other_links += 1;
                }
            }
            _ => {}
        }
        at += total;
    }
    Ok(Read {
        form: "pcapng",
        packets,
        other_links,
        application,
    })
}

/// The options of a block between `from` and `to`.
fn options<'a>(c: &Cursor<'a>, from: usize, to: usize) -> Vec<(u16, &'a [u8])> {
    let mut out = Vec::new();
    let mut at = from;
    while at + 4 <= to {
        let (Ok(code), Ok(len)) = (c.u16(at), c.u16(at + 2)) else {
            break;
        };
        if code == 0 {
            break;
        }
        let len = usize::from(len);
        let Some(value) = c.bytes.get(at + 4..at + 4 + len) else {
            break;
        };
        out.push((code, value));
        at += 4 + len.div_ceil(4) * 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() {
        let dir = std::env::temp_dir().join(format!("lamco-dbus-pcap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory");
        let path = dir.join("x.pcapng");
        let mut w =
            PcapWriter::create(&path, "dbussee test", "stamps: wall clock").expect("created");
        assert_eq!(
            w.packet(1_700_000_000_123_456_789, b"lmessage", "position 0")
                .expect("written"),
            0
        );
        assert_eq!(
            w.packet(1_700_000_001_000_000_001, b"lsecond!x", "position 1")
                .expect("written"),
            1
        );
        w.flush().expect("flushed");
        let read = read(&std::fs::read(&path).expect("read")).expect("parsed");
        assert_eq!(read.form, "pcapng");
        assert_eq!(read.application.as_deref(), Some("dbussee test"));
        assert_eq!(read.packets.len(), 2);
        assert_eq!(read.packets[0].wall_ns, Some(1_700_000_000_123_456_789));
        assert_eq!(read.packets[1].bytes, b"lsecond!x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A section header, one interface of link type 231 and a simple packet
    /// block whose length is `block_len` with nothing in it. The kind of file
    /// the fuzz target found by itself.
    fn short_simple_packet_file(block_len: u32) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(&0x0A0D_0D0A_u32.to_le_bytes());
        f.extend_from_slice(&28_u32.to_le_bytes());
        f.extend_from_slice(&0x1A2B_3C4D_u32.to_le_bytes());
        f.extend_from_slice(&[1, 0, 0, 0]);
        f.extend_from_slice(&u64::MAX.to_le_bytes());
        f.extend_from_slice(&28_u32.to_le_bytes());
        f.extend_from_slice(&1_u32.to_le_bytes());
        f.extend_from_slice(&20_u32.to_le_bytes());
        f.extend_from_slice(&231_u16.to_le_bytes());
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(&0_u32.to_le_bytes());
        f.extend_from_slice(&20_u32.to_le_bytes());
        f.extend_from_slice(&3_u32.to_le_bytes());
        f.extend_from_slice(&block_len.to_le_bytes());
        f.resize(f.len() + block_len as usize - 12, 0);
        f.extend_from_slice(&block_len.to_le_bytes());
        f
    }

    #[test]
    fn a_short_simple_packet_block_is_an_error_and_not_a_panic() {
        for block_len in [12, 13, 14, 15] {
            let file = short_simple_packet_file(block_len);
            let outcome = std::panic::catch_unwind(|| read(&file));
            let result = outcome.expect("reading a short block must not panic");
            assert!(result.is_err(), "length {block_len} should be refused");
        }
    }

    #[test]
    fn a_simple_packet_block_with_no_packet_bytes_reads_as_empty() {
        let file = short_simple_packet_file(16);
        let read = read(&file).expect("a block of exactly 16 bytes holds an empty packet");
        assert_eq!(read.packets.len(), 1);
        assert_eq!(read.packets[0].bytes, b"");
    }

    #[test]
    fn classic_pcap_reads_in_microseconds() {
        let mut f = Vec::new();
        f.extend([0xD4, 0xC3, 0xB2, 0xA1]);
        f.extend(2_u16.to_le_bytes());
        f.extend(4_u16.to_le_bytes());
        f.extend([0; 8]);
        f.extend(65_535_u32.to_le_bytes());
        f.extend(231_u32.to_le_bytes());
        f.extend(10_u32.to_le_bytes());
        f.extend(5_u32.to_le_bytes());
        f.extend(3_u32.to_le_bytes());
        f.extend(3_u32.to_le_bytes());
        f.extend(b"abc");
        let read = read(&f).expect("parsed");
        assert_eq!(read.form, "pcap");
        assert_eq!(read.packets[0].wall_ns, Some(10_000_005_000));
        assert!(super::read(b"nonsense").is_err());
    }

    #[test]
    fn a_resolution_is_read_as_its_unit() {
        assert_eq!(ticks_to_ns(6, 1), 1000);
        assert_eq!(ticks_to_ns(9, 7), 7);
        assert_eq!(ticks_to_ns(0x80 | 0x0a, 1024), 1_000_000_000);
    }
}
