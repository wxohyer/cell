//! 粒子生命周期曲线与颜色渐变条可视化控件（SizeCurveWidget & ColorRampWidget）。
use super::ui_helpers::rect_contains;
use cell_3d::effects::CurveKey;
use eui::{
    EventContext, PointerButton, PointerEventKind, Renderer, StrokeStyle, Theme, UiActionKind,
    UiActionValue, UiEvent, UiEventKind, Widget, WidgetId, WidgetInvalidation,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

/// 尺寸生命周期曲线预览与点击选帧控件。
pub struct SizeCurveWidget {
    id: WidgetId,
    bounds: Rect,
    keys: Vec<CurveKey<f64>>,
    selected: usize,
    palette: eui::ThemePalette,
    dirty: bool,
}

impl SizeCurveWidget {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            keys: Vec::new(),
            selected: 0,
            palette: Theme::default().palette,
            dirty: true,
        }
    }

    pub fn set_curve(&mut self, keys: &[CurveKey<f64>], selected: usize) {
        if self.keys.as_slice() != keys || self.selected != selected {
            self.keys = keys.to_vec();
            self.selected = selected;
            self.dirty = true;
        }
    }

    fn plot_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min + Vec2::new(8., 16.),
            self.bounds.max - Vec2::new(8., 10.),
        )
    }

    fn max_value(&self) -> f64 {
        self.keys.iter().map(|k| k.value).fold(0.5_f64, f64::max)
    }

    fn key_point(&self, plot: Rect, max_v: f64, k: &CurveKey<f64>) -> Vec2 {
        let x = plot.min.x + k.u.clamp(0., 1.) as f32 * plot.width();
        let y = plot.max.y - (k.value / max_v).clamp(0., 1.) as f32 * plot.height();
        Vec2::new(x, y)
    }
}

impl Default for SizeCurveWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SizeCurveWidget {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(220., 84.)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x.max(120.), origin.y + 84.),
        );
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.kind != PointerEventKind::Down || pointer.button != PointerButton::Primary {
            return;
        }
        if !rect_contains(self.bounds, pointer.position) || self.keys.is_empty() {
            return;
        }
        let plot = self.plot_rect();
        let max_v = self.max_value();
        let best = self
            .keys
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let p = self.key_point(plot, max_v, k);
                (i, (p - pointer.position).length())
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, dist)) = best
            && dist <= 22.
        {
            ctx.emit_action_value(
                UiActionKind::SelectionChanged,
                UiActionValue::Selection { index, key: None },
            );
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        let palette = self.palette;
        if self.bounds.width() <= 4. || self.bounds.height() <= 4. {
            return;
        }
        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(4.),
            Some(palette.field),
            Some(StrokeStyle::new(palette.border, 1.)),
        );
        let plot = self.plot_rect();
        if plot.width() <= 4. || plot.height() <= 4. {
            return;
        }
        let max_v = self.max_value();
        renderer.draw_text(
            self.bounds.min + Vec2::new(8., 3.),
            &format!("Size 曲线 · 峰值 {max_v:.2}"),
            palette.muted,
            10.,
            None,
        );
        let grid_color = palette.border;
        for frac in [0.25_f32, 0.5, 0.75] {
            let x = plot.min.x + plot.width() * frac;
            renderer.draw_polyline(
                &[Vec2::new(x, plot.min.y), Vec2::new(x, plot.max.y)],
                StrokeStyle::new(grid_color, 1.),
                false,
            );
        }
        let mid_y = plot.min.y + plot.height() * 0.5;
        renderer.draw_polyline(
            &[Vec2::new(plot.min.x, mid_y), Vec2::new(plot.max.x, mid_y)],
            StrokeStyle::new(grid_color, 1.),
            false,
        );
        if self.keys.len() >= 2 {
            let pts: Vec<Vec2> = self
                .keys
                .iter()
                .map(|k| self.key_point(plot, max_v, k))
                .collect();
            renderer.draw_polyline_aa(&pts, StrokeStyle::new(palette.accent, 2.));
            for (i, pt) in pts.iter().enumerate() {
                let is_sel = i == self.selected;
                renderer.draw_circle(
                    *pt,
                    if is_sel { 5. } else { 3.5 },
                    Some(if is_sel {
                        palette.warning
                    } else {
                        palette.accent
                    }),
                    Some(StrokeStyle::new(palette.field, 1.5)),
                );
            }
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.palette != theme.palette {
            self.palette = theme.palette;
            self.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for SizeCurveWidget {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

/// 颜色生命周期渐变条预览与点击选停靠点控件。
pub struct ColorRampWidget {
    id: WidgetId,
    bounds: Rect,
    keys: Vec<CurveKey<[f64; 4]>>,
    selected: usize,
    palette: eui::ThemePalette,
    dirty: bool,
}

impl ColorRampWidget {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            keys: Vec::new(),
            selected: 0,
            palette: Theme::default().palette,
            dirty: true,
        }
    }

    pub fn set_ramp(&mut self, keys: &[CurveKey<[f64; 4]>], selected: usize) {
        if self.keys.as_slice() != keys || self.selected != selected {
            self.keys = keys.to_vec();
            self.selected = selected;
            self.dirty = true;
        }
    }

    fn strip_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min + Vec2::new(6., 4.),
            Vec2::new(self.bounds.max.x - 6., self.bounds.min.y + 22.),
        )
    }
}

impl Default for ColorRampWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ColorRampWidget {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(220., 38.)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x.max(120.), origin.y + 38.),
        );
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if pointer.kind != PointerEventKind::Down || pointer.button != PointerButton::Primary {
            return;
        }
        if !rect_contains(self.bounds, pointer.position) || self.keys.is_empty() {
            return;
        }
        let strip = self.strip_rect();
        if strip.width() <= 1. {
            return;
        }
        let u = ((pointer.position.x - strip.min.x) / strip.width()).clamp(0., 1.) as f64;
        if let Some((index, _)) = self
            .keys
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1.u - u).abs().total_cmp(&(b.1.u - u).abs()))
        {
            ctx.emit_action_value(
                UiActionKind::SelectionChanged,
                UiActionValue::Selection { index, key: None },
            );
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        let palette = self.palette;
        if self.bounds.width() <= 4. || self.bounds.height() <= 4. {
            return;
        }
        let strip = self.strip_rect();
        if strip.width() <= 4. || strip.height() <= 4. {
            return;
        }
        renderer.draw_color_picker_checkerboard_rounded(
            strip,
            6.,
            palette.border,
            palette.elevated,
            4.,
        );
        if !self.keys.is_empty() {
            let stops: Vec<(f32, Color32)> = self
                .keys
                .iter()
                .take(16)
                .map(|k| (k.u.clamp(0., 1.) as f32, linear_rgba_to_color32(k.value)))
                .collect();
            renderer.draw_linear_gradient_rounded(strip, &stops, 90., 4.);
        }
        renderer.draw_rounded_rect(
            strip,
            CornerRadii::same(4.),
            None,
            Some(StrokeStyle::new(palette.border, 1.)),
        );
        let marker_y = strip.max.y + 8.;
        for (i, k) in self.keys.iter().enumerate() {
            let x = strip.min.x + k.u.clamp(0., 1.) as f32 * strip.width();
            let is_sel = i == self.selected;
            renderer.draw_circle(
                Vec2::new(x, marker_y),
                if is_sel { 5. } else { 3.5 },
                Some(linear_rgba_to_color32(k.value)),
                Some(StrokeStyle::new(
                    if is_sel {
                        palette.warning
                    } else {
                        palette.text
                    },
                    if is_sel { 2. } else { 1. },
                )),
            );
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.palette != theme.palette {
            self.palette = theme.palette;
            self.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for ColorRampWidget {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

fn linear_rgba_to_color32(rgba: [f64; 4]) -> Color32 {
    let to_srgb = |c: f64| -> u8 {
        let clamped = c.clamp(0., 1.);
        let srgb = if clamped <= 0.0031308 {
            clamped * 12.92
        } else {
            1.055 * clamped.powf(1. / 2.4) - 0.055
        };
        (srgb * 255.).round().clamp(0., 255.) as u8
    };
    Color32::from_rgba_unmultiplied(
        to_srgb(rgba[0]),
        to_srgb(rgba[1]),
        to_srgb(rgba[2]),
        (rgba[3].clamp(0., 1.) * 255.).round() as u8,
    )
}
