use super::*;

pub(super) fn prepare_overlays(
    widget: &mut dyn Widget,
    scene_viewport: Rect,
    inherited_viewport: Rect,
) {
    let owner_viewport = match widget.overlay_descriptor().map(|overlay| overlay.kind) {
        Some(OverlayKind::Modal | OverlayKind::Drawer | OverlayKind::CustomModal)
        | Some(OverlayKind::Message | OverlayKind::CustomMessage)
        | Some(OverlayKind::DragPreview) => scene_viewport,
        _ => inherited_viewport,
    };
    widget.prepare_overlay(owner_viewport);

    let child_viewport = widget
        .hit_test_children_clip()
        .map(|clip| intersect_rect(inherited_viewport, clip))
        .unwrap_or(inherited_viewport);
    widget.visit_children_mut(&mut |child| prepare_overlays(child, scene_viewport, child_viewport));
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
    fn collect(widget: &dyn Widget, context: &[u32], overlays: &mut OverlayManager) {
        if !widget.visibility().is_visible() {
            return;
        }
        let mut child_context = context.to_vec();

        if let Some(descriptor) = widget.overlay_descriptor() {
            let path = overlays.register_descriptor(widget.id(), descriptor, context);
            if descriptor.creates_stacking_context {
                child_context = path;
            }
        }

        widget.visit_children(&mut |child| collect(child, &child_context, overlays));
    }

    let mut overlays = OverlayManager::default();
    collect(root, &[], &mut overlays);
    overlays.finish();
    overlays
}

pub(super) fn render_overlay_entry(
    root: &dyn Widget,
    entry: &OverlayEntry,
    renderer: &mut Renderer<'_>,
) {
    visit_widget(root, entry.owner, |widget| {
        if entry.portal {
            renderer.render_portal_widget(widget);
        } else {
            widget.render_overlay(renderer);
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
    let owner = overlays.topmost_blocking(position)?.owner;
    let hit_path = pointer_event_path(root, position);
    if hit_path.contains(&owner) {
        Some(hit_path)
    } else {
        overlay_owner_hit_path(root, index, owner, position)
            .or_else(|| index.active_path(owner).map(<[_]>::to_vec))
    }
}

pub(super) fn overlay_owner_hit_path(
    root: &dyn Widget,
    index: &WidgetTreeIndex,
    owner: WidgetId,
    position: Vec2,
) -> Option<Vec<WidgetId>> {
    let owner_path = index.active_path(owner)?;
    let relative =
        visit_widget_on_path(root, owner_path, |widget| hit_test_path(widget, position))??;
    let mut path = owner_path[..owner_path.len().saturating_sub(1)].to_vec();
    path.extend(relative);
    Some(path)
}

impl UiScene {
    /// 运行一次布局，并返回最终合成好的 Mesh
    pub fn render(&mut self, size: Vec2) -> SharedUiMesh {
        self.refresh_resource_dirtiness();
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
            self.last_size = Some(size);
        }
        if needs_layout {
            let font = self.font.clone();
            crate::widgets::widget::with_font_measurement_context(&font, || {
                self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if needs_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if needs_layout || tree.invalidation.needs_paint() {
            self.overlays = collect_overlay_manager(self.root.as_ref());
        }
        self.dirty |= tree.invalidation.needs_paint();
        self.render_after_layout()
    }

    /// Captures the current UI as one mesh per painted widget while retaining
    /// the widget parent/child relationships for diagnostics and DCC export.
    pub fn mesh_snapshot(&mut self, size: Vec2) -> UiMeshSnapshot {
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        if size_changed || tree_invalidation(self.root.as_ref()).needs_layout() {
            let font = self.font.clone();
            crate::widgets::widget::with_font_measurement_context(&font, || {
                self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.last_size = Some(size);
        }
        self.rebuild_widget_index();
        self.overlays = collect_overlay_manager(self.root.as_ref());

        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        let mut renderer = Renderer::new_with_widget_capture(&mut font, Some(&*images));
        renderer.set_portal_owners(portal_owners(&self.overlays));
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        renderer.render_widget(self.root.as_ref());
        renderer.pop_clip();

        for entry in self.overlays.entries() {
            visit_widget(self.root.as_ref(), entry.owner, |widget| {
                renderer.render_widget_part(widget, |renderer| {
                    render_overlay_entry(self.root.as_ref(), entry, renderer)
                });
            });
        }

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
        self.dirty |= !crate::renderer::mesh_sampling_current(
            &self.cached_mesh,
            self.font.borrow().texture_version(),
            Some(self.images.borrow().texture_version()),
        );
    }

    pub(super) fn render_after_layout(&mut self) -> SharedUiMesh {
        self.refresh_resource_dirtiness();
        if !self.dirty {
            self.last_base_mesh_reused = true;
            return Arc::clone(&self.cached_mesh);
        }

        let portal_owners = portal_owners(&self.overlays).collect::<HashSet<_>>();
        let base_dirty = crate::renderer::validate_mesh(
            &self.cached_mesh,
            self.font.borrow().texture_version(),
            Some(self.images.borrow().texture_version()),
        )
        .is_err()
            || self.cached_base_checkpoint.is_none()
            || portal_owners != self.cached_portal_owners
            || tree_invalidation_excluding(self.root.as_ref(), &portal_owners).needs_paint();
        self.last_base_mesh_reused = !base_dirty;
        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        if base_dirty {
            let mut renderer = Renderer::new(&mut font, Some(&*images));
            renderer.set_portal_owners(portal_owners.iter().copied());
            let viewport_clipped = self.last_size.is_some();
            if let Some(size) = self.last_size {
                renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
            }
            renderer.render_widget(self.root.as_ref());
            if viewport_clipped {
                renderer.pop_clip();
            }
            let base_mesh = renderer.into_mesh();
            self.cached_base_checkpoint = Some(base_mesh.checkpoint());
            self.cached_mesh = Arc::new(base_mesh);
        } else if let Some(checkpoint) = self.cached_base_checkpoint {
            Arc::make_mut(&mut self.cached_mesh).truncate(checkpoint);
        }

        if !self.overlays.entries().is_empty() {
            let mut renderer = Renderer::new(&mut font, Some(&*images));
            renderer.set_portal_owners(portal_owners.iter().copied());
            for entry in self.overlays.entries() {
                render_overlay_entry(self.root.as_ref(), entry, &mut renderer);
            }
            let overlay_mesh = renderer.into_mesh();
            crate::renderer::rebase_mesh(
                Arc::make_mut(&mut self.cached_mesh),
                font.texture_version(),
                Some(images.texture_version()),
            )
            .expect("base mesh was validated before composition");
            Arc::make_mut(&mut self.cached_mesh).append(&overlay_mesh);
        }

        crate::renderer::rebase_mesh(
            Arc::make_mut(&mut self.cached_mesh),
            font.texture_version(),
            Some(images.texture_version()),
        )
        .expect("base mesh was validated before composition");
        self.root.mark_clean();
        self.cached_portal_owners = portal_owners;
        self.dirty = false;
        Arc::clone(&self.cached_mesh)
    }
}
