//! Numeric inspection of strict portable-library object shapes before decoding.
//! Slice navigation skips nested values without allocating or unescaping text.
use super::*;
#[derive(Clone, Copy)]
pub(super) struct Raw<'a>(&'a [u8]);
fn ws(x: u8) -> bool {
    matches!(x, b' ' | b'\n' | b'\r' | b'\t')
}
fn space(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && ws(b[i]) {
        i += 1;
    }
    i
}
fn end(b: &[u8], i: usize) -> Result<usize, ProjectCommandError> {
    let ch = *b.get(i).ok_or_else(|| invalid("library value truncated"))?;
    let string = |mut p: usize| -> Result<usize, ProjectCommandError> {
        p += 1;
        while p < b.len() {
            if b[p] == b'"' {
                return Ok(p + 1);
            }
            if b[p] == b'\\' {
                p += 1;
            }
            p += 1;
        }
        Err(invalid("unterminated library string"))
    };
    if ch == b'"' {
        return string(i);
    }
    if ch != b'[' && ch != b'{' {
        let mut p = i;
        while p < b.len() && !ws(b[p]) && !matches!(b[p], b',' | b']' | b'}') {
            p += 1;
        }
        return (p > i)
            .then_some(p)
            .ok_or_else(|| invalid("empty library value"));
    }
    let mut stack = [0u8; 128];
    let mut d = 1;
    stack[0] = ch;
    let mut p = i + 1;
    while p < b.len() {
        match b[p] {
            b'"' => {
                p = string(p)?;
                continue;
            }
            c @ (b'[' | b'{') => {
                if d == stack.len() {
                    return Err(invalid("library JSON nesting too deep"));
                }
                stack[d] = c;
                d += 1;
            }
            c @ (b']' | b'}') => {
                if (c == b'}') != (stack[d - 1] == b'{') {
                    return Err(invalid("library JSON nesting differs"));
                }
                d -= 1;
                if d == 0 {
                    return Ok(p + 1);
                }
            }
            _ => {}
        }
        p += 1;
    }
    Err(invalid("unterminated library container"))
}
fn ascii_key(raw: &[u8], expected: &[u8]) -> bool {
    let Some(raw) = raw.strip_prefix(b"\"").and_then(|b| b.strip_suffix(b"\"")) else {
        return false;
    };
    let (mut i, mut j) = (0, 0);
    while i < raw.len() {
        if j >= expected.len() {
            return false;
        }
        let byte = if raw[i] == b'\\' {
            let Some(hex) = raw.get(i + 2..i + 6) else {
                return false;
            };
            if raw.get(i + 1) != Some(&b'u') {
                return false;
            }
            let Some(code) = std::str::from_utf8(hex)
                .ok()
                .and_then(|s| u8::from_str_radix(s, 16).ok())
            else {
                return false;
            };
            i += 6;
            code
        } else {
            let byte = raw[i];
            i += 1;
            byte
        };
        if expected[j] != byte {
            return false;
        }
        j += 1;
    }
    j == expected.len()
}
impl<'a> Raw<'a> {
    pub(super) fn bytes(self) -> &'a [u8] {
        self.0
    }
    pub(super) fn new(b: &'a [u8]) -> Self {
        Self(b.trim_ascii())
    }
    pub(super) fn field(self, name: &str) -> Result<Option<Self>, ProjectCommandError> {
        if self.0.first() != Some(&b'{') {
            return Err(invalid("library SDK requires map record"));
        }
        let b = self.0;
        let mut i = space(b, 1);
        while b.get(i) != Some(&b'}') {
            let k = i;
            let ke = end(b, k)?;
            i = space(b, ke);
            if b.get(i) != Some(&b':') {
                return Err(invalid("expected library member colon"));
            }
            let v = space(b, i + 1);
            let ve = end(b, v)?;
            if ascii_key(&b[k..ke], name.as_bytes()) {
                return Ok(Some(Self(&b[v..ve])));
            }
            i = space(b, ve);
            if b.get(i) == Some(&b',') {
                i = space(b, i + 1);
            } else if b.get(i) != Some(&b'}') {
                return Err(invalid("unexpected library member separator"));
            }
        }
        Ok(None)
    }
    fn array(
        self,
        mut visit: impl FnMut(Self) -> Result<(), ProjectCommandError>,
    ) -> Result<u64, ProjectCommandError> {
        let b = self.0;
        if b.first() != Some(&b'[') {
            return Err(invalid("library SDK list missing"));
        }
        let mut i = space(b, 1);
        let mut count = 0;
        while b.get(i) != Some(&b']') {
            let e = end(b, i)?;
            visit(Self(&b[i..e]))?;
            count += 1;
            i = space(b, e);
            if b.get(i) == Some(&b',') {
                i = space(b, i + 1);
            } else if b.get(i) != Some(&b']') {
                return Err(invalid("unexpected SDK list separator"));
            }
        }
        Ok(count)
    }
    fn len(self, name: &str) -> Result<u64, ProjectCommandError> {
        self.field(name)?
            .map(|a| a.array(|_| Ok(())))
            .transpose()
            .map(|n| n.unwrap_or(0))
    }
    fn same(self, other: Self) -> bool {
        self.0 == other.0 || self.0.contains(&b'\\') || other.0.contains(&b'\\')
    }
    pub(super) fn may_be(self, value: &str) -> bool {
        self.0.contains(&b'\\')
            || self
                .0
                .strip_prefix(b"\"")
                .and_then(|s| s.strip_suffix(b"\""))
                == Some(value.as_bytes())
    }
}
#[derive(Default)]
pub(super) struct Inventory {
    pub functions: u64,
    pub ports: u64,
    pub types: u64,
    pub fields: u64,
    pub variants: u64,
    pub selected_title: u64,
    pub selected_id: u64,
    pub pin_labels: u64,
    pub maximum_pins: u64,
}
impl Inventory {
    pub(super) fn from(spec: Raw, reference: Raw) -> Result<Self, ProjectCommandError> {
        let name = reference
            .field("identity")?
            .ok_or_else(|| invalid("exact library identity missing"))?
            .field("function_id")?
            .ok_or_else(|| invalid("exact function identity missing"))?;
        let mut out = Self::default();
        out.functions = spec
            .field("functions")?
            .ok_or_else(|| invalid("library must declare functions"))?
            .array(|f| {
                let inputs = f.len("inputs")?;
                let params = f.len("parameters")?;
                let outputs = f.len("outputs")?;
                let errors = f.len("errors")?;
                let n = inputs + outputs + params + errors;
                out.ports += n;
                if f.field("id")?.is_some_and(|s| s.same(name)) {
                    let mut labels = 0u64;
                    for k in ["inputs", "outputs"] {
                        if let Some(ports) = f.field(k)? {
                            ports.array(|p| {
                                labels += p.field("name")?.map_or(0, |s| s.0.len() as u64);
                                Ok(())
                            })?;
                        }
                    }
                    let task = f.field("call_kind")?.is_some_and(|v| v.may_be("task"));
                    let write = f.field("effect")?.is_some_and(|v| v.may_be("write"));
                    let flow = if write || task { 2 } else { 0 };
                    let public = f.field("host_context")?.is_some_and(|s| !s.0.eq(b"null"));
                    let count = inputs + outputs + flow + u64::from(public);
                    // Propagate-mode errors/parameters do not create dynamic
                    // pins. Flow and optional public-context labels are short.
                    out.maximum_pins = out.maximum_pins.max(count);
                    out.pin_labels = out.pin_labels.max(labels + 32 * (flow + u64::from(public)));
                    out.selected_title = out
                        .selected_title
                        .max(f.field("name")?.map_or(0, |s| s.0.len() as u64));
                    out.selected_id = out
                        .selected_id
                        .max(f.field("id")?.map_or(0, |s| s.0.len() as u64));
                }
                Ok(())
            })?;
        if let Some(types) = spec.field("types")? {
            out.types = types.array(|ty| {
                if let Some(body) = ty.field("body")? {
                    out.fields += body.len("fields")?;
                    out.variants += body.len("variants")?;
                }
                Ok(())
            })?;
        }
        Ok(out)
    }
}
