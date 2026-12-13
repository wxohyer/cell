//! Centralized visual metrics and interaction geometry theme for the Blueprint canvas.
//!
//! Replaces scattered hardcoded pixel/stroke constants in `blueprint_paint.rs` and
//! `blueprint_surface.rs` so painting, hit-testing, and future theme overrides share
//! one single source of truth.

use blueprint_editor::{NodeTemplate, PinType};
use eui::{Theme, ThemeMode, ThemePalette};
use math::Color32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlueprintCanvasTheme {
    pub node_header_height: f32,
    pub node_pin_top: f32,
    pub node_pin_gap: f32,
    pub interface_header_height: f32,
    pub interface_pin_top: f32,
    pub interface_pin_gap: f32,
    pub wire_min_segments: usize,
    pub wire_max_segments: usize,
    pub wire_target_segment_length: f32,
    pub wire_core_width: f32,
    pub wire_feather_width: f32,
    pub wire_feather_alpha_scale: f32,
    pub wire_ring_width: f32,
    pub min_canvas_zoom: f32,
    pub max_canvas_zoom: f32,
    pub disconnect_icon_half_size: f32,
}

impl BlueprintCanvasTheme {
    pub const DEFAULT: Self = Self {
        node_header_height: 30.0,
        node_pin_top: 48.0,
        node_pin_gap: 24.0,
        interface_header_height: 54.0,
        interface_pin_top: 76.0,
        interface_pin_gap: 28.0,
        wire_min_segments: 24,
        wire_max_segments: 96,
        wire_target_segment_length: 10.0,
        wire_core_width: 2.05,
        wire_feather_width: 2.75,
        wire_feather_alpha_scale: 0.42,
        wire_ring_width: 2.0,
        min_canvas_zoom: 0.1,
        max_canvas_zoom: 8.0,
        disconnect_icon_half_size: 9.0,
    };
}

impl Default for BlueprintCanvasTheme {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// 保留深色画布原有的逐项配色。浅色画布从当前视图取得调色板，
/// 静态网格、拖动重绘与端点反馈共享相同的颜色来源。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CanvasColors(pub(crate) Option<ThemePalette>);

impl CanvasColors {
    pub(crate) fn from_theme(theme: &Theme) -> Self {
        Self((theme.mode == ThemeMode::Light).then_some(theme.palette))
    }

    pub(crate) fn surface(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.surface)
    }
    pub(crate) fn field(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.field)
    }
    pub(crate) fn elevated(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.elevated)
    }
    pub(crate) fn border(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.border)
    }
    pub(crate) fn outline(self, dark: Color32) -> Color32 {
        self.0
            .map_or(dark, |p| ThemePalette::blend(p.border, p.muted, 0.32))
    }
    pub(crate) fn text(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.text)
    }
    pub(crate) fn muted(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.muted)
    }
    pub(crate) fn accent(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.accent)
    }
    pub(crate) fn danger(self, dark: Color32) -> Color32 {
        self.0.map_or(dark, |p| p.danger)
    }
    pub(crate) fn tint(self, dark: Color32) -> Color32 {
        self.0
            .map_or(dark, |p| ThemePalette::blend(dark, p.text, 0.34))
    }
    pub(crate) fn selection(self, dark: Color32) -> Color32 {
        self.0
            .map_or(dark, |p| ThemePalette::blend(p.surface, p.accent, 0.12))
    }
    pub(crate) fn shadow(self, dark_alpha: u8) -> Color32 {
        self.0.map_or_else(
            || Color32::from_rgba_unmultiplied(0, 0, 0, dark_alpha),
            |p| p.text.with_alpha(34),
        )
    }
    pub(crate) fn header(self, template: NodeTemplate, enabled: bool) -> Color32 {
        let tint = crate::blueprint_paint::template_color(template, enabled);
        self.0.map_or(tint, |p| {
            if enabled {
                ThemePalette::blend(p.surface, tint, 0.24)
            } else {
                p.elevated
            }
        })
    }
    pub(crate) fn pin(self, data_type: PinType) -> Color32 {
        let tint = crate::blueprint_paint::pin_color(data_type);
        self.0.map_or(tint, |p| {
            if data_type == PinType::Flow {
                p.muted
            } else {
                ThemePalette::blend(tint, p.text, 0.26)
            }
        })
    }
}

/// 这几个输入框自定字号和内边距。只刷新主题样式，保留光标和正在编辑的值。
pub(crate) fn theme_input(input: &mut eui::TextInput, theme: &Theme) {
    let old = input.style();
    let style = eui::TextInputStyle {
        font_size: old.font_size,
        padding: old.padding,
        min_size: old.min_size,
        ..eui::TextInputStyle::from_theme(theme)
    };
    if *old != style {
        *input.style_mut() = style;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::Widget;

    #[test]
    fn dynamically_mounted_member_grids_use_the_requested_theme_before_first_paint() {
        fn check_grid(widget: &mut dyn Widget, theme: Theme) -> bool {
            if widget.as_any().is::<eui::TreeGrid>() {
                widget.layout(math::Vec2::ZERO, math::Vec2::new(340., 180.));
                let mut font = eui::FontAtlas::default();
                let mut renderer = eui::Renderer::new(&mut font, None);
                widget.render(&mut renderer);
                let mesh = renderer.into_mesh();
                assert!(mesh.vertices.iter().any(|v| v.color == theme.palette.field));
                assert!(mesh.glyphs.iter().any(|g| g.color == theme.palette.text));
                return true;
            }
            let mut found = false;
            widget.visit_children_mut(&mut |child| found |= check_grid(child, theme));
            found
        }

        let theme = Theme::light();
        for mut root in [
            crate::member_variables::MemberVariablesPanel::new(&theme).0,
            crate::member_functions::MemberFunctionsPanel::new(&theme).0,
        ] {
            assert!(check_grid(root.as_mut(), theme));
            Theme::default().apply_to_subtree(root.as_mut());
            assert!(check_grid(root.as_mut(), Theme::default()));
        }
    }
}
