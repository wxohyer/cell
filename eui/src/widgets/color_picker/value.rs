use math::Color32;

/// CSS 线性渐变的有界色标，位置限定在 0..1 闭区间。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorStop {
    pub position: f32,
    pub color: Color32,
}
impl ColorStop {
    /// 保存给定色标位置与颜色；本构造不校验，值接纳入口负责检查有限值与 0..1 范围。
    pub fn new(position: f32, color: Color32) -> Self {
        Self { position, color }
    }
}
/// 表示纯色或带角度和有界色标的线性渐变值。
#[derive(Clone, Debug, PartialEq)]
pub enum ColorPickerValue {
    Single(Color32),
    Gradient { angle: f32, stops: Vec<ColorStop> },
}
impl ColorPickerValue {
    /// 解析受支持的纯色或线性渐变；空串与 none 表示清空，非法输入返回错误。
    pub fn parse_css(text: &str) -> Result<Option<Self>, String> {
        parse_css(text)
    }
    /// 以可回读的 CSS 表示输出纯色或线性渐变。
    pub fn to_css(&self) -> String {
        match self {
            Self::Single(c) => hex(*c),
            Self::Gradient { angle, stops } => format!(
                "linear-gradient({}deg, {})",
                number(*angle),
                stops
                    .iter()
                    .map(|s| format!("{} {}%", hex(s.color), percent_string(s.position)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
    /// 检查渐变角度、色标数量及位置的有界有效性。
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Single(_) => true,
            Self::Gradient { angle, stops } => {
                angle.is_finite()
                    && (2..=16).contains(&stops.len())
                    && stops
                        .iter()
                        .all(|s| s.position.is_finite() && (0.0..=1.0).contains(&s.position))
                    && stops.windows(2).all(|p| p[0].position <= p[1].position)
            }
        }
    }
}
pub(super) fn number(v: f32) -> String {
    v.to_string()
}
fn percent_string(position: f32) -> String {
    // 从最短十进制表示扩展精度，而非直接扩展二进制 f32，
    // 使 0.26 色标写成 26%，同时保留可回读精度。
    let decimal = position
        .to_string()
        .parse::<f64>()
        .unwrap_or(f64::from(position));
    let text = (decimal * 100.).to_string();
    if text
        .parse::<f64>()
        .is_ok_and(|value| (value / 100.) as f32 == position)
    {
        text
    } else {
        (f64::from(position) * 100.).to_string()
    }
}
pub(super) fn hex(c: Color32) -> String {
    let [r, g, b, a] = c.to_rgba();
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}
fn fail() -> String {
    "expected #RGB[A], #RRGGBB[AA], rgb[a](...), hsb[a](...), or a bounded linear-gradient(angledeg, color position%, ...)".into()
}
fn split_top(text: &str) -> Result<Vec<&str>, String> {
    let mut depth = 0;
    let mut start = 0;
    let mut out = Vec::new();
    for (i, c) in text.char_indices() {
        match c {
            '(' => {
                depth += 1;
                if depth > 2 {
                    return Err(fail());
                }
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err(fail());
                }
            }
            ',' if depth == 0 => {
                out.push(text[start..i].trim());
                start = i + 1
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(fail());
    }
    out.push(text[start..].trim());
    Ok(out)
}
fn parse_css(text: &str) -> Result<Option<ColorPickerValue>, String> {
    if text.len() > 4096 {
        return Err("color value exceeds 4096 bytes".into());
    }
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if let Some(body) = text
        .strip_prefix("linear-gradient(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts = split_top(body)?;
        if !(3..=17).contains(&parts.len()) {
            return Err("gradient needs 2..16 stops".into());
        }
        let angle = parts[0]
            .strip_suffix("deg")
            .ok_or_else(fail)?
            .trim()
            .parse::<f32>()
            .map_err(|_| fail())?;
        if !angle.is_finite() {
            return Err(fail());
        }
        let mut stops = Vec::new();
        for part in &parts[1..] {
            let (color, position) = part.rsplit_once(char::is_whitespace).ok_or_else(fail)?;
            let position = position
                .strip_suffix('%')
                .ok_or_else(fail)?
                .trim()
                .parse::<f64>()
                .map_err(|_| fail())?
                / 100.;
            if !position.is_finite() || !(0.0..=1.0).contains(&position) {
                return Err(fail());
            }
            let position = position as f32;
            stops.push(ColorStop {
                position,
                color: parse_color(color.trim())?,
            })
        }
        let value = ColorPickerValue::Gradient { angle, stops };
        if !value.is_valid() {
            return Err("gradient stops must be sorted and in 0..100%".into());
        }
        return Ok(Some(value));
    }
    Ok(Some(ColorPickerValue::Single(parse_color(text)?)))
}
pub(super) fn parse_color(text: &str) -> Result<Color32, String> {
    let text = text.trim();
    if let Some(digits) = text.strip_prefix('#') {
        if !digits.is_ascii() {
            return Err(fail());
        }
        let expand = |s: &str| u8::from_str_radix(s, 16).map_err(|_| fail());
        let bytes = match digits.len() {
            3 | 4 => {
                let mut b = [255; 4];
                for (i, c) in digits.as_bytes().iter().enumerate() {
                    let d =
                        expand(std::str::from_utf8(std::slice::from_ref(c)).map_err(|_| fail())?)?;
                    b[i] = d * 17;
                }
                b
            }
            6 | 8 => {
                let mut b = [255; 4];
                for (i, chunk) in digits.as_bytes().chunks(2).enumerate() {
                    b[i] = expand(std::str::from_utf8(chunk).map_err(|_| fail())?)?;
                }
                b
            }
            _ => return Err(fail()),
        };
        return Ok(Color32::from_rgba_unmultiplied(
            bytes[0], bytes[1], bytes[2], bytes[3],
        ));
    }
    if text.eq_ignore_ascii_case("transparent") {
        return Ok(Color32::transparent());
    }
    let (open, body) = text.split_once('(').ok_or_else(fail)?;
    let body = body.strip_suffix(')').ok_or_else(fail)?;
    let parts: Vec<_> = body.split(',').map(str::trim).collect();
    let alpha = |s: &str| -> Result<f32, String> {
        let v = if let Some(p) = s.strip_suffix('%') {
            p.parse::<f32>().map_err(|_| fail())? / 100.
        } else {
            s.parse::<f32>().map_err(|_| fail())?
        };
        if v.is_finite() && (0.0..=1.0).contains(&v) {
            Ok(v)
        } else {
            Err(fail())
        }
    };
    let a = if parts.len() == 4 {
        alpha(parts[3])?
    } else {
        1.
    };
    let rgba = matches!(open, "rgba" | "hsba");
    if parts.len() != if rgba { 4 } else { 3 } {
        return Err(fail());
    }
    match open {
        "rgb" | "rgba" => {
            let mut b = [0; 3];
            for (i, p) in parts[..3].iter().enumerate() {
                let v = if let Some(p) = p.strip_suffix('%') {
                    p.parse::<f32>().map_err(|_| fail())? * 2.55
                } else {
                    p.parse::<f32>().map_err(|_| fail())?
                };
                if !v.is_finite() || !(0.0..=255.0).contains(&v) {
                    return Err(fail());
                }
                b[i] = v.round() as u8
            }
            Ok(Color32::from_rgba_unmultiplied(
                b[0],
                b[1],
                b[2],
                (a * 255.).round() as u8,
            ))
        }
        "hsb" | "hsba" => {
            let h = parts[0].parse::<f32>().map_err(|_| fail())?;
            let s = alpha(parts[1])?;
            let b = alpha(parts[2])?;
            if !h.is_finite() || !(0.0..=360.0).contains(&h) {
                return Err(fail());
            }
            Ok(super::hsva_to_color32(h / 360., s, b, a))
        }
        _ => Err(fail()),
    }
}
