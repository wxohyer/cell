use std::sync::Arc;

use cell_icons::{
    ColorMode, IconDescriptor, IconError, IconPack, IconRef, IconRegistry, IconSource, IconVariant,
    RasterizedIcon, RegistryLimits, SourceKind,
};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

fn key(value: &str) -> IconRef {
    IconRef::parse(value).expect("fixture key is valid")
}

fn svg(body: &str) -> IconSource {
    let document = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">{body}</svg>"#
    );
    IconSource {
        kind: SourceKind::Svg,
        path: "fixture.svg".into(),
        bytes: Arc::from(document.into_bytes()),
    }
}

fn solid(color: &str) -> IconSource {
    svg(&format!(r#"<rect width="16" height="16" fill="{color}"/>"#))
}

fn png(width: u32, height: u32, pixels: &[u8]) -> IconSource {
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(pixels, width, height, ExtendedColorType::Rgba8)
        .expect("fixture PNG encoding succeeds");
    IconSource {
        kind: SourceKind::Png,
        path: "fixture.png".into(),
        bytes: bytes.into(),
    }
}

fn descriptor(name: &str, source: IconSource, color_mode: ColorMode) -> IconDescriptor {
    IconDescriptor {
        key: key(name),
        category: "test".into(),
        tags: vec!["fixture".into()],
        description: name.into(),
        license: "CC0-1.0".into(),
        default_size: 16,
        color_mode,
        expected_view_box: (source.kind == SourceKind::Svg).then_some([0.0, 0.0, 16.0, 16.0]),
        source,
        variants: Vec::new(),
    }
}

fn pack(namespace: &str, icons: Vec<IconDescriptor>) -> IconPack {
    IconPack {
        namespace: namespace.into(),
        icons,
        aliases: Vec::new(),
    }
}

fn pixel(raster: &RasterizedIcon, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * raster.key.width + x) * 4) as usize;
    raster.pixels[offset..offset + 4].try_into().unwrap()
}

fn prepare(registry: &mut IconRegistry, name: &str) -> Arc<RasterizedIcon> {
    registry.prepare_raster(&key(name), 16, 16, 16).unwrap()
}

#[test]
fn failed_registration_does_not_publish_earlier_valid_entries() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "stable",
            vec![descriptor("stable/old", solid("red"), ColorMode::Original)],
        ))
        .unwrap();
    let original = prepare(&mut registry, "stable/old");
    let revision = registry.revision();
    let stats = registry.stats();
    let mut broken = solid("blue");
    broken.bytes = Arc::from(&b"<svg><rect></svg>"[..]);
    let result = registry.register_pack(pack(
        "incoming",
        vec![
            descriptor("incoming/valid", solid("green"), ColorMode::Original),
            descriptor("incoming/broken", broken, ColorMode::Original),
        ],
    ));

    assert!(matches!(result, Err(IconError::Invalid(_))));
    assert_eq!(registry.revision(), revision);
    assert_eq!(registry.stats(), stats);
    assert_eq!(registry.package_revision("incoming"), None);
    assert!(registry.get(&key("incoming/valid")).is_none());
    assert!(Arc::ptr_eq(
        &original,
        &prepare(&mut registry, "stable/old")
    ));
}

#[test]
fn duplicate_key_and_duplicate_package_are_atomic_errors() {
    let mut registry = IconRegistry::default();
    let entry = descriptor("test/same", solid("red"), ColorMode::Original);
    assert!(matches!(
        registry.register_pack(pack("test", vec![entry.clone(), entry.clone()])),
        Err(IconError::Duplicate(_))
    ));
    assert_eq!(registry.revision(), 0);
    assert_eq!(registry.list().count(), 0);

    let revision = registry.register_pack(pack("test", vec![entry])).unwrap();
    let stats = registry.stats();
    assert!(matches!(
        registry.register_pack(pack(
            "test",
            vec![descriptor("test/new", solid("blue"), ColorMode::Original)]
        )),
        Err(IconError::Duplicate(_))
    ));
    assert_eq!(registry.revision(), revision);
    assert_eq!(registry.stats(), stats);
    assert!(registry.get(&key("test/new")).is_none());
}

#[test]
fn stale_or_invalid_replacement_keeps_old_revision_alias_and_raster() {
    let mut registry = IconRegistry::default();
    let mut initial = pack(
        "test",
        vec![descriptor(
            "test/current",
            solid("red"),
            ColorMode::Original,
        )],
    );
    initial.aliases.push((key("test/old"), key("test/current")));
    let revision = registry.register_pack(initial).unwrap();
    let original = prepare(&mut registry, "test/old");
    let stats = registry.stats();

    assert!(matches!(
        registry.replace_pack(pack("test", Vec::new()), revision + 1),
        Err(IconError::StaleRevision)
    ));
    let mut replacement = pack(
        "test",
        vec![descriptor(
            "test/current",
            solid("blue"),
            ColorMode::Original,
        )],
    );
    replacement
        .aliases
        .push((key("test/old"), key("test/absent")));
    assert!(matches!(
        registry.replace_pack(replacement, revision),
        Err(IconError::Missing(_))
    ));
    assert_eq!(registry.revision(), revision);
    assert_eq!(registry.package_revision("test"), Some(revision));
    assert_eq!(registry.stats(), stats);
    assert_eq!(
        registry.get(&key("test/old")).unwrap().key,
        key("test/current")
    );
    assert!(Arc::ptr_eq(&original, &prepare(&mut registry, "test/old")));
}

#[test]
fn successful_replacement_changes_content_without_mutating_returned_raster() {
    let mut registry = IconRegistry::default();
    let revision = registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/current",
                solid("red"),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    registry
        .register_pack(pack(
            "other",
            vec![descriptor(
                "other/keep",
                solid("green"),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    let old = prepare(&mut registry, "test/current");
    let next = registry
        .replace_pack(
            pack(
                "test",
                vec![descriptor(
                    "test/current",
                    solid("blue"),
                    ColorMode::Original,
                )],
            ),
            revision,
        )
        .unwrap();
    let current = prepare(&mut registry, "test/current");

    assert!(next > revision);
    assert_ne!(old.key, current.key);
    assert_eq!(pixel(&old, 8, 8), [255, 0, 0, 255]);
    assert_eq!(pixel(&current, 8, 8), [0, 0, 255, 255]);
    assert!(registry.get(&key("other/keep")).is_some());
}

#[test]
fn aliases_resolve_chains_and_reject_cycles_or_missing_targets_atomically() {
    for aliases in [
        vec![
            (key("test/a"), key("test/b")),
            (key("test/b"), key("test/a")),
        ],
        vec![(key("test/a"), key("test/absent"))],
    ] {
        let mut registry = IconRegistry::default();
        let mut candidate = pack(
            "test",
            vec![descriptor(
                "test/current",
                solid("red"),
                ColorMode::Original,
            )],
        );
        candidate.aliases = aliases;
        assert!(registry.register_pack(candidate).is_err());
        assert_eq!(registry.revision(), 0);
        assert_eq!(registry.list().count(), 0);
        assert!(registry.get(&key("test/a")).is_none());
    }

    let mut registry = IconRegistry::default();
    let mut candidate = pack(
        "test",
        vec![descriptor(
            "test/current",
            solid("red"),
            ColorMode::Original,
        )],
    );
    candidate.aliases = vec![
        (key("test/oldest"), key("test/old")),
        (key("test/old"), key("test/current")),
    ];
    registry.register_pack(candidate).unwrap();
    let canonical = prepare(&mut registry, "test/current");
    assert!(Arc::ptr_eq(
        &canonical,
        &prepare(&mut registry, "test/oldest")
    ));
    assert_eq!(registry.stats().rasterizations, 1);
    assert!(matches!(
        registry.prepare_raster(&key("test/absent"), 16, 16, 16),
        Err(IconError::Missing(_))
    ));
}

#[test]
fn icon_count_budget_includes_aliases_from_already_registered_packages() {
    let mut registry = IconRegistry::new(RegistryLimits {
        max_icons: 3,
        ..RegistryLimits::default()
    });
    let mut initial = pack(
        "first",
        vec![descriptor(
            "first/current",
            solid("red"),
            ColorMode::Original,
        )],
    );
    initial.aliases = vec![
        (key("first/old"), key("first/current")),
        (key("first/older"), key("first/old")),
    ];
    let revision = registry.register_pack(initial).unwrap();
    assert!(matches!(
        registry.register_pack(pack(
            "second",
            vec![descriptor("second/new", solid("blue"), ColorMode::Original)]
        )),
        Err(IconError::Budget(_))
    ));
    assert_eq!(registry.revision(), revision);
    assert!(registry.get(&key("second/new")).is_none());
}

#[test]
fn identical_source_bytes_share_normalization_and_raster_despite_different_keys_and_paths() {
    let mut registry = IconRegistry::default();
    let first = solid("red");
    let mut second = first.clone();
    second.path = "another-directory/same-pixels.svg".into();
    registry
        .register_pack(pack(
            "test",
            vec![
                descriptor("test/a", first, ColorMode::Original),
                descriptor("test/b", second, ColorMode::Original),
            ],
        ))
        .unwrap();

    let a = prepare(&mut registry, "test/a");
    let b = prepare(&mut registry, "test/b");
    assert_eq!(
        registry.stats().parses,
        1,
        "source identity is content, not key or path"
    );
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(registry.stats().rasterizations, 1);
    assert_eq!(registry.stats().raster_bytes, 16 * 16 * 4);
}

#[test]
fn color_mode_is_part_of_raster_identity() {
    let source = solid("red");
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "test",
            vec![
                descriptor("test/color", source.clone(), ColorMode::Original),
                descriptor("test/mask", source, ColorMode::Symbolic),
            ],
        ))
        .unwrap();
    let color = prepare(&mut registry, "test/color");
    let mask = prepare(&mut registry, "test/mask");
    assert_ne!(color.key, mask.key);
    assert_eq!(pixel(&color, 8, 8), [255, 0, 0, 255]);
    assert_eq!(pixel(&mask, 8, 8), [255, 255, 255, 255]);
}

#[test]
fn raster_lru_eviction_is_bounded_and_preserves_the_recent_entry() {
    let mut registry = IconRegistry::new(RegistryLimits {
        raster_bytes: 2 * 8 * 8 * 4,
        ..RegistryLimits::default()
    });
    registry
        .register_pack(pack(
            "test",
            ["red", "blue", "green"]
                .into_iter()
                .map(|color| {
                    descriptor(&format!("test/{color}"), solid(color), ColorMode::Original)
                })
                .collect(),
        ))
        .unwrap();
    let red = registry.prepare_raster(&key("test/red"), 8, 8, 8).unwrap();
    let blue = registry.prepare_raster(&key("test/blue"), 8, 8, 8).unwrap();
    assert!(Arc::ptr_eq(
        &red,
        &registry.prepare_raster(&key("test/red"), 8, 8, 8).unwrap()
    ));
    registry
        .prepare_raster(&key("test/green"), 8, 8, 8)
        .unwrap();
    assert_eq!(registry.stats().raster_bytes, 2 * 8 * 8 * 4);
    assert!(Arc::ptr_eq(
        &red,
        &registry.prepare_raster(&key("test/red"), 8, 8, 8).unwrap()
    ));
    let blue_again = registry.prepare_raster(&key("test/blue"), 8, 8, 8).unwrap();
    assert!(!Arc::ptr_eq(&blue, &blue_again));
    assert_eq!(blue.pixels, blue_again.pixels);
    assert_eq!(registry.stats().rasterizations, 4);
    assert_eq!(registry.stats().raster_bytes, 2 * 8 * 8 * 4);
}

#[test]
fn small_raster_combinations_bound_metadata_and_preserve_hot_and_returned_results() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "small",
            (0..16)
                .map(|index| {
                    descriptor(
                        &format!("small/i{index}"),
                        solid(&format!("#{index:06x}")),
                        ColorMode::Original,
                    )
                })
                .collect(),
        ))
        .unwrap();
    let first_key = key("small/i0");
    let first = registry.prepare_raster(&first_key, 1, 1, 1).unwrap();
    let second = registry.prepare_raster(&first_key, 1, 2, 2).unwrap();
    for index in 0..16 {
        let icon = key(&format!("small/i{index}"));
        for width in 1..=16 {
            for height in 1..=16 {
                registry
                    .prepare_raster(&icon, width, height, width.max(height) as u16)
                    .unwrap();
            }
        }
    }
    assert_eq!(registry.stats().rasterizations, 4096);
    assert_eq!(registry.stats().raster_bytes, 16 * 136 * 136 * 4);
    // Touch the oldest key: its identity must survive the next entry-cap eviction.
    assert!(Arc::ptr_eq(
        &first,
        &registry.prepare_raster(&first_key, 1, 1, 1).unwrap()
    ));
    registry.prepare_raster(&first_key, 17, 1, 17).unwrap();
    assert!(Arc::ptr_eq(
        &first,
        &registry.prepare_raster(&first_key, 1, 1, 1).unwrap()
    ));
    let second_again = registry.prepare_raster(&first_key, 1, 2, 2).unwrap();
    assert!(
        !Arc::ptr_eq(&second, &second_again),
        "small images must evict an LRU entry even below the pixel-byte budget"
    );
    assert_eq!(registry.stats().rasterizations, 4098);
    assert_eq!(
        second.pixels, second_again.pixels,
        "a previously returned Arc remains usable after cache eviction"
    );
    assert!(
        pixel(&second, 0, 0)[3] > 0,
        "the returned raster still has coverage after eviction"
    );
}

#[test]
fn oversized_raster_request_does_not_evict_a_valid_cached_result() {
    let mut registry = IconRegistry::new(RegistryLimits {
        raster_bytes: 16 * 16 * 4,
        ..RegistryLimits::default()
    });
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/current",
                solid("red"),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    let cached = prepare(&mut registry, "test/current");
    let stats = registry.stats();
    assert!(matches!(
        registry.prepare_raster(&key("test/current"), 32, 32, 32),
        Err(IconError::Budget(_))
    ));
    assert_eq!(registry.stats(), stats);
    assert!(Arc::ptr_eq(
        &cached,
        &prepare(&mut registry, "test/current")
    ));
}

#[test]
fn normalization_budget_failure_does_not_publish_a_package() {
    let mut registry = IconRegistry::new(RegistryLimits {
        source_bytes: 1,
        ..RegistryLimits::default()
    });
    assert!(matches!(
        registry.register_pack(pack(
            "test",
            vec![descriptor(
                "test/current",
                solid("red"),
                ColorMode::Original
            )]
        )),
        Err(IconError::Budget(_))
    ));
    assert_eq!(registry.revision(), 0);
    assert_eq!(registry.stats().source_bytes, 0);
    assert_eq!(registry.stats().icons, 0);
}

#[test]
fn supported_svg_shapes_and_group_transforms_produce_visible_geometry() {
    for (name, body) in [
        (
            "rect",
            r#"<rect x="2" y="2" width="12" height="12" fill="red"/>"#,
        ),
        ("circle", r#"<circle cx="8" cy="8" r="5" fill="red"/>"#),
        (
            "ellipse",
            r#"<ellipse cx="8" cy="8" rx="6" ry="4" fill="red"/>"#,
        ),
        (
            "line",
            r#"<line x1="2" y1="8" x2="14" y2="8" stroke="red" stroke-width="2"/>"#,
        ),
        (
            "polyline",
            r#"<polyline points="2,2 2,8 14,8" fill="none" stroke="red" stroke-width="2"/>"#,
        ),
        (
            "polygon",
            r#"<polygon points="2,2 14,2 14,14 2,14" fill="red"/>"#,
        ),
        ("path", r#"<path d="M2 2H14V14H2Z" fill="red"/>"#),
        (
            "group",
            r#"<g transform="translate(6 6)"><rect width="4" height="4" fill="red"/></g>"#,
        ),
    ] {
        let mut registry = IconRegistry::default();
        registry
            .register_pack(pack(
                "test",
                vec![descriptor("test/shape", svg(body), ColorMode::Original)],
            ))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let image = prepare(&mut registry, "test/shape");
        assert_eq!(pixel(&image, 8, 8), [255, 0, 0, 255], "{name}");
        assert_eq!(
            pixel(&image, 0, 0)[3],
            0,
            "{name}: uncovered area stays transparent"
        );
    }
}

#[test]
fn original_svg_retains_multiple_colors_and_gradient_paints() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "test",
            vec![
                descriptor(
                    "test/colors",
                    svg(r#"<rect width="8" height="16" fill="red"/><rect x="8" width="8" height="16" fill="blue"/>"#),
                    ColorMode::Original,
                ),
                descriptor(
                    "test/gradient",
                    svg(r##"<defs><linearGradient id="paint"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs><rect width="16" height="16" fill="url(#paint)"/>"##),
                    ColorMode::Original,
                ),
            ],
        ))
        .unwrap();
    let colors = prepare(&mut registry, "test/colors");
    assert_eq!(pixel(&colors, 3, 8), [255, 0, 0, 255]);
    assert_eq!(pixel(&colors, 12, 8), [0, 0, 255, 255]);
    let gradient = prepare(&mut registry, "test/gradient");
    let left = pixel(&gradient, 2, 8);
    let right = pixel(&gradient, 13, 8);
    assert!(left[0] > left[2] && right[2] > right[0]);
    assert_eq!((left[3], right[3]), (255, 255));
}

#[test]
fn symbolic_svg_preserves_stroke_holes_and_alpha_as_white_coverage() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/stroke",
                svg(r#"<rect x="2" y="2" width="12" height="12" fill="none" stroke="red" stroke-width="2" opacity="0.5"/>"#),
                ColorMode::Symbolic,
            )],
        ))
        .unwrap();
    let image = prepare(&mut registry, "test/stroke");
    assert_eq!(pixel(&image, 8, 8), [255, 255, 255, 0]);
    let stroke = pixel(&image, 2, 8);
    assert_eq!(&stroke[..3], &[255, 255, 255]);
    assert!((126..=129).contains(&stroke[3]));
}

#[test]
fn symbolic_svg_rejects_multiple_colors_and_gradients() {
    for source in [
        svg(
            r#"<rect width="8" height="16" fill="red"/><rect x="8" width="8" height="16" fill="blue"/>"#,
        ),
        svg(
            r##"<defs><linearGradient id="paint"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs><rect width="16" height="16" fill="url(#paint)"/>"##,
        ),
    ] {
        let mut registry = IconRegistry::default();
        assert!(matches!(
            registry.register_pack(pack(
                "test",
                vec![descriptor("test/invalid", source, ColorMode::Symbolic)]
            )),
            Err(IconError::Invalid(_))
        ));
        assert_eq!(registry.revision(), 0);
    }
}

#[test]
fn png_original_preserves_color_and_transparency_without_premultiplied_darkening() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/png",
                png(3, 1, &[255, 0, 0, 255, 255, 0, 0, 128, 0, 0, 255, 0]),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    let image = registry.prepare_raster(&key("test/png"), 3, 1, 3).unwrap();
    assert_eq!(pixel(&image, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&image, 1, 0), [255, 0, 0, 128]);
    assert_eq!(pixel(&image, 2, 0)[3], 0);

    let resized = registry
        .prepare_raster(&key("test/png"), 30, 10, 30)
        .unwrap();
    assert!(
        resized
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0 && p[3] < 255)
    );
    for p in resized
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] != 0)
    {
        assert_eq!(
            &p[..3],
            &[255, 0, 0],
            "transparent blue must not bleed into covered pixels"
        );
    }
}

#[test]
fn png_symbolic_masks_preserve_alpha_and_reject_visible_multicolor() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/mask",
                png(2, 1, &[255, 0, 0, 128, 0, 0, 255, 0]),
                ColorMode::Symbolic,
            )],
        ))
        .unwrap();
    let image = registry.prepare_raster(&key("test/mask"), 2, 1, 2).unwrap();
    assert_eq!(pixel(&image, 0, 0), [255, 255, 255, 128]);
    assert_eq!(pixel(&image, 1, 0), [255, 255, 255, 0]);
    let revision = registry.revision();
    assert!(matches!(
        registry.register_pack(pack(
            "bad",
            vec![descriptor(
                "bad/mask",
                png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]),
                ColorMode::Symbolic
            )]
        )),
        Err(IconError::Invalid(_))
    ));
    assert_eq!(registry.revision(), revision);
}

#[test]
fn original_png_without_resampling_preserves_low_alpha_straight_rgb() {
    let expected = [64, 128, 192, 1];
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/low-alpha",
                png(1, 1, &expected),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    let raster = registry
        .prepare_raster(&key("test/low-alpha"), 1, 1, 1)
        .unwrap();
    assert_eq!(pixel(&raster, 0, 0), expected);
}

#[test]
fn original_png_resampling_retains_low_alpha_color_and_interpolates_coverage() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/low-alpha",
                png(2, 1, &[64, 128, 192, 1, 64, 128, 192, 7]),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    let raster = registry
        .prepare_raster(&key("test/low-alpha"), 8, 4, 8)
        .unwrap();
    for p in raster.pixels.as_chunks::<4>().0 {
        assert!((1..=7).contains(&p[3]));
        for (actual, expected) in p[..3].iter().zip([64u8, 128, 192]) {
            assert!(
                actual.abs_diff(expected) <= 1,
                "resampling changed straight color: {p:?}"
            );
        }
    }
    assert_eq!(pixel(&raster, 0, 0)[3], 1);
    assert_eq!(pixel(&raster, 7, 0)[3], 7);
    assert!(
        raster
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 1 && p[3] < 7)
    );
}

#[test]
fn svg_invalid_xml_viewbox_and_unsupported_features_are_rejected() {
    for (document, unsupported) in [
        (
            r#"<svg xmlns="http://www.w3.org/2000/svg"><g></svg>"#,
            false,
        ),
        (
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 0 16"/>"#,
            false,
        ),
        (
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 NaN 16"/>"#,
            false,
        ),
        (
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><script/></svg>"#,
            true,
        ),
        (
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><use href="https://example.invalid/asset.svg#shape"/></svg>"#,
            true,
        ),
    ] {
        let mut registry = IconRegistry::default();
        let source = IconSource {
            kind: SourceKind::Svg,
            path: "invalid.svg".into(),
            bytes: Arc::from(document.as_bytes()),
        };
        let result = registry.register_pack(pack(
            "test",
            vec![descriptor("test/invalid", source, ColorMode::Original)],
        ));
        if unsupported {
            assert!(
                matches!(result, Err(IconError::Unsupported(_))),
                "{document}: {result:?}"
            );
        } else {
            assert!(
                matches!(result, Err(IconError::Invalid(_))),
                "{document}: {result:?}"
            );
        }
        assert_eq!(registry.revision(), 0);
    }
}

#[test]
fn malformed_png_and_mismatched_expected_viewbox_are_rejected() {
    let mut registry = IconRegistry::default();
    let invalid_png = IconSource {
        kind: SourceKind::Png,
        path: "invalid.png".into(),
        bytes: Arc::from(&b"not a PNG"[..]),
    };
    assert!(matches!(
        registry.register_pack(pack(
            "test",
            vec![descriptor("test/invalid", invalid_png, ColorMode::Original)]
        )),
        Err(IconError::Invalid(_))
    ));
    let mut wrong_viewbox = descriptor("test/wrong", solid("red"), ColorMode::Original);
    wrong_viewbox.expected_view_box = Some([0.0, 0.0, 24.0, 24.0]);
    assert!(matches!(
        registry.register_pack(pack("test", vec![wrong_viewbox])),
        Err(IconError::Invalid(_))
    ));
    assert_eq!(registry.stats().icons, 0);
}

#[test]
fn malformed_path_or_points_are_rejected_instead_of_publishing_an_empty_icon() {
    for body in [
        r#"<path d="M0 0 L nope" fill="red"/>"#,
        r#"<polyline points="0,0 8,nope 16,16" fill="none" stroke="red"/>"#,
    ] {
        let mut registry = IconRegistry::default();
        assert!(matches!(
            registry.register_pack(pack(
                "test",
                vec![descriptor("test/invalid", svg(body), ColorMode::Original)]
            )),
            Err(IconError::Invalid(_))
        ));
        assert_eq!(registry.revision(), 0);
        assert!(registry.get(&key("test/invalid")).is_none());
    }
}

fn manifest_entry(name: &str, path: &str) -> serde_json::Value {
    serde_json::json!({
        "name":name,"category":"test","tags":[],"description":"fixture",
        "license":"CC0","default_size":16,"color_mode":"original",
        "source":{"kind":"svg","path":path},"variants":[]
    })
}

fn manifest_json(entries: Vec<serde_json::Value>, aliases: serde_json::Value) -> String {
    serde_json::json!({"schema_id":"cell.icon_pack","schema_version":1,"namespace":"test","icons":entries,"aliases":aliases})
        .to_string()
}

#[test]
fn manifest_checks_all_structure_before_invoking_source_resolver() {
    let valid = manifest_entry("valid", "fixture.svg");
    let mut bad_size = manifest_entry("bad", "fixture.svg");
    bad_size["default_size"] = 0.into();
    let mut bad_variant = manifest_entry("bad", "fixture.svg");
    bad_variant["variants"] = serde_json::json!([
        {"logical_size":16,"source":{"kind":"svg","path":"fixture.svg"}},
        {"logical_size":16,"source":{"kind":"svg","path":"fixture.svg"}}
    ]);
    let mut conflicting_kind = manifest_entry("bad", "fixture.svg");
    conflicting_kind["source"]["kind"] = "png".into();
    let mut too_many_variants = manifest_entry("bad", "fixture.svg");
    too_many_variants["variants"]=serde_json::Value::Array((0..513).map(|_|serde_json::json!({"logical_size":16,"source":{"kind":"svg","path":"fixture.svg"}})).collect());
    for bad in [
        bad_size,
        bad_variant,
        conflicting_kind,
        too_many_variants,
        manifest_entry("Bad Name", "fixture.svg"),
        manifest_entry("bad", "./fixture.svg"),
        manifest_entry("bad", "assets/../fixture.svg"),
        manifest_entry("bad", "nul\0.svg"),
    ] {
        let json = manifest_json(vec![valid.clone(), bad], serde_json::json!({}));
        let mut calls = 0;
        assert!(
            IconPack::from_manifest(&json, |_| {
                calls += 1;
                Ok(solid("red").bytes)
            })
            .is_err()
        );
        assert_eq!(
            calls, 0,
            "no earlier valid source may load before a later structural error"
        );
    }
    for aliases in [
        serde_json::json!({"a":"b","b":"a"}),
        serde_json::json!({"old":"missing"}),
        serde_json::json!({"valid":"valid"}),
    ] {
        let json = manifest_json(vec![valid.clone()], aliases);
        let mut calls = 0;
        assert!(
            IconPack::from_manifest(&json, |_| {
                calls += 1;
                Ok(solid("red").bytes)
            })
            .is_err()
        );
        assert_eq!(calls, 0);
    }
}

#[test]
fn manifest_item_and_alias_limits_precede_source_loading() {
    for json in [
        manifest_json(
            (0..4097)
                .map(|i| manifest_entry(&format!("i/{i}"), "a.svg"))
                .collect(),
            serde_json::json!({}),
        ),
        manifest_json(
            vec![manifest_entry("current", "a.svg")],
            serde_json::Value::Object(
                (0..4096)
                    .map(|i| (format!("old/{i}"), "current".into()))
                    .collect(),
            ),
        ),
    ] {
        assert!(
            json.len() < 1024 * 1024,
            "fixture specifically exercises the item limit"
        );
        let mut calls = 0;
        let error = IconPack::from_manifest(&json, |_| {
            calls += 1;
            Ok(solid("red").bytes)
        })
        .unwrap_err();
        assert!(matches!(error, IconError::Budget(_)));
        assert_eq!(calls, 0);
    }
    let aliases: serde_json::Map<String, serde_json::Value> = (0..17)
        .map(|i| {
            (
                format!("a{i}"),
                if i == 16 {
                    "current".into()
                } else {
                    format!("a{}", i + 1).into()
                },
            )
        })
        .collect();
    let json = manifest_json(vec![manifest_entry("current", "a.svg")], aliases.into());
    let mut calls = 0;
    assert!(
        IconPack::from_manifest(&json, |_| {
            calls += 1;
            Ok(solid("red").bytes)
        })
        .is_err()
    );
    assert_eq!(calls, 0);
}

#[test]
fn duplicate_json_alias_keys_are_not_silently_overwritten() {
    let json = manifest_json(
        vec![manifest_entry("current", "a.svg")],
        serde_json::json!({}),
    );
    let json = json.replace(
        "\"aliases\":{}",
        "\"aliases\":{\"old\":\"current\",\"old\":\"current\"}",
    );
    let mut calls = 0;
    assert!(matches!(
        IconPack::from_manifest(&json, |_| {
            calls += 1;
            Ok(solid("red").bytes)
        }),
        Err(IconError::Invalid(_))
    ));
    assert_eq!(calls, 0);
}

#[test]
fn repeated_manifest_paths_share_one_resolver_result_including_variants() {
    let mut first = manifest_entry("first", "shared.svg");
    first["variants"] =
        serde_json::json!([{"logical_size":16,"source":{"kind":"svg","path":"shared.svg"}}]);
    let json = manifest_json(
        vec![first, manifest_entry("second", "shared.svg")],
        serde_json::json!({"old":"first"}),
    );
    let mut calls = 0;
    let pack = IconPack::from_manifest(&json, |_| {
        calls += 1;
        Ok(solid("red").bytes)
    })
    .unwrap();
    assert_eq!(calls, 1);
    assert!(Arc::ptr_eq(
        &pack.icons[0].source.bytes,
        &pack.icons[1].source.bytes
    ));
    assert!(Arc::ptr_eq(
        &pack.icons[0].source.bytes,
        &pack.icons[0].variants[0].source.bytes
    ));
}

#[test]
fn manifest_loader_stops_at_single_source_and_total_byte_limits() {
    let json = manifest_json(
        vec![
            manifest_entry("first", "a.svg"),
            manifest_entry("second", "b.svg"),
        ],
        serde_json::json!({}),
    );
    let oversized: Arc<[u8]> = vec![b' '; 1024 * 1024 + 1].into();
    let mut calls = 0;
    assert!(matches!(
        IconPack::from_manifest(&json, |_| {
            calls += 1;
            Ok(oversized.clone())
        }),
        Err(IconError::Budget(_))
    ));
    assert_eq!(calls, 1);
    let json = manifest_json(
        (0..18)
            .map(|i| manifest_entry(&format!("i/{i}"), &format!("s{i}.svg")))
            .collect(),
        serde_json::json!({}),
    );
    let payload: Arc<[u8]> = vec![b' '; 1024 * 1024].into();
    let mut calls = 0;
    assert!(matches!(
        IconPack::from_manifest(&json, |_| {
            calls += 1;
            Ok(payload.clone())
        }),
        Err(IconError::Budget(_))
    ));
    assert_eq!(
        calls, 16,
        "do not resolve another path once the total byte budget is full"
    );
}

#[test]
fn malformed_svg_presentation_values_are_errors_instead_of_backend_fallbacks() {
    for attribute in [
        "fill=\"not-a-color\"",
        "stroke=\"rgb(bad)\"",
        "color=\"#nope\"",
        "transform=\"translate(bad)\"",
        "transform=\"scale(1e100)\"",
        "opacity=\"NaN\"",
        "opacity=\"5px\"",
        "fill-opacity=\"bad\"",
        "stroke-width=\"-2\"",
        "stroke-linejoin=\"typo\"",
        "stroke-miterlimit=\"0\"",
        "stroke-dasharray=\"1 bad\"",
        "stroke-dasharray=\"1 -2\"",
        "paint-order=\"stroke stroke\"",
        "fill=\"url(#missing)\"",
    ] {
        let mut registry = IconRegistry::default();
        let source = svg(&format!("<rect width=\"16\" height=\"16\" {attribute}/>"));
        assert!(
            matches!(
                registry.register_pack(pack(
                    "test",
                    vec![descriptor("test/bad", source, ColorMode::Original)]
                )),
                Err(IconError::Invalid(_))
            ),
            "{attribute}"
        );
        assert_eq!(registry.revision(), 0);
    }
}

#[test]
fn supported_svg_inheritance_percent_opacity_and_local_gradient_paints_remain_valid() {
    for body in [
        r#"<g color="red" fill="currentColor" opacity="50%"><rect width="16" height="16" fill="inherit"/></g>"#,
        r##"<defs><linearGradient id="g" gradientTransform="translate(0 0)" gradientUnits="objectBoundingBox" spreadMethod="pad"><stop offset="0%" stop-color="red"/><stop offset="100%" stop-color="blue"/></linearGradient></defs><rect width="16" height="16" fill="url('#g')"/>"##,
        r#"<rect x="1" y="1" width="14" height="14" fill="none" stroke="red" stroke-width="2" stroke-linecap="round" stroke-linejoin="miter-clip" stroke-dasharray="3 1" stroke-dashoffset="-1"/>"#,
    ] {
        let mut registry = IconRegistry::default();
        registry
            .register_pack(pack(
                "test",
                vec![descriptor("test/valid", svg(body), ColorMode::Original)],
            ))
            .unwrap();
        assert!(
            prepare(&mut registry, "test/valid")
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0)
        );
    }
}

#[test]
fn mixed_svg_optical_and_png_density_variants_are_rejected_atomically() {
    for (base, variant) in [
        (solid("red"), png(1, 1, &[0, 0, 255, 255])),
        (png(1, 1, &[255, 0, 0, 255]), solid("blue")),
    ] {
        let mut registry = IconRegistry::default();
        let mut entry = descriptor("test/mixed", base, ColorMode::Original);
        entry.variants.push(IconVariant {
            logical_size: 32,
            source: variant,
        });
        assert!(matches!(
            registry.register_pack(pack("test", vec![entry])),
            Err(IconError::Invalid(_))
        ));
        assert_eq!(registry.revision(), 0);
        assert_eq!(registry.stats().icons, 0);
    }
}

#[test]
fn raster_dimensions_obey_configured_limit_and_reject_zero_or_overflow() {
    let mut registry = IconRegistry::new(RegistryLimits {
        max_dimension: 32,
        ..RegistryLimits::default()
    });
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/current",
                solid("red"),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    let boundary = registry
        .prepare_raster(&key("test/current"), 32, 32, 32)
        .unwrap();
    assert_eq!(boundary.pixels.len(), 32 * 32 * 4);
    let stats = registry.stats();
    for (width, height) in [(0, 16), (16, 0), (33, 16), (16, 33), (u32::MAX, u32::MAX)] {
        assert!(matches!(
            registry.prepare_raster(&key("test/current"), width, height, 16),
            Err(IconError::Budget(_))
        ));
    }
    assert_eq!(registry.stats(), stats);
}

#[test]
fn descriptor_size_and_absolute_raster_dimension_limits_are_enforced() {
    for size in [0, 513, u16::MAX] {
        let mut registry = IconRegistry::default();
        let mut entry = descriptor("test/current", solid("red"), ColorMode::Original);
        entry.default_size = size;
        assert!(matches!(
            registry.register_pack(pack("test", vec![entry])),
            Err(IconError::Invalid(_))
        ));
        assert_eq!(registry.revision(), 0);
    }

    let mut registry = IconRegistry::new(RegistryLimits {
        max_dimension: u32::MAX,
        ..RegistryLimits::default()
    });
    registry
        .register_pack(pack(
            "test",
            vec![descriptor(
                "test/current",
                solid("red"),
                ColorMode::Original,
            )],
        ))
        .unwrap();
    assert!(
        registry
            .raster_key(&key("test/current"), 512, 512, 32)
            .is_ok()
    );
    assert!(matches!(
        registry.raster_key(&key("test/current"), 513, 1, 32),
        Err(IconError::Budget(_))
    ));
    assert_eq!(registry.stats().rasterizations, 0);
}

#[test]
fn intrinsic_non_square_svg_is_contained_without_changing_requested_slot() {
    let source = IconSource {
        kind: SourceKind::Svg,
        path: "wide.svg".into(),
        bytes: Arc::from(
            &br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 8"><rect width="16" height="8" fill="red"/></svg>"#[..],
        ),
    };
    let mut entry = descriptor("test/wide", source, ColorMode::Original);
    entry.expected_view_box = Some([0.0, 0.0, 16.0, 8.0]);
    let mut registry = IconRegistry::default();
    registry.register_pack(pack("test", vec![entry])).unwrap();
    let image = prepare(&mut registry, "test/wide");
    assert_eq!((image.key.width, image.key.height), (16, 16));
    assert_eq!(image.pixels.len(), 16 * 16 * 4);
    assert_eq!(pixel(&image, 8, 1)[3], 0);
    assert_eq!(pixel(&image, 8, 8), [255, 0, 0, 255]);
    assert_eq!(pixel(&image, 8, 14)[3], 0);
}

#[test]
fn manifest_baseline_headers_reject_before_resolving_any_source() {
    let current: serde_json::Value =
        serde_json::from_str(include_str!("../packs/test/manifest.json")).unwrap();
    let mut invalids = Vec::new();
    for field in ["schema_id", "schema_version"] {
        let mut v = current.clone();
        v.as_object_mut().unwrap().remove(field);
        invalids.push(v);
    }
    for (field, value) in [
        ("schema_id", serde_json::json!("cell.material")),
        ("schema_version", serde_json::json!(2)),
    ] {
        let mut v = current.clone();
        v[field] = value;
        invalids.push(v);
    }
    for invalid in invalids {
        let reads = std::cell::Cell::new(0);
        assert!(
            IconPack::from_manifest(&invalid.to_string(), |_| {
                reads.set(reads.get() + 1);
                Err(IconError::Invalid(
                    "must not resolve invalid manifest".into(),
                ))
            })
            .is_err()
        );
        assert_eq!(reads.get(), 0);
    }
}

#[cfg(feature = "builtin")]
#[test]
fn three_camera_controller_svgs_have_distinct_visible_16_and_24_rasters() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(cell_icons::builtin::pack().unwrap())
        .unwrap();
    for size in [16, 24] {
        let mut rasters = std::collections::HashSet::new();
        for name in [
            "cell/resources/camera-orbit",
            "cell/resources/camera-planar",
            "cell/resources/camera-fly",
        ] {
            let icon = registry.get(&key(name)).unwrap();
            assert_eq!(icon.default_size, 24);
            assert!(
                icon.variants
                    .iter()
                    .any(|variant| variant.logical_size == 16)
            );
            let raster = registry
                .prepare_raster(&key(name), size, size, size as u16)
                .unwrap();
            assert!(
                raster
                    .pixels
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .any(|alpha| *alpha != 0)
            );
            assert!(
                rasters.insert(raster.pixels.to_vec()),
                "camera controller icons must remain visually distinct"
            );
        }
    }
}
