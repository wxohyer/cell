//! Runtime values independent of author documents, resources, and project authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct SourceKey(pub u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct OwnerKey(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioSpatialMode {
    TwoD,
    ThreeD,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioBus {
    Effects,
    Ambience,
    Music,
    Voice,
}
impl AudioBus {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Effects => 0,
            Self::Ambience => 1,
            Self::Music => 2,
            Self::Voice => 3,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioAttenuation {
    Linear,
    Smooth,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioOverflow {
    StopOldest,
    PreventNew,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceConfig {
    pub enabled: bool,
    pub autoplay: bool,
    pub looping: bool,
    pub volume: f64,
    pub pitch: f64,
    pub spatial_mode: AudioSpatialMode,
    pub inner_radius: f64,
    pub outer_radius: f64,
    pub attenuation: AudioAttenuation,
    pub bus: AudioBus,
    pub max_voices: u16,
    pub overflow: AudioOverflow,
    pub fade_in_seconds: f64,
    pub fade_out_seconds: f64,
}
impl Default for SourceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            autoplay: false,
            looping: false,
            volume: 0.5,
            pitch: 1.0,
            spatial_mode: AudioSpatialMode::ThreeD,
            inner_radius: 1.0,
            outer_radius: 20.0,
            attenuation: AudioAttenuation::Linear,
            bus: AudioBus::Effects,
            max_voices: 4,
            overflow: AudioOverflow::StopOldest,
            fade_in_seconds: 0.01,
            fade_out_seconds: 0.02,
        }
    }
}
impl SourceConfig {
    pub fn validate(&self) -> Result<(), String> {
        bounded(self.volume, 0.0, 1.0, "volume")?;
        bounded(self.pitch, 0.125, 8.0, "pitch")?;
        bounded(self.inner_radius, 0.0, 1_000_000.0, "inner radius")?;
        bounded(self.outer_radius, 0.0001, 1_000_000.0, "outer radius")?;
        if self.inner_radius >= self.outer_radius {
            return Err("inner radius must be below outer radius".into());
        }
        if !(1..=32).contains(&self.max_voices) {
            return Err("voice limit must be 1..32".into());
        }
        bounded(self.fade_in_seconds, 0.0, 60.0, "fade in")?;
        bounded(self.fade_out_seconds, 0.0, 60.0, "fade out")
    }
}
pub(crate) fn bounded(value: f64, min: f64, max: f64, field: &str) -> Result<(), String> {
    if !value.is_finite() || value < min || value > max {
        Err(format!("invalid audio {field}"))
    } else {
        Ok(())
    }
}
pub(crate) fn position_valid(position: [f64; 3]) -> Result<(), String> {
    if position.iter().all(|v| v.is_finite() && v.abs() <= 1.0e12) {
        Ok(())
    } else {
        Err("invalid audio position".into())
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListenerPose {
    pub position: [f64; 3],
    pub right: [f64; 3],
}
impl Default for ListenerPose {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            right: [1.0, 0.0, 0.0],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceStatus {
    Locked,
    Running,
    Failed(String),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndReason {
    Natural,
    Stopped,
    Replaced,
    Stolen,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaybackEvent {
    pub key: SourceKey,
    pub serial: u64,
    pub reason: EndReason,
}
