#[cfg(feature = "builtin")]
#[test]
fn every_approved_icon_has_visible_coverage_at_all_logical_sizes() {
    let mut registry = cell_icons::IconRegistry::default();
    registry
        .register_pack(cell_icons::builtin::pack().unwrap())
        .unwrap();
    let keys = registry.list().map(|d| d.key.clone()).collect::<Vec<_>>();
    assert_eq!(keys.len(), 40);
    for key in keys {
        for logical in [16u16, 20, 24, 32] {
            for dpr in [1u32, 2] {
                let px = u32::from(logical) * dpr;
                let raster = registry.prepare_raster(&key, px, px, logical).unwrap();
                assert!(
                    raster.pixels.chunks_exact(4).any(|p| p[3] > 64),
                    "{key} at {logical}@{dpr}"
                );
            }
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
                .chunks_exact(4)
                .any(|p| p[3] > 0)
        );
    }
}
