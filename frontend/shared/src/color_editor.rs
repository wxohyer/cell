//! 各前端共用的 RGBA 本地候选值和保留式颜色控件同步。
//! 目标与修订租约由领域前端管理，明确确认后才提交一次 Command。
//! CSS 与蓝图沿用各自的非预乘 RGBA 约定；线性 RGB 作者字段在调色器边界转换为 sRGB。
use eui::{ColorPicker, DeclarativeUi, Label, TextInput, Theme, WidgetId};
use math::Color32;

pub const STYLES: &str = include_str!("../ui/color_editor.eui.css");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorSourceFormat {
    /// UI CSS 保留精确的 HEX/token/none 源码及既有 8 位编码。
    Css,
    /// 蓝图常量保留既有归一化 float4 源码与精度。
    NormalizedRgba,
}

/// 颜色编辑的本地基线、候选值与校验反馈，不持有作品目标、版本或写入端口。
#[derive(Clone, Debug)]
pub struct ColorEditController {
    pub baseline: String,
    pub candidate: String,
    pub rgba: [f32; 4],
    pub valid: bool,
    pub modified: bool,
    pub error: Option<String>,
    format: ColorSourceFormat,
}

/// 将调色器的 sRGB 字节还原为线性材质通道。
pub fn srgb_to_linear(v: u8) -> f64 {
    let v = f64::from(v) / 255.;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// 将线性通道转换为调色器显示的 sRGB 字节。
pub fn linear_to_srgb(v: f64) -> u8 {
    let v = v.clamp(0., 1.);
    ((if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    }) * 255.)
        .round() as u8
}

pub fn rgba8_to_normalized(rgba: [u8; 4]) -> [f32; 4] {
    rgba.map(|channel| f32::from(channel) / 255.)
}
pub fn normalized_to_color32(rgba: [f32; 4]) -> Color32 {
    let bytes = rgba.map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8);
    Color32::from_rgba_unmultiplied(bytes[0], bytes[1], bytes[2], bytes[3])
}
pub fn format_hex(rgba: [u8; 4]) -> String {
    let [r, g, b, a] = rgba;
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}
pub fn css_color(source: &str, theme: &Theme) -> Option<Color32> {
    let resolved = eui::declarative::StyleSource::parse(source)
        .resolve(theme)
        .ok()??;
    let value = resolved.trim();
    if value.eq_ignore_ascii_case("none") || value.eq_ignore_ascii_case("transparent") {
        return Some(Color32::transparent());
    }
    if !value.starts_with('#') || !matches!(value.len(), 7 | 9) {
        return None;
    }
    Color32::from_hex_str(value).ok()
}
pub fn parse_normalized_rgba(source: &str) -> Result<[f32; 4], String> {
    let parts = source.split(',').map(str::trim).collect::<Vec<_>>();
    if parts.len() != 4 {
        return Err("请输入四个 RGBA 数值，以逗号分隔".into());
    }
    parse_channels(
        [parts[0], parts[1], parts[2], parts[3]],
        ColorSourceFormat::NormalizedRgba,
    )
}
pub fn parse_channels(values: [&str; 4], format: ColorSourceFormat) -> Result<[f32; 4], String> {
    let mut result = [0.; 4];
    for (index, source) in values.into_iter().enumerate() {
        let value = source
            .trim()
            .parse::<f64>()
            .map_err(|_| "请输入有效 RGBA 数值")?;
        let byte_rgb = format == ColorSourceFormat::Css && index != 3;
        let max = if byte_rgb { 255. } else { 1. };
        if !value.is_finite() || !(0. ..=max).contains(&value) || (byte_rgb && value.fract() != 0.)
        {
            return Err(if format == ColorSourceFormat::Css {
                "RGB 必须为 0–255 的整数；Alpha 必须在 0–1 内"
            } else {
                "RGBA 必须为 0–1 内的有限数值"
            }
            .into());
        }
        result[index] = (value / max) as f32;
    }
    Ok(result)
}
fn float_source(rgba: [f32; 4]) -> String {
    rgba.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
impl ColorEditController {
    pub fn new(source: &str, format: ColorSourceFormat, theme: &Theme) -> Self {
        let rgba = match format {
            ColorSourceFormat::Css => {
                css_color(source, theme).map(|c| rgba8_to_normalized(c.to_rgba()))
            }
            ColorSourceFormat::NormalizedRgba => parse_normalized_rgba(source).ok(),
        }
        .unwrap_or_else(|| rgba8_to_normalized(theme.palette.accent.to_rgba()));
        Self {
            baseline: source.into(),
            candidate: source.into(),
            rgba,
            valid: true,
            modified: false,
            error: None,
            format,
        }
    }
    pub fn format(&self) -> ColorSourceFormat {
        self.format
    }
    pub fn color32(&self) -> Color32 {
        normalized_to_color32(self.rgba)
    }
    /// 仅表示本地候选值发生变化，不能当作项目或作者正文的脏标记。
    pub fn is_modified(&self) -> bool {
        self.modified
    }
    fn update(&mut self, rgba: [f32; 4], source: String) {
        self.rgba = rgba;
        self.candidate = source;
        self.valid = true;
        self.error = None;
        self.modified = self.candidate != self.baseline;
    }
    pub fn set_palette(&mut self, bytes: [u8; 4]) {
        let rgba = rgba8_to_normalized(bytes);
        let source = match self.format {
            ColorSourceFormat::Css => format_hex(bytes),
            ColorSourceFormat::NormalizedRgba => float_source(rgba),
        };
        self.update(rgba, source);
    }
    pub fn set_source(&mut self, source: &str, theme: &Theme) {
        let result = match self.format {
            ColorSourceFormat::Css => css_color(source, theme)
                .map(|c| rgba8_to_normalized(c.to_rgba()))
                .ok_or_else(|| "请输入 #RRGGBB、#RRGGBBAA、none 或有效主题 token".into()),
            ColorSourceFormat::NormalizedRgba => parse_normalized_rgba(source),
        };
        self.candidate = source.into();
        self.modified = self.candidate != self.baseline;
        match result {
            Ok(rgba) => {
                self.rgba = rgba;
                self.valid = true;
                self.error = None;
            }
            Err(error) => {
                self.valid = false;
                self.error = Some(error);
            }
        }
    }
    pub fn set_numeric(&mut self, values: [&str; 4]) {
        match parse_channels(values, self.format) {
            Ok(rgba) => {
                if self.format == ColorSourceFormat::Css {
                    // CSS 有意保留既有 8 位格式；float4 作者值不走此路径。
                    self.set_palette(normalized_to_color32(rgba).to_rgba());
                } else {
                    self.update(rgba, float_source(rgba));
                }
            }
            Err(error) => {
                self.valid = false;
                self.modified = true;
                self.error = Some(error);
            }
        }
    }
    pub fn set_none(&mut self) {
        self.update(
            [0.; 4],
            if self.format == ColorSourceFormat::Css {
                "none".into()
            } else {
                float_source([0.; 4])
            },
        );
    }
    pub fn channel_texts(&self) -> [String; 4] {
        if self.format == ColorSourceFormat::Css {
            let bytes = self.color32().to_rgba();
            [
                bytes[0].to_string(),
                bytes[1].to_string(),
                bytes[2].to_string(),
                format!("{:.3}", f64::from(bytes[3]) / 255.),
            ]
        } else {
            self.rgba.map(|channel| channel.to_string())
        }
    }
}

/// 调色板、源码、通道及错误控件的可选身份集合，用于同步已有界面而不另建控件树。
#[derive(Clone, Copy, Debug, Default)]
pub struct ColorEditorControls {
    pub palette: Option<WidgetId>,
    pub source: Option<WidgetId>,
    pub channels: [Option<WidgetId>; 4],
    pub error: Option<WidgetId>,
}
impl ColorEditorControls {
    /// 同步候选值，保留当前文字光标与灰色状态下的 HSV 色相。
    pub fn sync(
        &self,
        ui: &mut DeclarativeUi,
        candidate: &ColorEditController,
        except: Option<WidgetId>,
    ) {
        let texts = candidate.channel_texts();
        let focused = ui.runtime().scene().focused_widget();
        for (id, text) in self.channels.into_iter().zip(texts).chain([
            (self.source, candidate.candidate.clone()),
            (self.error, candidate.error.clone().unwrap_or_default()),
        ]) {
            if id == except || (id == focused && id != self.error) {
                continue;
            }
            if let Some(id) = id {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        if let Some(input) = widget.as_any_mut().downcast_mut::<TextInput>() {
                            if input.text() != text {
                                input.set_text_silent(&text);
                            }
                            input.clear_error();
                        } else if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                            label.set_text(text);
                        }
                    });
            }
        }
        if self.palette != except
            && let Some(id) = self.palette
        {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let picker = widget.as_any_mut().downcast_mut::<ColorPicker>().unwrap();
                    picker.set_inline_palette(true);
                    picker.set_color(candidate.color32());
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn float4_open_and_numeric_edit_preserve_precision_and_alpha() {
        let mut editor = ColorEditController::new(
            "0.12345679, 0.2, 0.3, 0.5",
            ColorSourceFormat::NormalizedRgba,
            &Theme::default(),
        );
        assert!(!editor.modified);
        assert_eq!(editor.candidate, "0.12345679, 0.2, 0.3, 0.5");
        editor.set_numeric(["0.12345679", "0.2", "0.3", "0.5"]);
        assert_eq!(editor.rgba, [0.12345679, 0.2, 0.3, 0.5]);
        assert_eq!(editor.rgba[3], 0.5);
        assert!(editor.valid);
    }
    #[test]
    fn css_keeps_tokens_until_edit_and_uses_existing_byte_alpha_encoding() {
        let mut editor = ColorEditController::new(
            "token(color.accent)",
            ColorSourceFormat::Css,
            &Theme::default(),
        );
        assert_eq!(editor.candidate, "token(color.accent)");
        assert!(!editor.modified);
        editor.set_numeric(["17", "24", "39", "0.5"]);
        assert_eq!(editor.candidate, "#11182780");
        assert_eq!(editor.color32().a(), 128);
    }
    #[test]
    fn opaque_and_transparent_boundaries_use_the_same_normalized_contract() {
        let mut editor = ColorEditController::new(
            "1, 0, 0, 1",
            ColorSourceFormat::NormalizedRgba,
            &Theme::default(),
        );
        assert_eq!(editor.color32().a(), 255);
        editor.set_palette([255, 0, 0, 0]);
        assert_eq!(editor.rgba, [1., 0., 0., 0.]);
        assert_eq!(editor.color32().to_rgba(), [255, 0, 0, 0]);
        editor.set_numeric(["0.1", "0.2", "0.3", "1"]);
        assert_eq!(editor.rgba, [0.1, 0.2, 0.3, 1.]);
    }
    #[test]
    fn invalid_channels_keep_previous_preview_and_do_not_become_valid_candidates() {
        let mut editor = ColorEditController::new(
            "1, 0, 0, 0",
            ColorSourceFormat::NormalizedRgba,
            &Theme::default(),
        );
        for invalid in ["NaN", "inf", "-0.1", "1.1"] {
            editor.set_numeric([invalid, "0", "0", "0"]);
            assert!(!editor.valid);
            assert_eq!(editor.rgba, [1., 0., 0., 0.]);
        }
        assert_eq!(editor.color32().a(), 0);
        editor.set_none();
        assert_eq!(editor.rgba, [0.; 4]);
        assert!(editor.valid);
    }
}
