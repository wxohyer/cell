//! 控件与布局之间共享的矩形几何判断。

use math::{Rect, Vec2};

/// 判断 `point` 是否落在 `rect` 的闭区间内（含边界）。
#[inline]
pub(crate) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

/// 与 [`rect_contains`] 相同，但宽或高不为正的空矩形一律视为不包含任何点。
#[inline]
pub(crate) fn rect_contains_non_empty(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.0 && rect.height() > 0.0 && rect_contains(rect, point)
}

/// 弹层默认位于字段下方时，按视口决定是否翻转到字段上方，并把水平位置夹在视口内。
///
/// `min` 为弹层默认的左上角（字段下方）。当弹层底边超出视口底边、且翻到字段上方后
/// 顶边仍不低于视口顶边时翻到上方；否则保持下方（即使下方放不下也不再上移）。
/// 供 `AutoComplete` 与 `DatePicker` 共用，两者原先的判断完全一致。
#[inline]
pub(crate) fn place_popup_below_or_flip_above(
    field: Rect,
    mut min: Vec2,
    size: Vec2,
    gap: f32,
    viewport: Rect,
) -> Vec2 {
    if min.y + size.y > viewport.max.y && field.min.y - gap - size.y >= viewport.min.y {
        min.y = field.min.y - gap - size.y;
    }
    min.x = min.x.clamp(
        viewport.min.x,
        (viewport.max.x - size.x).max(viewport.min.x),
    );
    min
}
