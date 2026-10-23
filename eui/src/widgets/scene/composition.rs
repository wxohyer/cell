use super::*;

// These overlays are arranged against the scene viewport by prepare_overlay.
// A portal alone only defers painting and does not change its coordinate space.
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

/// Fixed overlays begin a scene coordinate space for painting, routed input and
/// platform caret geometry. Popups retain their owner's translated space.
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
    fn collect(
        widget: &dyn Widget,
        context: &[u32],
        translation: Vec2,
        inherited_hit_clip: Option<Rect>,
        overlays: &mut OverlayManager,
    ) {
        if !widget.visibility().is_visible() {
            return;
        }
        let mut child_context = context.to_vec();
        let translation = overlay_owner_translation(widget, translation);
        // Fixed overlays establish a new scene space, including their hit clip.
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
                child_context = path;
            }
        }

        // A normal hit must pass both every ancestor's bounds and its child clip.
        let owner_clip = translated_rect(widget.bounds(), translation);
        let child_hit_clip = inherited_hit_clip
            .map(|clip| intersect_rect(clip, owner_clip))
            .unwrap_or(owner_clip);
        let child_hit_clip = widget
            .hit_test_children_clip()
            .map(|clip| intersect_rect(child_hit_clip, translated_rect(clip, translation)))
            .unwrap_or(child_hit_clip);
        let child_translation = translation + widget.children_translation();
        widget.visit_children(&mut |child| {
            let translation = if child.layout_participation() == crate::LayoutParticipation::Overlay
            {
                translation
            } else {
                child_translation
            };
            collect(
                child,
                &child_context,
                translation,
                Some(child_hit_clip),
                overlays,
            )
        });
    }

    let mut overlays = OverlayManager::default();
    collect(root, &[], Vec2::ZERO, None, &mut overlays);
    overlays.finish();
    overlays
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
        // Detached popup hit testing may bypass ancestor clips. An opt-in
        // inline trigger must not expose its clipped/scroll-hidden children.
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
    /// Keep all root entry points on the same compatibility boundary.
    pub(super) fn arrange_root(&mut self, size: Vec2) {
        // Arrange can consume a container's Layout invalidation. The old base
        // still describes its previous geometry/visibility even if every
        // Widget becomes clean, so a real layout always retires that cache.
        self.cached_base_checkpoint = None;
        let rect = Rect::from_min_max(Vec2::ZERO, size);
        match self.root.layout_support() {
            crate::layout::LayoutSupport::Slot if self.root_slot_layout => {
                self.root.arrange_in_slot(rect)
            }
            _ => self.root.arrange(rect),
        }
    }

    /// 运行一次布局，并返回最终合成好的 Mesh
    pub fn render(&mut self, size: Vec2) -> SharedUiMesh {
        let service = self.font.borrow_mut().measurement_service();
        crate::widgets::widget::with_font_measurement_service_context(service, || {
            self.render_in_font_context(size)
        })
    }
    fn render_in_font_context(&mut self, size: Vec2) -> SharedUiMesh {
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
            self.arrange_root(size);
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if needs_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if needs_layout || tree.invalidation.needs_paint() {
            // Layout already prepared overlay geometry before indexing. A
            // paint-only change still needs one preparation pass of its own.
            if !needs_layout {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
            }
            self.overlays = collect_overlay_manager(self.root.as_ref());
        }
        self.dirty |= tree.invalidation.needs_paint();
        self.prepare_icons_after_layout();
        // Public commands can start asynchronous widget work and immediately
        // render its pending state. Painting cleans invalidation, so the next
        // idle update must already know which widgets still need advancement.
        self.active_widgets.clear();
        collect_active_widgets(self.root.as_ref(), &mut self.active_widgets);
        self.animations_active = !self.active_widgets.is_empty();
        self.render_after_layout(None)
    }

    /// Captures the current UI as one mesh per painted widget while retaining
    /// the widget parent/child relationships for diagnostics and DCC export.
    pub fn mesh_snapshot(&mut self, size: Vec2) -> UiMeshSnapshot {
        let service = self.font.borrow_mut().measurement_service();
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
            // The snapshot arranged the live Widget tree. Its previous final
            // mesh no longer qualifies for the same-size render fast path.
            self.dirty = true;
        }
        if !needs_layout {
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
        }
        self.rebuild_widget_index();
        self.overlays = collect_overlay_manager(self.root.as_ref());

        self.prepare_icons_after_layout();
        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        let mut renderer = Renderer::new_with_widget_capture(&mut font, Some(&*images));
        renderer.set_icons(&self.prepared_icons);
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
        self.dirty |= self.images.borrow().limits_revision() != self.observed_image_limits_revision;
        self.dirty |= self.icon_pending
            || self.icons.as_ref().is_some_and(|icons| {
                icons.borrow().stamp(self.icon_dpr) != self.prepared_icons.stamp
            });
        self.dirty |= !crate::renderer::mesh_sampling_current(
            &self.cached_mesh,
            self.font.borrow().texture_version(),
            Some(self.images.borrow().texture_version()),
        );
    }

    pub(super) fn prepare_icons_after_layout(&mut self) {
        self.observed_image_limits_revision = self.images.borrow().limits_revision();
        let Some(icons) = self.icons.clone() else {
            return;
        };
        let Some(size) = self.last_size else {
            return;
        };
        let requests = crate::IconRequestCollector::collect(
            self.root.as_ref(),
            Rect::from_min_max(Vec2::ZERO, size),
            self.icon_dpr,
        );
        let (prepared, pending) = icons
            .borrow_mut()
            .prepare(&requests, &mut self.images.borrow_mut());
        self.dirty |= prepared.stamp != self.prepared_icons.stamp;
        self.prepared_icons = prepared;
        self.icon_pending = pending;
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
                font: self.font.borrow().texture_version(),
                images: self.images.borrow().texture_version(),
                image_limits_revision: self.images.borrow().limits_revision(),
            },
            overlays_clean,
        )
    }

    pub(super) fn render_after_layout(
        &mut self,
        paint_owners: Option<&HashSet<WidgetId>>,
    ) -> SharedUiMesh {
        self.refresh_resource_dirtiness();
        if !self.dirty {
            self.last_base_mesh_reused = true;
            self.last_mesh_reused = true;
            return Arc::clone(&self.cached_mesh);
        }

        let portal_owners = portal_owners(&self.overlays).collect::<HashSet<_>>();
        // A handler can explicitly request repaint without retaining a dirty
        // flag. Respect its actual owner: Portal requests repaint only that
        // layer; a base/retired source conservatively retires the base cache.
        let explicit_paint = paint_owners.is_some_and(|owners| !owners.is_empty());
        let explicit_base_paint = paint_owners.is_some_and(|owners| {
            owners.iter().any(|owner| {
                self.widget_index
                    .active_path(*owner)
                    .is_none_or(|path| !path.iter().any(|id| portal_owners.contains(id)))
            })
        });
        let base_dirty = explicit_base_paint
            || crate::renderer::validate_mesh(
                &self.cached_mesh,
                self.font.borrow().texture_version(),
                Some(self.images.borrow().texture_version()),
            )
            .is_err()
            || self.cached_base_checkpoint.is_none()
            || self.cached_icon_stamp != self.prepared_icons.stamp
            || portal_owners != self.cached_portal_owners
            || tree_invalidation_excluding(self.root.as_ref(), &portal_owners).needs_paint();
        self.last_base_mesh_reused = !base_dirty;
        let (mut composition, overlays_clean) = self.final_composition_state();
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
            // Input routing may conservatively dirty the Scene without changing
            // any paint. Do not COW-clone/truncate a shared final mesh or paint
            // a static Portal again when its full composition is still valid.
            self.dirty = false;
            self.last_mesh_reused = true;
            return Arc::clone(&self.cached_mesh);
        }
        self.last_mesh_reused = false;
        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        if base_dirty {
            let mut renderer = Renderer::new(&mut font, Some(&*images));
            renderer.set_icons(&self.prepared_icons);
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
            renderer.set_icons(&self.prepared_icons);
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
        self.cached_icon_stamp = self.prepared_icons.stamp;
        composition.font = font.texture_version();
        composition.images = images.texture_version();
        self.cached_final_composition = Some(composition);
        self.dirty = false;
        Arc::clone(&self.cached_mesh)
    }
}
