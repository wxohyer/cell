//! Raw lexical allocation footprint. This is a counting pass, not a document
//! parser: malformed data still reaches the strict owning decoder. No input
//! string, map, child row or Definition is allocated here.
use super::*;
#[derive(Default, Copy, Clone)]
pub(super) struct JsonLayout {
    pub bytes: u64,
    pub strings: u64,
    pub string_bytes: u64,
    pub max_escape: u64,
    pub objects: u64,
    pub fields: u64,
    pub top_fields: u64,
    pub top_items: u64,
    pub pretty_indent: u64,
    pub arrays: u64,
    pub items: u64,
}
impl JsonLayout {
    pub(super) fn count(raw: &[u8]) -> Result<Self, ProjectCommandError> {
        let mut s = Self {
            bytes: raw.len() as u64,
            ..Self::default()
        };
        // serde_json rejects depth >128. Track enough levels to observe every
        // admitted array item, including empty strings, empty maps and nulls.
        let mut array = [false; 129];
        let mut first = [false; 129];
        let mut depth = 0;
        let mut i = 0;
        while let Some(&c) = raw.get(i) {
            i += 1;
            match c {
                b' ' | b'\t' | b'\n' | b'\r' => continue,
                b',' => {
                    first[depth] = true;
                    continue;
                }
                b':' => {
                    s.fields += 1;
                    s.pretty_indent += 2 * depth as u64 + 2;
                    if depth == 1 {
                        s.top_fields += 1;
                    }
                    continue;
                }
                b']' | b'}' => {
                    depth = depth.checked_sub(1).ok_or_else(overflow)?;
                    s.pretty_indent += 2 * depth as u64 + 1;
                    continue;
                }
                _ => {}
            }
            if array[depth] && first[depth] {
                s.items += 1;
                s.pretty_indent += 2 * depth as u64 + 2;
                if depth == 1 {
                    s.top_items += 1;
                }
                first[depth] = false;
            }
            match c {
                b'[' | b'{' => {
                    depth += 1;
                    if depth >= array.len() {
                        return Err(overflow());
                    }
                    array[depth] = c == b'[';
                    first[depth] = true;
                    if array[depth] {
                        s.arrays += 1
                    } else {
                        s.objects += 1
                    }
                }
                b'"' => {
                    let start = i;
                    let mut escaped = false;
                    while let Some(&b) = raw.get(i) {
                        i += 1;
                        if b == b'"' {
                            break;
                        }
                        if b == b'\\' {
                            escaped = true;
                            i = i.checked_add(1).ok_or_else(overflow)?;
                        }
                    }
                    let bytes = i.saturating_sub(start) as u64;
                    s.strings += 1;
                    s.string_bytes += bytes;
                    if escaped {
                        s.max_escape = s.max_escape.max(bytes);
                    }
                }
                _ => {
                    while raw.get(i).is_some_and(|b| {
                        !matches!(b, b',' | b']' | b'}' | b' ' | b'\n' | b'\r' | b'\t')
                    }) {
                        i += 1;
                    }
                }
            }
        }
        Ok(s)
    }
    /// Known struct/enum serializers parse field keys and tagged variant
    /// Content buffers. Count their real array elements and key/value pairs.
    /// Text in a large Label is one owned String, never many map nodes.
    pub(super) fn parser(&self, rows: u64) -> Result<u64, ProjectCommandError> {
        let slots = self
            .items
            .checked_add(self.fields.checked_mul(2).ok_or_else(overflow)?)
            .ok_or_else(overflow)?;
        let content_slots = slots
            .checked_mul(4 * (size_of::<serde_json::Value>() as u64 + 16))
            .ok_or_else(overflow)?;
        let keys = self.objects.min(self.fields) + self.fields / 5;
        let maps = keys
            .checked_mul((11 * (size_of::<String>() * 2) + 12 * size_of::<usize>() + 192) as u64)
            .ok_or_else(overflow)?;
        let text = self.string_bytes * 2 + self.strings * 64;
        checked(&[
            content_slots,
            maps,
            text,
            4 * self.max_escape,
            self.bytes * 2,
            rows * (size_of::<ResourceNode>() + size_of::<UiLayoutNode>() + 192) as u64,
            512,
        ])
    }
}
