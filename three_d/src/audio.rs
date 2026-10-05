//! Author-only audio configuration. Playback cursors, devices and voices are never persisted.
use crate::{asset::AssetRef, document::SceneDocumentError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioSpatialMode {
    TwoD,
    ThreeD,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioBus {
    Effects,
    Ambience,
    Music,
    Voice,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioAttenuation {
    Linear,
    Smooth,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioOverflow {
    StopOldest,
    PreventNew,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioPreset {
    SpatialEffect,
    Ambient,
    Music,
    Narration,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioSource {
    pub enabled: bool,
    pub clip: Option<AssetRef>,
    pub autoplay: bool,
    pub looping: bool,
    pub volume: f64,
    /// Resampling multiplier: pitch and playback speed change together.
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
impl Default for AudioSource {
    fn default() -> Self {
        Self {
            enabled: true,
            clip: None,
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
impl AudioPreset {
    pub fn source(self) -> AudioSource {
        let mut source = AudioSource::default();
        match self {
            Self::SpatialEffect => {}
            Self::Ambient => {
                source.autoplay = true;
                source.looping = true;
                source.bus = AudioBus::Ambience;
                source.max_voices = 1;
                source.fade_in_seconds = 0.3;
                source.fade_out_seconds = 0.3;
            }
            Self::Music => {
                source.spatial_mode = AudioSpatialMode::TwoD;
                source.bus = AudioBus::Music;
                source.autoplay = true;
                source.looping = true;
                source.max_voices = 1;
                source.volume = 0.25;
                source.fade_in_seconds = 0.5;
                source.fade_out_seconds = 0.5;
            }
            Self::Narration => {
                source.spatial_mode = AudioSpatialMode::TwoD;
                source.bus = AudioBus::Voice;
                source.max_voices = 1;
                source.overflow = AudioOverflow::PreventNew;
            }
        }
        source
    }
}
impl AudioSource {
    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        range(self.volume, 0.0, 1.0, "volume")?;
        range(self.pitch, 0.125, 8.0, "pitch")?;
        range(self.inner_radius, 0.0, 1_000_000.0, "inner radius")?;
        range(self.outer_radius, 0.0001, 1_000_000.0, "outer radius")?;
        if self.inner_radius >= self.outer_radius {
            return Err(SceneDocumentError::InvalidAudio(
                "inner radius must be below outer radius",
            ));
        }
        if !(1..=32).contains(&self.max_voices) {
            return Err(SceneDocumentError::InvalidAudio(
                "voice limit must be 1..32",
            ));
        }
        range(self.fade_in_seconds, 0.0, 60.0, "fade in")?;
        range(self.fade_out_seconds, 0.0, 60.0, "fade out")
    }
}
fn range(value: f64, min: f64, max: f64, field: &'static str) -> Result<(), SceneDocumentError> {
    if !value.is_finite() || value < min || value > max {
        Err(SceneDocumentError::InvalidAudio(field))
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioListener {
    pub enabled: bool,
}
impl Default for AudioListener {
    fn default() -> Self {
        Self { enabled: true }
    }
}
