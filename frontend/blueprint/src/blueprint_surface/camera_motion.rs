//! 蓝图画布的弹性边界、橡皮筋阻尼、临界阻尼回弹与平滑聚焦数学。

use math::{Rect, Vec2};

/// 蓝图包围框在画布视口内至少保留的可见余量（逻辑像素）。
pub(super) const MIN_CONTENT_VISIBLE_MARGIN: f32 = 80.0;
const RUBBER_BAND_INITIAL_SCALE: f32 = 0.55;
const RUBBER_BAND_STIFFNESS: f32 = 60.0;
const RUBBER_BAND_MAX_OVERSCROLL: f32 = 180.0;
const BOUNCE_SPRING_OMEGA: f32 = 16.0;
const FOCUS_SPRING_OMEGA: f32 = 14.0;
pub(super) const BOUNCE_STOP_EPSILON: f32 = 0.25;
pub(super) const BOUNCE_STOP_VELOCITY: f32 = 2.0;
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

pub(super) fn clamp_pan(pan: Vec2, pan_bounds: Option<(Vec2, Vec2)>) -> Vec2 {
    let Some((min_pan, max_pan)) = pan_bounds else {
        return pan;
    };
    Vec2::new(
        pan.x.clamp(min_pan.x, max_pan.x),
        pan.y.clamp(min_pan.y, max_pan.y),
    )
}

pub(super) fn pan_overscroll(pan: Vec2, pan_bounds: Option<(Vec2, Vec2)>) -> Vec2 {
    pan - clamp_pan(pan, pan_bounds)
}

fn apply_rubber_band_axis(pos: f32, delta: f32, min_p: f32, max_p: f32) -> f32 {
    if !delta.is_finite() || delta == 0.0 {
        return pos;
    }
    let raw_next = pos + delta;
    if raw_next >= min_p && raw_next <= max_p {
        return raw_next;
    }
    // 朝向安全区内部返回时保持 1:1 跟手，不施加阻尼。
    if (pos < min_p && delta > 0.0) || (pos > max_p && delta < 0.0) {
        return raw_next;
    }
    // 先用 1:1 走到边界，再对超出部分施加手机式渐进橡皮筋阻尼。
    let (boundary, current_over, extra) = if delta < 0.0 {
        if pos > min_p {
            (min_p, 0.0, raw_next - min_p)
        } else {
            (min_p, min_p - pos, delta)
        }
    } else if pos < max_p {
        (max_p, 0.0, raw_next - max_p)
    } else {
        (max_p, pos - max_p, delta)
    };
    let ratio = 1.0 + current_over / RUBBER_BAND_STIFFNESS;
    let scale = RUBBER_BAND_INITIAL_SCALE / (ratio * ratio);
    let damped = extra * scale;
    let next_over = (current_over + damped.abs()).min(RUBBER_BAND_MAX_OVERSCROLL);
    if delta < 0.0 {
        boundary - next_over
    } else {
        boundary + next_over
    }
}

/// 对平移增量施加越界橡皮筋阻尼：安全区内 1:1 移动，越界后阻力渐增并设有软上限。
pub(super) fn apply_rubber_band_pan_delta(
    pan: Vec2,
    delta: Vec2,
    pan_bounds: Option<(Vec2, Vec2)>,
) -> Vec2 {
    let Some((min_pan, max_pan)) = pan_bounds else {
        return pan + delta;
    };
    Vec2::new(
        apply_rubber_band_axis(pan.x, delta.x, min_pan.x, max_pan.x),
        apply_rubber_band_axis(pan.y, delta.y, min_pan.y, max_pan.y),
    )
}

fn step_critically_damped_axis(
    pos: &mut f32,
    vel: &mut f32,
    target: f32,
    omega: f32,
    stop_epsilon: f32,
    stop_velocity: f32,
    dt: f32,
) -> bool {
    let x = *pos - target;
    if x.abs() <= stop_epsilon && vel.abs() <= stop_velocity {
        let snapped = *pos != target;
        *pos = target;
        *vel = 0.0;
        return snapped;
    }
    let exp = (-omega * dt).exp();
    let c = *vel + omega * x;
    let next_x = (x + c * dt) * exp;
    let next_v = (*vel - c * omega * dt) * exp;
    if next_x.abs() <= stop_epsilon && next_v.abs() <= stop_velocity {
        *pos = target;
        *vel = 0.0;
    } else {
        *pos = target + next_x;
        *vel = next_v;
    }
    true
}

/// 使用临界阻尼弹簧将越界画布平滑回弹至安全边界，返回本帧是否发生位移。
pub(super) fn step_pan_bounce_back(
    pan: &mut Vec2,
    velocity: &mut Vec2,
    pan_bounds: Option<(Vec2, Vec2)>,
    dt: f32,
) -> bool {
    if !dt.is_finite() || dt <= 0.0 {
        return false;
    }
    let target = clamp_pan(*pan, pan_bounds);
    let dt = dt.min(0.05);
    let moved_x = step_critically_damped_axis(
        &mut pan.x,
        &mut velocity.x,
        target.x,
        BOUNCE_SPRING_OMEGA,
        BOUNCE_STOP_EPSILON,
        BOUNCE_STOP_VELOCITY,
        dt,
    );
    let moved_y = step_critically_damped_axis(
        &mut pan.y,
        &mut velocity.y,
        target.y,
        BOUNCE_SPRING_OMEGA,
        BOUNCE_STOP_EPSILON,
        BOUNCE_STOP_VELOCITY,
        dt,
    );
    moved_x || moved_y
}

/// 使用临界阻尼弹簧将画布平滑缓动到指定目标位置，返回 `(本帧是否位移, 是否已到位)`。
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
        BOUNCE_STOP_EPSILON,
        BOUNCE_STOP_VELOCITY,
        dt,
    );
    let moved_y = step_critically_damped_axis(
        &mut pan.y,
        &mut velocity.y,
        target.y,
        FOCUS_SPRING_OMEGA,
        BOUNCE_STOP_EPSILON,
        BOUNCE_STOP_VELOCITY,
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
    let moved = step_critically_damped_axis(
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
