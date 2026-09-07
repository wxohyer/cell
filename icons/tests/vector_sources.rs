use std::sync::Arc;

use cell_icons::{
    ColorMode, IconDescriptor, IconError, IconPack, IconRef, IconRegistry, IconSource, IconVariant,
    SourceKind,
};

const KEY: IconRef = IconRef::from_static("vector/shape");
const DESIGN: &str =
    r#"<svg viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20" fill="white"/></svg>"#;
const CHANGED: &str =
    r#"<svg viewBox="0 0 24 24"><rect x="8" y="8" width="8" height="8" fill="white"/></svg>"#;
const OPTICAL: &str =
    r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="5" fill="white"/></svg>"#;

fn svg_source(path: &str, svg: &str) -> IconSource {
    IconSource {
        kind: SourceKind::Svg,
        path: path.into(),
        bytes: Arc::from(svg.as_bytes()),
    }
}

fn descriptor(svg: &str) -> IconDescriptor {
    IconDescriptor {
        key: KEY,
        category: "test".into(),
        tags: Vec::new(),
        description: "vector source contract fixture".into(),
        license: "Cell-owned".into(),
        default_size: 16,
        color_mode: ColorMode::Symbolic,
        expected_view_box: Some([0.0, 0.0, 24.0, 24.0]),
        source: svg_source("shape.svg", svg),
        variants: Vec::new(),
    }
}

fn pack(icon: IconDescriptor) -> IconPack {
    IconPack {
        namespace: "vector".into(),
        icons: vec![icon],
        aliases: Vec::new(),
    }
}

#[test]
fn repeated_and_aliased_vector_reads_share_the_normalized_source() {
    let alias = IconRef::from_static("vector/alias");
    let mut package = pack(descriptor(DESIGN));
    package.aliases.push((alias.clone(), KEY));
    let mut registry = IconRegistry::default();
    registry.register_pack(package).unwrap();
    let before = registry.stats();
    let (first, mode) = registry.vector_source(&KEY).unwrap();
    for key in [&KEY, &alias] {
        let (again, next_mode) = registry.vector_source(key).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(mode, next_mode);
    }
    assert_eq!(mode, ColorMode::Symbolic);
    assert_eq!(first.size(), (24, 24));
    assert_eq!(registry.stats().parses, before.parses);
    assert_eq!(registry.stats().rasterizations, before.rasterizations);
}

#[test]
fn png_returns_an_explicit_no_vector_representation_error() {
    let mut icon = descriptor(DESIGN);
    icon.expected_view_box = None;
    icon.color_mode = ColorMode::Original;
    icon.source = IconSource {
        kind: SourceKind::Png,
        path: "bitmap.png".into(),
        bytes: Arc::from(include_bytes!("../packs/test/assets/bitmap.png").as_slice()),
    };
    let mut registry = IconRegistry::default();
    registry.register_pack(pack(icon)).unwrap();
    match registry.vector_source(&KEY) {
        Err(IconError::Unsupported(reason)) => assert_eq!(reason, "NoVectorRepresentation"),
        _ => panic!("PNG must explicitly reject vector requests"),
    }
    assert!(registry.prepare_raster(&KEY, 24, 24, 24).is_ok());
}

#[test]
fn changed_pack_gets_a_new_source_while_old_frames_keep_their_arc() {
    let mut registry = IconRegistry::default();
    let revision = registry.register_pack(pack(descriptor(DESIGN))).unwrap();
    let (old, _) = registry.vector_source(&KEY).unwrap();
    let old_pixels = old.rasterize(24, 24, true).unwrap();
    registry
        .replace_pack(pack(descriptor(CHANGED)), revision)
        .unwrap();
    let (new, _) = registry.vector_source(&KEY).unwrap();
    assert!(!Arc::ptr_eq(&old, &new));
    let new_pixels = new.rasterize(24, 24, true).unwrap();
    assert_ne!(old_pixels, new_pixels);
    drop(registry);
    assert_eq!(old.rasterize(24, 24, true).unwrap(), old_pixels);
    assert!(!old.tessellate(0.25, true).unwrap().indices.is_empty());
    assert_eq!(new.rasterize(24, 24, true).unwrap(), new_pixels);
}

#[test]
fn optical_raster_selection_never_changes_the_vector_design_source() {
    let mut icon = descriptor(DESIGN);
    icon.variants.push(IconVariant {
        logical_size: 16,
        source: svg_source("shape-16.svg", OPTICAL),
    });
    let mut registry = IconRegistry::default();
    registry.register_pack(pack(icon)).unwrap();
    let (design, _) = registry.vector_source(&KEY).unwrap();
    let expected_design = design.rasterize(32, 32, true).unwrap();
    let optical_pixels = registry.prepare_raster(&KEY, 32, 32, 16).unwrap();
    assert_ne!(optical_pixels.pixels.as_ref(), expected_design.as_slice());
    let default_pixels = registry.prepare_raster(&KEY, 32, 32, 24).unwrap();
    assert_eq!(default_pixels.pixels.as_ref(), expected_design.as_slice());
    let (after_ui_requests, _) = registry.vector_source(&KEY).unwrap();
    assert!(Arc::ptr_eq(&design, &after_ui_requests));
    assert_eq!(design.bytes_len(), DESIGN.len());
}
