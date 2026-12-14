//! 蓝图画布的弹性边界、橡皮筋阻尼、临界阻尼回弹、整画布拉伸与平滑聚焦数学。

pub(super) use editor_ui_shared::canvas_overscroll::{
    BOUNCE_STOP_EPSILON, BOUNCE_STOP_VELOCITY, CanvasStretchTransform, FOCUS_SPRING_OMEGA,
    MIN_VISIBLE_MARGIN as MIN_CONTENT_VISIBLE_MARGIN, apply_rubber_band_pan_delta, clamp_pan,
    pan_overscroll, step_critically_damped_axis, step_critically_damped_axis_with_thresholds,
    step_pan_bounce_back, step_pan_inertia_with_overscroll,
};
use math::{Rect, Vec2};

pub(super) const ZOOM_STOP_EPSILON: f32 = 0.001;
const NODE_VISIBLE_MIN_PX: f32 = 16.0;
pub(super) const FOCUS_PULSE_DURATION: f32 = 0.65;

/// 计算蓝图平移的安全边界 `[min_pan, max_pan]`，保证蓝图所有节点包围框在视口内至少保留可见余量。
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
    let art = content_doc.size() * scale;
    let axis_bounds = |size_a: f32, art_a: f32, base_a: f32, doc_min: f32, doc_max: f32| -> (f32, f32) {
        let visible = MIN_CONTENT_VISIBLE_MARGIN
            .min(size_a * 0.5)
            .min(art_a * 0.5)
            .max(1.0);
        let min_p = visible - base_a - doc_max * scale;
        let max_p = size_a - visible - base_a - doc_min * scale;
        if min_p > max_p {
            let mid = (min_p + max_p) * 0.5;
            (mid, mid)
        } else {
            (min_p, max_p)
        }
    };
    let (min_x, max_x) = axis_bounds(size.x, art.x, base_rel.x, content_doc.min.x, content_doc.max.x);
    let (min_y, max_y) = axis_bounds(size.y, art.y, base_rel.y, content_doc.min.y, content_doc.max.y);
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
    let min_vis_w = NODE_VISIBLE_MIN_PX
        .min(node_screen.width() * 0.5)
        .max(1.0);
    let min_vis_h = NODE_VISIBLE_MIN_PX
        .min(node_screen.height() * 0.5)
        .max(1.0);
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
