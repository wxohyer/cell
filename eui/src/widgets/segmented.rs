//! 分段选择控件，用于在少量互斥选项之间切换。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

/// 每个分段的唯一标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SegmentId(Uuid);

impl SegmentId {
    pub fn new() -> Self {
        SegmentId(Uuid::new_v4())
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
    enabled: bool,
    dirty: bool,
}

impl SegmentedControl {
    pub fn new(labels: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let segments: Vec<SegmentItem> = labels
            .into_iter()
            .map(|label| SegmentItem::new(label))
            .collect();
        let selected = if segments.is_empty() { None } else { Some(0) };
        Self {
            id: Uuid::new_v4(),
            segments,
            style: SegmentedStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            segment_bounds: Vec::new(),
            text_origins: Vec::new(),
            selected,
            hovered: None,
            pressed: None,
            enabled: true,
            dirty: true,
        }
    }

    pub fn with_style(mut self, style: SegmentedStyle) -> Self {
        self.style = style;
        self.dirty = true;
        self
    }

    pub fn set_style(&mut self, style: SegmentedStyle) {
        if self.style != style {
            self.style = style;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &SegmentedStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SegmentedStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn segments(&self) -> &[SegmentItem] {
        &self.segments
    }

    pub fn segments_mut(&mut self) -> &mut [SegmentItem] {
        self.dirty = true;
        &mut self.segments
    }

    pub fn push_segment(&mut self, segment: SegmentItem) {
        self.segments.push(segment);
        if self.selected.is_none() {
            self.selected = Some(0);
        }
        self.dirty = true;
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
        }
    }

    pub fn selected(&self) -> Option<SegmentId> {
        self.selected.map(|index| self.segments[index].id)
    }

    pub fn set_selected(&mut self, id: SegmentId) {
        if let Some(index) = self.segments.iter().position(|s| s.id == id) {
            if self.selected != Some(index) {
                self.selected = Some(index);
                self.dirty = true;
            }
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered = None;
                self.pressed = None;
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
}

/// 控件状态变化产生的事件。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SegmentedEvent {
    None,
    SelectionChanged { id: SegmentId, index: usize },
}

impl Default for SegmentedEvent {
    fn default() -> Self {
        SegmentedEvent::None
    }
}

impl Widget for SegmentedControl {
    fn id(&self) -> WidgetId {
        self.id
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
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.bounds,
            self.style.rounding,
            Some(self.style.background),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        for (index, segment) in self.segments.iter().enumerate() {
            if index >= self.segment_bounds.len() {
                break;
            }

            let rect = self.segment_bounds[index];
            let text_origin = self.text_origins[index];
            let segment_enabled = self.enabled && segment.enabled;
            let visual = if !segment_enabled {
                self.style.visuals.disabled
            } else if self.pressed == Some(index) {
                self.style.visuals.pressed
            } else if self.selected == Some(index) {
                self.style.visuals.selected
            } else if self.hovered == Some(index) {
                self.style.visuals.hovered
            } else {
                self.style.visuals.normal
            };

            if visual.fill.a() > 0 {
                let rounding = if self.segments.len() == 1 {
                    self.style.rounding
                } else if index == 0 {
                    CornerRadii::new(
                        self.style.rounding.top_left,
                        0.0,
                        0.0,
                        self.style.rounding.bottom_left,
                    )
                } else if index + 1 == self.segments.len() {
                    CornerRadii::new(
                        0.0,
                        self.style.rounding.top_right,
                        self.style.rounding.bottom_right,
                        0.0,
                    )
                } else {
                    CornerRadii::ZERO
                };
                renderer.draw_rounded_rect(
                    rect,
                    rounding,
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

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl SegmentedControl {
    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> SegmentedEvent {
        if !self.enabled {
            if self.hovered.is_some() || self.pressed.is_some() {
                self.hovered = None;
                self.pressed = None;
                self.dirty = true;
            }
            return SegmentedEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            self.update_hovered(pointer.position);
            if pointer.pressed {
                if let Some(index) = self.hovered {
                    if self.segments.get(index).map(|s| s.enabled).unwrap_or(false) {
                        if self.pressed != Some(index) {
                            self.pressed = Some(index);
                            self.dirty = true;
                        }
                    }
                }
            }

            if pointer.released {
                let mut event = SegmentedEvent::None;
                if let Some(index) = self.pressed.take() {
                    self.dirty = true;
                    if self.segments.get(index).map(|s| s.enabled).unwrap_or(false)
                        && self.hovered == Some(index)
                    {
                        if self.selected != Some(index) {
                            self.selected = Some(index);
                            event = SegmentedEvent::SelectionChanged {
                                id: self.segments[index].id,
                                index,
                            };
                        }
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
    pub visuals: SegmentVisualSet,
}

impl Default for SegmentedStyle {
    fn default() -> Self {
        let normal = SegmentVisual::new(
            Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            Color32::from_rgb(220, 224, 230),
            None,
        );
        let hovered = SegmentVisual::new(
            Color32::from_rgb(60, 80, 110),
            Color32::from_rgb(235, 240, 245),
            Some(Color32::from_rgb(90, 120, 180)),
        );
        let pressed = SegmentVisual::new(
            Color32::from_rgb(45, 65, 95),
            Color32::from_rgb(220, 230, 240),
            Some(Color32::from_rgb(70, 100, 160)),
        );
        let selected = SegmentVisual::new(
            Color32::from_rgb(40, 115, 255),
            Color32::from_rgb(240, 245, 255),
            Some(Color32::from_rgb(90, 160, 255)),
        );
        let disabled = SegmentVisual::new(
            Color32::from_rgb(35, 40, 52),
            Color32::from_rgb(130, 135, 150),
            Some(Color32::from_rgb(50, 55, 70)),
        );

        Self {
            background: Color32::from_rgb(24, 26, 33),
            border_color: Some(Color32::from_rgb(48, 52, 64)),
            border_width: 1.0,
            rounding: CornerRadii::same(6.0),
            control_padding: Vec2::new(4.0, 4.0),
            segment_padding: Vec2::new(10.0, 6.0),
            segment_spacing: 1.0,
            segment_border_width: 1.0,
            divider_color: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
            divider_width: 1.0,
            divider_inset: 6.0,
            min_segment_size: Vec2::new(56.0, 28.0),
            min_size: Vec2::new(160.0, 36.0),
            font_size: 15.0,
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

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::PointerState;

    #[test]
    fn segmented_control_basic_flow() {
        let mut control = SegmentedControl::new(["A", "B", "C"]);
        let pref = control.preferred_size();
        assert!(pref.x >= control.style.min_size.x);

        control.layout(Vec2::new(0.0, 0.0), Vec2::new(400.0, 100.0));
        assert_eq!(control.segment_bounds.len(), 3);

        // Simulate pointer selecting the second segment.
        let bounds = control.segment_bounds[1];
        let pointer = WidgetInteraction {
            pointer: Some(PointerState {
                position: Vec2::new(
                    (bounds.min.x + bounds.max.x) * 0.5,
                    (bounds.min.y + bounds.max.y) * 0.5,
                ),
                pressed: true,
                released: false,
            }),
            focus: false,
            activate: false,
            text_edit: None,
        };
        let _ = control.update_interaction(pointer);
        let released = WidgetInteraction {
            pointer: Some(PointerState {
                position: Vec2::new(
                    (bounds.min.x + bounds.max.x) * 0.5,
                    (bounds.min.y + bounds.max.y) * 0.5,
                ),
                pressed: false,
                released: true,
            }),
            focus: false,
            activate: false,
            text_edit: None,
        };
        let event = control.update_interaction(released);
        match event {
            SegmentedEvent::SelectionChanged { index, .. } => assert_eq!(index, 1),
            other => panic!("unexpected event: {:?}", other),
        }
    }
}
