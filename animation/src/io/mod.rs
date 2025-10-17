use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum IoError {
    #[error("serde json: {0}")]
    Json(#[from] serde_json::Error),
}

/// Minimal JSON format for a cubic-bezier curve preset (CSS-like).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BezierPreset {
    pub name: String,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

pub fn load_bezier_presets(json_str: &str) -> Result<Vec<BezierPreset>, IoError> {
    Ok(serde_json::from_str(json_str)?)
}

pub fn save_bezier_presets(presets: &[BezierPreset]) -> Result<String, IoError> {
    Ok(serde_json::to_string_pretty(presets)?)
}
