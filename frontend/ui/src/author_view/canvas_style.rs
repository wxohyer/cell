//! 作者画布的辅助图层。每次绘制从当前主题派生，不覆盖内层作品的样式。
use super::*;

pub(super) struct CanvasStyle {
    pub background: Color32,
    pub panel: Color32,
    pub title: Color32,
    pub row_text: Color32,
    pub row_selection: Color32,
    pub minor: Color32,
    pub major: Color32,
    pub axis: Color32,
    pub ruler: Color32,
    pub ruler_line: Color32,
    pub tick: Color32,
    pub ruler_text: Color32,
    pub root: Color32,
    pub container: Color32,
    pub accent: Color32,
    pub handle_fill: Color32,
    pub handle_stroke: Color32,
    pub duplicate: Color32,
    pub toggle: Color32,
    pub contain: Color32,
    pub deselect: Color32,
    pub guide: Color32,
    pub measurement: Color32,
    pub measurement_fill: Color32,
    pub measurement_text: Color32,
    pub drag_shadow: Color32,
    pub label_fill: Color32,
    pub label_text: Color32,
    pub tooltip_text: Color32,
    pub toolbar_separator: Color32,
    pub toolbar_icon: Color32,
    pub toolbar_text: Color32,
    pub toolbar_hover: Color32,
    pub menu_separator: Color32,
    pub menu_text: Color32,
    pub menu_disabled: Color32,
    pub menu_hover: Color32,
    pub menu_danger: Color32,
    pub menu_danger_hover: Color32,
    pub input_fill: Color32,
    pub input_text: Color32,
    pub input_selection: Color32,
    pub preedit: Color32,
    pub caret: Color32,
    light: bool,
    palette: eui::ThemePalette,
    radius: f32,
}

impl CanvasStyle {
    pub fn new(theme: &eui::Theme) -> Self {
        let light = theme.mode == eui::ThemeMode::Light;
        let p = theme.palette;
        let (minor, major) = editor_ui_shared::canvas_grid_inks(theme.mode, p);
        let blend = eui::ThemePalette::blend;
        let rgb = Color32::from_rgb;
        let choose = |dark, day| if light { day } else { dark };
        // 测距与吸附共用玫红，和蓝色选择、红色删除命令区分。
        let guide = blend(p.danger, p.accent, 0.22);
        Self {
            background: p.canvas,
            panel: p.surface,
            title: p.text,
            row_text: p.muted,
            row_selection: p.selection_surface(),
            minor,
            major,
            axis: p.accent.with_alpha(if light { 80 } else { 56 }),
            ruler: choose(p.surface, p.field),
            ruler_line: p.border,
            tick: p.muted.with_alpha(168),
            ruler_text: p.muted,
            root: blend(p.border, p.muted, 0.40),
            container: p.muted.with_alpha(145),
            accent: p.accent,
            handle_fill: p.surface,
            handle_stroke: p.accent,
            duplicate: choose(p.success, rgb(46, 204, 150)),
            toggle: choose(p.warning, rgb(245, 176, 65)),
            contain: choose(p.success, rgb(64, 196, 170)),
            deselect: choose(p.danger, rgb(255, 112, 112)),
            guide,
            measurement: guide,
            measurement_fill: p.surface,
            measurement_text: guide,
            drag_shadow: choose(Color32::black().with_alpha(88), p.text.with_alpha(34)),
            label_fill: p.surface,
            label_text: p.text,
            tooltip_text: p.text,
            toolbar_separator: p.border,
            toolbar_icon: p.muted,
            toolbar_text: p.text,
            toolbar_hover: p.accent,
            menu_separator: p.border,
            menu_text: p.text,
            menu_disabled: blend(p.muted, p.surface, 0.32),
            menu_hover: p.accent,
            menu_danger: p.danger,
            menu_danger_hover: p.danger,
            input_fill: choose(p.field, p.surface),
            input_text: p.text,
            input_selection: p.accent.with_alpha(58),
            preedit: p.accent,
            caret: p.text,
            light,
            palette: p,
            radius: theme.metrics.corner_radius,
        }
    }

    pub fn draw_artboard(&self, r: &mut Renderer, rect: Rect) {
        if self.light {
            r.draw_rounded_rect_with_shadow(
                rect,
                0.,
                Some(eui::ThemePalette::blend(
                    self.palette.surface,
                    self.palette.field,
                    0.4,
                )),
                None,
                Some(eui::Shadow {
                    offset: Vec2::new(0., 3.),
                    spread: 0.,
                    blur: 12.,
                    color: self.palette.text.with_alpha(24),
                }),
            );
        } else {
            r.draw_rect(rect, Some(self.palette.field), None);
        }
    }

    pub fn draw_panel(&self, r: &mut Renderer, rect: Rect, menu: bool) {
        let shadow = if self.light {
            self.palette.text.with_alpha(36)
        } else {
            Color32::black().with_alpha(if menu { 88 } else { 60 })
        };
        r.draw_rounded_rect_with_shadow(
            rect,
            self.radius,
            Some(self.palette.surface),
            Some(StrokeStyle::new(self.palette.border, 1.0)),
            Some(eui::Shadow {
                offset: Vec2::new(0.0, 2.0),
                spread: 0.0,
                blur: 8.0,
                color: shadow,
            }),
        );
    }

    pub fn draw_hover(&self, r: &mut Renderer, rect: Rect, danger: bool) {
        let ink = if danger {
            self.palette.danger
        } else {
            self.accent
        };
        let fill = eui::ThemePalette::blend(self.palette.surface, ink, 0.10);
        r.draw_rounded_rect(rect, self.radius * 0.65, Some(fill), None);
    }
}
