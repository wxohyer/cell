//! `UiAuthorViews` 的输入动作、画布平移惯性、回执应用、文档/选区与剪贴板同步。

use super::*;

impl UiAuthorViews {
    /// 属性面板处理取消后，焦点可能在同一帧返回画布。
    /// 该次取消已被消费，不能再触发画布的父节点导航。
    pub(crate) fn consume_inspector_cancel(&self) {
        self.state.borrow_mut().input_actions.cancel = false;
    }

    pub fn set_input_actions(&self, actions: UiAuthorInputActions) {
        let mut state = self.state.borrow_mut();
        if state.input_actions != actions {
            state.input_actions = actions;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    /// 判断屏幕坐标中的点是否位于设计画布内。
    pub fn canvas_point_available(&self, point: Vec2) -> bool {
        let s = self.state.borrow();
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && canvas_content_contains(s.canvas.bounds, point)
    }

    /// 围绕屏幕指针位置执行捏合缩放，保持其对应文档位置不变。
    pub fn zoom_canvas_at(&self, point: Vec2, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let mut s = self.state.borrow_mut();
        if s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || !canvas_content_contains(s.canvas.bounds, point)
        {
            return false;
        }
        let old_zoom = s.canvas.zoom;
        let new_zoom = (old_zoom * factor).clamp(old_zoom.min(0.1), 8.0);
        if new_zoom == old_zoom {
            return false;
        }
        let local = point - s.canvas.origin;
        let document_point = (local - s.canvas.pan) / old_zoom;
        s.canvas.zoom = new_zoom;
        s.canvas.pan = local - document_point * new_zoom;
        s.canvas.pan_inertia.cancel();
        s.canvas.pan_bounce_velocity = Vec2::ZERO;
        s.canvas.pan_target = None;
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    /// 当前输入帧已由 Host 路由滚动，画布跳过对应的通用 Wheel 回退。
    pub fn set_canvas_wheel_routed(&self, routed: bool) {
        self.state.borrow_mut().canvas.wheel_routed = routed;
    }

    /// 若指定节点当前不在设计画布视口内，启动平滑缓动将其移至视口中心。
    pub fn focus_node_if_outside_viewport(&self, node: UiNodeId) -> bool {
        let mut state = self.state.borrow_mut();
        focus_node_if_outside_viewport_state(&mut state, node)
    }

    pub fn pan_canvas_by(&self, delta: Vec2) -> bool {
        if delta == Vec2::ZERO || !delta.x.is_finite() || !delta.y.is_finite() {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let old_pan = state.canvas.pan;
        let next_pan = apply_rubber_band_pan_delta(
            old_pan,
            delta,
            state.canvas.bounds,
            state.canvas.viewport,
            state.canvas.zoom,
            state.mode,
        );
        let applied = next_pan - old_pan;
        state.canvas.pan = next_pan;
        state.canvas.pan_bounce_velocity = Vec2::ZERO;
        state.canvas.pan_target = None;
        state.canvas.pan_inertia.push(applied, 1. / 60.);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 推进设计画布松手后的惯性运动、目标居中缓动与越界弹簧回弹，返回是否仍需下一帧。
    pub fn tick_pan_inertia(&self, delta_seconds: f32) -> bool {
        let mut s = self.state.borrow_mut();
        if s.surface != UiAuthorSurface::Layout || s.mode != UiAuthorMode::Design {
            s.canvas.pan_inertia.cancel();
            s.canvas.pan_bounce_velocity = Vec2::ZERO;
            s.canvas.pan_target = None;
            s.canvas.pan_dragging = false;
            return false;
        }
        let mut changed = false;
        let bounds = s.canvas.bounds;
        let viewport = s.canvas.viewport;
        let zoom = s.canvas.zoom;
        let mode = s.mode;
        let inertia_delta = s.canvas.pan_inertia.advance(delta_seconds);
        if inertia_delta != Vec2::ZERO {
            let old_pan = s.canvas.pan;
            let next_pan =
                apply_rubber_band_pan_delta(old_pan, inertia_delta, bounds, viewport, zoom, mode);
            let applied = next_pan - old_pan;
            s.canvas.pan = next_pan;
            if applied != Vec2::ZERO {
                changed = true;
            }
            let overscroll = canvas_pan_overscroll(s.canvas.pan, bounds, viewport, zoom, mode);
            let pushing_out = (overscroll.x * inertia_delta.x > 0.0)
                || (overscroll.y * inertia_delta.y > 0.0);
            if overscroll != Vec2::ZERO && pushing_out {
                // 惯性冲入越界区时快速制动并平滑转入临界阻尼弹簧回弹。
                let _ = s.canvas.pan_inertia.advance(delta_seconds * 6.0);
                if overscroll.length() >= 28.0 || applied.length() < 0.35 {
                    s.canvas.pan_inertia.cancel();
                    let dt = delta_seconds.max(1.0 / 240.0);
                    let v = applied / dt;
                    s.canvas.pan_bounce_velocity = Vec2::new(
                        if overscroll.x != 0.0 {
                            v.x.clamp(-600.0, 600.0)
                        } else {
                            0.0
                        },
                        if overscroll.y != 0.0 {
                            v.y.clamp(-600.0, 600.0)
                        } else {
                            0.0
                        },
                    );
                }
            }
        }
        if !s.canvas.pan_dragging && !s.canvas.pan_inertia.is_active() {
            if let Some(target) = s.canvas.pan_target {
                let mut pan = s.canvas.pan;
                let mut vel = s.canvas.pan_bounce_velocity;
                let (moved, settled) = step_pan_to_target(&mut pan, &mut vel, target, delta_seconds);
                if moved {
                    s.canvas.pan = pan;
                    s.canvas.pan_bounce_velocity = vel;
                    changed = true;
                }
                if settled {
                    s.canvas.pan_target = None;
                }
            } else {
                let mut pan = s.canvas.pan;
                let mut vel = s.canvas.pan_bounce_velocity;
                if step_pan_bounce_back(
                    &mut pan,
                    &mut vel,
                    bounds,
                    viewport,
                    zoom,
                    mode,
                    delta_seconds,
                ) {
                    s.canvas.pan = pan;
                    s.canvas.pan_bounce_velocity = vel;
                    changed = true;
                }
            }
        }
        if changed {
            s.epoch = s.epoch.wrapping_add(1);
        }
        let has_target = !s.canvas.pan_dragging && s.canvas.pan_target.is_some();
        let overscrolled = !s.canvas.pan_dragging
            && !has_target
            && canvas_pan_overscroll(s.canvas.pan, bounds, viewport, zoom, mode) != Vec2::ZERO;
        s.canvas.pan_inertia.is_active() || has_target || overscrolled
    }

    pub fn pan_inertia_active(&self) -> bool {
        let s = self.state.borrow();
        if s.surface != UiAuthorSurface::Layout || s.mode != UiAuthorMode::Design {
            return false;
        }
        s.canvas.pan_inertia.is_active()
            || (!s.canvas.pan_dragging && s.canvas.pan_target.is_some())
            || (!s.canvas.pan_dragging
                && canvas_pan_overscroll(
                    s.canvas.pan,
                    s.canvas.bounds,
                    s.canvas.viewport,
                    s.canvas.zoom,
                    s.mode,
                ) != Vec2::ZERO)
    }

    pub fn rebind_sidebars(&self, scene: &mut eui::UiScene, ids: &[WidgetId]) {
        let focused = scene.focused_widget();
        for id in ids {
            let rebind = scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| {
                            !matches!(view.kind, Kind::Canvas)
                                && !Rc::ptr_eq(&view.state, &self.state)
                        })
                })
                .unwrap_or(false);
            if !rebind {
                continue;
            }
            let focus_owner = scene
                .with_widget_mut(*id, |widget| {
                    let Some(view) = widget.as_any_mut().downcast_mut::<AuthorView>() else {
                        return false;
                    };
                    if matches!(view.kind, Kind::Canvas) || Rc::ptr_eq(&view.state, &self.state) {
                        return false;
                    }
                    let focus_owner = view
                        .palette_controls
                        .as_ref()
                        .is_some_and(|palette| focused == Some(palette.input_id()));
                    view.state.borrow_mut().chrome.view_ids.retain(|entry| entry != id);
                    let bounds = view.bounds;
                    let mut replacement = AuthorView::new(view.kind, self.state.clone());
                    let generated_id = replacement.id;
                    replacement.id = *id;
                    replacement.bounds = bounds;
                    {
                        let mut state = self.state.borrow_mut();
                        state
                            .chrome
                            .view_ids
                            .retain(|entry| *entry != generated_id && entry != id);
                        state.chrome.view_ids.push(*id);
                        state.epoch = state.epoch.wrapping_add(1);
                    }
                    *view = replacement;
                    focus_owner
                })
                .unwrap_or(false);
            if focus_owner {
                scene.request_focus(*id);
            }
        }
    }

    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("UiAuthorHierarchy", Kind::Hierarchy),
            ("UiAuthorPalette", Kind::Palette),
            ("UiAuthorCanvas", Kind::Canvas),
        ] {
            let state = self.state.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(AuthorView::new(kind, state.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn apply_property_receipt(&self, receipt: &crate::UiPropertyReceipt) -> bool {
        let mut state = self.state.borrow_mut();
        if state.author_cursor == Some(receipt.after_cursor)
            && state.revision == receipt.after_revision
        {
            return state.document.as_ref().is_some_and(|document| {
                receipt
                    .nodes
                    .iter()
                    .all(|patch| document.nodes.get(&patch.after.id) == Some(&patch.after))
            });
        }
        if state.revision != receipt.before_revision
            || state
                .author_cursor
                .is_some_and(|cursor| cursor != receipt.before_cursor)
        {
            return false;
        }
        let Some(mut document) = state.document.take() else {
            return false;
        };
        // 这是单一所有者的呈现缓存；修补一个小字段时，
        // 不应复制完整 LayoutDocument 及其内联 Blueprint。
        if !receipt.nodes.is_empty() && Arc::get_mut(&mut document).is_none()
            || receipt.nodes.iter().any(|patch| {
                !patch.local_structure()
                    || document.nodes.get(&patch.before.id) != Some(&patch.before)
            })
        {
            state.document = Some(document);
            return false;
        }
        let State {
            preview,
            resources: AuthorResources { registry, .. },
            ..
        } = &mut *state;
        let projected = preview
            .as_mut()
            .is_some_and(|preview| preview.apply_property_receipt(receipt, registry).is_ok());
        if !projected {
            state.document = Some(document);
            // 样式适配或布局可能在部分设置已执行后失败。退役这份不完整呈现，
            // 已接受的作者根不受影响，Host 可从其精确来源重建。
            state.preview = None;
            state.error = Some("已接受，预览等待重新投影".into());
            return false;
        }
        state.note_inspector_receipt(&document, receipt);
        for patch in &receipt.nodes {
            Arc::get_mut(&mut document)
                .expect("exclusive presentation cache")
                .nodes
                .insert(patch.after.id, patch.after.clone());
        }
        state.document = Some(document);
        state.inspector_number_preview = None;
        state.revision = receipt.after_revision;
        state.author_cursor = Some(receipt.after_cursor);
        // 普通 UI 字段不改变 Plot 声明合同。
        if let Some((revision, _)) = state.plot.catalog.as_mut() {
            *revision = receipt.after_revision;
        }
        state.author_target_generation = state.author_target_generation.wrapping_add(1);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    pub(crate) fn bind_author_cursor(&self, cursor: Option<cell_project::ProjectEditCursor>) {
        self.state.borrow_mut().author_cursor = cursor;
    }
    pub fn apply_embedded_content_receipt(
        &self,
        receipt: &crate::UiEmbeddedContentReceipt,
    ) -> bool {
        let mut ids = std::collections::BTreeSet::new();
        if !receipt
            .nodes
            .iter()
            .all(|patch| patch.before.id == patch.after.id && ids.insert(patch.before.id))
        {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let after = state.author_cursor == Some(receipt.after_cursor)
            && state.revision == receipt.after_revision;
        if !after
            && (state.author_cursor != Some(receipt.before_cursor)
                || state.revision != receipt.before_revision)
        {
            return false;
        }
        let Some(mut document) = state.document.take() else {
            return false;
        };
        let graph = document
            .attachment
            .as_ref()
            .and_then(|attachment| attachment.inline_definition())
            .filter(|definition| definition.id == receipt.definition)
            .and_then(|definition| {
                definition
                    .graphs
                    .iter()
                    .find(|graph| graph.id == receipt.graph)
            });
        let valid = graph.is_some_and(|graph| {
            receipt.nodes.iter().all(|patch| {
                graph
                    .data
                    .nodes
                    .iter()
                    .find(|node| node.id == patch.before.id)
                    == Some(if after { &patch.after } else { &patch.before })
            })
        });
        if !valid || (!after && Arc::get_mut(&mut document).is_none()) {
            state.document = Some(document);
            return false;
        }
        if !after {
            state.set_inspector_draft(&[]);
            let document = Arc::get_mut(&mut document).expect("exclusive display");
            let ui_editor::blueprint_incremental::BehaviorSource::Inline { definition } =
                &mut document
                    .attachment
                    .as_mut()
                    .expect("checked attachment")
                    .source
            else {
                unreachable!()
            };
            let graph = definition
                .graphs
                .iter_mut()
                .find(|graph| graph.id == receipt.graph)
                .expect("checked graph");
            for patch in &receipt.nodes {
                *graph
                    .data
                    .nodes
                    .iter_mut()
                    .find(|node| node.id == patch.after.id)
                    .expect("checked node") = patch.after.clone();
            }
            let empty = crate::UiPropertyReceipt {
                project: receipt.project,
                asset: receipt.asset,
                project_revision: receipt.project_revision,
                before_revision: receipt.before_revision,
                after_revision: receipt.after_revision,
                before_cursor: receipt.before_cursor,
                after_cursor: receipt.after_cursor,
                nodes: Vec::new(),
            };
            // 作者预览仅提供 Plot 来源选择表单和控件，不编译或求值 Blueprint 函数；
            // 运行准备阶段独立读取当前 Project 来源。
            let State {
                preview,
                resources: AuthorResources { registry, .. },
                ..
            } = &mut *state;
            if preview
                .as_mut()
                .is_some_and(|preview| preview.apply_property_receipt(&empty, registry).is_err())
            {
                state.preview = None;
            }
            state.revision = receipt.after_revision;
            state.author_cursor = Some(receipt.after_cursor);
            if state
                .selected
                .and_then(|id| document.nodes.get(&id))
                .is_some_and(|node| node.tag == "Plot")
            {
                state.inspector.structure();
            }
            if let Some((revision, _)) = state.plot.catalog.as_mut() {
                *revision = receipt.after_revision;
            }
            state.epoch = state.epoch.wrapping_add(1);
        }
        state.document = Some(document);
        true
    }

    pub fn apply_font_receipt(&self, receipt: &crate::UiFontReceipt) -> bool {
        let mut s = self.state.borrow_mut();
        if s.revision == receipt.after_revision
            && s.document
                .as_ref()
                .is_some_and(|doc| receipt.patch.is_applied_to(doc))
        {
            return true;
        }
        if s.revision != receipt.before_revision {
            return false;
        }
        let Some(document) = s.document.take() else {
            return false;
        };
        if receipt.patch.validate(&document).is_err() {
            s.document = Some(document);
            return false;
        }
        let result = s
            .preview
            .as_mut()
            .ok_or_else(|| "missing preview".to_owned())
            .and_then(|preview| {
                preview
                    .apply_label_font_patch(
                        &document,
                        &receipt.patch,
                        receipt.before_revision,
                        receipt.after_revision,
                    )
                    .map_err(|e| e.to_string())
            });
        if result.is_err() {
            s.document = Some(document);
            return false;
        }
        s.inspector_number_preview = None;
        s.set_inspector_draft(&[]);
        let mut document = document;
        receipt
            .patch
            .apply(Arc::make_mut(&mut document))
            .expect("validated font patch");
        s.document = Some(document);
        if s.selected == Some(receipt.patch.target)
            || s.selected_nodes.contains(&receipt.patch.target)
        {
            s.inspector.record(UiInspectorChange::Fields(vec![
                "attribute.font-size".into(),
            ]));
        }
        s.revision = receipt.after_revision;
        s.author_target_generation = s.author_target_generation.wrapping_add(1);
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    pub fn set_document(&self, document: Option<Arc<LayoutDocument>>, revision: u64) {
        let mut s = self.state.borrow_mut();
        if s.revision == revision
            && match (&s.document, &document) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        {
            return;
        }
        s.note_inspector_document(document.as_deref());
        s.author_target_generation = s.author_target_generation.wrapping_add(1);
        s.author_cursor = None;
        s.plot.clear();
        s.epoch = s.epoch.wrapping_add(1);
        s.preview = None;
        s.preview_awaits_viewport = false;
        s.inspector_number_preview = None;
        s.canvas.pan_inertia.cancel();
        s.canvas.pan_bounce_velocity = Vec2::ZERO;
        s.canvas.pan_target = None;
        s.canvas.pan_dragging = false;
        s.preview_input.reset_for_document();
        s.error = None;
        if let Some(doc) = &document {
            mount_preview(&mut s, doc, revision);
        }
        s.document = document;
        s.revision = revision;
        if s.document.is_none() {
            s.chrome.inspector_name_input = None;
        }
        if s.selected.is_some_and(|id| {
            !s.document
                .as_ref()
                .is_some_and(|d| d.nodes.contains_key(&id))
        }) {
            s.selected = None;
        }
        let document = s.document.clone();
        s.selected_nodes.retain(|id| {
            document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(id))
        });
        if s.selected.is_none() {
            s.selected = s.selected_nodes.first().copied();
        }
    }
    /// 与所在 Workbench 场景共享测量及渲染资源。
    pub fn set_resources(&self, font: eui::SharedFontAtlas, images: eui::SharedImageAtlas) {
        let mut s = self.state.borrow_mut();
        if Rc::ptr_eq(&s.resources.font, &font) && Rc::ptr_eq(&s.resources.images, &images) {
            return;
        }
        s.resources.font = font;
        s.resources.images = images;
        s.preview_input.platform = eui::UiFrame::default();
        s.preview_input.completions.clear();
        s.epoch = s.epoch.wrapping_add(1);
        if let Some(doc) = s.document.clone() {
            let revision = s.revision;
            mount_preview(&mut s, &doc, revision);
        }
    }
    pub fn set_selection(&self, selected: Option<UiNodeId>) {
        self.set_selections(selected, selected.into_iter().collect());
    }
    pub fn set_selections(&self, primary: Option<UiNodeId>, mut nodes: Vec<UiNodeId>) {
        nodes.sort();
        nodes.dedup();
        let mut s = self.state.borrow_mut();
        if s.selected != primary || s.selected_nodes != nodes {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.inspector_number_preview = None;
            s.set_inspector_draft(&[]);
            s.inspector.structure();
            s.selected = primary;
            s.selected_nodes = nodes;
            s.chrome.inspector_name_input = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn set_read_only(&self, value: bool) {
        let mut s = self.state.borrow_mut();
        if s.read_only != value {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.read_only = value;
            if value {
                s.inspector_number_preview = None;
                s.set_inspector_draft(&[]);
            }
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn set_busy(&self, value: bool) {
        let mut s = self.state.borrow_mut();
        if s.busy != value {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.busy = value;
            if value && !s.inspector.pending_canvas() {
                if s.inspector_number_preview
                    .as_ref()
                    .is_some_and(|preview| !preview.submitted)
                {
                    s.inspector_number_preview = None;
                    s.chrome.canvas_paint_epoch = s.chrome.canvas_paint_epoch.wrapping_add(1);
                }
                s.set_inspector_draft(&[]);
            } else if !value
                && s.inspector_number_preview
                    .as_ref()
                    .is_some_and(|preview| preview.submitted)
            {
                s.inspector_number_preview = None;
                s.chrome.canvas_paint_epoch = s.chrome.canvas_paint_epoch.wrapping_add(1);
            }
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    /// 外部快照变化后通知保留式宿主。UiScene 在空闲帧会跳过树遍历，
    /// 因此共享状态变化需通过本入口传递。
    /// 未变投影不进入可变遍历，保留宿主缓存。
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids = self.state.borrow().chrome.view_ids.clone();
        for id in ids {
            if scene.with_widget(id, |w| w.is_dirty()).unwrap_or(false) {
                scene.with_widget_mut_preserving_structure(id, |_| {});
            }
        }
    }
    pub fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        let s = self.state.borrow();
        if s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Preview
            || !s.preview_input.focused
            || !s.preview_input.host_window_focused
            || s.canvas.bounds.width() <= 0.0
            || s.canvas.bounds.height() <= 0.0
        {
            return None;
        }
        let scene = s.preview.as_ref()?.scene();
        scene
            .clipboard_offer()
            .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot))
    }
    pub fn complete_clipboard(&self, completion: eui::ClipboardCompletion) -> bool {
        let mut s = self.state.borrow_mut();
        if !s
            .preview
            .as_ref()
            .is_some_and(|p| p.scene().clipboard_session() == completion.session)
        {
            return false;
        }
        s.preview_input.completions.push(completion);
        true
    }
    /// 外层焦点与输入变化全部处理后，取出平台效果。
    /// 运行用户动作保留在预览内部，不进入项目命令调度。
    pub fn merge_platform_frame(&self, frame: &mut eui::UiFrame) {
        let mut s = self.state.borrow_mut();
        let epoch_before = s.chrome.canvas_paint_epoch;
        let completions = std::mem::take(&mut s.preview_input.completions);
        let viewport = s.canvas.viewport;
        let active = s.preview_input.focused
            && s.preview_input.host_window_focused
            && s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Preview
            && s.canvas.bounds.width() > 0.0
            && s.canvas.bounds.height() > 0.0;
        if let Some(preview) = s.preview.as_mut()
            && !completions.is_empty()
        {
            preview.with_scene_mut(|scene| {
                for completion in completions {
                    scene.complete_clipboard(completion);
                }
            });
            if let Ok(inner) = preview.update(
                viewport,
                eui::UiInput {
                    window_focused: Some(active),
                    ..Default::default()
                },
            ) {
                s.collect_platform(inner);
            }
        }
        // 完成回调可能在外层绘制后改变内层网格；再安排一次绘制，
        // 随后保留式代际恢复为干净状态。
        frame.animations_active |= s.chrome.canvas_paint_epoch != epoch_before;
        frame
            .clipboard_requests
            .append(&mut s.preview_input.platform.clipboard_requests);
        frame
            .clipboard_reports
            .append(&mut s.preview_input.platform.clipboard_reports);
        if active {
            if let Some(cursor) = s.preview_input.platform.cursor_icon {
                frame.cursor_icon = Some(cursor);
            }
            frame.ime_position = s
                .preview_input
                .platform
                .ime_position
                .map(|point| s.canvas.origin + s.canvas.pan + point * s.canvas.zoom);
        }
    }
    pub fn drain_actions(&self) -> Vec<UiAuthorAction> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }
    pub fn geometry_generation(&self) -> Option<PreviewGeneration> {
        self.state
            .borrow()
            .preview
            .as_ref()?
            .geometry()
            .map(|g| g.generation)
    }
    pub fn set_error(&self, error: Option<String>) {
        let mut s = self.state.borrow_mut();
        if s.host_error != error {
            s.host_error = error;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
}
