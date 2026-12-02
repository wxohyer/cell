use std::{cell::Cell, rc::Rc};

use math::Color32;

use super::*;
use crate::{
    DeclarativeUi, FontAtlas, HBox, OverlayDescriptor, OverlayKind, PointerState, Renderer,
    SizeBox, StyleSheet, UiActionKind, UiDocument, UiInput, UiScene, Widget, WidgetFactoryRegistry,
    WidgetInvalidation,
};

struct PaintProbe {
    id: WidgetId,
    rect: Rect,
    color: Color32,
    dirty: bool,
    renders: Rc<Cell<u32>>,
    external: Option<ExternalImageId>,
    portal: bool,
}

impl PaintProbe {
    fn new() -> Self {
        Self {
            id: WidgetId::new_v4(),
            rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            color: Color32::from_rgb(17, 81, 137),
            dirty: true,
            renders: Rc::default(),
            external: None,
            portal: false,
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
        if let Some(image) = self.external {
            renderer.draw_external_image(image, self.rect, Color32::white());
        } else {
            renderer.draw_rect(self.rect, Some(self.color), None);
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.portal.then(|| OverlayDescriptor {
            portal: true,
            ..OverlayDescriptor::popup(OverlayKind::CustomPopup, self.rect)
        })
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
    let repainted = scene.render(size);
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
