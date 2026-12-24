use eui::{
    OverlayDescriptor, OverlayDismissPolicy, OverlayKind, OverlayPointerPolicy, Renderer,
    StrokeStyle, Theme, Widget, WidgetId, WidgetInvalidation,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StatSnapshot {
    pub fps: f64,
    pub frame_interval_ms: f64,
    pub cpu_frame_ms: f64,
    pub ui_draw_calls: u64,
    pub ui_vertices: u64,
    pub ui_indices: u64,
    pub ui_primitive_ranges: u64,
    pub ui_submitted_triangles: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ActiveStatGroups {
    pub fps: bool,
    pub drawcalls: bool,
}

impl ActiveStatGroups {
    pub fn any(self) -> bool {
        self.fps || self.drawcalls
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatOverlayStyle {
    pub width: f32,
    pub panel_gap: f32,
    pub background: Color32,
    pub border: Color32,
    pub title: Color32,
    pub label: Color32,
    pub value: Color32,
}

impl Default for StatOverlayStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl StatOverlayStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            width: 252.0,
            panel_gap: 8.0,
            background: theme.palette.elevated,
            border: theme.palette.border,
            title: theme.palette.accent,
            label: theme.palette.muted,
            value: theme.palette.text,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StatOverlayStylePatch {
    pub width: Option<f32>,
    pub panel_gap: Option<f32>,
    pub background: Option<Color32>,
    pub border: Option<Color32>,
    pub title: Option<Color32>,
    pub label: Option<Color32>,
    pub value: Option<Color32>,
}

impl StatOverlayStylePatch {
    pub(crate) fn apply_to(self, style: &mut StatOverlayStyle) {
        if let Some(value) = self.width {
            style.width = value.max(120.0);
        }
        if let Some(value) = self.panel_gap {
            style.panel_gap = value.max(0.0);
        }
        if let Some(value) = self.background {
            style.background = value;
        }
        if let Some(value) = self.border {
            style.border = value;
        }
        if let Some(value) = self.title {
            style.title = value;
        }
        if let Some(value) = self.label {
            style.label = value;
        }
        if let Some(value) = self.value {
            style.value = value;
        }
    }

    pub(crate) fn merge(&mut self, newer: Self) {
        if newer.width.is_some() {
            self.width = newer.width;
        }
        if newer.panel_gap.is_some() {
            self.panel_gap = newer.panel_gap;
        }
        if newer.background.is_some() {
            self.background = newer.background;
        }
        if newer.border.is_some() {
            self.border = newer.border;
        }
        if newer.title.is_some() {
            self.title = newer.title;
        }
        if newer.label.is_some() {
            self.label = newer.label;
        }
        if newer.value.is_some() {
            self.value = newer.value;
        }
    }
}

pub struct StatOverlay {
    id: WidgetId,
    bounds: Rect,
    active: ActiveStatGroups,
    snapshot: StatSnapshot,
    rate_label: String,
    // The intrinsic width consumed by layout can differ from constrained bounds.
    layout_intrinsic_width: f32,
    style: StatOverlayStyle,
    style_patch: StatOverlayStylePatch,
    theme_managed: bool,
    dirty: bool,
}

impl StatOverlay {
    pub fn new() -> Self {
        Self::themed(StatOverlayStyle::from_theme(&Theme::default()), true)
    }

    pub fn with_style(style: StatOverlayStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: StatOverlayStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            active: ActiveStatGroups::default(),
            snapshot: StatSnapshot::default(),
            rate_label: "FPS".to_owned(),
            layout_intrinsic_width: style.width,
            style,
            style_patch: StatOverlayStylePatch::default(),
            theme_managed,
            dirty: true,
        }
    }

    pub(crate) fn declarative_patch_state(&self) -> (StatOverlayStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn apply_style_patch(&mut self, patch: StatOverlayStylePatch) {
        self.style_patch.merge(patch);
        patch.apply_to(&mut self.style);
        self.layout_intrinsic_width = self.style.width;
        self.dirty = true;
    }

    pub fn set_stats(&mut self, active: ActiveStatGroups, snapshot: StatSnapshot) {
        let visible_change = self.active != active || (active.any() && self.snapshot != snapshot);
        self.active = active;
        self.snapshot = snapshot;
        self.dirty |= visible_change;
    }

    pub fn active(&self) -> ActiveStatGroups {
        self.active
    }

    pub fn snapshot(&self) -> StatSnapshot {
        self.snapshot
    }

    pub fn set_rate_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.rate_label != label {
            self.rate_label = label;
            self.dirty = true;
        }
    }

    pub fn rate_label(&self) -> &str {
        &self.rate_label
    }

    pub fn style(&self) -> &StatOverlayStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut StatOverlayStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }

    fn render_panel(
        &self,
        renderer: &mut Renderer,
        top: f32,
        height: f32,
        title: &str,
        rows: &[(&str, String)],
    ) {
        let rect = Rect::from_min_max(
            Vec2::new(self.bounds.min.x, top),
            Vec2::new(self.bounds.max.x, top + height),
        );
        renderer.draw_rounded_rect(
            rect,
            CornerRadii::same(3.0),
            Some(self.style.background),
            Some(StrokeStyle::new(self.style.border, 1.0)),
        );
        renderer.draw_text(
            rect.min + Vec2::new(10.0, 8.0),
            title,
            self.style.title,
            10.0,
            None,
        );
        for (index, (label, value)) in rows.iter().enumerate() {
            let y = rect.min.y + 29.0 + index as f32 * 19.0;
            renderer.draw_text(
                Vec2::new(rect.min.x + 10.0, y),
                label,
                self.style.label,
                10.0,
                None,
            );
            renderer.draw_text(
                Vec2::new(rect.min.x + 132.0, y),
                value,
                self.style.value,
                10.5,
                None,
            );
        }
    }
}

impl Default for StatOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for StatOverlay {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.style.width, 238.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        self.layout_intrinsic_width = self.style.width;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.active.any() {
            return;
        }
        let mut top = self.bounds.min.y;
        if self.active.fps {
            self.render_panel(
                renderer,
                top,
                96.0,
                if self.rate_label == "FPS" {
                    "STAT FPS"
                } else {
                    "STAT REDRAW"
                },
                &[
                    (
                        self.rate_label.as_str(),
                        format!("{:.1}", self.snapshot.fps),
                    ),
                    (
                        "Frame interval",
                        format!("{:.2} ms", self.snapshot.frame_interval_ms),
                    ),
                    ("CPU frame", format!("{:.2} ms", self.snapshot.cpu_frame_ms)),
                ],
            );
            top += 96.0 + self.style.panel_gap;
        }
        if self.active.drawcalls {
            self.render_panel(
                renderer,
                top,
                134.0,
                "STAT DRAWCALLS · EUI",
                &[
                    ("Draw calls", self.snapshot.ui_draw_calls.to_string()),
                    ("Vertices", compact_count(self.snapshot.ui_vertices)),
                    ("Indices", compact_count(self.snapshot.ui_indices)),
                    (
                        "Primitive ranges",
                        self.snapshot.ui_primitive_ranges.to_string(),
                    ),
                    (
                        "Triangles submitted",
                        compact_count(self.snapshot.ui_submitted_triangles),
                    ),
                ],
            );
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.style.width != self.layout_intrinsic_width {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = StatOverlayStyle::from_theme(theme);
            self.style_patch.apply_to(&mut self.style);
            self.layout_intrinsic_width = self.style.width;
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
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
}

impl eui::WidgetSurface for StatOverlay {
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

impl eui::OverlayWidget for StatOverlay {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.active.any().then_some(OverlayDescriptor {
            kind: OverlayKind::CustomTransient,
            bounds: self.bounds,
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }
}

fn compact_count(value: u64) -> String {
    if value >= 1_000_000 {
        format!("{:.2} M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{:.1} K", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use eui::{OverlayWidget, WidgetExt};
    use super::*;

    #[test]
    fn intrinsic_width_relayouts_auto_parent_while_colors_and_data_only_paint() {
        // The narrow case verifies that a clamped actual width is not mistaken
        // for an unconsumed intrinsic width on every later statistics update.
        for parent_width in [800., 300.] {
            let mut overlay = StatOverlay::new();
            let active = ActiveStatGroups {
                fps: true,
                drawcalls: false,
            };
            overlay.set_stats(active, StatSnapshot::default());
            let id = overlay.id();
            let mut row = eui::HBox::new();
            row.set_padding(Vec2::ZERO);
            row.set_spacing(0.);
            row.add_child(Box::new(overlay));
            let mut scene = eui::UiScene::new(row);
            let size = Vec2::new(parent_width, 300.);
            let initial = scene.update(size, eui::UiInput::default());
            let initial_overlay = initial
                .overlay_mesh
                .as_ref()
                .expect("portalled StatOverlay emits overlay_mesh");
            assert_eq!(scene.with_widget(id, Widget::bounds).unwrap().width(), 252.);
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let overlay = widget.as_any_mut().downcast_mut::<StatOverlay>().unwrap();
                overlay.style_mut().width = 400.;
                assert_eq!(overlay.invalidation(), WidgetInvalidation::Layout);
                // Cleaning a hidden/unpainted node must not consume geometry debt.
                overlay.mark_clean();
                assert!(overlay.is_dirty());
                assert_eq!(overlay.invalidation(), WidgetInvalidation::Layout);
            });
            let width = scene.update(size, eui::UiInput::default());
            assert_eq!(width.timings.layout_passes, 1);
            let width_overlay = width
                .overlay_mesh
                .as_ref()
                .expect("portalled StatOverlay emits overlay_mesh");
            assert_ne!(width_overlay.vertices, initial_overlay.vertices);
            assert_eq!(
                scene.with_widget(id, Widget::bounds).unwrap().width(),
                400_f32.min(parent_width)
            );
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let overlay = widget.as_any_mut().downcast_mut::<StatOverlay>().unwrap();
                overlay.style_mut().background = Color32::from_rgb(11, 53, 97);
                assert_eq!(overlay.invalidation(), WidgetInvalidation::Paint);
            });
            let color = scene.update(size, eui::UiInput::default());
            assert_eq!(color.timings.layout_passes, 0);
            let color_overlay = color
                .overlay_mesh
                .as_ref()
                .expect("portalled StatOverlay emits overlay_mesh");
            assert_ne!(color_overlay.vertices, width_overlay.vertices);
            let snapshot = StatSnapshot {
                fps: 96.,
                cpu_frame_ms: 2.5,
                ..Default::default()
            };
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let overlay = widget.as_any_mut().downcast_mut::<StatOverlay>().unwrap();
                overlay.set_stats(active, snapshot);
                assert_eq!(overlay.invalidation(), WidgetInvalidation::Paint);
            });
            let data = scene.update(size, eui::UiInput::default());
            assert_eq!(data.timings.layout_passes, 0);
            assert!(data.mesh_changed);
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let overlay = widget.as_any_mut().downcast_mut::<StatOverlay>().unwrap();
                overlay.set_stats(active, snapshot);
                assert_eq!(overlay.invalidation(), WidgetInvalidation::Clean);
                overlay.style_mut().width = 400.;
                assert_eq!(overlay.invalidation(), WidgetInvalidation::Paint);
            });
            let same_width = scene.update(size, eui::UiInput::default());
            assert_eq!(same_width.timings.layout_passes, 0);
            assert_eq!(
                scene.with_widget(id, Widget::bounds).unwrap().width(),
                400_f32.min(parent_width)
            );
        }
    }

    #[test]
    fn refresh_audit_hidden_snapshot_updates_remain_clean_until_reopened() {
        let mut overlay = StatOverlay::new();
        overlay.mark_clean();
        let latest = StatSnapshot {
            fps: 73.,
            cpu_frame_ms: 2.5,
            ..Default::default()
        };
        overlay.set_stats(ActiveStatGroups::default(), latest);
        assert_eq!(overlay.snapshot(), latest);
        assert_eq!(overlay.invalidation(), WidgetInvalidation::Clean);
        assert!(overlay.overlay_descriptor().is_none());
        overlay.set_stats(
            ActiveStatGroups {
                fps: true,
                drawcalls: false,
            },
            latest,
        );
        assert_eq!(overlay.invalidation(), WidgetInvalidation::Paint);
        assert!(overlay.overlay_descriptor().is_some());
        overlay.layout(Vec2::ZERO, Vec2::new(260., 238.));
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        overlay.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(!mesh.glyphs.is_empty());
        assert_eq!(overlay.snapshot().fps, 73.);
        overlay.mark_clean();
        overlay.set_stats(ActiveStatGroups::default(), latest);
        assert_eq!(
            overlay.invalidation(),
            WidgetInvalidation::Paint,
            "closing must retire the visible portal"
        );
    }

    #[test]
    fn hidden_overlay_has_no_visible_groups() {
        let overlay = StatOverlay::new();
        assert!(!overlay.active().any());
    }

    #[test]
    fn compact_counts_keep_panels_narrow() {
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1_500), "1.5 K");
        assert_eq!(compact_count(2_000_000), "2.00 M");
    }

    #[test]
    fn active_stats_render_as_a_pass_through_portal() {
        let mut overlay = StatOverlay::new();
        overlay.set_stats(
            ActiveStatGroups {
                fps: true,
                drawcalls: false,
            },
            StatSnapshot::default(),
        );
        let descriptor = overlay.overlay_descriptor().unwrap();
        assert!(descriptor.portal);
        assert_eq!(descriptor.pointer_policy, OverlayPointerPolicy::PassThrough);
    }
}
