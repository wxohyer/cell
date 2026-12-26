#[cfg(feature = "builtin")]
#[test]
fn every_approved_icon_has_visible_coverage_at_all_logical_sizes() {
    let mut registry = cell_icons::IconRegistry::default();
    let pack = cell_icons::builtin::pack().unwrap();
    let expected_count = pack.icons.len();
    assert!(expected_count > 0);
    registry.register_pack(pack).unwrap();
    let keys = registry.list().map(|d| d.key.clone()).collect::<Vec<_>>();
    assert_eq!(keys.len(), expected_count);
    for key in keys {
        for logical in [16u16, 20, 24, 32, 48] {
            for dpr in [1u32, 2] {
                let px = u32::from(logical) * dpr;
                let raster = registry.prepare_raster(&key, px, px, logical).unwrap();
                assert!(
                    raster.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 64),
                    "{key} at {logical}@{dpr}"
                );
            }
        }
    }
}

#[cfg(feature = "builtin")]
#[test]
fn browser_icons_use_optical_sources_at_both_device_pixel_ratios() {
    use cell_icons::{ColorMode, IconPack, IconRegistry, builtin};

    let pack = builtin::pack().unwrap();
    let mut registry = IconRegistry::default();
    registry.register_pack(pack.clone()).unwrap();
    for key in [
        builtin::navigation::FOLDER,
        builtin::navigation::FOLDER_OPEN,
        builtin::resources::BLUEPRINT_SCENE,
        builtin::resources::UI_SCENE,
        builtin::resources::SCENE_3D,
    ] {
        let descriptor = pack.icons.iter().find(|icon| icon.key == key).unwrap();
        assert_eq!(descriptor.color_mode, ColorMode::Symbolic);
        for logical in [16u16, 20, 24, 32, 48] {
            // Register the expected source alone, so an accidental fallback to the
            // default 24 px SVG cannot pass only because both sources are visible.
            let mut optical = descriptor.clone();
            if logical != 24 {
                optical.source = optical
                    .variants
                    .iter()
                    .find(|variant| variant.logical_size == logical)
                    .unwrap()
                    .source
                    .clone();
            }
            optical.expected_view_box = None;
            optical.variants.clear();
            let mut standalone = IconRegistry::default();
            standalone
                .register_pack(IconPack {
                    namespace: "cell".into(),
                    icons: vec![optical],
                    aliases: Vec::new(),
                })
                .unwrap();
            for dpr in [1u32, 2] {
                let px = u32::from(logical) * dpr;
                let actual = registry.prepare_raster(&key, px, px, logical).unwrap();
                let expected = standalone.prepare_raster(&key, px, px, logical).unwrap();
                assert_eq!(actual.key, expected.key, "{key} at {logical}@{dpr}");
                assert_eq!(actual.pixels, expected.pixels);
            }
        }
        assert_ne!(
            registry.raster_key(&key, 32, 32, 16).unwrap().digest,
            registry.raster_key(&key, 32, 32, 24).unwrap().digest,
            "16 px source must not collapse into default scaling: {key}"
        );
    }
}

#[cfg(feature = "builtin")]
#[test]
fn model_scene_and_prefab_have_distinct_silhouettes_in_lists_and_tiles() {
    use cell_icons::{IconRegistry, builtin};

    let mut registry = IconRegistry::default();
    registry.register_pack(builtin::pack().unwrap()).unwrap();
    for logical in [16u16, 48] {
        for dpr in [1u32, 2] {
            let px = u32::from(logical) * dpr;
            let masks = [
                builtin::resources::MODEL,
                builtin::resources::SCENE_3D,
                builtin::resources::PREFAB,
            ]
            .map(|key| {
                let icon = registry.prepare_raster(&key, px, px, logical).unwrap();
                icon.pixels
                    .chunks_exact(4)
                    .map(|pixel| pixel[3] > 64)
                    .collect::<Vec<_>>()
            });
            assert!(
                masks[0] != masks[1] && masks[1] != masks[2] && masks[0] != masks[2],
                "resource silhouettes must differ at {logical}@{dpr}"
            );
        }
    }
}

#[cfg(feature = "test-fixtures")]
#[test]
fn embedded_color_and_bitmap_fixtures_are_valid_packages() {
    let mut registry = cell_icons::IconRegistry::default();
    registry
        .register_pack(cell_icons::fixtures::pack().unwrap())
        .unwrap();
    let keys = registry.list().map(|d| d.key.clone()).collect::<Vec<_>>();
    assert_eq!(keys.len(), 3);
    for key in keys {
        assert!(
            registry
                .prepare_raster(&key, 48, 48, 24)
                .unwrap()
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0)
        );
    }
}

#[cfg(feature = "builtin")]
#[test]
fn theme_appearance_icons_are_registered() {
    use cell_icons::builtin;
    let pack = builtin::pack().unwrap();
    for key in [
        builtin::editor::THEME_SUN,
        builtin::editor::THEME_MOON,
        builtin::editor::THEME_AUTO,
    ] {
        assert!(
            pack.icons.iter().any(|icon| icon.key == key),
            "{key} 应在内置图标目录中"
        );
    }
}
