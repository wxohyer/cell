use cell_graphics::UiMesh;
use eui::*;
use math::{Color32, Rect, Vec2};
use std::any::Any;

const SIZE: Vec2 = Vec2::new(600.0, 300.0);

fn many() -> String {
    (0x4e00..0x4e00 + 1200).filter_map(char::from_u32).collect()
}

fn assert_first_glyph(mesh: &UiMesh, atlas: &mut FontAtlas) {
    let expected = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    assert_eq!(mesh.glyphs[0].uv_min, expected.glyphs[0].uv_min);
    assert_eq!(mesh.glyphs[0].uv_max, expected.glyphs[0].uv_max);
    assert_eq!(mesh.font_mapping, Some(atlas.texture_version().mapping()));
}

#[test]
fn multiple_draws_and_retained_layout_use_final_atlas_dimensions() {
    let mut atlas = FontAtlas::default();
    let old = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    let dimensions = atlas.texture_dimensions();
    let mut renderer = Renderer::new(&mut atlas, None);
    renderer.draw_text_layout(&old, Color32::white()).unwrap();
    renderer.draw_text(Vec2::ZERO, &many(), Color32::white(), 32.0, None);
    renderer.draw_text_layout(&old, Color32::white()).unwrap();
    let mesh = renderer.into_mesh();
    assert!(atlas.texture_dimensions().1 > dimensions.1);
    assert_first_glyph(&mesh, &mut atlas);
    assert_eq!(
        mesh.glyphs.first().unwrap().uv_max,
        mesh.glyphs.last().unwrap().uv_max
    );
    let retained_mesh = {
        let mut renderer = Renderer::new(&mut atlas, None);
        renderer.draw_mesh(&mesh).unwrap();
        renderer.into_mesh()
    };
    assert_first_glyph(&retained_mesh, &mut atlas);
}

#[test]
fn reset_regenerates_old_layout_rasters_and_rejects_old_meshes() {
    let mut atlas = FontAtlas::default();
    let mut old = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    old.glyphs[0].rect.min.x += 50.0;
    old.glyphs[0].rect.max.x += 50.0;
    let mut renderer = Renderer::new(&mut atlas, None);
    renderer.draw_text_layout(&old, Color32::white()).unwrap();
    let old_mesh = renderer.into_mesh();
    atlas.set_scale_factor(2.0);
    let mut renderer = Renderer::new(&mut atlas, None);
    assert_eq!(
        renderer.draw_mesh(&old_mesh),
        Err(StaleMeshError::FontAtlas)
    );
    renderer.draw_text_layout(&old, Color32::white()).unwrap();
    let mesh = renderer.into_mesh();
    assert_first_glyph(&mesh, &mut atlas);
    assert_eq!(mesh.glyphs[0].min, old.glyphs[0].rect.min);
    let mut foreign = FontAtlas::default();
    assert_eq!(
        Renderer::new(&mut foreign, None).draw_text_layout(&old, Color32::white()),
        Err(StaleMeshError::FontAtlas)
    );
}

struct TextProbe {
    id: WidgetId,
    text: String,
    portal: bool,
    dirty: bool,
    bounds: Rect,
}

impl TextProbe {
    fn new(text: String, portal: bool) -> Self {
        Self {
            id: WidgetId::new_v4(),
            text,
            portal,
            dirty: true,
            bounds: Rect::from_min_max(Vec2::ZERO, SIZE),
        }
    }
}

impl Widget for TextProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(100.0, 30.0)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_text(self.bounds.min, &self.text, Color32::white(), 18.0, None);
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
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
}

impl eui::OverlayWidget for TextProbe {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.portal.then(|| {
            let mut descriptor = OverlayDescriptor::popup(OverlayKind::CustomPopup, self.bounds);
            descriptor.portal = true;
            descriptor
        })
    }
}

#[test]
fn portal_growth_rebases_already_rendered_base_and_export() {
    let mut root = VBox::new();
    root.push(TextProbe::new("A".into(), false));
    root.push(TextProbe::new(many(), true));
    let mut scene = UiScene::new(root);
    let font = scene.font_atlas();
    let dimensions = font.borrow().texture_dimensions();
    let frame = scene.update(SIZE, UiInput::default());
    assert!(font.borrow().texture_dimensions().1 > dimensions.1);
    assert_first_glyph(&frame.mesh, &mut font.borrow_mut());
    let idle = scene.update(SIZE, UiInput::default());
    assert!(!idle.mesh_changed);
    assert_first_glyph(&idle.mesh, &mut font.borrow_mut());
    let snapshot = scene.mesh_snapshot(SIZE);
    assert_first_glyph(&snapshot.combined_mesh, &mut font.borrow_mut());
    assert_eq!(
        (snapshot.font_atlas.width, snapshot.font_atlas.height),
        font.borrow().texture_dimensions()
    );
    for node in &snapshot.nodes {
        if !node.mesh.glyphs.is_empty() {
            assert_eq!(node.mesh.font_mapping, snapshot.combined_mesh.font_mapping);
        }
    }
}

#[cfg(feature = "retainer")]
#[test]
fn two_scenes_and_retainer_rebase_growth_and_repaint_after_reset() {
    let font = FontAtlas::default_shared();
    let retained = RetainerPanel::new(Box::new(TextProbe::new("A".into(), false)));
    let mut first = UiScene::with_shared_font(retained, font.clone());
    let mut second = UiScene::with_shared_font(TextProbe::new(many(), false), font.clone());
    let original = first.update(SIZE, UiInput::default());
    let dimensions = font.borrow().texture_dimensions();
    second.update(SIZE, UiInput::default());
    assert!(font.borrow().texture_dimensions().1 > dimensions.1);
    let grown = first.update(SIZE, UiInput::default());
    assert!(grown.mesh_changed);
    assert_first_glyph(&grown.mesh, &mut font.borrow_mut());
    assert_ne!(original.mesh.glyphs[0].uv_max, grown.mesh.glyphs[0].uv_max);
    font.borrow_mut().set_scale_factor(2.0);
    let reset = first.update(SIZE, UiInput::default());
    assert!(reset.mesh_changed);
    assert_first_glyph(&reset.mesh, &mut font.borrow_mut());
    let current = first.update(SIZE, UiInput::default());
    assert!(!current.mesh_changed);
    // 普通像素追加后，保留的几何仍可复用。
    font.borrow_mut().layout_text("B", 18.0, Vec2::ZERO, None);
    assert!(!first.update(SIZE, UiInput::default()).mesh_changed);
}

#[test]
fn cached_image_coordinates_follow_width_and_height_growth() {
    let font = FontAtlas::default_shared();
    let images = UiTextureAtlas::default_shared();
    let handle = images.borrow_mut().insert_rgba8(8, 8, &[255; 8 * 8 * 4]);
    let image = Image::new(Some(ImageSource::new(handle, Vec2::splat(8.0))));
    let mut scene = UiScene::with_shared_resources(image, font, images.clone());
    scene.update(SIZE, UiInput::default());
    images
        .borrow_mut()
        .insert_rgba8(512, 512, &vec![127; 512 * 512 * 4]);
    let changed = scene.update(SIZE, UiInput::default());
    assert!(changed.mesh_changed);
    let info = images.borrow().image_info(handle).unwrap();
    let vertices: Vec<_> = changed
        .mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 5.0)
        .collect();
    assert!(vertices.iter().any(|v| v.uv == info.uv_max));
    assert_eq!(
        changed.mesh.image_mapping,
        Some(images.borrow().texture_version().mapping())
    );
}
