//! Reusable runtime console composed on top of EUI's production Drawer.

use eui::WidgetExt;
use eui::layout::panel::ScrollbarStyle;
use eui::{
    AutoCompleteStyle, Drawer, DrawerPlacement, DrawerStyle, LayoutParticipation, Margin, Renderer,
    SemanticsRole, StrokeStyle, TextInput, TextInputStyle, Theme, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::{
    CommandInput, CommandSuggestion, LogEntry, LogKind, LogView,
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
        Self::from_theme(&Theme::default())
    }
}

impl ConsoleDrawerStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            preferred_height: 430.0,
            viewport_fraction: 0.48,
            min_height: 280.0,
            status_bar_height: 22.0,
            toolbar_height: 40.0,
            command_height: 38.0,
            background: theme.palette.canvas,
            toolbar_background: theme.palette.surface,
            command_background: theme.palette.field,
            border: theme.palette.border,
            accent: theme.palette.accent,
            text: theme.palette.text,
            muted_text: theme.palette.muted,
            warning: theme.palette.warning,
        }
    }
}

struct ConsoleDrawerContent {
    id: WidgetId,
    bounds: Rect,
    style: ConsoleDrawerStyle,
    search: TextInput,
    output: LogView,
    command: CommandInput,
    target_label: String,
    policy_label: String,
    dirty: bool,
    layout_dirty: bool,
}

impl ConsoleDrawerContent {
    fn new(style: ConsoleDrawerStyle) -> Self {
        let mut search = TextInput::with_style(console_input_style(
            Vec2::new(300.0, 28.0),
            style.toolbar_background,
            style,
        ));
        search.set_placeholder("搜索输出日志");

        let mut output = LogView::new();
        {
            let output_style = output.scroll_style_mut();
            output_style.background = Some(style.background);
            output_style.border_color = None;
            output_style.border_width = 0.0;
            output_style.corner_radii = CornerRadii::ZERO;
            output_style.shadow = None;
            output_style.scrollbar.thickness = 9.0;
            output_style.scrollbar.padding = 2.0;
            output_style.scrollbar.track_color = srgb_alpha(42, 42, 44, 180);
            output_style.scrollbar.thumb_color =
                srgb_alpha(116, 118, 123, ScrollbarStyle::IDLE_ALPHA);
            output_style.scrollbar.thumb_hover_color =
                srgb_alpha(148, 150, 155, ScrollbarStyle::HOVER_ALPHA);
            output_style.scrollbar.thumb_pressed_color =
                style.accent.with_alpha(ScrollbarStyle::PRESSED_ALPHA);
            output_style.scrollbar.track_corner_radii = CornerRadii::same(2.0);
            output_style.scrollbar.thumb_corner_radii = CornerRadii::same(2.0);
        }

        let mut command = CommandInput::with_style(AutoCompleteStyle {
            input: console_input_style(Vec2::new(720.0, 28.0), style.command_background, style),
            popup_background: style.command_background,
            popup_border: style.border,
            hover_background: srgb_alpha(32, 145, 214, 48),
            text_color: style.text,
            secondary_color: style.muted_text,
            ..AutoCompleteStyle::default()
        });
        command.set_placeholder("输入系统命令，例如 ui.frame fixed 60");

        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            style,
            search,
            output,
            command,
            target_label: "local".to_owned(),
            policy_label: "Fixed 60 FPS".to_owned(),
            dirty: true,
            layout_dirty: true,
        }
    }

    fn ids(&self, drawer: WidgetId) -> ConsoleDrawerIds {
        ConsoleDrawerIds {
            drawer,
            search: self.search.id(),
            output: self.output.id(),
            command: self.command.id(),
        }
    }

    fn apply_style(&mut self, style: ConsoleDrawerStyle) {
        if self.style == style {
            return;
        }
        self.style = style;
        *self.search.style_mut() =
            console_input_style(Vec2::new(300.0, 28.0), style.toolbar_background, style);
        let command_style = self.command.auto_complete_mut().style_mut();
        command_style.input =
            console_input_style(Vec2::new(720.0, 28.0), style.command_background, style);
        command_style.popup_background = style.command_background;
        command_style.popup_border = style.border;
        command_style.hover_background = srgb_alpha(32, 145, 214, 48);
        command_style.text_color = style.text;
        command_style.secondary_color = style.muted_text;
        let output_style = self.output.scroll_style_mut();
        output_style.background = Some(style.background);
        output_style.scrollbar.thumb_pressed_color =
            style.accent.with_alpha(ScrollbarStyle::PRESSED_ALPHA);
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn arrange_children(&mut self) {
        let width = self.bounds.width().max(0.0);
        let height = self.bounds.height().max(0.0);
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
            self.bounds.min + Vec2::new(10.0, 6.0),
            Vec2::new(search_width, (toolbar_height - 12.0).max(0.0)),
        );
        self.output.layout(
            Vec2::new(self.bounds.min.x, self.bounds.min.y + toolbar_height),
            Vec2::new(width, output_height),
        );
        self.command.layout(
            Vec2::new(
                self.bounds.min.x + 114.0,
                self.bounds.max.y - command_height + 5.0,
            ),
            Vec2::new((width - 124.0).max(0.0), (command_height - 10.0).max(0.0)),
        );
    }
}

impl Widget for ConsoleDrawerContent {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(1200.0, self.style.preferred_height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        self.arrange_children();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(
            Rect::from_min_max(
                self.bounds.min,
                Vec2::new(
                    self.bounds.max.x,
                    self.bounds.min.y + self.style.toolbar_height,
                ),
            ),
            Some(self.style.toolbar_background),
            Some(StrokeStyle::new(self.style.border, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(
                    self.bounds.min.x,
                    self.bounds.max.y - self.style.command_height,
                ),
                self.bounds.max,
            ),
            Some(self.style.command_background),
            Some(StrokeStyle::new(self.style.border, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                self.bounds.min,
                Vec2::new(self.bounds.max.x, self.bounds.min.y + 2.0),
            ),
            Some(self.style.accent),
            None,
        );
        renderer.render_widget(&self.search);
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 326.0, self.bounds.min.y + 14.0),
            "OUTPUT LOG",
            self.style.text,
            10.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.max.x - 250.0, self.bounds.min.y + 14.0),
            &format!("{}  ·  {}", self.target_label, self.policy_label),
            self.style.muted_text,
            9.5,
            None,
        );
        renderer.render_widget(&self.output);
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 14.0, self.bounds.max.y - 25.0),
            ">_  Cmd",
            self.style.text,
            11.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 76.0, self.bounds.max.y - 25.0),
            "⌄",
            self.style.muted_text,
            11.0,
            None,
        );
        renderer.render_widget(&self.command);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        let child = self
            .search
            .invalidation()
            .max(self.output.invalidation())
            .max(self.command.invalidation());
        if self.layout_dirty || child.needs_layout() {
            WidgetInvalidation::Layout
        } else if self.dirty || child.needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.search.mark_clean();
        self.output.mark_clean();
        self.command.mark_clean();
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
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for ConsoleDrawerContent {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Cell runtime console content")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ConsoleDrawerStylePatch {
    pub preferred_height: Option<f32>,
    pub min_height: Option<f32>,
    pub toolbar_height: Option<f32>,
    pub command_height: Option<f32>,
    pub background: Option<Color32>,
    pub border: Option<Color32>,
    pub accent: Option<Color32>,
}

impl ConsoleDrawerStylePatch {
    pub(crate) fn apply_to(self, style: &mut ConsoleDrawerStyle) {
        if let Some(value) = self.preferred_height {
            style.preferred_height = value.max(120.0);
        }
        if let Some(value) = self.min_height {
            style.min_height = value.max(80.0);
        }
        if let Some(value) = self.toolbar_height {
            style.toolbar_height = value.max(24.0);
        }
        if let Some(value) = self.command_height {
            style.command_height = value.max(24.0);
        }
        if let Some(value) = self.background {
            style.background = value;
        }
        if let Some(value) = self.border {
            style.border = value;
        }
        if let Some(value) = self.accent {
            style.accent = value;
        }
    }

    pub(crate) fn merge(&mut self, newer: Self) {
        if newer.preferred_height.is_some() {
            self.preferred_height = newer.preferred_height;
        }
        if newer.min_height.is_some() {
            self.min_height = newer.min_height;
        }
        if newer.toolbar_height.is_some() {
            self.toolbar_height = newer.toolbar_height;
        }
        if newer.command_height.is_some() {
            self.command_height = newer.command_height;
        }
        if newer.background.is_some() {
            self.background = newer.background;
        }
        if newer.border.is_some() {
            self.border = newer.border;
        }
        if newer.accent.is_some() {
            self.accent = newer.accent;
        }
    }
}

/// UE-style console surface that delegates overlay lifecycle and motion to
/// EUI's production [`Drawer`].
pub struct ConsoleDrawer {
    id: WidgetId,
    style: ConsoleDrawerStyle,
    style_patch: ConsoleDrawerStylePatch,
    drawer: Drawer,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for ConsoleDrawer {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleDrawer {
    pub fn new() -> Self {
        let style = ConsoleDrawerStyle::default();
        let content = ConsoleDrawerContent::new(style);
        let mut drawer = Drawer::with_style(
            Box::new(content),
            DrawerStyle {
                size: style.preferred_height,
                min_size: style.min_height,
                header_height: 0.0,
                content_padding: Vec2::ZERO,
                background: style.background,
                border_color: style.border,
                border_width: 1.0,
                corner_radii: CornerRadii::ZERO,
                shadow: None,
                ..DrawerStyle::default()
            },
        );
        drawer.set_placement(DrawerPlacement::Bottom);
        drawer.set_mask(false);
        drawer.set_mask_closable(false);
        drawer.set_closable(false);
        drawer.set_viewport_insets(Margin::new(0.0, 0.0, 0.0, style.status_bar_height));
        Self {
            id: Uuid::new_v4(),
            style,
            style_patch: ConsoleDrawerStylePatch::default(),
            drawer,
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub(crate) fn declarative_patch_state(&self) -> (ConsoleDrawerStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn apply_style_patch(&mut self, patch: ConsoleDrawerStylePatch) {
        self.style_patch.merge(patch);
        patch.apply_to(&mut self.style);
        self.sync_drawer_style();
        self.layout_dirty = true;
        self.dirty = true;
    }

    fn sync_drawer_style(&mut self) {
        let style = self.style;
        let drawer_style = self.drawer.style_mut();
        drawer_style.size = style.preferred_height;
        drawer_style.min_size = style.min_height;
        drawer_style.background = style.background;
        drawer_style.border_color = style.border;
        self.content_mut_untracked().style = style;
    }

    fn content(&self) -> &ConsoleDrawerContent {
        self.drawer
            .content()
            .as_any()
            .downcast_ref::<ConsoleDrawerContent>()
            .expect("ConsoleDrawer must retain its content")
    }

    fn content_mut(&mut self) -> &mut ConsoleDrawerContent {
        self.drawer
            .content_mut()
            .as_any_mut()
            .downcast_mut::<ConsoleDrawerContent>()
            .expect("ConsoleDrawer must retain its content")
    }

    fn content_mut_untracked(&mut self) -> &mut ConsoleDrawerContent {
        self.drawer
            .content_mut_untracked()
            .as_any_mut()
            .downcast_mut::<ConsoleDrawerContent>()
            .expect("ConsoleDrawer must retain its content")
    }

    pub fn ids(&self) -> ConsoleDrawerIds {
        self.content().ids(self.id)
    }

    pub fn style(&self) -> &ConsoleDrawerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ConsoleDrawerStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn is_open(&self) -> bool {
        self.drawer.is_open()
    }

    pub fn set_open(&mut self, open: bool) {
        if self.drawer.set_open(open).is_some() {
            self.dirty = true;
            if open {
                self.layout_dirty = true;
            }
        }
    }

    pub fn toggle(&mut self) -> bool {
        let open = !self.is_open();
        self.set_open(open);
        open
    }

    pub fn command_text(&self) -> &str {
        self.content().command.text()
    }

    pub fn command_focus_id(&self) -> WidgetId {
        self.content().command.auto_complete().input_id()
    }

    pub fn set_command_text(&mut self, text: impl Into<String>) {
        self.content_mut_untracked().command.set_text(text);
    }

    pub fn set_command_suggestions(&mut self, suggestions: Vec<CommandSuggestion>) {
        self.content_mut_untracked()
            .command
            .set_suggestions(suggestions);
    }

    pub fn accept_command_completion(&mut self) -> Option<String> {
        self.content_mut_untracked().command.accept_completion()
    }

    pub fn set_command_history(&mut self, history: impl IntoIterator<Item = String>) {
        self.content_mut_untracked().command.set_history(history);
    }

    pub fn search_text(&self) -> &str {
        self.content().search.text()
    }

    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) {
        self.content_mut_untracked().output.set_rows(rows);
    }

    pub fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) {
        self.content_mut_untracked().output.set_filter(query, kinds);
    }

    pub fn set_target_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        let content = self.content_mut_untracked();
        if content.target_label != label {
            content.target_label = label;
            content.dirty = true;
        }
    }

    pub fn set_policy_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        let content = self.content_mut_untracked();
        if content.policy_label != label {
            content.policy_label = label;
            content.dirty = true;
        }
    }

    fn sync_style(&mut self) {
        if !self.layout_dirty {
            return;
        }
        let style = self.style;
        self.content_mut().apply_style(style);
        let target = self.drawer.style_mut();
        target.min_size = style.min_height;
        target.background = style.background;
        target.border_color = style.border;
        target.border_width = 1.0;
        target.content_padding = Vec2::ZERO;
        target.header_height = 0.0;
        target.corner_radii = CornerRadii::ZERO;
        target.shadow = None;
        self.drawer
            .set_viewport_insets(Margin::new(0.0, 0.0, 0.0, style.status_bar_height));
    }
}

impl Widget for ConsoleDrawer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(1200.0, self.style.preferred_height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.sync_style();
        let available_height = (max_size.y - self.style.status_bar_height).max(0.0);
        let requested_height = (max_size.y * self.style.viewport_fraction)
            .max(self.style.min_height)
            .min(self.style.preferred_height)
            .min(available_height);
        self.drawer.set_size(requested_height);
        self.drawer.layout(origin, max_size);
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.drawer.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&self.drawer);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else {
            self.drawer.invalidation()
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.drawer.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.drawer);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.drawer);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = ConsoleDrawerStyle::from_theme(theme);
            self.style_patch.apply_to(&mut self.style);
            self.sync_drawer_style();
            self.layout_dirty = true;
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
            layout_participation: LayoutParticipation::Overlay,
            visibility: self.drawer.visibility(),
            needs_frame: self.drawer.needs_frame(),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for ConsoleDrawer {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Cell runtime console")
    }
}

impl eui::WidgetSurface for ConsoleDrawerContent {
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

impl eui::WidgetSurface for ConsoleDrawer {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.drawer);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.drawer);
    }
}

fn console_input_style(
    min_size: Vec2,
    background: Color32,
    style: ConsoleDrawerStyle,
) -> TextInputStyle {
    TextInputStyle {
        font_size: 11.0,
        font_weight: eui::FontWeight::REGULAR,
        padding: Vec2::new(10.0, 5.0),
        min_size,
        background,
        background_hover: srgb(28, 29, 31),
        background_focus: srgb(20, 21, 23),
        background_read_only: background,
        background_disabled: background,
        border_hover: style.accent,
        border_warning: style.warning,
        background_filled: background,
        background_filled_hover: background,
        focus_ring_color: style.accent,
        focus_ring_error: style.warning,
        focus_ring_warning: style.warning,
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

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

#[cfg(test)]
mod tests {
    use eui::OverlayWidget;
    use eui::{Panel, UiInput, UiScene};

    use super::*;

    #[test]
    fn console_uses_the_production_bottom_drawer_portal() {
        let mut console = ConsoleDrawer::new();
        console.set_open(true);
        let mut scene = UiScene::new(console);
        scene.set_motion_theme(eui::MotionTheme::disabled());
        scene.update(Vec2::new(1200.0, 800.0), UiInput::default());

        let console = scene.root().as_any().downcast_ref::<ConsoleDrawer>().unwrap();
        let overlay = console.drawer.overlay_descriptor().unwrap();
        assert_eq!(overlay.kind, eui::OverlayKind::Drawer);
        assert!(overlay.portal);
        assert_eq!(console.drawer.placement(), DrawerPlacement::Bottom);
        assert!(!console.drawer.is_masked());
        assert_eq!(console.bounds().max.y, 778.0);
    }

    #[test]
    fn console_animation_is_paint_only_after_the_entry_layout() {
        let mut console = ConsoleDrawer::new();
        console.set_open(true);
        let mut scene = UiScene::new(console);
        scene.update(Vec2::new(1200.0, 800.0), UiInput::default());

        let frame = scene.update(
            Vec2::new(1200.0, 800.0),
            UiInput {
                delta_seconds: 1.0 / 60.0,
                ..Default::default()
            },
        );
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(frame.timings.mesh_rebuilt);
    }

    #[test]
    fn console_exposes_stable_child_ids_and_log_rows() {
        let mut console = ConsoleDrawer::new();
        let ids = console.ids();
        console.set_rows([LogEntry::new(1, LogKind::Success, "ready")]);
        assert_ne!(ids.output, ids.command);
        assert_eq!(console.content().output.rows().len(), 1);
    }

    #[test]
    fn console_command_accepts_application_owned_completion() {
        let mut console = ConsoleDrawer::new();
        console.set_command_text("render.f");
        console.set_command_suggestions(vec![CommandSuggestion::new("render.fov", "render.fov")]);

        assert_eq!(
            console.accept_command_completion().as_deref(),
            Some("render.fov")
        );
        assert_eq!(console.command_text(), "render.fov");
    }

    #[test]
    fn identical_console_rows_do_not_invalidate_drawer_layout() {
        let rows = vec![LogEntry::new(1, LogKind::Success, "ready")];
        let mut console = ConsoleDrawer::new();
        console.set_open(true);
        console.set_rows(rows.clone());
        let mut scene = UiScene::new(console);
        scene.set_motion_theme(eui::MotionTheme::disabled());
        scene.update(Vec2::new(1200.0, 800.0), UiInput::default());

        let console = scene.root_mut().as_any_mut().downcast_mut::<ConsoleDrawer>().unwrap();
        console.set_rows(rows);

        assert!(!console.is_dirty());
        assert_eq!(console.invalidation(), WidgetInvalidation::Clean);
    }

    #[test]
    fn portalled_console_contributes_overlay_geometry() {
        let mut console = ConsoleDrawer::new();
        console.set_open(true);
        let mut root = Panel::new();
        root.push(console);
        let mut scene = UiScene::new(root);
        scene.set_motion_theme(eui::MotionTheme::disabled());
        let frame = scene.update(Vec2::new(1200.0, 800.0), UiInput::default());
        assert!(!frame.mesh.vertices.is_empty());
        let overlay = frame
            .overlay_mesh
            .as_ref()
            .expect("split mesh mode emits portalled console in overlay_mesh");
        assert!(!overlay.vertices.is_empty());
        assert!(!overlay.glyphs.is_empty());
    }
}
