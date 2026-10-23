use super::*;
use crate::font::{FontAtlas, TextLayout, data, manager};
use math::Color32;

fn atlas() -> FontAtlas {
    let mut manager = FontManager::new();
    manager.isolate_parsed_cache();
    FontAtlas::with_manager(manager)
}
fn measure(atlas: &mut FontAtlas, text: &str) -> Arc<MeasuredText> {
    atlas
        .try_measure_text_with_request_and_options(
            text,
            26.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap()
}
fn paint(atlas: &mut FontAtlas, text: &str, origin: Vec2) -> TextLayout {
    atlas
        .try_layout_text_with_request_and_options(
            text,
            26.0,
            origin,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap()
}
fn assert_sampling(atlas: &FontAtlas, layout: &TextLayout) {
    for glyph in &layout.glyphs {
        let info = &atlas.glyphs[&glyph.key];
        assert_eq!((glyph.uv_min, glyph.uv_max), (info.uv_min, info.uv_max));
    }
}
#[test]
fn alternating_public_paint_keeps_one_logical_entry_per_text_and_respects_public_rects() {
    let mut atlas = atlas();
    let version = atlas.texture_version();
    let first = measure(&mut atlas, "ABBA");
    let second = measure(&mut atlas, "CDEF");
    assert_eq!(atlas.glyph_rasterizations(), 0);
    assert_eq!(atlas.texture_version(), version);
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        0
    );
    let a = paint(&mut atlas, "ABBA", Vec2::ZERO);
    let b = paint(&mut atlas, "CDEF", Vec2::ZERO);
    let rasters = atlas.glyph_rasterizations();
    for offset in [Vec2::new(5.0, 7.0), Vec2::new(-2.0, 9.0)] {
        for (text, previous) in [("ABBA", &a), ("CDEF", &b)] {
            let moved = paint(&mut atlas, text, offset);
            assert_sampling(&atlas, &moved);
            for (old, new) in previous.glyphs.iter().zip(&moved.glyphs) {
                assert_eq!(new.rect.min, old.rect.min + offset);
                assert_eq!(new.rect.max, old.rect.max + offset);
            }
        }
    }
    assert!(Arc::ptr_eq(&first, &measure(&mut atlas, "ABBA")));
    assert!(Arc::ptr_eq(&second, &measure(&mut atlas, "CDEF")));
    let residency = atlas.logical_measurement_residency();
    assert_eq!(
        (residency.entries, residency.paint_projection_entries),
        (2, 2)
    );
    assert_eq!(atlas.glyph_rasterizations(), rasters);
    let mut edited = a.clone();
    edited.glyphs[0].rect.min += Vec2::new(40.0, 20.0);
    edited.glyphs[0].rect.max += Vec2::new(40.0, 20.0);
    let mut renderer = crate::Renderer::new(&mut atlas, None);
    renderer
        .draw_text_layout(&edited, Color32::white())
        .unwrap();
    let mesh = renderer.into_mesh();
    assert_eq!(mesh.glyphs[0].min, edited.glyphs[0].rect.min);
    assert_eq!(mesh.glyphs[0].max, edited.glyphs[0].rect.max);
}
#[test]
fn cloned_same_stamp_measured_cannot_bypass_late_dimension_source_or_instance_checks() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "AB");
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let pixels = atlas.atlas.clone();
    let version = atlas.texture_version();
    let mut bad = (*measured).clone();
    bad.glyphs
        .last_mut()
        .unwrap()
        .paint_rect
        .as_mut()
        .unwrap()
        .max
        .x += 1.0;
    assert_eq!(
        atlas.prepare_measured_text(&bad, Vec2::ZERO).unwrap_err(),
        FontLoadError::AtlasDimensions
    );
    assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
    let mut bad = (*measured).clone();
    bad.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
    assert_eq!(
        atlas.prepare_measured_text(&bad, Vec2::ZERO).unwrap_err(),
        FontLoadError::Invalid("retained glyph font source identity changed")
    );
    assert!(atlas.take_error().is_some());
    let mut bad = (*measured).clone();
    let last = bad.glyphs.last_mut().unwrap();
    last.key.instance = last.key.instance.with_ppem(52.0).unwrap();
    assert_eq!(
        atlas.prepare_measured_text(&bad, Vec2::ZERO).unwrap_err(),
        FontLoadError::AtlasDimensions
    );
    assert!(atlas.take_error().is_some());
    assert_eq!(atlas.atlas, pixels);
    assert_eq!(atlas.texture_version(), version);
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        1
    );
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
}
#[test]
fn projection_uses_absolute_pixels_across_growth_and_retires_on_nonshrinking_trim() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "A");
    let first = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let base = atlas.text_layout_cache_memory().0
        - atlas
            .logical_measurement_residency()
            .paint_projection_payload_bytes;
    let dimensions = atlas.texture_dimensions();
    atlas.trim_glyph_cache();
    assert_eq!(atlas.texture_dimensions(), dimensions);
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        0
    );
    assert_eq!(atlas.text_layout_cache_memory().0, base);
    assert!(Arc::ptr_eq(&measured, &measure(&mut atlas, "A")));
    let old = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let old_pixels = atlas.layout_pixel_uvs(&old).unwrap();
    atlas.cursor_x = atlas.width - 1;
    atlas.cursor_y = atlas.height - 1;
    atlas.row_height = 0;
    paint(&mut atlas, "B", Vec2::ZERO);
    assert!(atlas.height > dimensions.1);
    let grown = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_sampling(&atlas, &grown);
    assert_eq!(atlas.layout_pixel_uvs(&old).unwrap(), old_pixels);
    assert_eq!(atlas.layout_pixel_uvs(&grown).unwrap(), old_pixels);
    assert_ne!(first.version.content_epoch, grown.version.content_epoch);
}
#[test]
fn limits_dpr_and_both_catalog_mutators_retire_only_at_their_success_boundaries() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "A");
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let bytes = atlas.text_layout_cache_memory();
    let mut rejected = atlas.limits();
    rejected.max_dimension = 1;
    assert_eq!(
        atlas.set_limits(rejected),
        Err(FontLoadError::AtlasCapacity)
    );
    assert_eq!(atlas.text_layout_cache_memory(), bytes);
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        1
    );
    let mut accepted = atlas.limits();
    accepted.max_glyphs = 1;
    atlas.set_limits(accepted).unwrap();
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        0
    );
    assert!(Arc::ptr_eq(&measured, &measure(&mut atlas, "A")));
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    atlas.set_scale_factor(2.0);
    assert_eq!(atlas.logical_measurement_residency().entries, 0);
    assert!(atlas.prepare_measured_text(&measured, Vec2::ZERO).is_err());
    atlas.take_error();
    let resized = measure(&mut atlas, "A");
    atlas.prepare_measured_text(&resized, Vec2::ZERO).unwrap();
    let epoch = atlas.texture_version().content_epoch;
    atlas
        .add_font_from_bytes(manager::test_font_bytes())
        .unwrap();
    assert_eq!(atlas.texture_version().content_epoch, epoch); // append clears catalog, not pixels
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        0
    );
    let appended = measure(&mut atlas, "A");
    atlas.prepare_measured_text(&appended, Vec2::ZERO).unwrap();
    let _ = atlas.font_manager_mut();
    assert!(atlas.texture_version().content_epoch > epoch);
    assert_eq!(atlas.logical_measurement_residency().entries, 0);
}
#[test]
fn optional_projection_refusal_keeps_successful_pixels_and_dynamic_admission_uses_original_lru() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "ABBA");
    let service = atlas.measurement_service();
    let base = service.cache_memory().0;
    lock(&service.state).max_bytes = base;
    let first = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert!(!first.glyphs.is_empty());
    assert_eq!(atlas.last_error(), None);
    assert_eq!(service.residency().paint_projection_entries, 0);
    assert_eq!(service.cache_memory().0, base);
    assert!(Arc::ptr_eq(&measured, &measure(&mut atlas, "ABBA")));
    lock(&service.state).max_bytes = base + 8192;
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let residency = service.residency();
    assert!(residency.paint_projection_payload_bytes > 0);
    assert_eq!(
        residency.accounted_entry_bytes,
        base + residency.paint_projection_payload_bytes
    );
    atlas.trim_glyph_cache();
    assert_eq!(service.cache_memory().0, base);
    assert_eq!(service.residency().entries, 1);
}
#[test]
fn dynamic_payload_evicts_other_logical_entries_and_atlas_drop_releases_payload_with_external_arcs()
{
    let mut atlas = atlas();
    let old = measure(&mut atlas, "A");
    let target = measure(&mut atlas, "BCDE");
    let service = atlas.measurement_service();
    let logical_only = service.cache_memory().0;
    lock(&service.state).max_bytes = logical_only;
    atlas.prepare_measured_text(&target, Vec2::ZERO).unwrap();
    assert_eq!(service.residency().entries, 1);
    assert_eq!(service.residency().paint_projection_entries, 1);
    assert!(old.cache_locator.as_ref().unwrap().key.upgrade().is_none());
    // An externally retained old logical result can still paint but cannot resurrect its retired slot.
    atlas.prepare_measured_text(&old, Vec2::ZERO).unwrap();
    assert_eq!(service.residency().entries, 1);
    let before = service.residency();
    drop(atlas);
    let after = service.residency();
    assert_eq!(after.entries, 1);
    assert_eq!(after.paint_projection_payload_bytes, 0);
    assert_eq!(
        after.accounted_entry_bytes,
        before.accounted_entry_bytes - before.paint_projection_payload_bytes
    );
    assert!(!target.glyphs.is_empty()); // external measured Arc does not retain the projection
}
#[test]
fn a_shared_logical_entry_has_one_atlas_slot_and_never_grants_cross_atlas_layout_sampling() {
    let mut a = atlas();
    let measured = measure(&mut a, "AB");
    let layout_a = a.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let service = a.measurement_service();
    let mut b = FontAtlas::with_manager(a.manager.clone());
    b.measurement = service.clone();
    b._projection_owner = service.projection_owner(b.texture_version().identity);
    let layout_b = b.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_sampling(&b, &layout_b);
    assert!(b.layout_pixel_uvs(&layout_a).is_err());
    assert_eq!(service.residency().paint_projection_entries, 1);
    a.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    drop(b); // b's retired atlas UUID must not clear a's replacement slot
    assert_eq!(service.residency().paint_projection_entries, 1);
    drop(a);
    assert_eq!(service.residency().paint_projection_entries, 0);
}
#[test]
fn ttc_face_index_and_same_fontid_in_another_manager_remain_full_identity_checks() {
    let bytes = data::test_two_face_collection();
    let mut manager = FontManager::empty();
    manager.isolate_parsed_cache();
    let a = manager
        .register_font_collection_face("UI", &bytes, 0)
        .unwrap();
    let b = manager
        .register_font_collection_face("Mono", &bytes, 1)
        .unwrap();
    let mut atlas = FontAtlas::with_manager(manager);
    let service = atlas.measurement_service();
    let ui = service
        .try_measure_text_with_chain("iiiiWW", 26.0, TextLayoutOptions::default(), &[a])
        .unwrap();
    let mono = service
        .try_measure_text_with_chain("iiiiWW", 26.0, TextLayoutOptions::default(), &[b])
        .unwrap();
    let ui_layout = atlas.prepare_measured_text(&ui, Vec2::ZERO).unwrap();
    let mono_layout = atlas.prepare_measured_text(&mono, Vec2::ZERO).unwrap();
    assert_ne!(ui_layout.bounds.width(), mono_layout.bounds.width());
    assert_eq!(service.residency().paint_projection_entries, 2);
    let mut bad = (*ui).clone();
    bad.glyphs[0].key.collection_index = 1;
    assert!(atlas.prepare_measured_text(&bad, Vec2::ZERO).is_err());
    atlas.take_error();
    let mut other_manager = FontManager::empty();
    other_manager.isolate_parsed_cache();
    assert_eq!(
        other_manager
            .register_font("Unrelated", manager::test_font_bytes())
            .unwrap(),
        a
    );
    let mut other = FontAtlas::with_manager(other_manager);
    other.measurement = service.clone();
    other._projection_owner = service.projection_owner(other.texture_version().identity);
    assert!(
        service
            .with_paint_projection(&ui, atlas.paint_qualification(&ui), &other.manager, |_| Ok(
                ()
            ))
            .is_err()
    );
    assert!(other.prepare_measured_text(&ui, Vec2::ZERO).is_err());
    other.take_error();
    atlas.prepare_measured_text(&ui, Vec2::ZERO).unwrap();
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn unavailable_source_fallback_does_not_acquire_a_locator_or_projection_and_recovery_can_cache() {
    let fixture = crate::font::FontSourceRecoveryFixture::new("paint-projection-source-recovery");
    let mut atlas = FontAtlas::with_manager(fixture.manager.clone());
    fixture.hide();
    let fallback = measure(&mut atlas, "iiiiWW");
    assert!(!fallback.is_reusable());
    assert!(fallback.cache_locator.is_none());
    atlas.prepare_measured_text(&fallback, Vec2::ZERO).unwrap();
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        0
    );
    fixture.restore();
    let recovered = measure(&mut atlas, "iiiiWW");
    assert!(recovered.is_reusable());
    assert!(
        recovered
            .glyphs
            .iter()
            .all(|glyph| glyph.key.font_id == fixture.primary.0)
    );
    atlas.prepare_measured_text(&recovered, Vec2::ZERO).unwrap();
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        1
    );
}
#[test]
fn later_face_failure_does_not_publish_a_projection_or_keep_provisional_pixels() {
    let mut atlas = atlas();
    let valid = measure(&mut atlas, "B中");
    let mut bad = (*valid).clone();
    assert_ne!(
        bad.glyphs[0].key.source,
        bad.glyphs.last().unwrap().key.source
    );
    bad.glyphs
        .last_mut()
        .unwrap()
        .paint_rect
        .as_mut()
        .unwrap()
        .max
        .x += 1.0;
    let pixels = atlas.atlas.clone();
    assert_eq!(
        atlas.prepare_measured_text(&bad, Vec2::ZERO).unwrap_err(),
        FontLoadError::AtlasDimensions
    );
    assert_eq!(atlas.atlas, pixels);
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        0
    );
    atlas.take_error();
    atlas.prepare_measured_text(&valid, Vec2::ZERO).unwrap();
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .paint_projection_entries,
        1
    );
}

#[test]
fn capacity_byte_overflow_is_refused_before_optional_allocation_or_admission() {
    assert_eq!(PaintProjection::checked_payload_bytes(usize::MAX, 0), None);
    assert_eq!(PaintProjection::checked_payload_bytes(0, usize::MAX), None);
    let almost_full = usize::MAX / std::mem::size_of::<PaintSample>();
    assert_eq!(PaintProjection::checked_payload_bytes(almost_full, 2), None);
}

#[test]
fn raster_target_refuses_replacing_a_published_key_under_the_same_epoch() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "A");
    let old = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let pixels = atlas.atlas.clone();
    let version = atlas.texture_version();
    let pending = [crate::font::PendingGlyph {
        key: measured.glyphs[0].key.clone(),
        expected: None,
    }];
    let requests = [crate::font::RasterBatchRequest {
        token: 0,
        source: pending[0].key.source,
        collection_index: pending[0].key.collection_index,
        glyph: pending[0].key.glyph_index as u32,
        instance: &pending[0].key.instance,
    }];
    let mut target = crate::font::AtlasRasterTarget {
        atlas: &mut atlas,
        pending: &pending,
        journal: Vec::new(),
    };
    assert!(matches!(
        crate::font::RasterBatchTarget::begin(&mut target, &requests),
        Err(FontLoadError::Invalid(_))
    ));
    drop(target);
    assert_eq!(atlas.atlas, pixels);
    assert_eq!(atlas.texture_version(), version);
    let again = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_eq!(
        atlas.layout_pixel_uvs(&old).unwrap(),
        atlas.layout_pixel_uvs(&again).unwrap()
    );
}

struct UvBitProducer;
impl crate::font::ProjectedUvProducer for UvBitProducer {
    type Output = (usize, [u32; 4]);
    #[inline(always)]
    fn produce(&mut self, sample: &PaintSample, min: Vec2, max: Vec2) -> Self::Output {
        (
            sample.glyph,
            [
                min.x.to_bits(),
                min.y.to_bits(),
                max.x.to_bits(),
                max.y.to_bits(),
            ],
        )
    }
}

fn normalized_sample_bits(
    samples: &[PaintSample],
    dimensions: (u32, u32),
) -> Vec<(usize, [u32; 4])> {
    let before: Vec<_> = samples
        .iter()
        .map(|s| {
            (
                s.glyph,
                [
                    s.pixel_min.x.to_bits(),
                    s.pixel_min.y.to_bits(),
                    s.pixel_max.x.to_bits(),
                    s.pixel_max.y.to_bits(),
                ],
            )
        })
        .collect();
    let mut result = Vec::new();
    result.try_reserve_exact(samples.len()).unwrap();
    let reserved = (result.as_ptr(), result.capacity());
    FontAtlas::for_each_projected_uv(samples, dimensions, &mut UvBitProducer, &mut result);
    assert_eq!((result.as_ptr(), result.capacity()), reserved);
    assert_eq!(result.len(), samples.len());
    for ((sample, (index, _)), (old_index, old_bits)) in samples.iter().zip(&result).zip(before) {
        assert_eq!(*index, old_index);
        assert_eq!(
            [
                sample.pixel_min.x.to_bits(),
                sample.pixel_min.y.to_bits(),
                sample.pixel_max.x.to_bits(),
                sample.pixel_max.y.to_bits()
            ],
            old_bits
        );
    }
    result
}
#[inline(never)]
fn original_division_bits(sample: &PaintSample, dimensions: (u32, u32)) -> [u32; 4] {
    // Opaque denominators retain a real independent division oracle, rather than
    // allowing compile-time power-of-two simplification to mirror the new loop.
    let width = std::hint::black_box(dimensions.0 as f32);
    let height = std::hint::black_box(dimensions.1 as f32);
    [
        (sample.pixel_min.x / width).to_bits(),
        (sample.pixel_min.y / height).to_bits(),
        (sample.pixel_max.x / width).to_bits(),
        (sample.pixel_max.y / height).to_bits(),
    ]
}
#[test]
fn power_of_two_projection_loop_is_bit_exact_for_all_bounded_integer_pixels_and_fractional_edges() {
    for width_power in 0..=13 {
        for height_power in 0..=13 {
            let width = 1_u32 << width_power;
            let height = 1_u32 << height_power;
            let mut samples: Vec<_> = (0..=width.max(height))
                .map(|p| PaintSample {
                    glyph: p as usize,
                    pixel_min: Vec2::new(p.min(width) as f32, p.min(height) as f32),
                    pixel_max: Vec2::new((p + 1).min(width) as f32, (p + 1).min(height) as f32),
                })
                .collect();
            for coordinate in [
                -0.0,
                f32::from_bits(1),
                f32::from_bits(0x007f_ffff),
                f32::MIN_POSITIVE,
                0.25,
                0.5,
            ] {
                samples.push(PaintSample {
                    glyph: samples.len(),
                    pixel_min: Vec2::new(coordinate, coordinate),
                    pixel_max: Vec2::new(width as f32 - 0.5, height as f32 - 0.5),
                });
            }
            let actual = normalized_sample_bits(&samples, (width, height));
            for (sample, (_, bits)) in samples.iter().zip(actual) {
                assert_eq!(
                    bits,
                    original_division_bits(sample, (width, height)),
                    "extent {width}x{height}, glyph {}",
                    sample.glyph
                );
            }
        }
    }
}
#[test]
fn private_non_power_of_two_projection_loop_keeps_original_division_bits() {
    let samples = [
        PaintSample {
            glyph: 7,
            pixel_min: Vec2::new(9.0, 5.0),
            pixel_max: Vec2::new(13.0, 17.0),
        },
        PaintSample {
            glyph: 3,
            pixel_min: Vec2::new(-0.0, 0.0),
            pixel_max: Vec2::new(0.5, 2049.0),
        },
    ];
    for dimensions in [
        (600, 768),
        (768, 600),
        (512, 8191),
        (8191, 512),
        (1000, 1000),
        (3, 5),
    ] {
        let actual = normalized_sample_bits(&samples, dimensions);
        for (sample, (_, bits)) in samples.iter().zip(actual) {
            assert_eq!(bits, original_division_bits(sample, dimensions));
        }
    }
    let actual = normalized_sample_bits(&samples, (600, 768));
    assert_eq!(actual[0].1[0], 0x3c75_c28f); // 9/600; reciprocal multiplication would be ...290.
    assert_eq!(actual[0].1[1], 0x3bd5_5555); // 5/768; reciprocal multiplication would be ...556.
}
#[test]
fn projected_thousand_sample_minmax_remain_bit_exact_through_power_of_two_growth() {
    let samples: Vec<_> = (0..1000)
        .map(|index| {
            let x = (index % 512) as f32;
            let y = (index * 37 % 512) as f32;
            PaintSample {
                glyph: index,
                pixel_min: Vec2::new(x, y),
                pixel_max: Vec2::new(x + 1.0, y + 1.0),
            }
        })
        .collect();
    for dimensions in [
        (512, 512),
        (512, 1024),
        (1024, 1024),
        (2048, 4096),
        (8192, 8192),
    ] {
        let actual = normalized_sample_bits(&samples, dimensions);
        for (sample, (_, bits)) in samples.iter().zip(actual) {
            assert_eq!(bits, original_division_bits(sample, dimensions));
            let physical = [
                f32::from_bits(bits[0]) * dimensions.0 as f32,
                f32::from_bits(bits[1]) * dimensions.1 as f32,
                f32::from_bits(bits[2]) * dimensions.0 as f32,
                f32::from_bits(bits[3]) * dimensions.1 as f32,
            ];
            assert_eq!(
                physical.map(f32::to_bits),
                [
                    sample.pixel_min.x.to_bits(),
                    sample.pixel_min.y.to_bits(),
                    sample.pixel_max.x.to_bits(),
                    sample.pixel_max.y.to_bits()
                ]
            );
        }
    }
}

// These fixtures exercise private output-copy semantics. They do not feed an axis
// location to a static font or claim public variable-font selection/rendering.
fn private_copy_projection(atlas: &FontAtlas, measured: &MeasuredText) -> PaintProjection {
    let mut samples = Vec::new();
    let mut sources = Vec::new();
    let mut all_empty = true;
    for (index, glyph) in measured.glyphs.iter().enumerate() {
        if glyph.paint_rect.is_none() {
            continue;
        }
        let source = PaintSource {
            font: FontId(glyph.key.font_id),
            source: glyph.key.source,
            collection_index: glyph.key.collection_index,
        };
        if !sources.contains(&source) {
            sources.push(source);
        }
        PaintProjection::include_sample_coordinates(&mut all_empty, &glyph.key);
        let x = (index * 11) as f32;
        let y = (index * 7) as f32;
        samples.push(PaintSample {
            glyph: index,
            pixel_min: Vec2::new(x, y),
            pixel_max: Vec2::new(x + 5.0, y + 9.0),
        });
    }
    PaintProjection {
        qualification: atlas.paint_qualification(measured),
        samples,
        sources,
        all_sample_coordinates_empty: all_empty,
    }
}
fn private_copy_values(
    atlas: &FontAtlas,
    measured: &MeasuredText,
    projection: &PaintProjection,
    origin: Vec2,
) -> Vec<crate::font::TextGlyph> {
    let mut output = crate::font::TextGlyphPaintOutput { origin };
    let mut values = Vec::new();
    values.try_reserve_exact(projection.samples.len()).unwrap();
    let reserved = (values.as_ptr(), values.capacity());
    FontAtlas::extend_qualified_projection_output(
        measured,
        projection,
        atlas.texture_dimensions(),
        &mut output,
        &mut values,
    );
    assert_eq!((values.as_ptr(), values.capacity()), reserved);
    values
}
fn assert_copied_key_and_geometry(
    actual: &crate::font::TextGlyph,
    expected: &crate::font::TextGlyph,
) {
    use std::hash::{Hash, Hasher};
    let hash = |key: &crate::font::GlyphKey| {
        let mut state = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut state);
        state.finish()
    };
    assert_eq!(actual.key, expected.key);
    assert_eq!(hash(&actual.key), hash(&expected.key));
    assert_eq!(actual.key.font_id, expected.key.font_id);
    assert_eq!(actual.key.source, expected.key.source);
    assert_eq!(actual.key.collection_index, expected.key.collection_index);
    assert_eq!(actual.key.glyph_index, expected.key.glyph_index);
    assert_eq!(
        actual.key.instance.ppem().to_bits(),
        expected.key.instance.ppem().to_bits()
    );
    assert_eq!(actual.key.instance, expected.key.instance); // includes hint/coordinates, not capacity
    assert_eq!(actual.logical_px.to_bits(), expected.logical_px.to_bits());
    let bits = |glyph: &crate::font::TextGlyph| {
        [
            glyph.rect.min.x,
            glyph.rect.min.y,
            glyph.rect.max.x,
            glyph.rect.max.y,
            glyph.uv_min.x,
            glyph.uv_min.y,
            glyph.uv_max.x,
            glyph.uv_max.y,
        ]
        .map(f32::to_bits)
    };
    assert_eq!(bits(actual), bits(expected));
}
#[test]
fn actual_empty_output_matches_ordinary_clone_for_all_identity_fields_and_instance_bits() {
    let mut atlas = atlas();
    let original = measure(&mut atlas, "ABBA");
    for ppem in [18.25_f32, 31.5] {
        for hint in [false, true] {
            let mut private = (*original).clone();
            for (index, glyph) in private.glyphs.iter_mut().enumerate() {
                glyph.key.instance = crate::font::InstanceKey::new(ppem, &[], hint).unwrap();
                glyph.logical_px = ppem;
                // Copy-only identities are deliberately distinct; no font access/render occurs.
                glyph.key.font_id = index as u16;
                glyph.key.source = uuid::Uuid::new_v4();
                glyph.key.collection_index = index as u32 + 2;
                glyph.key.glyph_index += index + 1;
            }
            let fast = private_copy_projection(&atlas, &private);
            assert!(fast.all_sample_coordinates_empty);
            let mut ordinary = private_copy_projection(&atlas, &private);
            ordinary.all_sample_coordinates_empty = false; // conservative ordinary-clone control
            let origin = Vec2::new(14.5, -6.25);
            let copied = private_copy_values(&atlas, &private, &fast, origin);
            let cloned = private_copy_values(&atlas, &private, &ordinary, origin);
            assert_eq!(copied.len(), private.glyphs.len());
            for (a, b) in copied.iter().zip(&cloned) {
                assert_copied_key_and_geometry(a, b);
                assert_eq!(a.key.instance.coordinates_bytes(), 0);
            }
        }
    }
}
#[test]
fn actual_general_output_preserves_zero_nonzero_reserved_and_mixed_tail_coordinates() {
    let mut atlas = atlas();
    let original = measure(&mut atlas, "ABBA");
    for mode in 0..4 {
        let mut private = (*original).clone();
        let last = private.glyphs.len() - 1;
        for (index, glyph) in private.glyphs.iter_mut().enumerate() {
            glyph.key.instance = if mode == 2 {
                crate::font::InstanceKey::reserved_empty_coordinates_for_test(18.25, false, 8)
            } else {
                let coords: &[i16] = match mode {
                    0 => &[0, 0],
                    1 => &[8192, -4096],
                    3 if index == last => &[4096],
                    _ => &[],
                };
                crate::font::InstanceKey::new(18.25, coords, false).unwrap()
            };
            glyph.logical_px = 18.25;
        }
        let projection = private_copy_projection(&atlas, &private);
        assert!(
            !projection.all_sample_coordinates_empty,
            "case{mode} must use ordinary Clone"
        );
        let origin = Vec2::new(-4.0, 9.5);
        let actual = private_copy_values(&atlas, &private, &projection, origin);
        let mut baseline = crate::font::TextGlyphPaintOutput { origin };
        for (sample, value) in projection.samples.iter().zip(&actual) {
            let info = crate::font::GlyphInfo {
                uv_min: Vec2::new(
                    sample.pixel_min.x / atlas.width as f32,
                    sample.pixel_min.y / atlas.height as f32,
                ),
                uv_max: Vec2::new(
                    sample.pixel_max.x / atlas.width as f32,
                    sample.pixel_max.y / atlas.height as f32,
                ),
                size: sample.pixel_max - sample.pixel_min,
            };
            let glyph = &private.glyphs[sample.glyph];
            let expected = crate::font::MeasuredPaintOutput::make::<false>(
                &mut baseline,
                glyph,
                glyph.paint_rect.unwrap(),
                &info,
            );
            assert_copied_key_and_geometry(value, &expected);
        }
        assert_eq!(actual.len(), private.glyphs.len());
        // Formula has no key copying, independent of coordinate modes.
        let mut quads = crate::font::PixelQuadPaintOutput {
            origin,
            size: Vec2::new(atlas.width as f32, atlas.height as f32),
        };
        let mut output = Vec::new();
        output.try_reserve_exact(projection.samples.len()).unwrap();
        FontAtlas::extend_qualified_projection_output(
            &private,
            &projection,
            atlas.texture_dimensions(),
            &mut quads,
            &mut output,
        );
        for ((sample, (rect, min, max)), glyph) in
            projection.samples.iter().zip(output).zip(&private.glyphs)
        {
            assert_eq!(rect.min, glyph.paint_rect.unwrap().min + origin);
            assert_eq!(min, sample.pixel_min);
            assert_eq!(max, sample.pixel_max);
        }
    }
}
fn slot_empty_proof(service: &LogicalMeasurementService, measured: &MeasuredText) -> Option<bool> {
    let key = measured.cache_locator.as_ref()?.key.upgrade()?;
    let state = lock(&service.state);
    let entry = state.layouts.peek(key.as_ref())?;
    assert!(std::ptr::eq(entry.value.as_ref(), measured));
    entry
        .projection
        .as_ref()
        .map(|projection| projection.all_sample_coordinates_empty)
}
#[test]
fn published_empty_proof_obeys_exact_pointer_fixed_slot_budget_and_retirement() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "A");
    let service = atlas.measurement_service();
    let base = service.cache_memory().0;
    eprintln!(
        "empty-proof fixed bytes: CachedMeasurement={} OptionPaintProjection={} PaintProjection={}",
        std::mem::size_of::<CachedMeasurement>(),
        std::mem::size_of::<Option<PaintProjection>>(),
        std::mem::size_of::<PaintProjection>()
    );
    lock(&service.state).max_bytes = base;
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_eq!(slot_empty_proof(&service, &measured), None);
    assert_eq!(service.cache_memory().0, base);
    lock(&service.state).max_bytes = base + 8192;
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_eq!(slot_empty_proof(&service, &measured), Some(true));
    let residency = service.residency();
    assert_eq!(
        residency.accounted_entry_bytes,
        base + residency.paint_projection_payload_bytes
    );
    let mut cloned = (*measured).clone();
    cloned.glyphs[0].key.instance =
        crate::font::InstanceKey::reserved_empty_coordinates_for_test(26.0, true, 8);
    assert!(
        service
            .with_paint_projection(
                &cloned,
                atlas.paint_qualification(&cloned),
                &atlas.manager,
                |_| Ok(())
            )
            .unwrap()
            .is_none()
    );
    // Same stamp/equal key with a distinct payload pointer must retain ordinary strict preparation.
    atlas.prepare_measured_text(&cloned, Vec2::ZERO).unwrap();
    assert_eq!(slot_empty_proof(&service, &measured), Some(true));
    let mut limits = atlas.limits();
    limits.max_dimension = 1;
    assert!(atlas.set_limits(limits).is_err());
    assert_eq!(slot_empty_proof(&service, &measured), Some(true));
    let mut limits = atlas.limits();
    limits.max_glyphs = 1;
    atlas.set_limits(limits).unwrap();
    assert_eq!(slot_empty_proof(&service, &measured), None);
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_eq!(slot_empty_proof(&service, &measured), Some(true));
    atlas.trim_glyph_cache();
    assert_eq!(slot_empty_proof(&service, &measured), None);
    assert_eq!(service.cache_memory().0, base);
    assert!(Arc::ptr_eq(&measured, &measure(&mut atlas, "A")));
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    atlas.set_scale_factor(2.0);
    assert_eq!(service.residency().entries, 0);
    assert_eq!(service.residency().paint_projection_entries, 0);
}

fn projection_lru_text_order(service: &LogicalMeasurementService) -> Vec<String> {
    lock(&service.state)
        .layouts
        .iter()
        .map(|(key, _)| key.text.clone())
        .collect()
}
#[test]
fn canonical_mru_and_non_mru_output_preserve_recency_and_actual_eviction() {
    let mut atlas = atlas();
    let service = atlas.measurement_service();
    // Establish the third layout's actual base charge without a sampling payload.
    let future = measure(&mut atlas, "EFEF");
    let future_bytes = service.cache_memory().0;
    drop(future);
    service.trim_cache();
    let a = measure(&mut atlas, "ABBA");
    let b = measure(&mut atlas, "CDDC");
    let expected = atlas.prepare_measured_text(&a, Vec2::ZERO).unwrap();
    atlas.prepare_measured_text(&b, Vec2::ZERO).unwrap();
    assert!(Arc::ptr_eq(&b, &measure(&mut atlas, "CDDC")));
    assert_eq!(projection_lru_text_order(&service), ["CDDC", "ABBA"]);
    let before = (
        service.cache_stats(),
        service.cache_memory(),
        service.residency().paint_projection_payload_bytes,
    );
    let rasters = atlas.glyph_rasterizations();
    for _ in 0..2 {
        // First call is not MRU; the second call is already the canonical MRU.
        let actual = atlas.prepare_measured_text(&a, Vec2::ZERO).unwrap();
        assert_eq!(actual.glyphs.len(), expected.glyphs.len());
        for (actual, expected) in actual.glyphs.iter().zip(&expected.glyphs) {
            assert_copied_key_and_geometry(actual, expected);
        }
        assert_sampling(&atlas, &actual);
        assert_eq!(projection_lru_text_order(&service), ["ABBA", "CDDC"]);
        assert_eq!(
            (
                service.cache_stats(),
                service.cache_memory(),
                service.residency().paint_projection_payload_bytes,
            ),
            before
        );
    }
    {
        let mut state = lock(&service.state);
        let (_, victim) = state.layouts.peek_lru().unwrap();
        assert!(future_bytes <= victim.bytes); // Only the old LRU needs eviction.
        state.max_bytes = state.bytes;
    }
    let c = measure(&mut atlas, "EFEF");
    assert_eq!(projection_lru_text_order(&service), ["EFEF", "ABBA"]);
    assert!(a.cache_locator.as_ref().unwrap().key.upgrade().is_some());
    assert!(b.cache_locator.as_ref().unwrap().key.upgrade().is_none());
    assert!(c.cache_locator.as_ref().unwrap().key.upgrade().is_some());
    assert_eq!(service.residency().entries, 2);
    assert_eq!(service.residency().paint_projection_entries, 1);
    assert_eq!(atlas.glyph_rasterizations(), rasters);
}
#[test]
fn equal_key_with_noncanonical_allocation_keeps_exact_payload_and_hash_lookup_recency() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "ABBA");
    let expected = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let service = atlas.measurement_service();
    let canonical = measured
        .cache_locator
        .as_ref()
        .unwrap()
        .key
        .upgrade()
        .unwrap();
    let equal_key = Arc::new(canonical.as_ref().clone());
    assert_eq!(canonical, equal_key);
    assert!(!Arc::ptr_eq(&canonical, &equal_key));
    let original_payload_pointer = Arc::as_ptr(&measured);
    drop(measured);
    // Only the real cache Arc owns this payload now. Change its weak locator in
    // place, preserving the exact MeasuredText address and all sampling data.
    let measured = {
        let mut state = lock(&service.state);
        let entry = state.layouts.get_mut(canonical.as_ref()).unwrap();
        let unique = Arc::get_mut(&mut entry.value).unwrap();
        unique.cache_locator.as_mut().unwrap().key = Arc::downgrade(&equal_key);
        assert_eq!(
            entry.value.as_ref() as *const MeasuredText,
            original_payload_pointer
        );
        entry.value.clone()
    };
    let _other = measure(&mut atlas, "CDDC");
    assert_eq!(projection_lru_text_order(&service), ["CDDC", "ABBA"]);
    let before = (service.cache_stats(), service.cache_memory());
    let projected = service
        .with_paint_projection(
            &measured,
            atlas.paint_qualification(&measured),
            &atlas.manager,
            |projection| Ok(projection.samples.len()),
        )
        .unwrap();
    assert_eq!(projected, Some(expected.glyphs.len()));
    assert_eq!(projection_lru_text_order(&service), ["ABBA", "CDDC"]);
    {
        let state = lock(&service.state);
        let (head_key, entry) = state.layouts.peek_mru().unwrap();
        let locator_key = measured
            .cache_locator
            .as_ref()
            .unwrap()
            .key
            .upgrade()
            .unwrap();
        assert!(!Arc::ptr_eq(head_key, &locator_key));
        assert!(std::ptr::eq(entry.value.as_ref(), measured.as_ref()));
    }
    // Even at the head, a value-equal but different allocation uses the fallback.
    let actual = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_eq!(actual.glyphs.len(), expected.glyphs.len());
    for (actual, expected) in actual.glyphs.iter().zip(&expected.glyphs) {
        assert_copied_key_and_geometry(actual, expected);
    }
    assert_eq!(projection_lru_text_order(&service), ["ABBA", "CDDC"]);
    assert_eq!((service.cache_stats(), service.cache_memory()), before);
}
#[test]
fn mru_lookup_keeps_serial_pointer_stamp_projection_and_source_rejections() {
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "ABBA");
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let service = atlas.measurement_service();
    let key = measured
        .cache_locator
        .as_ref()
        .unwrap()
        .key
        .upgrade()
        .unwrap();
    let qualification = atlas.paint_qualification(&measured);
    let _other = measure(&mut atlas, "CDDC");
    let mut wrong_qualification = qualification;
    wrong_qualification.content_epoch += 1;
    assert!(
        service
            .with_paint_projection::<()>(
                &measured,
                wrong_qualification,
                &atlas.manager,
                |_| panic!("unqualified output must not run"),
            )
            .unwrap()
            .is_none()
    );
    // A rejected non-MRU lookup still promotes before testing qualification.
    assert_eq!(projection_lru_text_order(&service), ["ABBA", "CDDC"]);
    let before = (service.cache_stats(), service.cache_memory());
    {
        let mut state = lock(&service.state);
        let (head_key, _) = state.layouts.peek_mru().unwrap();
        assert!(Arc::ptr_eq(head_key, &key));
        state.layouts.peek_mut(key.as_ref()).unwrap().serial += 1;
    }
    assert!(
        service
            .with_paint_projection::<()>(&measured, qualification, &atlas.manager, |_| panic!(
                "wrong serial must not run output"
            ),)
            .unwrap()
            .is_none()
    );
    lock(&service.state)
        .layouts
        .peek_mut(key.as_ref())
        .unwrap()
        .serial -= 1;
    let cloned = (*measured).clone();
    assert!(
        service
            .with_paint_projection::<()>(&cloned, qualification, &atlas.manager, |_| panic!(
                "same-stamp clone must not run output"
            ),)
            .unwrap()
            .is_none()
    );
    let projection = lock(&service.state)
        .layouts
        .peek_mut(key.as_ref())
        .unwrap()
        .projection
        .take();
    assert!(projection.is_some());
    assert!(
        service
            .with_paint_projection::<()>(&measured, qualification, &atlas.manager, |_| panic!(
                "absent projection must not run output"
            ),)
            .unwrap()
            .is_none()
    );
    lock(&service.state)
        .layouts
        .peek_mut(key.as_ref())
        .unwrap()
        .projection = projection;
    let mut wrong_atlas = qualification;
    wrong_atlas.atlas = uuid::Uuid::new_v4();
    let mut wrong_limits = qualification;
    wrong_limits.limits.max_glyphs -= 1;
    for wrong in [wrong_qualification, wrong_atlas, wrong_limits] {
        assert!(
            service
                .with_paint_projection::<()>(&measured, wrong, &atlas.manager, |_| panic!(
                    "full qualification must precede output"
                ),)
                .unwrap()
                .is_none()
        );
    }
    let unrelated_manager = FontManager::empty();
    assert_eq!(
        service.with_paint_projection::<()>(
            &measured,
            qualification,
            &unrelated_manager,
            |_| panic!("source identity must precede output"),
        ),
        Err(FontLoadError::Invalid(
            "retained glyph font source identity changed"
        ))
    );
    {
        let mut state = lock(&service.state);
        state.stamp.backend_configuration += 1;
    }
    assert_eq!(
        service.with_paint_projection::<()>(&measured, qualification, &atlas.manager, |_| panic!(
            "full stamp must precede output"
        ),),
        Err(FontLoadError::Invalid("measured text stamp is stale"))
    );
    {
        let mut state = lock(&service.state);
        state.stamp = measured.stamp;
        state.catalog_stale = true;
    }
    assert_eq!(
        service.with_paint_projection::<()>(&measured, qualification, &atlas.manager, |_| panic!(
            "stale catalog must precede output"
        ),),
        Err(FontLoadError::Invalid("measured text stamp is stale"))
    );
    lock(&service.state).catalog_stale = false;
    assert_eq!(
        service.with_paint_projection(&measured, qualification, &atlas.manager, |_| Ok(7)),
        Ok(Some(7))
    );
    assert_eq!(projection_lru_text_order(&service), ["ABBA", "CDDC"]);
    assert_eq!((service.cache_stats(), service.cache_memory()), before);
}
#[test]
fn empty_and_retired_locators_never_rebind_to_an_equal_new_entry() {
    let mut atlas = atlas();
    let service = atlas.measurement_service();
    let empty = measure(&mut atlas, "");
    assert!(empty.cache_locator.is_none());
    assert!(
        service
            .with_paint_projection::<()>(
                &empty,
                atlas.paint_qualification(&empty),
                &atlas.manager,
                |_| panic!("empty measurement must not run output"),
            )
            .unwrap()
            .is_none()
    );
    assert!(projection_lru_text_order(&service).is_empty());
    let old = measure(&mut atlas, "ABBA");
    atlas.prepare_measured_text(&old, Vec2::ZERO).unwrap();
    let old_key = old.cache_locator.as_ref().unwrap().key.upgrade().unwrap();
    service.trim_cache();
    assert!(projection_lru_text_order(&service).is_empty());
    assert!(
        service
            .with_paint_projection::<()>(
                &old,
                atlas.paint_qualification(&old),
                &atlas.manager,
                |_| panic!("retired entry must not run output"),
            )
            .unwrap()
            .is_none()
    );
    let replacement = measure(&mut atlas, "ABBA");
    let replacement_key = replacement
        .cache_locator
        .as_ref()
        .unwrap()
        .key
        .upgrade()
        .unwrap();
    assert_eq!(old_key, replacement_key);
    assert!(!Arc::ptr_eq(&old_key, &replacement_key));
    assert_ne!(
        old.cache_locator.as_ref().unwrap().serial,
        replacement.cache_locator.as_ref().unwrap().serial
    );
    // A still-upgradeable old key must not grant access to a value-equal new slot.
    assert!(
        service
            .with_paint_projection::<()>(
                &old,
                atlas.paint_qualification(&old),
                &atlas.manager,
                |_| panic!("old serial and payload must not rebind"),
            )
            .unwrap()
            .is_none()
    );
    atlas.prepare_measured_text(&old, Vec2::ZERO).unwrap();
    assert_eq!(service.residency().entries, 1);
    assert_eq!(service.residency().paint_projection_entries, 0);
    atlas
        .prepare_measured_text(&replacement, Vec2::ZERO)
        .unwrap();
    drop(old_key);
    assert!(old.cache_locator.as_ref().unwrap().key.upgrade().is_none());
    assert!(
        service
            .with_paint_projection::<()>(
                &old,
                atlas.paint_qualification(&old),
                &atlas.manager,
                |_| panic!("expired locator must not run output"),
            )
            .unwrap()
            .is_none()
    );
    assert_eq!(service.residency().entries, 1);
    assert_eq!(service.residency().paint_projection_entries, 1);
    assert_eq!(projection_lru_text_order(&service), ["ABBA"]);
}

#[test]
fn coordinate_owner_shallow_layout_is_smaller_than_the_inline_vec_reference_on_this_target() {
    #[allow(dead_code)]
    struct BeforeInstanceKey {
        ppem_bits: u32,
        coords: Vec<i16>,
        hint: bool,
    }
    #[allow(dead_code)]
    struct BeforeGlyphKey {
        font_id: u16,
        source: uuid::Uuid,
        collection_index: u32,
        glyph_index: usize,
        instance: BeforeInstanceKey,
    }
    #[allow(dead_code)]
    struct BeforeTextGlyph {
        rect: Rect,
        uv_min: Vec2,
        uv_max: Vec2,
        key: BeforeGlyphKey,
        logical_px: f32,
    }
    // Target-specific const evaluation also protects wasm --tests checking;
    // the Native run prints both real layouts rather than assuming 64-bit ABI.
    const _: () = {
        assert!(
            std::mem::size_of::<crate::font::InstanceKey>()
                < std::mem::size_of::<BeforeInstanceKey>()
        );
        assert!(std::mem::size_of::<GlyphKey>() < std::mem::size_of::<BeforeGlyphKey>());
        assert!(
            std::mem::size_of::<crate::font::TextGlyph>() < std::mem::size_of::<BeforeTextGlyph>()
        );
    };
    let before = [
        std::mem::size_of::<BeforeInstanceKey>(),
        std::mem::size_of::<BeforeGlyphKey>(),
        std::mem::size_of::<BeforeTextGlyph>(),
    ];
    let after = [
        std::mem::size_of::<crate::font::InstanceKey>(),
        std::mem::size_of::<GlyphKey>(),
        std::mem::size_of::<crate::font::TextGlyph>(),
    ];
    eprintln!(
        "coordinate-owner target pointerbytes={} old_instance_key_glyph={before:?} new_instance_key_glyph={after:?}",
        std::mem::size_of::<usize>()
    );
    for (old, new) in before.into_iter().zip(after) {
        assert!(
            new < old,
            "the locked target's real sizeof must improve; no cross-platform ABI assumption"
        );
    }
    let mut atlas = atlas();
    let measured = measure(&mut atlas, "AB");
    assert!(
        measured
            .glyphs
            .iter()
            .all(|glyph| glyph.key.instance.coordinates_conservative_bytes() == Some(0))
    );
    assert_eq!(
        atlas
            .logical_measurement_residency()
            .coordinate_owner_conservative_bytes,
        0
    );
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert_eq!(atlas.memory_stats().glyph_key_coordinate_capacity_bytes, 0);
    assert_eq!(
        atlas
            .memory_stats()
            .glyph_key_coordinate_owner_conservative_bytes,
        0
    );
}
#[test]
fn reserved_owner_cost_is_in_original_logical_base_and_refusal_never_breaks_paint() {
    let mut atlas = atlas();
    let original = measure(&mut atlas, "AB");
    let service = atlas.measurement_service();
    let canonical = original
        .cache_locator
        .as_ref()
        .unwrap()
        .key
        .upgrade()
        .unwrap();
    let old_cost = original.checked_conservative_bytes().unwrap();
    let mut private = (*original).clone();
    for glyph in &mut private.glyphs {
        let prior = glyph.key.instance.clone();
        glyph.key.instance =
            crate::font::InstanceKey::reserved_empty_coordinates_for_test(prior.ppem(), true, 8);
        assert_eq!(glyph.key.instance, prior); // real empty position, not fake static-font axes
    }
    let capacity = private
        .glyphs
        .iter()
        .map(|glyph| glyph.key.instance.coordinates_bytes())
        .sum::<usize>();
    let owner_cost = private.coordinate_owner_conservative_bytes().unwrap();
    assert!(owner_cost > capacity && capacity > 0);
    assert_eq!(
        private.checked_heap_bytes(true).unwrap() - private.heap_bytes(),
        owner_cost - capacity
    );
    let new_cost = private.checked_conservative_bytes().unwrap();
    assert!(new_cost > old_cost);
    let private = Arc::new(private);
    // Private accounting fixture only: retain the original canonical logical key,
    // install an exact cached payload with the content-equal reserved representation.
    let base = {
        let mut state = lock(&service.state);
        assert_eq!(state.layouts.len(), 1);
        let entry = state.layouts.peek_mut(canonical.as_ref()).unwrap();
        assert!(entry.projection.is_none());
        let bytes = entry
            .bytes
            .checked_sub(old_cost)
            .unwrap()
            .checked_add(new_cost)
            .unwrap();
        entry.value = private.clone();
        entry.bytes = bytes;
        state.bytes = bytes;
        state.max_bytes = bytes;
        bytes
    };
    let first = atlas.prepare_measured_text(&private, Vec2::ZERO).unwrap();
    assert_eq!(first.glyphs.len(), private.glyphs.len());
    assert_sampling(&atlas, &first);
    assert_eq!(atlas.last_error(), None);
    assert_eq!(service.residency().paint_projection_entries, 0); // exact base leaves no optional room
    assert_eq!(service.cache_memory().0, base);
    assert_eq!(
        service.residency().coordinate_owner_conservative_bytes,
        owner_cost
    );
    let pixels = atlas.memory_stats();
    assert_eq!(pixels.glyph_key_coordinate_capacity_bytes, capacity);
    assert_eq!(
        pixels.glyph_key_coordinate_owner_conservative_bytes,
        owner_cost
    );
    lock(&service.state).max_bytes = base + 8192;
    let second = atlas.prepare_measured_text(&private, Vec2::ZERO).unwrap();
    for (a, b) in first.glyphs.iter().zip(&second.glyphs) {
        assert_copied_key_and_geometry(a, b);
    }
    assert_eq!(slot_empty_proof(&service, &private), Some(false)); // reserved capacity is conservatively retained
    let projected = service.residency();
    assert_eq!(projected.coordinate_owner_conservative_bytes, owner_cost);
    assert_eq!(
        projected.accounted_entry_bytes,
        base + projected.paint_projection_payload_bytes
    );
    atlas.trim_glyph_cache();
    assert_eq!(service.cache_memory().0, base);
    assert_eq!(
        service.residency().coordinate_owner_conservative_bytes,
        owner_cost
    );
    assert_eq!(service.residency().paint_projection_entries, 0);
    assert_eq!(
        atlas
            .memory_stats()
            .glyph_key_coordinate_owner_conservative_bytes,
        0
    );
    lock(&service.state).max_bytes = base;
    let _replacement = measure(&mut atlas, "CD"); // actual original-LRU admission evicts the charged entry
    assert_eq!(service.residency().entries, 1);
    assert_eq!(service.residency().coordinate_owner_conservative_bytes, 0);
    drop(canonical);
    assert!(
        private
            .cache_locator
            .as_ref()
            .unwrap()
            .key
            .upgrade()
            .is_none()
    );
    // Externally retained coordinate owners cannot keep/revive the canonical LRU locator.
    atlas.prepare_measured_text(&private, Vec2::ZERO).unwrap();
    assert_eq!(service.residency().entries, 1);
    assert_eq!(service.residency().paint_projection_entries, 0);
    assert_eq!(service.residency().coordinate_owner_conservative_bytes, 0);
    atlas.set_scale_factor(2.0);
    assert_eq!(service.residency().entries, 0);
    assert_eq!(service.residency().coordinate_owner_conservative_bytes, 0);
    assert_eq!(
        atlas
            .memory_stats()
            .glyph_key_coordinate_owner_conservative_bytes,
        0
    );
    assert!(atlas.prepare_measured_text(&private, Vec2::ZERO).is_err());
}
