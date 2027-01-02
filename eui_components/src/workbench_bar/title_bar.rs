use eui::{
    EventState, Renderer, StrokeStyle, Widget, WidgetId, WidgetInvalidation, WidgetRef,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    LayoutControlPlacement, WorkbenchBarEdge, WorkbenchTitleBarControl, arrange_title_slot,
    blend_color, collect_slot_interactive_regions, default_command_shortcut,
    layout_control_icon_geometry, measured_slot_size, push_clipped_region, rect_contains,
    rect_xywh, render_layout_control_icon, render_search_icon, title_bar_control_icon_bounds,
    zero_rect,
};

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
    pub(super) center: Option<WidgetRef>,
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
    pub(super) style: WorkbenchTitleBarStyle,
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

