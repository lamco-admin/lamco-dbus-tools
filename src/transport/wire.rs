//! A D-Bus message header read from its bytes, and built back into bytes.
//!
//! The toolkit reads headers itself rather than through the library: The
//! specification says a reader ignores header fields it doesn't know, and
//! the library refuses them, and a recording keeps a header as the bus sent
//! it. The same reader serves a live recording and an imported capture
//! file, so both give the same records.

/// The byte order a message states in its first byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    Little,
    Big,
}

impl Order {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Little => "little",
            Self::Big => "big",
        }
    }
}

/// A header field's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    /// A string, object path or signature.
    Text(String),
    U32(u32),
    /// A value of a field this build doesn't know, as its bytes.
    Other(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Field {
    pub code: u8,
    /// The variant's signature.
    pub signature: String,
    pub value: Value,
}

/// The codes of the fields the specification defines, with their types.
pub(crate) const KNOWN: &[(u8, &str, &str)] = &[
    (1, "path", "o"),
    (2, "interface", "s"),
    (3, "member", "s"),
    (4, "error_name", "s"),
    (5, "reply_serial", "u"),
    (6, "destination", "s"),
    (7, "sender", "s"),
    (8, "signature", "g"),
    (9, "unix_fds", "u"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Header {
    pub order: Order,
    pub kind: u8,
    pub flags: u8,
    pub version: u8,
    pub body_len: u32,
    pub serial: u32,
    pub fields: Vec<Field>,
    /// Where the body begins in the message's bytes.
    pub body_offset: usize,
}

impl Header {
    fn field(&self, code: u8) -> Option<&Value> {
        self.fields
            .iter()
            .find(|f| f.code == code)
            .map(|f| &f.value)
    }

    /// A known text field by its code.
    pub(crate) fn text(&self, code: u8) -> Option<&str> {
        match self.field(code) {
            Some(Value::Text(text)) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn number(&self, code: u8) -> Option<u32> {
        match self.field(code) {
            Some(Value::U32(n)) => Some(*n),
            _ => None,
        }
    }

    /// The fields this build doesn't know.
    pub(crate) fn unknown(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| {
            !KNOWN
                .iter()
                .any(|(code, _, sig)| *code == f.code && *sig == f.signature)
        })
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    order: Order,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .filter(|end| *end <= self.bytes.len());
        let end = end.ok_or_else(|| format!("the header ends early, at byte {}", self.at))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn align(&mut self, to: usize) -> Result<(), String> {
        let pad = (to - self.at % to) % to;
        self.take(pad).map(|_| ())
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, String> {
        self.align(4)?;
        let b: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "four bytes".to_owned())?;
        Ok(match self.order {
            Order::Little => u32::from_le_bytes(b),
            Order::Big => u32::from_be_bytes(b),
        })
    }

    /// A string or object path: Its length, its bytes and a nul.
    fn string(&mut self) -> Result<String, String> {
        let len = usize::try_from(self.u32()?).map_err(|e| e.to_string())?;
        let text = self.take(len)?;
        self.take(1)?;
        String::from_utf8(text.to_vec()).map_err(|e| e.to_string())
    }

    /// A signature: Its length in one byte, its bytes and a nul.
    fn signature(&mut self) -> Result<String, String> {
        let len = usize::from(self.u8()?);
        let text = self.take(len)?;
        self.take(1)?;
        String::from_utf8(text.to_vec()).map_err(|e| e.to_string())
    }

    /// Skips one value of the complete type at `sig[*i..]`, and moves `*i`
    /// past that type.
    fn skip(&mut self, sig: &[u8], i: &mut usize, depth: u8) -> Result<(), String> {
        if depth > 32 {
            return Err("a value nested too deep".to_owned());
        }
        let c = *sig.get(*i).ok_or("a signature that ends early")?;
        *i += 1;
        match c {
            b'y' => self.take(1).map(|_| ()),
            b'n' | b'q' => self.align(2).and_then(|()| self.take(2).map(|_| ())),
            b'b' | b'i' | b'u' | b'h' => self.u32().map(|_| ()),
            b'x' | b't' | b'd' => self.align(8).and_then(|()| self.take(8).map(|_| ())),
            b's' | b'o' => self.string().map(|_| ()),
            b'g' => self.signature().map(|_| ()),
            b'v' => {
                let inner = self.signature()?;
                let mut j = 0;
                self.skip(inner.as_bytes(), &mut j, depth + 1)
            }
            b'a' => {
                let len = usize::try_from(self.u32()?).map_err(|e| e.to_string())?;
                let element = *sig.get(*i).ok_or("an array with no element type")?;
                self.align(alignment(element))?;
                self.take(len)?;
                *i = type_end(sig, *i)?;
                Ok(())
            }
            b'(' | b'{' => {
                self.align(8)?;
                let close = if c == b'(' { b')' } else { b'}' };
                while sig.get(*i) != Some(&close) {
                    self.skip(sig, i, depth + 1)?;
                }
                *i += 1;
                Ok(())
            }
            other => Err(format!(
                "the type code '{}' isn't one the specification defines",
                char::from(other)
            )),
        }
    }
}

/// The alignment of a value whose type starts with `code`.
fn alignment(code: u8) -> usize {
    match code {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

/// Where the complete type that starts at `sig[i]` ends.
fn type_end(sig: &[u8], i: usize) -> Result<usize, String> {
    match sig.get(i) {
        None => Err("a signature that ends early".to_owned()),
        Some(b'a') => type_end(sig, i + 1),
        Some(open @ (b'(' | b'{')) => {
            let close = if *open == b'(' { b')' } else { b'}' };
            let mut j = i + 1;
            while sig.get(j) != Some(&close) {
                j = type_end(sig, j)?;
            }
            Ok(j + 1)
        }
        Some(_) => Ok(i + 1),
    }
}

/// Reads a message's header from its bytes.
pub(crate) fn parse(bytes: &[u8]) -> Result<Header, String> {
    let order = match bytes.first() {
        Some(b'l') => Order::Little,
        Some(b'B') => Order::Big,
        Some(other) => {
            return Err(format!(
                "the byte order mark is {other:#04x}, not 'l' or 'B'"
            ));
        }
        None => return Err("there are no bytes".to_owned()),
    };
    let mut r = Reader {
        bytes,
        at: 1,
        order,
    };
    let kind = r.u8()?;
    let flags = r.u8()?;
    let version = r.u8()?;
    let body_len = r.u32()?;
    let serial = r.u32()?;
    let fields_len = usize::try_from(r.u32()?).map_err(|e| e.to_string())?;
    r.align(8)?;
    let end = r.at + fields_len;
    let mut fields = Vec::new();
    while r.at < end {
        r.align(8)?;
        let code = r.u8()?;
        let signature = r.signature()?;
        let known = KNOWN.iter().any(|(c, _, s)| *c == code && *s == signature);
        let value = match signature.as_str() {
            "s" | "o" if known => Value::Text(r.string()?),
            "g" if known => Value::Text(r.signature()?),
            "u" if known => Value::U32(r.u32()?),
            _ => {
                let from = r.at;
                let mut i = 0;
                r.skip(signature.as_bytes(), &mut i, 0)?;
                Value::Other(bytes[from..r.at].to_vec())
            }
        };
        fields.push(Field {
            code,
            signature,
            value,
        });
    }
    if r.at != end {
        return Err("a header field runs past the end of the header's fields".to_owned());
    }
    r.align(8)?;
    Ok(Header {
        order,
        kind,
        flags,
        version,
        body_len,
        serial,
        fields,
        body_offset: r.at,
    })
}

struct Writer {
    bytes: Vec<u8>,
    order: Order,
}

impl Writer {
    fn align(&mut self, to: usize) {
        while !self.bytes.len().is_multiple_of(to) {
            self.bytes.push(0);
        }
    }

    fn u32(&mut self, n: u32) {
        self.align(4);
        self.bytes.extend(match self.order {
            Order::Little => n.to_le_bytes(),
            Order::Big => n.to_be_bytes(),
        });
    }

    fn string(&mut self, text: &str) -> Result<(), String> {
        self.u32(u32::try_from(text.len()).map_err(|e| e.to_string())?);
        self.bytes.extend(text.as_bytes());
        self.bytes.push(0);
        Ok(())
    }

    fn signature(&mut self, text: &str) -> Result<(), String> {
        self.bytes.push(
            u8::try_from(text.len()).map_err(|_| format!("the signature '{text}' is too long"))?,
        );
        self.bytes.extend(text.as_bytes());
        self.bytes.push(0);
        Ok(())
    }
}

/// The length of the whole message at the front of `bytes`, once its fixed
/// header is there: 16 bytes, then the fields padded to 8, then the body.
pub(crate) fn length(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 16 {
        return None;
    }
    let big = bytes[0] == b'B';
    let word = |i: usize| {
        let w = [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]];
        (if big {
            u32::from_be_bytes(w)
        } else {
            u32::from_le_bytes(w)
        }) as usize
    };
    Some((16 + word(12)).next_multiple_of(8) + word(4))
}

/// Builds a message from a header and a body in the header's byte order.
/// Fields of a type this build doesn't know are left out, and the count of
/// them is returned: Their bytes were read at an alignment that may not be
/// the one they'd be written at.
pub(crate) fn build(header: &Header, body: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let mut w = Writer {
        bytes: Vec::with_capacity(128 + body.len()),
        order: header.order,
    };
    w.bytes.push(match header.order {
        Order::Little => b'l',
        Order::Big => b'B',
    });
    w.bytes.extend([header.kind, header.flags, header.version]);
    w.u32(u32::try_from(body.len()).map_err(|e| e.to_string())?);
    w.u32(header.serial);
    w.u32(0);
    let fields_start = w.bytes.len();
    let mut left_out = 0;
    for field in &header.fields {
        match (&field.value, field.signature.as_str()) {
            (Value::Text(text), sig @ ("s" | "o" | "g")) => {
                w.align(8);
                w.bytes.push(field.code);
                w.signature(sig)?;
                if sig == "g" {
                    w.signature(text)?;
                } else {
                    w.string(text)?;
                }
            }
            (Value::U32(n), "u") => {
                w.align(8);
                w.bytes.push(field.code);
                w.signature("u")?;
                w.u32(*n);
            }
            _ => left_out += 1,
        }
    }
    let fields_len = u32::try_from(w.bytes.len() - fields_start).map_err(|e| e.to_string())?;
    let len_bytes = match header.order {
        Order::Little => fields_len.to_le_bytes(),
        Order::Big => fields_len.to_be_bytes(),
    };
    w.bytes[12..16].copy_from_slice(&len_bytes);
    w.align(8);
    w.bytes.extend(body);
    Ok((w.bytes, left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built_by_the_library() -> zbus::Message {
        zbus::Message::method_call("/org/example/Obj", "Frob")
            .interface("org.example.Iface")
            .destination("org.example.Name")
            .build(&("text", 7_u32, vec![1_u8, 2, 3]))
            .expect("a message")
    }

    #[test]
    fn a_header_reads_as_the_library_reads_it() {
        let message = built_by_the_library();
        let bytes = message.data().bytes();
        let header = parse(bytes).expect("parsed");
        let theirs = message.header();
        assert_eq!(header.kind, 1);
        assert_eq!(header.serial, theirs.primary().serial_num().get());
        assert_eq!(header.body_len, theirs.primary().body_len());
        assert_eq!(header.text(1), Some("/org/example/Obj"));
        assert_eq!(header.text(2), Some("org.example.Iface"));
        assert_eq!(header.text(3), Some("Frob"));
        assert_eq!(header.text(6), Some("org.example.Name"));
        assert_eq!(header.text(8), Some("suay"));
        assert_eq!(&bytes[header.body_offset..], message.body().data().bytes());
        assert_eq!(header.unknown().count(), 0);
    }

    #[test]
    fn a_built_message_reads_back_the_same() {
        let message = built_by_the_library();
        let bytes = message.data().bytes();
        let header = parse(bytes).expect("parsed");
        let (rebuilt, left_out) = build(&header, &bytes[header.body_offset..]).expect("built");
        assert_eq!(left_out, 0);
        assert_eq!(parse(&rebuilt).expect("parsed again"), header);
        assert_eq!(
            rebuilt, bytes,
            "the library writes the fields in the order they were read"
        );
    }

    #[test]
    fn a_field_this_build_does_not_know_is_kept() {
        let message = built_by_the_library();
        let mut header = parse(message.data().bytes()).expect("parsed");
        // Field 200 holding a struct of a string and a u64: Nothing defines it.
        let mut w = Writer {
            bytes: message.data().bytes()[..header.body_offset].to_vec(),
            order: header.order,
        };
        w.bytes.truncate(
            16 + usize::try_from(u32::from_le_bytes(
                w.bytes[12..16].try_into().expect("four"),
            ))
            .expect("len"),
        );
        w.align(8);
        let field_start = w.bytes.len();
        w.bytes.push(200);
        w.signature("(st)").expect("sig");
        w.align(8);
        w.string("x").expect("s");
        w.align(8);
        w.bytes.extend(9_u64.to_le_bytes());
        let len = u32::try_from(w.bytes.len() - 16).expect("len");
        w.bytes[12..16].copy_from_slice(&len.to_le_bytes());
        w.align(8);
        w.bytes.extend(message.body().data().bytes());
        let read = parse(&w.bytes).expect("an unknown field is read past, not refused");
        let unknown: Vec<_> = read.unknown().collect();
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0].code, 200);
        assert_eq!(unknown[0].signature, "(st)");
        assert!(field_start > 0);
        header.fields.push(unknown[0].clone());
        assert_eq!(build(&header, &[]).expect("built").1, 1);
    }

    #[test]
    fn broken_bytes_are_refused_with_a_reason() {
        assert!(parse(&[]).is_err());
        assert!(parse(b"x").is_err());
        let message = built_by_the_library();
        let bytes = message.data().bytes();
        assert!(parse(&bytes[..20]).is_err());
    }
}
