use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum IoError {
    #[error("serde json: {0}")]
    Json(#[from] serde_json::Error),
}

/// 与 CSS 兼容的三次贝塞尔预设 JSON 格式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BezierPreset {
    pub name: String,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

pub const PRESET_FORMAT_GENERATION: &str = "cell-baseline-1";
pub const PRESET_LIBRARY_SCHEMA_ID: &str = "cell.bezier_preset_library";
pub const PRESET_LIBRARY_SCHEMA_VERSION: u32 = 1;
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BezierPresetLibrary {
    format_generation: String,
    schema_id: String,
    schema_version: u32,
    presets: Vec<BezierPreset>,
}

/// Read only the current Cell library envelope, including its explicit identity.
pub fn load_bezier_presets(json_str: &str) -> Result<Vec<BezierPreset>, IoError> {
    let library: BezierPresetLibrary = serde_json::from_str(json_str)?;
    if library.format_generation != PRESET_FORMAT_GENERATION
        || library.schema_id != PRESET_LIBRARY_SCHEMA_ID
        || library.schema_version != PRESET_LIBRARY_SCHEMA_VERSION
    {
        return Err(IoError::Json(
            <serde_json::Error as serde::de::Error>::custom(
                "unsupported Cell Bezier preset library",
            ),
        ));
    }
    Ok(library.presets)
}
/// Serialize the canonical current library. Preset values retain CSS-compatible semantics.
pub fn save_bezier_presets(presets: &[BezierPreset]) -> Result<String, IoError> {
    if presets
        .iter()
        .any(|p| [p.x1, p.y1, p.x2, p.y2].iter().any(|v| !v.is_finite()))
    {
        return Err(IoError::Json(
            <serde_json::Error as serde::ser::Error>::custom(
                "Bezier preset coordinates must be finite",
            ),
        ));
    }
    Ok(serde_json::to_string_pretty(&BezierPresetLibrary {
        format_generation: PRESET_FORMAT_GENERATION.into(),
        schema_id: PRESET_LIBRARY_SCHEMA_ID.into(),
        schema_version: PRESET_LIBRARY_SCHEMA_VERSION,
        presets: presets.to_vec(),
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preset_library_roundtrips_current_values_and_rejects_old_array_or_headers() {
        let presets = vec![BezierPreset {
            name: "overshoot".into(),
            x1: 0.2,
            y1: -0.1,
            x2: 0.8,
            y2: 1.4,
        }];
        let mut invalid = presets.clone();
        invalid[0].y1 = f32::NAN;
        assert!(save_bezier_presets(&invalid).is_err());
        let current = save_bezier_presets(&presets).unwrap();
        assert_eq!(load_bezier_presets(&current).unwrap(), presets);
        assert!(load_bezier_presets(&serde_json::to_string(&presets).unwrap()).is_err());
        let value: serde_json::Value = serde_json::from_str(&current).unwrap();
        for field in ["format_generation", "schema_id", "schema_version"] {
            let mut missing = value.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(load_bezier_presets(&missing.to_string()).is_err());
        }
        for (field, bad) in [
            ("format_generation", serde_json::json!("old")),
            ("schema_id", serde_json::json!("cell.input_config")),
            ("schema_version", serde_json::json!(2)),
        ] {
            let mut invalid = value.clone();
            invalid[field] = bad;
            let original = invalid.to_string();
            assert!(load_bezier_presets(&original).is_err());
            assert_eq!(invalid.to_string(), original);
        }
        assert_eq!(
            save_bezier_presets(&load_bezier_presets(&current).unwrap()).unwrap(),
            current
        );
    }
}
