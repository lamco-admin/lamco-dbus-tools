//! Values given on a command line, read by their signature, as `busctl
//! call` reads them: `s hello`, `u 7`, `as 2 a b`, `a{sv} 1 key s value`,
//! `v i 3`, `(si) x 1`.

use zbus::Variant;
use zbus::{Array, Dict, ObjectPath, Signature};

fn bad(what: &str, word: &str) -> String {
    format!("`{word}` isn't {what}")
}

/// Where the complete type at `sig[i]` ends.
fn type_end(sig: &[u8], i: usize) -> Result<usize, String> {
    match sig.get(i) {
        None => Err("the signature ends in the middle of a type".to_owned()),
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

/// The complete types of a signature, each as text.
pub(crate) fn types(signature: &str) -> Result<Vec<&str>, String> {
    // Types are cut at byte offsets, which a multi-byte character would
    // land inside. No signature has one.
    if !signature.is_ascii() {
        return Err(format!(
            "`{signature}` isn't a signature: It has a character that isn't ASCII"
        ));
    }
    let bytes = signature.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let end = type_end(bytes, i)?;
        out.push(&signature[i..end]);
        i = end;
    }
    Signature::try_from(signature).map_err(|e| format!("`{signature}` isn't a signature: {e}"))?;
    Ok(out)
}

fn take(words: &mut dyn Iterator<Item = &str>, what: &str) -> Result<String, String> {
    words
        .next()
        .map(str::to_owned)
        .ok_or_else(|| format!("a value is missing: {what}"))
}

/// One value of the complete type `ty`, from the words.
fn value(ty: &str, words: &mut dyn Iterator<Item = &str>) -> Result<Variant<'static>, String> {
    let first = ty.as_bytes().first().copied().ok_or("an empty type")?;
    Ok(match first {
        b'y' => {
            let w = take(words, ty)?;
            Variant::from(w.parse::<u8>().map_err(|_| bad("a byte (y)", &w))?)
        }
        b'b' => {
            let w = take(words, ty)?;
            Variant::from(match w.as_str() {
                "true" | "yes" | "1" => true,
                "false" | "no" | "0" => false,
                _ => return Err(bad("a boolean (b): true or false", &w)),
            })
        }
        b'n' => num::<i16>(&take(words, ty)?, "a 16-bit number (n)")?,
        b'q' => num::<u16>(&take(words, ty)?, "an unsigned 16-bit number (q)")?,
        b'i' => num::<i32>(&take(words, ty)?, "a 32-bit number (i)")?,
        b'u' => num::<u32>(&take(words, ty)?, "an unsigned 32-bit number (u)")?,
        b'x' => num::<i64>(&take(words, ty)?, "a 64-bit number (x)")?,
        b't' => num::<u64>(&take(words, ty)?, "an unsigned 64-bit number (t)")?,
        b'd' => num::<f64>(&take(words, ty)?, "a number (d)")?,
        b'h' => return Err("a file descriptor (h) can't be given on a command line".to_owned()),
        b's' => Variant::from(take(words, ty)?),
        b'o' => {
            let w = take(words, ty)?;
            Variant::from(
                ObjectPath::try_from(w.clone()).map_err(|_| bad("an object path (o)", &w))?,
            )
        }
        b'g' => {
            let w = take(words, ty)?;
            Variant::from(Signature::try_from(w.as_str()).map_err(|_| bad("a signature (g)", &w))?)
        }
        b'v' => {
            let inner = take(words, ty)?;
            let parts = types(&inner)?;
            let [one] = parts.as_slice() else {
                return Err(format!("a variant holds one type, not `{inner}`"));
            };
            Variant::Variant(Box::new(value(one, words)?))
        }
        b'a' if ty.as_bytes().get(1) == Some(&b'{') => {
            let inner = &ty[2..ty.len() - 1];
            let kv = types(inner)?;
            let [k, v] = kv.as_slice() else {
                return Err(format!(
                    "`{ty}` isn't a dictionary of one key and one value"
                ));
            };
            let count = count(&take(words, ty)?)?;
            let mut dict = Dict::new(
                &Signature::try_from(*k).map_err(|e| e.to_string())?,
                &Signature::try_from(*v).map_err(|e| e.to_string())?,
            );
            for _ in 0..count {
                let key = value(k, words)?;
                let val = value(v, words)?;
                dict.append(key, val).map_err(|e| e.to_string())?;
            }
            Variant::Dict(dict)
        }
        b'a' => {
            let element = &ty[1..];
            let count = count(&take(words, ty)?)?;
            let mut array = Array::new(&Signature::try_from(element).map_err(|e| e.to_string())?);
            for _ in 0..count {
                array
                    .append(value(element, words)?)
                    .map_err(|e| e.to_string())?;
            }
            Variant::Array(array)
        }
        b'(' => {
            let mut fields = zbus::Structure::builder();
            for field in types(&ty[1..ty.len() - 1])? {
                fields = fields.append_field(value(field, words)?);
            }
            Variant::Structure(fields.build().map_err(|e| e.to_string())?)
        }
        _ => {
            return Err(format!(
                "the type `{ty}` isn't one the toolkit reads from a command line"
            ));
        }
    })
}

fn num<T: std::str::FromStr + Into<Variant<'static>>>(
    word: &str,
    what: &str,
) -> Result<Variant<'static>, String> {
    word.parse::<T>()
        .map(Into::into)
        .map_err(|_| bad(what, word))
}

fn count(word: &str) -> Result<usize, String> {
    word.parse().map_err(|_| bad("a count of elements", word))
}

/// The values of `signature` from `words`, and how many words they took.
pub(crate) fn values(
    signature: &str,
    words: &[String],
) -> Result<(Vec<Variant<'static>>, usize), String> {
    let mut iter = words.iter().map(String::as_str);
    let iter_ref: &mut dyn Iterator<Item = &str> = &mut iter;
    let mut out = Vec::new();
    for ty in types(signature)? {
        out.push(value(ty, iter_ref)?);
    }
    let left = iter.count();
    Ok((out, words.len() - left))
}

/// The body to send: The values as its arguments. A body's signature is
/// that of a structure of its arguments, written without the structure's
/// own parentheses: `(su)` goes on the wire as `su`, and a body of one
/// structure argument is `((su))`, written `(su)`.
pub(crate) struct Body {
    fields: zbus::Structure<'static>,
    signature: Signature,
}

impl serde::Serialize for Body {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(serializer)
    }
}

impl zbus::wire::DynamicType for Body {
    fn signature(&self) -> Signature {
        self.signature.clone()
    }
}

pub(crate) fn body(signature: &str, values: Vec<Variant<'static>>) -> Result<Body, String> {
    let fields = values.into_iter().fold(
        zbus::Structure::builder(),
        zbus::wire::StructureBuilder::append_field,
    );
    Ok(Body {
        fields: fields.build().map_err(|e| e.to_string())?,
        signature: Signature::try_from(format!("({signature})").as_str())
            .map_err(|e| e.to_string())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn a_signature_with_a_character_that_isn_t_ascii_is_refused_and_not_cut_inside_it() {
        // The input the chain fuzz target found: A type's end fell inside a
        // three-byte character and the slice panicked.
        for signature in ["a{\u{aaaa}}", "\u{aaaa}", "s\u{e9}", "(i\u{20ac})"] {
            let outcome = std::panic::catch_unwind(|| types(signature));
            let refused = outcome.unwrap_or_else(|_| panic!("`{signature}` panicked"));
            assert!(
                refused.is_err_and(|e| e.contains("isn't ASCII")),
                "`{signature}`"
            );
        }
        assert_eq!(types("a{sv}i").expect("a signature"), ["a{sv}", "i"]);
    }

    #[test]
    fn values_are_read_by_their_signature_and_say_how_many_words_they_took() {
        let (v, n) = values("su", &w("hello 7 pause 1")).expect("read");
        assert_eq!((v.len(), n), (2, 2));
        let (_, n) = values("as", &w("3 a b c next")).expect("read");
        assert_eq!(n, 4);
        let (_, n) = values("a{sv}", &w("2 k1 s v1 k2 i 9")).expect("read");
        assert_eq!(n, 7);
        let (_, n) = values("(si)v", &w("x 1 u 4")).expect("read");
        assert_eq!(n, 4);
        assert!(values("u", &w("seven")).is_err());
        assert!(values("su", &w("only-one")).is_err());
        assert!(values("h", &w("3")).is_err());
    }

    #[test]
    fn a_body_of_one_structure_or_none_is_sent_as_given() {
        let (v, _) = values("(su)", &w("x 1")).expect("read");
        let m = zbus::Message::method_call("/o", "M")
            .build(&body("(su)", v).expect("body"))
            .expect("built");
        let sent = crate::transport::wire::parse(m.data().bytes()).expect("read back");
        assert_eq!(sent.text(8), Some("(su)"));
        let ((s, n),): ((String, u32),) = m.body().deserialize().expect("decoded");
        assert_eq!((s.as_str(), n), ("x", 1));
    }

    #[test]
    fn a_body_is_sent_as_its_arguments() {
        let (v, _) = values("su", &w("hello 7")).expect("read");
        let m = zbus::Message::method_call("/o", "M")
            .destination("a.b")
            .build(&body("su", v).expect("body"))
            .expect("built");
        let sent = crate::transport::wire::parse(m.data().bytes()).expect("read back");
        assert_eq!(sent.text(8), Some("su"), "as it goes on the wire");
        let (s, n): (String, u32) = m.body().deserialize().expect("decoded");
        assert_eq!((s.as_str(), n), ("hello", 7));
    }
}
