//! Bounded author curve shared by the editor, compiler and runtime package codec.
use std::fmt::Write;

pub const DEFAULT_TIMELINE: &str = "v1;1;clamp;0:0;1:1";
pub const MAX_TIMELINE_KEYS: usize = 64;
const MAX_TEXT_BYTES: usize = 4096;
const MAX_DURATION: f64 = 1_000_000.0;
const MAX_ABS_VALUE: f64 = 1_000_000_000_000.0;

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
        Ok(Self { duration, looping, keys: keys.into_boxed_slice() })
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
            keys.push(TimelineKey { time: number(time)?, value: number(value)? });
        }
        Self::new(duration, looping, keys)
    }

    pub fn encode(&self) -> String {
        let mut text = format!("v1;{:e};{}", self.duration, if self.looping { "loop" } else { "clamp" });
        for key in &self.keys {
            write!(text, ";{:e}:{:e}", key.time, key.value).expect("String write");
        }
        text
    }

    pub fn duration(&self) -> f64 { self.duration }
    pub fn looping(&self) -> bool { self.looping }
    pub fn keys(&self) -> &[TimelineKey] { &self.keys }

    /// Has no frame state: repeated seeks to the same finite time give the same value.
    pub fn sample(&self, seconds: f64) -> Option<f64> {
        if !seconds.is_finite() {
            return None;
        }
        let t = if self.looping {
            let phase = seconds.rem_euclid(self.duration);
            // With an infinitesimal negative input the rounded remainder can equal duration.
            if phase >= self.duration { 0.0 } else { phase }
        } else {
            seconds.clamp(0.0, self.duration)
        };
        let index = self.keys.partition_point(|key| key.time <= t);
        if index == 0 {
            return Some(self.keys[0].value);
        }
        let before = self.keys[index - 1];
        let Some(after) = self.keys.get(index) else { return Some(before.value); };
        let alpha = (t - before.time) / (after.time - before.time);
        Some(before.value + (after.value - before.value) * alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_interpolation_reverse_seeks_and_looping() {
        let curve = TimelineCurve::parse(DEFAULT_TIMELINE).unwrap();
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

    #[test]
    fn invalid_keyframes_are_rejected() {
        for input in ["v1;0;clamp;0:1", "v1;1;clamp", "v1;1;clamp;1:2;1:3",
                      "v1;1;clamp;1:2;0:3", "v1;1;clamp;2:0", "v1;1;clamp;0:NaN"] {
            assert!(TimelineCurve::parse(input).is_err(), "{input}");
        }
    }
}
