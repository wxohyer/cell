use super::TimeValue;

/// 已校验时间格式的一段，保存格式标记及宽度或字面文本。
#[derive(Clone, Debug)]
pub(super) enum Part {
    Token(char, usize),
    Literal(String),
}
/// 有界时间格式的解析结果；显示与输入解析共用这些片段，不拥有当前时间值。
#[derive(Clone, Debug)]
pub(super) struct TimeFormat {
    pub parts: Vec<Part>,
}
impl TimeFormat {
    pub fn parse(format: &str) -> Result<Self, String> {
        if format.is_empty() || format.len() > 128 {
            return Err("时间格式必须包含 1..128 字节".into());
        }
        let mut chars = format.chars().peekable();
        let mut parts = Vec::new();
        let mut seen = [false; 4];
        let mut twelve = false;
        let mut period = false;
        while let Some(ch) = chars.next() {
            if ch == '[' || ch == '\'' {
                let end = if ch == '[' { ']' } else { '\'' };
                let mut literal = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == end {
                        closed = true;
                        break;
                    }
                    literal.push(next);
                }
                if !closed {
                    return Err("时间格式的 literal 未闭合".into());
                }
                if !literal.is_empty() {
                    parts.push(Part::Literal(literal));
                }
            } else if "Hhms aA".contains(ch) && ch != ' ' {
                let mut count = 1;
                while chars.peek() == Some(&ch) {
                    chars.next();
                    count += 1;
                }
                if count > if ch == 'a' || ch == 'A' { 1 } else { 2 } {
                    return Err("不支持的时间 token 长度".into());
                }
                let unit = match ch {
                    'H' | 'h' => 0,
                    'm' => 1,
                    's' => 2,
                    _ => 3,
                };
                if seen[unit] {
                    return Err("时间格式包含重复单位".into());
                }
                seen[unit] = true;
                twelve |= ch == 'h';
                period |= ch == 'a' || ch == 'A';
                parts.push(Part::Token(ch, count));
            } else if ch.is_ascii_alphabetic() || ch == ']' {
                return Err("格式 literal 必须使用 [文字] 或 '文字'".into());
            } else {
                parts.push(Part::Literal(ch.to_string()));
            }
        }
        if !seen[..3].iter().any(|v| *v) {
            return Err("时间格式至少包含时、分或秒".into());
        }
        if twelve != period {
            return Err("12 小时格式需要 h/hh 和 a/A 配对".into());
        }
        // 单数字格式标记的输出宽度可变（H 可为 1 或 13），因此边界必须明确；
        // 定宽 HHmmss 仍可逆解析。
        for pair in parts.windows(2) {
            if matches!(pair[0], Part::Token('H' | 'h' | 'm' | 's', 1))
                && (matches!(pair[1], Part::Token('H' | 'h' | 'm' | 's', _))
                    || matches!(&pair[1],Part::Literal(l) if l.as_bytes().first().is_some_and(u8::is_ascii_digit)))
            {
                return Err("相邻数字单位或数字 literal 前必须使用双字符固定宽 token".into());
            }
        }
        Ok(Self { parts })
    }
    pub fn has(&self, unit: char) -> bool {
        self.parts
            .iter()
            .any(|p| matches!(p,Part::Token(ch,_) if *ch==unit))
    }
    pub fn twelve(&self) -> bool {
        self.has('h')
    }
    pub fn format(&self, value: TimeValue) -> String {
        let mut result = String::new();
        for part in &self.parts {
            match part {
                Part::Literal(l) => result.push_str(l),
                Part::Token(ch, n) => {
                    if *ch == 'a' || *ch == 'A' {
                        result.push_str(match (*ch, value.hour >= 12) {
                            ('a', false) => "am",
                            ('a', true) => "pm",
                            (_, false) => "AM",
                            (_, true) => "PM",
                        });
                    } else {
                        let number = match ch {
                            'H' => value.hour,
                            'h' => {
                                if value.hour.is_multiple_of(12) {
                                    12
                                } else {
                                    value.hour % 12
                                }
                            }
                            'm' => value.minute,
                            _ => value.second,
                        };
                        if *n == 2 {
                            result.push_str(&format!("{number:02}"));
                        } else {
                            result.push_str(&number.to_string());
                        }
                    }
                }
            }
        }
        result
    }
    pub fn parse_value(&self, text: &str, base: TimeValue) -> Option<TimeValue> {
        if text.len() > 256 {
            return None;
        }
        let bytes = text.as_bytes();
        let mut cursor = 0;
        let mut value = base;
        let mut period = None;
        for part in &self.parts {
            match part {
                Part::Literal(l) => {
                    if !text.get(cursor..)?.starts_with(l) {
                        return None;
                    }
                    cursor += l.len();
                }
                Part::Token(ch, width) => {
                    if *ch == 'a' || *ch == 'A' {
                        let s = text.get(cursor..cursor + 2)?;
                        period = Some(if s.eq_ignore_ascii_case("am") {
                            false
                        } else if s.eq_ignore_ascii_case("pm") {
                            true
                        } else {
                            return None;
                        });
                        cursor += 2;
                    } else {
                        let start = cursor;
                        let fixed = *width == 2;
                        while cursor < bytes.len()
                            && bytes[cursor].is_ascii_digit()
                            && cursor - start < 2
                        {
                            cursor += 1;
                        }
                        if cursor == start || (fixed && cursor - start != 2) {
                            return None;
                        }
                        let n = text.get(start..cursor)?.parse::<u8>().ok()?;
                        match ch {
                            'H' => {
                                if n >= 24 {
                                    return None;
                                }
                                value.hour = n;
                            }
                            'h' => {
                                if !(1..=12).contains(&n) {
                                    return None;
                                }
                                value.hour = n % 12;
                            }
                            'm' => {
                                if n >= 60 {
                                    return None;
                                }
                                value.minute = n;
                            }
                            _ => {
                                if n >= 60 {
                                    return None;
                                }
                                value.second = n;
                            }
                        }
                    }
                }
            }
        }
        if cursor != bytes.len() {
            return None;
        }
        if let Some(pm) = period {
            value.hour += if pm { 12 } else { 0 };
        }
        Some(value)
    }
}
