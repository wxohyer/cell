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
        let blend = eui::ThemePalette::blend;
        let rgb = Color32::from_rgb;
        let choose = |dark, day| if light { day } else { dark };
        // 测距与吸附共用玫红，和蓝色选择、红色删除命令区分。
        let guide = blend(p.danger, p.accent, 0.22);
        Self {
            background: choose(rgb(28, 30, 35), p.canvas),
            panel: choose(rgb(28, 30, 35), p.surface),
            title: choose(rgb(225, 228, 235), p.text),
            row_text: choose(rgb(187, 194, 206), p.muted),
            row_selection: choose(rgb(48, 66, 93), p.selection_surface()),
            minor: choose(rgb(46, 53, 64).with_alpha(120), p.border.with_alpha(64)),
            major: choose(rgb(66, 77, 93).with_alpha(170), p.border.with_alpha(132)),
            axis: choose(rgb(71, 124, 169).with_alpha(190), p.accent.with_alpha(80)),
            ruler: choose(rgb(31, 35, 43), p.field),
            ruler_line: choose(rgb(76, 87, 103).with_alpha(180), p.border),
            tick: choose(rgb(136, 148, 166).with_alpha(190), p.muted.with_alpha(168)),
            ruler_text: choose(rgb(160, 171, 188), p.muted),
            root: choose(rgb(109, 126, 149), blend(p.border, p.muted, 0.40)),
            container: choose(rgb(122, 142, 168).with_alpha(145), p.muted.with_alpha(145)),
            accent: choose(rgb(86, 157, 255), p.accent),
            handle_fill: choose(rgb(245, 248, 255), p.surface),
            handle_stroke: choose(rgb(56, 132, 244), p.accent),
            guide: choose(rgb(255, 92, 138), guide),
            measurement: choose(rgb(255, 84, 118), guide),
            measurement_fill: choose(rgb(28, 22, 30).with_alpha(236), p.surface),
            measurement_text: choose(rgb(255, 228, 234), guide),
            drag_shadow: choose(Color32::black().with_alpha(88), p.text.with_alpha(34)),
            label_fill: choose(rgb(24, 29, 38), p.surface),
            label_text: choose(rgb(235, 240, 248), p.text),
            tooltip_text: choose(rgb(232, 238, 248), p.text),
            toolbar_separator: choose(rgb(76, 88, 106).with_alpha(160), p.border),
            toolbar_icon: choose(rgb(190, 200, 214), p.muted),
            toolbar_text: choose(rgb(198, 208, 222), p.text),
            toolbar_hover: choose(rgb(238, 244, 255), p.accent),
            menu_separator: choose(rgb(76, 88, 106).with_alpha(150), p.border),
            menu_text: choose(rgb(214, 222, 234), p.text),
            menu_disabled: choose(rgb(112, 122, 138), blend(p.muted, p.surface, 0.32)),
            menu_hover: choose(rgb(240, 246, 255), p.accent),
            menu_danger: choose(rgb(242, 126, 136), p.danger),
            menu_danger_hover: choose(rgb(255, 200, 206), p.danger),
            input_fill: choose(rgb(22, 27, 36).with_alpha(248), p.surface),
            input_text: choose(rgb(240, 244, 252), p.text),
            input_selection: choose(rgb(86, 157, 255).with_alpha(96), p.accent.with_alpha(58)),
            preedit: choose(rgb(138, 192, 255), p.accent),
            caret: choose(rgb(240, 246, 255), p.text),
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
        }
    }

    pub fn draw_panel(&self, r: &mut Renderer, rect: Rect, menu: bool) {
        if self.light {
            r.draw_rounded_rect_with_shadow(
                rect,
                self.radius,
                Some(self.palette.surface),
                Some(StrokeStyle::new(self.palette.border, 1.0)),
                Some(eui::Shadow {
                    offset: Vec2::new(0.0, 2.0),
                    spread: 0.0,
                    blur: 8.0,
                    color: self.palette.text.with_alpha(36),
                }),
            );
            return;
        }
        if menu {
            let offset = Vec2::new(2.0, 4.0);
            r.draw_rect(
                Rect::from_min_max(rect.min + offset, rect.max + offset),
                Some(Color32::black().with_alpha(90)),
                None,
            );
        }
        r.draw_rect(
            rect,
            Some(Color32::from_rgb(28, 33, 42).with_alpha(if menu { 246 } else { 238 })),
            Some(StrokeStyle::new(
                Color32::from_rgb(86, 102, 126).with_alpha(if menu { 200 } else { 190 }),
                1.0,
            )),
        );
    }

    pub fn draw_hover(&self, r: &mut Renderer, rect: Rect, danger: bool) {
        if self.light {
            let ink = if danger {
                self.palette.danger
            } else {
                self.accent
            };
            let fill = eui::ThemePalette::blend(self.palette.surface, ink, 0.10);
            r.draw_rounded_rect(rect, self.radius * 0.65, Some(fill), None);
            return;
        }
        let (fill, border) = if danger {
            (
                Color32::from_rgb(220, 76, 92),
                Color32::from_rgb(235, 96, 110),
            )
        } else {
            (self.accent, self.accent)
        };
        r.draw_rect(
            rect,
            Some(fill.with_alpha(64)),
            Some(StrokeStyle::new(border.with_alpha(190), 1.0)),
        );
    }
}
