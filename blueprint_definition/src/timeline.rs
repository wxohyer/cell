//! UE 风格时间轴定义：支持多轨道（Float / Vector / Color / Event）、关键帧插值与受控序列化。
use crate::{DefinitionError, PinDirection, PinType, SignatureShape};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write;

/// 默认时间轴（v2 紧凑文本格式）：5 秒时长，含一条默认浮点轨 `NewTrack_0`。
pub const DEFAULT_TIMELINE: &str = "v2;5;0,0,0,0|F:track_0:NewTrack_0:0,0,L;5,1,L";

pub const MAX_TIMELINE_KEYS: usize = 64;
pub const MAX_TIMELINE_TRACKS: usize = 16;
const MAX_TEXT_BYTES: usize = 32_768;
const MAX_DURATION: f64 = 1_000_000.0;
const MAX_ABS_VALUE: f64 = 1_000_000_000_000.0;
const MAX_TRACK_ID_BYTES: usize = 64;
const MAX_TRACK_NAME_BYTES: usize = 128;

/// 保留的固定引脚 ID，轨道 ID 不得与之冲突。
const RESERVED_TIMELINE_PIN_IDS: &[&str] = &[
    "play",
    "play_from_start",
    "stop",
    "reverse",
    "reverse_from_end",
    "set_new_time",
    "new_time",
    "update",
    "finished",
    "direction",
    "exec",
    "then",
    "completed",
];

/// 关键帧插值模式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineInterpMode {
    #[default]
    Linear,
    Cubic,
    Constant,
}

impl TimelineInterpMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "线性",
            Self::Cubic => "平滑",
            Self::Constant => "阶梯",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Linear => Self::Cubic,
            Self::Cubic => Self::Constant,
            Self::Constant => Self::Linear,
        }
    }
}

/// 标量曲线关键帧（用于 Float / Vector 分量 / Color 分量）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineFloatKey {
    pub time: f64,
    pub value: f64,
    #[serde(default)]
    pub interp: TimelineInterpMode,
}

impl TimelineFloatKey {
    pub const fn linear(time: f64, value: f64) -> Self {
        Self {
            time,
            value,
            interp: TimelineInterpMode::Linear,
        }
    }
}

/// 事件轨道关键帧：播放头经过该时间点时触发对应事件执行引脚。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineEventKey {
    pub time: f64,
}

/// 时间轴轨道类型与关键帧数据。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TimelineTrackKind {
    Float {
        #[serde(default)]
        keys: Vec<TimelineFloatKey>,
    },
    Vector {
        #[serde(default)]
        x: Vec<TimelineFloatKey>,
        #[serde(default)]
        y: Vec<TimelineFloatKey>,
        #[serde(default)]
        z: Vec<TimelineFloatKey>,
    },
    Color {
        #[serde(default)]
        r: Vec<TimelineFloatKey>,
        #[serde(default)]
        g: Vec<TimelineFloatKey>,
        #[serde(default)]
        b: Vec<TimelineFloatKey>,
        #[serde(default)]
        a: Vec<TimelineFloatKey>,
    },
    Event {
        #[serde(default)]
        keys: Vec<TimelineEventKey>,
    },
}

impl TimelineTrackKind {
    pub const fn pin_type(&self) -> PinType {
        match self {
            Self::Float { .. } => PinType::Number,
            Self::Vector { .. } => PinType::Vector,
            Self::Color { .. } => PinType::Color,
            Self::Event { .. } => PinType::Flow,
        }
    }

    pub const fn type_label(&self) -> &'static str {
        match self {
            Self::Float { .. } => "浮点",
            Self::Vector { .. } => "向量",
            Self::Color { .. } => "颜色",
            Self::Event { .. } => "事件",
        }
    }

    pub fn max_key_time(&self) -> Option<f64> {
        let mut best: Option<f64> = None;
        let mut consider = |t: f64| {
            best = Some(best.map_or(t, |cur| cur.max(t)));
        };
        match self {
            Self::Float { keys } => {
                if let Some(last) = keys.last() {
                    consider(last.time);
                }
            }
            Self::Vector { x, y, z } => {
                for curve in [x, y, z] {
                    if let Some(last) = curve.last() {
                        consider(last.time);
                    }
                }
            }
            Self::Color { r, g, b, a } => {
                for curve in [r, g, b, a] {
                    if let Some(last) = curve.last() {
                        consider(last.time);
                    }
                }
            }
            Self::Event { keys } => {
                if let Some(last) = keys.last() {
                    consider(last.time);
                }
            }
        }
        best
    }
}

/// 单条时间轴轨道定义。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineTrack {
    /// 稳定引脚 ID（重命名轨道时不破坏已有连线）。
    pub id: String,
    /// 显示名称（也是输出引脚标签）。
    pub name: String,
    #[serde(flatten)]
    pub kind: TimelineTrackKind,
}

impl TimelineTrack {
    pub fn new_float(id: impl Into<String>, name: impl Into<String>, length: f64) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Float {
                keys: vec![
                    TimelineFloatKey::linear(0.0, 0.0),
                    TimelineFloatKey::linear(length, 1.0),
                ],
            },
        }
    }

    pub fn new_vector(id: impl Into<String>, name: impl Into<String>, length: f64) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Vector {
                x: vec![
                    TimelineFloatKey::linear(0.0, 0.0),
                    TimelineFloatKey::linear(length, 1.0),
                ],
                y: vec![TimelineFloatKey::linear(0.0, 0.0)],
                z: vec![TimelineFloatKey::linear(0.0, 0.0)],
            },
        }
    }

    pub fn new_color(id: impl Into<String>, name: impl Into<String>, length: f64) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Color {
                r: vec![
                    TimelineFloatKey::linear(0.0, 1.0),
                    TimelineFloatKey::linear(length, 0.2),
                ],
                g: vec![
                    TimelineFloatKey::linear(0.0, 1.0),
                    TimelineFloatKey::linear(length, 0.6),
                ],
                b: vec![
                    TimelineFloatKey::linear(0.0, 1.0),
                    TimelineFloatKey::linear(length, 1.0),
                ],
                a: vec![TimelineFloatKey::linear(0.0, 1.0)],
            },
        }
    }

    pub fn new_event(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Event { keys: Vec::new() },
        }
    }

    pub fn sample_float(&self, seconds: f64) -> Option<f64> {
        let TimelineTrackKind::Float { keys } = &self.kind else {
            return None;
        };
        Some(sample_float_keys(keys, seconds))
    }

    pub fn sample_vector(&self, seconds: f64) -> Option<[f64; 3]> {
        let TimelineTrackKind::Vector { x, y, z } = &self.kind else {
            return None;
        };
        Some([
            sample_float_keys(x, seconds),
            sample_float_keys(y, seconds),
            sample_float_keys(z, seconds),
        ])
    }

    pub fn sample_color(&self, seconds: f64) -> Option<[f32; 4]> {
        let TimelineTrackKind::Color { r, g, b, a } = &self.kind else {
            return None;
        };
        Some([
            sample_float_keys(r, seconds).clamp(0.0, 1.0) as f32,
            sample_float_keys(g, seconds).clamp(0.0, 1.0) as f32,
            sample_float_keys(b, seconds).clamp(0.0, 1.0) as f32,
            sample_float_keys(a, seconds).clamp(0.0, 1.0) as f32,
        ])
    }
}

/// 完整的 UE 风格 Timeline 定义，作为节点属性存储与编译依据。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineDefinition {
    pub length: f64,
    #[serde(default)]
    pub use_last_keyframe: bool,
    #[serde(default)]
    pub auto_play: bool,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub ignore_time_dilation: bool,
    #[serde(default)]
    pub tracks: Vec<TimelineTrack>,
}

impl Default for TimelineDefinition {
    fn default() -> Self {
        Self::parse(DEFAULT_TIMELINE).expect("默认 Timeline 必须合法")
    }
}

impl TimelineDefinition {
    /// 校验时间轴配置、轨道与关键帧的合法性与预算上限。
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0 < self.length && self.length <= MAX_DURATION) || !self.length.is_finite() {
            return Err("时长必须大于 0 且不超过 1000000 秒".into());
        }
        if self.tracks.len() > MAX_TIMELINE_TRACKS {
            return Err(format!("轨道数量不能超过 {MAX_TIMELINE_TRACKS}"));
        }
        let mut ids = BTreeSet::new();
        for track in &self.tracks {
            if track.id.is_empty()
                || track.id.len() > MAX_TRACK_ID_BYTES
                || !track
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || RESERVED_TIMELINE_PIN_IDS.contains(&track.id.as_str())
            {
                return Err(format!("无效的轨道 ID：{}", track.id));
            }
            if !ids.insert(track.id.as_str()) {
                return Err(format!("轨道 ID 重复：{}", track.id));
            }
            let trimmed_name = track.name.trim();
            if trimmed_name.is_empty() || track.name.len() > MAX_TRACK_NAME_BYTES {
                return Err("轨道名称不能为空且不能超过 128 字节".into());
            }
            match &track.kind {
                TimelineTrackKind::Float { keys } => validate_float_keys(keys)?,
                TimelineTrackKind::Vector { x, y, z } => {
                    validate_float_keys(x)?;
                    validate_float_keys(y)?;
                    validate_float_keys(z)?;
                }
                TimelineTrackKind::Color { r, g, b, a } => {
                    validate_float_keys(r)?;
                    validate_float_keys(g)?;
                    validate_float_keys(b)?;
                    validate_float_keys(a)?;
                }
                TimelineTrackKind::Event { keys } => validate_event_keys(keys)?,
            }
        }
        Ok(())
    }

    /// 解析 `v2;...` 或兼容旧版 `v1;duration;clamp|loop;t:v;...` 格式。
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_TEXT_BYTES {
            return Err("Timeline 数据超过长度上限".into());
        }
        let trimmed = text.trim();
        if let Some(body) = trimmed.strip_prefix("v2;") {
            let mut sections = body.split('|');
            let header = sections.next().ok_or("缺少 Timeline 头信息")?;
            let mut header_parts = header.split(';');
            let length = header_parts
                .next()
                .ok_or("缺少时长")?
                .trim()
                .parse::<f64>()
                .map_err(|_| "时长必须为有效数值")?;
            let flags_str = header_parts.next().ok_or("缺少标志位")?;
            let mut flags = flags_str.split(',');
            let parse_flag = |part: Option<&str>| -> Result<bool, String> {
                match part.map(str::trim) {
                    Some("1") => Ok(true),
                    Some("0") => Ok(false),
                    _ => Err("Timeline 标志位必须为 0 或 1".into()),
                }
            };
            let use_last_keyframe = parse_flag(flags.next())?;
            let auto_play = parse_flag(flags.next())?;
            let looping = parse_flag(flags.next())?;
            let ignore_time_dilation = parse_flag(flags.next())?;
            let mut tracks = Vec::new();
            for section in sections {
                if section.is_empty() {
                    continue;
                }
                let mut parts = section.splitn(4, ':');
                let tag = parts.next().ok_or("缺少轨道类型")?;
                let id = parts.next().ok_or("缺少轨道 ID")?.to_owned();
                let name = unescape_name(parts.next().ok_or("缺少轨道名称")?)?;
                let payload = parts.next().unwrap_or("");
                let kind = match tag {
                    "F" => TimelineTrackKind::Float {
                        keys: parse_float_keys(payload)?,
                    },
                    "V" => {
                        let mut curves = payload.split('/');
                        let x = parse_float_keys(curves.next().unwrap_or(""))?;
                        let y = parse_float_keys(curves.next().unwrap_or(""))?;
                        let z = parse_float_keys(curves.next().unwrap_or(""))?;
                        TimelineTrackKind::Vector { x, y, z }
                    }
                    "C" => {
                        let mut curves = payload.split('/');
                        let r = parse_float_keys(curves.next().unwrap_or(""))?;
                        let g = parse_float_keys(curves.next().unwrap_or(""))?;
                        let b = parse_float_keys(curves.next().unwrap_or(""))?;
                        let a = parse_float_keys(curves.next().unwrap_or(""))?;
                        TimelineTrackKind::Color { r, g, b, a }
                    }
                    "E" => TimelineTrackKind::Event {
                        keys: parse_event_keys(payload)?,
                    },
                    _ => return Err(format!("未知的轨道类型：{tag}")),
                };
                tracks.push(TimelineTrack { id, name, kind });
            }
            let def = Self {
                length,
                use_last_keyframe,
                auto_play,
                looping,
                ignore_time_dilation,
                tracks,
            };
            def.validate()?;
            return Ok(def);
        }
        if trimmed.starts_with("v1;") {
            let legacy = TimelineCurve::parse(trimmed).map_err(str::to_owned)?;
            let keys = legacy
                .keys()
                .iter()
                .map(|k| TimelineFloatKey::linear(k.time, k.value))
                .collect();
            let def = Self {
                length: legacy.duration(),
                use_last_keyframe: false,
                auto_play: false,
                looping: legacy.looping(),
                ignore_time_dilation: false,
                tracks: vec![TimelineTrack {
                    id: "track_0".into(),
                    name: "NewTrack_0".into(),
                    kind: TimelineTrackKind::Float { keys },
                }],
            };
            def.validate()?;
            return Ok(def);
        }
        Err("不支持的 Timeline 格式（需要 v2;... 或 v1;...）".into())
    }

    /// 序列化为紧凑的 `v2;...` 字符串。
    pub fn encode(&self) -> String {
        let mut out = format!(
            "v2;{};{},{},{},{}",
            self.length,
            u8::from(self.use_last_keyframe),
            u8::from(self.auto_play),
            u8::from(self.looping),
            u8::from(self.ignore_time_dilation),
        );
        for track in &self.tracks {
            out.push('|');
            let escaped = escape_name(&track.name);
            match &track.kind {
                TimelineTrackKind::Float { keys } => {
                    write!(out, "F:{}:{escaped}:", track.id).unwrap();
                    encode_float_keys(&mut out, keys);
                }
                TimelineTrackKind::Vector { x, y, z } => {
                    write!(out, "V:{}:{escaped}:", track.id).unwrap();
                    encode_float_keys(&mut out, x);
                    out.push('/');
                    encode_float_keys(&mut out, y);
                    out.push('/');
                    encode_float_keys(&mut out, z);
                }
                TimelineTrackKind::Color { r, g, b, a } => {
                    write!(out, "C:{}:{escaped}:", track.id).unwrap();
                    encode_float_keys(&mut out, r);
                    out.push('/');
                    encode_float_keys(&mut out, g);
                    out.push('/');
                    encode_float_keys(&mut out, b);
                    out.push('/');
                    encode_float_keys(&mut out, a);
                }
                TimelineTrackKind::Event { keys } => {
                    write!(out, "E:{}:{escaped}:", track.id).unwrap();
                    encode_event_keys(&mut out, keys);
                }
            }
        }
        out
    }

    /// 实际生效的播放总时长：开启 `use_last_keyframe` 时取所有轨道最晚关键帧时间。
    pub fn effective_length(&self) -> f64 {
        if !self.use_last_keyframe {
            return self.length;
        }
        self.tracks
            .iter()
            .filter_map(|track| track.kind.max_key_time())
            .fold(0.0_f64, f64::max)
            .min(self.length)
            .max(0.0)
    }

    /// 生成下一个不重复的轨道 ID 与显示名。
    pub fn next_track_identity(&self, prefix: &str) -> (String, String) {
        let mut index = self.tracks.len();
        loop {
            let id = format!("track_{index}");
            let name = format!("{prefix}_{index}");
            if !self.tracks.iter().any(|t| t.id == id || t.name == name) {
                return (id, name);
            }
            index += 1;
        }
    }

    pub fn has_event_track(&self, pin: &str) -> bool {
        self.tracks
            .iter()
            .any(|t| t.id == pin && matches!(t.kind, TimelineTrackKind::Event { .. }))
    }

    /// 返回区间内被播放头跨越的事件轨道 ID 列表（按触发时间顺序排列）。
    pub fn crossed_events(
        &self,
        from_time: f64,
        to_time: f64,
        forward: bool,
        include_start: bool,
    ) -> Vec<String> {
        let mut hits: Vec<(f64, usize, &str)> = Vec::new();
        for (track_idx, track) in self.tracks.iter().enumerate() {
            let TimelineTrackKind::Event { keys } = &track.kind else {
                continue;
            };
            for key in keys {
                let crossed = if forward {
                    if include_start {
                        key.time >= from_time && key.time <= to_time
                    } else {
                        key.time > from_time && key.time <= to_time
                    }
                } else if include_start {
                    key.time <= from_time && key.time >= to_time
                } else {
                    key.time < from_time && key.time >= to_time
                };
                if crossed {
                    hits.push((key.time, track_idx, track.id.as_str()));
                }
            }
        }
        if forward {
            hits.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        } else {
            hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        hits.into_iter().map(|(_, _, id)| id.to_owned()).collect()
    }
}

fn escape_name(name: &str) -> String {
    let mut utf8 = String::with_capacity(name.len());
    for ch in name.chars() {
        match ch {
            '%' | '|' | ':' | ';' | '/' | ',' => {
                write!(utf8, "%{:02X}", ch as u8).unwrap();
            }
            _ => utf8.push(ch),
        }
    }
    utf8
}

fn unescape_name(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("轨道名称转义不完整".into());
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| "轨道名称转义无效")?;
            let value = u8::from_str_radix(hex, 16).map_err(|_| "轨道名称转义无效")?;
            out.push(value);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "轨道名称不是有效的 UTF-8".into())
}

fn parse_float_keys(payload: &str) -> Result<Vec<TimelineFloatKey>, String> {
    if payload.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    for item in payload.split(';') {
        if item.is_empty() {
            continue;
        }
        let mut parts = item.split(',');
        let time = parts
            .next()
            .ok_or("关键帧缺少时间")?
            .trim()
            .parse::<f64>()
            .map_err(|_| "关键帧时间无效")?;
        let value = parts
            .next()
            .ok_or("关键帧缺少值")?
            .trim()
            .parse::<f64>()
            .map_err(|_| "关键帧值无效")?;
        let interp = match parts.next().map(str::trim) {
            None | Some("") | Some("L") => TimelineInterpMode::Linear,
            Some("C") => TimelineInterpMode::Cubic,
            Some("S") => TimelineInterpMode::Constant,
            _ => return Err("未知的关键帧插值模式".into()),
        };
        keys.push(TimelineFloatKey { time, value, interp });
    }
    Ok(keys)
}

fn encode_float_keys(out: &mut String, keys: &[TimelineFloatKey]) {
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        let mode = match key.interp {
            TimelineInterpMode::Linear => 'L',
            TimelineInterpMode::Cubic => 'C',
            TimelineInterpMode::Constant => 'S',
        };
        write!(out, "{},{},{}", key.time, key.value, mode).unwrap();
    }
}

fn parse_event_keys(payload: &str) -> Result<Vec<TimelineEventKey>, String> {
    if payload.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    for item in payload.split(';') {
        if item.is_empty() {
            continue;
        }
        let time = item
            .trim()
            .parse::<f64>()
            .map_err(|_| "事件关键帧时间无效")?;
        keys.push(TimelineEventKey { time });
    }
    Ok(keys)
}

fn encode_event_keys(out: &mut String, keys: &[TimelineEventKey]) {
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        write!(out, "{}", key.time).unwrap();
    }
}

fn validate_float_keys(keys: &[TimelineFloatKey]) -> Result<(), String> {
    if keys.len() > MAX_TIMELINE_KEYS {
        return Err(format!("单条曲线关键帧不能超过 {MAX_TIMELINE_KEYS} 个"));
    }
    for key in keys {
        if !(0.0..=MAX_DURATION).contains(&key.time)
            || !key.time.is_finite()
            || !(-MAX_ABS_VALUE..=MAX_ABS_VALUE).contains(&key.value)
            || !key.value.is_finite()
        {
            return Err("关键帧时间须非负有限，值须为有限数".into());
        }
    }
    if keys.windows(2).any(|pair| pair[0].time >= pair[1].time) {
        return Err("关键帧时间须严格递增".into());
    }
    Ok(())
}

fn validate_event_keys(keys: &[TimelineEventKey]) -> Result<(), String> {
    if keys.len() > MAX_TIMELINE_KEYS {
        return Err(format!("事件轨关键帧不能超过 {MAX_TIMELINE_KEYS} 个"));
    }
    for key in keys {
        if !(0.0..=MAX_DURATION).contains(&key.time) || !key.time.is_finite() {
            return Err("事件关键帧时间须非负有限".into());
        }
    }
    if keys.windows(2).any(|pair| pair[0].time >= pair[1].time) {
        return Err("事件关键帧时间须严格递增".into());
    }
    Ok(())
}

/// 对有序关键帧列表进行插值采样（支持 Linear / Cubic / Constant）。
pub fn sample_float_keys(keys: &[TimelineFloatKey], seconds: f64) -> f64 {
    if keys.is_empty() || !seconds.is_finite() {
        return 0.0;
    }
    let index = keys.partition_point(|key| key.time <= seconds);
    if index == 0 {
        return keys[0].value;
    }
    let before = keys[index - 1];
    let Some(after) = keys.get(index) else {
        return before.value;
    };
    let span = after.time - before.time;
    if span <= 0.0 {
        return before.value;
    }
    let alpha = ((seconds - before.time) / span).clamp(0.0, 1.0);
    match before.interp {
        TimelineInterpMode::Constant => before.value,
        TimelineInterpMode::Linear => before.value + (after.value - before.value) * alpha,
        TimelineInterpMode::Cubic => {
            // Catmull-Rom / 零端斜率 Hermite 平滑插值，与 UE Auto 曲线视觉接近且无过冲失控。
            let m0 = if index >= 2 {
                let prev = keys[index - 2];
                let dt = after.time - prev.time;
                if dt > 0.0 {
                    (after.value - prev.value) / dt
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let m1 = if let Some(next) = keys.get(index + 1) {
                let dt = next.time - before.time;
                if dt > 0.0 {
                    (next.value - before.value) / dt
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let t = alpha;
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            h00 * before.value + h10 * span * m0 + h01 * after.value + h11 * span * m1
        }
    }
}

/// 零分配预检：计算 Timeline 节点动态签名的上界形状，供 `SignatureRecipe::shape_upper` 使用。
pub fn timeline_shape_upper(source: &str) -> Result<SignatureShape, DefinitionError> {
    if source.len() > MAX_TEXT_BYTES {
        return Err(DefinitionError::Budget);
    }
    let fixed_pins: &[(PinDirection, &str, &str)] = &[
        (PinDirection::Input, "play", "Play"),
        (PinDirection::Input, "play_from_start", "Play from Start"),
        (PinDirection::Input, "stop", "Stop"),
        (PinDirection::Input, "reverse", "Reverse"),
        (PinDirection::Input, "reverse_from_end", "Reverse from End"),
        (PinDirection::Input, "set_new_time", "Set New Time"),
        (PinDirection::Input, "new_time", "New Time"),
        (PinDirection::Output, "update", "Update"),
        (PinDirection::Output, "finished", "Finished"),
        (PinDirection::Output, "direction", "Direction"),
    ];
    let mut shape = SignatureShape::default();
    for (dir, id, label) in fixed_pins {
        shape.pins += 1;
        if *dir == PinDirection::Input {
            shape.inputs += 1;
        } else {
            shape.outputs += 1;
        }
        shape.id_bytes += id.len() as u64;
        shape.label_bytes += label.len() as u64;
        shape.generated_work += 1;
    }
    let track_count = MAX_TIMELINE_TRACKS as u64;
    shape.pins += track_count;
    shape.outputs += track_count;
    shape.id_bytes += track_count * MAX_TRACK_ID_BYTES as u64;
    shape.label_bytes += track_count * MAX_TRACK_NAME_BYTES as u64;
    shape.generated_work += track_count + source.len() as u64;
    Ok(shape)
}

// ============================================================================
// 旧版 v1 单曲线结构（保留用于旧数据解析与兼容测试）
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineKey {
    pub time: f64,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineCurve {
    duration: f64,
    looping: bool,
    keys: Box<[TimelineKey]>,
}

impl TimelineCurve {
    pub fn new(
        duration: f64,
        looping: bool,
        keys: Vec<TimelineKey>,
    ) -> Result<Self, &'static str> {
        if !(0.0 < duration && duration <= MAX_DURATION) {
            return Err("时长必须大于 0 且不超过 1000000 秒");
        }
        if keys.is_empty() || keys.len() > MAX_TIMELINE_KEYS {
            return Err("关键帧数量必须在 1 到 64 之间");
        }
        if keys.iter().any(|key| {
            !(0.0..=duration).contains(&key.time)
                || !(-MAX_ABS_VALUE..=MAX_ABS_VALUE).contains(&key.value)
        }) || keys.windows(2).any(|pair| pair[0].time >= pair[1].time)
        {
            return Err("关键帧时间须严格递增且在时间轴内，值须为有限数");
        }
        Ok(Self {
            duration,
            looping,
            keys: keys.into_boxed_slice(),
        })
    }

    pub fn parse(text: &str) -> Result<Self, &'static str> {
        if text.len() > MAX_TEXT_BYTES {
            return Err("Timeline 文本过长");
        }
        let mut parts = text.split(';').map(str::trim);
        if parts.next() != Some("v1") {
            return Err("格式：v1;时长;clamp 或 loop;时间:值;时间:值");
        }
        let number = |s: &str| s.trim().parse::<f64>().map_err(|_| "请输入有效数值");
        let duration = number(parts.next().ok_or("缺少时长")?)?;
        let looping = match parts.next() {
            Some("loop") => true,
            Some("clamp") => false,
            _ => return Err("模式只能是 clamp 或 loop"),
        };
        let mut keys = Vec::new();
        for part in parts {
            if keys.len() == MAX_TIMELINE_KEYS {
                return Err("关键帧最多 64 个");
            }
            let (time, value) = part.split_once(':').ok_or("关键帧格式应为 时间:值")?;
            keys.push(TimelineKey {
                time: number(time)?,
                value: number(value)?,
            });
        }
        Self::new(duration, looping, keys)
    }

    pub fn encode(&self) -> String {
        let mut text = format!(
            "v1;{:e};{}",
            self.duration,
            if self.looping { "loop" } else { "clamp" }
        );
        for key in &self.keys {
            write!(text, ";{:e}:{:e}", key.time, key.value).expect("String write");
        }
        text
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }
    pub fn looping(&self) -> bool {
        self.looping
    }
    pub fn keys(&self) -> &[TimelineKey] {
        &self.keys
    }

    pub fn sample(&self, seconds: f64) -> Option<f64> {
        if !seconds.is_finite() {
            return None;
        }
        let t = if self.looping {
            let phase = seconds.rem_euclid(self.duration);
            if phase >= self.duration { 0.0 } else { phase }
        } else {
            seconds.clamp(0.0, self.duration)
        };
        let index = self.keys.partition_point(|key| key.time <= t);
        if index == 0 {
            return Some(self.keys[0].value);
        }
        let before = self.keys[index - 1];
        let Some(after) = self.keys.get(index) else {
            return Some(before.value);
        };
        let alpha = (t - before.time) / (after.time - before.time);
        Some(before.value + (after.value - before.value) * alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_timeline_parses_and_roundtrips() {
        let def = TimelineDefinition::parse(DEFAULT_TIMELINE).unwrap();
        assert_eq!(def.length, 5.0);
        assert!(!def.looping);
        assert_eq!(def.tracks.len(), 1);
        assert_eq!(def.tracks[0].id, "track_0");
        assert_eq!(def.tracks[0].name, "NewTrack_0");
        assert_eq!(def.tracks[0].sample_float(2.5), Some(0.5));
        let encoded = def.encode();
        assert_eq!(TimelineDefinition::parse(&encoded).unwrap(), def);
    }

    #[test]
    fn legacy_v1_migrates_cleanly() {
        let def = TimelineDefinition::parse("v1;2;loop;0:1;2:5").unwrap();
        assert_eq!(def.length, 2.0);
        assert!(def.looping);
        assert_eq!(def.tracks.len(), 1);
        assert_eq!(def.tracks[0].sample_float(1.0), Some(3.0));
    }

    #[test]
    fn multi_track_sampling_and_events_work() {
        let mut def = TimelineDefinition::default();
        def.tracks.push(TimelineTrack::new_vector("vec_0", "Offset", 5.0));
        def.tracks.push(TimelineTrack::new_color("col_0", "Tint", 5.0));
        def.tracks.push(TimelineTrack {
            id: "evt_0".into(),
            name: "Trigger".into(),
            kind: TimelineTrackKind::Event {
                keys: vec![TimelineEventKey { time: 1.0 }, TimelineEventKey { time: 3.0 }],
            },
        });
        def.validate().unwrap();
        assert_eq!(def.tracks[1].sample_vector(2.5), Some([0.5, 0.0, 0.0]));
        assert!(def.tracks[2].sample_color(0.0).is_some());
        assert_eq!(def.crossed_events(0.0, 1.5, true, false), vec!["evt_0"]);
        assert_eq!(def.crossed_events(3.5, 2.5, false, false), vec!["evt_0"]);
    }

    #[test]
    fn interpolation_modes_behave_as_expected() {
        let keys = vec![
            TimelineFloatKey {
                time: 0.0,
                value: 0.0,
                interp: TimelineInterpMode::Constant,
            },
            TimelineFloatKey {
                time: 1.0,
                value: 10.0,
                interp: TimelineInterpMode::Cubic,
            },
            TimelineFloatKey {
                time: 2.0,
                value: 20.0,
                interp: TimelineInterpMode::Linear,
            },
        ];
        assert_eq!(sample_float_keys(&keys, 0.9), 0.0);
        let mid_cubic = sample_float_keys(&keys, 1.5);
        assert!((mid_cubic - 15.0).abs() < 2.0);
    }

    #[test]
    fn reserved_and_duplicate_track_ids_are_rejected() {
        let mut def = TimelineDefinition::default();
        def.tracks.push(TimelineTrack::new_float("update", "Bad", 5.0));
        assert!(def.validate().is_err());
        def.tracks.pop();
        def.tracks.push(TimelineTrack::new_float("track_0", "Dup", 5.0));
        assert!(def.validate().is_err());
    }

    #[test]
    fn legacy_curve_endpoints_interpolation_and_looping() {
        let curve = TimelineCurve::parse("v1;1;clamp;0:0;1:1").unwrap();
        assert_eq!(curve.sample(0.75), Some(0.75));
        assert_eq!(curve.sample(0.25), Some(0.25));
        assert_eq!(curve.sample(100.0), Some(1.0));
        assert_eq!(curve.sample(-100.0), Some(0.0));
        assert_eq!(curve.sample(f64::NAN), None);
        let looped = TimelineCurve::parse("v1;1;loop;0:2;1:6").unwrap();
        assert_eq!(looped.sample(1.0), Some(2.0));
        assert_eq!(looped.sample(-0.5), Some(4.0));
        assert_eq!(TimelineCurve::parse(&looped.encode()).unwrap(), looped);
    }
}
