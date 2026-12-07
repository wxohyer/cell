//! Allocation-bounded first pass rejects duplicate JSON keys and oversized structures.
use crate::ProgramCodecLimits;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::{borrow::Cow, collections::HashSet, fmt};
struct Scan {
    remaining: usize,
    depth: usize,
    maximum_depth: usize,
}
struct Seed<'a>(&'a mut Scan);
impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        self.0.remaining = self
            .0
            .remaining
            .checked_sub(1)
            .ok_or_else(|| de::Error::custom("program JSON item budget exceeded"))?;
        if self.0.depth >= self.0.maximum_depth {
            return Err(de::Error::custom("program JSON nesting budget exceeded"));
        }
        self.0.depth += 1;
        let result = d.deserialize_any(self);
        result
    }
}
impl<'de> Visitor<'de> for Seed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("bounded program JSON")
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        self.0.depth -= 1;
        Ok(())
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        self.0.depth -= 1;
        Ok(())
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        self.0.depth -= 1;
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, x: f64) -> Result<(), E> {
        self.0.depth -= 1;
        if x.is_finite() {
            Ok(())
        } else {
            Err(E::custom("non-finite program number"))
        }
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        self.0.depth -= 1;
        Ok(())
    }
    fn visit_str<E: de::Error>(self, s: &str) -> Result<(), E> {
        self.0.depth -= 1;
        if s.len() > 65536 {
            Err(E::custom("program JSON string budget exceeded"))
        } else {
            Ok(())
        }
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<(), E> {
        self.visit_str(&s)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        while a.next_element_seed(Seed(self.0))?.is_some() {}
        self.0.depth -= 1;
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
        // Borrow unescaped JSON keys directly from the input slice (`Cow::Borrowed`)
        // to avoid allocating a heap `String` for every field during preflight.
        let mut seen: HashSet<Cow<'de, str>> = HashSet::new();
        while let Some(key) = a.next_key::<Cow<'de, str>>()? {
            if key.len() > 65536 || seen.len() > self.0.remaining {
                return Err(de::Error::custom("program JSON key budget exceeded"));
            }
            if !seen.insert(key) {
                return Err(de::Error::custom("duplicate program JSON field"));
            }
            a.next_value_seed(Seed(self.0))?;
        }
        self.0.depth -= 1;
        Ok(())
    }
}
fn lexical_check(bytes: &[u8], limits: ProgramCodecLimits) -> Result<(), String> {
    let mut quoted = false;
    let mut escaped = false;
    let mut string_bytes = 0usize;
    let mut depth = 0usize;
    let mut scalar_bytes = 0usize;
    let mut tokens = 0usize;
    for &byte in bytes {
        if quoted {
            if !escaped && byte == b'"' {
                quoted = false;
                string_bytes = 0;
                continue;
            }
            string_bytes += 1;
            // Raw bytes cap bounds any temporary unescape allocation as well.
            if string_bytes > 65536 {
                return Err("program raw JSON string budget exceeded".into());
            }
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            }
            continue;
        }
        match byte {
            b'"' => {
                quoted = true;
                string_bytes = 0;
                tokens += 1;
                scalar_bytes = 0;
            }
            b'{' | b'[' => {
                depth += 1;
                tokens += 1;
                scalar_bytes = 0;
                if depth > limits.depth.min(96) {
                    return Err("program raw JSON nesting budget exceeded".into());
                }
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                scalar_bytes = 0;
            }
            b',' | b':' | b' ' | b'\n' | b'\r' | b'\t' => scalar_bytes = 0,
            _ => {
                if scalar_bytes == 0 {
                    tokens += 1;
                }
                scalar_bytes += 1;
                if scalar_bytes > 65536 {
                    return Err("program JSON scalar token budget exceeded".into());
                }
            }
        }
        if tokens > limits.items.min(1_000_000) {
            return Err("program raw JSON token budget exceeded".into());
        }
    }
    Ok(())
}
pub(crate) fn check(bytes: &[u8], limits: ProgramCodecLimits) -> Result<(), String> {
    if bytes.len() > limits.bytes.min(32 * 1024 * 1024) {
        return Err("program JSON byte budget exceeded".into());
    }
    lexical_check(bytes, limits)?;
    let mut scan = Scan {
        remaining: limits.items.min(1_000_000),
        depth: 0,
        maximum_depth: limits.depth.min(96),
    };
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    Seed(&mut scan)
        .deserialize(&mut decoder)
        .map_err(|e| e.to_string())?;
    decoder.end().map_err(|e| e.to_string())
}
