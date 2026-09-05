//! 分段选择控件，用于在少量互斥选项之间切换。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme, SelectionPositionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 每个分段的唯一标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SegmentId(Uuid);

impl Default for SegmentId {
    fn default() -> Self {
        Self::new()
    }
}

impl SegmentId {
    pub fn new() -> Self {
        SegmentId(Uuid::new_v4())
    }

    pub fn as_uuid(self) -> Uuid {
        self.0
    }

    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

/// 单个分段的配置。
#[derive(Clone, Debug)]
pub struct SegmentItem {
    pub id: SegmentId,
    pub label: String,
    pub enabled: bool,
}

impl SegmentItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: SegmentId::new(),
            label: label.into(),
            enabled: true,
        }
    }
}

/// 分段选择控件，允许在多个选项之间切换。
#[derive(Clone, Debug)]
pub struct SegmentedControl {
    id: WidgetId,
    segments: Vec<SegmentItem>,
    style: SegmentedStyle,
    bounds: Rect,
    segment_bounds: Vec<Rect>,
    text_origins: Vec<Vec2>,
    selected: Option<usize>,
    hovered: Option<usize>,
    pressed: Option<usize>,
    focused: bool,
    focus_visible: bool,
    enabled: bool,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionPositionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl SegmentedControl {
    pub fn new(labels: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let segments: Vec<SegmentItem> = labels
            .into_iter()
            .map(|label| SegmentItem::new(label))
            .collect();
        let selected = if segments.is_empty() { None } else { Some(0) };
        Self::themed(
            segments,
            selected,
            SegmentedStyle::from_theme(&Theme::default()),
            true,
        )
    }

    fn themed(
        segments: Vec<SegmentItem>,
        selected: Option<usize>,
        style: SegmentedStyle,
        theme_managed: bool,
    ) -> Self {
        let mut selection_motion = SelectionPositionMotion::default();
        selection_motion.snap_to(selected.unwrap_or_default() as f32);
        Self {
            id: Uuid::new_v4(),
            segments,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            segment_bounds: Vec::new(),
            text_origins: Vec::new(),
            selected,
            hovered: None,
            pressed: None,
            focused: false,
            focus_visible: false,
            enabled: true,
            interaction_motion: InteractionMotion::default(),
            selection_motion,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn with_style(mut self, style: SegmentedStyle) -> Self {
        self.style = style;
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        self
    }

    pub fn set_style(&mut self, style: SegmentedStyle) {
        self.theme_managed = false;
        self.declarative_managed = false;
        if self.style != style {
            self.style = style;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn style(&self) -> &SegmentedStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SegmentedStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn segments(&self) -> &[SegmentItem] {
        &self.segments
    }

    pub fn segments_mut(&mut self) -> &mut [SegmentItem] {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.segments
    }

    pub fn push_segment(&mut self, segment: SegmentItem) {
        self.segments.push(segment);
        if self.selected.is_none() {
            self.selected = Some(0);
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn remove_segment(&mut self, id: SegmentId) {
        if let Some(index) = self.segments.iter().position(|s| s.id == id) {
            self.segments.remove(index);
            if let Some(selected) = self.selected {
                if selected == index {
                    if self.segments.is_empty() {
                        self.selected = None;
                    } else if index >= self.segments.len() {
                        self.selected = Some(self.segments.len() - 1);
                    }
                } else if selected > index {
                    self.selected = Some(selected - 1);
                }
            }
            if let Some(hovered) = self.hovered {
                if hovered == index {
                    self.hovered = None;
                } else if hovered > index {
                    self.hovered = Some(hovered - 1);
                }
            }
            if let Some(pressed) = self.pressed {
                if pressed == index {
                    self.pressed = None;
                } else if pressed > index {
                    self.pressed = Some(pressed - 1);
                }
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn selected(&self) -> Option<SegmentId> {
        self.selected.map(|index| self.segments[index].id)
    }

    pub fn set_selected(&mut self, id: SegmentId) {
        if let Some(index) = self.segments.iter().position(|s| s.id == id)
            && self.selected != Some(index)
        {
            self.selected = Some(index);
            self.dirty = true;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered = None;
                self.pressed = None;
                self.focused = false;
                self.focus_visible = false;
                self.interaction_motion.snap_to(false, false, false);
            }
            self.dirty = true;
        }
    }

    fn segment_size(&self, label: &str) -> Vec2 {
        let text = estimate_text_size(label, self.style.font_size);
        let width =
            (text.x + self.style.segment_padding.x * 2.0).max(self.style.min_segment_size.x);
        let height =
            (text.y + self.style.segment_padding.y * 2.0).max(self.style.min_segment_size.y);
        Vec2::new(width, height)
    }

    fn compute_preferred(&self) -> Vec2 {
        if self.segments.is_empty() {
            return Vec2::new(
                self.style
                    .min_size
                    .x
                    .max(self.style.control_padding.x * 2.0),
                self.style
                    .min_size
                    .y
                    .max(self.style.control_padding.y * 2.0 + self.style.min_segment_size.y),
            );
        }

        let mut width = self.style.control_padding.x * 2.0;
        let mut height = self.style.min_segment_size.y;
        for (index, segment) in self.segments.iter().enumerate() {
            let size = self.segment_size(&segment.label);
            width += size.x;
            if index + 1 < self.segments.len() {
                width += self.style.segment_spacing;
            }
            height = height.max(size.y);
        }
        height += self.style.control_padding.y * 2.0;
        Vec2::new(
            width.max(self.style.min_size.x),
            height.max(self.style.min_size.y),
        )
    }

    fn update_hovered(&mut self, pointer: Vec2) {
        let hovered = self
            .segment_bounds
            .iter()
            .enumerate()
            .find_map(|(index, rect)| rect_contains(*rect, pointer).then_some(index));
        if self.hovered != hovered {
            self.hovered = hovered;
            self.dirty = true;
        }
    }

    fn selection_indicator_bounds(&self) -> Option<Rect> {
        if self.selected.is_none() || self.segment_bounds.is_empty() {
            return None;
        }

        let last = self.segment_bounds.len() - 1;
        let position = self.selection_motion.value().clamp(0.0, last as f32);
        let lower = (position.floor() as usize).min(last);
        let upper = (lower + 1).min(last);
        let amount = position - lower as f32;
        let from = self.segment_bounds[lower];
        let to = self.segment_bounds[upper];
        Some(Rect::from_min_max(
            lerp_vec2(from.min, to.min, amount),
            lerp_vec2(from.max, to.max, amount),
        ))
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        let interaction_changed = self.interaction_motion.update(
            self.enabled && self.hovered.is_some(),
            self.enabled && self.pressed.is_some(),
            self.enabled && self.focus_visible,
            delta_seconds,
            theme,
        );
        let selection_changed = self.selection_motion.update(
            self.selected.unwrap_or_default() as f32,
            delta_seconds,
            theme,
        );
        if interaction_changed || selection_changed {
            self.dirty = true;
        }
    }
}

/// 控件状态变化产生的事件。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum SegmentedEvent {
    #[default]
    None,
    SelectionChanged {
        id: SegmentId,
        index: usize,
    },
}

impl Widget for SegmentedControl {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled && !self.segments.is_empty()
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::TabList,
            value: self
                .selected
                .and_then(|index| self.segments.get(index))
                .map(|segment| segment.label.clone()),
            ..WidgetSemantics::default()
        }
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = SegmentedControl::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        match event {
            SegmentedEvent::None => WidgetUpdate::default(),
            SegmentedEvent::SelectionChanged { id, index } => WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(id.as_uuid())),
                    },
                ),
            ),
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.compute_preferred()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.compute_preferred();
        let width = preferred.x.min(max_size.x.max(preferred.x));
        let height = preferred.y.min(max_size.y.max(preferred.y));
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        self.segment_bounds.clear();
        self.text_origins.clear();

        if self.segments.is_empty() {
            self.layout_dirty = false;
            return;
        }

        let track_height = (self.bounds.height() - self.style.control_padding.y * 2.0)
            .max(self.style.min_segment_size.y);
        let mut cursor = Vec2::new(
            self.bounds.min.x + self.style.control_padding.x,
            self.bounds.min.y + self.style.control_padding.y,
        );

        for segment in &self.segments {
            let desired = self.segment_size(&segment.label);
            let size = Vec2::new(desired.x, track_height);
            let rect = Rect::from_min_max(cursor, Vec2::new(cursor.x + size.x, cursor.y + size.y));
            self.segment_bounds.push(rect);
            let text_size = estimate_text_size(&segment.label, self.style.font_size);
            let text_origin = Vec2::new(
                rect.min.x + (rect.width() - text_size.x) * 0.5,
                rect.min.y + (rect.height() - text_size.y) * 0.5,
            );
            self.text_origins.push(text_origin);
            cursor.x += size.x + self.style.segment_spacing;
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.interaction_motion.focus() > 0.0 {
            let focus_extent = self.style.focus_ring_gap + self.style.focus_ring_width;
            renderer.draw_rounded_rect_aa(
                expand_rect(self.bounds, focus_extent),
                expand_radii(self.style.rounding, focus_extent),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(self.style.focus_ring_color, self.interaction_motion.focus()),
                    self.style.focus_ring_width,
                )),
            );
        }

        renderer.draw_rounded_rect_aa(
            self.bounds,
            self.style.rounding,
            Some(self.style.background),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        if self.enabled
            && let Some(selected_rect) = self.selection_indicator_bounds()
        {
            let selected = self.style.visuals.selected;
            renderer.draw_rounded_rect_aa(
                selected_rect,
                self.style.selection_rounding,
                Some(selected.fill),
                selected
                    .border
                    .map(|color| StrokeStyle::new(color, self.style.segment_border_width)),
            );
        }

        for (index, segment) in self.segments.iter().enumerate() {
            if index >= self.segment_bounds.len() {
                break;
            }

            let rect = self.segment_bounds[index];
            let text_origin = self.text_origins[index];
            let segment_enabled = self.enabled && segment.enabled;
            let base = if !segment_enabled {
                self.style.visuals.disabled
            } else if self.selected == Some(index) {
                self.style.visuals.selected
            } else {
                self.style.visuals.normal
            };
            let hover = if self.hovered == Some(index) {
                self.interaction_motion.hover()
            } else {
                0.0
            };
            let press = if self.pressed == Some(index) {
                self.interaction_motion.press()
            } else {
                0.0
            };
            let visual = if segment_enabled && self.selected == Some(index) {
                base
            } else if segment_enabled {
                SegmentVisual::lerp(
                    SegmentVisual::lerp(base, self.style.visuals.hovered, hover),
                    self.style.visuals.pressed,
                    press,
                )
            } else {
                base
            };

            if self.selected != Some(index) && visual.fill.a() > 0 {
                renderer.draw_rounded_rect_aa(
                    rect,
                    self.style.selection_rounding,
                    Some(visual.fill),
                    visual
                        .border
                        .map(|color| StrokeStyle::new(color, self.style.segment_border_width)),
                );
            }

            if index + 1 < self.segment_bounds.len() && self.style.divider_width > 0.0 {
                let divider_x = rect.max.x + self.style.segment_spacing * 0.5;
                let divider = Rect::from_min_max(
                    Vec2::new(
                        divider_x - self.style.divider_width * 0.5,
                        rect.min.y + self.style.divider_inset,
                    ),
                    Vec2::new(
                        divider_x + self.style.divider_width * 0.5,
                        rect.max.y - self.style.divider_inset,
                    ),
                );
                renderer.draw_rect(divider, Some(self.style.divider_color), None);
            }

            renderer.draw_text(
                text_origin,
                &segment.label,
                visual.text,
                self.style.font_size,
                None,
            );
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn needs_frame(&self) -> bool {
        self.interaction_motion.is_active() || self.selection_motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(SegmentedStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl SegmentedControl {
    pub fn update_interaction(&mut self, interaction: EventState) -> SegmentedEvent {
        if !self.enabled {
            if self.hovered.is_some()
                || self.pressed.is_some()
                || self.focused
                || self.focus_visible
            {
                self.hovered = None;
                self.pressed = None;
                self.focused = false;
                self.focus_visible = false;
                self.dirty = true;
            }
            return SegmentedEvent::None;
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if let Some(pointer) = interaction.pointer {
            self.update_hovered(pointer.position);
            if pointer.pressed
                && let Some(index) = self.hovered
                && self.segments.get(index).map(|s| s.enabled).unwrap_or(false)
                && self.pressed != Some(index)
            {
                self.pressed = Some(index);
                self.dirty = true;
            }

            if pointer.released {
                let mut event = SegmentedEvent::None;
                if let Some(index) = self.pressed.take() {
                    self.dirty = true;
                    if self.segments.get(index).map(|s| s.enabled).unwrap_or(false)
                        && self.hovered == Some(index)
                        && self.selected != Some(index)
                    {
                        self.selected = Some(index);
                        event = SegmentedEvent::SelectionChanged {
                            id: self.segments[index].id,
                            index,
                        };
                    }
                }
                if event != SegmentedEvent::None {
                    return event;
                }
            }
        } else {
            if self.hovered.is_some() {
                self.hovered = None;
                self.dirty = true;
            }
            if self.pressed.is_some() {
                self.pressed = None;
                self.dirty = true;
            }
        }

        SegmentedEvent::None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 单个分段在某状态下的视觉参数。
pub struct SegmentVisual {
    pub fill: Color32,
    pub text: Color32,
    pub border: Option<Color32>,
}

impl SegmentVisual {
    pub fn new(fill: Color32, text: Color32, border: Option<Color32>) -> Self {
        Self { fill, text, border }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            fill: lerp_color(from.fill, to.fill, amount),
            text: lerp_color(from.text, to.text, amount),
            border: match (from.border, to.border) {
                (Some(from), Some(to)) => Some(lerp_color(from, to, amount)),
                (from, to) => {
                    if amount < 0.5 {
                        from
                    } else {
                        to
                    }
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 所有交互状态对应的视觉配置集合。
pub struct SegmentVisualSet {
    pub normal: SegmentVisual,
    pub hovered: SegmentVisual,
    pub pressed: SegmentVisual,
    pub selected: SegmentVisual,
    pub disabled: SegmentVisual,
}

/// 分段控件的整体样式。
/// 分段控件的整体样式配置，包括圆角、间距与视觉集。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentedStyle {
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub rounding: CornerRadii,
    pub selection_rounding: CornerRadii,
    pub control_padding: Vec2,
    pub segment_padding: Vec2,
    pub segment_spacing: f32,
    pub segment_border_width: f32,
    pub divider_color: Color32,
    pub divider_width: f32,
    pub divider_inset: f32,
    pub min_segment_size: Vec2,
    pub min_size: Vec2,
    pub font_size: f32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub visuals: SegmentVisualSet,
}

impl SegmentedStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let transparent = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        let normal = SegmentVisual::new(transparent, palette.muted, None);
        let hovered = SegmentVisual::new(multiply_alpha(palette.text, 0.08), palette.text, None);
        let pressed = SegmentVisual::new(multiply_alpha(palette.accent, 0.16), palette.text, None);
        let selected = SegmentVisual::new(
            palette.elevated,
            palette.text,
            Some(multiply_alpha(palette.text, 0.10)),
        );
        let disabled = SegmentVisual::new(transparent, multiply_alpha(palette.muted, 0.55), None);

        Self {
            background: palette.field,
            border_color: Some(palette.border),
            border_width: 1.0,
            rounding: CornerRadii::same(theme.metrics.corner_radius),
            selection_rounding: CornerRadii::same((theme.metrics.corner_radius - 2.0).max(0.0)),
            control_padding: Vec2::splat(2.0),
            segment_padding: Vec2::new(10.0, 4.0),
            segment_spacing: 0.0,
            segment_border_width: 1.0,
            divider_color: multiply_alpha(palette.border, 0.65),
            divider_width: 0.0,
            divider_inset: 6.0,
            min_segment_size: Vec2::new(56.0, theme.metrics.control_height_compact),
            min_size: Vec2::new(160.0, theme.metrics.control_height),
            font_size: 14.0,
            focus_ring_color: palette.accent,
            focus_ring_width: theme.metrics.focus_ring_width,
            focus_ring_gap: theme.metrics.focus_ring_gap,
            visuals: SegmentVisualSet {
                normal,
                hovered,
                pressed,
                selected,
                disabled,
            },
        }
    }
}

impl Default for SegmentedStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn lerp_vec2(from: Vec2, to: Vec2, amount: f32) -> Vec2 {
    Vec2::new(
        from.x + (to.x - from.x) * amount,
        from.y + (to.y - from.y) * amount,
    )
}

impl SegmentedControl {
    fn apply_resolved_style(&mut self, style: SegmentedStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: SegmentedStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl SegmentedStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.rounding == other.rounding
            && self.selection_rounding == other.selection_rounding
            && self.control_padding == other.control_padding
            && self.segment_padding == other.segment_padding
            && self.segment_spacing == other.segment_spacing
            && self.segment_border_width == other.segment_border_width
            && self.divider_width == other.divider_width
            && self.divider_inset == other.divider_inset
            && self.min_segment_size == other.min_segment_size
            && self.min_size == other.min_size
            && self.font_size == other.font_size
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
    }
}

impl SegmentedControl {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{font::FontAtlas, widgets::widget::PointerState};

    #[test]
    fn selected_foreground_remains_paired_with_its_surface_during_hover() {
        let theme = Theme::light();
        let mut style = SegmentedStyle::from_theme(&theme);
        style.visuals.selected.fill = theme.palette.accent;
        style.visuals.selected.text = theme.palette.on_accent;
        let mut control = SegmentedControl::new(["A", "B"]).with_style(style);
        control.layout(Vec2::ZERO, Vec2::new(300.0, 40.0));
        let bounds = control.segment_bounds[0];
        control.update_interaction(EventState {
            pointer: Some(PointerState {
                position: (bounds.min + bounds.max) * 0.5,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });
        control.advance_motion(1.0, MotionTheme::default());
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        control.render(&mut renderer);
        assert_eq!(
            renderer.into_mesh().glyphs[0].color,
            theme.palette.on_accent
        );
    }

    #[test]
    fn segmented_control_basic_flow() {
        let mut control = SegmentedControl::new(["A", "B", "C"]);
        let pref = control.preferred_size();
        assert!(pref.x >= control.style.min_size.x);

        control.layout(Vec2::new(0.0, 0.0), Vec2::new(400.0, 100.0));
        assert_eq!(control.segment_bounds.len(), 3);

        // Simulate pointer selecting the second segment.
        let bounds = control.segment_bounds[1];
        let pointer = EventState {
            pointer: Some(PointerState {
                position: Vec2::new(
                    (bounds.min.x + bounds.max.x) * 0.5,
                    (bounds.min.y + bounds.max.y) * 0.5,
                ),
                pressed: true,
                released: false,
            }),
            focus: false,
            focus_visible: false,
            activate: false,
            text_edit: None,
        };
        let _ = control.update_interaction(pointer);
        let released = EventState {
            pointer: Some(PointerState {
                position: Vec2::new(
                    (bounds.min.x + bounds.max.x) * 0.5,
                    (bounds.min.y + bounds.max.y) * 0.5,
                ),
                pressed: false,
                released: true,
            }),
            focus: false,
            focus_visible: false,
            activate: false,
            text_edit: None,
        };
        let event = control.update_interaction(released);
        match event {
            SegmentedEvent::SelectionChanged { index, .. } => assert_eq!(index, 1),
            other => panic!("unexpected event: {:?}", other),
        }
    }

    #[test]
    fn segmented_theme_uses_shared_track_and_animated_indicator() {
        let mut control = SegmentedControl::new(["Short", "Much longer", "Last"]);
        assert_eq!(control.style().segment_spacing, 0.0);
        assert_eq!(control.style().background, Theme::dark().palette.field);
        assert_eq!(
            control.style().visuals.selected.fill,
            Theme::dark().palette.elevated
        );

        control.layout(Vec2::ZERO, Vec2::new(500.0, 100.0));
        control.mark_clean();
        let target = control.segments[1].id;
        control.set_selected(target);
        control.advance_motion(0.08, MotionTheme::default());
        assert!(control.selection_motion.value() > 0.0);
        assert!(control.selection_motion.value() < 1.0);
        assert!(control.needs_frame());
        assert_eq!(control.invalidation(), WidgetInvalidation::Paint);

        let indicator = control.selection_indicator_bounds().unwrap();
        assert!(indicator.min.x > control.segment_bounds[0].min.x);
        assert!(indicator.min.x < control.segment_bounds[1].min.x);

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        control.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|vertex| vertex.color.a() == 0 || vertex.mode < 0.0)
        );
    }

    #[test]
    fn segmented_focus_is_visible_only_for_keyboard_modality() {
        let mut control = SegmentedControl::new(["A", "B"]);
        control.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));
        control.update_interaction(EventState {
            focus: true,
            focus_visible: false,
            ..EventState::default()
        });
        control.advance_motion(1.0, MotionTheme::default());
        assert_eq!(control.interaction_motion.focus(), 0.0);

        control.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });
        control.advance_motion(0.06, MotionTheme::default());
        assert!(control.interaction_motion.focus() > 0.0);
    }

    #[test]
    fn managed_segmented_control_follows_runtime_theme() {
        let mut managed = SegmentedControl::new(["A", "B"]);
        managed.apply_theme(&Theme::light());
        assert_eq!(managed.style().background, Theme::light().palette.field);

        let custom = SegmentedStyle {
            background: Color32::from_rgb(1, 2, 3),
            ..SegmentedStyle::default()
        };
        let mut explicit = SegmentedControl::new(["A", "B"]).with_style(custom);
        explicit.apply_theme(&Theme::light());
        assert_eq!(explicit.style().background, custom.background);
    }
}
