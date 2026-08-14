use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(feature = "gltf")]
pub mod gltf;

#[derive(Error, Debug)]
pub enum IoError {
    #[error("serde json: {0}")]
    Json(#[from] serde_json::Error),
}

/// 与 CSS 兼容的三次贝塞尔预设 JSON 格式。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BezierPreset {
    pub name: String,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

/// 从 JSON 文本读取贝塞尔预设列表。
pub fn load_bezier_presets(json_str: &str) -> Result<Vec<BezierPreset>, IoError> {
    Ok(serde_json::from_str(json_str)?)
}

/// 将贝塞尔预设序列化为易读的 JSON 字符串。
pub fn save_bezier_presets(presets: &[BezierPreset]) -> Result<String, IoError> {
    Ok(serde_json::to_string_pretty(presets)?)
}
