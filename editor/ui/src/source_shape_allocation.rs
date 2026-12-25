//! serde_json 1.0.151 / serde_core 1.0.229 的SourceShape分配候选。
//! 这里只做无分配词法/深度统计，不接受JSON或领域语法；实际裁决仍是原serde Visitor。
use super::{invalid, overflow};
use cell_project::ProjectCommandError;
use std::mem::size_of;

// 与锁定serde_json build.rs的fast_arithmetic=64资格逐项一致。
pub(super) const PRECISE: bool = cfg!(any(
    target_pointer_width = "64",
    target_arch = "aarch64",
    target_arch = "loongarch64",
    target_arch = "mips64",
    target_arch = "powerpc64",
    target_arch = "riscv64",
    target_arch = "wasm32",
    target_arch = "x86_64"
));
const _: () = assert!(!std::mem::needs_drop::<serde_json::Number>());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Allocation {
    pub work: u64,
    pub bytes: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Tokens {
    pub string_bytes: u64,
    pub strings: u64,
    pub escaped_max: u64,
    pub numeric_max: u64,
    pub numeric_slow: bool,
    pub depth: u64,
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(overflow)
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(overflow)
}

/// 所有SourceShape Visitor真正解析的字段并集。其余literal key的值在每个
/// Visitor中均IgnoredAny/Option<IgnoredAny>，或Document先以固定unknown错误拒绝。
/// escaped key不作此推断；新增Visitor字段时必须同步审阅本并集和独立语料。
fn active_key(raw: &[u8]) -> bool {
    matches!(
        raw,
        b"nodes"
            | b"stylesheet"
            | b"public_slots"
            | b"plot_curves"
            | b"property_bindings"
            | b"content"
            | b"children"
            | b"attributes"
            | b"kind"
            | b"class"
    )
}
fn whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\r' | b'\n' | b'\t')
}
fn delimiter(byte: u8) -> bool {
    whitespace(byte) || matches!(byte, b'{' | b'}' | b'[' | b']' | b',' | b':' | b'"')
}
/// 调用前须支付全文work和固定错误分项。错误本身不携带作者字段或正文。
pub(super) fn scan(bytes: &[u8]) -> Result<Tokens, ProjectCommandError> {
    if bytes.len() > crate::layout_document::LayoutBudget::default().max_bytes {
        return Err(overflow());
    }
    let mut result = Tokens::default();
    let (mut cursor, mut depth) = (0usize, 0usize);
    let mut ignored_container = None;
    let mut ignored_colon = None;
    let mut ignore_value = false;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if whitespace(byte) {
            cursor += 1;
            continue;
        }
        if byte == b':' {
            ignore_value = ignored_colon == Some(cursor);
            ignored_colon = None;
            cursor += 1;
            continue;
        }
        let value_ignored = ignored_container.is_some() || std::mem::take(&mut ignore_value);
        match byte {
            b'"' => {
                let start = cursor + 1;
                cursor = start;
                let (mut escaped, mut had_escape) = (false, false);
                while cursor < bytes.len() {
                    let next = bytes[cursor];
                    if escaped {
                        escaped = false;
                    } else if next == b'\\' {
                        escaped = true;
                        had_escape = true;
                    } else if next == b'"' {
                        break;
                    }
                    cursor += 1;
                }
                if cursor == bytes.len() {
                    return Err(invalid("incomplete UI JSON shape"));
                }
                let raw = &bytes[start..cursor];
                if !value_ignored && !raw.is_empty() {
                    result.strings = add(result.strings, 1)?;
                    result.string_bytes = add(result.string_bytes, raw.len() as u64)?;
                    if had_escape {
                        result.escaped_max = result.escaped_max.max(raw.len() as u64);
                    }
                }
                cursor += 1;
                if !value_ignored {
                    let mut next = cursor;
                    while next < bytes.len() && whitespace(bytes[next]) {
                        next += 1;
                    }
                    if next < bytes.len() && bytes[next] == b':' && !had_escape && !active_key(raw)
                    {
                        ignored_colon = Some(next);
                    }
                }
            }
            b'{' | b'[' => {
                if value_ignored && ignored_container.is_none() {
                    ignored_container = Some(depth);
                }
                depth = depth.checked_add(1).ok_or_else(overflow)?;
                if depth > 128 {
                    return Err(overflow());
                }
                result.depth = result.depth.max(depth as u64);
                cursor += 1;
            }
            b'}' | b']' => {
                depth = depth.checked_sub(1).ok_or_else(overflow)?;
                if ignored_container == Some(depth) {
                    ignored_container = None;
                }
                cursor += 1;
            }
            b',' => {
                ignored_colon = None;
                cursor += 1;
            }
            _ => {
                let start = cursor;
                while cursor < bytes.len() && !delimiter(bytes[cursor]) {
                    cursor += 1;
                }
                let raw = &bytes[start..cursor];
                if !value_ignored && matches!(raw.first(), Some(b'-' | b'0'..=b'9')) {
                    result.numeric_max = result.numeric_max.max(raw.len() as u64);
                    let digits = raw.strip_prefix(b"-").unwrap_or(raw);
                    // <=19位均不溢出u64；负i64溢出仅as f64，不进入lexical Bigint。
                    let short_integer = !digits.is_empty()
                        && digits.len() <= 19
                        && digits.iter().all(u8::is_ascii_digit);
                    result.numeric_slow |= !short_integer;
                }
            }
        }
    }
    if depth != 0 {
        return Err(invalid("incomplete UI JSON shape"));
    }
    Ok(result)
}

/// bounded structural-string errors不再Debug作者正文。静态Expected/custom标签
/// 和有限numeric Display的主message<=256 bytes；line/column再留64 bytes。
/// 分别计primary String增长、boxedstr收缩重叠、ErrorImpl Box、adapter String、
/// CSS ProjectCommandError临时String，不用全文长度冒充这些实际固定对象。
pub(super) fn diagnostic_bytes() -> u64 {
    const MESSAGE: u64 = 256;
    let word = size_of::<usize>() as u64;
    let string = size_of::<String>() as u64;
    let primary = 2 * MESSAGE + string + 32;
    let boxed_message = MESSAGE + 32;
    let boxed_error = string + 3 * word + 32;
    let adapter_message = 2 * (MESSAGE + 64) + string + 32;
    primary + boxed_message + boxed_error + adapter_message + primary
}
impl Tokens {
    /// PRECISE平台才能消费这份新证明；其它平台保留旧全文预费与原opening upper。
    pub(super) fn allocation(self) -> Result<Allocation, ProjectCommandError> {
        // 每个非空候选最多一个String key/kind拷贝和一个CSS lowercase String。
        // from_slice未转义str借用；转义/长数字及IgnoredAny括号栈共用同一个scratch Vec。
        let strings = mul(add(self.string_bytes, mul(self.strings, 32)?)?, 2)?;
        let scratch_len = self.escaped_max.max(self.numeric_max).max(self.depth);
        // RawVec最终cap<2*logical+8；所有2倍growth累计cap<2*final。
        // 与Bigint一致按累计allocation收4*logical+16，不把最终cap误当全部分配。
        let scratch = add(
            add(mul(scratch_len, 4)?, 16)?,
            size_of::<Vec<u8>>() as u64 + 32,
        )?;
        let mut bytes = add(strings, scratch)?;
        let mut work = bytes;
        if self.numeric_slow {
            // 全probe无Visitor接受number为有用值；非Ignored number至多一次，随后Err。
            // 锁定float_roundtrip：MAX_DIGITS=769，slow mantissa_exp[-350,309]，
            // sci[-350,328]，scaled_exp[-1118,328]。pow5两分支均small multiply
            // (初始limbs+最高POW5表项<64)，最终<4739bits，至多75个u64 limb。
            // 两Bigint Vec各自20->40->80，所有增长分配数据2240 bytes；
            // 另计6次allocation slack和2个Vec头。锁定Rust 1.100.1 splice对
            // exact Repeat.take先move_tail/fill，剩余collect为空，不分配第三个Vec。
            let bigint_data = 2 * (20 + 40 + 80) * size_of::<u64>() as u64;
            let bigint_headers = 6 * 32 + 2 * size_of::<Vec<u64>>() as u64;
            bytes = add(bytes, bigint_data + bigint_headers)?;
            // mantissa每18digits一组，含末尾/截断哨兵最多44组小乘+加；
            // pow5每27一组最多42次。再留8遍Vec覆盖shift/normalize/compare/hi64，
            // 每遍按80limbs、4次读写收费，不把JSON全文8work冒充Bigint工作。
            let passes = 2 * (769 / 18 + 2) + (1118 / 27 + 1) + 8;
            let limb_work = mul(mul(passes * 80, size_of::<u64>() as u64)?, 4)?;
            work = add(work, limb_work)?;
        }
        Ok(Allocation { work, bytes })
    }
}
