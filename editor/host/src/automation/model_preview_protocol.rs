//! Typed view-only observation and control protocol for the Model Browser and Path Tracing preview.
//! None of these actions author Project documents, mutate Revision, or enter Undo history.
use super::protocol::{BridgeError, Request};
use super::schema::{object, typed_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelViewportMode {
    Wire,
    Clay,
    Material,
    Trace,
}

impl ModelViewportMode {
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Wire => "wire",
            Self::Clay => "clay",
            Self::Material => "material",
            Self::Trace => "trace",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelControlTab {
    Ray,
    Light,
    Material,
    Stage,
    Camera,
    Animation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceDenoiseMode {
    Off,
    Light,
    Standard,
    Strong,
}

impl ModelTraceDenoiseMode {
    pub fn from_choice(index: usize) -> Self {
        match index {
            0 => Self::Off,
            1 => Self::Light,
            3 => Self::Strong,
            _ => Self::Standard,
        }
    }

    pub fn choice_index(self) -> usize {
        match self {
            Self::Off => 0,
            Self::Light => 1,
            Self::Standard => 2,
            Self::Strong => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceClampIndirect {
    Off,
    Strong,
    Standard,
    Relaxed,
}

impl ModelTraceClampIndirect {
    pub fn from_choice(index: usize) -> Self {
        match index {
            0 => Self::Off,
            1 => Self::Strong,
            3 => Self::Relaxed,
            _ => Self::Standard,
        }
    }

    pub fn choice_index(self) -> usize {
        match self {
            Self::Off => 0,
            Self::Strong => 1,
            Self::Standard => 2,
            Self::Relaxed => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceSampling {
    Pcg,
    Sobol,
}

impl ModelTraceSampling {
    pub fn from_choice(index: usize) -> Self {
        if index == 0 { Self::Pcg } else { Self::Sobol }
    }

    pub fn choice_index(self) -> usize {
        match self {
            Self::Pcg => 0,
            Self::Sobol => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceScale {
    Quarter,
    Half,
    Balanced,
    Full,
}

impl ModelTraceScale {
    pub fn choice_index(self) -> usize {
        match self {
            Self::Quarter => 0,
            Self::Half => 1,
            Self::Balanced => 2,
            Self::Full => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceBatch {
    Preview,
    Interactive,
    Balanced,
    Throughput,
}

impl ModelTraceBatch {
    pub fn choice_index(self) -> usize {
        match self {
            Self::Preview => 0,
            Self::Interactive => 1,
            Self::Balanced => 2,
            Self::Throughput => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceDisplay {
    HighlightCompress,
    LinearInspect,
    Filmic,
}

impl ModelTraceDisplay {
    pub fn from_choice(index: usize) -> Self {
        match index {
            1 => Self::LinearInspect,
            2 => Self::Filmic,
            _ => Self::HighlightCompress,
        }
    }

    pub fn choice_index(self) -> usize {
        match self {
            Self::HighlightCompress => 0,
            Self::LinearInspect => 1,
            Self::Filmic => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceDiagnostic {
    Beauty,
    Normal,
    Depth,
}

impl ModelTraceDiagnostic {
    pub fn from_choice(index: usize) -> Self {
        match index {
            1 => Self::Normal,
            2 => Self::Depth,
            _ => Self::Beauty,
        }
    }

    pub fn choice_index(self) -> usize {
        match self {
            Self::Beauty => 0,
            Self::Normal => 1,
            Self::Depth => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTraceBackground {
    Black,
    Environment,
    White,
    MidGray,
    Transparent,
    Auto,
}

impl ModelTraceBackground {
    pub fn from_choice(index: usize) -> Self {
        match index {
            0 => Self::Black,
            2 => Self::White,
            3 => Self::MidGray,
            4 => Self::Transparent,
            5 => Self::Auto,
            _ => Self::Environment,
        }
    }

    pub fn choice_index(self) -> usize {
        match self {
            Self::Black => 0,
            Self::Environment => 1,
            Self::White => 2,
            Self::MidGray => 3,
            Self::Transparent => 4,
            Self::Auto => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelCameraPreset {
    Front,
    ThreeQuarter,
    Right,
}

impl ModelCameraPreset {
    pub fn index(self) -> usize {
        match self {
            Self::Front => 0,
            Self::ThreeQuarter => 1,
            Self::Right => 2,
        }
    }
}

const SELECTABLE_LIGHT_PRESETS: [usize; 13] = [0, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13];
const LAST_STAGE_PRESET: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSkyField {
    Elevation,
    Size,
    Sun,
    Sky,
    Haze,
    Warmth,
    Ground,
}

impl ModelSkyField {
    const ALL: [Self; 7] = [
        Self::Elevation,
        Self::Size,
        Self::Sun,
        Self::Sky,
        Self::Haze,
        Self::Warmth,
        Self::Ground,
    ];

    fn bounds(self) -> (f32, f32) {
        match self {
            Self::Elevation => (0.0, 85.0),
            Self::Size => (1.0, 20.0),
            Self::Sun => (0.0, 4.0),
            Self::Sky => (0.0, 3.0),
            Self::Haze | Self::Ground => (0.0, 1.0),
            Self::Warmth => (-1.0, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelStageField {
    Width,
    Depth,
    Height,
    Diameter,
    Radius,
    WallHeight,
    WallDistance,
    Rotation,
    StepInset,
    SweepRadius,
    RingDiameter,
    Thickness,
    ArchWidth,
    ArchHeight,
}

impl ModelStageField {
    pub const ALL: [Self; 14] = [
        Self::Width,
        Self::Depth,
        Self::Height,
        Self::Diameter,
        Self::Radius,
        Self::WallHeight,
        Self::WallDistance,
        Self::Rotation,
        Self::StepInset,
        Self::SweepRadius,
        Self::RingDiameter,
        Self::Thickness,
        Self::ArchWidth,
        Self::ArchHeight,
    ];

    // Keep the decimal limits in the JSON schema, then compare at the control's f32 precision.
    fn bounds(self) -> (f64, f64) {
        match self {
            Self::Width | Self::Depth => (1.0, 12.0),
            Self::Height => (0.04, 0.5),
            Self::Diameter => (0.4, 3.0),
            Self::Radius => (0.01, 0.4),
            Self::WallHeight => (1.5, 5.0),
            Self::WallDistance => (0.9, 3.0),
            Self::Rotation => (-180.0, 180.0),
            Self::StepInset => (0.05, 0.45),
            Self::SweepRadius => (0.1, 1.2),
            Self::RingDiameter => (1.2, 3.0),
            Self::Thickness => (0.03, 0.22),
            Self::ArchWidth => (1.3, 3.0),
            Self::ArchHeight => (1.4, 3.0),
        }
    }
}

/// View-only control action for the open Model Browser & Path Tracing viewport.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModelPreviewAction {
    SetViewportMode { mode: ModelViewportMode },
    SetRayTracingPreference { enabled: bool },
    SetControlTab { tab: ModelControlTab },
    SetTraceDenoise { mode: ModelTraceDenoiseMode },
    SetTraceFinalDenoise { enabled: bool },
    SetTraceFilterGlossy { value: f32 },
    SetTraceClampIndirect { mode: ModelTraceClampIndirect },
    SetTraceSampling { mode: ModelTraceSampling },
    SetTraceSamples { samples: u32 },
    SetTraceBounces { bounces: u8 },
    SetTraceScale { preset: ModelTraceScale },
    SetTraceBatch { preset: ModelTraceBatch },
    SetTraceDisplay { mode: ModelTraceDisplay },
    SetTraceDiagnostic { mode: ModelTraceDiagnostic },
    SetTraceBackground { mode: ModelTraceBackground },
    TracePauseToggle,
    TraceCancel,
    SetExposure { value: f32 },
    SetEnvironmentRotation { degrees: f32 },
    SetEnvironmentIntensity { value: f32 },
    SetLightPreset { index: usize },
    SetStudioFill { value: f32 },
    SetProceduralSky { field: ModelSkyField, value: f32 },
    ResetLighting,
    SetStagePreset { index: usize },
    SetStageParameter { field: ModelStageField, value: f32 },
    // An empty struct variant makes serde reject unexpected reset arguments.
    ResetStage {},
    SetCameraPreset { preset: ModelCameraPreset },
    ResetCamera,
}

impl ModelPreviewAction {
    pub fn validate(&self) -> Result<(), BridgeError> {
        match *self {
            Self::SetTraceFilterGlossy { value } => {
                if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "filter_glossy must be a finite number in 0.0..=1.0",
                    ));
                }
            }
            Self::SetTraceSamples { samples } => {
                if !matches!(samples, 16 | 64 | 256 | 1024) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "samples must be one of 16, 64, 256, or 1024",
                    ));
                }
            }
            Self::SetTraceBounces { bounces } => {
                if !(1..=32).contains(&bounces) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "bounces must be in 1..=32",
                    ));
                }
            }
            Self::SetExposure { value } => {
                if !value.is_finite() || !(-4.0..=4.0).contains(&value) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "exposure must be a finite number in -4.0..=4.0",
                    ));
                }
            }
            Self::SetEnvironmentRotation { degrees } => {
                if !degrees.is_finite() || !(-180.0..=180.0).contains(&degrees) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "environment rotation must be a finite angle in -180.0..=180.0",
                    ));
                }
            }
            Self::SetEnvironmentIntensity { value } => {
                if !value.is_finite() || !(0.0..=4.0).contains(&value) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "environment intensity must be a finite number in 0.0..=4.0",
                    ));
                }
            }
            Self::SetStudioFill { value } => {
                if !(0.0..=2.0).contains(&value) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "studio fill must be in 0..=2",
                    ));
                }
            }
            Self::SetLightPreset { index } => {
                if !SELECTABLE_LIGHT_PRESETS.contains(&index) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "light preset index must be in 0..=5 or 7..=13",
                    ));
                }
            }
            Self::SetProceduralSky { field, value } => {
                let (min, max) = field.bounds();
                if !(min..=max).contains(&value) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        format!(
                            "procedural sky {field:?} must be a finite number in {min}..={max}"
                        ),
                    ));
                }
            }
            Self::SetStagePreset { index } => {
                if index > LAST_STAGE_PRESET {
                    return Err(BridgeError::new(
                        "invalid_request",
                        format!("stage preset index must be in 0..={LAST_STAGE_PRESET}"),
                    ));
                }
            }
            Self::SetStageParameter { field, value } => {
                let (min, max) = field.bounds();
                if !(min as f32..=max as f32).contains(&value) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        format!(
                            "stage parameter {field:?} must be a finite number in {min}..={max}"
                        ),
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn samples_choice_index(samples: u32) -> Option<usize> {
        match samples {
            16 => Some(0),
            64 => Some(1),
            256 => Some(2),
            1024 => Some(3),
            _ => None,
        }
    }
}

pub fn action_schema() -> Value {
    let sky_fields = ModelSkyField::ALL.map(|field| {
        let (min, max) = field.bounds();
        object(
            json!({
                "action": {"const": "set_procedural_sky"},
                "field": {"const": field},
                "value": {"type": "number", "minimum": min, "maximum": max}
            }),
            &["action", "field", "value"],
        )
    });
    let stage_fields = ModelStageField::ALL.map(|field| {
        let (min, max) = field.bounds();
        object(
            json!({
                "action": {"const": "set_stage_parameter"},
                "field": {"const": field},
                "value": {"type": "number", "minimum": min, "maximum": max}
            }),
            &["action", "field", "value"],
        )
    });
    json!({
        "oneOf": [
            object(json!({"action":{"const":"set_viewport_mode"},"mode":{"enum":["wire","clay","material","trace"]}}), &["action","mode"]),
            object(json!({"action":{"const":"set_ray_tracing_preference"},"enabled":{"type":"boolean"}}), &["action","enabled"]),
            object(json!({"action":{"const":"set_control_tab"},"tab":{"enum":["ray","light","material","stage","camera","animation"]}}), &["action","tab"]),
            object(json!({"action":{"const":"set_trace_denoise"},"mode":{"enum":["off","light","standard","strong"]}}), &["action","mode"]),
            object(json!({"action":{"const":"set_trace_final_denoise"},"enabled":{"type":"boolean"}}), &["action","enabled"]),
            object(json!({"action":{"const":"set_trace_filter_glossy"},"value":{"type":"number","minimum":0.0,"maximum":1.0}}), &["action","value"]),
            object(json!({"action":{"const":"set_trace_clamp_indirect"},"mode":{"enum":["off","strong","standard","relaxed"]}}), &["action","mode"]),
            object(json!({"action":{"const":"set_trace_sampling"},"mode":{"enum":["pcg","sobol"]}}), &["action","mode"]),
            object(json!({"action":{"const":"set_trace_samples"},"samples":{"enum":[16,64,256,1024]}}), &["action","samples"]),
            object(json!({"action":{"const":"set_trace_bounces"},"bounces":{"type":"integer","minimum":1,"maximum":32}}), &["action","bounces"]),
            object(json!({"action":{"const":"set_trace_scale"},"preset":{"enum":["quarter","half","balanced","full"]}}), &["action","preset"]),
            object(json!({"action":{"const":"set_trace_batch"},"preset":{"enum":["preview","interactive","balanced","throughput"]}}), &["action","preset"]),
            object(json!({"action":{"const":"set_trace_display"},"mode":{"enum":["highlight_compress","linear_inspect","filmic"]}}), &["action","mode"]),
            object(json!({"action":{"const":"set_trace_diagnostic"},"mode":{"enum":["beauty","normal","depth"]}}), &["action","mode"]),
            object(json!({"action":{"const":"set_trace_background"},"mode":{"enum":["black","environment","white","mid_gray","transparent","auto"]}}), &["action","mode"]),
            object(json!({"action":{"const":"trace_pause_toggle"}}), &["action"]),
            object(json!({"action":{"const":"trace_cancel"}}), &["action"]),
            object(json!({"action":{"const":"set_exposure"},"value":{"type":"number","minimum":-4.0,"maximum":4.0}}), &["action","value"]),
            object(json!({"action":{"const":"set_environment_rotation"},"degrees":{"type":"number","minimum":-180.0,"maximum":180.0}}), &["action","degrees"]),
            object(json!({"action":{"const":"set_environment_intensity"},"value":{"type":"number","minimum":0.0,"maximum":4.0}}), &["action","value"]),
            object(json!({"action":{"const":"set_studio_fill"},"value":{"type":"number","minimum":0.0,"maximum":2.0}}), &["action","value"]),
            {"description": "Adjust the active procedural sky (light preset 13). Elevation and solar angular diameter (size) are in degrees. Use set_environment_rotation for solar azimuth.", "oneOf": sky_fields},
            object(json!({"action":{"const":"reset_lighting"}}), &["action"]),
            object(json!({"action":{"const":"set_light_preset"},"index":{"type":"integer","enum":SELECTABLE_LIGHT_PRESETS}}), &["action","index"]),
            object(json!({"action":{"const":"set_stage_preset"},"index":{
                "type":"integer","minimum":0,"maximum":LAST_STAGE_PRESET,
                "description":"0 round pedestal, 1 floor, 2 cyclorama, 3 corner, 4 square pedestal, 5 two-tier pedestal, 6 steps, 7 halo, 8 arch."
            }}), &["action","index"]),
            {"description": "Adjust an active stage parameter listed in stage.parameters. Rotation is in degrees. Model dimensions use the longest model edge as one unit.", "oneOf": stage_fields},
            object(json!({"action":{"const":"reset_stage"}}), &["action"]),
            object(json!({"action":{"const":"set_camera_preset"},"preset":{"enum":["front","three_quarter","right"]}}), &["action","preset"]),
            object(json!({"action":{"const":"reset_camera"}}), &["action"])
        ]
    })
}

pub fn inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    let asset = typed_id::<db::AssetId>();
    vec![
        (
            "model.preview.observe",
            "Observe the active Model Browser viewport mode, Path Tracing status/progress, real-time GPU À-Trous denoising, final-frame OIDN selection and availability, anti-noise parameters (filter_glossy, clamp_indirect, sampling), lighting (including the active procedural sky), stage, and camera. This view-only operation never reads unapproved assets or mutates project data.",
            object(
                json!({"asset":{"oneOf":[asset.clone(),{"type":"null"}]}}),
                &[],
            ),
            true,
        ),
        (
            "model.preview.control",
            "Control transient Model Browser viewport and Path Tracing preview settings (viewport mode, ray tracing preference, GPU denoiser mode, final-frame OIDN, filter_glossy, clamp_indirect, sampling, samples, bounces, scale, batch, display, diagnostic, background, pause/cancel, lighting, procedural sky, stage, camera) on the active open Model document. This view-only operation never modifies Project author data or Undo history.",
            object(
                json!({"asset":asset,"action":action_schema()}),
                &["asset", "action"],
            ),
            false,
        ),
    ]
}

pub fn bundle() -> Value {
    json!({
        "tools": ["model.preview.observe", "model.preview.control"],
        "view_only": true,
        "author_content_modified": false,
        "authorization": "asset.view at exact current ProjectRevision; no author write lease required",
        "action": action_schema(),
    })
}

pub fn tool_request(name: &str, args: Value) -> Result<Request, BridgeError> {
    let mut object = args
        .as_object()
        .ok_or_else(|| BridgeError::new("invalid_request", "tool arguments must be an object"))?
        .clone();
    match name {
        "model.preview.observe" => {
            object.insert("method".into(), json!("model_preview_observe"));
            object.entry("asset").or_insert(Value::Null);
            serde_json::from_value(Value::Object(object))
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))
        }
        "model.preview.control" => {
            object.insert("method".into(), json!("model_preview_control"));
            let request: Request = serde_json::from_value(Value::Object(object))
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
            if let Request::ModelPreviewControl { action, .. } = &request {
                action.validate()?;
            }
            Ok(request)
        }
        _ => Err(BridgeError::unsupported("unknown model preview tool")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn model_background_choices_roundtrip_with_the_automatic_studio_option() {
        let schema = action_schema();
        let modes = schema["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["action"]["const"] == "set_trace_background")
            .unwrap()["properties"]["mode"]["enum"]
            .as_array()
            .unwrap();
        assert_eq!(modes.len(), 6);
        for (index, mode) in modes.iter().enumerate() {
            let background = ModelTraceBackground::from_choice(index);
            assert_eq!(json!(background), *mode);
            assert_eq!(background.choice_index(), index);
        }
    }

    #[test]
    fn final_denoise_accepts_only_a_boolean_and_no_library_selector() {
        let schema = action_schema();
        let action = schema["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["action"]["const"] == "set_trace_final_denoise")
            .unwrap();
        assert_eq!(action["properties"]["enabled"]["type"], "boolean");
        let asset: db::AssetId = SystemIdGenerator.generate();
        let request = |action| {
            tool_request(
                "model.preview.control",
                json!({ "asset": asset, "action": action }),
            )
        };
        for enabled in [true, false] {
            assert!(matches!(
                request(json!({"action":"set_trace_final_denoise","enabled":enabled})).unwrap(),
                Request::ModelPreviewControl {
                    action: ModelPreviewAction::SetTraceFinalDenoise { enabled: value },
                    ..
                } if value == enabled
            ));
        }
        for invalid in [
            json!({"action":"set_trace_final_denoise"}),
            json!({"action":"set_trace_final_denoise","enabled":1}),
            json!({"action":"set_trace_final_denoise","enabled":true,"library":"other"}),
        ] {
            assert_eq!(request(invalid).unwrap_err().code, "invalid_request");
        }
    }

    #[test]
    fn trace_display_choices_match_schema_and_control_receipts() {
        let schema = action_schema();
        let action = schema["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["action"]["const"] == "set_trace_display")
            .unwrap();
        let names = ["highlight_compress", "linear_inspect", "filmic"];
        assert_eq!(action["properties"]["mode"]["enum"], json!(names));
        let asset: db::AssetId = SystemIdGenerator.generate();
        let request = |name: &str| {
            tool_request(
                "model.preview.control",
                json!({"asset":asset, "action":{"action":"set_trace_display","mode":name}}),
            )
        };
        for (index, name) in names.into_iter().enumerate() {
            let Request::ModelPreviewControl {
                action: ModelPreviewAction::SetTraceDisplay { mode },
                ..
            } = request(name).unwrap()
            else {
                panic!("unexpected control")
            };
            assert_eq!(mode.choice_index(), index);
            assert_eq!(json!(ModelTraceDisplay::from_choice(index)), name);
        }
        assert!(request("unknown").is_err());
    }

    #[test]
    fn lighting_controls_keep_the_local_hdr_slot_reserved() {
        let schema = action_schema();
        let light_presets = schema["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|variant| variant["properties"]["action"]["const"] == "set_light_preset")
            .unwrap();
        let indexes = light_presets["properties"]["index"]["enum"]
            .as_array()
            .unwrap();
        for index in 0..=14 {
            let selectable = matches!(index, 0..=5 | 7..=13);
            assert_eq!(
                ModelPreviewAction::SetLightPreset { index }
                    .validate()
                    .is_ok(),
                selectable
            );
            assert_eq!(indexes.contains(&json!(index)), selectable);
        }
        for value in [0., 1., 2., 2.1, -0.1, f32::NAN] {
            assert_eq!(
                ModelPreviewAction::SetStudioFill { value }
                    .validate()
                    .is_ok(),
                (0.0..=2.0).contains(&value)
            );
        }
    }

    fn field_variants<'a>(schema: &'a Value, action: &str) -> &'a [Value] {
        schema["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|variant| variant["oneOf"].as_array())
            .find(|fields| fields[0]["properties"]["action"]["const"] == action)
            .unwrap()
    }

    #[test]
    fn procedural_sky_schema_and_requests_agree_on_field_bounds() {
        let asset: db::AssetId = SystemIdGenerator.generate();
        let schema = action_schema();
        let sky_variants = field_variants(&schema, "set_procedural_sky");
        assert_eq!(sky_variants.len(), 7);

        for (name, field, min, max) in [
            ("elevation", ModelSkyField::Elevation, 0.0, 85.0),
            ("size", ModelSkyField::Size, 1.0, 20.0),
            ("sun", ModelSkyField::Sun, 0.0, 4.0),
            ("sky", ModelSkyField::Sky, 0.0, 3.0),
            ("haze", ModelSkyField::Haze, 0.0, 1.0),
            ("warmth", ModelSkyField::Warmth, -1.0, 1.0),
            ("ground", ModelSkyField::Ground, 0.0, 1.0),
        ] {
            let properties = &sky_variants
                .iter()
                .find(|variant| variant["properties"]["field"]["const"] == name)
                .unwrap()["properties"];
            assert_eq!(properties["value"]["minimum"], json!(min));
            assert_eq!(properties["value"]["maximum"], json!(max));

            for value in [min, max, min - 0.01, max + 0.01] {
                let request = tool_request(
                    "model.preview.control",
                    json!({"asset": asset, "action": {
                        "action": "set_procedural_sky", "field": name, "value": value
                    }}),
                );
                if (min..=max).contains(&value) {
                    assert!(matches!(
                        request.unwrap(),
                        Request::ModelPreviewControl {
                            action: ModelPreviewAction::SetProceduralSky {
                                field: request_field, value: request_value
                            },
                            ..
                        } if request_field == field && request_value == value
                    ));
                } else {
                    assert_eq!(request.unwrap_err().code, "invalid_request");
                }
            }
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let error = ModelPreviewAction::SetProceduralSky { field, value }
                    .validate()
                    .unwrap_err();
                assert_eq!(error.code, "invalid_request");
            }
        }

        for action in [
            json!({"action": "set_procedural_sky", "field": "azimuth", "value": 1.0}),
            json!({"action": "set_procedural_sky", "field": "haze", "value": 0.5, "extra": true}),
        ] {
            let error = tool_request(
                "model.preview.control",
                json!({"asset": asset, "action": action}),
            )
            .unwrap_err();
            assert_eq!(error.code, "invalid_request");
        }
    }

    #[test]
    fn stage_presets_keep_existing_indices_and_reset_takes_no_arguments() {
        let asset: db::AssetId = SystemIdGenerator.generate();
        let request = |action: Value| {
            tool_request(
                "model.preview.control",
                json!({"asset": asset, "action": action}),
            )
        };
        let schema = action_schema();
        let variants = schema["oneOf"].as_array().unwrap();
        let preset = variants
            .iter()
            .find(|variant| variant["properties"]["action"]["const"] == "set_stage_preset")
            .unwrap();
        assert_eq!(preset["properties"]["index"]["minimum"], 0);
        assert_eq!(preset["properties"]["index"]["maximum"], 8);
        for index in 0..=8 {
            assert!(matches!(
                request(json!({"action": "set_stage_preset", "index": index})).unwrap(),
                Request::ModelPreviewControl {
                    action: ModelPreviewAction::SetStagePreset { index: selected }, ..
                } if selected == index
            ));
        }
        assert!(matches!(
            request(json!({"action": "reset_stage"})).unwrap(),
            Request::ModelPreviewControl {
                action: ModelPreviewAction::ResetStage {},
                ..
            }
        ));
        for action in [
            json!({"action": "set_stage_preset", "index": -1}),
            json!({"action": "set_stage_preset", "index": 9}),
            json!({"action": "reset_stage", "index": 1}),
        ] {
            assert_eq!(request(action).unwrap_err().code, "invalid_request");
        }
    }

    #[test]
    fn stage_schema_and_requests_agree_on_parameter_names_and_limits() {
        use ModelStageField::*;
        let asset: db::AssetId = SystemIdGenerator.generate();
        let schema = action_schema();
        let fields = field_variants(&schema, "set_stage_parameter");
        let expected = [
            ("width", Width, 1., 12.),
            ("depth", Depth, 1., 12.),
            ("height", Height, 0.04, 0.5),
            ("diameter", Diameter, 0.4, 3.),
            ("radius", Radius, 0.01, 0.4),
            ("wall_height", WallHeight, 1.5, 5.),
            ("wall_distance", WallDistance, 0.9, 3.),
            ("rotation", Rotation, -180., 180.),
            ("step_inset", StepInset, 0.05, 0.45),
            ("sweep_radius", SweepRadius, 0.1, 1.2),
            ("ring_diameter", RingDiameter, 1.2, 3.),
            ("thickness", Thickness, 0.03, 0.22),
            ("arch_width", ArchWidth, 1.3, 3.),
            ("arch_height", ArchHeight, 1.4, 3.),
        ];
        assert_eq!(fields.len(), expected.len());
        let request = |action: Value| {
            tool_request(
                "model.preview.control",
                json!({"asset": asset, "action": action}),
            )
        };
        for (name, field, min, max) in expected {
            let properties = &fields
                .iter()
                .find(|variant| variant["properties"]["field"]["const"] == name)
                .unwrap()["properties"];
            assert_eq!(properties["value"]["minimum"], json!(min));
            assert_eq!(properties["value"]["maximum"], json!(max));
            for value in [min, max, min - 0.01, max + 0.01] {
                let result =
                    request(json!({"action":"set_stage_parameter","field":name,"value":value}));
                if (min..=max).contains(&value) {
                    assert!(matches!(
                        result.unwrap(),
                        Request::ModelPreviewControl {
                            action: ModelPreviewAction::SetStageParameter {
                                field: actual_field, value: actual_value
                            }, ..
                        } if actual_field == field && actual_value == value as f32
                    ));
                } else {
                    assert_eq!(result.unwrap_err().code, "invalid_request");
                }
            }
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                assert_eq!(
                    ModelPreviewAction::SetStageParameter { field, value }
                        .validate()
                        .unwrap_err()
                        .code,
                    "invalid_request"
                );
            }
        }
        for action in [
            json!({"action":"set_stage_parameter","field":"unknown","value":1.0}),
            json!({"action":"set_stage_parameter","field":"height"}),
            json!({"action":"set_stage_parameter","field":"height","value":0.2,"extra":true}),
        ] {
            assert_eq!(request(action).unwrap_err().code, "invalid_request");
        }
    }

    #[test]
    fn model_preview_tool_requests_validate_bounds_and_reject_unknown_fields() {
        let asset: db::AssetId = SystemIdGenerator.generate();

        let observe = tool_request("model.preview.observe", json!({})).unwrap();
        assert!(matches!(
            observe,
            Request::ModelPreviewObserve { asset: None }
        ));

        let denoise = tool_request(
            "model.preview.control",
            json!({"asset": asset, "action": {"action": "set_trace_denoise", "mode": "strong"}}),
        )
        .unwrap();
        assert!(matches!(
            denoise,
            Request::ModelPreviewControl {
                action: ModelPreviewAction::SetTraceDenoise {
                    mode: ModelTraceDenoiseMode::Strong
                },
                ..
            }
        ));

        assert_eq!(
            tool_request(
                "model.preview.control",
                json!({"asset": asset, "action": {"action": "set_trace_filter_glossy", "value": 1.5}}),
            )
            .unwrap_err()
            .code,
            "invalid_request"
        );
        assert_eq!(
            tool_request(
                "model.preview.control",
                json!({"asset": asset, "action": {"action": "set_trace_samples", "samples": 128}}),
            )
            .unwrap_err()
            .code,
            "invalid_request"
        );
        assert_eq!(
            tool_request(
                "model.preview.control",
                json!({"asset": asset, "action": {"action": "set_trace_bounces", "bounces": 0}}),
            )
            .unwrap_err()
            .code,
            "invalid_request"
        );
        assert_eq!(
            tool_request(
                "model.preview.control",
                json!({"asset": asset, "action": {"action": "set_trace_denoise", "mode": "off", "extra": 1}}),
            )
            .unwrap_err()
            .code,
            "invalid_request"
        );
    }
}
