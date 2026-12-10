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

pub(super) fn marquee_intersecting_nodes(
    document: &LayoutDocument,
    geometry: &PreviewGeometry,
    marquee_world: Rect,
) -> Vec<UiNodeId> {
    let mut hits: Vec<UiNodeId> = document
        .nodes
        .keys()
        .copied()
        .filter(|&id| id != document.root)
        .filter(|id| {
            geometry
                .nodes
                .get(id)
                .is_some_and(|n| n.visible && rects_intersect(n.actual_bounds, marquee_world))
        })
        .collect();
    hits.sort();
    hits.dedup();
    hits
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
    if modifiers.alt {
        return (delta, Vec::new());
    }

    let moved = Rect::from_min_max(drag.bounds.min + delta, drag.bounds.max + delta);
    let threshold = (5.0 / state.zoom.max(0.1)).clamp(2.0, 12.0);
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
                .any(|c| c.child == drag.node)
                .then_some(pid)
        });
        let mut refs: Vec<Rect> = Vec::new();
        if let Some(pid) = parent_id {
            if let Some(parent_geo) = geometry.nodes.get(&pid).filter(|n| n.visible) {
                refs.push(parent_geo.actual_bounds);
            }
            if let Some(parent_node) = doc.nodes.get(&pid) {
                for link in &parent_node.children {
                    if link.child == drag.node || drag.selection.contains(&link.child) {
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
                let new_min_y = drag.bounds.min.y + delta.y;
                let new_max_y = drag.bounds.max.y + delta.y;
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
                let new_min_x = drag.bounds.min.x + delta.x;
                let new_max_x = drag.bounds.max.x + delta.x;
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
        delta.x = (drag.bounds.min.x + delta.x).round() - drag.bounds.min.x;
    }
    if !snapped_y && delta.y != 0.0 {
        delta.y = (drag.bounds.min.y + delta.y).round() - drag.bounds.min.y;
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

pub(super) fn draw_canvas_ruler_label(r: &mut Renderer, origin: Vec2, value: f32, color: Color32, width: f32) {
    let text = canvas_ruler_value(value);
    let layout = r.layout_text_with_font(&text, 9.0, Vec2::ZERO, None, eui::FontId::default());
    let size = 9.0 * (width / layout.bounds.width().max(1.0)).min(1.0);
    // 精确坐标保持单行显示，并复用固定的字形光栅 LOD。
    r.draw_text_with_raster_lod(origin, &text, color, size, None, 9.0);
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
        s.preview_focused = false;
        s.preview_pointer = None;
        s.preview_modifiers = eui::UiModifiers::default();
        let viewport = s.viewport;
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
                set_view_mode(s, UiAuthorMode::Design);
                s.pan_inertia.cancel();
                Self::clear_preview_interaction(s);
                if let Some(preview) = &mut s.preview {
                    preview.reset_clipboard_session();
                }
            }
            1 => {
                set_view_mode(s, UiAuthorMode::Preview);
                s.pan_inertia.cancel();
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
                let zoom = (s.zoom / 1.25).max(s.zoom.min(0.1));
                set_view_zoom(s, zoom);
            }
            4 => {
                let zoom = (s.zoom * 1.25).min(8.);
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
        state.borrow_mut().view_ids.push(id);
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            state: state.clone(),
            drag: None,
            reorder_drag: None,
            marquee: None,
            context_menu: None,
            inline_text_edit: None,
            last_primary_click: None,
            palette_controls: matches!(kind, Kind::Palette)
                .then(|| UiWidgetPalette::new(state.clone())),
            transient: None,
            transient_revision: None,
            painted_epochs: (0, 0),
            local_dirty: true,
            layout_hover_point: None,
            hovered_resize_handle: None,
            hovered_align_op: None,
            hovered_zoom_button: None,
            space_pan_held: false,
            pan_drag: None,
            alt_measure_held: false,
            guides: Vec::new(),
            scroll: 0.,
            keyboard_row: 0,
            keyboard_revision: None,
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
        (p - self.bounds.min - s.pan) / s.zoom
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
            self.bounds.min + state.pan + preview_node.actual_bounds.min * state.zoom,
            self.bounds.min + state.pan + preview_node.actual_bounds.max * state.zoom,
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

    pub(super) fn draw_dashed_segment(r: &mut Renderer, start: Vec2, end: Vec2, color: Color32) {
        let delta = end - start;
        let length = delta.length();
        if !length.is_finite() || length <= f32::EPSILON {
            return;
        }
        let direction = delta / length;
        let mut offset = 0.0;
        while offset < length && offset < 4096.0 {
            let dash_end = (offset + 6.0).min(length);
            r.draw_polyline_aa(
                &[start + direction * offset, start + direction * dash_end],
                StrokeStyle::new(color, 1.0),
            );
            offset += 10.0;
        }
    }
    pub(super) fn draw_dashed_rect(r: &mut Renderer, bounds: Rect, color: Color32) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        Self::draw_dashed_segment(r, bounds.min, Vec2::new(bounds.max.x, bounds.min.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.max.x, bounds.min.y), bounds.max, color);
        Self::draw_dashed_segment(r, bounds.max, Vec2::new(bounds.min.x, bounds.max.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.min.x, bounds.max.y), bounds.min, color);
    }
    pub(super) fn render_canvas_grid(&self, r: &mut Renderer, s: &State) {
        let viewport = self.bounds;
        let zoom = s.zoom;
        if !zoom.is_finite() || zoom <= 0.0 {
            return;
        }
        let step = canvas_grid_step(zoom);
        let world_min = Vec2::new(-s.pan.x / zoom, -s.pan.y / zoom);
        let world_max = Vec2::new(
            (viewport.width() - s.pan.x) / zoom,
            (viewport.height() - s.pan.y) / zoom,
        );
        let first_x = (world_min.x / step).floor() - 1.0;
        let first_y = (world_min.y / step).floor() - 1.0;
        let count_x = ((world_max.x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let count_y = ((world_max.y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let origin = viewport.min + s.pan;
        let minor = Color32::from_rgb(46, 53, 64).with_alpha(120);
        let major = Color32::from_rgb(66, 77, 93).with_alpha(170);
        let axis = Color32::from_rgb(71, 124, 169).with_alpha(190);
        r.push_clip(viewport);
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let width = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - width * 0.5, viewport.min.y),
                    Vec2::new(x + width * 0.5, viewport.max.y),
                ),
                Some(color),
                None,
            );
        }
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let height = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(viewport.min.x, y - height * 0.5),
                    Vec2::new(viewport.max.x, y + height * 0.5),
                ),
                Some(color),
                None,
            );
        }
        r.pop_clip();
    }
    pub(super) fn render_canvas_rulers(&self, r: &mut Renderer, s: &State) {
        let viewport = self.bounds;
        let zoom = s.zoom;
        if !zoom.is_finite() || zoom <= 0.0 {
            return;
        }
        let step = canvas_grid_step(zoom);
        let origin = viewport.min + s.pan;
        let top = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
        );
        let left = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
        );
        let ruler_fill = Color32::from_rgb(31, 35, 43);
        let ruler_line = Color32::from_rgb(76, 87, 103).with_alpha(180);
        let tick = Color32::from_rgb(136, 148, 166).with_alpha(190);
        let text = Color32::from_rgb(160, 171, 188);
        r.push_clip(viewport);
        r.draw_rect(top, Some(ruler_fill), None);
        r.draw_rect(left, Some(ruler_fill), None);
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x, viewport.min.y + CANVAS_RULER_SIZE - 1.0),
                Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
            ),
            Some(ruler_line),
            None,
        );
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE - 1.0, viewport.min.y),
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
            ),
            Some(ruler_line),
            None,
        );
        let world_min_x = (-s.pan.x + CANVAS_RULER_SIZE) / zoom;
        let world_max_x = (viewport.width() - s.pan.x) / zoom;
        let first_x = (world_min_x / step).floor() - 1.0;
        let count_x = ((world_max_x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            if x < viewport.min.x + CANVAS_RULER_SIZE || x > viewport.max.x {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - 0.5, top.max.y - length),
                    Vec2::new(x + 0.5, top.max.y),
                ),
                Some(tick),
                None,
            );
            if is_major && x + 3.0 < viewport.max.x {
                draw_canvas_ruler_label(
                    r,
                    Vec2::new(x + 3.0, viewport.min.y + 4.0),
                    grid_index * step,
                    text,
                    44.0,
                );
            }
        }
        let world_min_y = (-s.pan.y + CANVAS_RULER_SIZE) / zoom;
        let world_max_y = (viewport.height() - s.pan.y) / zoom;
        let first_y = (world_min_y / step).floor() - 1.0;
        let count_y = ((world_max_y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            if y < viewport.min.y + CANVAS_RULER_SIZE || y > viewport.max.y {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left.max.x - length, y - 0.5),
                    Vec2::new(left.max.x, y + 0.5),
                ),
                Some(tick),
                None,
            );
            if is_major && y + 12.0 < viewport.max.y {
                draw_canvas_ruler_label(
                    r,
                    Vec2::new(viewport.min.x + 4.0, y + 2.0),
                    grid_index * step,
                    text,
                    CANVAS_RULER_SIZE - 6.0,
                );
            }
        }
        r.pop_clip();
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
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && !s.read_only
            && !s.busy
            && s.revision == d.revision
            && s.pan == d.view_pan
            && s.canvas_bounds == d.view_bounds
            && s.zoom == d.view_zoom
            && s.canvas_size_mode == d.view_size_mode
            && s.canvas_interaction_generation == d.view_interaction_generation
            && s.selected == Some(d.node)
            && s.selected_nodes == d.selection
            && s.document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(&d.node))
            && s.preview
                .as_ref()
                .and_then(|p| p.geometry())
                .is_some_and(|g| g.generation == d.generation)
    }
    pub(super) fn valid_reorder_drag(s: &State, d: &LinearReorderDrag) -> bool {
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && !s.read_only
            && !s.busy
            && s.revision == d.revision
            && s.pan == d.view_pan
            && s.canvas_bounds == d.view_bounds
            && s.zoom == d.view_zoom
            && s.canvas_size_mode == d.view_size_mode
            && s.canvas_interaction_generation == d.view_interaction_generation
            && s.selected == Some(d.node)
            && s.selected_nodes == [d.node]
            && s.document.as_ref().is_some_and(|doc| {
                doc.parent_of(d.node) == Some(d.parent)
                    && doc.nodes.get(&d.parent).is_some_and(|p| {
                        p.children
                            .get(d.original_index)
                            .is_some_and(|link| link.child == d.node)
                    })
            })
            && s.preview
                .as_ref()
                .and_then(|p| p.geometry())
                .is_some_and(|g| g.generation == d.generation)
    }
    pub(super) fn linear_reorder_axis(
        s: &State,
        parent: UiNodeId,
    ) -> Option<LinearReorderAxis> {
        let parent_node = s.document.as_ref()?.nodes.get(&parent)?;
        match s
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
    pub(super) fn render_linear_reorder_overlay(
        &self,
        r: &mut Renderer,
        s: &State,
        p: &LayoutPreview,
        g: &PreviewGeometry,
    ) {
        let Some(drag) = self.reorder_drag.as_ref().filter(|d| d.active) else {
            return;
        };
        let viewport = self.bounds;
        let content_clip = Rect::from_min_max(
            viewport.min + canvas_ruler_offset(s.mode),
            viewport.max,
        );
        let to_screen = |pt: Vec2| viewport.min + s.pan + pt * s.zoom;
        let accent = Color32::from_rgb(86, 157, 255);
        r.push_clip(content_clip);

        // 1. 原位置遮罩与虚线占位框：可落入新位置时虚框消失，否则保留虚框占位
        let orig_screen = Rect::from_min_max(to_screen(drag.bounds.min), to_screen(drag.bounds.max));
        if !drag.can_drop {
            r.draw_rect(
                orig_screen,
                Some(Color32::from_rgb(28, 30, 35).with_alpha(235)),
                None,
            );
            Self::draw_dashed_rect(r, orig_screen, accent.with_alpha(195));
        } else {
            r.draw_rect(
                orig_screen,
                Some(Color32::from_rgb(28, 30, 35).with_alpha(180)),
                None,
            );
        }

        // 2. 跟随鼠标自由移动的控件视觉副本
        let world_delta = drag.current - drag.start;
        let floating_world = Rect::from_min_max(
            drag.bounds.min + world_delta,
            drag.bounds.max + world_delta,
        );
        let floating_screen =
            Rect::from_min_max(to_screen(floating_world.min), to_screen(floating_world.max));
        r.draw_rect(
            Rect::from_min_max(
                floating_screen.min + Vec2::new(3.0, 5.0),
                floating_screen.max + Vec2::new(3.0, 5.0),
            ),
            Some(Color32::from_rgb(0, 0, 0).with_alpha(88)),
            None,
        );
        if let Some(node_geo) = g.nodes.get(&drag.node) {
            let _ = r.render_scaled_translated_clipped(
                content_clip,
                viewport.min + s.pan + world_delta * s.zoom,
                s.zoom,
                |r| {
                    let _ = p.scene().with_widget(node_geo.widget, |w| r.render_widget(w));
                },
            );
        }
        r.draw_rect(
            floating_screen,
            None,
            Some(StrokeStyle::new(accent.with_alpha(230), 1.5)),
        );

        // 3. 处于有效新位置时绘制高亮插入指示线与位置提示胶囊
        if drag.can_drop
            && let Some((line_start, line_end)) = drag.indicator_line
        {
            let s0 = to_screen(line_start);
            let s1 = to_screen(line_end);
            r.draw_polyline_aa(&[s0, s1], StrokeStyle::new(accent, 2.5));
            let cap_half = Vec2::splat(3.0);
            r.draw_rect(
                Rect::from_min_max(s0 - cap_half, s0 + cap_half),
                Some(accent),
                None,
            );
            r.draw_rect(
                Rect::from_min_max(s1 - cap_half, s1 + cap_half),
                Some(accent),
                None,
            );
            let label = format!("#{} → #{}", drag.original_index + 1, drag.target_index + 1);
            let layout = r.layout_text_with_font(
                &label,
                11.0,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let pill_w = layout.bounds.width().max(44.0) + 12.0;
            let pill_h = 20.0;
            let mut pill_min = Vec2::new(
                (floating_screen.min.x + floating_screen.max.x - pill_w) * 0.5,
                floating_screen.max.y + 8.0,
            );
            if pill_min.y + pill_h > content_clip.max.y - 4.0 {
                pill_min.y = (floating_screen.min.y - pill_h - 8.0).max(content_clip.min.y + 4.0);
            }
            pill_min.x = pill_min.x.clamp(
                content_clip.min.x + 4.0,
                (content_clip.max.x - pill_w - 4.0).max(content_clip.min.x + 4.0),
            );
            let pill = Rect::from_min_max(pill_min, pill_min + Vec2::new(pill_w, pill_h));
            r.draw_rect(
                pill,
                Some(Color32::from_rgb(24, 29, 38).with_alpha(238)),
                Some(StrokeStyle::new(accent.with_alpha(220), 1.0)),
            );
            r.draw_text(
                pill.min + Vec2::new(6.0, 4.0),
                &label,
                Color32::from_rgb(235, 240, 248),
                11.0,
                None,
            );
        }
        r.pop_clip();
    }
    pub(super) fn clear_transient(&mut self) {
        self.transient = None;
        self.transient_revision = None;
        self.guides.clear();
    }

    /// 多选（≥2 个自由定位控件）时在设计画布顶部居中显示的悬浮对齐/分布工具条布局。
    pub(super) fn alignment_bar_layout(
        &self,
        s: &State,
    ) -> Option<(Rect, Vec<(UiAlignOp, Rect)>)> {
        if !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || s.read_only
            || s.busy
            || self.drag.is_some()
            || self.reorder_drag.is_some()
            || self.marquee.as_ref().is_some_and(|m| m.active)
        {
            return None;
        }
        let geometry = s.preview.as_ref().and_then(|p| p.geometry())?;
        let movable_count = selected_move_roots(s)
            .into_iter()
            .filter(|(id, slot)| {
                matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. })
                    && geometry.nodes.get(id).is_some_and(|n| n.visible)
            })
            .count();
        if movable_count < 2 {
            return None;
        }
        let show_distribute = movable_count >= 3;
        let btn_w = 24.0;
        let btn_h = 22.0;
        let gap = 2.0;
        let pad_x = 5.0;
        let pad_y = 3.0;
        let sep_w = 7.0;
        let mut total_w = pad_x * 2.0
            + (UiAlignOp::ALIGN_OPS.len() as f32) * btn_w
            + ((UiAlignOp::ALIGN_OPS.len() - 1) as f32) * gap
            + sep_w;
        if show_distribute {
            total_w += sep_w
                + (UiAlignOp::DISTRIBUTE_OPS.len() as f32) * btn_w
                + ((UiAlignOp::DISTRIBUTE_OPS.len() - 1) as f32) * gap;
        }
        let bar_h = btn_h + pad_y * 2.0;
        let content_min_x = self.bounds.min.x + CANVAS_RULER_SIZE;
        let content_w = (self.bounds.max.x - content_min_x).max(0.0);
        if content_w < total_w + 8.0 || self.bounds.height() < CANVAS_RULER_SIZE + bar_h + 16.0 {
            return None;
        }
        let bar_min = Vec2::new(
            (content_min_x + (content_w - total_w) * 0.5).round(),
            (self.bounds.min.y + CANVAS_RULER_SIZE + 8.0).round(),
        );
        let bar_rect = Rect::from_min_max(bar_min, bar_min + Vec2::new(total_w, bar_h));
        let mut buttons = Vec::with_capacity(if show_distribute { 8 } else { 6 });
        let mut x = bar_min.x + pad_x;
        let y = bar_min.y + pad_y;
        for (i, op) in UiAlignOp::ALIGN_OPS.iter().copied().enumerate() {
            if i == 3 {
                x += sep_w;
            } else if i > 0 {
                x += gap;
            }
            buttons.push((
                op,
                Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + btn_w, y + btn_h)),
            ));
            x += btn_w;
        }
        if show_distribute {
            x += sep_w;
            for (i, op) in UiAlignOp::DISTRIBUTE_OPS.iter().copied().enumerate() {
                if i > 0 {
                    x += gap;
                }
                buttons.push((
                    op,
                    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + btn_w, y + btn_h)),
                ));
                x += btn_w;
            }
        }
        Some((bar_rect, buttons))
    }

    pub(super) fn hit_alignment_bar(&self, s: &State, screen_point: Vec2) -> Option<UiAlignOp> {
        let (bar_rect, buttons) = self.alignment_bar_layout(s)?;
        if screen_point.x < bar_rect.min.x
            || screen_point.x > bar_rect.max.x
            || screen_point.y < bar_rect.min.y
            || screen_point.y > bar_rect.max.y
        {
            return None;
        }
        buttons.into_iter().find_map(|(op, rect)| {
            (screen_point.x >= rect.min.x
                && screen_point.x <= rect.max.x
                && screen_point.y >= rect.min.y
                && screen_point.y <= rect.max.y)
                .then_some(op)
        })
    }

    pub(super) fn render_alignment_bar(&self, r: &mut Renderer, s: &State) {
        let Some((bar_rect, buttons)) = self.alignment_bar_layout(s) else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        r.draw_rect(
            bar_rect,
            Some(Color32::from_rgb(28, 33, 42).with_alpha(238)),
            Some(StrokeStyle::new(
                Color32::from_rgb(86, 102, 126).with_alpha(190),
                1.0,
            )),
        );
        let sep_color = Color32::from_rgb(76, 88, 106).with_alpha(160);
        for &(op, rect) in &buttons {
            if matches!(op, UiAlignOp::Top | UiAlignOp::DistributeH) {
                let sep_x = rect.min.x - 4.0;
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(sep_x, bar_rect.min.y + 6.0),
                        Vec2::new(sep_x + 1.0, bar_rect.max.y - 6.0),
                    ),
                    Some(sep_color),
                    None,
                );
            }
            let hovered = self.hovered_align_op == Some(op);
            if hovered {
                r.draw_rect(
                    rect,
                    Some(Color32::from_rgb(86, 157, 255).with_alpha(64)),
                    Some(StrokeStyle::new(
                        Color32::from_rgb(86, 157, 255).with_alpha(190),
                        1.0,
                    )),
                );
            }
            let icon_color = if hovered {
                Color32::from_rgb(238, 244, 255)
            } else {
                Color32::from_rgb(190, 200, 214)
            };
            draw_align_op_glyph(r, op, rect, icon_color);
        }
        if let Some(hovered_op) = self.hovered_align_op
            && let Some((_, btn_rect)) = buttons.iter().find(|(op, _)| *op == hovered_op)
        {
            let label = hovered_op.label();
            let layout = r.layout_text_with_font(
                label,
                11.0,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let tip_w = layout.bounds.width().max(36.0) + 12.0;
            let tip_h = 20.0;
            let tip_x = ((btn_rect.min.x + btn_rect.max.x - tip_w) * 0.5).clamp(
                content_clip.min.x + 4.0,
                (content_clip.max.x - tip_w - 4.0).max(content_clip.min.x + 4.0),
            );
            let tip = Rect::from_min_max(
                Vec2::new(tip_x, bar_rect.max.y + 4.0),
                Vec2::new(tip_x + tip_w, bar_rect.max.y + 4.0 + tip_h),
            );
            r.draw_rect(
                tip,
                Some(Color32::from_rgb(24, 29, 38).with_alpha(240)),
                Some(StrokeStyle::new(
                    Color32::from_rgb(86, 157, 255).with_alpha(180),
                    1.0,
                )),
            );
            r.draw_text(
                tip.min + Vec2::new(6.0, 4.0),
                label,
                Color32::from_rgb(232, 238, 248),
                11.0,
                None,
            );
        }
        r.pop_clip();
    }

    /// 设计画布右下角的悬浮缩放控制条（- / 100% / + / 适应）。
    pub(super) fn zoom_bar_layout(
        &self,
        s: &State,
    ) -> Option<(Rect, [(ZoomBarButton, Rect); 4])> {
        if !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || s.document.is_none()
        {
            return None;
        }
        let pad_x = 5.0;
        let pad_y = 3.0;
        let btn_h = 22.0;
        let gap = 2.0;
        let sep_w = 7.0;
        let minus_w = 24.0;
        let pct_w = 50.0;
        let plus_w = 24.0;
        let fit_w = 36.0;
        let total_w = pad_x * 2.0 + minus_w + gap + pct_w + gap + plus_w + sep_w + fit_w;
        let bar_h = btn_h + pad_y * 2.0;
        let content_min_x = self.bounds.min.x + CANVAS_RULER_SIZE;
        let content_min_y = self.bounds.min.y + CANVAS_RULER_SIZE;
        if self.bounds.max.x - content_min_x < total_w + 16.0
            || self.bounds.max.y - content_min_y < bar_h + 16.0
        {
            return None;
        }
        let bar_max = Vec2::new(
            (self.bounds.max.x - 12.0).round(),
            (self.bounds.max.y - 12.0).round(),
        );
        let bar_min = bar_max - Vec2::new(total_w, bar_h);
        let bar_rect = Rect::from_min_max(bar_min, bar_max);
        let y = bar_min.y + pad_y;
        let mut x = bar_min.x + pad_x;
        let minus_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + minus_w, y + btn_h));
        x += minus_w + gap;
        let pct_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + pct_w, y + btn_h));
        x += pct_w + gap;
        let plus_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + plus_w, y + btn_h));
        x += plus_w + sep_w;
        let fit_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + fit_w, y + btn_h));
        Some((
            bar_rect,
            [
                (ZoomBarButton::ZoomOut, minus_rect),
                (ZoomBarButton::ResetZoom, pct_rect),
                (ZoomBarButton::ZoomIn, plus_rect),
                (ZoomBarButton::FitCanvas, fit_rect),
            ],
        ))
    }

    pub(super) fn zoom_bar_contains(&self, s: &State, screen_point: Vec2) -> bool {
        let Some((bar_rect, _)) = self.zoom_bar_layout(s) else {
            return false;
        };
        screen_point.x >= bar_rect.min.x
            && screen_point.x <= bar_rect.max.x
            && screen_point.y >= bar_rect.min.y
            && screen_point.y <= bar_rect.max.y
    }

    pub(super) fn hit_zoom_bar(&self, s: &State, screen_point: Vec2) -> Option<ZoomBarButton> {
        let (bar_rect, buttons) = self.zoom_bar_layout(s)?;
        if screen_point.x < bar_rect.min.x
            || screen_point.x > bar_rect.max.x
            || screen_point.y < bar_rect.min.y
            || screen_point.y > bar_rect.max.y
        {
            return None;
        }
        buttons.into_iter().find_map(|(button, rect)| {
            (screen_point.x >= rect.min.x
                && screen_point.x <= rect.max.x
                && screen_point.y >= rect.min.y
                && screen_point.y <= rect.max.y)
                .then_some(button)
        })
    }

    pub(super) fn render_zoom_bar(&self, r: &mut Renderer, s: &State) {
        let Some((bar_rect, buttons)) = self.zoom_bar_layout(s) else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        r.draw_rect(
            bar_rect,
            Some(Color32::from_rgb(28, 33, 42).with_alpha(238)),
            Some(StrokeStyle::new(
                Color32::from_rgb(86, 102, 126).with_alpha(190),
                1.0,
            )),
        );
        let sep_color = Color32::from_rgb(76, 88, 106).with_alpha(160);
        let pct_label = format_zoom_percentage(s.zoom);
        for (button, rect) in buttons {
            if button == ZoomBarButton::FitCanvas {
                let sep_x = rect.min.x - 4.0;
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(sep_x, bar_rect.min.y + 6.0),
                        Vec2::new(sep_x + 1.0, bar_rect.max.y - 6.0),
                    ),
                    Some(sep_color),
                    None,
                );
            }
            let hovered = self.hovered_zoom_button == Some(button);
            if hovered {
                r.draw_rect(
                    rect,
                    Some(Color32::from_rgb(86, 157, 255).with_alpha(64)),
                    Some(StrokeStyle::new(
                        Color32::from_rgb(86, 157, 255).with_alpha(190),
                        1.0,
                    )),
                );
            }
            let label = match button {
                ZoomBarButton::ZoomOut => "-",
                ZoomBarButton::ResetZoom => pct_label.as_str(),
                ZoomBarButton::ZoomIn => "+",
                ZoomBarButton::FitCanvas => "适应",
            };
            let font_size = match button {
                ZoomBarButton::ZoomOut | ZoomBarButton::ZoomIn => 13.0,
                ZoomBarButton::ResetZoom | ZoomBarButton::FitCanvas => 11.0,
            };
            let layout = r.layout_text_with_font(
                label,
                font_size,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let text_pos = Vec2::new(
                (rect.min.x + (rect.width() - layout.bounds.width()) * 0.5).round(),
                (rect.min.y + (rect.height() - layout.bounds.height()) * 0.5).round(),
            );
            let text_color = if hovered {
                Color32::from_rgb(238, 244, 255)
            } else {
                Color32::from_rgb(198, 208, 222)
            };
            r.draw_text(text_pos, label, text_color, font_size, None);
        }
        r.pop_clip();
    }

    /// 解析当前 Alt 间距测量模式下的（选中控件包围盒, 目标参考包围盒）。
    pub(super) fn distance_measure_pair(
        &self,
        s: &State,
        g: &PreviewGeometry,
    ) -> Option<(Rect, Rect)> {
        if !self.alt_measure_held
            || !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || self.drag.is_some()
            || self.reorder_drag.is_some()
            || self.pan_drag.is_some()
            || self.context_menu.is_some()
            || self.marquee.as_ref().is_some_and(|m| m.active)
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

    pub(super) fn render_distance_measurements(
        &self,
        r: &mut Renderer,
        s: &State,
        g: &PreviewGeometry,
    ) {
        let Some((source, target)) = self.distance_measure_pair(s, g) else {
            return;
        };
        let guides = compute_distance_measurements(source, target);
        if guides.is_empty() {
            return;
        }
        let viewport = self.bounds;
        let content_clip = Rect::from_min_max(
            viewport.min + canvas_ruler_offset(s.mode),
            viewport.max,
        );
        let to_screen = |pt: Vec2| viewport.min + s.pan + pt * s.zoom;
        let line_color = Color32::from_rgb(255, 84, 118);
        let ext_color = Color32::from_rgb(255, 84, 118).with_alpha(120);
        r.push_clip(content_clip);
        // 高亮目标参考轮廓
        let target_screen = Rect::from_min_max(to_screen(target.min), to_screen(target.max));
        Self::draw_dashed_rect(r, target_screen, line_color.with_alpha(165));
        for guide in guides {
            let s0 = to_screen(guide.start);
            let s1 = to_screen(guide.end);
            if let Some((e0, e1)) = guide.extension {
                Self::draw_dashed_segment(r, to_screen(e0), to_screen(e1), ext_color);
            }
            r.draw_polyline_aa(&[s0, s1], StrokeStyle::new(line_color, 1.0));
            // 两端垂直短刻度（T-cap）
            let horizontal = (s1.y - s0.y).abs() < (s1.x - s0.x).abs();
            let cap = if horizontal {
                Vec2::new(0.0, 3.5)
            } else {
                Vec2::new(3.5, 0.0)
            };
            r.draw_polyline_aa(&[s0 - cap, s0 + cap], StrokeStyle::new(line_color, 1.0));
            r.draw_polyline_aa(&[s1 - cap, s1 + cap], StrokeStyle::new(line_color, 1.0));
            // 中点像素距离胶囊
            let label = format!("{:.0}", guide.distance.round());
            let layout = r.layout_text_with_font(
                &label,
                10.0,
                Vec2::ZERO,
                None,
                eui::FontId::default(),
            );
            let pill_w = layout.bounds.width().max(14.0) + 8.0;
            let pill_h = 16.0;
            let mid = (s0 + s1) * 0.5;
            let pill_min = Vec2::new(
                (mid.x - pill_w * 0.5).round(),
                (mid.y - pill_h * 0.5).round(),
            );
            let pill = Rect::from_min_max(pill_min, pill_min + Vec2::new(pill_w, pill_h));
            r.draw_rect(
                pill,
                Some(Color32::from_rgb(28, 22, 30).with_alpha(236)),
                Some(StrokeStyle::new(line_color.with_alpha(220), 1.0)),
            );
            let text_pos = Vec2::new(
                (pill.min.x + (pill.width() - layout.bounds.width()) * 0.5).round(),
                (pill.min.y + (pill.height() - layout.bounds.height()) * 0.5).round(),
            );
            r.draw_text(text_pos, &label, Color32::from_rgb(255, 228, 234), 10.0, None);
        }
        r.pop_clip();
    }

    pub(super) fn open_context_menu(&mut self, s: &State, anchor: Vec2) {
        if !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
        {
            self.context_menu = None;
            return;
        }
        let doc = s.document.as_ref();
        let non_root: Vec<UiNodeId> = doc
            .map(|d| {
                s.selected_nodes
                    .iter()
                    .copied()
                    .filter(|&id| id != d.root && d.nodes.contains_key(&id))
                    .collect()
            })
            .unwrap_or_default();
        let writable = !s.read_only && !s.busy;
        let mut items = Vec::new();

        if non_root.len() == 1 {
            let node = non_root[0];
            let is_visible = doc
                .and_then(|d| d.nodes.get(&node))
                .is_some_and(|n| n.visible);
            let (can_up, can_down) = doc
                .and_then(|d| {
                    let parent = d.parent_of(node)?;
                    let siblings = &d.nodes.get(&parent)?.children;
                    let idx = siblings.iter().position(|link| link.child == node)?;
                    Some((idx > 0, idx + 1 < siblings.len()))
                })
                .unwrap_or((false, false));

            items.push(CanvasContextItem {
                label: "复制节点".into(),
                action: CanvasContextAction::Clone(node),
                enabled: writable,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: if is_visible {
                    "隐藏控件".into()
                } else {
                    "显示控件".into()
                },
                action: CanvasContextAction::ToggleVisible {
                    visible: !is_visible,
                },
                enabled: writable,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "上移一层".into(),
                action: CanvasContextAction::MoveUp(node),
                enabled: writable && can_up,
                danger: false,
                separator_before: true,
            });
            items.push(CanvasContextItem {
                label: "下移一层".into(),
                action: CanvasContextAction::MoveDown(node),
                enabled: writable && can_down,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "置于顶层".into(),
                action: CanvasContextAction::BringToFront(node),
                enabled: writable && can_down,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "置于底层".into(),
                action: CanvasContextAction::SendToBack(node),
                enabled: writable && can_up,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "删除".into(),
                action: CanvasContextAction::Delete,
                enabled: writable,
                danger: true,
                separator_before: true,
            });
        } else if non_root.len() >= 2 {
            let any_visible = doc.is_some_and(|d| {
                non_root
                    .iter()
                    .any(|id| d.nodes.get(id).is_some_and(|n| n.visible))
            });
            items.push(CanvasContextItem {
                label: if any_visible {
                    "全部隐藏".into()
                } else {
                    "全部显示".into()
                },
                action: CanvasContextAction::ToggleVisible {
                    visible: !any_visible,
                },
                enabled: writable,
                danger: false,
                separator_before: false,
            });
            let movable_count = s
                .preview
                .as_ref()
                .and_then(|p| p.geometry())
                .map(|geometry| {
                    selected_move_roots(s)
                        .into_iter()
                        .filter(|(id, slot)| {
                            matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. })
                                && geometry.nodes.get(id).is_some_and(|n| n.visible)
                        })
                        .count()
                })
                .unwrap_or(0);
            if movable_count >= 2 {
                for (i, op) in UiAlignOp::ALIGN_OPS.iter().copied().enumerate() {
                    items.push(CanvasContextItem {
                        label: op.label().into(),
                        action: CanvasContextAction::Align(op),
                        enabled: writable,
                        danger: false,
                        separator_before: i == 0,
                    });
                }
                if movable_count >= 3 {
                    for (i, op) in UiAlignOp::DISTRIBUTE_OPS.iter().copied().enumerate() {
                        items.push(CanvasContextItem {
                            label: op.label().into(),
                            action: CanvasContextAction::Align(op),
                            enabled: writable,
                            danger: false,
                            separator_before: i == 0,
                        });
                    }
                }
            }
            items.push(CanvasContextItem {
                label: format!("删除选中 ({})", non_root.len()),
                action: CanvasContextAction::Delete,
                enabled: writable,
                danger: true,
                separator_before: true,
            });
        } else {
            items.push(CanvasContextItem {
                label: "适应画布".into(),
                action: CanvasContextAction::FitCanvas,
                enabled: true,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "重置缩放 100%".into(),
                action: CanvasContextAction::ResetZoom,
                enabled: (s.zoom - 1.0).abs() > 0.001,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: if s.show_layout_bounds {
                    "隐藏布局边框".into()
                } else {
                    "显示布局边框".into()
                },
                action: CanvasContextAction::ToggleLayoutBounds,
                enabled: true,
                danger: false,
                separator_before: true,
            });
        }

        self.context_menu = Some(CanvasContextMenu {
            anchor,
            items,
            hovered_index: None,
        });
        self.local_dirty = true;
    }

    pub(super) fn context_menu_layout(&self) -> Option<(Rect, Vec<Rect>)> {
        let menu = self.context_menu.as_ref()?;
        if menu.items.is_empty() {
            return None;
        }
        let menu_w = 156.0;
        let pad_x = 4.0;
        let pad_y = 4.0;
        let row_h = 24.0;
        let sep_h = 7.0;
        let mut total_h = pad_y * 2.0;
        for (i, item) in menu.items.iter().enumerate() {
            if item.separator_before && i > 0 {
                total_h += sep_h;
            }
            total_h += row_h;
        }
        let content_min_x = self.bounds.min.x + CANVAS_RULER_SIZE + 4.0;
        let content_min_y = self.bounds.min.y + CANVAS_RULER_SIZE + 4.0;
        let max_x = (self.bounds.max.x - menu_w - 4.0).max(content_min_x);
        let max_y = (self.bounds.max.y - total_h - 4.0).max(content_min_y);
        let origin = Vec2::new(
            menu.anchor.x.clamp(content_min_x, max_x).round(),
            menu.anchor.y.clamp(content_min_y, max_y).round(),
        );
        let menu_rect = Rect::from_min_max(origin, origin + Vec2::new(menu_w, total_h));
        let mut rows = Vec::with_capacity(menu.items.len());
        let mut y = origin.y + pad_y;
        for (i, item) in menu.items.iter().enumerate() {
            if item.separator_before && i > 0 {
                y += sep_h;
            }
            rows.push(Rect::from_min_max(
                Vec2::new(origin.x + pad_x, y),
                Vec2::new(origin.x + menu_w - pad_x, y + row_h),
            ));
            y += row_h;
        }
        Some((menu_rect, rows))
    }

    pub(super) fn hit_context_menu(&self, screen_point: Vec2) -> Option<usize> {
        let (menu_rect, rows) = self.context_menu_layout()?;
        if screen_point.x < menu_rect.min.x
            || screen_point.x > menu_rect.max.x
            || screen_point.y < menu_rect.min.y
            || screen_point.y > menu_rect.max.y
        {
            return None;
        }
        rows.iter().position(|rect| {
            screen_point.x >= rect.min.x
                && screen_point.x <= rect.max.x
                && screen_point.y >= rect.min.y
                && screen_point.y <= rect.max.y
        })
    }

    pub(super) fn render_context_menu(&self, r: &mut Renderer, s: &State) {
        let Some(menu) = self.context_menu.as_ref() else {
            return;
        };
        let Some((menu_rect, rows)) = self.context_menu_layout() else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        // 阴影层
        r.draw_rect(
            Rect::from_min_max(
                menu_rect.min + Vec2::new(2.0, 4.0),
                menu_rect.max + Vec2::new(2.0, 4.0),
            ),
            Some(Color32::from_rgb(0, 0, 0).with_alpha(90)),
            None,
        );
        // 菜单面板
        r.draw_rect(
            menu_rect,
            Some(Color32::from_rgb(28, 33, 42).with_alpha(246)),
            Some(StrokeStyle::new(
                Color32::from_rgb(86, 102, 126).with_alpha(200),
                1.0,
            )),
        );
        let sep_color = Color32::from_rgb(76, 88, 106).with_alpha(150);
        for (i, (item, rect)) in menu.items.iter().zip(rows.iter()).enumerate() {
            if item.separator_before && i > 0 {
                let sep_y = rect.min.y - 4.0;
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(menu_rect.min.x + 8.0, sep_y),
                        Vec2::new(menu_rect.max.x - 8.0, sep_y + 1.0),
                    ),
                    Some(sep_color),
                    None,
                );
            }
            let hovered = menu.hovered_index == Some(i) && item.enabled;
            if hovered {
                let (fill, border) = if item.danger {
                    (
                        Color32::from_rgb(220, 76, 92).with_alpha(64),
                        Color32::from_rgb(235, 96, 110).with_alpha(190),
                    )
                } else {
                    (
                        Color32::from_rgb(86, 157, 255).with_alpha(64),
                        Color32::from_rgb(86, 157, 255).with_alpha(190),
                    )
                };
                r.draw_rect(*rect, Some(fill), Some(StrokeStyle::new(border, 1.0)));
            }
            let text_color = if !item.enabled {
                Color32::from_rgb(112, 122, 138)
            } else if item.danger {
                if hovered {
                    Color32::from_rgb(255, 200, 206)
                } else {
                    Color32::from_rgb(242, 126, 136)
                }
            } else if hovered {
                Color32::from_rgb(240, 246, 255)
            } else {
                Color32::from_rgb(214, 222, 234)
            };
            r.draw_text(
                rect.min + Vec2::new(8.0, 5.0),
                &item.label,
                text_color,
                12.0,
                None,
            );
        }
        r.pop_clip();
    }

    pub(super) fn valid_inline_edit(s: &State, edit: &InlineTextEdit) -> bool {
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && !s.read_only
            && !s.busy
            && s.revision == edit.revision
            && s.selected == Some(edit.node)
            && s.document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(&edit.node))
    }

    pub(super) fn inline_edit_screen_rect(&self, s: &State, edit: &InlineTextEdit) -> Option<Rect> {
        let preview = self
            .transient
            .as_ref()
            .filter(|_| self.transient_revision == Some(s.revision))
            .or(s.preview.as_ref())?;
        let g = preview.geometry()?;
        self.inline_edit_screen_rect_in_geometry(s, g, edit)
    }

    pub(super) fn inline_edit_screen_rect_in_geometry(
        &self,
        s: &State,
        g: &PreviewGeometry,
        edit: &InlineTextEdit,
    ) -> Option<Rect> {
        let node = g.nodes.get(&edit.node).filter(|n| n.visible)?;
        let raw = Rect::from_min_max(
            self.bounds.min + s.pan + node.actual_bounds.min * s.zoom,
            self.bounds.min + s.pan + node.actual_bounds.max * s.zoom,
        );
        let width = raw.width().max(84.0);
        let height = raw.height().max(24.0);
        let min_x = (self.bounds.min.x + CANVAS_RULER_SIZE + 2.0).min(self.bounds.max.x);
        let min_y = (self.bounds.min.y + CANVAS_RULER_SIZE + 2.0).min(self.bounds.max.y);
        let max_x = (self.bounds.max.x - width - 2.0).max(min_x);
        let max_y = (self.bounds.max.y - height - 2.0).max(min_y);
        let origin = Vec2::new(
            raw.min.x.clamp(min_x, max_x).round(),
            raw.min.y.clamp(min_y, max_y).round(),
        );
        Some(Rect::from_min_max(
            origin,
            origin + Vec2::new(width.round(), height.round()),
        ))
    }

    pub(super) fn commit_inline_text_edit(&mut self, s: &mut State) {
        let Some(mut edit) = self.inline_text_edit.take() else {
            return;
        };
        if let Some(preedit) = edit.preedit.take() {
            edit.insert_text(&preedit);
        }
        if Self::valid_inline_edit(s, &edit) && edit.draft != edit.original {
            s.actions.push(UiAuthorAction::SetProperty {
                node: edit.node,
                revision: edit.revision,
                property: "text".into(),
                value: cell_semantics::SemanticValue::Text(edit.draft),
            });
        }
        self.local_dirty = true;
    }

    pub(super) fn render_inline_text_edit(
        &self,
        r: &mut Renderer,
        s: &State,
        g: &PreviewGeometry,
    ) {
        let Some(edit) = self.inline_text_edit.as_ref() else {
            return;
        };
        if !Self::valid_inline_edit(s, edit) {
            return;
        }
        let Some(rect) = self.inline_edit_screen_rect_in_geometry(s, g, edit) else {
            return;
        };
        let content_clip = Rect::from_min_max(
            self.bounds.min + canvas_ruler_offset(s.mode),
            self.bounds.max,
        );
        r.push_clip(content_clip);
        r.draw_rect(
            rect,
            Some(Color32::from_rgb(22, 27, 36).with_alpha(248)),
            Some(StrokeStyle::new(Color32::from_rgb(86, 157, 255), 1.5)),
        );
        let inner_clip = Rect::from_min_max(
            rect.min + Vec2::new(4.0, 2.0),
            Vec2::new((rect.max.x - 4.0).max(rect.min.x + 4.0), (rect.max.y - 2.0).max(rect.min.y + 2.0)),
        );
        r.push_clip(inner_clip);
        let font_size = (13.0 * s.zoom).clamp(11.0, 20.0);
        let display = edit.display_text();
        let full_layout = r.layout_text_with_font(
            &display,
            font_size,
            Vec2::ZERO,
            None,
            eui::FontId::default(),
        );
        let prefix_len = edit.cursor.min(edit.draft.len());
        let mut prefix = String::from(&edit.draft[..prefix_len]);
        let preedit_start_w = r
            .layout_text_with_font(&prefix, font_size, Vec2::ZERO, None, eui::FontId::default())
            .bounds
            .width();
        if let Some(preedit) = &edit.preedit {
            prefix.push_str(preedit);
        }
        let caret_offset_x = r
            .layout_text_with_font(&prefix, font_size, Vec2::ZERO, None, eui::FontId::default())
            .bounds
            .width();
        let visible_w = (inner_clip.width() - 4.0).max(1.0);
        let scroll_x = (caret_offset_x - visible_w).max(0.0);
        let text_x = inner_clip.min.x + 2.0 - scroll_x;
        let text_h = full_layout.bounds.height().max(font_size);
        let text_y = (rect.min.y + (rect.height() - text_h) * 0.5).round();
        if edit.select_all && !edit.draft.is_empty() {
            let sel_w = full_layout.bounds.width().max(4.0);
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(text_x, text_y - 1.0),
                    Vec2::new(text_x + sel_w, text_y + text_h + 1.0),
                ),
                Some(Color32::from_rgb(86, 157, 255).with_alpha(96)),
                None,
            );
        }
        r.draw_text(
            Vec2::new(text_x, text_y),
            &display,
            Color32::from_rgb(240, 244, 252),
            font_size,
            None,
        );
        if let Some(preedit) = &edit.preedit
            && !preedit.is_empty()
        {
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(text_x + preedit_start_w, text_y + text_h),
                    Vec2::new(text_x + caret_offset_x, text_y + text_h + 1.5),
                ),
                Some(Color32::from_rgb(138, 192, 255)),
                None,
            );
        }
        let caret_x = (text_x + caret_offset_x).round();
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(caret_x, text_y),
                Vec2::new(caret_x + 1.5, text_y + text_h),
            ),
            Some(Color32::from_rgb(240, 246, 255)),
            None,
        );
        r.pop_clip();
        r.pop_clip();
    }
}

pub(super) fn is_inline_text_editable_tag(tag: &str) -> bool {
    matches!(tag, "Label" | "Text" | "Button" | "Typography" | "Checkbox")
}

impl InlineTextEdit {
    pub(super) fn new(node: UiNodeId, revision: u64, text: String) -> Self {
        let cursor = text.len();
        let select_all = !text.is_empty();
        Self {
            node,
            revision,
            original: text.clone(),
            draft: text,
            cursor,
            select_all,
            preedit: None,
        }
    }

    pub(super) fn display_text(&self) -> String {
        let Some(preedit) = &self.preedit else {
            return self.draft.clone();
        };
        let cursor = self.cursor.min(self.draft.len());
        let mut out = String::with_capacity(self.draft.len() + preedit.len());
        out.push_str(&self.draft[..cursor]);
        out.push_str(preedit);
        out.push_str(&self.draft[cursor..]);
        out
    }

    pub(super) fn insert_text(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
        if clean.is_empty() {
            return;
        }
        if self.select_all {
            self.draft.clear();
            self.cursor = 0;
            self.select_all = false;
        }
        let idx = self.cursor.min(self.draft.len());
        self.draft.insert_str(idx, &clean);
        self.cursor = idx + clean.len();
    }

    pub(super) fn backspace(&mut self) {
        if self.select_all {
            self.draft.clear();
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if idx == 0 {
            return;
        }
        if let Some((prev, _)) = self.draft[..idx].char_indices().next_back() {
            self.draft.drain(prev..idx);
            self.cursor = prev;
        }
    }

    pub(super) fn delete(&mut self) {
        if self.select_all {
            self.draft.clear();
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if idx >= self.draft.len() {
            return;
        }
        if let Some(ch) = self.draft[idx..].chars().next() {
            self.draft.drain(idx..idx + ch.len_utf8());
        }
    }

    pub(super) fn move_left(&mut self) {
        if self.select_all {
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if let Some((prev, _)) = self.draft[..idx].char_indices().next_back() {
            self.cursor = prev;
        }
    }

    pub(super) fn move_right(&mut self) {
        if self.select_all {
            self.cursor = self.draft.len();
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if let Some(ch) = self.draft[idx..].chars().next() {
            self.cursor = idx + ch.len_utf8();
        }
    }

    pub(super) fn move_home(&mut self) {
        self.cursor = 0;
        self.select_all = false;
    }

    pub(super) fn move_end(&mut self) {
        self.cursor = self.draft.len();
        self.select_all = false;
    }
}

fn draw_align_op_glyph(r: &mut Renderer, op: UiAlignOp, rect: Rect, color: Color32) {
    let cx = ((rect.min.x + rect.max.x) * 0.5).round();
    let cy = ((rect.min.y + rect.max.y) * 0.5).round();
    let axis_color = color.with_alpha(190);
    let mut bar = |x0: f32, y0: f32, w: f32, h: f32, c: Color32| {
        r.draw_rect(
            Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x0 + w, y0 + h)),
            Some(c),
            None,
        );
    };
    match op {
        UiAlignOp::Left => {
            bar(cx - 6.0, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 3.0, cy - 4.0, 8.0, 3.0, color);
            bar(cx - 3.0, cy + 1.0, 5.0, 3.0, color);
        }
        UiAlignOp::CenterH => {
            bar(cx - 0.5, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 5.0, cy - 4.0, 10.0, 3.0, color);
            bar(cx - 3.0, cy + 1.0, 6.0, 3.0, color);
        }
        UiAlignOp::Right => {
            bar(cx + 4.5, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 5.0, cy - 4.0, 8.0, 3.0, color);
            bar(cx - 2.0, cy + 1.0, 5.0, 3.0, color);
        }
        UiAlignOp::Top => {
            bar(cx - 6.0, cy - 6.0, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 3.0, 3.0, 8.0, color);
            bar(cx + 1.0, cy - 3.0, 3.0, 5.0, color);
        }
        UiAlignOp::CenterV => {
            bar(cx - 6.0, cy - 0.5, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 5.0, 3.0, 10.0, color);
            bar(cx + 1.0, cy - 3.0, 3.0, 6.0, color);
        }
        UiAlignOp::Bottom => {
            bar(cx - 6.0, cy + 4.5, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 5.0, 3.0, 8.0, color);
            bar(cx + 1.0, cy - 2.0, 3.0, 5.0, color);
        }
        UiAlignOp::DistributeH => {
            bar(cx - 6.0, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx + 4.5, cy - 6.0, 1.5, 12.0, axis_color);
            bar(cx - 2.0, cy - 4.0, 4.0, 8.0, color);
        }
        UiAlignOp::DistributeV => {
            bar(cx - 6.0, cy - 6.0, 12.0, 1.5, axis_color);
            bar(cx - 6.0, cy + 4.5, 12.0, 1.5, axis_color);
            bar(cx - 4.0, cy - 2.0, 8.0, 4.0, color);
        }
    }
}
