use eui::layout::LayoutSupport;
use eui::{
    EventState, HitTestBehavior, LayoutConstraints, Renderer, StrokeStyle, Widget, WidgetId,
    WidgetInvalidation, WidgetRef,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkbenchBarEdge {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WorkbenchTitleBarControl {
    pub edge: WorkbenchBarEdge,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LayoutControlPlacement {
    Leading,
    Trailing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkbenchTitleBarStyle {
    pub background: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub command_background: Color32,
    pub control_hover_background: Color32,
    pub control_icon: Color32,
    pub leading_inset: f32,
    pub activity_bar_width: f32,
    pub control_width: f32,
    pub control_gap: f32,
    pub control_inset: f32,
    pub control_corner_radius: f32,
}

impl WorkbenchTitleBarStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        Self {
            background: theme.palette.surface,
            text: theme.palette.text,
            muted: theme.palette.muted,
            border: theme.palette.border,
            command_background: theme.palette.field,
            control_hover_background: theme.palette.elevated,
            control_icon: theme.palette.muted,
            leading_inset: 0.0,
            activity_bar_width: 48.0,
            control_width: 26.0,
            control_gap: 2.0,
            control_inset: 5.0,
            control_corner_radius: theme.metrics.corner_radius.min(4.0),
        }
    }
}

impl Default for WorkbenchTitleBarStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

pub struct WorkbenchTitleBar {
    id: WidgetId,
    bounds: Rect,
    leading: Option<WidgetRef>,
    center: Option<WidgetRef>,
    trailing: Option<WidgetRef>,
    command_text: String,
    command_shortcut: Option<String>,
    command_hovered: bool,
    command_pressed: bool,
    controls: [WorkbenchTitleBarControl; 3],
    exclusive_controls: Option<[bool; 2]>,
    control_placements: Vec<(usize, LayoutControlPlacement)>,
    controls_visible: bool,
    control_bounds: [Rect; 3],
    hovered_control: Option<usize>,
    pressed_control: Option<usize>,
    style: WorkbenchTitleBarStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for WorkbenchTitleBar {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkbenchTitleBar {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            leading: None,
            center: None,
            trailing: None,
            command_text: "Search workspace and commands".into(),
            command_shortcut: Some(default_command_shortcut().to_owned()),
            command_hovered: false,
            command_pressed: false,
            controls: [
                WorkbenchTitleBarControl {
                    edge: WorkbenchBarEdge::Left,
                    visible: true,
                },
                WorkbenchTitleBarControl {
                    edge: WorkbenchBarEdge::Bottom,
                    visible: true,
                },
                WorkbenchTitleBarControl {
                    edge: WorkbenchBarEdge::Right,
                    visible: true,
                },
            ],
            exclusive_controls: None,
            control_placements: vec![
                (0, LayoutControlPlacement::Leading),
                (1, LayoutControlPlacement::Trailing),
                (2, LayoutControlPlacement::Trailing),
            ],
            controls_visible: true,
            control_bounds: [zero_rect(); 3],
            hovered_control: None,
            pressed_control: None,
            style: WorkbenchTitleBarStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_leading(&mut self, leading: Option<WidgetRef>) {
        self.leading = leading;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_center(&mut self, center: Option<WidgetRef>) {
        if center.is_some() {
            self.command_hovered = false;
            self.command_pressed = false;
        }
        self.center = center;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn command_shortcut(&self) -> Option<&str> {
        self.command_shortcut.as_deref()
    }

    pub fn set_command_shortcut(&mut self, shortcut: Option<String>) {
        let normalized = shortcut.filter(|text| !text.is_empty());
        if self.command_shortcut != normalized {
            self.command_shortcut = normalized;
            self.dirty = true;
        }
    }

    pub fn set_trailing(&mut self, trailing: Option<WidgetRef>) {
        self.trailing = trailing;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub(crate) fn set_control_placements(
        &mut self,
        placements: Vec<(usize, LayoutControlPlacement)>,
    ) {
        self.control_placements = placements;
        self.hovered_control = None;
        self.pressed_control = None;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn leading(&self) -> Option<&dyn Widget> {
        self.leading.as_deref()
    }

    pub fn center(&self) -> Option<&dyn Widget> {
        self.center.as_deref()
    }

    pub fn trailing(&self) -> Option<&dyn Widget> {
        self.trailing.as_deref()
    }

    pub fn style(&self) -> &WorkbenchTitleBarStyle {
        &self.style
    }

    pub fn set_style(&mut self, style: WorkbenchTitleBarStyle) {
        self.theme_managed = false;
        if self.style != style {
            self.layout_dirty |= self.style.leading_inset != style.leading_inset
                || self.style.activity_bar_width != style.activity_bar_width
                || self.style.control_width != style.control_width
                || self.style.control_gap != style.control_gap
                || self.style.control_inset != style.control_inset;
            self.style = style;
            self.dirty = true;
        }
    }

    pub(crate) fn set_presentation(
        &mut self,
        command_text: &str,
        controls: [WorkbenchTitleBarControl; 3],
        controls_visible: bool,
        style: WorkbenchTitleBarStyle,
    ) {
        let changed = self.command_text != command_text
            || self.controls != controls
            || self.controls_visible != controls_visible;
        self.command_text.clear();
        self.command_text.push_str(command_text);
        self.controls = controls;
        self.controls_visible = controls_visible;
        self.style = style;
        if changed {
            self.layout_dirty = true;
        }
        self.dirty = true;
    }

    pub(crate) fn set_exclusive_controls(&mut self, controls: Option<[bool; 2]>) -> bool {
        if self.exclusive_controls == controls {
            return false;
        }
        if self.exclusive_controls.is_some() != controls.is_some() {
            self.hovered_control = None;
            self.pressed_control = None;
            self.layout_dirty = true;
        }
        self.exclusive_controls = controls;
        self.dirty = true;
        true
    }

    pub(crate) fn exclusive_controls(&self) -> Option<[bool; 2]> {
        self.exclusive_controls
    }

    fn control(&self, index: usize) -> Option<WorkbenchTitleBarControl> {
        let Some([panel, secondary]) = self.exclusive_controls else {
            return self.controls_visible.then(|| self.controls[index]);
        };
        match index {
            1 => Some(WorkbenchTitleBarControl {
                edge: WorkbenchBarEdge::Bottom,
                visible: panel,
            }),
            2 => Some(WorkbenchTitleBarControl {
                edge: WorkbenchBarEdge::Right,
                visible: secondary,
            }),
            _ => None,
        }
    }

    pub(crate) fn command_bounds(&self) -> Rect {
        if let Some(center) = &self.center {
            return center.bounds();
        }
        self.fallback_command_bounds()
    }

    fn fallback_command_bounds(&self) -> Rect {
        if self.bounds.height() <= 0.0 {
            return zero_rect();
        }
        let width = (self.bounds.width() * 0.34).clamp(220.0, 480.0);
        rect_xywh(
            self.bounds.min.x + (self.bounds.width() - width) * 0.5,
            self.bounds.min.y + 6.0,
            width,
            (self.bounds.height() - 12.0).max(0.0),
        )
    }

    #[cfg(test)]
    pub(crate) fn control_bounds(&self) -> &[Rect; 3] {
        &self.control_bounds
    }

    pub(crate) fn contains_layout_control(&self, position: Vec2) -> bool {
        self.control_bounds
            .iter()
            .any(|bounds| rect_contains(*bounds, position))
    }

    pub(crate) fn has_pressed_control(&self) -> bool {
        self.pressed_control.is_some()
    }

    pub(crate) fn has_hovered_control(&self) -> bool {
        self.hovered_control.is_some()
    }

    pub(crate) fn contains_command_center(&self, position: Vec2) -> bool {
        self.center.is_none() && rect_contains(self.command_bounds(), position)
    }

    pub(crate) fn has_hovered_command_center(&self) -> bool {
        self.command_hovered
    }

    pub(crate) fn has_pressed_command_center(&self) -> bool {
        self.command_pressed
    }

    pub(crate) fn update_command_center(&mut self, interaction: &EventState) -> bool {
        if self.center.is_some() {
            if self.command_hovered || self.command_pressed {
                self.command_hovered = false;
                self.command_pressed = false;
                self.dirty = true;
            }
            return false;
        }
        let Some(pointer) = interaction.pointer.as_ref() else {
            if self.command_hovered || self.command_pressed {
                self.command_hovered = false;
                self.command_pressed = false;
                self.dirty = true;
            }
            return false;
        };
        let hovered = rect_contains(self.command_bounds(), pointer.position);
        if self.command_hovered != hovered {
            self.command_hovered = hovered;
            self.dirty = true;
        }
        if pointer.pressed && !self.command_pressed && hovered {
            self.command_pressed = true;
            self.dirty = true;
        }
        if pointer.released {
            let was_pressed = std::mem::take(&mut self.command_pressed);
            if was_pressed {
                self.dirty = true;
                return hovered;
            }
        }
        false
    }

    pub(crate) fn update_controls(&mut self, interaction: &EventState) -> Option<usize> {
        if !self.controls_visible && self.exclusive_controls.is_none() {
            self.hovered_control = None;
            self.pressed_control = None;
            return None;
        }
        let Some(pointer) = interaction.pointer.as_ref() else {
            let hovered = self.hovered_control.take();
            let pressed = self.pressed_control.take();
            if hovered.is_some() || pressed.is_some() {
                self.dirty = true;
            }
            return None;
        };
        let hovered = self
            .control_bounds
            .iter()
            .position(|bounds| rect_contains(*bounds, pointer.position));
        if self.hovered_control != hovered {
            self.hovered_control = hovered;
            self.dirty = true;
        }
        if pointer.pressed && self.pressed_control.is_none() {
            self.pressed_control = hovered;
            self.dirty = true;
        }
        if pointer.released {
            let pressed = self.pressed_control.take();
            self.dirty = true;
            if pressed == hovered {
                return pressed;
            }
        }
        None
    }

    pub fn is_drag_region(&self, position: Vec2) -> bool {
        rect_contains(self.bounds, position)
            && position.x >= self.bounds.min.x + self.style.leading_inset.max(0.0)
            && !self.is_interactive_region(position)
    }

    pub(crate) fn is_interactive_region(&self, position: Vec2) -> bool {
        self.interactive_regions()
            .iter()
            .any(|bounds| rect_contains(*bounds, position))
    }

    /// Arranged EUI chrome excluding the platform's reserved window buttons.
    pub(crate) fn custom_chrome_bounds(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(
                (self.bounds.min.x + self.style.leading_inset.max(0.0)).min(self.bounds.max.x),
                self.bounds.min.y,
            ),
            self.bounds.max,
        )
    }

    /// Logical window geometry shared by point hit testing and native guards.
    /// Disabled controls retain their coverage; ChildrenOnly center containers
    /// reserve only visible descendants, clipped to each ancestor's bounds.
    pub(crate) fn interactive_regions(&self) -> Vec<Rect> {
        let mut regions = Vec::new();
        let clip = self.bounds;
        if self.center.is_none() {
            push_clipped_region(&mut regions, self.command_bounds(), clip);
        }
        if let Some(slot) = &self.leading {
            push_clipped_region(&mut regions, slot.bounds(), clip);
        }
        if let Some(slot) = &self.center {
            collect_slot_interactive_regions(slot.as_ref(), clip, &mut regions);
        }
        if let Some(slot) = &self.trailing {
            push_clipped_region(&mut regions, slot.bounds(), clip);
        }
        for bounds in self.control_bounds {
            push_clipped_region(&mut regions, bounds, clip);
        }
        regions
    }

    fn layout_slots(&mut self) {
        let height = self.bounds.height();
        self.control_bounds = [zero_rect(); 3];
        let leading_inset = self.style.leading_inset.max(0.0);
        let mut slots_left = self.bounds.min.x + leading_inset + 12.0;
        let mut controls_left = self.bounds.max.x - 8.0;
        if (self.controls_visible || self.exclusive_controls.is_some()) && height > 0.0 {
            let width = self.style.control_width.max(1.0);
            let gap = self.style.control_gap.max(0.0);
            let control_height = width.min((height - 8.0).max(0.0));
            let y = self.bounds.min.y + (height - control_height) * 0.5;
            let leading_x = if leading_inset > 0.0 {
                // The native macOS buttons are spaced 23 logical pixels apart.
                // Their last center is near x=62 at the standard 78px inset.
                leading_inset - 5.0
            } else {
                (self.style.activity_bar_width.max(width) - width) * 0.5
            };
            let mut left = self.bounds.min.x + leading_x;
            let mut right = controls_left;
            for &(index, placement) in &self.control_placements {
                if placement == LayoutControlPlacement::Leading && self.control(index).is_some() {
                    self.control_bounds[index] = rect_xywh(left, y, width, control_height);
                    slots_left = left + width + 8.0;
                    left += width + gap;
                }
            }
            for &(index, placement) in self.control_placements.iter().rev() {
                if placement == LayoutControlPlacement::Trailing && self.control(index).is_some() {
                    self.control_bounds[index] = rect_xywh(right - width, y, width, control_height);
                    controls_left = right - width - 8.0;
                    right -= width + gap;
                }
            }
        }
        // Keep the legacy search presentation when no real center is supplied.
        // A real center uses the space remaining after both side slots are measured.
        let has_center = self.center.is_some();
        if let Some(trailing) = &mut self.trailing {
            let available = if has_center {
                (controls_left - slots_left).max(0.0)
            } else {
                (controls_left - self.bounds.min.x).max(0.0) * 0.4
            };
            let size = measured_slot_size(trailing.as_ref(), Vec2::new(available, height));
            arrange_title_slot(
                trailing.as_mut(),
                Vec2::new(
                    controls_left - size.x,
                    self.bounds.min.y + (height - size.y).max(0.0) * 0.5,
                ),
                size,
            );
        }
        if let Some(leading) = &mut self.leading {
            let left = slots_left;
            let right = if let Some(trailing) = &self.trailing {
                trailing.bounds().min.x - 8.0
            } else {
                controls_left
            };
            let size =
                measured_slot_size(leading.as_ref(), Vec2::new((right - left).max(0.0), height));
            arrange_title_slot(
                leading.as_mut(),
                Vec2::new(left, self.bounds.min.y + (height - size.y).max(0.0) * 0.5),
                size,
            );
        }
        let left = self
            .leading
            .as_ref()
            .map_or(slots_left, |slot| slot.bounds().max.x + 8.0)
            .min(controls_left);
        let right = self
            .trailing
            .as_ref()
            .map_or(controls_left, |slot| slot.bounds().min.x - 8.0)
            .max(left);
        if let Some(center) = &mut self.center {
            let size =
                measured_slot_size(center.as_ref(), Vec2::new((right - left).max(0.0), height));
            let x = (self.bounds.min.x + (self.bounds.width() - size.x) * 0.5)
                .clamp(left, (right - size.x).max(left));
            arrange_title_slot(
                center.as_mut(),
                Vec2::new(x, self.bounds.min.y + (height - size.y).max(0.0) * 0.5),
                size,
            );
        }
    }

    fn render_command_center(&self, renderer: &mut Renderer) {
        let command = self.command_bounds();
        if command.width() <= 0.0 || command.height() <= 0.0 {
            return;
        }
        let active = self.command_hovered || self.command_pressed;
        let fill = if self.command_pressed {
            blend_color(
                self.style.control_hover_background,
                self.style.command_background,
                0.35,
            )
        } else if self.command_hovered {
            self.style.control_hover_background
        } else {
            self.style.command_background
        };
        let border = if active {
            blend_color(self.style.border, self.style.text, 0.24)
        } else {
            self.style.border
        };
        let fg = if active {
            self.style.text
        } else {
            self.style.muted
        };
        renderer.draw_rounded_rect(
            command,
            CornerRadii::same(6.0),
            Some(fill),
            Some(StrokeStyle::new(border, 1.0)),
        );

        // Optional VS Code-style shortcut keycap badge on the trailing side.
        let shortcut_font = 9.5;
        let badge_layout = self.command_shortcut.as_deref().and_then(|shortcut| {
            let text_size = eui::widgets::widget::estimate_text_size(shortcut, shortcut_font);
            let badge_w = (text_size.x + 10.0).ceil();
            let badge_h = (command.height() - 7.0).clamp(14.0, 17.0);
            if command.width() < badge_w + 96.0 {
                return None;
            }
            let rect = rect_xywh(
                command.max.x - 5.0 - badge_w,
                command.min.y + (command.height() - badge_h) * 0.5,
                badge_w,
                badge_h,
            );
            Some((shortcut, text_size, rect))
        });

        let pad_x = 10.0;
        let content_left = command.min.x + pad_x;
        let content_right = badge_layout
            .as_ref()
            .map_or(command.max.x - pad_x, |(_, _, rect)| rect.min.x - 8.0);
        let max_content_w = (content_right - content_left).max(0.0);

        let icon_size = 11.0;
        let icon_gap = 6.0;
        let label_font = 11.0;
        let max_label_w = (max_content_w - icon_size - icon_gap).max(0.0);
        let display_text = if max_label_w > 4.0 && !self.command_text.is_empty() {
            eui::widgets::widget::ellipsize_to_width(
                &self.command_text,
                "…",
                max_label_w,
                |candidate| eui::widgets::widget::estimate_text_size(candidate, label_font).x,
            )
        } else {
            String::new()
        };
        let label_size = if display_text.is_empty() {
            Vec2::ZERO
        } else {
            eui::widgets::widget::estimate_text_size(&display_text, label_font)
        };
        let group_w = if display_text.is_empty() {
            icon_size
        } else {
            icon_size + icon_gap + label_size.x
        };
        let ideal_x = command.min.x + (command.width() - group_w) * 0.5;
        let group_x = ideal_x.clamp(content_left, (content_right - group_w).max(content_left));

        if max_content_w >= icon_size {
            renderer.push_clip(rect_xywh(
                content_left,
                command.min.y,
                max_content_w,
                command.height(),
            ));
            let center_y = command.min.y + command.height() * 0.5;
            render_search_icon(renderer, Vec2::new(group_x, center_y), icon_size, fg);
            if !display_text.is_empty() {
                renderer.draw_text(
                    Vec2::new(
                        group_x + icon_size + icon_gap,
                        command.min.y + (command.height() - label_size.y) * 0.5,
                    ),
                    &display_text,
                    fg,
                    label_font,
                    Some(max_label_w),
                );
            }
            renderer.pop_clip();
        }

        if let Some((shortcut, text_size, badge_rect)) = badge_layout {
            let badge_fill = blend_color(fill, self.style.text, if active { 0.09 } else { 0.05 });
            let badge_border = blend_color(border, fill, 0.35);
            let badge_fg = if active {
                self.style.muted
            } else {
                blend_color(self.style.muted, fill, 0.18)
            };
            renderer.draw_rounded_rect(
                badge_rect,
                CornerRadii::same(3.5),
                Some(badge_fill),
                Some(StrokeStyle::new(badge_border, 1.0)),
            );
            renderer.draw_text(
                Vec2::new(
                    badge_rect.min.x + (badge_rect.width() - text_size.x) * 0.5,
                    badge_rect.min.y + (badge_rect.height() - text_size.y) * 0.5,
                ),
                shortcut,
                badge_fg,
                shortcut_font,
                None,
            );
        }
    }
}

impl Widget for WorkbenchTitleBar {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(720.0, 35.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        self.layout_slots();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        if self.bounds.height() <= 0.0 {
            return;
        }
        if self.center.is_none() {
            self.render_command_center(renderer);
        }
        if let Some(slot) = &self.leading {
            renderer.render_widget(slot.as_ref());
        }
        if let Some(slot) = &self.center {
            renderer.render_widget(slot.as_ref());
        }
        if let Some(slot) = &self.trailing {
            renderer.render_widget(slot.as_ref());
        }
        if self.controls_visible || self.exclusive_controls.is_some() {
            for &(index, _) in &self.control_placements {
                let Some(control) = self.control(index) else {
                    continue;
                };
                let bounds = self.control_bounds[index];
                if self.hovered_control == Some(index) || self.pressed_control == Some(index) {
                    renderer.draw_rounded_rect(
                        bounds,
                        CornerRadii::same(self.style.control_corner_radius.max(0.0)),
                        Some(self.style.control_hover_background),
                        None,
                    );
                }
                let icon = title_bar_control_icon_bounds(bounds, self.style.control_inset);
                render_layout_control_icon(
                    renderer,
                    layout_control_icon_geometry(icon, control.edge, control.visible),
                    self.style.control_icon,
                );
            }
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty
            || [&self.leading, &self.center, &self.trailing]
                .into_iter()
                .flatten()
                .any(|slot| slot.invalidation().needs_layout())
        {
            WidgetInvalidation::Layout
        } else if self.dirty
            || self.leading.as_ref().is_some_and(|slot| slot.is_dirty())
            || self.center.as_ref().is_some_and(|slot| slot.is_dirty())
            || self.trailing.as_ref().is_some_and(|slot| slot.is_dirty())
        {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for slot in [&mut self.leading, &mut self.center, &mut self.trailing]
            .into_iter()
            .flatten()
        {
            slot.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for slot in [&self.leading, &self.center, &self.trailing]
            .into_iter()
            .flatten()
        {
            visitor(slot.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for slot in [&mut self.leading, &mut self.center, &mut self.trailing]
            .into_iter()
            .flatten()
        {
            visitor(slot.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            self.style = WorkbenchTitleBarStyle::from_theme(theme);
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

impl eui::WidgetSurface for WorkbenchTitleBar {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkbenchBottomBarStyle {
    pub background: Color32,
    pub text: Color32,
}

impl WorkbenchBottomBarStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        Self {
            background: theme.palette.surface,
            text: theme.palette.muted,
        }
    }
}

impl Default for WorkbenchBottomBarStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

/// Alignment edge for structured status bar entries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusBarAlignment {
    Left,
    Right,
}

/// Optional structured status bar item matching VS Code's status bar model.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusBarItem {
    pub id: String,
    pub text: String,
    pub alignment: StatusBarAlignment,
    /// Higher priority items remain visible longer when the bar narrows.
    pub priority: i32,
    pub tooltip: Option<String>,
    pub action: Option<String>,
}

impl StatusBarItem {
    pub fn new(id: impl Into<String>, text: impl Into<String>, alignment: StatusBarAlignment) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            alignment,
            priority: 0,
            tooltip: None,
            action: None,
        }
    }

    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn with_action(mut self, action: impl Into<String>) -> Self {
        self.action = Some(action.into());
        self
    }
}

pub struct WorkbenchBottomBar {
    id: WidgetId,
    bounds: Rect,
    left: Option<WidgetRef>,
    center: Option<WidgetRef>,
    right: Option<WidgetRef>,
    fallback_left: String,
    fallback_center: String,
    fallback_right: String,
    items: Vec<StatusBarItem>,
    item_bounds: Vec<(String, Rect)>,
    hovered_item: Option<String>,
    style: WorkbenchBottomBarStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for WorkbenchBottomBar {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkbenchBottomBar {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            left: None,
            center: None,
            right: None,
            fallback_left: "main".into(),
            fallback_center: String::new(),
            fallback_right: "Ln 1, Col 1   UTF-8".into(),
            items: Vec::new(),
            item_bounds: Vec::new(),
            hovered_item: None,
            style: WorkbenchBottomBarStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_left(&mut self, slot: Option<WidgetRef>) {
        self.left = slot;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_center(&mut self, slot: Option<WidgetRef>) {
        self.center = slot;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_right(&mut self, slot: Option<WidgetRef>) {
        self.right = slot;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn left(&self) -> Option<&dyn Widget> {
        self.left.as_deref()
    }

    pub fn center(&self) -> Option<&dyn Widget> {
        self.center.as_deref()
    }

    pub fn right(&self) -> Option<&dyn Widget> {
        self.right.as_deref()
    }

    pub fn style(&self) -> &WorkbenchBottomBarStyle {
        &self.style
    }

    pub fn set_style(&mut self, style: WorkbenchBottomBarStyle) {
        self.theme_managed = false;
        if self.style != style {
            self.style = style;
            self.dirty = true;
        }
    }

    pub(crate) fn set_presentation(
        &mut self,
        left: &str,
        right: &str,
        style: WorkbenchBottomBarStyle,
    ) {
        self.fallback_left.clear();
        self.fallback_left.push_str(left);
        self.fallback_right.clear();
        self.fallback_right.push_str(right);
        self.style = style;
        self.dirty = true;
    }

    /// Set the centered footer text when no custom center widget is mounted.
    pub fn set_center_text(&mut self, text: String) -> bool {
        if self.fallback_center == text {
            return false;
        }
        self.fallback_center = text;
        self.dirty = true;
        true
    }

    pub fn items(&self) -> &[StatusBarItem] {
        &self.items
    }

    pub fn set_items(&mut self, items: Vec<StatusBarItem>) {
        self.items = items;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn add_item(&mut self, item: StatusBarItem) {
        self.items.push(item);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn clear_items(&mut self) {
        if !self.items.is_empty() {
            self.items.clear();
            self.item_bounds.clear();
            self.hovered_item = None;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn hovered_item(&self) -> Option<&StatusBarItem> {
        let id = self.hovered_item.as_deref()?;
        self.items.iter().find(|item| item.id == id)
    }

    /// Computes which structured items fit within `total_width`, collapsing lowest priority first.
    pub fn layout_items(&self, origin: Vec2, total_width: f32, height: f32) -> Vec<(String, Rect)> {
        if self.items.is_empty() {
            return Vec::new();
        }
        let pad_x = 10.0;
        let gap = 12.0;
        let available = (total_width - pad_x * 2.0).max(0.0);
        let mut measured: Vec<(usize, f32)> = self
            .items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let w = eui::widgets::widget::estimate_text_size(&item.text, 9.5).x + 8.0;
                (idx, w)
            })
            .collect();
        // Keep highest priority items first when space is constrained.
        measured.sort_by(|(a, _), (b, _)| {
            self.items[*b]
                .priority
                .cmp(&self.items[*a].priority)
                .then_with(|| a.cmp(b))
        });
        let mut used = 0.0;
        let mut keep = vec![false; self.items.len()];
        let mut kept_count = 0usize;
        for (idx, w) in measured {
            let extra = if kept_count == 0 { w } else { w + gap };
            if used + extra <= available {
                used += extra;
                keep[idx] = true;
                kept_count += 1;
            }
        }
        let mut out = Vec::with_capacity(kept_count);
        let mut left_x = origin.x + pad_x;
        let mut right_x = origin.x + total_width - pad_x;
        for (idx, item) in self.items.iter().enumerate() {
            if !keep[idx] {
                continue;
            }
            let w = eui::widgets::widget::estimate_text_size(&item.text, 9.5).x + 8.0;
            match item.alignment {
                StatusBarAlignment::Left => {
                    out.push((item.id.clone(), rect_xywh(left_x, origin.y, w, height)));
                    left_x += w + gap;
                }
                StatusBarAlignment::Right => {
                    right_x -= w;
                    out.push((item.id.clone(), rect_xywh(right_x, origin.y, w, height)));
                    right_x -= gap;
                }
            }
        }
        out
    }

    /// Returns the tooltip text for the currently hovered structured status item, if any.
    pub fn hovered_tooltip(&self) -> Option<&str> {
        let hovered = self.hovered_item.as_deref()?;
        self.items
            .iter()
            .find(|item| item.id == hovered)
            .and_then(|item| item.tooltip.as_deref())
    }

    /// Returns the tooltip text for the structured status item at `position`, if any.
    pub fn tooltip_at(&self, position: Vec2) -> Option<&str> {
        let (id, _) = self
            .item_bounds
            .iter()
            .find(|(_, rect)| rect_contains(*rect, position))?;
        self.items
            .iter()
            .find(|item| item.id == *id)
            .and_then(|item| item.tooltip.as_deref())
    }

    fn layout_slot(slot: &mut Option<WidgetRef>, bounds: Rect, max_width: f32) {
        let Some(slot) = slot else {
            return;
        };
        let preferred = slot.preferred_size();
        let size = Vec2::new(
            preferred.x.min(max_width.max(0.0)),
            preferred.y.min(bounds.height()),
        );
        slot.layout(
            Vec2::new(
                bounds.min.x,
                bounds.min.y + (bounds.height() - size.y).max(0.0) * 0.5,
            ),
            size,
        );
    }
}

impl Widget for WorkbenchBottomBar {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(720.0, 22.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let third = self.bounds.width() / 3.0;
        let left_bounds = rect_xywh(
            self.bounds.min.x + 8.0,
            self.bounds.min.y,
            third,
            max_size.y,
        );
        let center_bounds = rect_xywh(
            self.bounds.min.x + third,
            self.bounds.min.y,
            third,
            max_size.y,
        );
        let right_bounds = rect_xywh(
            self.bounds.max.x - third - 8.0,
            self.bounds.min.y,
            third,
            max_size.y,
        );
        Self::layout_slot(&mut self.left, left_bounds, third);
        if let Some(center) = &mut self.center {
            let preferred = center.preferred_size();
            let size = Vec2::new(
                preferred.x.min(third),
                preferred.y.min(center_bounds.height()),
            );
            center.layout(
                Vec2::new(
                    center_bounds.min.x + (center_bounds.width() - size.x) * 0.5,
                    center_bounds.min.y + (center_bounds.height() - size.y) * 0.5,
                ),
                size,
            );
        }
        if let Some(right) = &mut self.right {
            let preferred = right.preferred_size();
            let size = Vec2::new(
                preferred.x.min(third),
                preferred.y.min(right_bounds.height()),
            );
            right.layout(
                Vec2::new(
                    right_bounds.max.x - size.x,
                    right_bounds.min.y + (right_bounds.height() - size.y) * 0.5,
                ),
                size,
            );
        }
        self.item_bounds = self.layout_items(self.bounds.min, self.bounds.width(), max_size.y);
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        let center_text =
            self.items.is_empty() && self.center.is_none() && !self.fallback_center.is_empty();
        let center_x = self.bounds.min.x + self.bounds.width() * 0.5;
        let center_width = if center_text {
            eui::widgets::widget::estimate_text_size(&self.fallback_center, 9.5)
                .x
                .min(self.bounds.width() / 3.0)
        } else {
            0.0
        };
        let center_left = center_x - center_width * 0.5;
        let center_right = center_x + center_width * 0.5;
        let draw = |renderer: &mut Renderer, text: &str, x: f32, left: f32, right: f32| {
            renderer.push_clip(rect_xywh(
                left,
                self.bounds.min.y,
                (right - left).max(0.0),
                self.bounds.height(),
            ));
            renderer.draw_text(
                Vec2::new(x, self.bounds.min.y + 6.0),
                text,
                self.style.text,
                9.5,
                None,
            );
            renderer.pop_clip();
        };
        if !self.items.is_empty() {
            for (id, rect) in &self.item_bounds {
                if let Some(item) = self.items.iter().find(|it| it.id == *id) {
                    if self.hovered_item.as_deref() == Some(id.as_str()) {
                        renderer.draw_rect(
                            *rect,
                            Some(Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
                            None,
                        );
                    }
                    renderer.draw_text(
                        Vec2::new(rect.min.x + 4.0, self.bounds.min.y + 6.0),
                        &item.text,
                        self.style.text,
                        9.5,
                        None,
                    );
                }
            }
        } else if self.left.is_none() {
            let end = if center_text {
                center_left - 8.0
            } else {
                self.bounds.max.x
            };
            draw(
                renderer,
                &self.fallback_left,
                self.bounds.min.x + 10.0,
                self.bounds.min.x,
                end,
            );
        }
        if center_text {
            draw(
                renderer,
                &self.fallback_center,
                center_left,
                center_left,
                center_right,
            );
        }
        if self.items.is_empty() && self.right.is_none() {
            let start = if center_text {
                center_right + 8.0
            } else {
                self.bounds.min.x
            };
            draw(
                renderer,
                &self.fallback_right,
                (self.bounds.max.x - 178.0).max(start),
                start,
                self.bounds.max.x,
            );
        }
        for slot in [&self.left, &self.center, &self.right]
            .into_iter()
            .flatten()
        {
            renderer.render_widget(slot.as_ref());
        }
        if let Some(id) = self.hovered_item.as_deref()
            && let Some((_, item_rect)) = self.item_bounds.iter().find(|(item_id, _)| item_id == id)
            && let Some(tooltip) = self
                .items
                .iter()
                .find(|item| item.id == id)
                .and_then(|item| item.tooltip.as_deref())
        {
            let font_size = 10.0;
            let measured = eui::widgets::widget::estimate_text_size(tooltip, font_size);
            let tip_w = measured.x + 12.0;
            let tip_h = measured.y + 8.0;
            let max_x = (self.bounds.max.x - tip_w - 4.0).max(self.bounds.min.x + 4.0);
            let tip_x = item_rect.min.x.clamp(self.bounds.min.x + 4.0, max_x);
            let tip_y = self.bounds.min.y - tip_h - 4.0;
            let tip_rect = rect_xywh(tip_x, tip_y, tip_w, tip_h);
            renderer.draw_rounded_rect(
                tip_rect,
                math::CornerRadii::same(4.0),
                Some(self.style.background),
                Some(eui::StrokeStyle::new(
                    Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                    1.0,
                )),
            );
            renderer.draw_text(
                Vec2::new(tip_rect.min.x + 6.0, tip_rect.min.y + 4.0),
                tooltip,
                self.style.text,
                font_size,
                None,
            );
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty
            || self.left.as_ref().is_some_and(|slot| slot.is_dirty())
            || self.center.as_ref().is_some_and(|slot| slot.is_dirty())
            || self.right.as_ref().is_some_and(|slot| slot.is_dirty())
        {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for slot in [&mut self.left, &mut self.center, &mut self.right]
            .into_iter()
            .flatten()
        {
            slot.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for slot in [&self.left, &self.center, &self.right]
            .into_iter()
            .flatten()
        {
            visitor(slot.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for slot in [&mut self.left, &mut self.center, &mut self.right]
            .into_iter()
            .flatten()
        {
            visitor(slot.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            self.style = WorkbenchBottomBarStyle::from_theme(theme);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn handle_event(&mut self, ctx: &mut eui::EventContext<'_>, event: &eui::UiEvent) {
        if self.items.is_empty() || ctx.phase() != eui::UiEventPhase::Target {
            return;
        }
        if let eui::UiEventKind::Pointer(pointer) = &event.kind {
            let hit = self
                .item_bounds
                .iter()
                .find(|(_, rect)| rect_contains(*rect, pointer.position))
                .map(|(id, _)| id.clone());
            match pointer.kind {
                eui::PointerEventKind::Leave | eui::PointerEventKind::Cancel => {
                    if self.hovered_item.take().is_some() {
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                eui::PointerEventKind::Enter | eui::PointerEventKind::Move => {
                    if self.hovered_item != hit {
                        self.hovered_item = hit;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                eui::PointerEventKind::Down if pointer.button == eui::PointerButton::Primary => {
                    if let Some(id) = hit
                        && let Some(item) = self.items.iter().find(|it| it.id == id)
                    {
                        let value = item.action.clone().unwrap_or_else(|| item.id.clone());
                        ctx.emit_action_value(
                            eui::UiActionKind::Activated,
                            eui::UiActionValue::Text(value),
                        );
                        ctx.stop_propagation();
                    }
                }
                _ => {}
            }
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

impl eui::WidgetSurface for WorkbenchBottomBar {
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

/// Keep the visual glyph square even when a host supplies a taller title bar.
fn title_bar_control_icon_bounds(bounds: Rect, inset: f32) -> Rect {
    let side = (bounds.width().min(bounds.height()) - 2.0 * inset.max(0.0)).clamp(0.0, 16.0);
    Rect::from_center_size((bounds.min + bounds.max) * 0.5, Vec2::splat(side))
}

#[derive(Clone, Copy)]
pub(crate) struct LayoutControlIconGeometry {
    pub outline: Rect,
    pub divider: [Vec2; 2],
    pub collapsed_indicator: Option<Rect>,
}

pub(crate) fn layout_control_icon_geometry(
    bounds: Rect,
    edge: WorkbenchBarEdge,
    expanded: bool,
) -> LayoutControlIconGeometry {
    let divider = match edge {
        WorkbenchBarEdge::Left => bounds.min.x + bounds.width() / 3.0,
        WorkbenchBarEdge::Right => bounds.min.x + bounds.width() * 2.0 / 3.0,
        WorkbenchBarEdge::Bottom => bounds.min.y + bounds.height() * 2.0 / 3.0,
    };
    let divider_segment = match edge {
        WorkbenchBarEdge::Left | WorkbenchBarEdge::Right => [
            Vec2::new(divider, bounds.min.y),
            Vec2::new(divider, bounds.max.y),
        ],
        WorkbenchBarEdge::Bottom => [
            Vec2::new(bounds.min.x, divider),
            Vec2::new(bounds.max.x, divider),
        ],
    };
    let collapsed_indicator = if expanded {
        None
    } else {
        let thickness = bounds.width().min(bounds.height()) / 9.0;
        let length = bounds.width().min(bounds.height()) / 2.0;
        let center = match edge {
            WorkbenchBarEdge::Left | WorkbenchBarEdge::Right => {
                Vec2::new(divider, (bounds.min.y + bounds.max.y) * 0.5)
            }
            WorkbenchBarEdge::Bottom => Vec2::new((bounds.min.x + bounds.max.x) * 0.5, divider),
        };
        Some(match edge {
            WorkbenchBarEdge::Left | WorkbenchBarEdge::Right => {
                Rect::from_center_size(center, Vec2::new(thickness, length))
            }
            WorkbenchBarEdge::Bottom => {
                Rect::from_center_size(center, Vec2::new(length, thickness))
            }
        })
    };
    LayoutControlIconGeometry {
        outline: bounds,
        divider: divider_segment,
        collapsed_indicator,
    }
}

pub(crate) fn render_layout_control_icon(
    renderer: &mut Renderer,
    geometry: LayoutControlIconGeometry,
    color: Color32,
) {
    let stroke = StrokeStyle::new(color, 1.0);
    let radius = (geometry.outline.width().min(geometry.outline.height()) * 2.0 / 18.0).max(1.0);
    renderer.draw_rounded_rect(
        geometry.outline,
        CornerRadii::same(radius),
        None,
        Some(stroke),
    );
    if let Some(indicator) = geometry.collapsed_indicator {
        renderer.draw_rounded_rect(
            indicator,
            CornerRadii::same(indicator.width().min(indicator.height()) * 0.5),
            Some(color),
            None,
        );
    } else {
        renderer.draw_polyline(&geometry.divider, stroke, false);
    }
}

fn measured_slot_size(slot: &dyn Widget, available: Vec2) -> Vec2 {
    if !slot.visibility().participates_in_layout() {
        return Vec2::ZERO;
    }
    let constraints = LayoutConstraints::loose(available);
    constraints.constrain(slot.measure(constraints))
}

fn arrange_title_slot(slot: &mut dyn Widget, origin: Vec2, size: Vec2) {
    if slot.layout_support() == LayoutSupport::Slot {
        slot.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    } else {
        slot.layout(origin, size);
    }
}

fn collect_slot_interactive_regions(slot: &dyn Widget, clip: Rect, regions: &mut Vec<Rect>) {
    if !slot.visibility().is_visible() {
        return;
    }
    let Some(bounds) = clipped_region(slot.bounds(), clip) else {
        return;
    };
    match slot.hit_test_behavior() {
        HitTestBehavior::SelfAndChildren => regions.push(bounds),
        HitTestBehavior::None => {}
        HitTestBehavior::ChildrenOnly => {
            slot.visit_children(&mut |child| {
                collect_slot_interactive_regions(child, bounds, regions);
            });
        }
    }
}

fn clipped_region(bounds: Rect, clip: Rect) -> Option<Rect> {
    let bounds = Rect::from_min_max(
        Vec2::new(bounds.min.x.max(clip.min.x), bounds.min.y.max(clip.min.y)),
        Vec2::new(bounds.max.x.min(clip.max.x), bounds.max.y.min(clip.max.y)),
    );
    (bounds.width() > 0.0 && bounds.height() > 0.0).then_some(bounds)
}

fn push_clipped_region(regions: &mut Vec<Rect>, bounds: Rect, clip: Rect) {
    if let Some(bounds) = clipped_region(bounds, clip) {
        regions.push(bounds);
    }
}

fn rect_xywh(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.0
        && rect.height() > 0.0
        && point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}

fn default_command_shortcut() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘P"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+P"
    }
}

fn render_search_icon(renderer: &mut Renderer, origin_mid_left: Vec2, size: f32, color: Color32) {
    let radius = size * 0.32;
    let lens_center = Vec2::new(
        origin_mid_left.x + radius + 0.6,
        origin_mid_left.y - size * 0.08,
    );
    renderer.draw_circle(lens_center, radius, None, Some(StrokeStyle::new(color, 1.25)));
    let diag = radius * std::f32::consts::FRAC_1_SQRT_2;
    let handle_start = Vec2::new(lens_center.x + diag, lens_center.y + diag);
    let handle_end = Vec2::new(
        origin_mid_left.x + size - 0.5,
        origin_mid_left.y + size * 0.42,
    );
    renderer.draw_polyline_aa(&[handle_start, handle_end], StrokeStyle::new(color, 1.35));
}

fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |from: u8, to: u8| -> u8 {
        ((from as f32) + ((to as f32) - (from as f32)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

#[cfg(test)]
mod tests {
    use eui::Label;

    use super::*;

    #[test]
    fn refresh_audit_bar_styles_skip_equal_values_and_preserve_geometry_changes() {
        let mut title = WorkbenchTitleBar::new();
        title.set_leading(Some(Box::new(eui::Button::new("Menu"))));
        title.layout(Vec2::ZERO, Vec2::new(1000., 35.));
        title.mark_clean();
        title.set_style(*title.style());
        assert_eq!(title.invalidation(), WidgetInvalidation::Clean);
        let before = title.leading().unwrap().bounds();
        let mut style = *title.style();
        style.background = Color32::from_rgb(77, 13, 24);
        title.set_style(style);
        assert_eq!(title.invalidation(), WidgetInvalidation::Paint);
        title.mark_clean();
        style.leading_inset += 20.;
        title.set_style(style);
        assert_eq!(title.invalidation(), WidgetInvalidation::Layout);
        title.layout(Vec2::ZERO, Vec2::new(1000., 35.));
        assert!(title.leading().unwrap().bounds().min.x > before.min.x);

        let mut bottom = WorkbenchBottomBar::new();
        bottom.layout(Vec2::ZERO, Vec2::new(1000., 22.));
        bottom.mark_clean();
        bottom.set_style(*bottom.style());
        assert_eq!(bottom.invalidation(), WidgetInvalidation::Clean);
        let mut style = *bottom.style();
        style.text = Color32::from_rgb(1, 201, 35);
        bottom.set_style(style);
        assert_eq!(bottom.invalidation(), WidgetInvalidation::Paint);
    }

    struct SlotProbe {
        id: WidgetId,
        bounds: Rect,
        measured: Vec2,
        child: Option<Box<SlotProbe>>,
        layout_dirty: bool,
    }

    impl SlotProbe {
        fn new(width: f32, height: f32) -> Self {
            Self {
                id: Uuid::new_v4(),
                bounds: zero_rect(),
                measured: Vec2::new(width, height),
                child: None,
                layout_dirty: false,
            }
        }
    }

    impl Widget for SlotProbe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            // Deliberately differs from measure to detect preferred-size shortcuts.
            Vec2::new(2000.0, 200.0)
        }
        fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
            constraints.constrain(self.measured)
        }
        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + max_size);
            if let Some(child) = &mut self.child {
                child.layout(
                    origin,
                    LayoutConstraints::loose(max_size).constrain(child.measured),
                );
            }
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, _renderer: &mut Renderer) {}
        fn invalidation(&self) -> WidgetInvalidation {
            if self.layout_dirty {
                WidgetInvalidation::Layout
            } else {
                WidgetInvalidation::Clean
            }
        }
        fn mark_clean(&mut self) {
            self.layout_dirty = false;
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            if let Some(child) = &self.child {
                visitor(child.as_ref());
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
                hit_test_behavior: {
                    if self.child.is_some() {
                        HitTestBehavior::ChildrenOnly
                    } else {
                        HitTestBehavior::SelfAndChildren
                    }
                },
                ..eui::WidgetPolicy::DEFAULT
            }
        }
    }

    #[test]
    fn title_bar_controls_and_icons_stay_square_when_bar_height_changes() {
        for height in [35.0, 48.0, 64.0] {
            let mut bar = WorkbenchTitleBar::new();
            bar.layout(Vec2::new(20.0, 10.0), Vec2::new(1200.0, height));
            for bounds in bar.control_bounds() {
                assert_eq!(bounds.size(), Vec2::splat(26.0));
                assert_eq!((bounds.min.y + bounds.max.y) * 0.5, 10.0 + height * 0.5);
                let icon = title_bar_control_icon_bounds(*bounds, bar.style.control_inset);
                assert_eq!(icon.size(), Vec2::splat(16.0));
                assert_eq!((icon.min + icon.max) * 0.5, (bounds.min + bounds.max) * 0.5);
                for edge in [
                    WorkbenchBarEdge::Left,
                    WorkbenchBarEdge::Bottom,
                    WorkbenchBarEdge::Right,
                ] {
                    for expanded in [false, true] {
                        let geometry = layout_control_icon_geometry(icon, edge, expanded);
                        assert_eq!(geometry.outline.size(), Vec2::splat(16.0));
                    }
                }
            }
        }
    }

    #[test]
    fn title_bar_icon_fits_small_and_non_square_custom_control_bounds() {
        for size in [
            Vec2::new(26., 38.),
            Vec2::new(38., 26.),
            Vec2::new(14., 12.),
            Vec2::splat(4.),
        ] {
            let bounds = Rect::from_center_size(Vec2::new(50., 60.), size);
            let icon = title_bar_control_icon_bounds(bounds, 5.);
            assert_eq!(icon.width(), icon.height());
            assert!(icon.width() <= 16.);
            assert!(icon.min.x >= bounds.min.x && icon.max.x <= bounds.max.x);
            assert!(icon.min.y >= bounds.min.y && icon.max.y <= bounds.max.y);
        }
    }

    #[test]
    fn title_bar_real_center_uses_measure_and_window_center() {
        let mut bar = WorkbenchTitleBar::new();
        bar.set_center(Some(Box::new(SlotProbe::new(160.0, 32.0))));
        bar.layout(Vec2::new(30.0, 10.0), Vec2::new(1440.0, 48.0));
        let center = bar.center().unwrap().bounds();
        assert_eq!(center.size(), Vec2::new(160.0, 32.0));
        assert_eq!((center.min + center.max) * 0.5, Vec2::new(750.0, 34.0));
        // This point was inside the old 480px fallback, but is now empty background.
        assert!(bar.is_drag_region(Vec2::new(570.0, 34.0)));
        assert_eq!(bar.command_bounds(), center);
    }

    #[test]
    fn title_bar_center_shifts_only_when_side_content_requires_it() {
        for (leading_width, trailing_width) in [(540.0, 50.0), (50.0, 480.0)] {
            let mut bar = WorkbenchTitleBar::new();
            bar.set_leading(Some(Box::new(SlotProbe::new(leading_width, 28.0))));
            bar.set_center(Some(Box::new(SlotProbe::new(300.0, 32.0))));
            bar.set_trailing(Some(Box::new(SlotProbe::new(trailing_width, 28.0))));
            bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
            let center = bar.center().unwrap().bounds();
            assert_eq!(center.width(), 300.0);
            assert!(center.min.x >= bar.leading().unwrap().bounds().max.x + 8.0);
            assert!(center.max.x <= bar.trailing().unwrap().bounds().min.x - 8.0);
            assert!(bar.trailing().unwrap().bounds().max.x < bar.control_bounds()[1].min.x);
            if leading_width > trailing_width {
                assert_eq!(center.min.x, bar.leading().unwrap().bounds().max.x + 8.0);
            } else {
                assert_eq!(center.max.x, bar.trailing().unwrap().bounds().min.x - 8.0);
            }
        }
    }

    #[test]
    fn title_bar_large_center_is_bounded_in_narrow_windows() {
        for width in [180.0, 300.0, 900.0] {
            let mut bar = WorkbenchTitleBar::new();
            bar.set_leading(Some(Box::new(SlotProbe::new(24.0, 28.0))));
            bar.set_center(Some(Box::new(SlotProbe::new(1400.0, 100.0))));
            bar.set_trailing(Some(Box::new(SlotProbe::new(24.0, 28.0))));
            bar.layout(Vec2::ZERO, Vec2::new(width, 35.0));
            let center = bar.center().unwrap().bounds();
            assert!(center.min.x >= bar.leading().unwrap().bounds().max.x + 8.0);
            assert!(center.max.x <= bar.trailing().unwrap().bounds().min.x - 8.0);
            assert_eq!(center.height(), 35.0);
            assert_eq!(center.min.y, 0.0);
            assert!(center.width() >= 0.0);
        }
    }

    #[test]
    fn title_bar_assigns_exact_slot_to_large_button() {
        let mut bar = WorkbenchTitleBar::new();
        let mut button = eui::Button::new("Run");
        button.style_mut().min_size = Vec2::new(900.0, 70.0);
        bar.set_center(Some(Box::new(button)));
        bar.layout(Vec2::ZERO, Vec2::new(300.0, 35.0));
        let center = bar.center().unwrap().bounds();
        assert_eq!(center.height(), 35.0);
        assert_eq!(center.min.x, bar.control_bounds()[0].max.x + 8.0);
        assert_eq!(center.max.x, bar.control_bounds()[1].min.x - 8.0);
    }

    #[test]
    fn title_bar_fallback_keeps_legacy_search_size_and_drag_exclusion() {
        let mut bar = WorkbenchTitleBar::new();
        bar.layout(Vec2::new(30.0, 10.0), Vec2::new(1200.0, 35.0));
        assert_eq!(bar.command_bounds(), rect_xywh(426.0, 16.0, 408.0, 23.0));
        assert!(!bar.is_drag_region(Vec2::new(630.0, 27.5)));
        bar.set_center(Some(Box::new(SlotProbe::new(100.0, 28.0))));
        bar.layout(Vec2::new(30.0, 10.0), Vec2::new(1200.0, 35.0));
        assert!(bar.is_drag_region(Vec2::new(460.0, 27.5)));
    }

    #[test]
    fn title_bar_transparent_center_only_excludes_actual_children() {
        let mut probe = SlotProbe::new(300.0, 32.0);
        probe.child = Some(Box::new(SlotProbe::new(32.0, 32.0)));
        let mut bar = WorkbenchTitleBar::new();
        bar.set_center(Some(Box::new(probe)));
        bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
        assert!(!bar.is_drag_region(Vec2::new(466.0, 24.0)));
        assert!(bar.is_drag_region(Vec2::new(600.0, 24.0)));
        for control in bar.control_bounds() {
            assert!(!bar.is_drag_region((control.min + control.max) * 0.5));
        }
    }

    #[test]
    fn title_bar_child_measure_changes_propagate_layout_invalidation() {
        let mut bar = WorkbenchTitleBar::new();
        bar.set_center(Some(Box::new(SlotProbe::new(160.0, 32.0))));
        bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
        bar.mark_clean();
        assert_eq!(bar.invalidation(), WidgetInvalidation::Clean);
        let child = bar
            .center
            .as_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<SlotProbe>()
            .unwrap();
        child.measured.x = 220.0;
        child.layout_dirty = true;
        assert_eq!(bar.invalidation(), WidgetInvalidation::Layout);
        bar.layout(Vec2::ZERO, Vec2::new(1200.0, 48.0));
        assert_eq!(bar.center().unwrap().bounds().width(), 220.0);
    }

    #[test]
    fn title_bar_slots_avoid_center_and_system_layout_controls() {
        let mut bar = WorkbenchTitleBar::new();
        bar.set_leading(Some(Box::new(Label::new("menu"))));
        bar.set_center(Some(Box::new(Label::new("command"))));
        bar.set_trailing(Some(Box::new(Label::new("actions"))));
        bar.layout(Vec2::ZERO, Vec2::new(1200.0, 35.0));

        let leading = bar.leading().unwrap().bounds();
        let center = bar.center().unwrap().bounds();
        let trailing = bar.trailing().unwrap().bounds();
        assert!(leading.max.x <= center.min.x);
        assert!(center.max.x <= trailing.min.x);
        assert!(trailing.max.x <= bar.control_bounds()[1].min.x);
        assert!(bar.control_bounds()[0].max.x < leading.min.x);
        assert!(bar.control_bounds()[1].min.x > center.max.x);
        assert!(!bar.is_drag_region((leading.min + leading.max) * 0.5));
        assert!(!bar.is_drag_region((center.min + center.max) * 0.5));
        assert!(
            !bar.is_drag_region((bar.control_bounds()[0].min + bar.control_bounds()[0].max) * 0.5)
        );
    }

    #[test]
    fn primary_control_replaces_application_name_after_native_window_buttons() {
        let mut bar = WorkbenchTitleBar::new();
        let mut style = *bar.style();
        style.leading_inset = 78.0;
        bar.set_style(style);
        bar.set_leading(Some(Box::new(Label::new("menu"))));
        bar.layout(Vec2::ZERO, Vec2::new(1200.0, 35.0));

        assert_eq!(bar.control_bounds()[0].min.x, 73.0);
        assert_eq!(bar.leading().unwrap().bounds().min.x, 107.0);
        assert!(bar.control_bounds()[1].min.x > 1100.0);
    }

    #[test]
    fn control_hover_and_press_clear_on_pointer_leave() {
        let mut bar = WorkbenchTitleBar::new();
        bar.layout(Vec2::ZERO, Vec2::new(1200.0, 35.0));
        let right = (bar.control_bounds()[2].min + bar.control_bounds()[2].max) * 0.5;
        bar.update_controls(&EventState {
            pointer: Some(eui::PointerState {
                position: right,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        assert!(bar.has_hovered_control());
        assert!(bar.has_pressed_control());

        bar.update_controls(&EventState::default());
        assert!(!bar.has_hovered_control());
        assert!(!bar.has_pressed_control());
    }

    #[test]
    fn bottom_bar_slots_keep_left_center_and_right_alignment() {
        let mut bar = WorkbenchBottomBar::new();
        bar.set_left(Some(Box::new(Label::new("left"))));
        bar.set_center(Some(Box::new(Label::new("center"))));
        bar.set_right(Some(Box::new(Label::new("right"))));
        bar.layout(Vec2::ZERO, Vec2::new(900.0, 22.0));

        let left = bar.left().unwrap().bounds();
        let center = bar.center().unwrap().bounds();
        let right = bar.right().unwrap().bounds();
        assert!(left.min.x < center.min.x);
        assert!(center.max.x < right.max.x);
        assert!(((center.min.x + center.max.x) * 0.5 - 450.0).abs() < 0.01);
        assert!(right.max.x <= 892.0);
    }
}
