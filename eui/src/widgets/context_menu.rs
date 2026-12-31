//! 右键或快捷操作使用的上下文菜单。

use crate::IconRequestCollector;
use crate::geometry::rect_contains;
use crate::widgets::widget::WidgetExt;
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    EventContext, PointerButton, PointerEventKind, UiAction, UiActionKind, UiActionValue, UiEvent,
    UiEventKind, UiEventPhase, UiKey, UiSelectionKey,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    Shadow,
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

#[path = "context_menu/model.rs"]
mod model;
pub use model::{ContextMenuItemsError, MenuItem, MenuItemId, MenuItemKind};
use model::{find_item_mut, validate_items};
#[path = "context_menu/style_patch.rs"]
mod style_patch;
pub use style_patch::{ContextMenuStyleError, ContextMenuStylePatch};

mod methods;
mod widget_impl;
use widget_impl::menu_icon_bounds;
#[cfg(test)]
mod tests;

/// 保留右键菜单及级联子面板的高亮、展开与命中状态，按条目稳定身份报告选择。
#[derive(Clone, Debug)]
pub struct ContextMenu {
    id: WidgetId,
    items: Vec<MenuItem>,
    style: ContextMenuStyle,
    style_base: ContextMenuStyle,
    style_patch: ContextMenuStylePatch,
    style_mut_pending: bool,
    anchor: Option<Vec2>,
    bounds: Rect,
    item_bounds: Vec<Rect>,
    visible: bool,
    global_overlay: bool,
    capture_keyboard: bool,
    highlighted: Option<usize>,
    submenu: Option<(usize, Box<ContextMenu>)>,
    viewport: Option<Rect>,
    trigger_bounds: Option<Rect>,
    trigger_dismissed: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
    semantic_epoch: Uuid,
    pointer_armed: bool,
    scroll_offset: f32,
    last_items_error: Option<ContextMenuItemsError>,
    hover_pending: Option<(usize, f32)>,
    grace_pending: Option<(Option<usize>, f32)>,
    last_pointer: Option<Vec2>,
    last_selected: Option<MenuItemId>,
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self::themed()
    }
}

/// 右键菜单的外观配置，包括配色、尺寸与间距等参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextMenuStyle {
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub highlight_color: Color32,
    pub font_size: f32,
    pub item_height: f32,
    pub item_spacing: f32,
    pub outer_padding: Vec2,
    pub item_padding: Vec2,
    pub min_width: f32,
    pub max_width: f32,
    pub corner_radius: f32,
    pub shadow: Option<Shadow>,
    pub hover_delay: f32,
    pub submenu_grace: f32,
    pub separator_height: f32,
    pub group_height: f32,
}

impl ContextMenuStyle {
    /// 从主题解析右键菜单的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            background: palette.elevated,
            border_color: Some(palette.border),
            border_width: 1.0,
            text_color: palette.text,
            disabled_text_color: palette.muted,
            highlight_color: palette.surface,
            font_size: theme.typography.text.font_size,
            item_height: theme.metrics.control_height_compact,
            item_spacing: 2.0,
            outer_padding: Vec2::new(6.0, 6.0),
            item_padding: Vec2::new(10.0, 4.0),
            min_width: 160.0,
            max_width: 420.,
            corner_radius: theme.metrics.overlay_corner_radius,
            shadow: Some(theme.shadow(crate::ShadowLevel::Popup)),
            hover_delay: 0.15,
            submenu_grace: 0.3,
            separator_height: 9.,
            group_height: 26.,
        }
    }
}

impl Default for ContextMenuStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 菜单交互产生的事件，包含高亮、选中与关闭信息。
#[derive(Clone, Debug, Default)]
pub struct ContextMenuEvent {
    pub highlighted: Option<MenuItemId>,
    pub selected: Option<MenuItemId>,
    pub dismissed: bool,
}

impl ContextMenuStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.font_size == other.font_size
            && self.item_height == other.item_height
            && self.item_spacing == other.item_spacing
            && self.outer_padding == other.outer_padding
            && self.item_padding == other.item_padding
            && self.min_width == other.min_width
            && self.max_width == other.max_width
            && self.separator_height == other.separator_height
            && self.group_height == other.group_height
    }
}

#[cfg(test)]
#[path = "context_menu_cascade_tests.rs"]
mod cascade_tests;

fn extent(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0., 1_000_000.)
    } else {
        0.
    }
}
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Vec2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y));
    (max.x > min.x && max.y > min.y).then(|| Rect::from_min_max(min, max))
}

fn valid_viewport(viewport: Rect) -> bool {
    viewport.min.x.is_finite()
        && viewport.min.y.is_finite()
        && viewport.max.x.is_finite()
        && viewport.max.y.is_finite()
        && viewport.width() > 0.
        && viewport.height() > 0.
}

fn same_item_metrics(a: &[MenuItem], b: &[MenuItem]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.id == b.id
                && a.label == b.label
                && a.icon == b.icon
                && a.shortcut == b.shortcut
                && std::mem::discriminant(&a.kind) == std::mem::discriminant(&b.kind)
                && same_item_metrics(&a.children, &b.children)
        })
}

const COLUMN_GAP: f32 = 12.0;

fn column_ranges(items: &[MenuItem]) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for (i, item) in items.iter().enumerate() {
        if matches!(item.kind, MenuItemKind::ColumnBreak) {
            ranges.push(start..i);
            start = i + 1;
        }
    }
    ranges.push(start..items.len());
    ranges
}

fn point_in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    fn cross(p: Vec2, a: Vec2, b: Vec2) -> f32 {
        (p.x - b.x) * (a.y - b.y) - (a.x - b.x) * (p.y - b.y)
    }
    let d1 = cross(p, a, b);
    let d2 = cross(p, b, c);
    let d3 = cross(p, c, a);
    let has_negative = d1 < 0. || d2 < 0. || d3 < 0.;
    let has_positive = d1 > 0. || d2 > 0. || d3 > 0.;
    !(has_negative && has_positive)
}
