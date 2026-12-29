use super::*;

// 这些浮层由 prepare_overlay 相对场景视口排列。
// Portal 本身只延迟绘制，不改变坐标空间。
fn overlay_uses_scene_viewport(kind: OverlayKind) -> bool {
    matches!(
        kind,
        OverlayKind::Modal
            | OverlayKind::Drawer
            | OverlayKind::CustomModal
            | OverlayKind::Message
            | OverlayKind::CustomMessage
    )
}

/// 固定浮层为绘制、路由输入和平台光标几何建立场景坐标空间；
/// Popup 保留拥有者的平移空间。
pub(super) fn overlay_owner_translation(widget: &dyn Widget, translation: Vec2) -> Vec2 {
    if widget
        .overlay_descriptor()
        .is_some_and(|overlay| overlay_uses_scene_viewport(overlay.kind))
    {
        Vec2::ZERO
    } else {
        translation
    }
}

fn translated_rect(rect: Rect, translation: Vec2) -> Rect {
    Rect::from_min_max(rect.min + translation, rect.max + translation)
}

pub(super) fn prepare_overlays(
    widget: &mut dyn Widget,
    scene_viewport: Rect,
    inherited_viewport: Rect,
) {
    fn prepare(
        widget: &mut dyn Widget,
        scene_viewport: Rect,
        inherited_viewport: Rect,
        translation: Vec2,
    ) {
        let kind = widget.overlay_descriptor().map(|overlay| overlay.kind);
        let fixed = kind.is_some_and(overlay_uses_scene_viewport);
        let translation = overlay_owner_translation(widget, translation);
        let inherited_viewport = if fixed {
            scene_viewport
        } else {
            inherited_viewport
        };
        let owner_viewport =
            if kind == Some(OverlayKind::DragPreview) || widget.overlay_escapes_parent_clip() {
                translated_rect(scene_viewport, -translation)
            } else {
                inherited_viewport
            };
        widget.prepare_overlay(owner_viewport);

        let children_translation = widget.children_translation();
        let child_viewport = widget
            .hit_test_children_clip()
            .map(|clip| intersect_rect(inherited_viewport, clip))
            .unwrap_or(inherited_viewport);
        let child_viewport = translated_rect(child_viewport, -children_translation);
        widget.visit_children_mut(&mut |child| {
            if child.layout_participation() == crate::LayoutParticipation::Overlay {
                prepare(child, scene_viewport, inherited_viewport, translation);
            } else {
                prepare(
                    child,
                    scene_viewport,
                    child_viewport,
                    translation + children_translation,
                );
            }
        });
    }
    prepare(widget, scene_viewport, inherited_viewport, Vec2::ZERO);
}

pub(super) fn intersect_rect(left: Rect, right: Rect) -> Rect {
    let min = Vec2::new(left.min.x.max(right.min.x), left.min.y.max(right.min.y));
    let max = Vec2::new(
        left.max.x.min(right.max.x).max(min.x),
        left.max.y.min(right.max.y).max(min.y),
    );
    Rect::from_min_max(min, max)
}

pub(super) fn collect_overlay_manager(root: &dyn Widget) -> OverlayManager {
    collect_overlays(root, None)
}

pub(super) fn collect_overlays_for_embedded_resize(
    root: &dyn Widget,
    surfaces: &mut crate::surface::UiSurfaces,
) -> OverlayManager {
    surfaces.begin_embedded_observation();
    collect_overlays(root, Some(surfaces))
}

fn collect_overlays(
    root: &dyn Widget,
    mut observation: Option<&mut crate::surface::UiSurfaces>,
) -> OverlayManager {
    fn collect(
        widget: &dyn Widget,
        context: &[u32],
        translation: Vec2,
        inherited_hit_clip: Option<Rect>,
        overlays: &mut OverlayManager,
        observation: &mut Option<&mut crate::surface::UiSurfaces>,
        (parent, ancestor_dirty): (Option<WidgetId>, bool),
    ) {
        let visibility = widget.visibility();
        if !visibility.is_visible() {
            return;
        }
        let mut owned_context = None;
        let translation = overlay_owner_translation(widget, translation);
        // 固定浮层建立新的场景空间，包括其命中裁剪。
        let inherited_hit_clip = if widget
            .overlay_descriptor()
            .is_some_and(|overlay| overlay_uses_scene_viewport(overlay.kind))
        {
            None
        } else {
            inherited_hit_clip
        };
        if let Some(mut descriptor) = widget.overlay_descriptor() {
            descriptor.bounds = translated_rect(descriptor.bounds, translation);
            let trigger = widget.overlay_trigger_bounds().map(|bounds| {
                let bounds = translated_rect(bounds, translation);
                inherited_hit_clip
                    .map(|clip| intersect_rect(bounds, clip))
                    .unwrap_or(bounds)
            });
            let path = overlays.register_descriptor_with_trigger(
                widget.id(),
                descriptor,
                context,
                trigger,
            );
            if descriptor.creates_stacking_context {
                owned_context = Some(path);
            }
        }
        let child_context: &[u32] = owned_context.as_deref().unwrap_or(context);

        // 普通命中必须同时通过每个祖先的边界与子节点裁剪。
        let bounds = widget.bounds();
        let owner_clip = translated_rect(bounds, translation);
        let child_hit_clip = inherited_hit_clip
            .map(|clip| intersect_rect(clip, owner_clip))
            .unwrap_or(owner_clip);
        let child_hit_clip = widget
            .hit_test_children_clip()
            .map(|clip| intersect_rect(child_hit_clip, translated_rect(clip, translation)))
            .unwrap_or(child_hit_clip);
        let local_child_translation = widget.children_translation();
        let child_translation = translation + local_child_translation;
        let (id, entered, ancestor_dirty) = if let Some(surfaces) = observation.as_deref_mut() {
            let id = widget.id();
            let dirty = widget.invalidation().needs_paint();
            let entered = surfaces.observe_embedded_widget(
                widget,
                crate::surface::SurfaceGeometry {
                    id,
                    parent,
                    bounds,
                    child_translation: local_child_translation,
                    visibility,
                    widget_type: widget.type_name(),
                },
                ancestor_dirty,
                dirty,
            );
            (
                Some(id),
                entered,
                ancestor_dirty || (dirty && widget.paint_affects_descendant_surfaces()),
            )
        } else {
            (None, false, false)
        };
        widget.visit_children(&mut |child| {
            let translation = if child.layout_participation() == crate::LayoutParticipation::Overlay
            {
                translation
            } else {
                child_translation
            };
            collect(
                child,
                child_context,
                translation,
                Some(child_hit_clip),
                overlays,
                observation,
                (id, ancestor_dirty),
            )
        });
        if entered && let (Some(id), Some(surfaces)) = (id, observation.as_deref_mut()) {
            surfaces.leave_embedded_surface(id);
        }
    }

    let mut overlays = OverlayManager::default();
    collect(
        root,
        &[],
        Vec2::ZERO,
        None,
        &mut overlays,
        &mut observation,
        (None, false),
    );
    overlays.finish();
    overlays
}

/// 遍历控件树收集所有脏绘制控件的屏幕逻辑像素边界（自动应用滚动平移与祖先裁剪）。
pub(super) fn collect_dirty_damage_rects(
    root: &dyn Widget,
    initial_translation: Vec2,
    viewport: Rect,
    dpr: f32,
    explicit_owners: Option<&HashSet<WidgetId>>,
    out: &mut Vec<Rect>,
) {
    fn walk(
        widget: &dyn Widget,
        translation: Vec2,
        clip: Rect,
        dpr: f32,
        explicit_owners: Option<&HashSet<WidgetId>>,
        out: &mut Vec<Rect>,
    ) {
        if !widget.visibility().is_visible() {
            return;
        }
        let translation = overlay_owner_translation(widget, translation);
        let id = widget.id();
        let is_dirty = widget.invalidation().needs_paint()
            || explicit_owners.is_some_and(|owners| owners.contains(&id));
        if is_dirty {
            let local = widget
                .surface_paint_bounds(dpr)
                .unwrap_or_else(|| widget.bounds());
            let translated = translated_rect(local, translation);
            let clipped = intersect_rect(translated, clip);
            if clipped.max.x > clipped.min.x + f32::EPSILON
                && clipped.max.y > clipped.min.y + f32::EPSILON
            {
                out.push(clipped);
            }
        }
        let local_child_tx = widget.children_translation();
        let child_clip = widget
            .hit_test_children_clip()
            .map(|c| intersect_rect(clip, translated_rect(c, translation)))
            .unwrap_or(clip);
        let child_tx = translation + local_child_tx;
        widget.visit_children(&mut |child| {
            let tx = if child.layout_participation() == crate::LayoutParticipation::Overlay {
                translation
            } else {
                child_tx
            };
            walk(child, tx, child_clip, dpr, explicit_owners, out);
        });
    }
    walk(root, initial_translation, viewport, dpr, explicit_owners, out);
}

pub(super) fn render_overlay_entry(
    root: &dyn Widget,
    entry: &OverlayEntry,
    renderer: &mut Renderer<'_>,
) {
    visit_widget(root, entry.owner, |widget| {
        let paint = |renderer: &mut Renderer<'_>| {
            if entry.portal {
                renderer.render_portal_widget(widget);
            } else {
                widget.render_overlay(renderer);
            }
        };
        let translation = widget
            .overlay_descriptor()
            .map(|descriptor| entry.bounds.min - descriptor.bounds.min)
            .unwrap_or(Vec2::ZERO);
        if translation == Vec2::ZERO {
            paint(renderer);
        } else {
            let viewport = renderer.clip_rect().unwrap_or(entry.bounds);
            renderer.render_translated_clipped(viewport, translation, paint);
        }
    });
}

pub(super) fn portal_owners(overlays: &OverlayManager) -> impl Iterator<Item = WidgetId> + '_ {
    overlays
        .entries()
        .iter()
        .filter(|entry| entry.portal)
        .map(|entry| entry.owner)
}

pub(super) fn blocking_overlay_path_from_manager(
    root: &dyn Widget,
    index: &WidgetTreeIndex,
    overlays: &OverlayManager,
    position: Vec2,
) -> Option<Vec<WidgetId>> {
    let entry = overlays.topmost_blocking(position)?;
    let owner = entry.owner;
    let hit_path = pointer_event_path(root, position);
    if hit_path.contains(&owner) {
        Some(hit_path)
    } else {
        overlay_owner_hit_path(root, index, entry, position)
            .or_else(|| index.active_path(owner).map(<[_]>::to_vec))
    }
}

pub(super) fn overlay_owner_hit_path(
    root: &dyn Widget,
    index: &WidgetTreeIndex,
    entry: &OverlayEntry,
    position: Vec2,
) -> Option<Vec<WidgetId>> {
    let owner_path = index.active_path(entry.owner)?;
    let relative = visit_widget_on_path(root, owner_path, |widget| {
        // 脱离正文的 Popup 命中可绕过祖先裁剪；
        // 显式启用的内联触发器不能因此暴露被裁剪或滚动隐藏的子输入。
        if widget.overlay_trigger_bounds().is_some()
            && !rect_contains(entry.bounds, position)
            && !entry.trigger_contains(position)
        {
            return None;
        }
        let translation = widget
            .overlay_descriptor()
            .map(|descriptor| entry.bounds.min - descriptor.bounds.min)
            .unwrap_or(Vec2::ZERO);
        hit_test_path_with_translation(widget, position, translation)
    })??;
    let mut path = owner_path[..owner_path.len().saturating_sub(1)].to_vec();
    path.extend(relative);
    Some(path)
}

impl UiScene {
    /// 全部根入口保持相同兼容边界。
    pub(super) fn arrange_root(&mut self, size: Vec2) {
        self.arrange_root_with_requests(size, Vec::new(), true);
    }

    pub(super) fn arrange_clean_embedded_root(&mut self, size: Vec2) {
        self.arrange_root_with_requests(size, Vec::new(), false);
    }

    pub(super) fn arrange_root_for(&mut self, size: Vec2, owners: &HashSet<WidgetId>) {
        let paths = owners
            .iter()
            .map(|owner| {
                self.widget_index
                    .all_path(*owner)
                    .unwrap_or_default()
                    .to_vec()
            })
            .collect();
        self.arrange_root_with_requests(size, paths, true);
    }

    fn arrange_root_with_requests(
        &mut self,
        size: Vec2,
        paths: Vec<Vec<WidgetId>>,
        scan_paint: bool,
    ) {
        self.surface_hit_revision = self.surface_hit_revision.wrapping_add(1);
        self.damage_full_repaint_pending = true;
        // arrange 可能消费容器 Layout 失效。即使所有 Widget 随后变干净，
        // 旧基础网格仍描述旧几何/可见性，因此实际布局必须退役该缓存。
        self.cached_base_checkpoint = None;
        if scan_paint && (self.surfaces.has_boundaries() || self.surfaces.tracks_embedded_paint()) {
            let before_layout = self.dirty_surface_owners();
            if self.surfaces.tracks_embedded_paint() {
                for owner in &before_layout {
                    log::debug!(target: "cell_ui_surface", "source before layout owner={owner:?}");
                }
            }
            self.surfaces.block_reuse(before_layout);
        }
        let rect = Rect::from_min_max(Vec2::ZERO, size);
        let dirty_subtrees = crate::layout::collect_subtree_layout_dirty(self.root.as_ref());
        crate::layout::with_layout_request_paths(paths, || {
            crate::layout::with_subtree_layout_dirty(dirty_subtrees, || {
                crate::layout::linear::with_linear_layout_plans(|| {
                    match self.root.layout_support() {
                        crate::layout::LayoutSupport::Slot if self.root_slot_layout => {
                            self.root.arrange_in_slot(rect)
                        }
                        _ => self.root.arrange(rect),
                    }
                });
            });
        });
    }

    /// 运行一次布局，并返回最终合成好的 Mesh
    /// 使用给定尺寸渲染当前场景，返回包含基础层与浮层的合并网格。
    pub fn render(&mut self, size: Vec2) -> SharedUiMesh {
        let (base, overlay) = self.render_split(size);
        let Some(overlay) = overlay else {
            return base;
        };
        if overlay.is_empty() && overlay.post_process.effects.is_empty() {
            return base;
        }
        let mut combined = (*base).clone();
        combined.append(&overlay);
        Arc::new(combined)
    }

    /// 使用给定尺寸渲染当前场景，返回独立的基础层与可选浮层网格（无基础层克隆）。
    pub fn render_split(&mut self, size: Vec2) -> (SharedUiMesh, Option<SharedUiMesh>) {
        let service = {
            let mut font = self.resources.font.borrow_mut();
            font.begin_frame();
            font.measurement_service()
        };
        let base = crate::widgets::widget::with_font_measurement_service_context(service, || {
            self.render_in_font_context(size)
        });
        (base, self.cached_overlay_mesh.clone())
    }
    fn render_in_font_context(&mut self, size: Vec2) -> SharedUiMesh {
        self.refresh_resource_dirtiness();
        self.dirty |= self.local_paint_deferred;
        // 先布局根节点，再根据脏标记决定是否重新遍历整棵树生成 Mesh。
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        if !size_changed && !self.dirty && !self.widget_index_dirty {
            self.last_base_mesh_reused = true;
            return Arc::clone(&self.cached_mesh);
        }
        let tree = summarize_tree(self.root.as_ref());
        let needs_layout = size_changed || tree.invalidation.needs_layout();
        if size_changed {
            self.dirty = true;
            self.damage_full_repaint_pending = true;
            self.last_size = Some(size);
        }
        if needs_layout {
            self.arrange_root(size);
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if needs_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if needs_layout || tree.invalidation.needs_paint() {
            // 布局已在索引前准备浮层几何；仅绘制变化仍需单独准备一次。
            if !needs_layout {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
            }
            self.overlays = collect_overlay_manager(self.root.as_ref());
        }
        self.dirty |= tree.invalidation.needs_paint();
        self.prepare_icons_after_layout();
        // 公开命令可启动异步控件工作并立即绘制其等待状态。
        // 绘制会清理失效，所以下次空闲更新前必须登记仍需推进的控件。
        self.active_widgets.clear();
        collect_active_widgets(self.root.as_ref(), &mut self.active_widgets);
        self.animations_active = !self.active_widgets.is_empty();
        self.render_after_layout(None)
    }

    /// 捕获当前 UI，每个已绘制控件对应一个网格，
    /// 并保留父子关系，供诊断和 DCC 导出。
    pub fn mesh_snapshot(&mut self, size: Vec2) -> UiMeshSnapshot {
        let service = self.resources.font.borrow_mut().measurement_service();
        crate::widgets::widget::with_font_measurement_service_context(service, || {
            self.mesh_snapshot_in_font_context(size)
        })
    }
    fn mesh_snapshot_in_font_context(&mut self, size: Vec2) -> UiMeshSnapshot {
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        let needs_layout = size_changed || tree_invalidation(self.root.as_ref()).needs_layout();
        if needs_layout {
            self.arrange_root(size);
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.last_size = Some(size);
            // 快照已排列活动 Widget 树，
            // 此前最终网格不再具备同尺寸 render 快速复用资格。
            self.dirty = true;
        }
        if !needs_layout {
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
        }
        self.rebuild_widget_index();
        self.overlays = collect_overlay_manager(self.root.as_ref());

        self.prepare_icons_after_layout();
        let mut font = self.resources.font.borrow_mut();
        let images = self.resources.images.borrow();
        let mut renderer = Renderer::new_with_widget_capture(&mut font, Some(&*images));
        renderer.set_icons(&self.resources.icon.prepared);
        renderer.set_portal_owners(portal_owners(&self.overlays));
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        renderer.render_widget(self.root.as_ref());
        renderer.pop_clip();

        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        for entry in self.overlays.entries() {
            visit_widget(self.root.as_ref(), entry.owner, |widget| {
                renderer.render_widget_part(widget, |renderer| {
                    render_overlay_entry(self.root.as_ref(), entry, renderer)
                });
            });
        }
        renderer.pop_clip();

        let (mesh, spans) = renderer.into_mesh_and_widget_spans();
        UiMeshSnapshot::from_capture(
            size,
            mesh,
            spans,
            font.texture_dimensions(),
            font.texture_data().to_vec(),
            images.texture_dimensions(),
            images.texture_data().to_vec(),
        )
    }

    pub(super) fn refresh_resource_dirtiness(&mut self) {
        self.dirty |= self.resources.images.borrow().limits_revision()
            != self.resources.observed_image_limits_revision;
        self.dirty |= self.resources.icon.pending
            || self.resources.icon.resources.as_ref().is_some_and(|icons| {
                icons.borrow().stamp(self.resources.icon.dpr) != self.resources.icon.prepared.stamp
            });
        self.dirty |= !crate::renderer::mesh_sampling_current(
            &self.cached_mesh,
            self.resources.font.borrow().texture_version(),
            Some(self.resources.images.borrow().texture_version()),
        );
        if self.surfaces.needs_resource_repaint(
            self.resources.font.borrow().texture_version(),
            self.resources.images.borrow().texture_version(),
            self.resources.paint_resource_revision,
        ) {
            self.mark_surface_composition_dirty(true);
        }
    }

    pub(super) fn prepare_icons_after_layout(&mut self) {
        let current_limits_revision = self.resources.images.borrow().limits_revision();
        let limits_changed =
            self.resources.observed_image_limits_revision != current_limits_revision;
        self.resources.observed_image_limits_revision = current_limits_revision;
        let Some(icons) = self.resources.icon.resources.clone() else {
            return;
        };
        let Some(size) = self.last_size else {
            return;
        };
        let source_stamp_changed =
            icons.borrow().stamp(self.resources.icon.dpr) != self.resources.icon.prepared.stamp;
        let viewport_changed = self.resources.icon.prepared_viewport != Some(size);
        // 静态帧（布局、内容、图标源和视口均未变化且无待续光栅）直接跳过全树图标收集。
        if !self.dirty
            && !self.resources.icon.pending
            && !limits_changed
            && !source_stamp_changed
            && !viewport_changed
            && self.resources.icon.prepared_once
        {
            return;
        }
        let requests = crate::IconRequestCollector::collect(
            self.root.as_ref(),
            Rect::from_min_max(Vec2::ZERO, size),
            self.resources.icon.dpr,
        );
        let (prepared, pending) = icons
            .borrow_mut()
            .prepare(&requests, &mut self.resources.images.borrow_mut());
        let icons_changed = prepared != self.resources.icon.prepared;
        self.dirty |= icons_changed;
        if icons_changed {
            self.resources.paint_resource_revision =
                self.resources.paint_resource_revision.wrapping_add(1);
            if self.surfaces.has_boundaries() {
                self.mark_surface_composition_dirty(true);
            }
        }
        self.resources.icon.prepared = prepared;
        self.resources.icon.prepared_viewport = Some(size);
        self.resources.icon.prepared_once = true;
        self.resources.icon.pending = pending;
    }

    fn final_composition_state(&self) -> (FinalCompositionState, bool) {
        let mut overlays_clean = true;
        let overlays = self
            .overlays
            .entries()
            .iter()
            .map(|entry| {
                let state = self.widget_index.active_path(entry.owner).and_then(|path| {
                    visit_widget_on_path(self.root.as_ref(), path, |widget| {
                        let summary = summarize_tree(widget);
                        overlays_clean &=
                            !summary.invalidation.needs_paint() && !summary.needs_frame;
                        widget.overlay_descriptor()
                    })
                });
                if state.is_none() {
                    overlays_clean = false;
                }
                (entry.clone(), state.flatten())
            })
            .collect();
        (
            FinalCompositionState {
                overlays,
                focused: self.focus.current(),
                focus_visible: self.is_focus_visible(),
                window_focused: self.window_focused,
                focus_scope: self.focus.active_scope(),
                focus_roots: self.focus.active_roots().map(<[_]>::to_vec),
                keyboard_overlay: self.overlay_keyboard_owner,
                font: self.resources.font.borrow().texture_version(),
                images: self.resources.images.borrow().texture_version(),
                image_limits_revision: self.resources.images.borrow().limits_revision(),
            },
            overlays_clean,
        )
    }

    pub(super) fn render_after_layout(
        &mut self,
        paint_owners: Option<&HashSet<WidgetId>>,
    ) -> SharedUiMesh {
        self.scroll_transform_state.last_transform_only = false;
        self.refresh_resource_dirtiness();
        self.dirty |= std::mem::take(&mut self.local_paint_deferred);
        if !self.dirty {
            self.last_base_mesh_reused = true;
            self.last_mesh_reused = true;
            self.last_damage = DamageReport::default();
            return Arc::clone(&self.cached_mesh);
        }

        let mut portal_owners = std::mem::take(&mut self.portal_owners_scratch);
        portal_owners.clear();
        portal_owners.extend(self::portal_owners(&self.overlays));
        self.publish_embedded_paint_changes(paint_owners, &portal_owners, false);
        // 处理器可显式请求重绘而不保留脏标记。
        // 尊重实际拥有者：Portal 只重绘该层；基础/已退役来源保守地退役基础缓存。
        let explicit_paint = paint_owners.is_some_and(|owners| !owners.is_empty());
        let explicit_base_paint = paint_owners.is_some_and(|owners| {
            owners.iter().any(|owner| {
                self.widget_index
                    .active_path(*owner)
                    .is_none_or(|path| !path.iter().any(|id| portal_owners.contains(id)))
            })
        });
        let (mut composition, overlays_clean) = self.final_composition_state();
        let subtree_exports = self.surfaces.has_subtree_export(self.root.id());
        let exported_overlay_dirty = subtree_exports
            && (!overlays_clean
                || self
                    .cached_final_composition
                    .as_ref()
                    .is_none_or(|saved| saved.overlays != composition.overlays));
        let base_dirty = explicit_base_paint
            || exported_overlay_dirty
            || self.surface_composition_dirty
            || crate::renderer::validate_mesh(
                &self.cached_base_mesh,
                self.resources.font.borrow().texture_version(),
                Some(self.resources.images.borrow().texture_version()),
            )
            .is_err()
            || self.cached_base_checkpoint.is_none()
            || self.resources.icon.cached_stamp != self.resources.icon.prepared.stamp
            || portal_owners != self.cached_portal_owners
            || tree_invalidation_excluding(self.root.as_ref(), &portal_owners).needs_paint();
        self.last_base_mesh_reused = !base_dirty;
        if !base_dirty
            && !explicit_paint
            && overlays_clean
            && self.cached_final_composition.as_ref() == Some(&composition)
            && crate::renderer::mesh_sampling_current(
                &self.cached_mesh,
                composition.font,
                Some(composition.images),
            )
        {
            // 输入路由可能保守标脏而未改变绘制。完整组合仍有效时，
            // 不对共享最终网格执行写时复制/截断，也不重新绘制静态 Portal。
            self.dirty = false;
            self.last_mesh_reused = true;
            portal_owners.clear();
            self.portal_owners_scratch = portal_owners;
            return Arc::clone(&self.cached_mesh);
        }
        if base_dirty
            && !self.surface_composition_dirty
            && !exported_overlay_dirty
            && overlays_clean
            && self.cached_base_checkpoint.is_some()
            && self.cached_final_composition.as_ref() == Some(&composition)
            && self.resources.icon.cached_stamp == self.resources.icon.prepared.stamp
            && portal_owners == self.cached_portal_owners
            && !self.scroll_transform_state.is_empty()
            && crate::renderer::mesh_sampling_current(
                &self.cached_base_mesh,
                composition.font,
                Some(composition.images),
            )
            && self.try_apply_scroll_transform_fast_path(paint_owners)
        {
            self.root.mark_clean();
            self.dirty = false;
            self.last_base_mesh_reused = true;
            self.last_mesh_reused = true;
            self.scroll_transform_state.last_transform_only = true;
            // Pure scroll updates GPU transform slots; conservatively report full_repaint
            // for any viewport-level scissor pass since the scrolled viewport moved.
            self.last_damage = DamageReport {
                full_repaint: true,
                rects: Vec::new(),
            };
            portal_owners.clear();
            self.portal_owners_scratch = portal_owners;
            return Arc::clone(&self.cached_mesh);
        }
        let overlays_changed = self
            .cached_final_composition
            .as_ref()
            .is_none_or(|saved| saved.overlays != composition.overlays);
        let focus_or_res_changed = self.cached_final_composition.as_ref().is_none_or(|saved| {
            saved.focused != composition.focused
                || saved.focus_visible != composition.focus_visible
                || saved.window_focused != composition.window_focused
                || saved.focus_scope != composition.focus_scope
                || saved.focus_roots != composition.focus_roots
                || saved.keyboard_overlay != composition.keyboard_overlay
                || saved.font != composition.font
                || saved.images != composition.images
                || saved.image_limits_revision != composition.image_limits_revision
        });
        let full_damage_forced = self.damage_full_repaint_pending
            || self.surface_composition_dirty
            || exported_overlay_dirty
            || overlays_changed
            || focus_or_res_changed
            || self.cached_base_checkpoint.is_none()
            || self.resources.icon.cached_stamp != self.resources.icon.prepared.stamp
            || portal_owners != self.cached_portal_owners;
        let next_damage = if full_damage_forced {
            DamageReport {
                full_repaint: true,
                rects: Vec::new(),
            }
        } else if let Some(size) = self.last_size {
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            let dpr = self.surfaces.pixel_scale(self.resources.icon.dpr);
            let mut raw = Vec::new();
            collect_dirty_damage_rects(
                self.root.as_ref(),
                Vec2::ZERO,
                viewport,
                dpr,
                paint_owners,
                &mut raw,
            );
            if raw.is_empty() && base_dirty {
                DamageReport {
                    full_repaint: true,
                    rects: Vec::new(),
                }
            } else {
                merge_damage_rects(raw, viewport, DAMAGE_SHADOW_MARGIN_PX, MAX_DAMAGE_RECTS)
            }
        } else {
            DamageReport {
                full_repaint: true,
                rects: Vec::new(),
            }
        };
        self.last_damage = next_damage;
        self.damage_full_repaint_pending = false;
        self.last_mesh_reused = false;
        if base_dirty {
            let resource_bindings_changed =
                self.resources.icon.cached_stamp != self.resources.icon.prepared.stamp;
            let portals_changed = portal_owners != self.cached_portal_owners;
            if portals_changed {
                self.surface_hit_revision = self.surface_hit_revision.wrapping_add(1);
            }
            if resource_bindings_changed || portals_changed {
                if self.surfaces.has_boundaries() {
                    log::debug!(target: "cell_ui_surface",
                        "shared paint invalidation resource_bindings_changed={resource_bindings_changed} portals_changed={portals_changed}");
                }
                self.surfaces.block_all_reuse();
            }
            if let Some(owners) = paint_owners {
                for owner in owners {
                    if !portal_owners.contains(owner) {
                        self.block_surface_reuse_for(*owner);
                    }
                }
            }
            self.surfaces.begin_frame();
        }
        let mut font = self.resources.font.borrow_mut();
        let images = self.resources.images.borrow();
        let surface_dpr = self.surfaces.pixel_scale(self.resources.icon.dpr);
        if base_dirty {
            if self.surfaces.tracks_embedded_paint() {
                log::debug!(target: "cell_ui_surface", "source paint built root={:?}", self.root.id());
            }
            let root = self.root.as_ref();
            let index = &self.widget_index;
            let overlays = &self.overlays;
            let paint_exported_overlays = |owner, renderer: &mut Renderer<'_>| {
                let Some(owner_path) = index.active_path(owner) else {
                    return;
                };
                for entry in overlays.entries() {
                    if index
                        .active_path(entry.owner)
                        .is_some_and(|path| path.starts_with(owner_path))
                    {
                        render_overlay_entry(root, entry, renderer);
                    }
                }
            };
            let mut renderer = Renderer::new(&mut font, Some(&*images));
            renderer.set_icons(&self.resources.icon.prepared);
            renderer.set_paint_resource_revision(self.resources.paint_resource_revision);
            renderer.set_portal_owners(portal_owners.iter().copied());
            let viewport_clipped = self.last_size.is_some();
            if let Some(size) = self.last_size {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                renderer.push_clip(viewport);
                let root_export = self
                    .surfaces
                    .local_registration(self.root.id())
                    .filter(|registration| registration.exported)
                    .map(|registration| registration.owner);
                renderer.set_surfaces(&mut self.surfaces, viewport, surface_dpr, root_export);
            }
            if subtree_exports && !overlays.entries().is_empty() {
                renderer.set_surface_overlay_paint(&paint_exported_overlays);
            }
            let base_device_scale = renderer.paint_device_scale();
            renderer.render_widget(self.root.as_ref());
            if viewport_clipped {
                renderer.pop_clip();
            }
            let (base_mesh, export_mesh, transform_bindings) =
                renderer.into_surface_meshes_and_transforms();
            self.scroll_transform_state
                .reset(transform_bindings, base_device_scale);
            self.surfaces.set_root_export_base(export_mesh);
            self.cached_base_checkpoint = Some(base_mesh.checkpoint());
            self.cached_base_mesh = Arc::new(base_mesh);
        }

        let mut scroll_transform_state = &mut self.scroll_transform_state;
        let rebased_or_rebuilt = |cached_base_mesh: &mut SharedUiMesh,
                                  cached_base_checkpoint: &mut Option<cell_graphics::UiMeshCheckpoint>,
                                  surfaces: &mut crate::surface::UiSurfaces,
                                  font: &mut crate::FontAtlas,
                                  images: &_,
                                  font_version: crate::texture_state::TextureVersion,
                                  image_version: Option<crate::texture_state::TextureVersion>,
                                  scroll_transform_state: &mut ScrollTransformState|
         -> bool {
            if crate::renderer::mesh_sampling_current(cached_base_mesh, font_version, image_version) {
                return false;
            }
            if crate::renderer::rebase_mesh(
                Arc::make_mut(cached_base_mesh),
                font_version,
                image_version,
            )
            .is_ok()
            {
                return true;
            }
            // Mid-frame LRU glyph eviction can advance `content_epoch` while reusing
            // `cached_base_mesh`. Rebuild the base layer cleanly against the latest
            // font atlas epoch instead of panicking.
            let mut renderer = Renderer::new(font, Some(images));
            renderer.set_icons(&self.resources.icon.prepared);
            renderer.set_paint_resource_revision(self.resources.paint_resource_revision);
            renderer.set_portal_owners(portal_owners.iter().copied());
            let viewport_clipped = self.last_size.is_some();
            if let Some(size) = self.last_size {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                renderer.push_clip(viewport);
                let root_export = surfaces
                    .local_registration(self.root.id())
                    .filter(|registration| registration.exported)
                    .map(|registration| registration.owner);
                renderer.set_surfaces(surfaces, viewport, surface_dpr, root_export);
            }
            let base_device_scale = renderer.paint_device_scale();
            renderer.render_widget(self.root.as_ref());
            if viewport_clipped {
                renderer.pop_clip();
            }
            let (rebuilt_base, export_mesh, transform_bindings) =
                renderer.into_surface_meshes_and_transforms();
            scroll_transform_state.reset(transform_bindings, base_device_scale);
            surfaces.set_root_export_base(export_mesh);
            *cached_base_checkpoint = Some(rebuilt_base.checkpoint());
            *cached_base_mesh = Arc::new(rebuilt_base);
            true
        };

        let mut exported_overlays = None;
        if !self.overlays.entries().is_empty() {
            let mut renderer = Renderer::new(&mut font, Some(&*images));
            renderer.set_icons(&self.resources.icon.prepared);
            renderer.set_paint_resource_revision(self.resources.paint_resource_revision);
            renderer.set_portal_owners(portal_owners.iter().copied());
            let viewport_clipped = self.last_size.is_some();
            if let Some(size) = self.last_size {
                renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
            }
            for entry in self.overlays.entries() {
                render_overlay_entry(self.root.as_ref(), entry, &mut renderer);
            }
            if viewport_clipped {
                renderer.pop_clip();
            }
            let overlay_mesh = renderer.into_mesh();
            let font_version = font.texture_version();
            let image_version = Some(images.texture_version());
            let rebased_base = rebased_or_rebuilt(
                &mut self.cached_base_mesh,
                &mut self.cached_base_checkpoint,
                &mut self.surfaces,
                &mut font,
                &*images,
                font_version,
                image_version,
                &mut scroll_transform_state,
            );
            if overlay_mesh.is_empty() && overlay_mesh.post_process.effects.is_empty() {
                self.cached_overlay_mesh = None;
                self.cached_mesh = Arc::clone(&self.cached_base_mesh);
            } else if self.split_mesh_output {
                let shared_overlay = Arc::new(overlay_mesh);
                self.cached_overlay_mesh = Some(Arc::clone(&shared_overlay));
                self.cached_mesh = Arc::clone(&self.cached_base_mesh);
                exported_overlays = Some(shared_overlay);
            } else {
                self.cached_overlay_mesh = None;
                // Only reuse cached_mesh storage in place when it already holds the
                // current un-rebased base mesh and is uniquely owned by the scene.
                let reused_buffer = if !base_dirty
                    && !rebased_base
                    && !Arc::ptr_eq(&self.cached_mesh, &self.cached_base_mesh)
                    && let Some(checkpoint) = self.cached_base_checkpoint
                    && let Some(cached) = Arc::get_mut(&mut self.cached_mesh)
                {
                    cached.truncate(checkpoint);
                    cached.append(&overlay_mesh);
                    true
                } else {
                    false
                };
                if !reused_buffer {
                    let mut composed = (*self.cached_base_mesh).clone();
                    composed.append(&overlay_mesh);
                    self.cached_mesh = Arc::new(composed);
                }
                exported_overlays = Some(Arc::new(overlay_mesh));
            }
        } else {
            let font_version = font.texture_version();
            let image_version = Some(images.texture_version());
            let _ = rebased_or_rebuilt(
                &mut self.cached_base_mesh,
                &mut self.cached_base_checkpoint,
                &mut self.surfaces,
                &mut font,
                &*images,
                font_version,
                image_version,
                &mut scroll_transform_state,
            );
            self.cached_overlay_mesh = None;
            self.cached_mesh = Arc::clone(&self.cached_base_mesh);
        }
        self.root.mark_clean();
        std::mem::swap(&mut self.cached_portal_owners, &mut portal_owners);
        portal_owners.clear();
        self.portal_owners_scratch = portal_owners;
        self.resources.icon.cached_stamp = self.resources.icon.prepared.stamp;
        composition.font = font.texture_version();
        composition.images = images.texture_version();
        if font.last_error().is_none()
            && let Some(size) = self.last_size
        {
            self.surfaces.capture_root_export(
                self.root.id(),
                Rect::from_min_max(Vec2::ZERO, size),
                surface_dpr,
                &self.cached_mesh,
                exported_overlays.as_deref(),
                composition.font,
                composition.images,
                self.resources.paint_resource_revision,
            );
        }
        self.surfaces
            .finish_frame(composition.font, composition.images);
        if base_dirty {
            self.surface_composition_dirty = false;
        }
        self.cached_final_composition = Some(composition);
        self.dirty = false;
        Arc::clone(&self.cached_mesh)
    }

    fn try_apply_scroll_transform_fast_path(
        &mut self,
        paint_owners: Option<&HashSet<WidgetId>>,
    ) -> bool {
        if let Some(owners) = paint_owners
            && owners
                .iter()
                .any(|owner| !self.scroll_transform_state.owners.contains(owner))
        {
            return false;
        }
        let current_scale = self.resources.font.borrow().scale_factor();
        if (current_scale - self.scroll_transform_state.device_scale).abs() > f32::EPSILON {
            return false;
        }

        // Verify no widget outside the tracked scroll owners is dirty or needs layout.
        fn tree_scroll_only_dirty(
            widget: &dyn Widget,
            owners: &HashSet<WidgetId>,
            dirty_owners: &mut HashSet<WidgetId>,
        ) -> bool {
            let inv = widget.invalidation();
            if inv.needs_layout() {
                return false;
            }
            if inv.needs_paint() {
                let id = widget.id();
                if !owners.contains(&id) {
                    return false;
                }
                dirty_owners.insert(id);
            }
            let mut ok = true;
            widget.visit_children(&mut |child| {
                if ok && !tree_scroll_only_dirty(child, owners, dirty_owners) {
                    ok = false;
                }
            });
            ok
        }

        let mut dirty_owners: HashSet<WidgetId> = HashSet::new();
        if !tree_scroll_only_dirty(
            self.root.as_ref(),
            &self.scroll_transform_state.owners,
            &mut dirty_owners,
        ) || dirty_owners.is_empty()
        {
            return false;
        }

        let mut snapshot_cache: HashMap<WidgetId, crate::layout::panel::ScrollTransformSnapshot> =
            HashMap::new();
        for &owner in &self.scroll_transform_state.owners {
            let snapshot = self.with_widget(owner, |widget| {
                if let Some(sv) = widget.as_any().downcast_ref::<crate::widgets::ScrollView>() {
                    Some(sv.scroll_transform_snapshot())
                } else {
                    widget
                        .as_any()
                        .downcast_ref::<crate::layout::panel::Panel>()
                        .map(crate::layout::panel::Panel::scroll_transform_snapshot)
                }
            });
            let Some(Some(snapshot)) = snapshot else {
                return false;
            };
            if dirty_owners.contains(&owner) && !snapshot.scroll_only_dirty {
                return false;
            }
            snapshot_cache.insert(owner, snapshot);
        }

        // Validate every binding and collect slot deltas.
        let mut updates: Vec<(u32, cell_graphics::UiTransformSlot)> = Vec::new();
        let mut content_checked: HashSet<WidgetId> = HashSet::new();
        let mut thumb_checked: HashSet<(WidgetId, bool)> = HashSet::new();
        for binding in &self.scroll_transform_state.bindings {
            let Some(snapshot) = snapshot_cache.get(&binding.owner) else {
                return false;
            };
            match binding.kind {
                crate::renderer::ScrollTransformBindingKind::Content {
                    baked_delta,
                    overscan,
                    viewport,
                } => {
                    if snapshot.viewport != viewport {
                        return false;
                    }
                    let new_delta =
                        crate::layout::panel::snap_scroll_delta(snapshot.offset, current_scale);
                    let shift = new_delta - baked_delta;
                    if shift.x.abs() > overscan.x + f32::EPSILON
                        || shift.y.abs() > overscan.y + f32::EPSILON
                    {
                        return false;
                    }
                    content_checked.insert(binding.owner);
                    updates.push((
                        binding.slot_id,
                        cell_graphics::UiTransformSlot::translation(shift.x, shift.y),
                    ));
                }
                crate::renderer::ScrollTransformBindingKind::ScrollbarThumb { axis, baked } => {
                    let is_vertical = axis == crate::layout::panel::ScrollAxis::Vertical;
                    thumb_checked.insert((binding.owner, is_vertical));
                    let current = if is_vertical {
                        snapshot.vertical_thumb
                    } else {
                        snapshot.horizontal_thumb
                    };
                    let Some(current) = current else {
                        return false;
                    };
                    if (current.opacity - baked.opacity).abs() > 1.0e-3
                        || current.hovered != baked.hovered
                        || current.pressed != baked.pressed
                        || (current.size.x - baked.size.x).abs() > 1.0e-2
                        || (current.size.y - baked.size.y).abs() > 1.0e-2
                    {
                        return false;
                    }
                    let shift = current.origin - baked.origin;
                    updates.push((
                        binding.slot_id,
                        cell_graphics::UiTransformSlot::translation(shift.x, shift.y),
                    ));
                }
            }
        }
        // Every tracked scroll owner must have a validated Content binding;
        // otherwise a standalone ScrollbarThumb slot would move while content stays frozen.
        if self
            .scroll_transform_state
            .owners
            .iter()
            .any(|owner| !content_checked.contains(owner))
        {
            return false;
        }
        // If a scrollbar became visible since the last full bake, rebuild so it gets drawn.
        for (&owner, snapshot) in &snapshot_cache {
            if snapshot.vertical_thumb.is_some() && !thumb_checked.contains(&(owner, true)) {
                return false;
            }
            if snapshot.horizontal_thumb.is_some() && !thumb_checked.contains(&(owner, false)) {
                return false;
            }
        }

        for (slot_id, slot) in updates {
            let prev = self
                .scroll_transform_state
                .last_sent
                .get(&slot_id)
                .copied()
                .unwrap_or(cell_graphics::UiTransformSlot::IDENTITY);
            if prev != slot {
                self.scroll_transform_state.last_sent.insert(slot_id, slot);
                self.scroll_transform_state
                    .pending_updates
                    .push((slot_id, slot));
            }
        }
        true
    }

    fn dirty_surface_owners(&self) -> Vec<WidgetId> {
        self.surfaces
            .owners()
            .filter(|owner| {
                (self.surfaces.tracks_embedded_paint()
                    && self.dirty_surface_ancestor(*owner).is_some())
                    || self
                        .with_widget(*owner, |widget| tree_invalidation(widget).needs_paint())
                        .unwrap_or(true)
            })
            .collect()
    }

    fn dirty_surface_ancestor(&self, owner: WidgetId) -> Option<(WidgetId, &'static str)> {
        let Some(path) = self.widget_index.all_path(owner) else {
            return Some((owner, "unknown path"));
        };
        path.iter().rev().skip(1).find_map(|ancestor| {
            let widget_type = self
                .with_widget(*ancestor, |widget| {
                    (widget.paint_affects_descendant_surfaces()
                        && widget.invalidation().needs_paint())
                    .then(|| widget.type_name())
                })
                .unwrap_or(Some("unknown widget"))?;
            Some((*ancestor, widget_type))
        })
    }

    fn publish_embedded_paint_changes(
        &mut self,
        paint_owners: Option<&HashSet<WidgetId>>,
        portal_owners: &HashSet<WidgetId>,
        observed_in_overlay_walk: bool,
    ) {
        if !self.surfaces.tracks_embedded_paint() {
            return;
        }
        if self.cached_portal_owners != *portal_owners
            || self.resources.icon.cached_stamp != self.resources.icon.prepared.stamp
        {
            self.surfaces.block_all_reuse();
        }
        if let Some(paint_owners) = paint_owners {
            for &owner in paint_owners {
                log::debug!(target: "cell_ui_surface", "source explicit paint owner={owner:?}");
                self.block_surface_reuse_for(owner);
            }
        }
        if observed_in_overlay_walk {
            self.surfaces.publish_embedded_observation();
            return;
        }
        let observations = self.surfaces.owners().map(|owner| {
            let ancestor_dirty = self.dirty_surface_ancestor(owner);
            if let Some((ancestor, widget_type)) = ancestor_dirty {
                log::debug!(target: "cell_ui_surface", "source ancestor paint owner={owner:?} ancestor={ancestor:?} widget={widget_type}");
            }
            let (geometry, dirty) = self.with_widget(owner, |widget| {
                let mut geometry = Vec::new();
                let state = crate::renderer::collect_surface_geometry(widget, None, &mut geometry);
                log::debug!(target: "cell_ui_surface", "source geometry walk owner={owner:?} widgets={}", geometry.len());
                if let Some((dirty, widget_type)) = state.dirty_widget {
                    log::debug!(target: "cell_ui_surface", "source subtree paint owner={owner:?} dirty={dirty:?} widget={widget_type}");
                }
                (if state.animated { None } else { Some(geometry) }, state.dirty_widget.is_some())
            }).unwrap_or((None, true));
            (owner, geometry, ancestor_dirty.is_some() || dirty)
        }).collect();
        self.surfaces.publish_embedded_paint_changes(observations);
    }

    pub(super) fn defer_embedded_paint(
        &mut self,
        paint_owners: Option<&HashSet<WidgetId>>,
        observed_in_overlay_walk: bool,
    ) {
        self.last_mesh_reused = !self.dirty;
        self.last_base_mesh_reused = !self.dirty;
        if !self.dirty {
            return;
        }
        let mut portal_owners = std::mem::take(&mut self.portal_owners_scratch);
        portal_owners.clear();
        portal_owners.extend(self::portal_owners(&self.overlays));
        self.publish_embedded_paint_changes(paint_owners, &portal_owners, observed_in_overlay_walk);
        self.root.mark_clean();
        std::mem::swap(&mut self.cached_portal_owners, &mut portal_owners);
        portal_owners.clear();
        self.portal_owners_scratch = portal_owners;
        self.resources.icon.cached_stamp = self.resources.icon.prepared.stamp;
        self.cached_base_checkpoint = None;
        self.surfaces.begin_frame();
        self.surfaces.finish_frame(
            self.resources.font.borrow().texture_version(),
            self.resources.images.borrow().texture_version(),
        );
        self.surface_composition_dirty = false;
        self.dirty = false;
        self.local_paint_deferred = true;
        log::debug!(target: "cell_ui_surface", "source paint deferred root={:?}", self.root.id());
    }
}
