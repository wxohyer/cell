use super::*;

fn sampling_source_run_fixture() -> (FontAtlas, FontId, FontId) {
    let mut manager = FontManager::empty();
    manager.isolate_parsed_cache();
    // 使用新身份隔离后端统计，不共享 OnceLock 拥有者。
    let primary = manager
        .register_font("Run Primary", manager::test_font_bytes())
        .unwrap();
    let secondary = manager
        .register_font(
            "Run Secondary",
            include_bytes!("../../cell_content/runtime/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
        )
        .unwrap();
    (FontAtlas::with_manager(manager), primary, secondary)
}

fn sampling_source_run_layout(atlas: &mut FontAtlas, text: &str, face: FontId) -> TextLayout {
    let layout = atlas.layout_text_with_font(text, 18.0, Vec2::ZERO, None, face);
    assert_eq!(layout.error(), None);
    assert!(!layout.glyphs.is_empty());
    assert!(
        layout
            .glyphs
            .iter()
            .all(|glyph| glyph.key.font_id == face.0)
    );
    layout
}

fn sampling_source_run_rejects_without_publication(atlas: &mut FontAtlas, layout: &TextLayout) {
    let pixels = atlas.texture_data().to_vec();
    let version = atlas.texture_version();
    let before = atlas.manager.backend_cache_stats();
    assert_eq!(
        atlas.layout_pixel_uvs(layout),
        Err(FontProjectionError::StaleFontAtlas)
    );
    assert_eq!(
        atlas.take_error(),
        Some(FontLoadError::Invalid(
            "retained glyph font source identity changed"
        ))
    );
    assert_eq!(atlas.texture_data(), pixels);
    assert_eq!(atlas.texture_version(), version);
    assert_eq!(atlas.manager.backend_cache_stats(), before);
}

#[test]
fn sampling_source_run_long_and_real_aba_keep_uvs_without_backend_work() {
    let (mut atlas, primary, secondary) = sampling_source_run_fixture();
    let single = sampling_source_run_layout(&mut atlas, "A", primary);
    let single_uvs = atlas.layout_pixel_uvs(&single).unwrap();
    let long = sampling_source_run_layout(&mut atlas, &"A".repeat(513), primary);
    let before = atlas.manager.backend_cache_stats();
    assert_eq!(
        atlas.layout_pixel_uvs(&long).unwrap(),
        vec![single_uvs[0]; 513]
    );
    assert_eq!(atlas.manager.backend_cache_stats(), before);

    // 三个真实公开布局提供来源有效的 A/B/A 分段。
    // 不伪造 key、实例、来源身份、变体或纹理版本。
    let a = sampling_source_run_layout(&mut atlas, "A", primary);
    let b = sampling_source_run_layout(&mut atlas, "B", secondary);
    let again = sampling_source_run_layout(&mut atlas, "C", primary);
    assert_eq!(a.version.dimensions, b.version.dimensions);
    assert_eq!(a.version.dimensions, again.version.dimensions);
    assert_eq!(a.version.content_epoch, again.version.content_epoch);
    let mut expected = atlas.layout_pixel_uvs(&a).unwrap();
    expected.extend(atlas.layout_pixel_uvs(&b).unwrap());
    expected.extend(atlas.layout_pixel_uvs(&again).unwrap());
    let mut aba = a;
    aba.glyphs.extend(b.glyphs);
    aba.glyphs.extend(again.glyphs);
    assert_eq!(aba.glyphs[0].key.font_id, aba.glyphs[2].key.font_id);
    assert_ne!(aba.glyphs[0].key.source, aba.glyphs[1].key.source);
    let before = atlas.manager.backend_cache_stats();
    assert_eq!(atlas.layout_pixel_uvs(&aba).unwrap(), expected);
    assert_eq!(atlas.manager.backend_cache_stats(), before);
}

#[test]
fn sampling_source_run_late_uuid_ttc_and_unregistered_id_reject_the_whole_candidate() {
    let (mut atlas, primary, _) = sampling_source_run_fixture();
    let good = sampling_source_run_layout(&mut atlas, "AAA", primary);
    let mut bad_uuid = good.clone();
    bad_uuid.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
    let mut bad_ttc = good.clone();
    bad_ttc.glyphs.last_mut().unwrap().key.collection_index += 1;
    let mut bad_id = good.clone();
    bad_id.glyphs.last_mut().unwrap().key.font_id = u16::MAX;
    assert_eq!(bad_id.glyphs[0].key.source, bad_id.glyphs[2].key.source);
    assert_eq!(
        bad_id.glyphs[0].key.collection_index,
        bad_id.glyphs[2].key.collection_index
    );
    for malformed in [&bad_uuid, &bad_ttc, &bad_id] {
        sampling_source_run_rejects_without_publication(&mut atlas, malformed);
        assert!(atlas.layout_pixel_uvs(&good).is_ok());
    }
}

#[test]
fn sampling_source_run_does_not_carry_success_across_catalog_replacement() {
    let (mut atlas, primary, _) = sampling_source_run_fixture();
    let retained = sampling_source_run_layout(&mut atlas, "AAA", primary);
    assert!(atlas.layout_pixel_uvs(&retained).is_ok());
    let mut replacement = FontManager::empty();
    replacement.isolate_parsed_cache();
    let replacement_id = replacement
        .register_font("Replacement", manager::test_font_bytes())
        .unwrap();
    assert_eq!(replacement_id, primary);
    assert_ne!(
        replacement.source_identity(replacement_id),
        Some(retained.glyphs[0].key.source)
    );
    *atlas.font_manager_mut() = replacement;
    sampling_source_run_rejects_without_publication(&mut atlas, &retained);
    let fresh = sampling_source_run_layout(&mut atlas, "AAA", replacement_id);
    assert!(atlas.layout_pixel_uvs(&fresh).is_ok());
}

#[test]
fn sampling_source_run_late_failure_precedes_epoch_and_dpr_rebuild() {
    let (mut atlas, primary, _) = sampling_source_run_fixture();
    let retained = sampling_source_run_layout(&mut atlas, "AAA", primary);
    let mut malformed = retained.clone();
    malformed.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
    atlas.trim_glyph_cache();
    assert_ne!(
        retained.version.content_epoch,
        atlas.texture_version().content_epoch
    );
    sampling_source_run_rejects_without_publication(&mut atlas, &malformed);
    assert_eq!(atlas.layout_pixel_uvs(&retained).unwrap().len(), 3);
    assert!(atlas.set_scale_factor(2.0));
    sampling_source_run_rejects_without_publication(&mut atlas, &malformed);
    let actual = atlas.layout_pixel_uvs(&retained).unwrap();
    let fresh = sampling_source_run_layout(&mut atlas, "AAA", primary);
    assert_eq!(actual, atlas.layout_pixel_uvs(&fresh).unwrap());
}

#[test]
fn sampling_source_run_preserves_error_layout_and_foreign_atlas_priority() {
    let (mut atlas, primary, _) = sampling_source_run_fixture();
    let good = sampling_source_run_layout(&mut atlas, "AAA", primary);
    let other = FontAtlas::with_manager(FontManager::empty());
    let mut foreign = good.clone();
    foreign.version.identity = other.texture_version().identity;
    foreign.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
    let before = atlas.manager.backend_cache_stats();
    assert_eq!(
        atlas.layout_pixel_uvs(&foreign),
        Err(FontProjectionError::StaleFontAtlas)
    );
    assert_eq!(atlas.take_error(), None);
    foreign.error = Some(FontLoadError::AtlasDimensions);
    assert!(atlas.layout_pixel_uvs(&foreign).is_err());
    assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
    atlas.record_error(FontLoadError::Allocation);
    assert!(atlas.layout_pixel_uvs(&foreign).is_err());
    assert_eq!(atlas.take_error(), Some(FontLoadError::Allocation));
    assert_eq!(atlas.manager.backend_cache_stats(), before);
    assert!(atlas.layout_pixel_uvs(&good).is_ok());
}

#[test]
fn trailing_line_breaks_keep_f0_canonical_carets_without_duplicate_x_aliases() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    // 规范光标停点遵循固定 F0 构建器：可打印行在末尾终止符前停止；
    // 空硬换行行消耗终止符。
    for (text, expected_ends) in [
        ("", vec![]),
        ("\n", vec![1]),
        ("\r\n", vec![2]),
        ("trailing \n", vec![9]),
        ("trailing \r\n", vec![9]),
        ("A\n\n", vec![1, 3]),
        ("A\r\n\r\n", vec![1, 5]),
        ("A\n\n\n", vec![1, 3, 4]),
        ("\nA\n", vec![1, 2]),
    ] {
        let layout = atlas
            .try_layout_text_with_request_and_options(
                text,
                18.0,
                Vec2::ZERO,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        let actual = layout
            .geometry
            .lines
            .iter()
            .map(|line| line.boundaries.last().unwrap().byte)
            .collect::<Vec<_>>();
        assert_eq!(actual, expected_ends, "text={text:?}");
        if text.is_empty() {
            assert_eq!(layout.bounds.size(), Vec2::ZERO);
            continue;
        }
        let canonical = *actual.last().unwrap();
        assert_eq!(
            layout.geometry.caret(text.len()),
            layout.geometry.caret(canonical)
        );
        let final_caret = layout.geometry.caret(text.len());
        assert_eq!(
            layout
                .geometry
                .hit_test(Vec2::new(final_caret.min.x, final_caret.min.y + 1.0)),
            canonical
        );
        for line in &layout.geometry.lines {
            for boundary in &line.boundaries {
                assert!(text.is_char_boundary(boundary.byte));
                let caret = layout.geometry.caret(boundary.byte);
                assert_eq!(
                    layout
                        .geometry
                        .hit_test(Vec2::new(caret.min.x, caret.min.y + 1.0)),
                    boundary.byte,
                    "text={text:?}"
                );
            }
        }
    }
    for text in ["trailing \n", "trailing \r\n"] {
        let layout = atlas.layout_text(text, 18.0, Vec2::ZERO, None);
        let marker = layout.geometry.selection(9, text.len());
        assert_eq!(marker.len(), 1);
        assert!(marker[0].width() >= 1.0);
    }
}

#[test]
fn malformed_measured_dimensions_reject_before_commit_and_remain_rejected_after_retry() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let measured = atlas
        .try_measure_text_with_request_and_options(
            "A",
            18.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    let mut malformed = (*measured).clone();
    malformed.glyphs[0].paint_rect.as_mut().unwrap().max.x += 1.0;
    let pixels = atlas.texture_data().to_vec();
    let version = atlas.texture_version();
    for _ in 0..2 {
        assert_eq!(
            atlas
                .prepare_measured_text(&malformed, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::AtlasDimensions
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
        assert_eq!(atlas.texture_data(), pixels);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.glyph_rasterizations(), 0);
        assert!(atlas.glyphs.is_empty());
    }
    atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    let pixels = atlas.texture_data().to_vec();
    let version = atlas.texture_version();
    let rasters = atlas.glyph_rasterizations();
    // 即使合法位图已缓存，也应用完全相同的校验。
    for _ in 0..2 {
        assert_eq!(
            atlas
                .prepare_measured_text(&malformed, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::AtlasDimensions
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
        assert_eq!(atlas.texture_data(), pixels);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.glyph_rasterizations(), rasters);
    }
}

#[test]
fn retained_layout_rejects_reused_font_id_after_manager_replacement_but_allows_append() {
    let mut original = FontManager::empty();
    let original_id = original
        .register_font("Primary", manager::test_font_bytes())
        .unwrap();
    let mut atlas = FontAtlas::with_manager(original);
    let old = atlas.layout_text_with_font("AB", 18.0, Vec2::ZERO, None, original_id);
    let mono = FontManager::new().candidate_source(FontId(2)).unwrap();
    mono.with_bytes(|bytes| atlas.font_manager_mut().register_font("Additional", bytes))
        .unwrap();
    assert!(atlas.layout_pixel_uvs(&old).is_ok());
    let mut replacement = FontManager::empty();
    let replacement_id = mono
        .with_bytes(|bytes| replacement.register_font("Primary", bytes))
        .unwrap();
    assert_eq!(replacement_id, original_id);
    *atlas.font_manager_mut() = replacement;
    let pixels = atlas.texture_data().to_vec();
    let version = atlas.texture_version();
    let rasters = atlas.glyph_rasterizations();
    for _ in 0..2 {
        assert_eq!(
            atlas.layout_pixel_uvs(&old),
            Err(FontProjectionError::StaleFontAtlas)
        );
        assert!(atlas.take_error().is_some());
        assert_eq!(atlas.texture_data(), pixels);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.glyph_rasterizations(), rasters);
    }
    let fresh = atlas.layout_text_with_font("AB", 18.0, Vec2::ZERO, None, replacement_id);
    assert_eq!(fresh.error(), None);
    assert!(!fresh.glyphs.is_empty());
}

#[test]
fn logical_measurement_never_changes_pixels_and_paint_uses_the_same_geometry() {
    let mut manager = FontManager::new();
    manager.isolate_parsed_cache();
    let mut atlas = FontAtlas::with_manager(manager);
    atlas.take_dirty_region();
    let before = atlas.texture_version();
    let measured = atlas
        .try_measure_text_with_request_and_options(
            "Latin 中文 fi ffi e\u{301}",
            18.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    assert_eq!(atlas.glyph_rasterizations(), 0);
    assert_eq!(atlas.texture_version(), before);
    assert!(atlas.texture_data().iter().all(|p| *p == 0));
    assert_eq!(atlas.take_dirty_region(), None);
    let painted = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &painted.geometry,
        &measured.geometry
    ));
    assert!(!painted.glyphs.is_empty());
    let rasters = atlas.glyph_rasterizations();
    let again = atlas
        .try_measure_text_with_request_and_options(
            "Latin 中文 fi ffi e\u{301}",
            18.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&measured, &again));
    atlas
        .prepare_measured_text(&again, Vec2::new(5.0, 7.0))
        .unwrap();
    assert_eq!(atlas.glyph_rasterizations(), rasters);
}

#[test]
fn pixel_trim_keeps_logical_layout_but_scale_and_catalog_retire_its_stamp() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let options = TextLayoutOptions::default();
    let request = FontRequest::default();
    let first = atlas
        .try_measure_text_with_request_and_options("first", 16.0, options, &request)
        .unwrap();
    atlas.trim_glyph_cache();
    let after_trim = atlas
        .try_measure_text_with_request_and_options("first", 16.0, options, &request)
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &after_trim));
    atlas.set_scale_factor(2.0);
    assert_ne!(atlas.measurement_stamp(), first.stamp);
    let service = atlas.measurement_service();
    atlas
        .font_manager_mut()
        .set_default_family(FontRole::Ui, FontFamilyList::monospace());
    assert!(
        service
            .try_measure_text_with_request_and_options("stale", 16.0, options, &request)
            .is_err()
    );
    assert!(atlas.take_error().is_some());
    let current = atlas
        .try_measure_text_with_request_and_options("first", 16.0, options, &request)
        .unwrap();
    assert_eq!(current.stamp, atlas.measurement_stamp());
    assert_ne!(current.stamp, first.stamp);
}

#[test]
fn measurement_budget_failure_reaches_the_shared_host_error_latch_without_pixels() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let service = atlas.measurement_service();
    let before = atlas.texture_version();
    assert_eq!(
        service
            .try_measure_text_with_request_and_options(
                &"a".repeat(64 * 1024 + 1),
                16.0,
                TextLayoutOptions::default(),
                &FontRequest::default()
            )
            .unwrap_err(),
        FontLoadError::AtlasCapacity
    );
    assert_eq!(atlas.last_error(), Some(FontLoadError::AtlasCapacity));
    assert_eq!(atlas.glyph_rasterizations(), 0);
    assert_eq!(atlas.texture_version(), before);
}

#[test]
fn missing_cluster_keeps_replacement_geometry_and_does_not_retire_normal_text() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let text = "A\u{10ffff}中";
    let measured = atlas
        .try_measure_text_with_request_and_options(
            text,
            18.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    assert!(measured.missing_clusters.contains(&(1..5)));
    assert!(measured.glyphs.iter().any(|glyph| glyph.missing));
    for byte in [0, 1, 5, text.len()] {
        let caret = measured.geometry.caret(byte);
        assert_eq!(
            measured
                .geometry
                .hit_test(Vec2::new(caret.min.x, caret.min.y + 1.0)),
            byte
        );
    }
    let layout = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    assert!(!layout.glyphs.is_empty());
    assert_eq!(atlas.last_error(), None);
}

#[test]
fn unsupported_script_compatibility_remains_editable_and_is_not_a_host_failure() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    for text in ["Aمرحبا中", "Aनमस्ते中", "Aשלום中"] {
        let measured = atlas
            .try_measure_text_with_request_and_options(
                text,
                18.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        assert!(!measured.compatibility_clusters.is_empty());
        assert!(
            measured
                .geometry
                .lines
                .iter()
                .flat_map(|line| &line.boundaries)
                .all(|boundary| text.is_char_boundary(boundary.byte))
        );
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        assert_eq!(atlas.last_error(), None);
    }
}

#[test]
fn stable_face_id_and_caret_geometry_survive_trim_and_dense_remapping() {
    let mut manager = FontManager::empty();
    manager.isolate_parsed_cache();
    manager
        .register_font("Unused", manager::test_font_bytes())
        .unwrap();
    let chosen = manager
        .register_font("Chosen", manager::test_font_bytes())
        .unwrap();
    let mut atlas = FontAtlas::with_manager(manager);
    let layout = atlas.layout_text_with_font("AB\né", 18.0, Vec2::ZERO, Some(100.0), chosen);
    assert_eq!(layout.error(), None);
    assert!(
        layout
            .glyphs
            .iter()
            .all(|glyph| glyph.key.font_id == chosen.0)
    );
    let before = atlas.layout_pixel_uvs(&layout).unwrap();
    let caret = layout.geometry.caret(1);
    assert_eq!(layout.geometry.hit_test(caret.min), 1);
    atlas.trim_glyph_cache();
    atlas.manager.trim_unused_backend_faces();
    let after = atlas.layout_pixel_uvs(&layout).unwrap();
    assert_eq!(before, after);
    assert_eq!(layout.geometry.caret(1), caret);
    let fresh = atlas.layout_text_with_font("AB\né", 18.0, Vec2::ZERO, Some(100.0), chosen);
    assert_eq!(fresh.bounds, layout.bounds);
    assert_eq!(fresh.geometry.caret(1), caret);
}

#[test]
fn glyph_capacity_failure_is_explicit_and_preserves_existing_sampling() {
    let mut manager = FontManager::new();
    manager.isolate_parsed_cache();
    let mut atlas = FontAtlas::with_manager(manager);
    let good = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    let pixels = atlas.texture_data().to_vec();
    let version = atlas.texture_version();
    let before = atlas.layout_pixel_uvs(&good).unwrap();
    let rasterizations = atlas.glyph_rasterizations();

    atlas
        .set_limits(FontAtlasLimits {
            max_glyphs: 1,
            ..atlas.limits()
        })
        .unwrap();
    let bad = atlas.layout_text("B", 18.0, Vec2::ZERO, None);
    assert_eq!(bad.error(), Some(FontLoadError::AtlasCapacity));
    assert_eq!(atlas.glyph_rasterizations(), rasterizations);
    let failed_stats = atlas.manager.backend_cache_stats();
    // 候选帧失败后，即使另一请求需要大 CJK 字体，
    // 也在覆盖查询、解析或栅格化前退役。
    let repeated = atlas.layout_text("中文", 64.0, Vec2::ZERO, None);
    assert_eq!(repeated.error(), Some(FontLoadError::AtlasCapacity));
    assert_eq!(atlas.glyph_rasterizations(), rasterizations);
    assert_eq!(atlas.manager.backend_cache_stats(), failed_stats);
    assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
    assert!(atlas.layout_pixel_uvs(&bad).is_err());
    assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
    assert_eq!(atlas.texture_data(), pixels);
    assert_eq!(atlas.texture_version(), version);
    assert_eq!(atlas.layout_pixel_uvs(&good).unwrap(), before);
}

#[test]
fn full_last_row_rejects_placement_before_raster_and_preserves_old_pixels() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let good = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    atlas
        .set_limits(FontAtlasLimits {
            max_dimension: 512,
            max_bytes: 512 * 512,
            ..atlas.limits()
        })
        .unwrap();
    // 模拟底部/右侧已满的 shelf，避免栅格化数千个无关字形。
    // 换行需要的下一档图集高度无法准入。
    atlas.cursor_x = 511;
    atlas.cursor_y = 511;
    atlas.row_height = 20;
    let pixels = atlas.texture_data().to_vec();
    let version = atlas.texture_version();
    let count = atlas.glyph_rasterizations();
    let old_uv = atlas.layout_pixel_uvs(&good).unwrap();
    let result = atlas.layout_text("B", 18.0, Vec2::ZERO, None);
    assert_eq!(result.error(), Some(FontLoadError::AtlasCapacity));
    assert_eq!(atlas.glyph_rasterizations(), count);
    assert_eq!(
        (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
        (511, 511, 20)
    );
    assert_eq!(atlas.texture_version(), version);
    assert_eq!(atlas.texture_data(), pixels);
    atlas.take_error();
    assert_eq!(atlas.layout_pixel_uvs(&good).unwrap(), old_uv);
}

#[test]
fn oversized_glyph_fails_before_raster_allocation_and_limit_changes_are_atomic() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let before = atlas.texture_dimensions();
    let result = atlas.try_layout_text_with_request_and_options(
        "A",
        f32::MAX,
        Vec2::ZERO,
        TextLayoutOptions::default(),
        &FontRequest::default(),
    );
    assert!(matches!(result, Err(FontLoadError::AtlasCapacity)));
    assert_eq!(atlas.texture_dimensions(), before);
    let limits = atlas.limits();
    assert_eq!(
        atlas.set_limits(FontAtlasLimits {
            max_bytes: 1,
            ..limits
        }),
        Err(FontLoadError::AtlasCapacity)
    );
    assert_eq!(atlas.limits(), limits);
    assert_eq!(atlas.texture_dimensions(), before);
}

#[test]
fn malformed_bitmap_and_glyph_count_do_not_partially_publish_atlas_entries() {
    let mut atlas = FontAtlas::with_manager(FontManager::empty());
    let key = GlyphKey {
        font_id: 0,
        source: uuid::Uuid::nil(),
        collection_index: 0,
        glyph_index: 1,
        instance: InstanceKey::new(16.0, &[], true).unwrap(),
    };
    let metrics = GlyphBitmapMetrics {
        width: 3,
        height: 2,
        ..Default::default()
    };
    assert_eq!(
        atlas.insert_glyph(key, &metrics, &[0; 5]),
        Err(FontLoadError::AtlasDimensions)
    );
    assert!(atlas.glyphs.is_empty());
    assert_eq!(atlas.cursor_x, 0);
    assert_eq!(atlas.cursor_y, 0);
}

#[test]
fn raster_result_must_match_the_admitted_dimensions_before_pixel_commit() {
    let mut atlas = FontAtlas::with_manager(FontManager::empty());
    let key = GlyphKey {
        font_id: 0,
        source: uuid::Uuid::nil(),
        collection_index: 0,
        glyph_index: 1,
        instance: InstanceKey::new(16.0, &[], true).unwrap(),
    };
    let placement = atlas.plan_glyph(3, 2).unwrap();
    let returned = GlyphBitmapMetrics {
        width: 4,
        height: 2,
        ..Default::default()
    };
    let pixels = atlas.texture_data().to_vec();
    let version = atlas.texture_version();
    assert_eq!(
        atlas.commit_glyph(key, &returned, &[0; 8], placement),
        Err(FontLoadError::AtlasDimensions)
    );
    assert!(atlas.glyphs.is_empty());
    assert_eq!(atlas.texture_data(), pixels);
    assert_eq!(atlas.texture_version(), version);
    assert_eq!((atlas.cursor_x, atlas.cursor_y), (0, 0));
}

#[test]
fn layout_lru_preserves_recent_entries_and_enforces_memory_budgets() {
    let mut atlas = FontAtlas::default();
    for i in 0..TEXT_LAYOUT_CACHE_CAPACITY {
        atlas.layout_text(&format!("row{i}"), 14.0, Vec2::ZERO, None);
    }
    atlas.layout_text("row0", 14.0, Vec2::ZERO, None);
    atlas.layout_text("overflow", 14.0, Vec2::ZERO, None);
    let before = atlas.text_layout_cache_stats();
    atlas.layout_text("row0", 14.0, Vec2::ZERO, None);
    assert_eq!(atlas.text_layout_cache_stats().0, before.0 + 1);
    atlas.layout_text("row1", 14.0, Vec2::ZERO, None);
    assert_eq!(atlas.text_layout_cache_stats().1, before.1 + 1);
    assert!(atlas.text_layout_cache_memory().0 <= TEXT_LAYOUT_CACHE_BYTES);
    assert!(atlas.text_layout_cache_memory().1 <= TEXT_LAYOUT_CACHE_GLYPHS);
    for i in 0..40 {
        atlas.layout_text(
            &format!("{i}{}", "a".repeat(10_000)),
            14.0,
            Vec2::ZERO,
            None,
        );
    }
    assert!(atlas.text_layout_cache_memory().0 <= TEXT_LAYOUT_CACHE_BYTES);
    assert!(atlas.text_layout_cache_memory().1 <= TEXT_LAYOUT_CACHE_GLYPHS);
    atlas.set_scale_factor(2.0);
    assert_eq!(atlas.text_layout_cache_memory(), (0, 0));
}

#[test]
fn glyph_positions_keep_single_bearing_and_origin_translation() {
    let mut atlas = FontAtlas::default();
    let layout = atlas.layout_text("Ag中文", 20.0, Vec2::new(11.0, 13.0), None);
    assert!(layout.bounds.min == Vec2::new(11.0, 13.0));
    assert!(layout.bounds.height() >= 20.0);
    assert!(
        layout
            .glyphs
            .iter()
            .all(|glyph| { glyph.rect.min.x >= 8.0 && glyph.rect.min.y >= 8.0 })
    );
}

#[test]
fn atlas_growth_preserves_existing_glyph_texel_coordinates() {
    let mut atlas = FontAtlas {
        height: 32,
        ..FontAtlas::default()
    };
    atlas.atlas.resize((atlas.width * atlas.height) as usize, 0);
    atlas.cursor_y = 7;
    let first = atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    let before = first.glyphs[0].uv_min.y * atlas.height as f32;

    atlas.layout_text("中文排版 Atlas Growth", 64.0, Vec2::ZERO, None);
    assert!(atlas.height > 32);
    let after = atlas.layout_text("A", 18.0, Vec2::ZERO, None).glyphs[0]
        .uv_min
        .y
        * atlas.height as f32;
    assert!((before - after).abs() < 0.01);
}

#[test]
fn retina_scale_keeps_logical_layout_and_uses_larger_glyph_bitmaps() {
    let mut atlas = FontAtlas::default();
    let normal = atlas.layout_text("Retina 中文", 16.0, Vec2::ZERO, None);
    let normal_size = normal.glyphs[0].uv_max.x - normal.glyphs[0].uv_min.x;
    let normal_width = normal.bounds.width();

    assert!(atlas.set_scale_factor(2.0));
    let retina = atlas.layout_text("Retina 中文", 16.0, Vec2::ZERO, None);
    let retina_size = retina.glyphs[0].uv_max.x - retina.glyphs[0].uv_min.x;

    // hint 后的墨迹边界可能在不同物理 ppem 下分别舍入。
    // 因此 2x 时累计逻辑宽度差最多为每个可见字形半个逻辑像素，跨后备段也成立。
    let width_rounding_bound = normal.glyphs.len() as f32 * 0.5 + 0.01;
    assert!(
        (normal_width - retina.bounds.width()).abs() <= width_rounding_bound,
        "normal={normal_width}, retina={}",
        retina.bounds.width()
    );
    assert!(retina_size > normal_size);
}

#[test]
fn invalid_application_font_is_a_recoverable_error() {
    assert!(matches!(
        FontAtlas::from_bytes(b"not a font"),
        Err(FontLoadError::Invalid(_))
    ));
}

#[test]
fn repeated_text_layout_reuses_shape_and_translates_cached_glyphs() {
    let mut atlas = FontAtlas::default();
    let first = atlas.layout_text("Cache 中文", 16.0, Vec2::ZERO, Some(240.0));
    let translated = atlas.layout_text("Cache 中文", 16.0, Vec2::new(17.0, 23.0), Some(240.0));
    let (hits, misses, entries) = atlas.text_layout_cache_stats();

    assert_eq!((hits, misses, entries), (1, 1, 1));
    assert_eq!(translated.bounds.min, Vec2::new(17.0, 23.0));
    assert_eq!(translated.bounds.size(), first.bounds.size());
    assert_eq!(translated.glyphs[0].uv_min, first.glyphs[0].uv_min);
    assert_eq!(
        translated.glyphs[0].rect.min,
        first.glyphs[0].rect.min + Vec2::new(17.0, 23.0)
    );
}

#[test]
fn line_height_participates_in_layout_and_cache_identity() {
    let mut atlas = FontAtlas::default();
    let request = FontRequest::role(FontRole::Body);
    let compact = atlas.layout_text_with_request_and_options(
        "First line\nSecond line",
        14.0,
        Vec2::ZERO,
        TextLayoutOptions {
            max_width: Some(200.0),
            line_height: 1.2,
            tabular_nums: false,
        },
        &request,
    );
    let relaxed = atlas.layout_text_with_request_and_options(
        "First line\nSecond line",
        14.0,
        Vec2::ZERO,
        TextLayoutOptions {
            max_width: Some(200.0),
            line_height: 1.8,
            tabular_nums: false,
        },
        &request,
    );
    let (_, misses, entries) = atlas.text_layout_cache_stats();

    assert!(relaxed.bounds.height() > compact.bounds.height());
    assert_eq!(misses, 2);
    assert_eq!(entries, 2);
}

#[test]
fn glyph_insert_reports_only_the_changed_atlas_region() {
    let mut atlas = FontAtlas::default();
    assert_eq!(
        atlas.take_dirty_region(),
        Some(TextureDirtyRegion::full(atlas.width, atlas.height))
    );
    atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    let dirty = atlas.take_dirty_region().expect("glyph dirty region");
    assert!(dirty.width > 0 && dirty.height > 0);
    assert!(dirty.width < atlas.width || dirty.height < atlas.height);
    assert_eq!(atlas.take_dirty_region(), None);
}

#[cfg(test)]
mod working_set_f3_tests {
    use super::*;

    fn isolated() -> FontAtlas {
        let mut manager = FontManager::new();
        manager.isolate_parsed_cache();
        FontAtlas::with_manager(manager)
    }
    fn measure(atlas: &mut FontAtlas, text: &str) -> std::sync::Arc<MeasuredText> {
        atlas
            .try_measure_text_with_request_and_options(
                text,
                26.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap()
    }
    fn glyph_pixels(atlas: &FontAtlas, info: &GlyphInfo) -> Vec<u8> {
        let x = (info.uv_min.x * atlas.width as f32).round() as u32;
        let y = (info.uv_min.y * atlas.height as f32).round() as u32;
        let mut pixels = Vec::new();
        for row in y..y + info.size.y as u32 {
            let start = (row * atlas.width + x) as usize;
            pixels.extend_from_slice(&atlas.atlas[start..start + info.size.x as usize]);
        }
        pixels
    }

    #[test]
    fn monospace_log_symbols_measure_and_paint_without_latching_an_atlas_failure() {
        // QA-13 在两档物理字号下逐个失败的 76 个符号。单独整形以免连字掩盖原字形。
        let symbols = concat!(
            "←→↖↗↘↙↝↞↠↢↣↥↦↧⇉⇐⇒⇔⇛⇞⇟⇧⇨⇪",
            "∀∃∄∇∈∊∋∏∐∑∓∘√∫∸∹≃≅≔≗≟≠≡≢≣≼",
            "⊂⊃⊆⊇⊏⊐⊑⊒⊓⊔⊜⊝⊞⊟⊠⊡⊢⊣⊤⊥⊸⊻⊼⊽⋐⋢",
        );
        let mut atlas = isolated();
        let request = FontRequest::role(FontRole::Monospace);
        let mono = atlas.manager.resolve_font(&request).font.unwrap();
        for scale in [1.0, 2.0] {
            atlas.set_scale_factor(scale);
            for ch in symbols.chars() {
                let text = ch.to_string();
                let measured = atlas
                    .try_measure_text_with_request_and_options(
                        &text,
                        11.0,
                        Default::default(),
                        &request,
                    )
                    .unwrap_or_else(|error| panic!("{ch} at {scale}x: {error}"));
                assert!(measured.missing_clusters.is_empty());
                assert_eq!(measured.glyphs.len(), 1);
                let glyph = &measured.glyphs[0];
                assert_eq!(glyph.key.font_id, mono.0, "{ch}");
                let layout = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
                assert_eq!(layout.glyphs.len(), 1);
                assert_eq!(Some(layout.glyphs[0].rect), glyph.paint_rect);
                let pixels = glyph_pixels(&atlas, &atlas.glyphs[&glyph.key]);
                assert!(pixels.iter().any(|&alpha| alpha != 0), "{ch} at {scale}x");
            }
            assert_eq!(atlas.take_error(), None);
        }
    }

    #[test]
    fn cached_measure_and_paint_do_not_enter_backend_retirement_scopes() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "ABBA");
        let first = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let outer = atlas.manager.backend_scope();
        let before = atlas.manager.backend_cache_stats();
        let version = atlas.texture_version();
        let again = measure(&mut atlas, "ABBA");
        assert!(std::sync::Arc::ptr_eq(&measured, &again));
        let origin = Vec2::new(5.0, 7.0);
        let painted = atlas.prepare_measured_text(&again, origin).unwrap();
        let quads = atlas.measured_pixel_quads(&again, origin).unwrap();
        // 嵌套退役作用域 Drop 会在外层作用域仍活动时请求延后清理；
        // 逻辑命中和像素命中都不应触发它。
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.auto_sweeps_deferred, before.auto_sweeps_deferred);
        assert_eq!(after.source_accesses, before.source_accesses);
        assert_eq!(after.raster_batches, before.raster_batches);
        assert_eq!(atlas.manager.backend_residency().active_scopes, 1);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(painted.glyphs.len(), first.glyphs.len());
        assert_eq!(quads.len(), first.glyphs.len());
        for ((old, new), (rect, uv_min, uv_max)) in
            first.glyphs.iter().zip(&painted.glyphs).zip(quads)
        {
            assert_eq!(new.rect.min, old.rect.min + origin);
            assert_eq!(new.rect.max, old.rect.max + origin);
            assert_eq!(new.uv_min, old.uv_min);
            assert_eq!(new.uv_max, old.uv_max);
            assert_eq!(rect, new.rect);
            assert_eq!(
                uv_min,
                Vec2::new(
                    new.uv_min.x * atlas.width as f32,
                    new.uv_min.y * atlas.height as f32
                )
            );
            assert_eq!(
                uv_max,
                Vec2::new(
                    new.uv_max.x * atlas.width as f32,
                    new.uv_max.y * atlas.height as f32
                )
            );
        }
        drop(outer);
        assert_eq!(atlas.manager.backend_residency().active_scopes, 0);
    }
    #[test]
    fn cached_output_rejects_a_late_invalid_source_or_dimension_without_pixel_work() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "AB");
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let pixels = atlas.atlas.clone();
        let version = atlas.texture_version();
        let before = atlas.manager.backend_cache_stats();
        let mut bad_size = (*measured).clone();
        bad_size
            .glyphs
            .last_mut()
            .unwrap()
            .paint_rect
            .as_mut()
            .unwrap()
            .max
            .x += 1.0;
        assert_eq!(
            atlas
                .prepare_measured_text(&bad_size, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::AtlasDimensions
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
        assert_eq!(
            atlas
                .measured_pixel_quads(&bad_size, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::AtlasDimensions
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
        let mut bad_source = (*measured).clone();
        bad_source.glyphs.last_mut().unwrap().key.source = uuid::Uuid::new_v4();
        assert_eq!(
            atlas
                .prepare_measured_text(&bad_source, Vec2::ZERO)
                .unwrap_err(),
            FontLoadError::Invalid("retained glyph font source identity changed")
        );
        assert_eq!(
            atlas.take_error(),
            Some(FontLoadError::Invalid(
                "retained glyph font source identity changed"
            ))
        );
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.atlas, pixels);
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.source_accesses, before.source_accesses);
        assert_eq!(after.raster_batches, before.raster_batches);
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
    }
    #[test]
    fn mixed_hit_and_miss_rebuilds_output_after_growth_and_batches_only_missing_keys() {
        let mut atlas = isolated();
        let old = atlas.layout_text("A", 26.0, Vec2::ZERO, None);
        let old_uvs = atlas.layout_pixel_uvs(&old).unwrap();
        let measured = measure(&mut atlas, "ABBA");
        let before = atlas.manager.backend_cache_stats();
        let old_height = atlas.height;
        // 在下边缘准入 B，强制扩容并重归一化旧 key 的 UV。
        atlas.cursor_x = atlas.width - 1;
        atlas.cursor_y = atlas.height - 1;
        atlas.row_height = 0;
        let painted = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let after = atlas.manager.backend_cache_stats();
        assert!(atlas.height > old_height);
        assert_eq!(
            after.raster_batch_requests - before.raster_batch_requests,
            1
        );
        assert_eq!(after.raster_batches - before.raster_batches, 1);
        for glyph in &painted.glyphs {
            let current = &atlas.glyphs[&glyph.key];
            assert_eq!(glyph.uv_min, current.uv_min);
            assert_eq!(glyph.uv_max, current.uv_max);
        }
        assert_eq!(atlas.layout_pixel_uvs(&old).unwrap(), old_uvs);
        assert_eq!(atlas.memory_stats().live_raster_journal_bytes, 0);
    }
    #[test]
    fn batch_paint_and_retained_rebuild_use_one_source_scope_and_identical_r8() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "ABCDE");
        let before = atlas.manager.backend_cache_stats();
        let retained = atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.source_accesses - before.source_accesses, 1);
        assert_eq!(after.raster_batches - before.raster_batches, 1);
        assert_eq!(
            after.raster_batch_requests - before.raster_batch_requests,
            5
        );
        for glyph in &measured.glyphs {
            if glyph.paint_rect.is_none() {
                continue;
            }
            let face = atlas
                .manager
                .backend_face(FontId(glyph.key.font_id))
                .unwrap();
            let outline = face
                .outline(
                    glyph.key.glyph_index as u32,
                    &glyph.key.instance,
                    BackendLimits::default(),
                )
                .unwrap();
            let single = face
                .rasterize(&outline, BackendLimits::default(), true)
                .unwrap();
            assert_eq!(
                glyph_pixels(&atlas, &atlas.glyphs[&glyph.key]),
                single.alpha
            );
        }
        atlas.trim_glyph_cache();
        let before = atlas.manager.backend_cache_stats();
        let pixels = atlas.layout_pixel_uvs(&retained).unwrap();
        assert_eq!(pixels.len(), retained.glyphs.len());
        let after = atlas.manager.backend_cache_stats();
        assert_eq!(after.source_accesses - before.source_accesses, 1);
        assert_eq!(
            after.raster_batch_requests - before.raster_batch_requests,
            5
        );
        assert_eq!(atlas.memory_stats().live_raster_journal_bytes, 0);
        assert!(atlas.memory_stats().raster_journal_peak_bytes > 0);
    }
    #[test]
    fn later_admission_error_rolls_back_earlier_keys_pixels_and_allocator() {
        let mut atlas = isolated();
        let old = atlas.layout_text("A", 26.0, Vec2::ZERO, None);
        let old_key = old.glyphs[0].key.clone();
        let old_pixels = atlas.atlas.clone();
        let allocator = (atlas.cursor_x, atlas.cursor_y, atlas.row_height);
        let before = atlas.texture_version();
        let measured = measure(&mut atlas, "BC");
        let mut bad = (*measured).clone();
        bad.glyphs[1].paint_rect.as_mut().unwrap().max.x += 1.0;
        let rasters = atlas.glyph_rasterizations;
        for attempt in 1..=2 {
            assert_eq!(
                atlas.prepare_measured_text(&bad, Vec2::ZERO).unwrap_err(),
                FontLoadError::AtlasDimensions
            );
            assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasDimensions));
            assert_eq!(atlas.glyphs.len(), 1);
            assert!(atlas.glyphs.contains_key(&old_key));
            assert_eq!(atlas.atlas, old_pixels);
            assert_eq!(
                (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
                allocator
            );
            assert_eq!(atlas.glyph_rasterizations, rasters + attempt);
            assert!(atlas.texture_version().revision > before.revision);
            assert_eq!(atlas.texture_version().content_epoch, before.content_epoch);
        }
        atlas.prepare_measured_text(&measured, Vec2::ZERO).unwrap();
        assert!(atlas.layout_pixel_uvs(&old).is_ok());
    }
    #[test]
    fn later_face_admission_failure_also_rolls_back_earlier_successful_face_group() {
        let mut atlas = isolated();
        let old = atlas.layout_text("A", 26.0, Vec2::ZERO, None);
        let original_pixels = atlas.atlas.clone();
        let allocator = (atlas.cursor_x, atlas.cursor_y, atlas.row_height);
        let service = atlas.measurement_service();
        let inter = service
            .try_measure_text_with_chain("B", 26.0, TextLayoutOptions::default(), &[FontId(0)])
            .unwrap();
        let mono = service
            .try_measure_text_with_chain("C", 26.0, TextLayoutOptions::default(), &[FontId(2)])
            .unwrap();
        let first = &inter.glyphs[0];
        let second = &mono.glyphs[0];
        assert_ne!(first.key.source, second.key.source);
        let good = atlas
            .measured_glyph_dimensions(first.paint_rect.unwrap())
            .unwrap();
        let (width, height) = atlas
            .measured_glyph_dimensions(second.paint_rect.unwrap())
            .unwrap();
        let rasters = atlas.glyph_rasterizations;
        assert_eq!(
            atlas.prepare_glyph_pixels([
                Ok((&first.key, Some(good))),
                Ok((&second.key, Some((width + 1, height))))
            ]),
            Err(FontLoadError::AtlasDimensions)
        );
        assert_eq!(atlas.glyph_rasterizations, rasters + 1);
        assert_eq!(atlas.glyphs.len(), old.glyphs.len());
        assert_eq!(atlas.atlas, original_pixels);
        assert_eq!(
            (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
            allocator
        );
        assert_eq!(atlas.manager.backend_residency().active_scopes, 0);
    }

    #[test]
    fn explicit_pixel_trim_releases_glyph_capacity_without_retiring_logical_layout() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "A");
        let source = atlas.manager.candidate_source(FontId(0)).unwrap();
        for glyph in 0..2048 {
            let key = GlyphKey {
                font_id: 0,
                source: source.key,
                collection_index: source.collection_index,
                glyph_index: glyph,
                instance: InstanceKey::new(26.0, &[], true).unwrap(),
            };
            atlas
                .insert_glyph(
                    key,
                    &GlyphBitmapMetrics {
                        width: 1,
                        height: 1,
                    },
                    &[255],
                )
                .unwrap();
        }
        assert!(atlas.glyphs.capacity() >= 2048);
        atlas.trim_glyph_cache();
        assert_eq!(atlas.glyphs.capacity(), 0);
        assert_eq!(atlas.memory_stats().glyph_entries, 0);
        assert!(atlas.atlas.iter().all(|pixel| *pixel == 0));
        assert!(std::sync::Arc::ptr_eq(&measured, &measure(&mut atlas, "A")));
    }
    #[test]
    fn logical_retirement_drops_the_single_sparse_cache_payload_without_stamp_change() {
        let mut atlas = isolated();
        let measured = measure(&mut atlas, "A");
        let stamp = measured.stamp;
        let weak = std::sync::Arc::downgrade(&measured);
        drop(measured);
        let before = atlas.texture_version();
        assert_eq!(atlas.logical_measurement_residency().entries, 1);
        assert!(atlas.logical_measurement_residency().sparse);
        assert_eq!(
            atlas
                .logical_measurement_residency()
                .opaque_bookkeeping_bytes,
            None
        );
        atlas.trim_text_layout_cache();
        assert!(weak.upgrade().is_none());
        assert_eq!(atlas.text_layout_cache_memory(), (0, 0));
        assert_eq!(atlas.logical_measurement_residency().entries, 0);
        assert_eq!(atlas.measurement_stamp(), stamp);
        assert_eq!(atlas.texture_version(), before);
        assert_eq!(measure(&mut atlas, "A").stamp, stamp);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "independent Native gate; artifact-root TMPDIR required; appends only to a private mapped font copy"]
    fn source_post_stamp_failure_rolls_back_real_atlas_growth_and_retains_old_sampling() {
        use std::io::Write;
        struct AppendOnLast<'a, 'b> {
            inner: &'a mut AtlasRasterTarget<'b>,
            path: &'a std::path::Path,
            total: usize,
            committed: usize,
        }
        impl RasterBatchTarget for AppendOnLast<'_, '_> {
            type Admission = GlyphPlacement;
            type Checkpoint = AtlasGlyphCheckpoint;
            type Error = FontLoadError;
            fn backend_error(error: backend::BackendError) -> Self::Error {
                backend_error(error)
            }
            fn begin(
                &mut self,
                requests: &[RasterBatchRequest<'_>],
            ) -> Result<Self::Checkpoint, Self::Error> {
                self.inner.begin(requests)
            }
            fn admit(
                &mut self,
                request: &RasterBatchRequest<'_>,
                paint: Option<Bounds>,
            ) -> Result<Self::Admission, Self::Error> {
                self.inner.admit(request, paint)
            }
            fn commit(
                &mut self,
                request: &RasterBatchRequest<'_>,
                admission: Self::Admission,
                bitmap: RasterGlyph,
            ) -> Result<(), Self::Error> {
                self.inner.commit(request, admission, bitmap)?;
                self.committed += 1;
                if self.committed == self.total {
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(self.path)
                        .unwrap()
                        .write_all(&[0])
                        .unwrap();
                }
                Ok(())
            }
            fn finish(&mut self, checkpoint: Self::Checkpoint) {
                self.inner.finish(checkpoint)
            }
            fn rollback(
                &mut self,
                checkpoint: Self::Checkpoint,
                requests: &[RasterBatchRequest<'_>],
            ) {
                self.inner.rollback(checkpoint, requests)
            }
        }
        let fixture = FontSourceRecoveryFixture::new("f3-real-atlas-post-stamp");
        let mut atlas = FontAtlas::with_manager(fixture.manager.clone());
        let old = atlas.layout_text_with_font("A", 26.0, Vec2::ZERO, None, fixture.fallback);
        assert!(old.error().is_none());
        let old_key = old.glyphs[0].key.clone();
        let old_info = atlas.glyphs[&old_key].clone();
        let old_pixels = glyph_pixels(&atlas, &old_info);
        let old_texture = atlas.texture_version();
        // 强制真实新位置扩容，保持旧 glyph0 不变。
        atlas.cursor_x = 0;
        atlas.cursor_y = atlas.height - 1;
        atlas.row_height = 0;
        let allocator = (atlas.cursor_x, atlas.cursor_y, atlas.row_height);
        let measured = atlas
            .measurement_service()
            .try_measure_text_with_chain(
                "BC",
                26.0,
                TextLayoutOptions::default(),
                &[fixture.primary],
            )
            .unwrap();
        let pending: Vec<_> = measured
            .glyphs
            .iter()
            .filter(|glyph| glyph.paint_rect.is_some())
            .map(|glyph| PendingGlyph {
                key: glyph.key.clone(),
                expected: None,
            })
            .collect();
        assert_eq!(pending.len(), 2);
        let requests: Vec<_> = pending
            .iter()
            .enumerate()
            .map(|(token, item)| RasterBatchRequest {
                token,
                source: item.key.source,
                collection_index: item.key.collection_index,
                glyph: item.key.glyph_index as u32,
                instance: &item.key.instance,
            })
            .collect();
        let rasters = atlas.glyph_rasterizations;
        let projection_before = atlas
            .logical_measurement_residency()
            .paint_projection_entries;
        let error = {
            let _retirement = atlas.manager.backend_scope();
            let face = atlas.manager.backend_face(fixture.primary).unwrap();
            let mut target = AtlasRasterTarget {
                atlas: &mut atlas,
                pending: &pending,
                journal: Vec::new(),
            };
            let outer = target.checkpoint();
            let mut mutate = AppendOnLast {
                inner: &mut target,
                path: fixture.primary_file_path(),
                total: 2,
                committed: 0,
            };
            let result =
                face.rasterize_batch(&requests, BackendLimits::default(), true, &mut mutate);
            assert_eq!(mutate.committed, 2);
            let error = result.unwrap_err();
            target.rollback_to(outer);
            error
        };
        assert!(matches!(error, FontLoadError::Invalid(_)));
        assert_eq!(atlas.manager.backend_residency().active_scopes, 0);
        atlas.record_error(error);
        atlas.publish_measured_projection(&measured);
        assert_eq!(
            atlas
                .logical_measurement_residency()
                .paint_projection_entries,
            projection_before
        );
        assert!(atlas.layout_pixel_uvs(&old).is_err());
        assert_eq!(atlas.take_error(), Some(error));
        assert_eq!(atlas.glyph_rasterizations, rasters + 2);
        assert_eq!(
            (atlas.cursor_x, atlas.cursor_y, atlas.row_height),
            allocator
        );
        assert_eq!(atlas.glyphs.len(), 1);
        assert!(atlas.glyphs.contains_key(&old_key));
        assert_eq!(glyph_pixels(&atlas, &atlas.glyphs[&old_key]), old_pixels);
        assert!(atlas.height > old_texture.dimensions.1);
        assert!(atlas.texture_version().revision > old_texture.revision);
        assert!(atlas.texture_version().generation >= old_texture.generation);
        assert_eq!(
            atlas.texture_version().content_epoch,
            old_texture.content_epoch
        );
        let resolved = atlas.layout_pixel_uvs(&old).unwrap();
        assert_eq!(
            resolved[0].0,
            Vec2::new(
                old_info.uv_min.x * old_texture.dimensions.0 as f32,
                old_info.uv_min.y * old_texture.dimensions.1 as f32
            )
        );
        for row in allocator.1..atlas.height {
            assert!(
                atlas.atlas[(row * atlas.width) as usize..((row + 1) * atlas.width) as usize]
                    .iter()
                    .all(|pixel| *pixel == 0)
            );
        }
        let mut fresh = FontAtlas::with_manager(fixture.reloaded_manager());
        let retry = fresh.layout_text("BC", 26.0, Vec2::ZERO, None);
        assert!(retry.error().is_none());
        assert!(!retry.glyphs.is_empty());
        assert_ne!(
            fresh.manager.source_identity(FontId(0)),
            Some(fixture.primary_source)
        );
    }
}

#[cfg(test)]
mod uv_streaming_tests {
    use super::*;

    fn atlas() -> FontAtlas {
        let mut manager = FontManager::new();
        manager.isolate_parsed_cache();
        FontAtlas::with_manager(manager)
    }
    fn stream_pixels(
        atlas: &mut FontAtlas,
        layout: &TextLayout,
        same_epoch: bool,
    ) -> Vec<(Vec2, Vec2)> {
        atlas
            .with_layout_pixel_uvs(layout, |view| {
                assert_eq!(
                    matches!(&view, LayoutPixelUvView::SameEpoch { .. }),
                    same_epoch
                );
                let mut output = Vec::new();
                view.for_each(|glyph, uv_min, uv_max| {
                    assert_eq!(glyph.rect, layout.glyphs[output.len()].rect);
                    output.push((uv_min, uv_max));
                });
                output
            })
            .unwrap()
    }
    #[test]
    fn all_retained_identity_and_error_gates_precede_the_stream_consumer() {
        let mut atlas = atlas();
        let good = atlas.layout_text("AB", 18.0, Vec2::ZERO, None);
        assert_eq!(good.glyphs.len(), 2);
        for change in 0..3 {
            let mut bad = good.clone();
            let tail = bad.glyphs.last_mut().unwrap();
            match change {
                0 => tail.key.source = uuid::Uuid::new_v4(),
                1 => tail.key.collection_index += 1,
                _ => tail.key.font_id = u16::MAX,
            }
            let mut entered = false;
            assert!(
                atlas
                    .with_layout_pixel_uvs(&bad, |_| entered = true)
                    .is_err()
            );
            assert!(!entered);
            assert_eq!(
                atlas.take_error(),
                Some(FontLoadError::Invalid(
                    "retained glyph font source identity changed"
                ))
            );
        }
        let mut empty_foreign = good.clone();
        empty_foreign.glyphs.clear();
        empty_foreign.version.identity = uuid::Uuid::new_v4();
        assert!(
            atlas
                .with_layout_pixel_uvs(&empty_foreign, |_| panic!("foreign empty layout consumed"))
                .is_err()
        );
        assert_eq!(atlas.last_error(), None); // 仅外来身份不锁存错误
        let mut bad = empty_foreign;
        bad.error = Some(FontLoadError::AtlasCapacity);
        atlas.record_error(FontLoadError::Allocation);
        assert!(
            atlas
                .with_layout_pixel_uvs(&bad, |_| panic!("latched layout consumed"))
                .is_err()
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::Allocation));
        assert!(
            atlas
                .with_layout_pixel_uvs(&bad, |_| panic!("layout.error consumed"))
                .is_err()
        );
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
        let empty = atlas.layout_text("", 18.0, Vec2::ZERO, None);
        assert!(stream_pixels(&mut atlas, &empty, true).is_empty());
        assert_eq!(
            stream_pixels(&mut atlas, &good, true),
            atlas.layout_pixel_uvs(&good).unwrap()
        );
    }
    #[test]
    fn streamed_public_rects_and_uvs_match_collect_after_atlas_growth() {
        let mut atlas = atlas();
        let mut layout = atlas.layout_text("AB", 18.0, Vec2::ZERO, None);
        layout.glyphs.reverse();
        layout.glyphs.push(layout.glyphs[0].clone());
        for glyph in &mut layout.glyphs {
            glyph.rect.min = glyph.rect.min * 1.5 + Vec2::new(4.0, 6.0);
            glyph.rect.max = glyph.rect.max * 1.5 + Vec2::new(4.0, 6.0);
            glyph.uv_min += Vec2::splat(1.0 / layout.version.dimensions.0 as f32);
            glyph.uv_max += Vec2::splat(1.0 / layout.version.dimensions.0 as f32);
        }
        let pixels = atlas.layout_pixel_uvs(&layout).unwrap();
        atlas.resize_atlas(512, 1024).unwrap();
        assert_eq!(
            atlas.texture_version().content_epoch,
            layout.version.content_epoch
        );
        assert_ne!(
            atlas.texture_version().dimensions,
            layout.version.dimensions
        );
        assert_eq!(stream_pixels(&mut atlas, &layout, true), pixels);
        assert_eq!(atlas.layout_pixel_uvs(&layout).unwrap(), pixels);
    }
    #[test]
    fn epoch_rebuild_finishes_keys_and_all_pixels_before_any_stream_output() {
        let mut atlas = atlas();
        let old = atlas.layout_text("AB", 18.0, Vec2::ZERO, None);
        let limits = atlas.limits();
        atlas.trim_glyph_cache();
        atlas
            .set_limits(FontAtlasLimits {
                max_glyphs: 1,
                ..limits
            })
            .unwrap();
        let mut entered = false;
        assert!(
            atlas
                .with_layout_pixel_uvs(&old, |_| entered = true)
                .is_err()
        );
        assert!(!entered);
        assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
        assert!(atlas.glyphs.is_empty());
        atlas.set_limits(limits).unwrap();
        let streamed = stream_pixels(&mut atlas, &old, false);
        assert_eq!(streamed, atlas.layout_pixel_uvs(&old).unwrap());
        assert_eq!(streamed.len(), old.glyphs.len());
        atlas.set_scale_factor(2.0);
        let scaled = stream_pixels(&mut atlas, &old, false);
        assert_eq!(scaled, atlas.layout_pixel_uvs(&old).unwrap());
        atlas.trim_glyph_cache();
        let mut bad_instance = old.clone();
        bad_instance.glyphs.last_mut().unwrap().logical_px = f32::NAN;
        let mut entered = false;
        assert!(
            atlas
                .with_layout_pixel_uvs(&bad_instance, |_| entered = true)
                .is_err()
        );
        assert!(!entered);
        assert!(atlas.take_error().is_some());
        assert!(atlas.glyphs.is_empty());
    }
}

#[test]
fn growing_shelves_use_both_axes_without_overwriting_live_texels() {
    let mut atlas = FontAtlas::with_manager(FontManager::empty());
    let metrics = GlyphBitmapMetrics {
        width: 255,
        height: 255,
    };
    let epoch = atlas.texture_version().content_epoch;
    let mut positions = Vec::new();
    for index in 1..=16 {
        let key = GlyphKey {
            font_id: 0,
            source: uuid::Uuid::nil(),
            collection_index: 0,
            glyph_index: index,
            instance: InstanceKey::new(16.0, &[], true).unwrap(),
        };
        atlas
            .insert_glyph(key.clone(), &metrics, &vec![index as u8; 255 * 255])
            .unwrap();
        let uv = atlas.glyphs[&key].uv_min;
        positions.push((
            (uv.x * atlas.width as f32) as usize,
            (uv.y * atlas.height as f32) as usize,
        ));
    }
    assert_eq!(atlas.texture_dimensions(), (1024, 1024));
    assert_eq!(atlas.texture_version().content_epoch, epoch);
    assert_eq!(positions[8], (512, 0));
    assert_eq!(positions[10], (512, 256));
    for (i, (x, y)) in positions.into_iter().enumerate() {
        assert_eq!(atlas.atlas[y * 1024 + x], (i + 1) as u8);
        assert_eq!(atlas.atlas[(y + 254) * 1024 + x + 254], (i + 1) as u8);
        assert_eq!(atlas.atlas[y * 1024 + x + 255], 0);
    }
    atlas.trim_glyph_cache();
    let next = atlas.plan_glyph(10, 10).unwrap();
    assert_eq!((next.x, next.y, next.row_start), (0, 0, 0));
}

#[test]
fn stem_darkening_calibrates_11_to_14px_and_supports_ab_toggle() {
    let cfg = StemDarkeningConfig::default();
    assert!(cfg.enabled);
    assert_eq!(cfg.darken_coverage(0, 12.0), 0);
    assert_eq!(cfg.darken_coverage(255, 12.0), 255);
    // Mid-coverage pixels in 11..=14px get a gentle calibrated boost.
    let boosted = cfg.darken_coverage(128, 12.0);
    assert!(boosted > 128 && boosted < 160, "boosted={boosted}");
    // Outside 11..=14px range is untouched.
    assert_eq!(cfg.darken_coverage(128, 10.0), 128);
    assert_eq!(cfg.darken_coverage(128, 16.0), 128);
    // Disabled config is a no-op.
    assert_eq!(StemDarkeningConfig::disabled().darken_coverage(128, 12.0), 128);

    let mut atlas = FontAtlas::default();
    assert_eq!(atlas.stem_darkening(), StemDarkeningConfig::default());
    assert!(atlas.set_stem_darkening(StemDarkeningConfig::disabled()));
    assert!(!atlas.set_stem_darkening(StemDarkeningConfig::disabled()));
    assert_eq!(atlas.stem_darkening(), StemDarkeningConfig::disabled());
}

#[test]
fn tabular_nums_option_shapes_and_separates_layout_cache_keys() {
    let mut atlas = FontAtlas::default();
    let prop_opts = TextLayoutOptions::default();
    let tnum_opts = TextLayoutOptions::default().with_tabular_nums(true);
    let req = FontRequest::default();
    let a = atlas.layout_text_with_request_and_options("1111", 13.0, Vec2::ZERO, prop_opts, &req);
    let b = atlas.layout_text_with_request_and_options("1111", 13.0, Vec2::ZERO, tnum_opts, &req);
    assert!(a.error().is_none());
    assert!(b.error().is_none());
    assert_eq!(a.glyphs.len(), b.glyphs.len());
    // Cache keys must stay distinct for proportional vs tabular numerals.
    let key_prop = TextLayoutKey {
        text: "1234".into(),
        font_size_bits: 13.0f32.to_bits(),
        max_width_bits: None,
        line_height_bits: prop_opts.line_height.to_bits(),
        tabular_nums: false,
        chain: vec![FontId(0)].into_boxed_slice(),
    };
    let key_tnum = TextLayoutKey {
        tabular_nums: true,
        ..key_prop.clone()
    };
    assert_ne!(key_prop, key_tnum);
}

#[test]
fn atlas_lru_evicts_stale_frame_slots_and_protects_in_flight_glyphs() {
    let mut atlas = FontAtlas::default();
    let limits = FontAtlasLimits {
        max_dimension: 512,
        max_bytes: 512 * 512,
        max_glyphs: 2,
    };
    atlas.set_limits(limits).unwrap();

    let make_key = |glyph_index: usize| GlyphKey {
        font_id: 0,
        source: uuid::Uuid::nil(),
        collection_index: 0,
        glyph_index,
        instance: InstanceKey::new(12.0, &[], true).unwrap(),
    };
    let metrics = GlyphBitmapMetrics {
        width: 8,
        height: 8,
    };
    let bitmap = vec![200u8; 64];

    // Frame 0: fill up to max_glyphs = 2.
    atlas.insert_glyph(make_key(1), &metrics, &bitmap).unwrap();
    atlas.insert_glyph(make_key(2), &metrics, &bitmap).unwrap();
    // Same-frame 3rd glyph MUST fail with AtlasCapacity (never overwrite in-flight slots).
    assert_eq!(
        atlas.insert_glyph(make_key(3), &metrics, &bitmap),
        Err(FontLoadError::AtlasCapacity)
    );
    assert_eq!(atlas.lru_evictions(), 0);

    // Advance to Frame 1: touch glyph 2 so it becomes in-flight; glyph 1 stays stale (frame 0).
    atlas.begin_frame();
    atlas.glyphs.get_mut(&make_key(2)).unwrap().last_used_frame = atlas.frame_index();

    // Inserting glyph 3 in Frame 1 must evict stale glyph 1 and preserve in-flight glyph 2!
    atlas.insert_glyph(make_key(3), &metrics, &bitmap).unwrap();
    assert!(atlas.lru_evictions() >= 1);
    assert!(!atlas.glyphs.contains_key(&make_key(1)));
    assert!(atlas.glyphs.contains_key(&make_key(2)));
    assert!(atlas.glyphs.contains_key(&make_key(3)));
}
