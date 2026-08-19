use eui::widgets::ScrollView;
use eui::{
    LayoutParticipation, MotionTheme, OverlayDescriptor, OverlayDismissPolicy,
    OverlayDismissReason, OverlayKind, OverlayMotion, OverlayPointerPolicy, Renderer,
    SemanticsRole, StrokeStyle, TextInput, TextInputStyle, Widget, WidgetId, WidgetInvalidation,
    WidgetSemantics, WidgetUpdate, WidgetVisibility,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::{
    LogEntry, LogKind, LogView,
    theme::{srgb, srgb_alpha},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConsoleDrawerIds {
    pub drawer: WidgetId,
    pub search: WidgetId,
    pub output: WidgetId,
    pub command: WidgetId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConsoleDrawerStyle {
    pub preferred_height: f32,
    pub viewport_fraction: f32,
    pub min_height: f32,
    pub status_bar_height: f32,
    pub toolbar_height: f32,
    pub command_height: f32,
    pub background: Color32,
    pub toolbar_background: Color32,
    pub command_background: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub text: Color32,
    pub muted_text: Color32,
    pub warning: Color32,
}

impl Default for ConsoleDrawerStyle {
    fn default() -> Self {
        Self {
            preferred_height: 430.0,
            viewport_fraction: 0.48,
            min_height: 280.0,
            status_bar_height: 22.0,
            toolbar_height: 40.0,
            command_height: 38.0,
            background: srgb(18, 19, 21),
            toolbar_background: srgb(35, 35, 37),
            command_background: srgb(24, 24, 25),
            border: srgb(62, 63, 66),
            accent: srgb(32, 145, 214),
            text: srgb(214, 216, 220),
            muted_text: srgb(145, 147, 152),
            warning: srgb(241, 174, 42),
        }
    }
}

/// Reusable UE-style console surface that portals above application content.
///
/// The component owns presentation and child widgets only. Applications keep
/// the `ConsoleSession`, command service, permissions, and frame policy state.
pub struct ConsoleDrawer {
    id: WidgetId,
    drawer_bounds: Rect,
    style: ConsoleDrawerStyle,
    open: bool,
    motion: OverlayMotion,
    search: TextInput,
    output: ScrollView,
    command: TextInput,
    output_id: WidgetId,
    target_label: String,
    policy_label: String,
    follow_tail: bool,
    dirty: bool,
}

impl Default for ConsoleDrawer {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleDrawer {
    pub fn new() -> Self {
        let style = ConsoleDrawerStyle::default();
        let mut search = TextInput::with_style(console_input_style(
            Vec2::new(300.0, 28.0),
            style.toolbar_background,
            style,
        ));
        search.set_placeholder("搜索输出日志");

        let output_view = LogView::new();
        let output_id = output_view.id();
        let mut output = ScrollView::with_content(Box::new(output_view));
        output.set_padding(Vec2::ZERO);
        output.set_allow_horizontal_scroll(false);
        output.set_allow_vertical_scroll(true);
        {
            let output_style = output.style_mut();
            output_style.background = Some(style.background);
            output_style.border_color = None;
            output_style.border_width = 0.0;
            output_style.corner_radii = CornerRadii::same(0.0);
            output_style.shadow = None;
            output_style.scrollbar.thickness = 9.0;
            output_style.scrollbar.padding = 2.0;
            output_style.scrollbar.track_color = srgb_alpha(42, 42, 44, 180);
            output_style.scrollbar.thumb_color = srgb_alpha(116, 118, 123, 205);
            output_style.scrollbar.thumb_hover_color = srgb(148, 150, 155);
            output_style.scrollbar.thumb_pressed_color = style.accent;
            output_style.scrollbar.track_corner_radii = CornerRadii::same(2.0);
            output_style.scrollbar.thumb_corner_radii = CornerRadii::same(2.0);
        }

        let mut command = TextInput::with_style(console_input_style(
            Vec2::new(720.0, 28.0),
            style.command_background,
            style,
        ));
        command.set_placeholder("输入系统命令，例如 ui.frame fixed 60");

        Self {
            id: Uuid::new_v4(),
            drawer_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            open: false,
            motion: OverlayMotion::default(),
            search,
            output,
            command,
            output_id,
            target_label: "local".to_owned(),
            policy_label: "Fixed 60 FPS".to_owned(),
            follow_tail: true,
            dirty: true,
        }
    }

    pub fn ids(&self) -> ConsoleDrawerIds {
        ConsoleDrawerIds {
            drawer: self.id,
            search: self.search.id(),
            output: self.output_id,
            command: self.command.id(),
        }
    }

    pub fn style(&self) -> &ConsoleDrawerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ConsoleDrawerStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.dirty = true;
        }
    }

    pub fn toggle(&mut self) -> bool {
        let open = !self.open;
        self.set_open(open);
        open
    }

    pub fn command_text(&self) -> &str {
        self.command.text()
    }

    pub fn set_command_text(&mut self, text: impl Into<String>) {
        self.command.set_text(text);
    }

    pub fn search_text(&self) -> &str {
        self.search.text()
    }

    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) {
        if let Some(view) = self.log_view_mut() {
            view.set_rows(rows);
            self.follow_tail = true;
            self.dirty = true;
        }
    }

    pub fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) {
        if let Some(view) = self.log_view_mut() {
            view.set_filter(query, kinds);
            self.dirty = true;
        }
    }

    pub fn set_target_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.target_label != label {
            self.target_label = label;
            self.dirty = true;
        }
    }

    pub fn set_policy_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.policy_label != label {
            self.policy_label = label;
            self.dirty = true;
        }
    }

    fn log_view_mut(&mut self) -> Option<&mut LogView> {
        self.output
            .content_mut()?
            .as_any_mut()
            .downcast_mut::<LogView>()
    }

    fn visible_for_layout(&self) -> bool {
        self.open || self.motion.value() > 0.0 || self.motion.is_active()
    }

    fn arrange_children(&mut self) {
        let width = self.drawer_bounds.width().max(0.0);
        let height = self.drawer_bounds.height().max(0.0);
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let toolbar_height = self.style.toolbar_height.min(height);
        let command_height = self
            .style
            .command_height
            .min((height - toolbar_height).max(0.0));
        let output_height = (height - toolbar_height - command_height).max(0.0);
        let search_width = 300.0_f32.min((width - 260.0).max(160.0));

        self.search.layout(
            self.drawer_bounds.min + Vec2::new(10.0, 6.0),
            Vec2::new(search_width, (toolbar_height - 12.0).max(0.0)),
        );
        self.output.layout(
            Vec2::new(
                self.drawer_bounds.min.x,
                self.drawer_bounds.min.y + toolbar_height,
            ),
            Vec2::new(width, output_height),
        );
        if self.follow_tail {
            self.output
                .set_scroll_offset(Vec2::new(0.0, self.output.vertical_scroll_range()));
            self.output.layout(
                Vec2::new(
                    self.drawer_bounds.min.x,
                    self.drawer_bounds.min.y + toolbar_height,
                ),
                Vec2::new(width, output_height),
            );
            self.follow_tail = false;
        }
        self.command.layout(
            Vec2::new(
                self.drawer_bounds.min.x + 114.0,
                self.drawer_bounds.max.y - command_height + 5.0,
            ),
            Vec2::new((width - 124.0).max(0.0), (command_height - 10.0).max(0.0)),
        );
        let log_viewport = Rect::from_min_max(
            Vec2::new(
                self.drawer_bounds.min.x,
                self.drawer_bounds.min.y + toolbar_height,
            ),
            Vec2::new(
                self.drawer_bounds.max.x,
                self.drawer_bounds.max.y - command_height,
            ),
        );
        if let Some(view) = self.log_view_mut() {
            view.set_viewport(log_viewport);
        }
    }
}

impl Widget for ConsoleDrawer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(1200.0, self.style.preferred_height)
    }

    fn layout_participation(&self) -> LayoutParticipation {
        LayoutParticipation::Overlay
    }

    fn visibility(&self) -> WidgetVisibility {
        if self.visible_for_layout() {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Dialog).with_label("Cell runtime console")
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let available_height = (max_size.y - self.style.status_bar_height).max(0.0);
        let requested_height = (max_size.y * self.style.viewport_fraction)
            .max(self.style.min_height)
            .min(self.style.preferred_height)
            .min(available_height);
        let visible_height = requested_height * self.motion.value().clamp(0.0, 1.0);
        let bottom = origin.y + max_size.y - self.style.status_bar_height;
        self.drawer_bounds = Rect::from_min_max(
            Vec2::new(origin.x, bottom - visible_height),
            Vec2::new(origin.x + max_size.x, bottom),
        );
        self.arrange_children();
    }

    fn bounds(&self) -> Rect {
        self.drawer_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_overlay(renderer);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if self.drawer_bounds.height() <= 0.0 {
            return;
        }
        renderer.push_clip(self.drawer_bounds);
        renderer.draw_rect(self.drawer_bounds, Some(self.style.background), None);
        renderer.draw_rect(
            Rect::from_min_max(
                self.drawer_bounds.min,
                Vec2::new(
                    self.drawer_bounds.max.x,
                    self.drawer_bounds.min.y + self.style.toolbar_height,
                ),
            ),
            Some(self.style.toolbar_background),
            Some(StrokeStyle::new(self.style.border, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(
                    self.drawer_bounds.min.x,
                    self.drawer_bounds.max.y - self.style.command_height,
                ),
                self.drawer_bounds.max,
            ),
            Some(self.style.command_background),
            Some(StrokeStyle::new(self.style.border, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                self.drawer_bounds.min,
                Vec2::new(self.drawer_bounds.max.x, self.drawer_bounds.min.y + 2.0),
            ),
            Some(self.style.accent),
            None,
        );
        renderer.render_widget(&self.search);
        renderer.draw_text(
            Vec2::new(
                self.drawer_bounds.min.x + 326.0,
                self.drawer_bounds.min.y + 14.0,
            ),
            "OUTPUT LOG",
            self.style.text,
            10.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(
                self.drawer_bounds.max.x - 250.0,
                self.drawer_bounds.min.y + 14.0,
            ),
            &format!("{}  ·  {}", self.target_label, self.policy_label),
            self.style.muted_text,
            9.5,
            None,
        );
        renderer.render_widget(&self.output);
        renderer.draw_text(
            Vec2::new(
                self.drawer_bounds.min.x + 14.0,
                self.drawer_bounds.max.y - 25.0,
            ),
            ">_  Cmd",
            self.style.text,
            11.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(
                self.drawer_bounds.min.x + 76.0,
                self.drawer_bounds.max.y - 25.0,
            ),
            "⌄",
            self.style.muted_text,
            11.0,
            None,
        );
        renderer.render_widget(&self.command);
        renderer.pop_clip();
    }

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        (self.visible_for_layout() && self.drawer_bounds.height() > 0.0).then_some(
            OverlayDescriptor {
                kind: OverlayKind::CustomWindow,
                bounds: self.drawer_bounds,
                pointer_policy: OverlayPointerPolicy::BlockWithin,
                dismiss_policy: OverlayDismissPolicy {
                    escape: true,
                    ..OverlayDismissPolicy::MANUAL
                },
                focus_scope: false,
                portal: true,
                creates_stacking_context: true,
            },
        )
    }

    fn dismiss_overlay(&mut self, reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        if reason == OverlayDismissReason::Escape && self.open {
            self.set_open(false);
            Some(WidgetUpdate {
                layout_requested: true,
                ..WidgetUpdate::default()
            })
        } else {
            None
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty || self.search.is_dirty() || self.output.is_dirty() || self.command.is_dirty()
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty || self.motion.is_active() {
            WidgetInvalidation::Layout
        } else if self.search.is_dirty() || self.output.is_dirty() || self.command.is_dirty() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.search.mark_clean();
        self.output.mark_clean();
        self.command.mark_clean();
    }

    fn needs_frame(&self) -> bool {
        self.motion.is_active()
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        let changed = self.motion.update(self.open, delta_seconds, motion_theme);
        if changed {
            self.dirty = true;
        }
        WidgetUpdate {
            layout_requested: changed,
            ..WidgetUpdate::default()
        }
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.drawer_bounds)
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.search);
        visitor(&self.output);
        visitor(&self.command);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.search);
        visitor(&mut self.output);
        visitor(&mut self.command);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn console_input_style(
    min_size: Vec2,
    background: Color32,
    style: ConsoleDrawerStyle,
) -> TextInputStyle {
    TextInputStyle {
        font_size: 11.0,
        padding: Vec2::new(10.0, 5.0),
        min_size,
        background,
        background_hover: srgb(28, 29, 31),
        background_focus: srgb(20, 21, 23),
        background_read_only: background,
        background_disabled: background,
        border_color: style.border,
        border_focus: style.accent,
        border_disabled: style.border,
        border_error: style.warning,
        border_width: 1.0,
        corner_radii: CornerRadii::same(4.0),
        text_color: style.text,
        text_read_only: style.muted_text,
        text_disabled: style.muted_text,
        placeholder_color: srgb(104, 106, 111),
        caret_color: style.accent,
        caret_width: 1.5,
        selection_color: srgb_alpha(32, 145, 214, 90),
        error_color: style.warning,
        error_font_size: 10.0,
        error_gap: 3.0,
        focus_ring_width: 0.0,
        focus_ring_gap: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use eui::{Panel, UiScene};

    use super::*;

    #[test]
    fn drawer_is_a_portalled_window_above_popup_layers() {
        let mut drawer = ConsoleDrawer::new();
        drawer.set_open(true);
        drawer.motion.snap_to(true);
        drawer.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
        let overlay = drawer.overlay_descriptor().unwrap();
        assert_eq!(overlay.kind, OverlayKind::CustomWindow);
        assert!(overlay.portal);
        assert_eq!(overlay.pointer_policy, OverlayPointerPolicy::BlockWithin);
        assert_eq!(drawer.bounds().max.y, 778.0);
    }

    #[test]
    fn drawer_animates_from_the_status_bar_and_collapses_when_closed() {
        let mut drawer = ConsoleDrawer::new();
        assert_eq!(drawer.visibility(), WidgetVisibility::Collapsed);
        drawer.set_open(true);
        let update = drawer.update_frame(0.09, MotionTheme::default());
        assert!(update.layout_requested);
        drawer.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        assert!(drawer.bounds().height() > 0.0);
        assert!(drawer.bounds().max.y <= 678.0);

        drawer.set_open(false);
        drawer.update_frame(0.18, MotionTheme::default());
        assert_eq!(drawer.visibility(), WidgetVisibility::Collapsed);
        assert!(drawer.overlay_descriptor().is_none());
    }

    #[test]
    fn drawer_exposes_stable_child_ids_and_log_rows() {
        let mut drawer = ConsoleDrawer::new();
        let ids = drawer.ids();
        drawer.set_rows([LogEntry::new(1, LogKind::Success, "ready")]);
        assert_ne!(ids.command, ids.search);
        assert_eq!(drawer.log_view_mut().unwrap().rows().len(), 1);
    }

    #[test]
    fn portalled_drawer_contributes_overlay_geometry() {
        let mut drawer = ConsoleDrawer::new();
        drawer.set_open(true);
        drawer.motion.snap_to(true);
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.style_mut().background = None;
        root.style_mut().border_color = None;
        root.style_mut().shadow = None;
        root.push(drawer);
        let mut scene = UiScene::new(root);
        let mesh = scene.render(Vec2::new(1000.0, 700.0));
        assert_eq!(scene.overlay_manager().entries().len(), 1);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }
}
