//! 蓝图画布的弹性边界、橡皮筋阻尼、临界阻尼回弹、整画布拉伸与平滑聚焦数学。

pub(super) use editor_ui_shared::canvas_overscroll::{
    BOUNCE_STOP_EPSILON, BOUNCE_STOP_VELOCITY, CanvasStretchTransform, FOCUS_SPRING_OMEGA,
    apply_rubber_band_pan_delta, pan_overscroll, step_critically_damped_axis,
    step_critically_damped_axis_with_thresholds, step_pan_bounce_back,
    step_pan_inertia_with_overscroll,
};
use math::{Rect, Vec2};

pub(super) const ZOOM_STOP_EPSILON: f32 = 0.001;
/// 仅调整滚动平移，直接拖动画布仍跟随指针。
pub(super) const SCROLL_PAN_GAIN: f32 = 0.65;

/// 降低松手惯性，限制合并输入帧产生的峰值，保留斜向运动方向。
pub(super) fn push_pan_inertia(inertia: &mut math::PanInertia, applied: Vec2) {
    let impulse = applied * 0.2;
    let limited = impulse * (8.0 / impulse.length().max(8.0));
    inertia.push(limited, 1. / 60.);
}

const NODE_VISIBLE_MIN_PX: f32 = 16.0;
pub(super) const FOCUS_PULSE_DURATION: f32 = 0.65;

/// 计算蓝图平移的安全边界 `[min_pan, max_pan]`，小图留在视口内，大图可在两端之间浏览。
///
/// `base_rel` 为 `pan == Vec2::ZERO` 时画布原点相对 `bounds.min` 的偏移（即 `fitted_origin * zoom`）。
pub(super) fn canvas_pan_bounds(
    bounds: Rect,
    content_doc: Rect,
    base_rel: Vec2,
    scale: f32,
) -> Option<(Vec2, Vec2)> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let size = bounds.size();
    if !size.x.is_finite() || !size.y.is_finite() || size.x <= 0.0 || size.y <= 0.0 {
        return None;
    }
    if ![
        content_doc.min.x,
        content_doc.min.y,
        content_doc.max.x,
        content_doc.max.y,
        base_rel.x,
        base_rel.y,
    ]
    .iter()
    .all(|v| v.is_finite())
    {
        return None;
    }
    let axis_bounds = |extent: f32, base: f32, start: f32, end: f32| {
        let inset = 32.0_f32.min(extent * 0.1);
        let near = inset - base - start * scale;
        let far = extent - inset - base - end * scale;
        (near.min(far), near.max(far))
    };
    let (min_x, max_x) = axis_bounds(size.x, base_rel.x, content_doc.min.x, content_doc.max.x);
    let (min_y, max_y) = axis_bounds(size.y, base_rel.y, content_doc.min.y, content_doc.max.y);
    Some((Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
}

pub(super) fn step_pan_to_target(
    pan: &mut Vec2,
    velocity: &mut Vec2,
    target: Vec2,
    dt: f32,
) -> (bool, bool) {
    if !dt.is_finite() || dt <= 0.0 {
        let settled = (*pan - target).length() <= BOUNCE_STOP_EPSILON
            && velocity.length() <= BOUNCE_STOP_VELOCITY;
        return (false, settled);
    }
    let dt = dt.min(0.05);
    let moved_x = step_critically_damped_axis(
        &mut pan.x,
        &mut velocity.x,
        target.x,
        FOCUS_SPRING_OMEGA,
        dt,
    );
    let moved_y = step_critically_damped_axis(
        &mut pan.y,
        &mut velocity.y,
        target.y,
        FOCUS_SPRING_OMEGA,
        dt,
    );
    let settled = *pan == target && *velocity == Vec2::ZERO;
    (moved_x || moved_y, settled)
}

/// 使用临界阻尼弹簧将缩放系数平滑缓动到目标值，返回 `(本帧是否变化, 是否已到位)`。
pub(super) fn step_zoom_to_target(
    zoom: &mut f32,
    velocity: &mut f32,
    target: f32,
    dt: f32,
) -> (bool, bool) {
    if !dt.is_finite() || dt <= 0.0 {
        let settled = (*zoom - target).abs() <= ZOOM_STOP_EPSILON && velocity.abs() <= 0.01;
        return (false, settled);
    }
    let dt = dt.min(0.05);
    let moved = step_critically_damped_axis_with_thresholds(
        zoom,
        velocity,
        target,
        FOCUS_SPRING_OMEGA,
        ZOOM_STOP_EPSILON,
        0.01,
        dt,
    );
    let settled = *zoom == target && *velocity == 0.0;
    (moved, settled)
}

/// 判断屏幕坐标下的节点矩形是否位于画布视口内（至少有足够可见面积）。
pub(super) fn node_visible_in_viewport(node_screen: Rect, viewport_bounds: Rect) -> bool {
    if viewport_bounds.width() <= 0.0 || viewport_bounds.height() <= 0.0 {
        return true;
    }
    let overlap_w =
        node_screen.max.x.min(viewport_bounds.max.x) - node_screen.min.x.max(viewport_bounds.min.x);
    let overlap_h =
        node_screen.max.y.min(viewport_bounds.max.y) - node_screen.min.y.max(viewport_bounds.min.y);
    let min_vis_w = NODE_VISIBLE_MIN_PX.min(node_screen.width() * 0.5).max(1.0);
    let min_vis_h = NODE_VISIBLE_MIN_PX.min(node_screen.height() * 0.5).max(1.0);
    overlap_w >= min_vis_w && overlap_h >= min_vis_h
}

/// 计算画布底部居中「回到节点 (F)」悬浮胶囊的矩形。
pub(super) fn return_to_nodes_pill_rect(bounds: Rect) -> Rect {
    let width = 132.0_f32.min((bounds.width() - 24.0).max(0.0));
    let height = 28.0_f32.min((bounds.height() - 24.0).max(0.0));
    let center_x = (bounds.min.x + bounds.max.x) * 0.5;
    let bottom = bounds.max.y - 16.0;
    Rect::from_min_max(
        Vec2::new(center_x - width * 0.5, bottom - height),
        Vec2::new(center_x + width * 0.5, bottom),
    )
}
