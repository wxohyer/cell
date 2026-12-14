//! 画布标尺与网格辅助、控件图标映射及 `AuthorView` 交互与拖拽逻辑。

use super::*;

pub(super) const CANVAS_RULER_SIZE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GuideAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AlignmentGuide {
    pub(super) axis: GuideAxis,
    pub(super) pos: f32,
    pub(super) span_start: f32,
    pub(super) span_end: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DistanceGuide {
    pub(super) start: Vec2,
    pub(super) end: Vec2,
    pub(super) distance: f32,
    pub(super) extension: Option<(Vec2, Vec2)>,
}

/// 计算选中控件 `source` 相对参考目标 `target`（父容器或悬停兄弟控件）的间距红线。
pub(super) fn compute_distance_measurements(source: Rect, target: Rect) -> Vec<DistanceGuide> {
    const EPS: f32 = 0.5;
    let mut guides = Vec::new();
    let contains_source = target.min.x <= source.min.x + EPS
        && target.max.x >= source.max.x - EPS
        && target.min.y <= source.min.y + EPS
        && target.max.y >= source.max.y - EPS;
    let scx = (source.min.x + source.max.x) * 0.5;
    let scy = (source.min.y + source.max.y) * 0.5;
    if contains_source {
        let left = source.min.x - target.min.x;
        if left > EPS {
            guides.push(DistanceGuide {
                start: Vec2::new(target.min.x, scy),
                end: Vec2::new(source.min.x, scy),
                distance: left,
                extension: None,
            });
        }
        let right = target.max.x - source.max.x;
        if right > EPS {
            guides.push(DistanceGuide {
                start: Vec2::new(source.max.x, scy),
                end: Vec2::new(target.max.x, scy),
                distance: right,
                extension: None,
            });
        }
        let top = source.min.y - target.min.y;
        if top > EPS {
            guides.push(DistanceGuide {
                start: Vec2::new(scx, target.min.y),
                end: Vec2::new(scx, source.min.y),
                distance: top,
                extension: None,
            });
        }
        let bottom = target.max.y - source.max.y;
        if bottom > EPS {
            guides.push(DistanceGuide {
                start: Vec2::new(scx, source.max.y),
                end: Vec2::new(scx, target.max.y),
                distance: bottom,
                extension: None,
            });
        }
        return guides;
    }
    // 兄弟/分离控件：水平间距
    let overlap_y_min = source.min.y.max(target.min.y);
    let overlap_y_max = source.max.y.min(target.max.y);
    let has_y_overlap = overlap_y_max >= overlap_y_min;
    let measure_y = if has_y_overlap {
        (overlap_y_min + overlap_y_max) * 0.5
    } else {
        scy
    };
    if source.max.x < target.min.x - EPS {
        let ext = (!has_y_overlap).then(|| {
            let ty = if measure_y < target.min.y {
                target.min.y
            } else {
                target.max.y
            };
            (Vec2::new(target.min.x, measure_y), Vec2::new(target.min.x, ty))
        });
        guides.push(DistanceGuide {
            start: Vec2::new(source.max.x, measure_y),
            end: Vec2::new(target.min.x, measure_y),
            distance: target.min.x - source.max.x,
            extension: ext,
        });
    } else if target.max.x < source.min.x - EPS {
        let ext = (!has_y_overlap).then(|| {
            let ty = if measure_y < target.min.y {
                target.min.y
            } else {
                target.max.y
            };
            (Vec2::new(target.max.x, measure_y), Vec2::new(target.max.x, ty))
        });
        guides.push(DistanceGuide {
            start: Vec2::new(target.max.x, measure_y),
            end: Vec2::new(source.min.x, measure_y),
            distance: source.min.x - target.max.x,
            extension: ext,
        });
    }
    // 垂直间距
    let overlap_x_min = source.min.x.max(target.min.x);
    let overlap_x_max = source.max.x.min(target.max.x);
    let has_x_overlap = overlap_x_max >= overlap_x_min;
    let measure_x = if has_x_overlap {
        (overlap_x_min + overlap_x_max) * 0.5
    } else {
        scx
    };
    if source.max.y < target.min.y - EPS {
        let ext = (!has_x_overlap).then(|| {
            let tx = if measure_x < target.min.x {
                target.min.x
            } else {
                target.max.x
            };
            (Vec2::new(measure_x, target.min.y), Vec2::new(tx, target.min.y))
        });
        guides.push(DistanceGuide {
            start: Vec2::new(measure_x, source.max.y),
            end: Vec2::new(measure_x, target.min.y),
            distance: target.min.y - source.max.y,
            extension: ext,
        });
    } else if target.max.y < source.min.y - EPS {
        let ext = (!has_x_overlap).then(|| {
            let tx = if measure_x < target.min.x {
                target.min.x
            } else {
                target.max.x
            };
            (Vec2::new(measure_x, target.max.y), Vec2::new(tx, target.max.y))
        });
        guides.push(DistanceGuide {
            start: Vec2::new(measure_x, target.max.y),
            end: Vec2::new(measure_x, source.min.y),
            distance: source.min.y - target.max.y,
            extension: ext,
        });
    }
    guides
}

pub(super) fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.min.x <= b.max.x && a.max.x >= b.min.x && a.min.y <= b.max.y && a.max.y >= b.min.y
}

pub(super) fn rect_intersection(a: Rect, b: Rect) -> Option<Rect> {
    let min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Vec2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y));
    (max.x > min.x && max.y > min.y).then(|| Rect::from_min_max(min, max))
}

pub(super) fn rect_contains(outer: Rect, inner: Rect) -> bool {
    const EPS: f32 = 0.5;
    outer.min.x <= inner.min.x + EPS
        && outer.max.x >= inner.max.x - EPS
        && outer.min.y <= inner.min.y + EPS
        && outer.max.y >= inner.max.y - EPS
}

/// 返回节点经可见裁剪 (`clip_rect`) 约束后的有效世界矩形；若被完全裁出或不可见则返回 `None`。
pub(super) fn visible_node_bounds(node: &PreviewNodeGeometry) -> Option<Rect> {
    if !node.visible {
        return None;
    }
    let bounds = node.actual_bounds;
    if node.clip_rect.width() > 0.0 && node.clip_rect.height() > 0.0 {
        rect_intersection(bounds, node.clip_rect)
    } else {
        Some(bounds)
    }
}

fn node_matches_marquee(bounds: Rect, marquee_world: Rect, contain_only: bool) -> bool {
    if contain_only {
        rect_contains(marquee_world, bounds)
    } else {
        rects_intersect(bounds, marquee_world)
    }
}

/// 计算框选命中的节点列表：
/// - 指定 `scope_parent` 时，仅命中该容器的可见直接子节点（如 Canvas 内框选子控件）。
/// - 未指定 `scope_parent` 时，自动去除父子同选冲突：
///   - 仅因背景被擦碰（未被完整包含）且已有后代被命中的祖先容器会被过滤；
///   - 若容器本身已被完整包含，则优先保留顶层容器并去重其内部后代。
pub(super) fn marquee_matching_nodes(
    document: &LayoutDocument,
    geometry: &PreviewGeometry,
    marquee_world: Rect,
    scope_parent: Option<UiNodeId>,
    contain_only: bool,
) -> Vec<UiNodeId> {
    if let Some(parent_id) = scope_parent {
        let mut hits: Vec<UiNodeId> = document
            .nodes
            .get(&parent_id)
            .map(|parent| {
                parent
                    .children
                    .iter()
                    .map(|link| link.child)
                    .filter(|id| {
                        geometry
                            .nodes
                            .get(id)
                            .and_then(visible_node_bounds)
                            .is_some_and(|vis| {
                                node_matches_marquee(vis, marquee_world, contain_only)
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        hits.sort();
        hits.dedup();
        return hits;
    }

    let mut raw_hits: Vec<(UiNodeId, Rect)> = document
        .nodes
        .keys()
        .copied()
        .filter(|&id| id != document.root)
        .filter_map(|id| {
            let vis = geometry.nodes.get(&id).and_then(visible_node_bounds)?;
            node_matches_marquee(vis, marquee_world, contain_only).then_some((id, vis))
        })
        .collect();
    if raw_hits.len() <= 1 {
        return raw_hits.into_iter().map(|(id, _)| id).collect();
    }

    let hit_set: std::collections::BTreeSet<UiNodeId> =
        raw_hits.iter().map(|(id, _)| *id).collect();
    let has_matched_descendant = |ancestor: UiNodeId| -> bool {
        hit_set.iter().any(|&candidate| {
            if candidate == ancestor {
                return false;
            }
            let mut cursor = document.parent_of(candidate);
            while let Some(p) = cursor {
                if p == ancestor {
                    return true;
                }
                cursor = document.parent_of(p);
            }
            false
        })
    };

    // 1. 过滤“仅被擦碰而未完整包含、且已有后代被命中”的背景容器。
    let mut kept: std::collections::BTreeSet<UiNodeId> = raw_hits
        .drain(..)
        .filter(|&(id, vis)| {
            !(has_matched_descendant(id) && !rect_contains(marquee_world, vis))
        })
        .map(|(id, _)| id)
        .collect();

    // 2. 若某容器仍保留（说明它已被完整包含），则去重其后代，避免父子同选破坏批量拖拽与对齐。
    let snapshot: Vec<UiNodeId> = kept.iter().copied().collect();
    for id in snapshot {
        let mut cursor = document.parent_of(id);
        while let Some(p) = cursor {
            if kept.contains(&p) {
                kept.remove(&id);
                break;
            }
            cursor = document.parent_of(p);
        }
    }

    kept.into_iter().collect()
}

pub(super) fn apply_marquee_selection(
    initial: &[UiNodeId],
    matched: &[UiNodeId],
    mode: MarqueeMode,
) -> Vec<UiNodeId> {
    let mut result: std::collections::BTreeSet<UiNodeId> = match mode {
        MarqueeMode::Replace => matched.iter().copied().collect(),
        MarqueeMode::Add => initial.iter().chain(matched.iter()).copied().collect(),
        MarqueeMode::Toggle => {
            let mut set: std::collections::BTreeSet<UiNodeId> =
                initial.iter().copied().collect();
            for &id in matched {
                if !set.remove(&id) {
                    set.insert(id);
                }
            }
            set
        }
    };
    result.retain(|_| true);
    result.into_iter().collect()
}

/// 框选拖拽靠近画布视口边缘时计算平滑自动平移增量（屏幕像素）。
pub(super) fn marquee_edge_auto_pan_delta(
    bounds: Rect,
    mode: UiAuthorMode,
    pointer_screen: Vec2,
    dt: f32,
) -> Vec2 {
    if !dt.is_finite() || dt <= 0.0 || !pointer_screen.x.is_finite() || !pointer_screen.y.is_finite() {
        return Vec2::ZERO;
    }
    let content_min = bounds.min + canvas_ruler_offset(mode);
    let content_max = bounds.max;
    if content_max.x <= content_min.x || content_max.y <= content_min.y {
        return Vec2::ZERO;
    }
    const EDGE_MARGIN: f32 = 28.0;
    const MAX_SPEED: f32 = 420.0;
    let axis = |pos: f32, min_a: f32, max_a: f32| -> f32 {
        if pos < min_a + EDGE_MARGIN {
            let t = ((min_a + EDGE_MARGIN - pos) / EDGE_MARGIN).clamp(0.0, 1.5);
            t * MAX_SPEED
        } else if pos > max_a - EDGE_MARGIN {
            let t = ((pos - (max_a - EDGE_MARGIN)) / EDGE_MARGIN).clamp(0.0, 1.5);
            -t * MAX_SPEED
        } else {
            0.0
        }
    };
    let dt = dt.min(0.05);
    Vec2::new(
        axis(pointer_screen.x, content_min.x, content_max.x) * dt,
        axis(pointer_screen.y, content_min.y, content_max.y) * dt,
    )
}

pub(super) fn snap_drag_delta(
    state: &State,
    drag: &Drag,
    raw_delta: Vec2,
    modifiers: eui::UiModifiers,
) -> (Vec2, Vec<AlignmentGuide>) {
    let mut delta = if modifiers.shift {
        if raw_delta.x.abs() >= raw_delta.y.abs() {
            Vec2::new(raw_delta.x, 0.0)
        } else {
            Vec2::new(0.0, raw_delta.y)
        }
    } else {
        raw_delta
    };
    if modifiers.alt && !drag.duplicate {
        return (delta, Vec::new());
    }

    let moved = Rect::from_min_max(drag.base.bounds.min + delta, drag.base.bounds.max + delta);
    let threshold = (5.0 / state.canvas.zoom.max(0.1)).clamp(2.0, 12.0);
    let mut guides = Vec::new();
    let mut snapped_x = false;
    let mut snapped_y = false;

    if let (Some(doc), Some(geometry)) = (
        state.document.as_ref(),
        state.preview.as_ref().and_then(|p| p.geometry()),
    ) {
        let parent_id = doc.nodes.iter().find_map(|(&pid, node)| {
            node.children
                .iter()
                .any(|c| c.child == drag.base.node)
                .then_some(pid)
        });
        let mut refs: Vec<Rect> = Vec::new();
        if let Some(pid) = parent_id {
            if let Some(parent_geo) = geometry.nodes.get(&pid).filter(|n| n.visible) {
                refs.push(parent_geo.actual_bounds);
            }
            if let Some(parent_node) = doc.nodes.get(&pid) {
                for link in &parent_node.children {
                    if !drag.duplicate
                        && (link.child == drag.base.node || drag.selection.contains(&link.child))
                    {
                        continue;
                    }
                    if let Some(sib_geo) = geometry.nodes.get(&link.child).filter(|n| n.visible) {
                        refs.push(sib_geo.actual_bounds);
                    }
                }
            }
        }

        if delta.x != 0.0 {
            let moved_xs = [
                moved.min.x,
                (moved.min.x + moved.max.x) * 0.5,
                moved.max.x,
            ];
            let mut best: Option<(f32, f32, Rect)> = None;
            for &ref_rect in &refs {
                let ref_xs = [
                    ref_rect.min.x,
                    (ref_rect.min.x + ref_rect.max.x) * 0.5,
                    ref_rect.max.x,
                ];
                for mx in moved_xs {
                    for rx in ref_xs {
                        let diff = rx - mx;
                        if diff.abs() <= threshold
                            && best.is_none_or(|(b, _, _)| diff.abs() < b.abs())
                        {
                            best = Some((diff, rx, ref_rect));
                        }
                    }
                }
            }
            if let Some((diff, pos, ref_rect)) = best {
                delta.x += diff;
                snapped_x = true;
                let new_min_y = drag.base.bounds.min.y + delta.y;
                let new_max_y = drag.base.bounds.max.y + delta.y;
                guides.push(AlignmentGuide {
                    axis: GuideAxis::Vertical,
                    pos,
                    span_start: new_min_y.min(ref_rect.min.y),
                    span_end: new_max_y.max(ref_rect.max.y),
                });
            }
        }

        if delta.y != 0.0 {
            let moved_ys = [
                moved.min.y,
                (moved.min.y + moved.max.y) * 0.5,
                moved.max.y,
            ];
            let mut best: Option<(f32, f32, Rect)> = None;
            for &ref_rect in &refs {
                let ref_ys = [
                    ref_rect.min.y,
                    (ref_rect.min.y + ref_rect.max.y) * 0.5,
                    ref_rect.max.y,
                ];
                for my in moved_ys {
                    for ry in ref_ys {
                        let diff = ry - my;
                        if diff.abs() <= threshold
                            && best.is_none_or(|(b, _, _)| diff.abs() < b.abs())
                        {
                            best = Some((diff, ry, ref_rect));
                        }
                    }
                }
            }
            if let Some((diff, pos, ref_rect)) = best {
                delta.y += diff;
                snapped_y = true;
                let new_min_x = drag.base.bounds.min.x + delta.x;
                let new_max_x = drag.base.bounds.max.x + delta.x;
                guides.push(AlignmentGuide {
                    axis: GuideAxis::Horizontal,
                    pos,
                    span_start: new_min_x.min(ref_rect.min.x),
                    span_end: new_max_x.max(ref_rect.max.x),
                });
            }
        }
    }

    if !snapped_x && delta.x != 0.0 {
        delta.x = (drag.base.bounds.min.x + delta.x).round() - drag.base.bounds.min.x;
    }
    if !snapped_y && delta.y != 0.0 {
        delta.y = (drag.base.bounds.min.y + delta.y).round() - drag.base.bounds.min.y;
    }

    (delta, guides)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl ResizeHandle {
    /// 命中顺序优先四角手柄，避免小尺寸控件边缘与角手柄重叠时误触。
    pub(super) const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
        Self::Top,
        Self::Right,
        Self::Bottom,
        Self::Left,
    ];
    pub(super) const RIGHT_BOTTOM: [Self; 3] = [Self::BottomRight, Self::Right, Self::Bottom];

    pub(super) fn for_slot(slot: StoredSlot) -> &'static [Self] {
        match slot {
            StoredSlot::Canvas { .. } => &Self::ALL,
            StoredSlot::Content {} => &[],
            StoredSlot::Anchor { .. }
            | StoredSlot::Overlay { .. }
            | StoredSlot::Linear { .. }
            | StoredSlot::Grid { .. }
            | StoredSlot::Wrap { .. }
            | StoredSlot::Dock { .. } => &Self::RIGHT_BOTTOM,
        }
    }

    pub(super) fn is_visible_for_size(self, screen_bounds: Rect) -> bool {
        if screen_bounds.width() <= 0.0 && screen_bounds.height() <= 0.0 {
            return false;
        }
        match self {
            Self::Top | Self::Bottom => screen_bounds.width() >= 22.0,
            Self::Left | Self::Right => screen_bounds.height() >= 22.0,
            Self::TopLeft | Self::TopRight | Self::BottomRight | Self::BottomLeft => true,
        }
    }

    pub(super) fn anchor_point(self, rect: Rect) -> Vec2 {
        let mid_x = (rect.min.x + rect.max.x) * 0.5;
        let mid_y = (rect.min.y + rect.max.y) * 0.5;
        match self {
            Self::TopLeft => rect.min,
            Self::Top => Vec2::new(mid_x, rect.min.y),
            Self::TopRight => Vec2::new(rect.max.x, rect.min.y),
            Self::Right => Vec2::new(rect.max.x, mid_y),
            Self::BottomRight => rect.max,
            Self::Bottom => Vec2::new(mid_x, rect.max.y),
            Self::BottomLeft => Vec2::new(rect.min.x, rect.max.y),
            Self::Left => Vec2::new(rect.min.x, mid_y),
        }
    }

    pub(super) fn screen_rect(self, screen_bounds: Rect) -> Rect {
        let center = self.anchor_point(screen_bounds);
        let half = match self {
            Self::TopLeft | Self::TopRight | Self::BottomRight | Self::BottomLeft => {
                Vec2::splat(4.0)
            }
            Self::Top | Self::Bottom => {
                let half_w = (screen_bounds.width() * 0.2).clamp(4.0, 8.0);
                Vec2::new(half_w, 3.0)
            }
            Self::Left | Self::Right => {
                let half_h = (screen_bounds.height() * 0.2).clamp(4.0, 8.0);
                Vec2::new(3.0, half_h)
            }
        };
        Rect::from_min_max(center - half, center + half)
    }

    pub(super) fn hit_rect(self, screen_bounds: Rect) -> Rect {
        let rect = self.screen_rect(screen_bounds);
        let pad = match self {
            Self::TopLeft | Self::TopRight | Self::BottomRight | Self::BottomLeft => {
                Vec2::splat(5.0)
            }
            Self::Top | Self::Bottom | Self::Left | Self::Right => Vec2::splat(4.0),
        };
        Rect::from_min_max(rect.min - pad, rect.max + pad)
    }

    pub(super) fn cursor_icon(self) -> eui::CursorIcon {
        match self {
            Self::TopLeft | Self::BottomRight => eui::CursorIcon::NwseResize,
            Self::TopRight | Self::BottomLeft => eui::CursorIcon::NeswResize,
            Self::Left | Self::Right => eui::CursorIcon::EwResize,
            Self::Top | Self::Bottom => eui::CursorIcon::NsResize,
        }
    }

    pub(super) fn apply_resize(self, slot: &mut StoredSlot, orig_bounds: Rect, delta: Vec2) {
        let orig_w = orig_bounds.width();
        let orig_h = orig_bounds.height();
        let adjust_left = matches!(self, Self::Left | Self::TopLeft | Self::BottomLeft);
        let adjust_right = matches!(self, Self::Right | Self::TopRight | Self::BottomRight);
        let adjust_top = matches!(self, Self::Top | Self::TopLeft | Self::TopRight);
        let adjust_bottom = matches!(self, Self::Bottom | Self::BottomLeft | Self::BottomRight);

        if let StoredSlot::Canvas {
            x,
            y,
            width,
            height,
            ..
        } = slot
        {
            if adjust_right {
                *width = StoredLength::Pixels((orig_w + delta.x).max(0.0));
            } else if adjust_left {
                let new_w = (orig_w - delta.x).max(0.0);
                *x += orig_w - new_w;
                *width = StoredLength::Pixels(new_w);
            }
            if adjust_bottom {
                *height = StoredLength::Pixels((orig_h + delta.y).max(0.0));
            } else if adjust_top {
                let new_h = (orig_h - delta.y).max(0.0);
                *y += orig_h - new_h;
                *height = StoredLength::Pixels(new_h);
            }
            return;
        }

        if let Some(item) = item_mut(slot) {
            if adjust_right {
                item.width = StoredLength::Pixels((orig_w + delta.x).max(0.0));
            }
            if adjust_bottom {
                item.height = StoredLength::Pixels((orig_h + delta.y).max(0.0));
            }
        }
        if let StoredSlot::Anchor { x, y, pivot, .. } = slot {
            if adjust_right {
                match x {
                    StoredAnchorAxis::Point { offset, .. } => *offset += delta.x * pivot[0],
                    StoredAnchorAxis::Stretch { end_inset, .. } => *end_inset -= delta.x,
                }
            }
            if adjust_bottom {
                match y {
                    StoredAnchorAxis::Point { offset, .. } => *offset += delta.y * pivot[1],
                    StoredAnchorAxis::Stretch { end_inset, .. } => *end_inset -= delta.y,
                }
            }
        }
    }
}

pub(super) const MIN_ARTBOARD_VISIBLE_MARGIN: f32 = 80.0;
const RUBBER_BAND_INITIAL_SCALE: f32 = 0.55;
const RUBBER_BAND_STIFFNESS: f32 = 60.0;
const RUBBER_BAND_MAX_OVERSCROLL: f32 = 180.0;
const BOUNCE_SPRING_OMEGA: f32 = 16.0;
const FOCUS_SPRING_OMEGA: f32 = 14.0;
const BOUNCE_STOP_EPSILON: f32 = 0.25;
const BOUNCE_STOP_VELOCITY: f32 = 2.0;
const NODE_VISIBLE_MIN_PX: f32 = 16.0;

pub(super) fn canvas_ruler_offset(mode: UiAuthorMode) -> Vec2 {
    match mode {
        UiAuthorMode::Design => Vec2::splat(CANVAS_RULER_SIZE),
        UiAuthorMode::Preview => Vec2::ZERO,
    }
}

pub(super) fn canvas_content_contains(bounds: Rect, point: Vec2) -> bool {
    point.x >= bounds.min.x + CANVAS_RULER_SIZE
        && point.y >= bounds.min.y + CANVAS_RULER_SIZE
        && point.x < bounds.max.x
        && point.y < bounds.max.y
}

pub(super) fn canvas_ruler_corner_contains(bounds: Rect, point: Vec2) -> bool {
    let local = point - bounds.min;
    local.x >= 0.0
        && local.y >= 0.0
        && local.x < CANVAS_RULER_SIZE
        && local.y < CANVAS_RULER_SIZE
        && point.x < bounds.max.x
        && point.y < bounds.max.y
}

/// 计算画布平移的安全边界 `[min_pan, max_pan]`，保证画板至少保留可见余量在视口内。
pub(super) fn canvas_pan_bounds(
    bounds: Rect,
    viewport: Vec2,
    zoom: f32,
    mode: UiAuthorMode,
) -> Option<(Vec2, Vec2)> {
    if !zoom.is_finite() || zoom <= 0.0 || viewport.x <= 0.0 || viewport.y <= 0.0 {
        return None;
    }
    let size = bounds.size();
    let inset = canvas_ruler_offset(mode);
    let available = size - inset;
    if available.x <= 0.0 || available.y <= 0.0 {
        return None;
    }
    let artboard = viewport * zoom;
    let axis_bounds = |avail: f32, art: f32, inset_a: f32, size_a: f32| -> (f32, f32) {
        let visible = MIN_ARTBOARD_VISIBLE_MARGIN
            .min(avail * 0.5)
            .min(art * 0.5)
            .max(1.0);
        let min_p = inset_a + visible - art;
        let max_p = size_a - visible;
        if min_p > max_p {
            let mid = (min_p + max_p) * 0.5;
            (mid, mid)
        } else {
            (min_p, max_p)
        }
    };
    let (min_x, max_x) = axis_bounds(available.x, artboard.x, inset.x, size.x);
    let (min_y, max_y) = axis_bounds(available.y, artboard.y, inset.y, size.y);
    Some((Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
}

pub(super) fn clamp_canvas_pan(
    pan: Vec2,
    bounds: Rect,
    viewport: Vec2,
    zoom: f32,
    mode: UiAuthorMode,
) -> Vec2 {
    let Some((min_pan, max_pan)) = canvas_pan_bounds(bounds, viewport, zoom, mode) else {
        return pan;
    };
    Vec2::new(pan.x.clamp(min_pan.x, max_pan.x), pan.y.clamp(min_pan.y, max_pan.y))
}

pub(super) fn canvas_pan_overscroll(
    pan: Vec2,
    bounds: Rect,
    viewport: Vec2,
    zoom: f32,
    mode: UiAuthorMode,
) -> Vec2 {
    pan - clamp_canvas_pan(pan, bounds, viewport, zoom, mode)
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
    bounds: Rect,
    viewport: Vec2,
    zoom: f32,
    mode: UiAuthorMode,
) -> Vec2 {
    let Some((min_pan, max_pan)) = canvas_pan_bounds(bounds, viewport, zoom, mode) else {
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
    dt: f32,
) -> bool {
    let x = *pos - target;
    if x.abs() <= BOUNCE_STOP_EPSILON && vel.abs() <= BOUNCE_STOP_VELOCITY {
        let snapped = *pos != target;
        *pos = target;
        *vel = 0.0;
        return snapped;
    }
    let exp = (-omega * dt).exp();
    let c = *vel + omega * x;
    let next_x = (x + c * dt) * exp;
    let next_v = (*vel - c * omega * dt) * exp;
    if next_x.abs() <= BOUNCE_STOP_EPSILON && next_v.abs() <= BOUNCE_STOP_VELOCITY {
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
    bounds: Rect,
    viewport: Vec2,
    zoom: f32,
    mode: UiAuthorMode,
    dt: f32,
) -> bool {
    if !dt.is_finite() || dt <= 0.0 {
        return false;
    }
    let target = clamp_canvas_pan(*pan, bounds, viewport, zoom, mode);
    let dt = dt.min(0.05);
    let moved_x =
        step_critically_damped_axis(&mut pan.x, &mut velocity.x, target.x, BOUNCE_SPRING_OMEGA, dt);
    let moved_y =
        step_critically_damped_axis(&mut pan.y, &mut velocity.y, target.y, BOUNCE_SPRING_OMEGA, dt);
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
    let moved_x =
        step_critically_damped_axis(&mut pan.x, &mut velocity.x, target.x, FOCUS_SPRING_OMEGA, dt);
    let moved_y =
        step_critically_damped_axis(&mut pan.y, &mut velocity.y, target.y, FOCUS_SPRING_OMEGA, dt);
    let settled = *pan == target && *velocity == Vec2::ZERO;
    (moved_x || moved_y, settled)
}

/// 判断节点在当前画布平移与缩放下是否位于可用视口区域内。
pub(super) fn node_visible_in_canvas_viewport(
    node_world: Rect,
    pan: Vec2,
    bounds: Rect,
    zoom: f32,
    mode: UiAuthorMode,
) -> bool {
    if !zoom.is_finite() || zoom <= 0.0 {
        return true;
    }
    let inset = canvas_ruler_offset(mode);
    let size = bounds.size();
    if size.x <= inset.x || size.y <= inset.y {
        return true;
    }
    let node_screen = Rect::from_min_max(pan + node_world.min * zoom, pan + node_world.max * zoom);
    let overlap_w = node_screen.max.x.min(size.x) - node_screen.min.x.max(inset.x);
    let overlap_h = node_screen.max.y.min(size.y) - node_screen.min.y.max(inset.y);
    let min_vis_w = NODE_VISIBLE_MIN_PX.min(node_screen.width() * 0.5).max(1.0);
    let min_vis_h = NODE_VISIBLE_MIN_PX.min(node_screen.height() * 0.5).max(1.0);
    overlap_w >= min_vis_w && overlap_h >= min_vis_h
}

/// 计算将节点居中到可用画布视口中心所需的目标平移值（钳制在安全边界内）。
pub(super) fn canvas_pan_target_for_node(
    node_world: Rect,
    bounds: Rect,
    viewport: Vec2,
    zoom: f32,
    mode: UiAuthorMode,
) -> Option<Vec2> {
    if !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    let inset = canvas_ruler_offset(mode);
    let size = bounds.size();
    if size.x <= inset.x || size.y <= inset.y {
        return None;
    }
    let content_center = (inset + size) * 0.5;
    let node_center = (node_world.min + node_world.max) * 0.5;
    let ideal_pan = content_center - node_center * zoom;
    Some(clamp_canvas_pan(ideal_pan, bounds, viewport, zoom, mode))
}

/// 若节点当前不在设计画布视口内，则启动平滑缓动将其移动到视口中心。
pub(super) fn focus_node_if_outside_viewport_state(s: &mut State, node: UiNodeId) -> bool {
    if s.surface != UiAuthorSurface::Layout || s.mode != UiAuthorMode::Design {
        return false;
    }
    let Some(preview_node) = s
        .preview
        .as_ref()
        .and_then(|p| p.geometry())
        .and_then(|g| g.nodes.get(&node))
        .filter(|n| n.visible)
    else {
        return false;
    };
    let node_world = preview_node.actual_bounds;
    if ![node_world.min.x, node_world.min.y, node_world.max.x, node_world.max.y]
        .iter()
        .all(|v| v.is_finite())
    {
        return false;
    }
    if node_visible_in_canvas_viewport(
        node_world,
        s.canvas.pan,
        s.canvas.bounds,
        s.canvas.zoom,
        s.mode,
    ) {
        return false;
    }
    let Some(target) = canvas_pan_target_for_node(
        node_world,
        s.canvas.bounds,
        s.canvas.viewport,
        s.canvas.zoom,
        s.mode,
    ) else {
        return false;
    };
    if (target - s.canvas.pan).length() <= BOUNCE_STOP_EPSILON {
        return false;
    }
    s.canvas.pan_inertia.cancel();
    s.canvas.pan_dragging = false;
    s.canvas.pan_target = Some(target);
    true
}

pub(super) fn canvas_grid_step(zoom: f32) -> f32 {
    if !zoom.is_finite() || zoom <= 0.0 {
        return 1.0;
    }
    let target_world = (24.0 / zoom).min(f32::MAX / 10.0);
    let exponent = target_world.log10().floor();
    let base = 10.0_f32.powf(exponent);
    let normalized = target_world / base;
    let factor = if normalized < 1.5 {
        1.0
    } else if normalized < 3.5 {
        2.0
    } else if normalized < 7.5 {
        5.0
    } else {
        10.0
    };
    (base * factor).max(0.001)
}

pub(super) fn canvas_ruler_value(value: f32) -> String {
    if value.abs() < 0.0001 {
        return "0".into();
    }
    if value.fract().abs() < 0.0001 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

pub(super) fn format_zoom_percentage(factor: f32) -> String {
    let percentage = if factor.is_finite() {
        factor * 100.0
    } else {
        100.0
    };
    let text = format!("{percentage:.1}");
    format!("{}%", text.trim_end_matches('0').trim_end_matches('.'))
}

pub(crate) fn author_widget_icon(tag: &str) -> IconRef {
    match tag {
        "Canvas" | "CanvasPanel" => builtin::widgets::CANVAS,
        "Panel" => builtin::widgets::PANEL,
        "Frame" | "FrameContainer" => builtin::widgets::FRAME,
        "AnchorPanel" => builtin::widgets::ANCHOR_PANEL,
        "OverlayPanel" => builtin::widgets::OVERLAY_PANEL,
        "SizeBox" => builtin::widgets::SIZE_BOX,
        "Visibility" => builtin::widgets::VISIBILITY,
        "DockPanel" => builtin::widgets::DOCK_PANEL,
        "GridPanel" => builtin::widgets::GRID_PANEL,
        "UniformGridPanel" => builtin::widgets::UNIFORM_GRID_PANEL,
        "WrapBox" => builtin::widgets::WRAP_BOX,
        "ScrollView" => builtin::widgets::SCROLL_VIEW,
        "VBox" | "VerticalBox" => builtin::widgets::VBOX,
        "HBox" | "HorizontalBox" => builtin::widgets::HBOX,
        "Label" | "Text" | "Typography" | "MathFormula" => builtin::widgets::LABEL,
        "Button" => builtin::widgets::BUTTON,
        "BorderBeam" => builtin::widgets::BORDER_BEAM,
        "ColorPicker" => builtin::widgets::COLOR_PICKER,
        "ProgressBar" => builtin::widgets::PROGRESS_BAR,
        "TextInput" => builtin::widgets::TEXT_INPUT,
        "TimePicker" => builtin::widgets::CLOCK,
        "InputNumber" => builtin::widgets::INPUT_NUMBER,
        "Checkbox" => builtin::widgets::CHECKBOX,
        "Switch" => builtin::widgets::SWITCH,
        "Slider" => builtin::widgets::SLIDER,
        _ => builtin::editor::NODE,
    }
}

impl AuthorView {
    pub(super) fn hierarchy_row_icons(&self, state: &State) -> Vec<IconRef> {
        if matches!(self.kind, Kind::Palette) {
            return state
                .resources
                .palette
                .iter()
                .map(|tag| author_widget_icon(tag))
                .collect();
        }
        if !matches!(self.kind, Kind::Hierarchy) {
            return Vec::new();
        }
        let mut icons = self
            .rows(state)
            .iter()
            .map(|(_, id)| {
                id.and_then(|id| state.document.as_ref()?.nodes.get(&id))
                    .map(|node| author_widget_icon(&node.tag))
                    .unwrap_or(builtin::editor::NODE)
            })
            .collect::<Vec<_>>();
        icons.extend([
            builtin::actions::COPY,
            builtin::navigation::UP,
            builtin::navigation::CHEVRON_DOWN,
        ]);

        icons
    }

    pub(super) fn row_icon_bounds(&self, index: usize) -> Rect {
        let min = self.bounds.min + Vec2::new(12., 43. + index as f32 * 26. - self.scroll);
        Rect::from_min_max(min, min + Vec2::splat(16.))
    }

    pub(super) fn clear_preview_interaction(s: &mut State) {
        s.preview_input.focused = false;
        s.preview_input.pointer = None;
        s.preview_input.modifiers = eui::UiModifiers::default();
        let viewport = s.canvas.viewport;
        let frame = s.preview.as_mut().and_then(|preview| {
            preview
                .update(
                    viewport,
                    eui::UiInput {
                        window_focused: Some(false),
                        ..Default::default()
                    },
                )
                .ok()
        });
        if let Some(frame) = frame {
            s.collect_platform(frame);
        }
    }
    pub(super) fn activate_toolbar(s: &mut State, index: usize) {
        match index {
            0 => {
                let leaving_preview = s.mode == UiAuthorMode::Preview;
                set_view_mode(s, UiAuthorMode::Design);
                s.canvas.pan_inertia.cancel();
                s.canvas.pan_bounce_velocity = Vec2::ZERO;
                s.canvas.pan_target = None;
                s.canvas.pan_dragging = false;
                Self::clear_preview_interaction(s);
                if leaving_preview
                    && s.preview
                        .as_ref()
                        .is_some_and(LayoutPreview::has_interaction)
                    && let Some(document) = s.document.clone()
                {
                    // Runtime widget values are local to this preview session.
                    // Recreate the design tree from the latest accepted projection.
                    s.preview_input.reset_for_document();
                    mount_preview(s, &document, s.revision);
                } else if let Some(preview) = &mut s.preview {
                    preview.reset_clipboard_session();
                }
            }
            1 => {
                set_view_mode(s, UiAuthorMode::Preview);
                s.canvas.pan_inertia.cancel();
                s.canvas.pan_bounce_velocity = Vec2::ZERO;
                s.canvas.pan_target = None;
                s.canvas.pan_dragging = false;
                Self::clear_preview_interaction(s);
            }
            2 => {
                if !s.read_only
                    && !s.busy
                    && let Some(root) = s.document.as_ref().map(|d| d.root)
                {
                    let revision = s.revision;
                    s.actions.push(UiAuthorAction::Save { root, revision });
                }
            }
            3 => {
                let zoom = (s.canvas.zoom / 1.25).max(s.canvas.zoom.min(0.1));
                set_view_zoom(s, zoom);
            }
            4 => {
                let zoom = (s.canvas.zoom * 1.25).min(8.);
                set_view_zoom(s, zoom);
            }
            5 => cycle_viewport(s),
            _ => {}
        }
        s.epoch = s.epoch.wrapping_add(1);
    }
    pub(super) fn header_icons(&self) -> Vec<(IconRef, Rect)> {
        let placements = match self.kind {
            Kind::Canvas => Vec::new(),
            Kind::Hierarchy => vec![(builtin::editor::UI_HIERARCHY, 12.)],
            Kind::Palette => vec![(builtin::editor::NODE_ADD, 12.)],
        };
        placements
            .into_iter()
            .map(|(icon, x)| {
                let min = self.bounds.min + Vec2::new(x, 9.);
                (icon, Rect::from_min_max(min, min + Vec2::splat(16.)))
            })
            .collect()
    }
    pub(super) fn new(kind: Kind, state: Rc<RefCell<State>>) -> Self {
        let id = WidgetId::new_v4();
        state.borrow_mut().chrome.view_ids.push(id);
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            state: state.clone(),
            interaction: CanvasInteraction::None,
            last_primary_click: None,
            last_ruler_corner_click: None,
            palette_controls: matches!(kind, Kind::Palette)
                .then(|| UiWidgetPalette::new(state.clone())),
            transient: None,
            transient_revision: None,
            painted_epochs: (0, 0),
            local_dirty: true,
            layout_hover_point: None,
            hovered_node: None,
            hovered_resize_handle: None,
            hovered_align_op: None,
            hovered_zoom_button: None,
            space_pan_held: false,
            alt_measure_held: false,
            suppress_next_escape_parent: false,
            guides: Vec::new(),
            scroll: 0.,
            keyboard_row: 0,
            keyboard_revision: None,
            hierarchy_anchor: None,
        }
    }
    pub(super) fn reveal_row(&mut self, row: usize) {
        let top = 42. + row as f32 * 26.;
        let available = self.bounds.height().max(68.);
        if top - self.scroll < 42. {
            self.scroll = top - 42.;
        }
        if top + 26. - self.scroll > available {
            self.scroll = top + 26. - available;
        }
        self.local_dirty = true;
    }
    pub(super) fn rows(&self, s: &State) -> Vec<(String, Option<UiNodeId>)> {
        let mut rows = vec![];
        if let Some(d) = &s.document {
            fn walk(
                d: &LayoutDocument,
                id: UiNodeId,
                depth: usize,
                rows: &mut Vec<(String, Option<UiNodeId>)>,
            ) {
                if let Some(n) = d.nodes.get(&id) {
                    rows.push((
                        format!("{}{} · {}", "  ".repeat(depth), n.name, n.tag),
                        Some(id),
                    ));
                    for c in &n.children {
                        walk(d, c.child, depth + 1, rows);
                    }
                }
            }
            walk(d, d.root, 0, &mut rows);
        }
        rows
    }
    pub(super) fn point(&self, p: Vec2, s: &State) -> Vec2 {
        (p - self.bounds.min - s.canvas.pan) / s.canvas.zoom
    }

    pub(super) fn hit_selected_resize_handle(
        &self,
        state: &State,
        screen_point: Vec2,
    ) -> Option<(UiNodeId, Rect, PreviewGeneration, StoredSlot, ResizeHandle)> {
        if state.mode != UiAuthorMode::Design
            || state.read_only
            || state.busy
            || state.selected_nodes.len() != 1
            || !canvas_content_contains(self.bounds, screen_point)
        {
            return None;
        }
        let node = state.selected?;
        let slot = incoming(state)?;
        let handles = ResizeHandle::for_slot(slot);
        if handles.is_empty() {
            return None;
        }
        let preview = self
            .transient
            .as_ref()
            .filter(|_| self.transient_revision == Some(state.revision))
            .or(state.preview.as_ref())?;
        let geometry = preview.geometry()?;
        let preview_node = geometry.nodes.get(&node).filter(|n| n.visible)?;
        let screen_bounds = Rect::from_min_max(
            self.bounds.min + state.canvas.pan + preview_node.actual_bounds.min * state.canvas.zoom,
            self.bounds.min + state.canvas.pan + preview_node.actual_bounds.max * state.canvas.zoom,
        );
        let handle = handles.iter().copied().find(|handle| {
            if !handle.is_visible_for_size(screen_bounds) {
                return false;
            }
            let rect = handle.hit_rect(screen_bounds);
            screen_point.x >= rect.min.x
                && screen_point.x <= rect.max.x
                && screen_point.y >= rect.min.y
                && screen_point.y <= rect.max.y
        })?;
        Some((
            node,
            preview_node.actual_bounds,
            geometry.generation,
            slot,
            handle,
        ))
    }
    pub(super) fn is_layout_container(state: &State, node: &ui_editor::layout_document::UiLayoutNode) -> bool {
        state
            .resources
            .registry
            .descriptor_ref(&node.tag)
            .is_some_and(|descriptor| descriptor.child_policy != eui::WidgetChildPolicy::None)
    }

    pub(super) fn hit_preview<'geometry>(
        document: &LayoutDocument,
        geometry: &'geometry PreviewGeometry,
        id: UiNodeId,
        point: Vec2,
    ) -> Option<&'geometry PreviewNodeGeometry> {
        let children = &document.nodes.get(&id)?.children;
        let has_canvas_z = children
            .iter()
            .any(|link| matches!(link.slot, StoredSlot::Canvas { z_index, .. } if z_index != 0));
        if has_canvas_z {
            let mut order: Vec<(i32, usize)> = children
                .iter()
                .enumerate()
                .map(|(index, link)| {
                    let z = match link.slot {
                        StoredSlot::Canvas { z_index, .. } => z_index,
                        _ => 0,
                    };
                    (z, index)
                })
                .collect();
            order.sort_by(|a, b| b.cmp(a));
            for (_, index) in order {
                if let Some(hit) = Self::hit_preview(document, geometry, children[index].child, point)
                {
                    return Some(hit);
                }
            }
        } else {
            for child in children.iter().rev() {
                if let Some(hit) = Self::hit_preview(document, geometry, child.child, point) {
                    return Some(hit);
                }
            }
        }
        geometry
            .nodes
            .get(&id)
            .filter(|node| node.contains_visible_point(point))
    }

    pub(super) fn hovered_layout_container(
        &self,
        state: &State,
        preview: &LayoutPreview,
        geometry: &PreviewGeometry,
        point: Option<Vec2>,
    ) -> Option<UiNodeId> {
        let point = point.filter(|point| canvas_content_contains(self.bounds, *point))?;
        let document = state.document.as_ref()?;
        let hit = Self::hit_preview(document, geometry, document.root, self.point(point, state))?;
        std::iter::successors(Some(hit.node), |id| preview.parent_of(*id))
            .take_while(|id| *id != document.root)
            .find(|id| {
                document
                    .nodes
                    .get(id)
                    .is_some_and(|node| Self::is_layout_container(state, node))
                    && geometry.nodes.get(id).is_some_and(|node| node.visible)
            })
    }

    /// 返回设计模式下鼠标悬停的非根、未选中控件，用于轻量悬停轮廓与信息提示。
    pub(super) fn hovered_design_node(&self, state: &State, point: Option<Vec2>) -> Option<UiNodeId> {
        let point = point.filter(|pt| canvas_content_contains(self.bounds, *pt))?;
        let doc = state.document.as_ref()?;
        let geometry = state.preview.as_ref()?.geometry()?;
        let hit = Self::hit_preview(doc, geometry, doc.root, self.point(point, state))?;
        (hit.node != doc.root && !state.selected_nodes.contains(&hit.node)).then_some(hit.node)
    }

    pub(super) fn set_selection_nodes(
        s: &mut State,
        primary: Option<UiNodeId>,
        mut nodes: Vec<UiNodeId>,
    ) {
        nodes.sort();
        nodes.dedup();
        let primary = primary
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.first().copied());
        if s.selected != primary || s.selected_nodes != nodes {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.set_inspector_draft(&[]);
            s.inspector.structure();
        }
        s.selected = primary;
        s.selected_nodes = nodes.clone();
        s.actions
            .push(UiAuthorAction::SelectMany { primary, nodes });
    }

    /// Cmd/Ctrl + A：选中当前活动容器（若选中容器且含子项则为其直接子项，否则为当前兄弟节点或根的直接子项）。
    pub(super) fn select_all_in_active_scope(s: &mut State) -> bool {
        let Some(doc) = s.document.as_ref() else {
            return false;
        };
        let scope_parent = match s.selected {
            Some(id)
                if doc.nodes.get(&id).is_some_and(|n| {
                    Self::is_layout_container(s, n) && !n.children.is_empty()
                }) =>
            {
                id
            }
            Some(id) => doc.parent_of(id).unwrap_or(doc.root),
            None => doc.root,
        };
        let nodes: Vec<UiNodeId> = doc
            .nodes
            .get(&scope_parent)
            .map(|parent| parent.children.iter().map(|link| link.child).collect())
            .unwrap_or_default();
        if nodes.is_empty() {
            return false;
        }
        let primary = nodes.first().copied();
        Self::set_selection_nodes(s, primary, nodes);
        true
    }

    /// Cmd/Ctrl + D：原地快速复制选中控件；Canvas/Anchor 自由定位控件自动偏移 (+16, +16)。
    pub(super) fn duplicate_selected_in_canvas(s: &mut State) -> bool {
        if s.surface != UiAuthorSurface::Layout || s.read_only || s.busy {
            return false;
        }
        let Some(doc) = s.document.as_ref() else {
            return false;
        };
        let mut nodes: Vec<UiNodeId> = s
            .selected_nodes
            .iter()
            .copied()
            .filter(|&id| id != doc.root && doc.nodes.contains_key(&id))
            .collect();
        if nodes.is_empty() {
            return false;
        }
        let selected_set: std::collections::BTreeSet<UiNodeId> = nodes.iter().copied().collect();
        nodes.retain(|id| {
            let mut parent = doc.parent_of(*id);
            while let Some(p) = parent {
                if selected_set.contains(&p) {
                    return false;
                }
                parent = doc.parent_of(p);
            }
            true
        });
        if nodes.is_empty() {
            return false;
        }
        const QUICK_DUPLICATE_OFFSET: Vec2 = Vec2::new(16.0, 16.0);
        let mut has_free_slot = false;
        let mut edits = Vec::with_capacity(nodes.len());
        for &id in &nodes {
            let Some(&slot) = doc.layout(id) else {
                return false;
            };
            let next = if matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. }) {
                has_free_slot = true;
                translated_slot(slot, QUICK_DUPLICATE_OFFSET)
            } else {
                slot
            };
            edits.push((id, next));
        }
        let revision = s.revision;
        if has_free_slot && edits.iter().all(|(_, slot)| slot.to_eui().is_ok()) {
            s.actions.push(UiAuthorAction::DuplicateWithSlots {
                edits,
                revision,
                generation: None,
            });
        } else if nodes.len() == 1 {
            s.actions.push(UiAuthorAction::Clone {
                node: nodes[0],
                revision,
            });
        } else {
            s.actions
                .push(UiAuthorAction::DuplicateMany { nodes, revision });
        }
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    pub(super) fn select(s: &mut State, id: Option<UiNodeId>, modifiers: eui::UiModifiers) {
        let mut nodes = s.selected_nodes.clone();
        if let Some(id) = id {
            if modifiers.control || modifiers.command {
                if nodes.contains(&id) {
                    nodes.retain(|node| *node != id);
                } else {
                    nodes.push(id);
                }
            } else if modifiers.shift {
                if !nodes.contains(&id) {
                    nodes.push(id);
                }
            } else if !nodes.contains(&id) {
                nodes = vec![id];
            }
        } else {
            nodes.clear();
        }
        nodes.sort();
        nodes.dedup();
        let primary = id
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.first().copied());
        if s.selected != primary || s.selected_nodes != nodes {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.set_inspector_draft(&[]);
            s.inspector.structure();
        }
        s.selected = primary;
        s.selected_nodes = nodes.clone();
        s.actions
            .push(UiAuthorAction::SelectMany { primary, nodes });
    }
    pub(super) fn valid_drag(s: &State, d: &Drag) -> bool {
        d.base.matches_state(s)
            && s.selected_nodes == d.selection
            && s.document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(&d.base.node))
    }
    pub(super) fn valid_reorder_drag(s: &State, d: &LinearReorderDrag) -> bool {
        d.base.matches_state(s)
            && s.selected_nodes == [d.base.node]
            && s.document.as_ref().is_some_and(|doc| {
                doc.parent_of(d.base.node) == Some(d.parent)
                    && doc.nodes.get(&d.parent).is_some_and(|p| {
                        p.children
                            .get(d.original_index)
                            .is_some_and(|link| link.child == d.base.node)
                    })
            })
    }
    pub(super) fn linear_reorder_axis(
        s: &State,
        parent: UiNodeId,
    ) -> Option<LinearReorderAxis> {
        let parent_node = s.document.as_ref()?.nodes.get(&parent)?;
        match s
            .resources
            .registry
            .layout_descriptor(&parent_node.tag)
            .map(|d| d.child_slot)?
        {
            eui::SlotParentKind::VerticalLinear => Some(LinearReorderAxis::Vertical),
            eui::SlotParentKind::HorizontalLinear => Some(LinearReorderAxis::Horizontal),
            _ => None,
        }
    }
    pub(super) fn compute_linear_reorder_target(
        doc: &LayoutDocument,
        geometry: &PreviewGeometry,
        parent: UiNodeId,
        node: UiNodeId,
        axis: LinearReorderAxis,
        original_index: usize,
        cursor_world: Vec2,
    ) -> Option<(usize, Option<(Vec2, Vec2)>, bool)> {
        let children = &doc.nodes.get(&parent)?.children;
        if children.len() < 2 {
            return None;
        }
        let parent_rect = geometry
            .nodes
            .get(&parent)
            .filter(|n| n.visible)
            .map(|n| n.actual_bounds)
            .or_else(|| {
                let mut acc: Option<Rect> = None;
                for link in children {
                    if let Some(b) = geometry
                        .nodes
                        .get(&link.child)
                        .filter(|n| n.visible)
                        .map(|n| n.actual_bounds)
                    {
                        acc = Some(match acc {
                            Some(r) => Rect::from_min_max(
                                Vec2::new(r.min.x.min(b.min.x), r.min.y.min(b.min.y)),
                                Vec2::new(r.max.x.max(b.max.x), r.max.y.max(b.max.y)),
                            ),
                            None => b,
                        });
                    }
                }
                acc
            })?;
        const DROP_ZONE_MARGIN: f32 = 28.0;
        let drop_zone = Rect::from_min_max(
            parent_rect.min - Vec2::splat(DROP_ZONE_MARGIN),
            parent_rect.max + Vec2::splat(DROP_ZONE_MARGIN),
        );
        let in_drop_zone = cursor_world.x >= drop_zone.min.x
            && cursor_world.x <= drop_zone.max.x
            && cursor_world.y >= drop_zone.min.y
            && cursor_world.y <= drop_zone.max.y;
        if !in_drop_zone {
            return Some((original_index, None, false));
        }
        let mut visible_others: Vec<(usize, Rect)> = Vec::new();
        let mut other_idx = 0usize;
        for link in children {
            if link.child == node {
                continue;
            }
            if let Some(n) = geometry.nodes.get(&link.child).filter(|n| n.visible) {
                visible_others.push((other_idx, n.actual_bounds));
            }
            other_idx += 1;
        }
        let cursor = match axis {
            LinearReorderAxis::Vertical => cursor_world.y,
            LinearReorderAxis::Horizontal => cursor_world.x,
        };
        let main_mid = |r: Rect| match axis {
            LinearReorderAxis::Vertical => (r.min.y + r.max.y) * 0.5,
            LinearReorderAxis::Horizontal => (r.min.x + r.max.x) * 0.5,
        };
        let target_index = visible_others
            .iter()
            .find(|(_, rect)| main_mid(*rect) > cursor)
            .map(|(idx, _)| *idx)
            .unwrap_or(children.len() - 1);
        let can_drop = target_index != original_index;
        if !can_drop {
            return Some((target_index, None, false));
        }
        let before_rect = visible_others
            .iter()
            .rev()
            .find(|(idx, _)| *idx < target_index)
            .map(|(_, r)| *r);
        let after_rect = visible_others
            .iter()
            .find(|(idx, _)| *idx >= target_index)
            .map(|(_, r)| *r);
        let line_pos = match (before_rect, after_rect) {
            (Some(b), Some(a)) => match axis {
                LinearReorderAxis::Vertical => Some((b.max.y + a.min.y) * 0.5),
                LinearReorderAxis::Horizontal => Some((b.max.x + a.min.x) * 0.5),
            },
            (None, Some(a)) => match axis {
                LinearReorderAxis::Vertical => Some((a.min.y - 2.0).max(parent_rect.min.y)),
                LinearReorderAxis::Horizontal => Some((a.min.x - 2.0).max(parent_rect.min.x)),
            },
            (Some(b), None) => match axis {
                LinearReorderAxis::Vertical => Some((b.max.y + 2.0).min(parent_rect.max.y)),
                LinearReorderAxis::Horizontal => Some((b.max.x + 2.0).min(parent_rect.max.x)),
            },
            (None, None) => None,
        };
        let indicator_line = line_pos.map(|pos| match axis {
            LinearReorderAxis::Vertical => {
                let inset = if parent_rect.width() > 8.0 { 2.0 } else { 0.0 };
                (
                    Vec2::new(parent_rect.min.x + inset, pos),
                    Vec2::new(parent_rect.max.x - inset, pos),
                )
            }
            LinearReorderAxis::Horizontal => {
                let inset = if parent_rect.height() > 8.0 { 2.0 } else { 0.0 };
                (
                    Vec2::new(pos, parent_rect.min.y + inset),
                    Vec2::new(pos, parent_rect.max.y - inset),
                )
            }
        });
        Some((target_index, indicator_line, true))
    }
    pub(super) fn clear_transient(&mut self) {
        self.transient = None;
        self.transient_revision = None;
        self.guides.clear();
    }

    /// 多选（≥2 个自由定位控件）时在设计画布顶部居中显示的悬浮对齐/分布工具条布局。
    pub(super) fn distance_measure_pair(
        &self,
        s: &State,
        g: &PreviewGeometry,
    ) -> Option<(Rect, Rect)> {
        if !self.alt_measure_held
            || !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || self.interaction.drag().is_some()
            || self.interaction.reorder_drag().is_some()
            || self.interaction.pan_drag().is_some()
            || self.interaction.context_menu().is_some()
            || self.interaction.marquee().is_some_and(|m| m.active)
            || s.selected_nodes.len() != 1
        {
            return None;
        }
        let doc = s.document.as_ref()?;
        let selected = s.selected.filter(|&id| id != doc.root)?;
        let source = g.nodes.get(&selected).filter(|n| n.visible)?.actual_bounds;
        let hovered = self
            .layout_hover_point
            .filter(|pt| canvas_content_contains(self.bounds, *pt))
            .and_then(|pt| Self::hit_preview(doc, g, doc.root, self.point(pt, s)))
            .map(|n| n.node)
            .filter(|&id| id != selected);
        let target_id = hovered.or_else(|| doc.parent_of(selected))?;
        let target = g.nodes.get(&target_id).filter(|n| n.visible)?.actual_bounds;
        Some((source, target))
    }


}
