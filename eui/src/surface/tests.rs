use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use math::Color32;

use super::*;
use crate::{
    Align, DeclarativeUi, FontAtlas, HBox, OverlayDescriptor, OverlayKind, OverlayPanel,
    OverlayPointerPolicy, OverlaySlot, PointerState, Renderer, SizeBox, StyleSheet, UiActionKind,
    UiDocument, UiInput, UiScene, Visibility, Widget, WidgetFactoryRegistry, WidgetInvalidation,
    WidgetVisibility,
};

struct PaintProbe {
    id: WidgetId,
    rect: Rect,
    color: Color32,
    dirty: bool,
    renders: Rc<Cell<u32>>,
    geometry_reads: Rc<Cell<u32>>,
    external: Option<ExternalImageId>,
    embedded: Option<Rc<RefCell<UiScene>>>,
    portal: bool,
    paint_bounds_known: bool,
    overflow: Option<Rect>,
}

impl PaintProbe {
    fn new() -> Self {
        Self {
            id: WidgetId::new_v4(),
            rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            color: Color32::from_rgb(17, 81, 137),
            dirty: true,
            renders: Rc::default(),
            geometry_reads: Rc::default(),
            external: None,
            embedded: None,
            portal: false,
            paint_bounds_known: false,
            overflow: None,
        }
    }
}

impl Widget for PaintProbe {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(50.0, 35.0)
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.rect = Rect::from_min_max(origin, origin + size);
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn render(&self, renderer: &mut Renderer) {
        self.renders.set(self.renders.get() + 1);
        if let Some(scene) = &self.embedded {
            renderer
                .render_scaled_translated_clipped(self.rect, self.rect.min, 0.75, |renderer| {
                    renderer.render_scene_root(&scene.borrow());
                })
                .unwrap();
        } else if let Some(image) = self.external {
            renderer.draw_external_image(image, self.rect, Color32::white());
        } else {
            renderer.draw_rect(self.rect, Some(self.color), None);
            if let Some(overflow) = self.overflow {
                renderer.draw_rect(overflow, Some(Color32::white()), None);
            }
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for PaintProbe {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.portal.then(|| OverlayDescriptor {
            portal: true,
            pointer_policy: OverlayPointerPolicy::BlockWithin,
            ..OverlayDescriptor::popup(OverlayKind::CustomPopup, self.rect)
        })
    }
}

impl crate::widgets::widget::WidgetSurface for PaintProbe {
    fn children_translation(&self) -> Vec2 {
        self.geometry_reads.set(self.geometry_reads.get() + 1);
        Vec2::ZERO
    }

    fn surface_paint_bounds(&self, _: f32) -> Option<Rect> {
        self.paint_bounds_known.then_some(self.rect)
    }
}

#[test]
fn delegated_preview_refreshes_host_cache_after_source_widgets_are_clean() {
    let inner = PaintProbe::new();
    let inner_owner = inner.id();
    let source = Rc::new(RefCell::new(UiScene::new(inner)));
    let size = Vec2::new(128.0, 64.0);
    {
        let mut source = source.borrow_mut();
        source.set_surface_policy(inner_owner, UiSurfacePolicy::Cached);
        source.set_surface_paint_delegated(true);
        source.render(size);
        assert!(source.surface_plans().is_empty());
    }
    let mut embedding = PaintProbe::new();
    embedding.embedded = Some(source.clone());
    let outer_owner = embedding.id();
    let mut host = UiScene::new(embedding);
    host.set_surface_policy(outer_owner, UiSurfacePolicy::Cached);
    let direct = host.render(size);
    assert!(direct.paint_images.is_empty());
    let initial = plan(&host, inner_owner);
    let outer = plan(&host, outer_owner);
    assert_eq!(initial.physical_size, [96, 48]);
    assert_eq!(outer.dependencies[0].image, initial.image);
    host.set_surface_ready(initial.image, initial.generation, true);
    host.set_surface_ready(outer.image, outer.generation, true);
    assert!(contains_image(&host.render(size), outer.image));

    {
        let mut source = source.borrow_mut();
        source.with_widget_mut_preserving_structure(inner_owner, |widget| {
            let widget = widget.as_any_mut().downcast_mut::<PaintProbe>().unwrap();
            widget.color = Color32::white();
            widget.dirty = true;
        });
        source.render(size);
        assert!(!source.root().is_dirty());
    }
    host.with_widget_mut_preserving_structure(outer_owner, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<PaintProbe>()
            .unwrap()
            .dirty = true;
    });
    let changed = host.render(size);
    assert!(!contains_image(&changed, outer.image));
    assert!(plan(&host, inner_owner).generation > initial.generation);
    assert!(plan(&host, outer_owner).generation > outer.generation);
}

#[test]
fn embedded_resize_skips_source_paint_and_keeps_a_clean_bounded_neighbor() {
    let mut stable = PaintProbe::new();
    stable.paint_bounds_known = true;
    let stable_renders = stable.renders.clone();
    let stable_geometry_reads = stable.geometry_reads.clone();
    let mut visible = Visibility::new(WidgetVisibility::Visible);
    visible.set_child(Box::new(stable));
    let stable_id = visible.id();
    let mut stable_slot = SizeBox::new().with_child(visible);
    stable_slot.set_width(Some(50.0));
    let changed = PaintProbe::new();
    let changed_id = changed.id();
    let mut changed_slot = SizeBox::new().with_child(changed);
    changed_slot.set_width(Some(50.0));
    let mut row = HBox::new();
    row.push(stable_slot);
    row.push(changed_slot);
    let mut root = OverlayPanel::new();
    root.push(
        row,
        OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..OverlaySlot::default()
        },
    )
    .unwrap();
    let source = Rc::new(RefCell::new(UiScene::new(root)));
    let initial_size = Vec2::new(150.0, 64.0);
    {
        let mut source = source.borrow_mut();
        source.set_surface_paint_delegated(true);
        for id in [stable_id, changed_id] {
            source.set_surface_policy(id, UiSurfacePolicy::Cached);
        }
        let frame = source.update_for_embedded_paint(initial_size, UiInput::default());
        assert!(frame.mesh.is_empty());
        assert!(frame.mesh_changed);
        assert_eq!(stable_renders.get(), 0);
    }

    let mut embedding = PaintProbe::new();
    let embedding_id = embedding.id();
    embedding.embedded = Some(source.clone());
    let mut host = UiScene::new(embedding);
    host.render(initial_size);
    for id in [stable_id, changed_id] {
        let first = plan(&host, id);
        assert!(host.set_surface_ready(first.image, first.generation, true));
    }
    host.render(initial_size);
    let settled_stable = plan(&host, stable_id);
    let settled_changed = plan(&host, changed_id);
    let stable_render_count = stable_renders.get();

    let resized = Vec2::new(180.0, 64.0);
    {
        let mut source = source.borrow_mut();
        source.with_widget_mut_preserving_structure(changed_id, |widget| {
            let probe = widget.as_any_mut().downcast_mut::<PaintProbe>().unwrap();
            probe.color = Color32::white();
            probe.dirty = true;
        });
        let frame = source.update_for_embedded_paint(resized, UiInput::default());
        assert!(frame.mesh.is_empty());
        assert!(frame.mesh_changed);
        assert!(!frame.timings.mesh_rebuilt);
        assert_eq!(stable_renders.get(), stable_render_count);
        let retained = &source.paint_surfaces().registered[&stable_id];
        assert!(retained.source_observation.seen);
        assert!(retained.source_observation.geometry.capacity() >= 2);
    }

    let before_host_geometry = stable_geometry_reads.get();
    host.render(resized);
    assert_eq!(stable_geometry_reads.get(), before_host_geometry);
    assert_eq!(stable_renders.get(), stable_render_count);
    assert_eq!(plan(&host, stable_id).generation, settled_stable.generation);
    assert!(plan(&host, stable_id).sampled);
    let updated = plan(&host, changed_id);
    assert_eq!(updated.logical_size, settled_changed.logical_size);
    assert!(updated.generation > settled_changed.generation);
    assert!(
        updated
            .mesh
            .vertices
            .iter()
            .any(|vertex| vertex.color == Color32::white())
    );

    // A second update at identical geometry still propagates a content change.
    {
        let mut source = source.borrow_mut();
        source.with_widget_mut_preserving_structure(changed_id, |widget| {
            let probe = widget.as_any_mut().downcast_mut::<PaintProbe>().unwrap();
            probe.color = Color32::black();
            probe.dirty = true;
        });
        assert!(
            source
                .update_for_embedded_paint(resized, UiInput::default())
                .mesh_changed
        );
    }
    host.with_widget_mut_preserving_structure(embedding_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<PaintProbe>()
            .unwrap()
            .dirty = true;
    });
    host.render(resized);
    assert_eq!(stable_renders.get(), stable_render_count);
    let latest = plan(&host, changed_id);
    assert_eq!(latest.logical_size, updated.logical_size);
    assert!(latest.generation > updated.generation);
    assert!(
        latest
            .mesh
            .vertices
            .iter()
            .any(|vertex| vertex.color == Color32::black())
    );

    // A clip that actually enters the known envelope invalidates the tile.
    host.render(Vec2::new(30.0, resized.y));
    let clipped = plan(&host, stable_id);
    assert_eq!(stable_renders.get(), stable_render_count + 1);
    assert!(clipped.physical_size[0] < settled_stable.physical_size[0]);
    assert!(clipped.generation > settled_stable.generation);

    // Opting into deferred paint does not expose a stale standalone mesh later.
    let full = source.borrow_mut().update(resized, UiInput::default());
    assert!(full.mesh_changed);
    assert!(!full.mesh.is_empty());
}

#[test]
fn embedded_clip_growth_recaptures_unknown_overflow() {
    let mut inner = PaintProbe::new();
    inner.overflow = Some(Rect::from_min_max(
        Vec2::new(130.0, 0.0),
        Vec2::new(140.0, 20.0),
    ));
    let owner = inner.id();
    let renders = inner.renders.clone();
    let mut slot = SizeBox::new().with_child(inner);
    slot.set_width(Some(50.0));
    let source = Rc::new(RefCell::new(UiScene::new(slot)));
    {
        let mut source = source.borrow_mut();
        source.set_surface_policy(owner, UiSurfacePolicy::Cached);
        source.set_surface_paint_delegated(true);
        source.update_for_embedded_paint(Vec2::new(180.0, 64.0), UiInput::default());
    }
    let mut embedding = PaintProbe::new();
    embedding.embedded = Some(source);
    let mut host = UiScene::new(embedding);
    let narrow = Vec2::new(90.0, 64.0);
    host.render(narrow);
    let initial = plan(&host, owner);
    assert!(host.set_surface_ready(initial.image, initial.generation, true));
    host.render(narrow);
    let count = renders.get();
    assert!(
        !initial
            .mesh
            .vertices
            .iter()
            .any(|vertex| vertex.color == Color32::white())
    );

    host.render(Vec2::new(120.0, 64.0));
    let visible = plan(&host, owner);
    assert_eq!(renders.get(), count + 1);
    assert!(visible.generation > initial.generation);
    assert!(
        visible
            .mesh
            .vertices
            .iter()
            .any(|vertex| vertex.color == Color32::white())
    );
}

fn plan(scene: &UiScene, owner: WidgetId) -> UiSurfacePlan {
    scene
        .surface_plans()
        .iter()
        .find(|candidate| candidate.owner == owner)
        .unwrap()
        .clone()
}

fn contains_image(mesh: &UiMesh, image: ExternalImageId) -> bool {
    mesh.paint_images
        .iter()
        .any(|paint| matches!(paint, PaintImage::External(id) if *id == image))
}

#[test]
fn nested_surfaces_stage_together_and_invalidate_only_the_parent_chain() {
    let leaf = PaintProbe::new();
    let leaf_id = leaf.id();
    let leaf_box = SizeBox::new().with_child(leaf);
    let child = leaf_box.id();
    let neighbor = SizeBox::new().with_child(PaintProbe::new());
    let neighbor_id = neighbor.id();
    let mut root = HBox::new();
    root.push(leaf_box);
    root.push(neighbor);
    let parent = root.id();
    let mut scene = UiScene::new(root);
    for owner in [child, neighbor_id, parent] {
        scene.set_surface_policy(owner, UiSurfacePolicy::Cached);
    }
    let size = Vec2::new(180.0, 100.0);
    let cold = scene.render(size);
    let child_plan = plan(&scene, child);
    let neighbor_plan = plan(&scene, neighbor_id);
    let parent_plan = plan(&scene, parent);
    assert!(cold.paint_images.is_empty());
    assert_eq!(
        scene
            .surface_plans()
            .iter()
            .map(|plan| plan.owner)
            .collect::<Vec<_>>(),
        [child, neighbor_id, parent],
    );
    assert_eq!(
        parent_plan.dependencies,
        [
            UiSurfaceDependency {
                image: child_plan.image,
                generation: child_plan.generation
            },
            UiSurfaceDependency {
                image: neighbor_plan.image,
                generation: neighbor_plan.generation
            },
        ]
    );
    for plan in [
        child_plan.clone(),
        neighbor_plan.clone(),
        parent_plan.clone(),
    ] {
        assert!(scene.set_surface_ready(plan.image, plan.generation, true));
    }
    let warm = scene.render(size);
    assert!(contains_image(&warm, parent_plan.image));
    assert!(!contains_image(&warm, child_plan.image));
    assert_eq!(plan(&scene, parent).generation, parent_plan.generation);

    scene.with_widget_mut_preserving_structure(leaf_id, |widget| {
        let probe = widget.as_any_mut().downcast_mut::<PaintProbe>().unwrap();
        probe.color = Color32::white();
        probe.dirty = true;
    });
    let changed = scene.render(size);
    assert!(!contains_image(&changed, parent_plan.image));
    assert!(contains_image(&changed, neighbor_plan.image));
    let new_child = plan(&scene, child);
    let new_parent = plan(&scene, parent);
    assert!(new_child.generation > child_plan.generation);
    assert!(new_parent.generation > parent_plan.generation);
    assert_eq!(
        plan(&scene, neighbor_id).generation,
        neighbor_plan.generation
    );
    assert_eq!(new_parent.dependencies[0].generation, new_child.generation);
    assert!(!scene.set_surface_ready(parent_plan.image, parent_plan.generation, true));

    scene.set_surface_export(parent, true);
    let fallback = scene.render(size);
    let exported = plan(&scene, parent);
    let child = plan(&scene, child);
    let neighbor = plan(&scene, neighbor_id);
    assert!(!contains_image(&fallback, exported.image));
    assert_eq!(
        exported.dependencies,
        [
            UiSurfaceDependency {
                image: child.image,
                generation: child.generation
            },
            UiSurfaceDependency {
                image: neighbor.image,
                generation: neighbor.generation
            },
        ],
    );
    scene.set_surface_ready(child.image, child.generation, true);
    scene.set_surface_ready(neighbor.image, neighbor.generation, true);
    scene.set_surface_ready(exported.image, exported.generation, true);
    assert!(!contains_image(&scene.render(size), exported.image));
    assert_eq!(plan(&scene, parent).generation, exported.generation);
}

#[test]
fn exported_window_includes_portals_and_subtree_output_can_stay_direct() {
    let child = PaintProbe::new();
    let child_id = child.id();
    let mut portal = PaintProbe::new();
    let portal_color = Color32::from_rgb(252, 102, 173);
    portal.color = portal_color;
    portal.portal = true;
    let mut root = HBox::new();
    root.push(child);
    root.push(portal);
    let owner = root.id();
    let mut scene = UiScene::new(root);
    scene.set_surface_export(owner, true);
    scene.set_surface_export(child_id, true);
    scene.set_surface_cache_enabled(false);
    let size = Vec2::new(160.0, 100.0);
    let main = scene.render(size);
    let entire = scene.surface_output(owner).unwrap();
    let subtree = scene.surface_output(child_id).unwrap();
    assert_ne!(entire.image, subtree.image);
    assert_eq!(entire.logical_size, size);
    assert!(main.paint_images.is_empty());
    assert!(
        plan(&scene, owner)
            .mesh
            .vertices
            .iter()
            .any(|vertex| vertex.color == portal_color)
    );
    assert!(
        plan(&scene, child_id)
            .mesh
            .vertices
            .iter()
            .all(|vertex| vertex.color != portal_color)
    );
    scene.set_surface_export(child_id, false);
    scene.render(size);
    assert!(scene.surface_output(child_id).is_none());
    assert_eq!(scene.surface_output(owner).unwrap(), entire);
    assert!(scene.set_surface_pixel_scale(1.5));
    let resized = scene.render(size);
    assert_eq!(main.vertices, resized.vertices);
    let resized_output = scene.surface_output(owner).unwrap();
    assert_eq!(resized_output.logical_size, entire.logical_size);
    assert_eq!(resized_output.physical_size, [240, 150]);
    assert!(resized_output.generation > entire.generation);
}

#[test]
fn explicit_subtree_exports_only_owned_portals_and_hits() {
    let mut inner_portal = PaintProbe::new();
    let inner_color = Color32::from_rgb(239, 120, 54);
    inner_portal.color = inner_color;
    inner_portal.portal = true;
    let inner_portal_id = inner_portal.id();
    let outside_color = Color32::from_rgb(137, 246, 81);
    let mut root = HBox::new();
    let mut panel = HBox::new();
    panel.push(PaintProbe::new());
    panel.push(inner_portal);
    let owner = panel.id();
    root.push(panel);
    let mut outside = PaintProbe::new();
    outside.color = outside_color;
    outside.portal = true;
    let outside_portal_id = outside.id();
    root.push(outside);
    let root_id = root.id();
    let mut scene = UiScene::new(root);
    scene.set_surface_policy(owner, UiSurfacePolicy::Cached);
    scene.set_surface_export(owner, true);
    let size = Vec2::new(260.0, 100.0);
    let main = scene.render(size);
    let exported = plan(&scene, owner);
    assert!(!exported.sampled);
    assert!(
        exported
            .mesh
            .vertices
            .iter()
            .any(|vertex| vertex.color == inner_color)
    );
    assert!(
        exported
            .mesh
            .vertices
            .iter()
            .all(|vertex| vertex.color != outside_color)
    );
    assert!(!contains_image(&main, exported.image));
    assert_eq!(
        main.vertices
            .iter()
            .filter(|v| v.color == inner_color)
            .count(),
        4
    );
    let overlay_point = |id| {
        let entry = scene
            .overlay_manager()
            .entries()
            .iter()
            .find(|entry| entry.owner == id)
            .unwrap();
        entry.bounds.min + entry.bounds.size() * 0.5
    };
    assert!(scene.hit_within(owner, overlay_point(inner_portal_id)));
    assert!(!scene.hit_within(owner, overlay_point(outside_portal_id)));
    assert!(scene.hit_within(root_id, overlay_point(outside_portal_id)));

    scene.with_widget_mut_preserving_structure(inner_portal_id, |widget| {
        let widget = widget.as_any_mut().downcast_mut::<PaintProbe>().unwrap();
        widget.color = Color32::white();
        widget.dirty = true;
    });
    scene.render(size);
    let updated = plan(&scene, owner);
    assert!(updated.generation > exported.generation);
    assert!(
        updated
            .mesh
            .vertices
            .iter()
            .any(|vertex| vertex.color == Color32::white())
    );
}

#[test]
fn clean_neighbor_skips_cpu_paint_during_changes_and_resize() {
    let right_probe = PaintProbe::new();
    let right_renders = right_probe.renders.clone();
    let mut right = SizeBox::new().with_child(right_probe);
    right.set_width(Some(90.25));
    let right_id = right.id();

    let left_probe = PaintProbe::new();
    let left_id = left_probe.id();
    let mut left = SizeBox::new().with_child(left_probe);
    left.set_width(Some(85.5));
    let left_box = left.id();

    // The width of the last slot can change without moving the other surface.
    let mut root = HBox::new();
    root.push(right);
    root.push(left);
    let mut scene = UiScene::new(root);
    scene.set_scale_factor(1.5);
    assert!(scene.set_surface_policy(right_id, UiSurfacePolicy::Cached));
    assert!(scene.set_surface_policy(left_box, UiSurfacePolicy::Cached));
    let size = Vec2::new(360.0, 120.0);
    let direct = scene.render(size);
    let right = plan(&scene, right_id);
    let left = plan(&scene, left_box);
    for surface in [&right, &left] {
        assert!(!surface.sampled);
        assert!(!contains_image(&direct, surface.image));
        assert!((surface.rect.min.x * 1.5).fract().abs() < 0.001);
        assert_eq!(
            surface.logical_size.x * 1.5,
            surface.physical_size[0] as f32
        );
        assert!(scene.set_surface_ready(surface.image, surface.generation, true));
        assert!(!scene.set_surface_ready(surface.image, surface.generation, true));
    }
    let sampled = scene.render(size);
    assert!(
        right_renders.get() == 1,
        "acknowledging residency reuses the same paint"
    );
    assert!(contains_image(&sampled, right.image));
    assert!(contains_image(&sampled, left.image));
    for _ in 0..120 {
        assert!(Arc::ptr_eq(&sampled, &scene.render(size)));
    }
    assert_eq!(right_renders.get(), 1);

    scene.with_widget_mut_preserving_structure(left_id, |widget| {
        let probe = widget.as_any_mut().downcast_mut::<PaintProbe>().unwrap();
        probe.color = Color32::from_rgb(36, 84, 194);
        probe.dirty = true;
    });
    // Runtime resource views wake the retained Scene after projections change.
    // This notification preserves the clean neighbor's retained CPU paint.
    scene.notify_widget_state_change();
    let repainted = scene.update(size, UiInput::default()).mesh;
    let left_repainted = plan(&scene, left_box);
    assert_eq!(right_renders.get(), 1);
    assert_eq!(plan(&scene, right_id).generation, right.generation);
    assert!(contains_image(&repainted, right.image));
    assert!(!contains_image(&repainted, left.image));
    assert!(left_repainted.generation > left.generation);
    assert!(!scene.set_surface_ready(left.image, left.generation, true));

    scene.with_widget_mut_preserving_structure(left_box, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<SizeBox>()
            .unwrap()
            .set_width(Some(110.0));
    });
    scene.render(size);
    let resized = plan(&scene, left_box);
    assert_ne!(resized.physical_size, left_repainted.physical_size);
    assert_eq!(plan(&scene, right_id).generation, right.generation);
    assert_eq!(right_renders.get(), 1);

    assert!(scene.invalidate_surface_residency());
    let withdrawn = scene.render(size);
    assert!(!contains_image(&withdrawn, right.image));
    assert!(!plan(&scene, right_id).sampled);
    assert!(scene.set_surface_cache_enabled(false));
    scene.render(size);
    assert!(scene.surface_plans().is_empty());
}

#[test]
fn external_content_stays_direct_and_old_generations_are_withdrawn() {
    let probe = PaintProbe::new();
    let owner = probe.id();
    let mut scene = UiScene::new(probe);
    scene.set_surface_policy(owner, UiSurfacePolicy::Cached);
    let size = Vec2::new(80.0, 70.0);
    scene.render(size);
    let previous = plan(&scene, owner);
    scene.set_surface_ready(previous.image, previous.generation, true);
    assert!(contains_image(&scene.render(size), previous.image));

    let external = ExternalImageId::new();
    scene.with_widget_mut(owner, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<PaintProbe>()
            .unwrap()
            .external = Some(external);
    });
    let direct = scene.render(size);
    assert!(scene.surface_plans().is_empty());
    assert_eq!(
        scene.surface_fallbacks(),
        &[UiSurfaceFallback {
            owner,
            reason: UiSurfaceFallbackReason::ExternalImage
        }]
    );
    assert!(!scene.set_surface_ready(previous.image, previous.generation, true));
    assert!(!contains_image(&direct, previous.image));
    assert!(contains_image(&direct, external));
}

#[test]
fn portal_remains_in_the_main_overlay_after_the_surface_quad() {
    let mut portal = PaintProbe::new();
    let portal_color = Color32::from_rgb(252, 102, 173);
    portal.color = portal_color;
    portal.portal = true;
    let portal_id = portal.id();
    let mut contents = HBox::new();
    contents.push(PaintProbe::new());
    contents.push(portal);
    let owner = contents.id();
    let mut scene = UiScene::new(contents);
    scene.set_surface_policy(owner, UiSurfacePolicy::Cached);
    let size = Vec2::new(160.0, 100.0);
    let direct = scene.render(size);
    let surface = plan(&scene, owner);
    assert_eq!(scene.overlay_manager().entries()[0].owner, portal_id);
    assert!(
        surface
            .mesh
            .vertices
            .iter()
            .all(|vertex| vertex.color != portal_color)
    );
    let direct_portal_vertices = direct
        .vertices
        .iter()
        .filter(|vertex| vertex.color == portal_color)
        .count();
    assert!(direct_portal_vertices > 0);
    assert!(scene.set_surface_ready(surface.image, surface.generation, true));
    let sampled = scene.render(size);
    assert!(contains_image(&sampled, surface.image));
    assert_eq!(sampled.vertices.last().unwrap().color, portal_color);
    assert_eq!(
        sampled
            .vertices
            .iter()
            .filter(|vertex| vertex.color == portal_color)
            .count(),
        direct_portal_vertices,
    );
}

#[test]
fn declarative_boundary_preserves_real_button_hit_path() {
    let factories = WidgetFactoryRegistry::default();
    let xml = r#"<SizeBox id="surface" width="120" height="50" render-surface="cached">
    <Button id="button" text="Press" />
</SizeBox>"#;
    let mut ui = DeclarativeUi::new(
        xml,
        "",
        &factories,
        Default::default(),
        Color32::black(),
        FontAtlas::default(),
    )
    .unwrap();
    let owner = ui.output().id("surface").unwrap();
    let button = ui.output().id("button").unwrap();
    assert_eq!(
        ui.output().surface_policies(),
        &[(owner, UiSurfacePolicy::Cached)]
    );
    let scene = ui.runtime_mut().scene_mut();
    let size = Vec2::new(160.0, 100.0);
    scene.update(size, UiInput::default());
    let cached = plan(scene, owner);
    scene.set_surface_ready(cached.image, cached.generation, true);
    assert!(contains_image(
        &scene.update(size, UiInput::default()).mesh,
        cached.image
    ));
    let button_bounds = scene.with_widget(button, Widget::bounds).unwrap();
    let position = button_bounds.min + button_bounds.size() * 0.5;
    let input = |pressed, released| UiInput {
        pointer: Some(PointerState {
            position,
            pressed,
            released,
        }),
        pointer_pressed: pressed,
        ..UiInput::default()
    };
    scene.update(size, input(true, false));
    let released = scene.update(size, input(false, true));
    assert!(
        released
            .actions
            .iter()
            .any(|action| { action.source == button && action.kind == UiActionKind::Activated })
    );

    for xml in [
        r#"<VBox render-surface="unknown"/>"#,
        r#"<Button render-surface="cached"/>"#,
    ] {
        let document = UiDocument::parse(xml).unwrap();
        assert!(document.build(&StyleSheet::default(), &factories).is_err());
    }
}

#[test]
fn exported_hit_revision_survives_paint_and_changes_on_relayout() {
    let probe = PaintProbe::new();
    let boundary = probe.id();
    let mut scene = UiScene::new(probe);
    let size = Vec2::new(100., 80.);
    scene.set_surface_export(boundary, true);
    scene.render(size);
    let before = scene.surface_output(boundary).unwrap();
    scene.with_widget_mut_preserving_structure(boundary, |widget| {
        let probe = widget.as_any_mut().downcast_mut::<PaintProbe>().unwrap();
        probe.color = Color32::from_rgb(200, 50, 10);
        probe.dirty = true;
    });
    scene.render(size);
    let painted = scene.surface_output(boundary).unwrap();
    assert_ne!(before.generation, painted.generation);
    assert_eq!(before.hit_revision, painted.hit_revision);
    scene.render(size * 2.);
    assert_ne!(
        painted.hit_revision,
        scene.surface_output(boundary).unwrap().hit_revision
    );
}

#[test]
fn prepared_raster_image_is_captured_in_offscreen_surface_and_invalidates_on_change() {
    struct RasterProbe {
        id: WidgetId,
        bounds: Rect,
        pixels: Arc<[u8]>,
        dirty: bool,
    }

    impl Widget for RasterProbe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(64.0, 64.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, renderer: &mut Renderer) {
            renderer.draw_raster(&self.pixels, 2, 2, self.bounds, Color32::white());
        }
        fn mark_clean(&mut self) {
            self.dirty = false;
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if self.dirty {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
    }

    let first_pixels: Arc<[u8]> = Arc::from([255u8; 16]);
    let probe = RasterProbe {
        id: WidgetId::new_v4(),
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        pixels: first_pixels,
        dirty: true,
    };
    let owner = probe.id();
    let mut scene = UiScene::new(probe);
    scene.set_surface_export(owner, true);
    let size = Vec2::new(64.0, 64.0);
    scene.render(size);
    assert!(scene.surface_fallbacks().is_empty());
    let first = plan(&scene, owner);
    assert_eq!(first.mesh.paint_images.len(), 1);
    assert!(first.dependencies.is_empty());

    // Replacing raster payload bumps surface generation.
    let second_pixels: Arc<[u8]> = Arc::from([128u8; 16]);
    scene.with_widget_mut(owner, |widget| {
        let probe = widget.as_any_mut().downcast_mut::<RasterProbe>().unwrap();
        probe.pixels = second_pixels;
        probe.dirty = true;
    });
    scene.render(size);
    let second = plan(&scene, owner);
    assert!(second.generation > first.generation);
}

#[test]
fn cached_surface_localizes_surface_and_border_beam_instances_and_invalidates_on_change() {
    use cell_graphics::surface_gpu::SurfaceInstance;

    struct SurfaceInstanceProbe {
        id: WidgetId,
        bounds: Rect,
        fill_r: f32,
        dirty: bool,
    }

    impl Widget for SurfaceInstanceProbe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(100.0, 60.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, renderer: &mut Renderer) {
            let center = (self.bounds.min + self.bounds.max) * 0.5;
            let half = self.bounds.size() * 0.5;
            let mut inst = SurfaceInstance::default();
            inst.rect = [center.x, center.y, half.x, half.y];
            inst.fill_color = [self.fill_r, 0.2, 0.3, 1.0];
            renderer.push_clip(self.bounds);
            renderer.draw_surface(inst);
            renderer.draw_border_beam(
                self.bounds,
                crate::widgets::surface::CornerRadii::all(6.0).into(),
                Color32::white(),
                Color32::white(),
                2.0,
                0.5,
                0.3,
            );
            renderer.pop_clip();
        }
        fn invalidation(&self) -> WidgetInvalidation {
            if self.dirty {
                WidgetInvalidation::Paint
            } else {
                WidgetInvalidation::Clean
            }
        }
        fn mark_clean(&mut self) {
            self.dirty = false;
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    // Place the cached panel at a non-zero offset (x = 120) so localization must translate it.
    let mut spacer = SizeBox::new();
    spacer.set_width(Some(120.0));
    spacer.set_height(Some(60.0));

    let probe = SurfaceInstanceProbe {
        id: WidgetId::new_v4(),
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        fill_r: 0.25,
        dirty: true,
    };
    let probe_id = probe.id();
    let mut panel = SizeBox::new().with_child(probe);
    panel.set_width(Some(100.0));
    panel.set_height(Some(60.0));
    let panel_id = panel.id();

    let mut row = HBox::new();
    row.push(spacer);
    row.push(panel);

    let mut scene = UiScene::new(row);
    scene.set_surface_policy(panel_id, UiSurfacePolicy::Cached);
    let viewport = Vec2::new(300.0, 120.0);
    scene.render(viewport);

    let first = plan(&scene, panel_id);
    assert_eq!(first.mesh.surfaces.len(), 1);
    assert_eq!(first.mesh.border_beams.len(), 1);
    // Surface center must be localized into [0..logical_size] instead of staying in window coords.
    let probe_bounds = scene.with_widget(probe_id, Widget::bounds).unwrap();
    let expected_center = (probe_bounds.min + probe_bounds.max) * 0.5 - first.rect.min;
    assert!(probe_bounds.min.x > 100.0, "panel should be placed at non-zero x");
    let s_rect = first.mesh.surfaces[0].instance.rect;
    assert!(
        (s_rect[0] - expected_center.x).abs() < 1e-3
            && (s_rect[1] - expected_center.y).abs() < 1e-3,
        "surface center not localized: rect={s_rect:?}, expected={expected_center:?}, surface_origin={:?}",
        first.rect.min
    );
    let s_clip = first.mesh.surfaces[0].clip_rect.expect("clip preserved");
    assert!(s_clip[0] >= 0.0 && s_clip[2] <= first.logical_size.x + 1e-3);
    let b_rect = first.mesh.border_beams[0].rect;
    assert!(
        (b_rect[0] - expected_center.x).abs() < 1e-3
            && (b_rect[1] - expected_center.y).abs() < 1e-3,
        "border beam center not localized: rect={b_rect:?}, expected={expected_center:?}"
    );
    assert!(
        first.mesh.border_beams[0].clip_rect[0] >= 0.0
            && first.mesh.border_beams[0].clip_rect[2] <= first.logical_size.x + 1e-3
    );

    // Changing only the SurfaceInstance fill color must invalidate the cached generation.
    scene.with_widget_mut_preserving_structure(probe_id, |w| {
        let p = w.as_any_mut().downcast_mut::<SurfaceInstanceProbe>().unwrap();
        p.fill_r = 0.85;
        p.dirty = true;
    });
    scene.render(viewport);
    let second = plan(&scene, panel_id);
    assert!(
        second.generation > first.generation,
        "changing SurfaceInstance payload must bump surface generation"
    );
}
