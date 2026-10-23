use super::TimeValue;
use std::collections::BTreeMap;

/// Sparse, bounded disabled-time rules. Host-controlled values may still display;
/// every user admission path validates the same rules before publishing a value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimePickerDisabledRules {
    pub hours: Vec<u8>,
    pub minutes: Vec<u8>,
    pub seconds: Vec<u8>,
    pub minutes_by_hour: BTreeMap<u8, Vec<u8>>,
    pub seconds_by_hour_minute: BTreeMap<(u8, u8), Vec<u8>>,
}
impl TimePickerDisabledRules {
    pub fn validate_values(values: &[u8], limit: u8) -> Result<(), String> {
        if values.len() > limit as usize || values.iter().any(|v| *v >= limit) {
            Err(format!(
                "禁用值必须在 0..{} 内且最多 {} 项",
                limit.saturating_sub(1),
                limit
            ))
        } else {
            Ok(())
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        Self::validate_values(&self.hours, 24)?;
        Self::validate_values(&self.minutes, 60)?;
        Self::validate_values(&self.seconds, 60)?;
        if self.minutes_by_hour.len() > 24 || self.seconds_by_hour_minute.len() > 1440 {
            return Err("禁用时间规则超出预算".into());
        }
        for (h, values) in &self.minutes_by_hour {
            if *h >= 24 {
                return Err("禁用分钟的小时键越界".into());
            }
            Self::validate_values(values, 60)?;
        }
        for ((h, m), values) in &self.seconds_by_hour_minute {
            if *h >= 24 || *m >= 60 {
                return Err("禁用秒的小时/分钟键越界".into());
            }
            Self::validate_values(values, 60)?;
        }
        Ok(())
    }
    pub fn hour_disabled(&self, h: u8) -> bool {
        self.hours.contains(&h)
    }
    pub fn minute_disabled(&self, h: u8, m: u8) -> bool {
        self.minutes.contains(&m) || self.minutes_by_hour.get(&h).is_some_and(|v| v.contains(&m))
    }
    pub fn second_disabled(&self, h: u8, m: u8, s: u8) -> bool {
        self.seconds.contains(&s)
            || self
                .seconds_by_hour_minute
                .get(&(h, m))
                .is_some_and(|v| v.contains(&s))
    }
    pub fn allows(&self, value: TimeValue) -> bool {
        !self.hour_disabled(value.hour)
            && !self.minute_disabled(value.hour, value.minute)
            && !self.second_disabled(value.hour, value.minute, value.second)
    }
}
