//! 可直接挂载的虚拟化列表（`VirtualList`）与虚拟化网格（`VirtualGrid`）控件。
//!
//! 复用 [`crate::browser::virtual_viewport`] 完成 $O(1)$ / $O(\log N)$ 可见切片裁剪、滚动钳制与
//! 一维/二维键盘导航；绘制阶段仅遍历当前视口内的可见条目。

mod grid;
mod list;
#[cfg(test)]
mod tests;

pub use grid::VirtualGrid;
pub use list::VirtualList;


use eui::{
    BoundedSemanticsWidget, CursorIcon, EventContext, FocusPolicy, LayoutSupport, MeasureInput,
    PointerButton, PointerEventKind, Renderer, SemanticsBudget, SemanticsRole,
    SemanticsSnapshotError, StrokeStyle, Theme, UiActionKind, UiActionValue, UiEvent, UiEventKind,
    UiEventPhase, UiFocusEventKind, UiKey, UiSelectionKey, Widget, WidgetId, WidgetInvalidation,
    WidgetPolicy, WidgetSemantics, WidgetSurface,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::browser::virtual_viewport::{VirtualGridViewport, VirtualListViewport, VirtualRowLayout};

pub(super) fn multiply_alpha(color: Color32, factor: f32) -> Color32 {
    let [r, g, b, a] = color.to_rgba();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * factor.clamp(0.0, 1.0)).round() as u8)
}

use crate::support::rect_contains as contains;

/// 虚拟列表/网格共享的条目描述（保持稳定 `key`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualItem {
    pub key: String,
    pub label: String,
    pub secondary: Option<String>,
    pub enabled: bool,
}

impl VirtualItem {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            secondary: None,
            enabled: true,
        }
    }

    pub fn with_secondary(mut self, secondary: impl Into<String>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// `VirtualList` 与 `VirtualGrid` 共享的主题化视觉样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualWidgetStyle {
    pub background: Color32,
    pub border: Color32,
    pub row_hover: Color32,
    pub row_selected: Color32,
    pub accent: Color32,
    pub text: Color32,
    pub secondary_text: Color32,
    pub disabled_text: Color32,
    pub scrollbar_thumb: Color32,
    pub border_width: f32,
    pub corner_radius: f32,
    pub row_height: f32,
    pub row_gap: f32,
    pub cell_size: Vec2,
    pub cell_gap: Vec2,
    pub padding: Vec2,
    pub font_size: f32,
    pub secondary_font_size: f32,
}

impl VirtualWidgetStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.field,
            border: p.border,
            row_hover: multiply_alpha(p.accent, 0.08),
            row_selected: multiply_alpha(p.accent, 0.16),
            accent: p.accent,
            text: p.text,
            secondary_text: p.muted,
            disabled_text: multiply_alpha(p.muted, 0.55),
            scrollbar_thumb: multiply_alpha(p.muted, 0.45),
            border_width: 1.0,
            corner_radius: m.corner_radius,
            row_height: m.control_height,
            row_gap: 2.0,
            cell_size: Vec2::new(112.0, 76.0),
            cell_gap: Vec2::new(8.0, 8.0),
            padding: Vec2::new(6.0, 6.0),
            font_size: 13.0,
            secondary_font_size: 11.0,
        }
    }
}

impl Default for VirtualWidgetStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

pub(super) fn draw_scrollbar(
    renderer: &mut Renderer,
    bounds: Rect,
    scroll_offset: f32,
    max_scroll: f32,
    thumb_color: Color32,
) {
    if max_scroll <= 0.0 || bounds.height() <= 16.0 {
        return;
    }
    let track_h = bounds.height() - 4.0;
    let ratio = (bounds.height() / (bounds.height() + max_scroll)).clamp(0.08, 1.0);
    let thumb_h = (track_h * ratio).max(16.0).min(track_h);
    let progress = (scroll_offset / max_scroll).clamp(0.0, 1.0);
    let top = bounds.min.y + 2.0 + (track_h - thumb_h) * progress;
    let rect = Rect::from_min_max(
        Vec2::new(bounds.max.x - 6.0, top),
        Vec2::new(bounds.max.x - 2.0, top + thumb_h),
    );
    renderer.draw_rounded_rect(rect, CornerRadii::same(2.0), Some(thumb_color), None);
}

pub(super) fn selection_value(items: &[VirtualItem], index: usize) -> UiActionValue {
    UiActionValue::Selection {
        index,
        key: items
            .get(index)
            .map(|item| UiSelectionKey::Text(item.key.clone())),
    }
}

pub(super) fn next_enabled(items: &[VirtualItem], start: usize, forward: bool) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let start = start.min(items.len() - 1);
    if forward {
        (start..items.len()).find(|&i| items[i].enabled)
    } else {
        (0..=start).rev().find(|&i| items[i].enabled)
    }
}

