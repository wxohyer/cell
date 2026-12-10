//! Live editor window GPU screenshot protocol, PNG encoding, and RFC 4648 base64 codec.
use super::protocol::{BridgeError, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Cursor;

pub const DEFAULT_MAX_WIDTH: u32 = 1440;
pub const DEFAULT_MAX_HEIGHT: u32 = 900;
pub const MIN_DIMENSION: u32 = 64;
pub const MAX_DIMENSION: u32 = 4096;
pub const MAX_PNG_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<ScreenshotRegion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_base64: Option<bool>,
}

impl ScreenshotRequest {
    pub fn validate(&self) -> Result<(), BridgeError> {
        if let Some(region) = self.region {
            if !region.x.is_finite()
                || !region.y.is_finite()
                || !region.width.is_finite()
                || !region.height.is_finite()
                || region.x < 0.0
                || region.y < 0.0
                || region.width <= 0.0
                || region.height <= 0.0
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "screenshot region requires finite non-negative x/y and positive width/height",
                ));
            }
        }
        if let Some(w) = self.max_width
            && !(MIN_DIMENSION..=MAX_DIMENSION).contains(&w)
        {
            return Err(BridgeError::new(
                "invalid_request",
                format!("max_width must be in {MIN_DIMENSION}..={MAX_DIMENSION}"),
            ));
        }
        if let Some(h) = self.max_height
            && !(MIN_DIMENSION..=MAX_DIMENSION).contains(&h)
        {
            return Err(BridgeError::new(
                "invalid_request",
                format!("max_height must be in {MIN_DIMENSION}..={MAX_DIMENSION}"),
            ));
        }
        if let Some(path) = &self.output_path {
            let trimmed = path.trim();
            if trimmed.is_empty() || trimmed.len() > 1024 || trimmed.contains('\0') {
                return Err(BridgeError::new(
                    "invalid_request",
                    "output_path must be a non-empty path up to 1024 bytes",
                ));
            }
        }
        Ok(())
    }

    pub fn effective_max_width(&self) -> u32 {
        self.max_width.unwrap_or(DEFAULT_MAX_WIDTH)
    }

    pub fn effective_max_height(&self) -> u32 {
        self.max_height.unwrap_or(DEFAULT_MAX_HEIGHT)
    }

    pub fn effective_include_base64(&self) -> bool {
        self.include_base64.unwrap_or(true)
    }
}

pub fn inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    vec![(
        "editor.screenshot",
        "Capture a PNG screenshot of the live editor window (or an optional logical-pixel region) directly from the GPU framebuffer. Works in any editor state (launcher, Design, Preview, Logic, Run, Scene, Model) without requiring an open project or write grant. Returns an MCP image block plus compact metadata, and optionally writes the PNG to output_path.",
        json!({
            "type": "object",
            "properties": {
                "region": {
                    "type": ["object", "null"],
                    "description": "Optional crop rectangle in window logical pixels.",
                    "properties": {
                        "x": {"type": "number", "minimum": 0},
                        "y": {"type": "number", "minimum": 0},
                        "width": {"type": "number", "exclusiveMinimum": 0},
                        "height": {"type": "number", "exclusiveMinimum": 0}
                    },
                    "required": ["x", "y", "width", "height"],
                    "additionalProperties": false
                },
                "max_width": {
                    "type": ["integer", "null"],
                    "minimum": MIN_DIMENSION,
                    "maximum": MAX_DIMENSION,
                    "description": "Maximum output PNG width in pixels (default 1440; preserves aspect ratio)."
                },
                "max_height": {
                    "type": ["integer", "null"],
                    "minimum": MIN_DIMENSION,
                    "maximum": MAX_DIMENSION,
                    "description": "Maximum output PNG height in pixels (default 900; preserves aspect ratio)."
                },
                "output_path": {
                    "type": ["string", "null"],
                    "minLength": 1,
                    "maxLength": 1024,
                    "description": "Optional local filesystem path where the PNG file will also be saved."
                },
                "include_base64": {
                    "type": ["boolean", "null"],
                    "description": "Whether to return base64 PNG data in the response (default true)."
                }
            },
            "required": [],
            "additionalProperties": false
        }),
        true,
    )]
}

pub fn tool_request(name: &str, args: Value) -> Result<Request, BridgeError> {
    if name != "editor.screenshot" {
        return Err(BridgeError::unsupported("unknown screenshot tool"));
    }
    let request: ScreenshotRequest = serde_json::from_value(args)
        .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
    request.validate()?;
    Ok(Request::EditorScreenshot { request })
}

#[derive(Clone, Debug)]
pub struct EncodedScreenshot {
    pub width: u32,
    pub height: u32,
    pub physical_width: u32,
    pub physical_height: u32,
    pub logical_width: f32,
    pub logical_height: f32,
    pub scale_factor: f32,
    pub byte_len: usize,
    pub saved_path: Option<String>,
    pub png_base64: Option<String>,
}

impl EncodedScreenshot {
    pub fn into_json(self) -> Value {
        let mut obj = json!({
            "mime_type": "image/png",
            "width": self.width,
            "height": self.height,
            "physical_width": self.physical_width,
            "physical_height": self.physical_height,
            "logical_width": self.logical_width,
            "logical_height": self.logical_height,
            "scale_factor": self.scale_factor,
            "byte_len": self.byte_len,
        });
        if let Some(path) = self.saved_path {
            obj["saved_path"] = json!(path);
        }
        if let Some(base64) = self.png_base64 {
            obj["data_base64"] = json!(base64);
        }
        obj
    }
}

pub fn encode_screenshot_png(
    rgba8: Vec<u8>,
    physical_width: u32,
    physical_height: u32,
    scale_factor: f32,
    request: &ScreenshotRequest,
) -> Result<EncodedScreenshot, BridgeError> {
    request.validate()?;
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let mut img = image::RgbaImage::from_raw(physical_width, physical_height, rgba8)
        .ok_or_else(|| BridgeError::new("internal", "invalid screenshot RGBA8 buffer dimensions"))?;

    if let Some(region) = request.region {
        let x0 = ((region.x * scale).floor().max(0.0) as u32).min(physical_width.saturating_sub(1));
        let y0 = ((region.y * scale).floor().max(0.0) as u32).min(physical_height.saturating_sub(1));
        let x1 = (((region.x + region.width) * scale).ceil().max(0.0) as u32).min(physical_width);
        let y1 = (((region.y + region.height) * scale).ceil().max(0.0) as u32).min(physical_height);
        let crop_w = x1.saturating_sub(x0);
        let crop_h = y1.saturating_sub(y0);
        if crop_w == 0 || crop_h == 0 {
            return Err(BridgeError::new(
                "invalid_request",
                "screenshot region lies outside the window bounds",
            ));
        }
        img = image::imageops::crop_imm(&img, x0, y0, crop_w, crop_h).to_image();
    }

    let max_w = request.effective_max_width();
    let max_h = request.effective_max_height();
    let (cur_w, cur_h) = img.dimensions();
    if cur_w > max_w || cur_h > max_h {
        let ratio = (max_w as f64 / cur_w as f64).min(max_h as f64 / cur_h as f64);
        let dst_w = ((cur_w as f64 * ratio).round() as u32).clamp(1, max_w);
        let dst_h = ((cur_h as f64 * ratio).round() as u32).clamp(1, max_h);
        img = image::imageops::resize(&img, dst_w, dst_h, image::imageops::FilterType::Triangle);
    }

    let (out_w, out_h) = img.dimensions();
    let mut png_bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .map_err(|error| BridgeError::new("internal", format!("PNG encoding failed: {error}")))?;
    if png_bytes.len() > MAX_PNG_BYTES {
        return Err(BridgeError::new(
            "budget_exceeded",
            "encoded PNG screenshot exceeds 10 MiB budget; pass smaller max_width/max_height",
        ));
    }

    let saved_path = if let Some(path) = &request.output_path {
        let trimmed = path.trim();
        let target = std::path::Path::new(trimmed);
        if let Some(parent) = target.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                BridgeError::new(
                    "io_error",
                    format!("failed to create screenshot directory: {error}"),
                )
            })?;
        }
        std::fs::write(target, &png_bytes).map_err(|error| {
            BridgeError::new("io_error", format!("failed to write screenshot PNG: {error}"))
        })?;
        Some(trimmed.to_owned())
    } else {
        None
    };

    let png_base64 = request
        .effective_include_base64()
        .then(|| encode_base64(&png_bytes));

    Ok(EncodedScreenshot {
        width: out_w,
        height: out_h,
        physical_width,
        physical_height,
        logical_width: physical_width as f32 / scale,
        logical_height: physical_height as f32 / scale,
        scale_factor: scale,
        byte_len: png_bytes.len(),
        saved_path,
        png_base64,
    })
}

/// Zero-dependency RFC 4648 standard base64 encoder.
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_test_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn screenshot_png_crop_resize_and_file_output() {
        let w = 200u32;
        let h = 100u32;
        let rgba = vec![128u8; (w * h * 4) as usize];
        let dir = tempfile::tempdir().unwrap();
        let out_path = dir.path().join("shot.png");
        let req = ScreenshotRequest {
            region: Some(ScreenshotRegion {
                x: 10.0,
                y: 10.0,
                width: 80.0,
                height: 40.0,
            }),
            max_width: Some(80),
            max_height: Some(80),
            output_path: Some(out_path.to_string_lossy().into_owned()),
            include_base64: Some(true),
        };
        let encoded = encode_screenshot_png(rgba, w, h, 2.0, &req).unwrap();
        assert_eq!(encoded.width, 80);
        assert_eq!(encoded.height, 40);
        assert!(encoded.png_base64.as_deref().unwrap().starts_with("iVBOR"));
        assert!(out_path.exists());
        assert_eq!(std::fs::read(&out_path).unwrap().len(), encoded.byte_len);
    }

    #[test]
    fn screenshot_validation_rejects_invalid_bounds() {
        assert!(
            ScreenshotRequest {
                max_width: Some(16),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            ScreenshotRequest {
                region: Some(ScreenshotRegion {
                    x: -1.0,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                }),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
