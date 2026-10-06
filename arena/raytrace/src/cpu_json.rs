//! Layout admission for the locked serde_json Value parser. Counts are a scan,
//! not a second parser; serde_json remains responsible for syntax and depth.
//! Typed glTF structs, importer drafts, validation, allocator and stack are separate.
use crate::{
    cpu_budget::{CpuBudget, CpuOwned},
    cpu_resources::{add, multiply, tree, tree_node},
    input::TraceResult,
};
use serde_json::Value;
use std::mem::size_of;

pub(crate) fn parse(
    bytes: &[u8],
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<CpuOwned<Value>> {
    parse_with(bytes, budget, cancelled, |bytes| {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    })
}
/// Same admitted Value layout, with a caller's stricter deserializer. Source glTF
/// retains its existing parser; registered Host snapshots reject duplicate keys.
pub(crate) fn parse_with(
    bytes: &[u8],
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
    decode: impl FnOnce(&[u8]) -> TraceResult<Value>,
) -> TraceResult<CpuOwned<Value>> {
    let mut phase = budget
        .reserve(peak_upper(bytes, cancelled)?)
        .map_err(|e| e.to_string())?;
    if cancelled() {
        return Err("source JSON cancelled".into());
    }
    let value = decode(bytes)?;
    if cancelled() {
        return Err("source JSON cancelled".into());
    }
    let retained = add(size_of::<Value>(), heap(&value, cancelled)?)?;
    phase.own(value, retained).map_err(|e| e.to_string())
}

/// Each object receives one extra conservative BTree node. Every colon pays a
/// full node (11 String/Value slots), including duplicates replaced during parse.
/// All lexical values/keys pay four Value slots: locked Vec starts at four and
/// doubles, so this covers array capacities and a pending child during push.
/// Strings pay four raw bytes per byte for returned text plus scratch growth;
/// escaped UTF-8 cannot exceed its original JSON spelling. Error text is bounded
/// by serde_json's fixed diagnostics plus line/column. No heap scan state.
pub(crate) fn peak_upper(bytes: &[u8], cancelled: &dyn Fn() -> bool) -> TraceResult<usize> {
    let (mut objects, mut members, mut tokens, mut strings, mut text) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut next_check = 0;
    let mut checkpoint = |at: usize| -> TraceResult<()> {
        if at >= next_check {
            next_check = at.saturating_add(4096);
            if cancelled() {
                return Err("source JSON cancelled".into());
            }
        }
        Ok(())
    };
    let mut at = 0;
    while at < bytes.len() {
        checkpoint(at)?;
        match bytes[at] {
            b'"' => {
                tokens = add(tokens, 1)?;
                strings = add(strings, 1)?;
                at += 1;
                let first = at;
                while at < bytes.len() {
                    checkpoint(at)?;
                    if bytes[at] == b'"' {
                        break;
                    }
                    if bytes[at] == b'\\' && at + 1 < bytes.len() {
                        at += 1;
                    }
                    at += 1;
                }
                text = add(text, at - first)?;
                let mut next = at.saturating_add(1);
                while next < bytes.len() && bytes[next].is_ascii_whitespace() {
                    next += 1;
                }
                // gltf-json enables serde_json/raw_value. Value's reserved map
                // key recursively parses the following string, hiding its tree
                // from a lexical census. Refuse internal serde keys, including
                // escaped spellings, before allocating any Value data.
                if bytes.get(next) == Some(&b':')
                    && (ascii_string_matches(&bytes[first..at], b"$serde_json::private::RawValue")
                        || ascii_string_matches(&bytes[first..at], b"$serde_json::private::Number"))
                {
                    return Err("reserved serde_json Value key is unsupported".into());
                }
            }
            b'{' => {
                objects = add(objects, 1)?;
                tokens = add(tokens, 1)?;
            }
            b'[' => {
                tokens = add(tokens, 1)?;
            }
            b':' => {
                members = add(members, 1)?;
            }
            b'-' | b'0'..=b'9' | b't' | b'f' | b'n' => {
                tokens = add(tokens, 1)?;
                while at + 1 < bytes.len()
                    && !matches!(
                        bytes[at + 1],
                        b',' | b']'
                            | b'}'
                            | b':'
                            | b'{'
                            | b'['
                            | b'"'
                            | b' '
                            | b'\t'
                            | b'\r'
                            | b'\n'
                    )
                {
                    at += 1;
                    checkpoint(at)?;
                }
            }
            _ => {}
        }
        at += 1;
    }
    add(
        add(
            add(
                add(
                    size_of::<Value>() + 4096,
                    multiply(add(objects, members)?, tree_node::<String, Value>()?)?,
                )?,
                multiply(tokens, 4 * size_of::<Value>())?,
            )?,
            multiply(text, 4)?,
        )?,
        multiply(strings, 8)?,
    )
}

fn ascii_string_matches(raw: &[u8], expected: &[u8]) -> bool {
    fn hex(byte: u8) -> Option<u16> {
        match byte {
            b'0'..=b'9' => Some((byte - b'0') as u16),
            b'a'..=b'f' => Some((byte - b'a' + 10) as u16),
            b'A'..=b'F' => Some((byte - b'A' + 10) as u16),
            _ => None,
        }
    }
    let mut at = 0;
    for expected in expected {
        let Some(&byte) = raw.get(at) else {
            return false;
        };
        let decoded = if byte != b'\\' {
            at += 1;
            byte as u16
        } else if raw.get(at + 1) == Some(&b'u') {
            let Some(digits) = raw.get(at + 2..at + 6) else {
                return false;
            };
            let mut value = 0;
            for digit in digits {
                let Some(digit) = hex(*digit) else {
                    return false;
                };
                value = value * 16 + digit;
            }
            at += 6;
            value
        } else {
            return false;
        };
        if decoded != *expected as u16 {
            return false;
        }
    }
    at == raw.len()
}

fn heap(value: &Value, cancelled: &dyn Fn() -> bool) -> TraceResult<usize> {
    if cancelled() {
        return Err("source JSON cancelled".into());
    }
    match value {
        Value::String(s) => Ok(s.capacity()),
        Value::Array(v) => v
            .iter()
            .try_fold(multiply(v.capacity(), size_of::<Value>())?, |n, v| {
                add(n, heap(v, cancelled)?)
            }),
        Value::Object(v) => v
            .iter()
            .try_fold(tree::<String, Value>(v.len())?, |n, (k, v)| {
                add(add(n, k.capacity())?, heap(v, cancelled)?)
            }),
        _ => Ok(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lexical_upper_covers_nested_small_objects_arrays_escapes_and_duplicates() {
        for json in [
            "{}".to_owned(),
            "[]".to_owned(),
            "null".to_owned(),
            format!(
                "[{}]",
                (0..1000)
                    .map(|_| "{\"a\":[{},[1,2,3]],\"b\":\"\\uD83D\\uDE80\\n\\\\\\\"\"}")
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            "{\"x\":[1],\"x\":[2,3,4],\"x\":\"last\"}".to_owned(),
            format!(
                "[{}]",
                (0..4097).map(|_| "[]").collect::<Vec<_>>().join(",")
            ),
        ] {
            let upper = peak_upper(json.as_bytes(), &|| false).unwrap();
            let budget = CpuBudget::new(upper);
            let value = parse(json.as_bytes(), &budget, &|| false).unwrap();
            assert!(value.lease().bytes() <= upper);
            assert_eq!(*value, serde_json::from_str::<Value>(&json).unwrap());
            drop(value);
            assert_eq!(budget.stats().unwrap().used, 0);
        }
    }
    #[test]
    fn rejection_cancel_and_malformed_json_refund_before_output() {
        let bytes = br#"{"scenes":[{"name":"one"}]}"#;
        let upper = peak_upper(bytes, &|| false).unwrap();
        let budget = CpuBudget::new(upper - 1);
        assert!(matches!(parse(bytes, &budget, &|| false), Err(e) if e.contains("预算不足")));
        assert_eq!(budget.stats().unwrap().peak, 0);
        let budget = CpuBudget::new(upper);
        assert!(parse(bytes, &budget, &|| true).is_err());
        assert_eq!(budget.stats().unwrap().peak, 0);
        assert!(parse(b"{\"x\":[1,2,", &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
        let escaped = format!("\"{}\"", "\\n".repeat(50_000));
        let calls = std::cell::Cell::new(0);
        assert!(
            peak_upper(escaped.as_bytes(), &|| {
                calls.set(calls.get() + 1);
                calls.get() == 3
            })
            .is_err()
        );
        assert_eq!(calls.get(), 3);
    }
    #[test]
    fn reserved_raw_value_keys_are_rejected_before_hidden_tree_expansion() {
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let expanded = format!(
            "[{}]",
            (0..1000).map(|_| "{\"a\":0}").collect::<Vec<_>>().join(",")
        );
        for key in [
            "$serde_json::private::RawValue".to_owned(),
            "\\u0024serde_json::private::RawValue".to_owned(),
            "$serde_json\\u003a\\u003aprivate::RawValue".to_owned(),
            "\\u0024serde_json::private::Number".to_owned(),
        ] {
            let json = format!(
                "{{\"extras\":{{\"{key}\":{}}}}}",
                serde_json::to_string(&expanded).unwrap()
            );
            assert!(
                matches!(parse(json.as_bytes(), &budget, &|| false), Err(e) if e.contains("reserved serde_json"))
            );
            assert_eq!(budget.stats().unwrap().peak, 0);
        }
        // An ordinary value string mentioning the reserved name is valid data.
        let json = br#"{"label":"$serde_json::private::RawValue"}"#;
        assert!(parse(json, &budget, &|| false).is_ok());
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
