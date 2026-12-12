//! UI 布局工具、层级命令、重挂接与属性编辑到 `UiAuthorAction` 的下沉转换。

use super::*;

pub(super) fn selected_move_roots(s: &State) -> Vec<(UiNodeId, StoredSlot)> {
    let Some(doc) = &s.document else {
        return vec![];
    };
    s.selected_nodes
        .iter()
        .filter(|id| {
            let mut parent = doc.parent_of(**id);
            while let Some(p) = parent {
                if s.selected_nodes.contains(&p) {
                    return false;
                }
                parent = doc.parent_of(p);
            }
            true
        })
        .map(|id| doc.layout(*id).copied().map(|slot| (*id, slot)))
        .collect::<Option<Vec<_>>>()
        .filter(|edits| {
            edits.iter().all(|(_, slot)| {
                matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. })
            }) || s.selected_nodes.len() == 1
        })
        .unwrap_or_default()
}
pub(super) fn translated_slot(mut slot: StoredSlot, delta: Vec2) -> StoredSlot {
    match &mut slot {
        StoredSlot::Anchor { x, y, .. } => {
            for (axis, distance) in [(x, delta.x), (y, delta.y)] {
                match axis {
                    StoredAnchorAxis::Point { offset, .. } => *offset += distance,
                    StoredAnchorAxis::Stretch {
                        start_inset,
                        end_inset,
                        ..
                    } => {
                        *start_inset += distance;
                        *end_inset -= distance;
                    }
                }
            }
        }
        StoredSlot::Canvas { x, y, .. } => {
            *x += delta.x;
            *y += delta.y;
        }
        _ => {}
    }
    slot
}

/// 对当前多选的自由定位控件（Anchor / Canvas）执行对齐或等距分布，
/// 统一产出单笔原子 `UiAuthorAction::SetSlots`。
pub(super) fn apply_align_selection(s: &mut State, op: UiAlignOp) -> bool {
    if s.surface != UiAuthorSurface::Layout
        || s.mode != UiAuthorMode::Design
        || s.read_only
        || s.busy
    {
        return false;
    }
    let Some(geometry) = s.preview.as_ref().and_then(|p| p.geometry()) else {
        return false;
    };
    if geometry.document_revision != s.revision {
        return false;
    }
    let roots = selected_move_roots(s);
    let mut items: Vec<(UiNodeId, StoredSlot, Rect)> = roots
        .into_iter()
        .filter(|(_, slot)| matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. }))
        .filter_map(|(id, slot)| {
            let node = geometry.nodes.get(&id).filter(|n| n.visible)?;
            Some((id, slot, node.actual_bounds))
        })
        .collect();
    let min_required = match op {
        UiAlignOp::DistributeH | UiAlignOp::DistributeV => 3,
        _ => 2,
    };
    if items.len() < min_required {
        return false;
    }

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (_, _, b) in &items {
        min_x = min_x.min(b.min.x);
        max_x = max_x.max(b.max.x);
        min_y = min_y.min(b.min.y);
        max_y = max_y.max(b.max.y);
    }

    let mut edits: Vec<(UiNodeId, StoredSlot)> = Vec::with_capacity(items.len());
    let mut changed = false;

    match op {
        UiAlignOp::Left
        | UiAlignOp::CenterH
        | UiAlignOp::Right
        | UiAlignOp::Top
        | UiAlignOp::CenterV
        | UiAlignOp::Bottom => {
            let center_x = (min_x + max_x) * 0.5;
            let center_y = (min_y + max_y) * 0.5;
            for (id, slot, b) in items {
                let delta = match op {
                    UiAlignOp::Left => Vec2::new(min_x - b.min.x, 0.0),
                    UiAlignOp::CenterH => {
                        let target_min_x = (center_x - b.width() * 0.5).round();
                        Vec2::new(target_min_x - b.min.x, 0.0)
                    }
                    UiAlignOp::Right => Vec2::new(max_x - b.max.x, 0.0),
                    UiAlignOp::Top => Vec2::new(0.0, min_y - b.min.y),
                    UiAlignOp::CenterV => {
                        let target_min_y = (center_y - b.height() * 0.5).round();
                        Vec2::new(0.0, target_min_y - b.min.y)
                    }
                    UiAlignOp::Bottom => Vec2::new(0.0, max_y - b.max.y),
                    _ => unreachable!(),
                };
                let next = if delta.length_squared() > 1e-6 {
                    changed = true;
                    translated_slot(slot, delta)
                } else {
                    slot
                };
                edits.push((id, next));
            }
        }
        UiAlignOp::DistributeH => {
            items.sort_by(|a, b| {
                a.2.min
                    .x
                    .total_cmp(&b.2.min.x)
                    .then_with(|| a.0.cmp(&b.0))
            });
            let (Some(first), Some(last)) = (items.first(), items.last()) else {
                return false;
            };
            let total_w: f32 = items.iter().map(|(_, _, b)| b.width()).sum();
            let span = last.2.max.x - first.2.min.x;
            let gap = (span - total_w) / (items.len() - 1) as f32;
            let mut cursor = first.2.min.x;
            let last_idx = items.len() - 1;
            for (index, (id, slot, b)) in items.into_iter().enumerate() {
                let next = if index == 0 || index == last_idx {
                    slot
                } else {
                    let target_x = cursor.round();
                    let dx = target_x - b.min.x;
                    if dx.abs() > 1e-3 {
                        changed = true;
                        translated_slot(slot, Vec2::new(dx, 0.0))
                    } else {
                        slot
                    }
                };
                cursor += b.width() + gap;
                edits.push((id, next));
            }
        }
        UiAlignOp::DistributeV => {
            items.sort_by(|a, b| {
                a.2.min
                    .y
                    .total_cmp(&b.2.min.y)
                    .then_with(|| a.0.cmp(&b.0))
            });
            let (Some(first), Some(last)) = (items.first(), items.last()) else {
                return false;
            };
            let total_h: f32 = items.iter().map(|(_, _, b)| b.height()).sum();
            let span = last.2.max.y - first.2.min.y;
            let gap = (span - total_h) / (items.len() - 1) as f32;
            let mut cursor = first.2.min.y;
            let last_idx = items.len() - 1;
            for (index, (id, slot, b)) in items.into_iter().enumerate() {
                let next = if index == 0 || index == last_idx {
                    slot
                } else {
                    let target_y = cursor.round();
                    let dy = target_y - b.min.y;
                    if dy.abs() > 1e-3 {
                        changed = true;
                        translated_slot(slot, Vec2::new(0.0, dy))
                    } else {
                        slot
                    }
                };
                cursor += b.height() + gap;
                edits.push((id, next));
            }
        }
    }

    if !changed || !edits.iter().all(|(_, slot)| slot.to_eui().is_ok()) {
        return false;
    }
    let revision = s.revision;
    let generation = Some(geometry.generation);
    s.actions.push(UiAuthorAction::SetSlots {
        edits,
        revision,
        generation,
    });
    s.epoch = s.epoch.wrapping_add(1);
    true
}
pub(super) fn set_view_mode(state: &mut State, mode: UiAuthorMode) {
    if state.mode != mode {
        state.canvas.pan += canvas_ruler_offset(mode) - canvas_ruler_offset(state.mode);
        state.mode = mode;
        state.canvas.pan_bounce_velocity = Vec2::ZERO;
        state.canvas.pan_target = None;
        state.canvas.pan_dragging = false;
        state.inspector_number_preview = None;
        state.set_inspector_draft(&[]);
        state.canvas.interaction_generation = state.canvas.interaction_generation.wrapping_add(1);
    }
}

pub(super) fn fit_canvas_state(state: &mut State) -> bool {
    let inset = canvas_ruler_offset(state.mode);
    let available = Vec2::new(state.canvas.bounds.width(), state.canvas.bounds.height()) - inset;
    if available.x <= 0.
        || available.y <= 0.
        || state.canvas.viewport.x <= 0.
        || state.canvas.viewport.y <= 0.
    {
        return false;
    }
    let margin = if state.canvas.size_mode == UiCanvasSizeMode::Fullscreen {
        0.
    } else {
        24.
    };
    let zoom = ((available.x - margin * 2.).max(available.x.min(1.)) / state.canvas.viewport.x)
        .min((available.y - margin * 2.).max(available.y.min(1.)) / state.canvas.viewport.y)
        .min(8.);
    state.canvas.zoom = zoom;
    state.canvas.interaction_generation = state.canvas.interaction_generation.wrapping_add(1);
    state.canvas.pan = inset + (available - state.canvas.viewport * zoom) * 0.5;
    state.canvas.pan_inertia.cancel();
    state.canvas.pan_bounce_velocity = Vec2::ZERO;
    state.canvas.pan_target = None;
    state.canvas.pan_dragging = false;
    AuthorView::clear_preview_interaction(state);
    state.epoch = state.epoch.wrapping_add(1);
    true
}

pub(super) fn execute_canvas_context_action(s: &mut State, action: CanvasContextAction) -> bool {
    match action {
        CanvasContextAction::FitCanvas => fit_canvas_state(s),
        CanvasContextAction::ResetZoom => {
            set_view_zoom(s, 1.0);
            true
        }
        CanvasContextAction::ToggleLayoutBounds => {
            s.canvas.show_layout_bounds = !s.canvas.show_layout_bounds;
            s.epoch = s.epoch.wrapping_add(1);
            true
        }
        CanvasContextAction::Align(op) => apply_align_selection(s, op),
        CanvasContextAction::Clone(node) => {
            if s.surface != UiAuthorSurface::Layout || s.read_only || s.busy {
                return false;
            }
            let Some(doc) = s.document.as_ref() else {
                return false;
            };
            if node == doc.root || !doc.nodes.contains_key(&node) {
                return false;
            }
            let revision = s.revision;
            s.actions.push(UiAuthorAction::Clone { node, revision });
            s.epoch = s.epoch.wrapping_add(1);
            true
        }
        CanvasContextAction::ToggleVisible { visible } => {
            if s.surface != UiAuthorSurface::Layout
                || s.read_only
                || s.busy
                || s.selected_nodes.is_empty()
            {
                return false;
            }
            let revision = s.revision;
            if s.selected_nodes.len() == 1 {
                let node = s.selected_nodes[0];
                s.actions.push(UiAuthorAction::SetProperty {
                    node,
                    revision,
                    property: "visible".into(),
                    value: cell_semantics::SemanticValue::Bool(visible),
                });
            } else {
                let edits = s
                    .selected_nodes
                    .iter()
                    .copied()
                    .map(|node| ui_editor::author_commands::UiPropertyEdit {
                        node,
                        property: "visible".into(),
                        value: cell_semantics::SemanticValue::Bool(visible),
                    })
                    .collect();
                s.actions
                    .push(UiAuthorAction::SetProperties { edits, revision });
            }
            s.epoch = s.epoch.wrapping_add(1);
            true
        }
        CanvasContextAction::MoveUp(node)
        | CanvasContextAction::MoveDown(node)
        | CanvasContextAction::BringToFront(node)
        | CanvasContextAction::SendToBack(node) => {
            if s.surface != UiAuthorSurface::Layout || s.read_only || s.busy {
                return false;
            }
            let Some(doc) = s.document.as_ref() else {
                return false;
            };
            let Some(parent) = doc.parent_of(node) else {
                return false;
            };
            let Some(siblings) = doc.nodes.get(&parent).map(|p| &p.children) else {
                return false;
            };
            let Some(old) = siblings.iter().position(|link| link.child == node) else {
                return false;
            };
            let next_index = match action {
                CanvasContextAction::MoveUp(_) if old > 0 => Some(old - 1),
                CanvasContextAction::MoveDown(_) if old + 1 < siblings.len() => Some(old + 1),
                CanvasContextAction::BringToFront(_) if old + 1 < siblings.len() => {
                    Some(siblings.len() - 1)
                }
                CanvasContextAction::SendToBack(_) if old > 0 => Some(0),
                _ => None,
            };
            let Some(index) = next_index else {
                return false;
            };
            let revision = s.revision;
            s.actions.push(UiAuthorAction::Reorder {
                node,
                index,
                revision,
            });
            s.epoch = s.epoch.wrapping_add(1);
            true
        }
        CanvasContextAction::Delete => {
            if s.surface != UiAuthorSurface::Layout
                || s.read_only
                || s.busy
                || s.selected_nodes.is_empty()
            {
                return false;
            }
            let Some(doc) = s.document.as_ref() else {
                return false;
            };
            let nodes: Vec<UiNodeId> = s
                .selected_nodes
                .iter()
                .copied()
                .filter(|&id| id != doc.root && doc.nodes.contains_key(&id))
                .collect();
            if nodes.is_empty() {
                return false;
            }
            let revision = s.revision;
            if nodes.len() == 1 {
                s.actions.push(UiAuthorAction::Delete {
                    node: nodes[0],
                    revision,
                });
            } else {
                s.actions
                    .push(UiAuthorAction::DeleteMany { nodes, revision });
            }
            s.epoch = s.epoch.wrapping_add(1);
            true
        }
    }
}

pub(super) fn execute_zoom_bar_button(s: &mut State, button: ZoomBarButton) {
    match button {
        ZoomBarButton::ZoomOut => {
            let zoom = (s.canvas.zoom / 1.25).max(s.canvas.zoom.min(0.1));
            set_view_zoom(s, zoom);
        }
        ZoomBarButton::ZoomIn => {
            let zoom = (s.canvas.zoom * 1.25).min(8.0);
            set_view_zoom(s, zoom);
        }
        ZoomBarButton::ResetZoom => {
            set_view_zoom(s, 1.0);
        }
        ZoomBarButton::FitCanvas => {
            let _ = fit_canvas_state(s);
        }
    }
}

pub(super) fn set_view_zoom(state: &mut State, zoom: f32) {
    state.canvas.interaction_generation = state.canvas.interaction_generation.wrapping_add(1);
    let center = Vec2::new(state.canvas.bounds.width(), state.canvas.bounds.height()) * 0.5;
    let document_point = (center - state.canvas.pan) / state.canvas.zoom;
    state.canvas.pan = center - document_point * zoom;
    state.canvas.zoom = zoom;
    state.canvas.pan_inertia.cancel();
    state.canvas.pan_bounce_velocity = Vec2::ZERO;
    state.canvas.pan_target = None;
    AuthorView::clear_preview_interaction(state);
    state.epoch = state.epoch.wrapping_add(1);
}

pub(super) fn mount_preview(state: &mut State, document: &LayoutDocument, revision: u64) {
    let preview = LayoutPreview::build_with_shared_resources_and_theme(
        document,
        revision,
        &state.resources.registry,
        LayoutBudget::default(),
        state.resources.font.clone(),
        state.resources.images.clone(),
        state.resources.theme,
    );
    state.preview_awaits_viewport = false;
    state.preview = match preview {
        Ok(mut preview) => {
            // A newly mounted fullscreen canvas does not yet have a host slot.
            // Its first positive arrangement supplies both the real viewport
            // and the geometry used for editing and painting.
            state.preview_awaits_viewport = state.canvas.size_mode == UiCanvasSizeMode::Fullscreen
                && !state.canvas.viewport_known;
            if !state.preview_awaits_viewport
                && let Err(error) = preview.arrange(state.canvas.viewport)
            {
                state.error = Some(error.to_string());
            }
            Some(preview)
        }
        Err(error) => {
            state.error = Some(error.to_string());
            None
        }
    };
}

pub(super) fn update_viewport(state: &mut State, viewport: Vec2) -> bool {
    let initial = state.preview_awaits_viewport;
    if state.canvas.viewport == viewport && !initial {
        return true;
    }
    state.preview_awaits_viewport = false;
    if let Some(preview) = &mut state.preview {
        match preview.resize_in_host(viewport) {
            Ok(frame) => state.collect_platform(frame),
            Err(error) => {
                state.error = Some(error.to_string());
                return false;
            }
        }
    }
    state.canvas.viewport = viewport;
    state.canvas.pan_inertia.cancel();
    state.canvas.pan_bounce_velocity = Vec2::ZERO;
    state.canvas.pan_target = None;
    state.preview_input.pointer = None;
    state.preview_input.focused = false;
    state.chrome.canvas_paint_epoch = state.chrome.canvas_paint_epoch.wrapping_add(1);
    true
}

/// 将画布视口切换到指定的预设模式；属于会话视图状态，不写入作品历史。
pub(super) fn set_viewport_mode(state: &mut State, mode: UiCanvasSizeMode) -> bool {
    if state.canvas.size_mode == mode {
        return false;
    }
    let viewport = match mode {
        UiCanvasSizeMode::Fullscreen => {
            Vec2::new(state.canvas.bounds.width(), state.canvas.bounds.height())
        }
        UiCanvasSizeMode::Fixed { width, height } => Vec2::new(width as f32, height as f32),
    };
    if update_viewport(state, viewport) {
        state.canvas.size_mode = mode;
        state.canvas.interaction_generation = state.canvas.interaction_generation.wrapping_add(1);
        state.epoch = state.epoch.wrapping_add(1);
        true
    } else {
        false
    }
}

/// 查看预设属于会话视图状态；根节点始终接收查看宿主的尺寸。
pub(super) fn cycle_viewport(state: &mut State) {
    let next = match state.canvas.size_mode {
        UiCanvasSizeMode::Fullscreen => UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        },
        UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        } => UiCanvasSizeMode::Fixed {
            width: 1024,
            height: 768,
        },
        UiCanvasSizeMode::Fixed {
            width: 1024,
            height: 768,
        } => UiCanvasSizeMode::Fixed {
            width: 390,
            height: 844,
        },
        _ => UiCanvasSizeMode::Fullscreen,
    };
    let _ = set_viewport_mode(state, next);
}
pub(super) fn palette_command(s: &State, index: usize) -> Option<UiAuthorAction> {
    Some(UiAuthorAction::Create {
        parent: s.palette_parent()?,
        tag: s.resources.palette.get(index)?.clone(),
        revision: s.revision,
    })
}

pub(super) const AUTHOR_COMMANDS: [&str; 3] = ["复制选中节点", "上移节点", "下移节点"];
pub(super) fn hierarchy_command(s: &State, command: usize) -> Option<UiAuthorAction> {
    if s.surface != UiAuthorSurface::Layout || s.read_only || s.busy || s.selected_nodes.len() != 1
    {
        return None;
    }
    let node = s.selected?;
    let doc = s.document.as_ref()?;
    let parent = doc.parent_of(node)?;
    let siblings = &doc.nodes.get(&parent)?.children;
    let old = siblings.iter().position(|link| link.child == node)?;
    let revision = s.revision;
    match command {
        0 => Some(UiAuthorAction::Clone { node, revision }),
        1 if old > 0 => Some(UiAuthorAction::Reorder {
            node,
            index: old - 1,
            revision,
        }),
        2 if old + 1 < siblings.len() => Some(UiAuthorAction::Reorder {
            node,
            index: old + 1,
            revision,
        }),
        _ => None,
    }
}
pub(super) fn reparent_command(s: &State, name: &str) -> Result<UiAuthorAction, String> {
    if s.surface != UiAuthorSurface::Layout || s.read_only || s.busy || s.selected_nodes.len() != 1
    {
        return Err("仅可在可写状态移动一个选中节点".into());
    }
    let node = s.selected.ok_or("未选择节点")?;
    let doc = s.document.as_ref().ok_or("未打开文档")?;
    let matches: Vec<_> = doc
        .nodes
        .values()
        .filter(|n| n.name == name.trim())
        .collect();
    let [parent] = matches.as_slice() else {
        return Err("父容器名称必须唯一且存在".into());
    };
    if s.resources.registry
        .descriptor(&parent.tag)
        .is_none_or(|d| d.child_policy == eui::WidgetChildPolicy::None)
    {
        return Err("目标不是可接收子节点的容器".into());
    }
    if doc.parent_of(node) == Some(parent.id) {
        return Err("目标已经是当前父容器".into());
    }
    let index = parent.children.len();
    let mut draft = (**doc).clone();
    draft
        .reparent(
            node,
            parent.id,
            index,
            ui_editor::layout_document::ReparentLayout::Reset,
            &s.resources.registry,
            LayoutBudget::default(),
        )
        .map_err(|e| e.to_string())?;
    Ok(UiAuthorAction::Reparent {
        node,
        parent: parent.id,
        index,
        revision: s.revision,
        reset_layout: true,
    })
}
#[cfg(test)]
pub(super) fn inspector_fields(s: &State) -> Vec<(String, String)> {
    use crate::inspector_schema::project_inspector_fields_with_registry;

    let Some(document) = s.document.as_ref() else {
        return Vec::new();
    };
    project_inspector_fields_with_registry(
        document,
        s.selected,
        &s.selected_nodes,
        s.preset_keep_rect,
        &s.resources.registry,
    )
    .into_iter()
    .map(|field| (field.label, field.value))
    .collect()
}
/// 仅将持有本地有效租约的运行几何转换为显式领域 Slot。
pub(super) fn lower_layout_tool(
    s: &State,
    key: &str,
    value: &str,
    lease: Option<PreviewGeneration>,
) -> Result<Vec<(UiNodeId, StoredSlot)>, String> {
    let fail = || "布局几何已过期、父基准未定或转换无法保持矩形；原值未变".to_string();
    if s.read_only || s.busy || s.selected_nodes.is_empty() {
        return Err(fail());
    }
    let doc = s.document.as_ref().ok_or_else(fail)?;
    let geometry = s
        .preview
        .as_ref()
        .and_then(|p| p.geometry())
        .ok_or_else(fail)?;
    if Some(geometry.generation) != lease
        || geometry.document_revision != s.revision
        || geometry.viewport != s.canvas.viewport
    {
        return Err(fail());
    }
    let preset = match value.trim() {
        "左上" => Some([Some(0.), Some(0.)]),
        "上中" => Some([Some(0.5), Some(0.)]),
        "右上" => Some([Some(1.), Some(0.)]),
        "左中" => Some([Some(0.), Some(0.5)]),
        "居中" => Some([Some(0.5), Some(0.5)]),
        "右中" => Some([Some(1.), Some(0.5)]),
        "左下" => Some([Some(0.), Some(1.)]),
        "下中" => Some([Some(0.5), Some(1.)]),
        "右下" => Some([Some(1.), Some(1.)]),
        "横拉伸" => Some([None, Some(0.5)]),
        "纵拉伸" => Some([Some(0.5), None]),
        "全拉伸" => Some([None, None]),
        _ => None,
    };
    let mut edits = Vec::new();
    for id in &s.selected_nodes {
        let mut slot = *doc.layout(*id).ok_or_else(fail)?;
        let node = geometry
            .nodes
            .get(id)
            .filter(|node| node.visible)
            .ok_or_else(fail)?;
        let parent = node.parent_content_rect;
        let bounds = node.actual_bounds;
        if ![bounds.width(), bounds.height()]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.)
            || parent.is_some_and(|rect| {
                ![rect.width(), rect.height()]
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.)
            })
        {
            return Err(fail());
        }
        if key == "锚点预设" {
            let parent = parent.ok_or_else(fail)?;
            let StoredSlot::Anchor { item, x, y, pivot } = &mut slot else {
                return Err("锚点预设仅支持 Anchor 父容器".into());
            };
            let axes = preset.ok_or_else(|| "请输入列出的九点锚点或拉伸预设名称".to_string())?;
            for (index, axis) in [(0, x), (1, y)] {
                let (begin, size, origin, basis) = if index == 0 {
                    (bounds.min.x, bounds.width(), parent.min.x, parent.width())
                } else {
                    (bounds.min.y, bounds.height(), parent.min.y, parent.height())
                };
                if basis <= 0. {
                    return Err(fail());
                }
                let margin_start = item.margin[index];
                let margin_end = item.margin[index + 2];
                *axis = if let Some(at) = axes[index] {
                    pivot[index] = at;
                    StoredAnchorAxis::Point {
                        at,
                        offset: if s.preset_keep_rect {
                            begin - origin - at * basis + at * (size + margin_start + margin_end)
                                - margin_start
                        } else {
                            0.
                        },
                    }
                } else {
                    pivot[index] = 0.5;
                    StoredAnchorAxis::Stretch {
                        min: 0.,
                        max: 1.,
                        start_inset: if s.preset_keep_rect {
                            begin - origin - margin_start
                        } else {
                            0.
                        },
                        end_inset: if s.preset_keep_rect {
                            origin + basis - begin - size - margin_end
                        } else {
                            0.
                        },
                    }
                };
                let length = if index == 0 {
                    &mut item.width
                } else {
                    &mut item.height
                };
                *length = if axes[index].is_none() {
                    StoredLength::Auto
                } else if s.preset_keep_rect {
                    StoredLength::Pixels(size)
                } else {
                    *length
                };
            }
        } else {
            let width = key == "宽度单位";
            if let StoredSlot::Anchor { x, y, .. } = &slot
                && matches!(if width { x } else { y }, StoredAnchorAxis::Stretch { .. })
            {
                return Err("拉伸轴由锚点决定尺寸，请先切换为单点锚点".into());
            }
            if let StoredSlot::Linear { grow, .. } = slot {
                let parent_tag = doc
                    .parent_of(*id)
                    .and_then(|parent| doc.node(parent))
                    .map(|parent| parent.tag.as_str());
                if grow > 0.
                    && !value.trim().eq_ignore_ascii_case("auto")
                    && ((width && parent_tag == Some("HBox"))
                        || (!width && parent_tag == Some("VBox")))
                {
                    return Err(
                        "Grow 权重与固定主轴尺寸冲突，请先把扩展权重设为 0；原值未变".into(),
                    );
                }
            }
            let item =
                item_mut(&mut slot).ok_or_else(|| "Content Slot 没有可转换尺寸".to_string())?;
            let (length, size, basis) = if width {
                (
                    &mut item.width,
                    bounds.width(),
                    parent.map(|rect| rect.width()),
                )
            } else {
                (
                    &mut item.height,
                    bounds.height(),
                    parent.map(|rect| rect.height()),
                )
            };
            *length = match value.trim().to_ascii_lowercase().as_str() {
                "auto" => StoredLength::Auto,
                "px" => StoredLength::Pixels(size),
                "%" => StoredLength::Percent(
                    size / basis.filter(|basis| *basis > 0.).ok_or_else(fail)?,
                ),
                _ => return Err("单位必须是 px、% 或 Auto；零或未定父基准无法转换".into()),
            };
        }
        slot.to_eui().map_err(|_| fail())?;
        edits.push((*id, slot));
    }
    // 每个候选都由真实布局引擎校验，包括线性布局对兄弟节点的影响。
    let mut candidate = (**doc).clone();
    candidate
        .set_layouts(edits.clone(), &s.resources.registry, LayoutBudget::default())
        .map_err(|error| error.to_string())?;
    let mut preview = LayoutPreview::build_with_shared_resources_and_theme(
        &candidate,
        s.revision,
        &s.resources.registry,
        LayoutBudget::default(),
        s.resources.font.clone(),
        s.resources.images.clone(),
        s.resources.theme,
    )
    .map_err(|error| error.to_string())?;
    preview
        .arrange(s.canvas.viewport)
        .map_err(|error| error.to_string())?;
    if (key == "锚点预设" && s.preset_keep_rect)
        || (key != "锚点预设" && !value.trim().eq_ignore_ascii_case("auto"))
    {
        let after = preview.geometry().ok_or_else(fail)?;
        for id in &s.selected_nodes {
            let before = geometry.nodes.get(id).ok_or_else(fail)?.actual_bounds;
            let after = after.nodes.get(id).ok_or_else(fail)?.actual_bounds;
            if (after.min - before.min).length() > 0.02 || (after.max - before.max).length() > 0.02
            {
                return Err(fail());
            }
        }
    }
    Ok(edits)
}
pub(super) fn attribute_edits(
    state: &State,
    field: &str,
    value: Option<&str>,
) -> Result<Vec<ui_editor::author_commands::UiPropertyEdit>, String> {
    use ui_editor::author_commands::{MAX_PROPERTY_EDITS, UiPropertyEdit};
    use ui_editor::{LayoutProperty, LayoutPropertyDelta, LayoutPropertyValue};
    let key = field.strip_prefix("attribute.").ok_or("不是控件属性")?;
    let document = state.document.as_ref().ok_or("未打开 UI 文档")?;
    if state.selected_nodes.len() > MAX_PROPERTY_EDITS {
        return Err("本次属性修改超过 256 项预算".into());
    }
    let targets = if state.selected_nodes.is_empty() {
        vec![state.selected.ok_or("未选择控件")?]
    } else {
        state.selected_nodes.clone()
    };
    if let [target] = targets.as_slice()
        && let Some(preview) = &state.preview
        && let Some(node) = document.nodes.get(target)
        && crate::inspector_schema::attribute_is_supported(&state.resources.registry, &node.tag, key)
        && document.preflight_leaf_attribute(
            *target, key, value, preview.stored_slot(*target), preview.stylesheet(), &state.resources.registry,
        ).map_err(|error| error.to_string())?
    {
        return Ok(vec![UiPropertyEdit {
            node: *target,
            property: field.to_owned(),
            value: value.map_or(cell_semantics::SemanticValue::Null, |text| {
                cell_semantics::SemanticValue::Text(text.to_owned())
            }),
        }]);
    }
    // Opaque factories, composition, structural/multi-target edits and an
    // unmounted preview retain the original full candidate validation.
    let mut candidate = (**document).clone();
    let mut edits = Vec::with_capacity(targets.len());
    for target in targets {
        let node = document.nodes.get(&target).ok_or("控件目标已失效")?;
        if !crate::inspector_schema::attribute_is_supported(&state.resources.registry, &node.tag, key) {
            return Err("所选控件不共同支持此属性".into());
        }
        let new_value = value.map(str::to_owned);
        LayoutPropertyDelta::prepare(
            &candidate,
            target,
            LayoutProperty::Attribute(key.into()),
            LayoutPropertyValue::Attribute(new_value.clone()),
        )
        .map_err(|error| error.to_string())?
        .apply(&mut candidate)
        .map_err(|error| error.to_string())?;
        edits.push(UiPropertyEdit {
            node: target,
            property: format!("attribute.{key}"),
            value: new_value.map_or(
                cell_semantics::SemanticValue::Null,
                cell_semantics::SemanticValue::Text,
            ),
        });
    }
    let lowered = candidate
        .to_ir(&state.resources.registry, LayoutBudget::default())
        .map_err(|error| error.to_string())?;
    let styles =
        eui::StyleSheet::parse(&candidate.stylesheet).map_err(|error| error.to_string())?;
    lowered
        .document
        .build_with_theme(&styles, &state.resources.registry, &state.resources.theme)
        .map_err(|error| error.to_string())?;
    Ok(edits)
}

pub(super) fn property_edit(key: &str, value: &str) -> Option<(String, cell_semantics::SemanticValue)> {
    use cell_semantics::SemanticValue;
    Some(match key {
        "名称" => ("name".into(), SemanticValue::Text(value.into())),
        "文本" => ("text".into(), SemanticValue::Text(value.into())),
        "单元尺寸" => {
            let raw = value.trim();
            if raw.eq_ignore_ascii_case("auto") {
                ("attribute.cell-size".into(), SemanticValue::Null)
            } else {
                let parts = raw
                    .split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                if parts.len() != 2 || !parts.iter().all(|v| v.is_finite() && *v >= 0.) {
                    return None;
                }
                (
                    "attribute.cell-size".into(),
                    SemanticValue::Text(format!("{} {}", parts[0], parts[1])),
                )
            }
        }
        "容器列数" => {
            let columns = value.trim().parse::<u32>().ok()?;
            if !(1..=65536).contains(&columns) {
                return None;
            }
            (
                "attribute.columns".into(),
                SemanticValue::Text(columns.to_string()),
            )
        }
        "可见" => (
            "visible".into(),
            SemanticValue::Bool(match value.trim() {
                "true" | "是" => true,
                "false" | "否" => false,
                _ => return None,
            }),
        ),
        _ => return None,
    })
}
pub(super) fn incoming(s: &State) -> Option<StoredSlot> {
    let d = s.document.as_ref()?;
    let id = s.selected?;
    let parent = d.parent_of(id)?;
    d.nodes
        .get(&parent)?
        .children
        .iter()
        .find(|c| c.child == id)
        .map(|c| c.slot)
}
pub(super) fn item_mut(slot: &mut StoredSlot) -> Option<&mut StoredItemLayout> {
    match slot {
        StoredSlot::Content {} | StoredSlot::Canvas { .. } => None,
        StoredSlot::Anchor { item, .. }
        | StoredSlot::Overlay { item, .. }
        | StoredSlot::Linear { item, .. }
        | StoredSlot::Grid { item, .. }
        | StoredSlot::Wrap { item }
        | StoredSlot::Dock { item, .. } => Some(item),
    }
}
#[cfg(test)]
pub(super) fn edit_field(slot: StoredSlot, label: &str, value: &str) -> Option<StoredSlot> {
    let field = slot_field_specs(slot)
        .into_iter()
        .find(|field| field.label == label)?;
    ui_editor::slot_inspector::parse_slot_field(slot, &field.key, value)
}
