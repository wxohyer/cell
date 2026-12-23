use cell_icons::{
    ColorMode, IconDescriptor, IconPack, IconRef, IconRegistry, IconSource, SourceKind,
};
use eui::*;
use math::{Rect, Vec2};
#[cfg(feature = "retainer")]
use std::sync::Arc;
const SIZE: Vec2 = Vec2::new(160.0, 120.0);
const KEY: IconRef = IconRef::from_static("fixture/icon");
fn pack(body: &str) -> IconPack {
    IconPack {namespace:"fixture".into(),aliases:vec![],icons:vec![IconDescriptor {
        key:KEY,category:"test".into(),tags:vec![],description:"fixture".into(),license:"Cell-owned".into(),
        default_size:16,color_mode:ColorMode::Symbolic,expected_view_box:Some([0.0,0.0,16.0,16.0]),variants:vec![],
        source:IconSource {kind:SourceKind::Svg,path:"fixture.svg".into(),bytes:format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">{body}</svg>"#).into_bytes().into()}
    }]}
}
fn resources() -> SharedIconResources {
    let mut r = IconRegistry::default();
    r.register_pack(pack(r#"<rect x="2" y="2" width="12" height="12"/>"#))
        .unwrap();
    IconResourceContext::shared(r)
}
fn image_vertices(mesh: &cell_graphics::UiMesh) -> usize {
    mesh.vertices.iter().filter(|v| v.mode == 5.0).count()
}

#[cfg(feature = "retainer")]
#[test]
fn icon_first_frame_idle_and_source_replacement_invalidate_nested_retainers() {
    let resources = resources();
    let registry = resources.borrow().registry();
    let retained = RetainerPanel::new(Box::new(RetainerPanel::new(Box::new(Icon::from_ref(KEY)))));
    let mut scene = UiScene::new(retained);
    scene.set_icon_resources(resources.clone());
    let first = scene.update(SIZE, UiInput::default());
    assert!(first.mesh_changed);
    assert_eq!(image_vertices(&first.mesh), 4);
    let idle = scene.update(SIZE, UiInput::default());
    assert!(!idle.mesh_changed);
    assert!(Arc::ptr_eq(&first.mesh, &idle.mesh));
    let rev = registry.borrow().package_revision("fixture").unwrap();
    registry
        .borrow_mut()
        .replace_pack(pack(r#"<circle cx="8" cy="8" r="7"/>"#), rev)
        .unwrap();
    assert!(scene.needs_frame());
    let replaced = scene.update(SIZE, UiInput::default());
    assert!(replaced.mesh_changed);
    assert!(!replaced.timings.base_mesh_reused);
    assert_ne!(first.mesh.vertices, replaced.mesh.vertices);
    assert!(!scene.update(SIZE, UiInput::default()).mesh_changed);
    assert_eq!(resources.borrow().stats().bindings, 2);
}

#[test]
fn dpi_has_per_scene_identity_and_does_not_change_logical_icon_bounds() {
    let resources = resources();
    let font = FontAtlas::default_shared();
    let mut first = UiScene::with_shared_font(Icon::from_ref(KEY), font.clone());
    let mut second = UiScene::with_shared_font(Icon::from_ref(KEY), font);
    first.set_icon_resources(resources.clone());
    second.set_icon_resources(resources.clone());
    first.update(SIZE, UiInput::default());
    let before = first.root().bounds();
    assert!(second.set_scale_factor(2.0));
    second.update(SIZE, UiInput::default());
    // 共享 FontAtlas 已设为 2x，首个场景的图标 DPR 仍必须随之变化。
    assert!(first.set_scale_factor(2.0));
    let frame = first.update(SIZE, UiInput::default());
    assert!(frame.mesh_changed);
    assert_eq!(first.root().bounds(), before);
    assert_eq!(first.scale_factor(), 2.0);
    assert_eq!(
        resources
            .borrow()
            .registry()
            .borrow()
            .stats()
            .rasterizations,
        2
    );
}

#[test]
fn snapshot_prepares_icons_without_an_earlier_normal_frame() {
    let mut scene = UiScene::new(Icon::from_ref(KEY));
    scene.set_icon_resources(resources());
    let snapshot = scene.mesh_snapshot(SIZE);
    assert_eq!(image_vertices(&snapshot.combined_mesh), 4);
    assert!(snapshot.image_atlas.pixels.iter().any(|v| *v != 0));
}

#[test]
fn atlas_rejects_bad_owner_and_failed_insert_preserves_old_pixels_and_version() {
    use eui::image::AtlasLimits;
    let mut a = UiTextureAtlas::new(8, 8);
    let mut b = UiTextureAtlas::new(8, 8);
    a.set_limits(AtlasLimits {
        max_dimension: 16,
        max_bytes: 1024,
    })
    .unwrap();
    let handle = a.try_insert_icon_rgba8(2, 2, &[255; 16]).unwrap();
    b.try_insert_rgba8(2, 2, &[127; 16]).unwrap();
    assert!(b.image_info(handle).is_none());
    let before = a.texture_data().to_vec();
    let version = a.texture_version();
    let count = a.entry_count();
    assert!(a.try_insert_rgba8(u32::MAX, u32::MAX, &[]).is_err());
    assert!(a.try_insert_rgba8(64, 64, &vec![0; 64 * 64 * 4]).is_err());
    assert_eq!(a.texture_data(), before);
    assert_eq!(a.texture_version(), version);
    assert_eq!(a.entry_count(), count);
    let info = a.image_info(handle).unwrap();
    assert_eq!(info.pixel_rect.min, Vec2::splat(1.0));
}

#[test]
fn missing_and_capacity_fallback_settle_and_recover_after_registration() {
    let resources = IconResourceContext::shared(IconRegistry::default());
    let mut scene = UiScene::new(Icon::from_ref(KEY));
    scene.set_icon_resources(resources.clone());
    assert_eq!(
        image_vertices(&scene.update(SIZE, UiInput::default()).mesh),
        0
    );
    assert!(!scene.needs_frame());
    assert!(!scene.update(SIZE, UiInput::default()).mesh_changed);
    assert_eq!(resources.borrow().diagnostics().count(), 1);
    resources
        .borrow()
        .registry()
        .borrow_mut()
        .register_pack(pack(r#"<rect width="16" height="16"/>"#))
        .unwrap();
    assert_eq!(
        image_vertices(&scene.update(SIZE, UiInput::default()).mesh),
        4
    );
}

#[test]
fn capacity_failure_uses_geometry_fallback_without_continuous_retry() {
    let resources = resources();
    resources.borrow_mut().set_atlas_budget(8).unwrap();
    let mut scene = UiScene::new(Icon::from_ref(KEY));
    scene.set_icon_resources(resources.clone());
    assert_eq!(
        image_vertices(&scene.update(SIZE, UiInput::default()).mesh),
        0
    );
    assert_eq!(resources.borrow().stats().atlas_bytes, 0);
    assert!(!scene.needs_frame());
    resources.borrow_mut().set_atlas_budget(4096).unwrap();
    assert_eq!(
        image_vertices(&scene.update(SIZE, UiInput::default()).mesh),
        4
    );
}

#[test]
fn same_slot_source_switch_and_empty_keep_identity_and_remove_old_picture() {
    let mut icon = Icon::from_ref(KEY);
    let id = icon.id();
    icon.mark_clean();
    icon.set_ref(Some(IconRef::from_static("fixture/other")));
    assert_eq!(icon.invalidation(), WidgetInvalidation::Paint);
    icon.mark_clean();
    icon.set_image(None);
    assert!(icon.is_dirty());
    assert_eq!(icon.id(), id);
    assert!(icon.icon_ref().is_none());
    icon.mark_clean();
    icon.set_ref(None);
    assert!(!icon.is_dirty());
    icon.layout(Vec2::ZERO, SIZE);
    assert_eq!(
        icon.bounds(),
        Rect::from_min_max(Vec2::ZERO, Vec2::splat(16.0))
    );
}

#[test]
fn repeated_refs_share_raster_and_atlas_and_theme_only_tints() {
    let resources = resources();
    let mut root = WrapBox::new();
    for _ in 0..1000 {
        root.push(Icon::from_ref(KEY));
    }
    let mut scene = UiScene::new(root);
    scene.set_icon_resources(resources.clone());
    scene.update(Vec2::splat(1024.0), UiInput::default());
    let before = resources.borrow().registry().borrow().stats();
    assert_eq!(before.rasterizations, 1);
    assert_eq!(resources.borrow().stats().bindings, 1);
    scene
        .set_theme(ThemeDefinition::light().resolve().unwrap())
        .unwrap();
    scene.update(Vec2::splat(1024.0), UiInput::default());
    assert_eq!(
        resources
            .borrow()
            .registry()
            .borrow()
            .stats()
            .rasterizations,
        1
    );
    assert_eq!(resources.borrow().stats().bindings, 1);
}

#[test]
fn pending_batches_request_frames_until_ready_then_sleep() {
    let mut p = pack(r#"<rect width="16" height="16"/>"#);
    let mut second = pack(r#"<circle cx="8" cy="8" r="7"/>"#).icons.remove(0);
    second.key = IconRef::from_static("fixture/second");
    p.icons.push(second);
    let mut registry = IconRegistry::default();
    registry.register_pack(p).unwrap();
    let resources = IconResourceContext::shared(registry);
    resources.borrow_mut().set_prepare_limit(1);
    let mut root = HBox::new();
    root.push(Icon::from_ref(KEY));
    root.push(Icon::from_ref(IconRef::from_static("fixture/second")));
    let mut scene = UiScene::new(root);
    scene.set_icon_resources(resources.clone());
    assert_eq!(
        image_vertices(&scene.update(SIZE, UiInput::default()).mesh),
        4
    );
    assert!(scene.needs_frame());
    let ready = scene.update(SIZE, UiInput::default());
    assert!(ready.mesh_changed);
    assert_eq!(image_vertices(&ready.mesh), 8);
    assert!(!scene.needs_frame());
    assert!(!scene.update(SIZE, UiInput::default()).mesh_changed);
}

#[test]
fn two_atlas_consumers_receive_updates_independently_and_keep_old_uv_after_growth() {
    let resources = resources();
    let mut first = UiScene::new(Icon::from_ref(KEY));
    let mut second = UiScene::new(Icon::from_ref(KEY));
    first.set_icon_resources(resources.clone());
    second.set_icon_resources(resources.clone());
    first.update(SIZE, UiInput::default());
    second.update(SIZE, UiInput::default());
    assert_eq!(
        resources
            .borrow()
            .registry()
            .borrow()
            .stats()
            .rasterizations,
        1
    );
    let images = first.image_atlas();
    let version = images.borrow().texture_version();
    images.borrow_mut().take_dirty_region_since(None);
    images
        .borrow_mut()
        .try_insert_rgba8(512, 512, &vec![127; 512 * 512 * 4])
        .unwrap();
    let a = images.borrow_mut().take_dirty_region_since(Some(version));
    let b = images.borrow_mut().take_dirty_region_since(Some(version));
    assert!(a.is_some() && b.is_some());
    let grown = first.update(SIZE, UiInput::default());
    assert!(grown.mesh_changed);
    assert_eq!(image_vertices(&grown.mesh), 4);
    assert_eq!(
        grown.mesh.image_mapping,
        Some(images.borrow().texture_version().mapping())
    );
}

struct PortalIcon(Icon);
impl Widget for PortalIcon {
    fn id(&self) -> WidgetId {
        self.0.id()
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::splat(16.0)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.0.layout(origin, size);
    }
    fn bounds(&self) -> Rect {
        self.0.bounds()
    }
    fn render(&self, r: &mut Renderer) {
        self.0.render(r);
    }
    fn mark_clean(&mut self) {
        self.0.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.0.is_dirty() {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for PortalIcon {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let mut d = OverlayDescriptor::popup(OverlayKind::CustomPopup, self.bounds());
        d.portal = true;
        Some(d)
    }
}

impl eui::WidgetSurface for PortalIcon {
    fn collect_icon_requests(&self, c: &mut IconRequestCollector) {
        self.0.collect_icon_requests(c);
    }
}
#[test]
fn detached_portal_and_snapshot_use_the_same_prepared_icon() {
    let resources = resources();
    let mut root = VBox::new();
    root.push(PortalIcon(Icon::from_ref(KEY)));
    let mut scene = UiScene::new(root);
    scene.set_icon_resources(resources.clone());
    let frame = scene.update(SIZE, UiInput::default());
    assert_eq!(image_vertices(&frame.compose_mesh()), 4);
    assert_eq!(image_vertices(&scene.mesh_snapshot(SIZE).combined_mesh), 4);
    assert_eq!(
        resources
            .borrow()
            .registry()
            .borrow()
            .stats()
            .rasterizations,
        1
    );
}

#[test]
fn scrolling_prepares_newly_visible_icons_in_retained_child_coordinates() {
    const SECOND: IconRef = IconRef::from_static("fixture/second");
    let mut p = pack(r#"<rect width="16" height="16"/>"#);
    let mut second = pack(r#"<circle cx="8" cy="8" r="7"/>"#).icons.remove(0);
    second.key = SECOND;
    p.icons.push(second);
    let mut registry = IconRegistry::default();
    registry.register_pack(p).unwrap();
    let resources = IconResourceContext::shared(registry);
    let mut content = VBox::new();
    content.set_padding(Vec2::ZERO);
    content.set_spacing(256.0);
    content.push(Icon::from_ref(KEY));
    let second_id = content.push(Icon::from_ref(SECOND));
    let mut scroll = ScrollView::with_content(Box::new(content));
    scroll.set_padding(Vec2::ZERO);
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    scene.set_icon_resources(resources.clone());

    scene.update(SIZE, UiInput::default());
    assert_eq!(resources.borrow().stats().bindings, 1);
    let before = scene.with_widget(second_id, Widget::bounds).unwrap();
    assert!(before.min.y > SIZE.y);
    scene
        .with_widget_mut_preserving_structure(scroll_id, |widget| {
            let scroll = widget.as_any_mut().downcast_mut::<ScrollView>().unwrap();
            assert!(scroll.vertical_scroll_range() > SIZE.y);
            scroll.set_scroll_offset(Vec2::new(0.0, scroll.vertical_scroll_range()));
        })
        .unwrap();
    let frame = scene.update(SIZE, UiInput::default());
    assert_eq!(scene.with_widget(second_id, Widget::bounds), Some(before));
    assert_eq!(resources.borrow().stats().bindings, 2);
    assert_eq!(
        resources
            .borrow()
            .registry()
            .borrow()
            .stats()
            .rasterizations,
        2
    );
    assert!(image_vertices(&frame.mesh) > 0);
    assert_eq!(
        image_vertices(&scene.mesh_snapshot(SIZE).combined_mesh),
        image_vertices(&frame.mesh)
    );
    assert!(!scene.needs_frame());
    assert!(!scene.update(SIZE, UiInput::default()).mesh_changed);
}

#[test]
fn raising_image_atlas_limits_wakes_idle_scene_and_retries_capacity_failure() {
    use eui::image::AtlasLimits;
    use std::{cell::RefCell, rc::Rc};
    let resources = resources();
    let images = Rc::new(RefCell::new(UiTextureAtlas::new(8, 8)));
    images
        .borrow_mut()
        .set_limits(AtlasLimits {
            max_dimension: 16,
            max_bytes: 1024,
        })
        .unwrap();
    let mut scene = UiScene::with_shared_resources(
        Icon::from_ref(KEY),
        FontAtlas::default_shared(),
        images.clone(),
    );
    scene.set_icon_resources(resources.clone());
    assert_eq!(
        image_vertices(&scene.update(SIZE, UiInput::default()).mesh),
        0
    );
    assert_eq!(resources.borrow().stats().failures, 1);
    assert!(!scene.needs_frame());
    assert!(!scene.update(SIZE, UiInput::default()).mesh_changed);

    images
        .borrow_mut()
        .set_limits(AtlasLimits {
            max_dimension: 64,
            max_bytes: 64 * 64 * 4,
        })
        .unwrap();
    assert!(scene.needs_frame());
    assert_eq!(
        image_vertices(&scene.update(SIZE, UiInput::default()).mesh),
        4
    );
    assert_eq!(resources.borrow().stats().failures, 0);
    assert_eq!(resources.borrow().diagnostics().count(), 1);
    assert_eq!(
        resources
            .borrow()
            .registry()
            .borrow()
            .stats()
            .rasterizations,
        1
    );
    assert!(!scene.needs_frame());
}

#[test]
fn atlas_domains_follow_atlas_lifetime_and_preserve_shared_scene_bindings() {
    let resources = resources();
    let images = UiTextureAtlas::default_shared();
    let font = FontAtlas::default_shared();
    let mut first =
        UiScene::with_shared_resources(Icon::from_ref(KEY), font.clone(), images.clone());
    let mut shared = UiScene::with_shared_resources(Icon::from_ref(KEY), font, images.clone());
    let mut independent = UiScene::new(Icon::from_ref(KEY));
    for scene in [&mut first, &mut shared, &mut independent] {
        scene.set_icon_resources(resources.clone());
        scene.update(SIZE, UiInput::default());
    }
    assert_eq!(resources.borrow().stats().atlas_domains, 2);
    assert_eq!(images.borrow().entry_count(), 1);
    drop(first);
    shared.mesh_snapshot(SIZE);
    assert_eq!(resources.borrow().stats().atlas_domains, 2);
    assert_eq!(images.borrow().entry_count(), 1);
    drop(independent);
    assert_eq!(image_vertices(&shared.mesh_snapshot(SIZE).combined_mesh), 4);
    assert_eq!(resources.borrow().stats().atlas_domains, 1);
    assert_eq!(images.borrow().entry_count(), 1);
    drop(shared);
    drop(images);
    assert_eq!(resources.borrow_mut().prune_retired_atlases(), 1);
    assert_eq!(resources.borrow().stats().atlas_domains, 0);
}

// 非 Portal 所有者在保留树内绘制普通内容，并像 Workbench 拖动所有者一样，
// 在全局预览阶段单独绘制图标。
struct PreviewIconOwner {
    icon: Icon,
    content: Icon,
    bounds: Rect,
}

impl PreviewIconOwner {
    fn new() -> Self {
        Self {
            icon: Icon::from_ref(KEY),
            content: Icon::from_ref(IconRef::from_static("fixture/missing")),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        }
    }
}

impl Widget for PreviewIconOwner {
    fn id(&self) -> WidgetId {
        self.icon.id()
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(64.0, 64.0)
    }
    fn layout(&mut self, origin: Vec2, _: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + self.preferred_size());
        self.icon.layout(origin, Vec2::splat(16.0));
        self.content
            .layout(origin + Vec2::new(0.0, 32.0), Vec2::splat(16.0));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&self.content);
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.content);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.content);
    }
    fn mark_clean(&mut self) {
        self.icon.mark_clean();
        self.content.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.icon.is_dirty() || self.content.is_dirty() {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for PreviewIconOwner {
    fn render_overlay(&self, renderer: &mut Renderer) {
        self.icon.render(renderer);
    }
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let mut descriptor = OverlayDescriptor::popup(OverlayKind::DragPreview, self.icon.bounds());
        descriptor.pointer_policy = OverlayPointerPolicy::PassThrough;
        Some(descriptor)
    }
}

impl eui::WidgetSurface for PreviewIconOwner {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        self.icon.collect_icon_requests(collector);
    }
}

fn blank_height(height: f32) -> SizeBox {
    let mut space = SizeBox::new();
    space.set_padding(Vec2::ZERO);
    space.set_height(Some(height));
    space
}

#[test]
fn scrolled_non_portal_preview_translates_mesh_and_keeps_normal_child_requests() {
    let resources = resources();
    let mut content = VBox::new();
    content.set_padding(Vec2::ZERO);
    content.set_spacing(0.0);
    content.push(blank_height(300.0));
    let owner_id = content.push(PreviewIconOwner::new());
    content.push(blank_height(300.0));
    let mut scroll = ScrollView::with_content(Box::new(content));
    scroll.set_padding(Vec2::ZERO);
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    scene.set_icon_resources(resources.clone());
    scene.update(SIZE, UiInput::default());
    assert_eq!(resources.borrow().stats().bindings, 0);
    assert_eq!(resources.borrow().stats().failures, 0);
    scene
        .with_widget_mut_preserving_structure(scroll_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0.0, 300.0));
        })
        .unwrap();
    let frame = scene.update(SIZE, UiInput::default());
    let entry = scene
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == owner_id)
        .unwrap();
    assert_eq!(entry.bounds.min, Vec2::ZERO);
    assert_eq!(resources.borrow().stats().bindings, 1);
    assert_eq!(resources.borrow().stats().failures, 1);
    let frame_mesh = frame.compose_mesh();
    let image_positions: Vec<_> = frame_mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 5.0)
        .map(|v| v.pos)
        .collect();
    assert_eq!(image_positions.len(), 4);
    assert!(
        image_positions
            .iter()
            .all(|p| p.x >= 0.0 && p.x <= 16.0 && p.y >= 0.0 && p.y <= 16.0)
    );
    let snapshot = scene.mesh_snapshot(SIZE);
    assert_eq!(
        snapshot
            .combined_mesh
            .vertices
            .iter()
            .filter(|v| v.mode == 5.0)
            .map(|v| v.pos)
            .collect::<Vec<_>>(),
        image_positions
    );
    assert!(!scene.needs_frame());
}

#[test]
fn viewport_fixed_modal_keeps_icon_position_under_scrolled_ancestor() {
    use eui::widgets::Modal;
    let resources = resources();
    let modal = Modal::new(Box::new(Icon::from_ref(KEY)));
    let modal_id = modal.id();
    let mut content = VBox::new();
    content.set_padding(Vec2::ZERO);
    content.set_spacing(0.0);
    content.push(blank_height(400.0));
    content.push(modal);
    content.push(blank_height(400.0));
    let mut scroll = ScrollView::with_content(Box::new(content));
    scroll.set_padding(Vec2::ZERO);
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    scene.set_icon_resources(resources);
    let before = scene.update(SIZE, UiInput::default());
    let before_mesh = before.compose_mesh();
    let positions: Vec<_> = before_mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 5.0)
        .map(|v| v.pos)
        .collect();
    assert_eq!(positions.len(), 4);
    scene
        .with_widget_mut_preserving_structure(scroll_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0.0, 300.0));
        })
        .unwrap();
    let after = scene.update(SIZE, UiInput::default());
    assert_eq!(
        scene
            .overlay_manager()
            .entries()
            .iter()
            .find(|entry| entry.owner == modal_id)
            .unwrap()
            .bounds,
        Rect::from_min_max(Vec2::ZERO, SIZE)
    );
    assert_eq!(
        after
            .compose_mesh()
            .vertices
            .iter()
            .filter(|v| v.mode == 5.0)
            .map(|v| v.pos)
            .collect::<Vec<_>>(),
        positions
    );
    assert!(!scene.needs_frame());
}

#[test]
fn a_portal_popup_preserves_its_scrolled_anchor_coordinates() {
    let resources = resources();
    let mut content = VBox::new();
    content.set_padding(Vec2::ZERO);
    content.set_spacing(0.0);
    content.push(blank_height(300.0));
    let owner_id = content.push(PortalIcon(Icon::from_ref(KEY)));
    content.push(blank_height(300.0));
    let mut scroll = ScrollView::with_content(Box::new(content));
    scroll.set_padding(Vec2::ZERO);
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    scene.set_icon_resources(resources.clone());
    scene.update(SIZE, UiInput::default());
    scene
        .with_widget_mut_preserving_structure(scroll_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0.0, 300.0));
        })
        .unwrap();
    let frame = scene.update(SIZE, UiInput::default());
    let entry = scene
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == owner_id)
        .unwrap();
    assert!(entry.portal);
    assert_eq!(entry.bounds.min, Vec2::ZERO);
    let frame_mesh = frame.compose_mesh();
    assert_eq!(image_vertices(&frame_mesh), 4);
    assert!(
        frame_mesh
            .vertices
            .iter()
            .filter(|v| v.mode == 5.0)
            .all(|v| v.pos.y >= 0.0 && v.pos.y <= 16.0)
    );
    assert_eq!(resources.borrow().stats().bindings, 1);
    assert!(!scene.needs_frame());
}
use eui::widgets::ScrollView;

struct SurfaceIconProbe {
    icon: Icon,
    renders: std::rc::Rc<std::cell::Cell<u32>>,
    collections: std::rc::Rc<std::cell::Cell<u32>>,
    request: bool,
}

impl SurfaceIconProbe {
    fn new(key: IconRef) -> Self {
        Self {
            icon: Icon::from_ref(key),
            renders: std::rc::Rc::default(),
            collections: std::rc::Rc::default(),
            request: true,
        }
    }
}

impl Widget for SurfaceIconProbe {
    fn id(&self) -> WidgetId {
        self.icon.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.icon.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.icon.layout(origin, size);
    }

    fn bounds(&self) -> Rect {
        self.icon.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.renders.set(self.renders.get() + 1);
        self.icon.render(renderer);
    }

    fn mark_clean(&mut self) {
        self.icon.mark_clean();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.icon.is_dirty() {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for SurfaceIconProbe {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        self.collections.set(self.collections.get() + 1);
        if self.request {
            self.icon.collect_icon_requests(collector);
        }
    }
}

#[test]
fn surface_resource_revision_preserves_unchanged_surface_generation_and_skips_idle_icon_walks() {
    const SECOND: IconRef = IconRef::from_static("fixture/second");
    let mut p = pack(r#"<rect width="16" height="16"/>"#);
    let mut second = pack(r#"<circle cx="8" cy="8" r="7"/>"#).icons.remove(0);
    second.key = SECOND;
    p.icons.push(second);
    let mut registry = IconRegistry::default();
    registry.register_pack(p).unwrap();
    let resources = IconResourceContext::shared(registry);
    resources.borrow_mut().set_prepare_limit(1);

    let first = SurfaceIconProbe::new(KEY);
    let second = SurfaceIconProbe::new(SECOND);
    let collections = [first.collections.clone(), second.collections.clone()];
    let mut root = HBox::new();
    let first = root.push(first);
    let second = root.push(second);
    let mut scene = UiScene::new(root);
    scene.set_icon_resources(resources);
    scene.set_surface_policy(first, UiSurfacePolicy::Cached);
    scene.set_surface_policy(second, UiSurfacePolicy::Cached);

    scene.update(SIZE, UiInput::default());
    let old = scene.surface_plans().to_vec();
    assert_eq!(old.len(), 2);
    assert_eq!(image_vertices(&old[0].mesh), 4);
    assert_eq!(image_vertices(&old[1].mesh), 0);
    for plan in &old {
        assert!(scene.set_surface_ready(plan.image, plan.generation, true));
    }

    scene.update(SIZE, UiInput::default());
    let prepared = scene.surface_plans().to_vec();
    // Unchanged surface keeps its GPU generation (no GPU re-render needed)
    // without needing per-surface icon-read spying.
    assert!(prepared[0].sampled);
    assert_eq!(prepared[0].generation, old[0].generation);
    assert!(!prepared[1].sampled);
    assert!(prepared[1].generation > old[1].generation);
    assert_eq!(image_vertices(&prepared[1].mesh), 4);
    assert!(scene.set_surface_ready(prepared[1].image, prepared[1].generation, true));

    // Settle one frame so both cached surfaces are sampled.
    scene.update(SIZE, UiInput::default());
    let settled_collections = [collections[0].get(), collections[1].get()];
    // Idle frames with no UI/resource changes skip whole-tree icon collection completely.
    let idle = scene.update(SIZE, UiInput::default());
    assert!(!idle.mesh_changed);
    assert_eq!(
        [collections[0].get(), collections[1].get()],
        settled_collections
    );

    // The raster remains cached by the atlas. What changed is availability in
    // the prepared frame, propagated through the scene's generic resource revision.
    scene.with_widget_mut_preserving_structure(second, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<SurfaceIconProbe>()
            .unwrap()
            .request = false;
    });
    scene.update(SIZE, UiInput::default());
    let retired = scene.surface_plans();
    assert!(retired[0].sampled);
    assert_eq!(retired[0].generation, old[0].generation);
    assert!(!retired[1].sampled);
    assert!(retired[1].generation > prepared[1].generation);
    assert_eq!(image_vertices(&retired[1].mesh), 0);
}
