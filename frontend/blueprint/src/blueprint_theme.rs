//! Centralized visual metrics and interaction geometry theme for the Blueprint canvas.
//!
//! Replaces scattered hardcoded pixel/stroke constants in `blueprint_paint.rs` and
//! `blueprint_surface.rs` so painting, hit-testing, and future theme overrides share
//! one single source of truth.

use blueprint_editor::{NodeTemplate, PinType};
use eui::{Theme, ThemeMode, ThemePalette};
use math::Color32;

mod type_palette;
pub use type_palette::BlueprintTypePalette;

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

/// 两种模式都使用工作台调色板。平移缓存、动态重绘和控件共享同一组颜色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CanvasColors {
    pub(crate) mode: ThemeMode,
    pub(crate) palette: ThemePalette,
}

impl Default for CanvasColors {
    fn default() -> Self {
        Self::from_theme(&Theme::dark())
    }
}

impl CanvasColors {
    pub(crate) fn from_theme(theme: &Theme) -> Self {
        Self {
            mode: theme.mode,
            palette: theme.palette,
        }
    }

    /// 为需要独立明暗配色的调试与过渡效果选色。
    pub(crate) fn effect(self, dark: Color32, light: Color32) -> Color32 {
        match self.mode {
            ThemeMode::Dark => dark,
            ThemeMode::Light => light,
        }
    }

    pub(crate) fn outline(self) -> Color32 {
        let strength = match self.mode {
            ThemeMode::Dark => 0.12,
            ThemeMode::Light => 0.32,
        };
        ThemePalette::blend(self.palette.border, self.palette.muted, strength)
    }

    pub(crate) fn tint(self, color: Color32) -> Color32 {
        match self.mode {
            ThemeMode::Dark => ThemePalette::blend(color, self.palette.text, 0.12),
            ThemeMode::Light => ThemePalette::blend(color, self.palette.text, 0.34),
        }
    }

    pub(crate) fn selection(self) -> Color32 {
        match self.mode {
            ThemeMode::Dark => self.palette.selection_surface(),
            ThemeMode::Light => {
                ThemePalette::blend(self.palette.surface, self.palette.accent, 0.12)
            }
        }
    }

    pub(crate) fn shadow(self, dark_alpha: u8) -> Color32 {
        match self.mode {
            ThemeMode::Dark => Color32::from_rgba_unmultiplied(0, 0, 0, dark_alpha),
            ThemeMode::Light => self.palette.text.with_alpha(34),
        }
    }

    pub(crate) fn header(self, template: NodeTemplate, enabled: bool) -> Color32 {
        if enabled {
            crate::blueprint_paint::template_tint(template, self.mode)
        } else {
            self.palette.elevated
        }
    }

    pub(crate) fn pin(self, data_type: PinType) -> Color32 {
        BlueprintTypePalette::marker(data_type).color(self.mode)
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
    fn node_titles_keep_contrast_on_all_template_headers() {
        for theme in [Theme::dark(), Theme::light()] {
            let colors = CanvasColors::from_theme(&theme);
            for template in NodeTemplate::ALL {
                for (enabled, ink) in [(true, theme.palette.text), (false, theme.palette.muted)] {
                    let header = colors.header(template, enabled);
                    assert!(
                        eui::contrast_ratio(ink, header) >= 4.5,
                        "{template:?} on {header:?}"
                    );
                }
            }
        }
    }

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
