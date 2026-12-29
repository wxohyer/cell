use super::*;

#[test]
fn request_chain_reuses_results_until_its_own_catalog_changes() {
    let mut manager = FontManager::new();
    let request = FontRequest::default();
    let ui = manager.resolve_chain(&request);
    assert!(Arc::ptr_eq(&ui, &manager.resolve_chain(&request)));

    let snapshot = manager.clone();
    manager.set_default_family(FontRole::Ui, FontFamilyList::monospace());
    let mono = manager.resolve_chain(&request);
    assert_ne!(ui.first(), mono.first());
    assert_eq!(snapshot.resolve_chain(&request), ui);

    let named = FontRequest::families(FontFamilyList::new([FontFamily::named("New Face")]));
    let previous = manager.resolve_chain(&named);
    let id = manager.register_font("New Face", test_font_bytes()).unwrap();
    assert_ne!(previous.first(), Some(&id));
    assert_eq!(manager.resolve_chain(&named).first(), Some(&id));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn same_source_rename_recovery_retries_same_text_instead_of_retaining_fallback_layout() {
    let fixture = FontSourceRecoveryFixture::new("logical-cache-source-recovery");
    let mut atlas = super::super::FontAtlas::with_manager(fixture.manager.clone());
    let stamp = atlas.measurement_stamp();
    fixture.hide();
    let fallback = atlas
        .try_measure_text_with_request_and_options(
            "iiiiWW",
            19.0,
            super::super::TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    assert!(!fallback.is_reusable());
    assert!(!fallback.source_diagnostics.is_empty());
    assert!(
        fallback
            .glyphs
            .iter()
            .all(|glyph| glyph.key.font_id == fixture.fallback.0)
    );
    assert_eq!(atlas.text_layout_cache_stats().2, 0);
    fixture.restore();
    assert_eq!(
        atlas.font_manager().source_identity(fixture.primary),
        Some(fixture.primary_source)
    );
    assert_eq!(atlas.measurement_stamp(), stamp);
    let recovered = atlas
        .try_measure_text_with_request_and_options(
            "iiiiWW",
            19.0,
            super::super::TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    assert!(recovered.is_reusable());
    assert!(recovered.source_diagnostics.is_empty());
    assert!(
        recovered
            .glyphs
            .iter()
            .all(|glyph| glyph.key.source == fixture.primary_source)
    );
    assert_ne!(recovered.bounds.width(), fallback.bounds.width());
    let repeated = atlas
        .try_measure_text_with_request_and_options(
            "iiiiWW",
            19.0,
            super::super::TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    assert!(Arc::ptr_eq(&recovered, &repeated));
    assert_eq!(atlas.glyph_rasterizations(), 0);
    assert_eq!(atlas.last_error(), None);
}

#[test]
fn unused_over_budget_fallback_stays_lazy_but_a_required_source_budget_is_not_swallowed() {
    let limits = super::super::backend::BackendLimits::default();
    let mut bytes = vec![0; limits.source_bytes + 1];
    bytes[..test_font_bytes().len()].copy_from_slice(test_font_bytes());
    // 平台目录可引用有效大字体集合而不展开它。
    // 使用填充构造确定且有界的替代，避免依赖机器特定字体。
    let source = FaceData::new(FaceBytes::Application(Arc::from(bytes)), 0).unwrap();
    let mut manager = FontManager::new();
    manager.cache = BackendFaceCache::isolated();
    let oversized_id = manager
        .database
        .register_data(
            "Oversized".into(),
            FontSourceKind::System,
            source.clone(),
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
        .unwrap();
    // 这是已暂停候选所用的立即预检：
    // 布局尚未发现主字体已覆盖文本就会失败。
    assert!(matches!(
        manager.cache.acquire(&source),
        Err(FontLoadError::AtlasCapacity)
    ));
    let request = FontRequest::families(FontFamilyList::new([
        FontFamily::named(UI_FAMILY),
        FontFamily::named("Oversized"),
    ]));
    let mut atlas = super::super::FontAtlas::with_manager(manager);
    let version = atlas.texture_version();
    let measured = atlas
        .try_measure_text_with_request_and_options(
            "Latin ABC",
            18.0,
            super::super::TextLayoutOptions::default(),
            &request,
        )
        .unwrap();
    assert!(measured.bounds.width() > 0.0);
    assert!(
        measured
            .glyphs
            .iter()
            .all(|glyph| glyph.key.source != source.key)
    );
    assert_eq!(
        atlas
            .font_manager()
            .backend_face(oversized_id)
            .unwrap()
            .stats()
            .source_accesses,
        0
    );
    let required = FontRequest::families(FontFamilyList::new([FontFamily::named("Oversized")]));
    assert_eq!(
        atlas
            .try_measure_text_with_request_and_options(
                "Latin ABC",
                18.0,
                super::super::TextLayoutOptions::default(),
                &required
            )
            .unwrap_err(),
        FontLoadError::AtlasCapacity
    );
    assert_eq!(atlas.take_error(), Some(FontLoadError::AtlasCapacity));
    assert_eq!(atlas.texture_version(), version);
    assert_eq!(atlas.glyph_rasterizations(), 0);
}

#[test]
fn register_only_manager_drop_releases_its_application_bytes_without_a_layout() {
    let cache = BackendFaceCache::isolated();
    for _ in 0..20 {
        let weak = {
            let mut manager = FontManager::empty();
            manager.cache = cache.clone();
            let id = manager
                .register_font("Application", test_font_bytes())
                .unwrap();
            Arc::downgrade(&manager.candidate_source(id).unwrap())
        };
        assert!(weak.upgrade().is_none());
        assert_eq!(cache.backend_stats().metadata_faces, 0);
    }
}

#[test]
fn default_catalog_and_cjk_coverage_do_not_expand_any_outlines() {
    let mut manager = FontManager::new();
    manager.isolate_parsed_cache();
    assert_eq!(manager.database().len(), 7);
    assert_eq!(
        manager
            .resolve_fallback(&FontRequest::default(), '中')
            .source,
        Some(FontSourceKind::BundledFallback)
    );
    let coverage = manager.backend_cache_stats();
    assert_eq!(coverage.metadata_builds, 0);
    assert_eq!(coverage.outline_draws, 0);
    assert_eq!(coverage.rasterizations, 0);
    let prepared = manager
        .prepare_text("Latin 123", &manager.resolve_chain(&FontRequest::default()))
        .unwrap();
    assert_eq!(prepared.fonts.len(), 1);
    let prepared_stats = manager.backend_cache_stats();
    assert_eq!(prepared_stats.metadata_builds, 1);
    assert_eq!(prepared_stats.outline_draws, 0);
    assert_eq!(prepared_stats.rasterizations, 0);
    assert_ne!(Some(prepared.ids[0]), manager.built_in);
}

#[test]
fn bundled_math_faces_are_explicit_and_preserve_existing_ui_font_ids() {
    let manager = FontManager::new();
    let families: Vec<_> = manager
        .database
        .faces
        .iter()
        .map(|face| face.family_names[0].as_str())
        .collect();
    assert_eq!(
        &families[..4],
        &[UI_FAMILY, UI_FAMILY, MONOSPACE_FAMILY, MONOSPACE_FAMILY]
    );
    assert_eq!(manager.built_in, Some(FontId(4)));
    assert_eq!(&families[5..], &[MATH_FAMILY, MATH_FAMILY]);
    assert_eq!(
        manager.resolve_font(&FontRequest::default()).font,
        Some(FontId(0))
    );
    assert_eq!(
        manager
            .resolve_font(&FontRequest::role(FontRole::Monospace))
            .font,
        Some(FontId(2))
    );
    for (style, id, text) in [
        (FontStyle::Normal, 5, "0123456789+-=()√Δ∞"),
        (FontStyle::Italic, 6, "abcdefghijklmnopqrstuvwxyzαβγθλπσφω"),
    ] {
        let request = FontRequest::families(FontFamilyList::new([FontFamily::named(MATH_FAMILY)]))
            .with_style(style);
        let resolved = manager.resolve_font(&request);
        assert_eq!(resolved.font, Some(FontId(id)));
        assert_eq!(resolved.family.as_deref(), Some(MATH_FAMILY));
        for ch in text.chars() {
            assert_eq!(
                manager.resolve_fallback(&request, ch).font,
                Some(FontId(id)),
                "{ch} {style:?}"
            );
        }
    }
    // FontManager::new 也是 wasm 目录，不需要平台发现。
    for family in [UI_FAMILY, MONOSPACE_FAMILY] {
        let request = FontRequest::families(FontFamilyList::new([FontFamily::named(family)]));
        assert_eq!(
            manager.resolve_font(&request).family.as_deref(),
            Some(family)
        );
    }
}

#[test]
fn clone_keeps_local_registry_but_shares_selected_parsed_face() {
    let mut manager = FontManager::new();
    manager.cache = BackendFaceCache::isolated();
    let original = manager
        .prepare_text("abc", &manager.resolve_chain(&FontRequest::default()))
        .unwrap();
    let mut cloned = manager.clone();
    cloned.register_font("Local Only", test_font_bytes()).unwrap();
    assert_eq!(cloned.database().len(), manager.database().len() + 1);
    let request = FontRequest::families(FontFamilyList::new([FontFamily::named("Local Only")]));
    assert_ne!(
        manager.resolve_font(&request).family.as_deref(),
        Some("Local Only")
    );
    let builds_before = manager.backend_cache_stats().metadata_builds;
    let clone_prepared = cloned
        .prepare_text("abc", &cloned.resolve_chain(&FontRequest::default()))
        .unwrap();
    assert!(Arc::ptr_eq(&original.fonts[0], &clone_prepared.fonts[0]));
    assert_eq!(manager.backend_cache_stats().metadata_builds, builds_before);
}

#[test]
fn dense_layout_indices_are_not_stable_font_ids() {
    let mut manager = FontManager::empty();
    manager.cache = BackendFaceCache::isolated();
    manager.register_font("First", test_font_bytes()).unwrap();
    let last = manager.register_font("Last", &read_fixture_font_by_id("cell-inter-semibold")).unwrap();
    let prepared = manager.prepare_text("A", &[last]).unwrap();
    assert_eq!(last.0, 1);
    assert_eq!(prepared.ids, [last]);
    assert_eq!(prepared.dense_index('A'), 0);
    assert!(Arc::ptr_eq(
        &prepared.fonts[0],
        &manager.backend_face(last).unwrap()
    ));
    drop(prepared);
    manager.trim_unused_backend_faces();
    assert!(
        manager
            .backend_face(last)
            .unwrap()
            .covers("A", super::super::backend::BackendLimits::default())
            .unwrap()
    );
    assert_eq!(
        manager
            .resolve_font(&FontRequest::families(FontFamilyList::new([
                FontFamily::named("Last")
            ])))
            .font,
        Some(last)
    );
}

#[test]
fn fixed_latin_coverage_keeps_cjk_and_missing_scalars_out_of_the_primary_face() {
    let source = FaceData::new(FaceBytes::Application(Arc::from(test_font_bytes())), 0).unwrap();
    let samples = ['A', 'z', 'é', '中', '\u{0301}', '🦀', '\u{10ffff}'];
    assert_eq!(
        source.covered(&samples).unwrap(),
        [true, true, true, false, true, false, false]
    );
}

#[test]
fn unavailable_first_face_reaches_valid_fallback_without_reusing_ids() {
    let mut manager = FontManager::empty();
    manager.cache = BackendFaceCache::isolated();
    let broken = manager
        .database
        .register_data(
            "Broken".into(),
            FontSourceKind::System,
            Arc::new(FaceData {
                key: uuid::Uuid::new_v4(),
                collection_index: 0,
                bytes: FaceBytes::Application(Arc::from(&b"invalid font"[..])),
            }),
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
        .unwrap();
    let good = manager.register_font("Good", test_font_bytes()).unwrap();
    let prepared = manager.prepare_text("abc", &[broken, good]).unwrap();
    assert_eq!(prepared.ids, [good]);
    assert_eq!(broken.0, 0);
    assert_eq!(good.0, 1);
}

#[test]
fn css_family_parser_preserves_named_and_generic_fallbacks() {
    let list =
        FontFamilyList::parse_css(r#""PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif"#)
            .unwrap();
    assert_eq!(list.families().len(), 4);
    assert_eq!(list.families()[0], FontFamily::named("PingFang SC"));
    assert_eq!(list.families()[2], FontFamily::SystemUi);
}

#[test]
fn missing_named_family_reaches_builtin_chinese_fallback() {
    let manager = FontManager::new();
    let request = FontRequest::families(FontFamilyList::new([FontFamily::named("Missing")]));
    let resolution = manager.resolve_fallback(&request, '中');
    assert_eq!(resolution.status, FontResolutionStatus::BuiltInFallback);
    assert_eq!(resolution.source, Some(FontSourceKind::BundledFallback));
}

#[test]
fn missing_scalar_resolution_reports_unresolved_instead_of_claiming_builtin_coverage() {
    let manager = FontManager::new();
    let resolution = manager.resolve_fallback(&FontRequest::default(), '\u{10ffff}');
    assert_eq!(resolution.status, FontResolutionStatus::Unresolved);
    assert_eq!(resolution.font, None);
    assert_eq!(resolution.source, None);
}

#[test]
fn bundled_ui_font_is_the_cross_platform_latin_default() {
    let manager = FontManager::new();
    let resolution = manager.resolve_fallback(&FontRequest::default(), 'A');
    assert_eq!(resolution.family.as_deref(), Some(UI_FAMILY));
    assert_eq!(resolution.source, Some(FontSourceKind::BundledFallback));
    assert_eq!(resolution.status, FontResolutionStatus::BuiltInFallback);
}

#[test]
fn bundled_monospace_font_is_the_cross_platform_code_default() {
    let manager = FontManager::new();
    let resolution = manager.resolve_fallback(
        &FontRequest::role(FontRole::Code).with_weight(FontWeight::SEMIBOLD),
        'A',
    );
    assert_eq!(resolution.family.as_deref(), Some(MONOSPACE_FAMILY));
    assert_eq!(resolution.source, Some(FontSourceKind::BundledFallback));
    assert_eq!(resolution.status, FontResolutionStatus::BuiltInFallback);
}

#[test]
fn invalid_application_font_is_recoverable() {
    let mut manager = FontManager::new();
    assert!(matches!(
        manager.register_font("Broken", b"not a font"),
        Err(FontLoadError::Invalid(_))
    ));
}

#[test]
fn requested_weight_and_style_select_the_closest_registered_face() {
    let mut manager = FontManager::empty();
    let regular = manager
        .register_font_variant(
            "Typography Test",
            &read_fixture_font_by_id("cell-cjk-fallback"),
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
        .unwrap();
    let semibold_italic = manager
        .register_font_variant(
            "Typography Test",
            &read_fixture_font_by_id("cell-cjk-fallback"),
            FontWeight::SEMIBOLD,
            FontStyle::Italic,
        )
        .unwrap();
    let families = FontFamilyList::new([FontFamily::named("Typography Test")]);

    assert_eq!(
        manager
            .resolve_font(&FontRequest::families(families.clone()))
            .font,
        Some(regular)
    );
    assert_eq!(
        manager
            .resolve_font(
                &FontRequest::families(families)
                    .with_weight(FontWeight::SEMIBOLD)
                    .with_style(FontStyle::Italic)
            )
            .font,
        Some(semibold_italic)
    );
}

#[test]
fn empty_database_reports_unresolved_without_panicking() {
    let manager = FontManager::empty();
    assert_eq!(
        manager
            .resolve_fallback(&FontRequest::default(), 'A')
            .status,
        FontResolutionStatus::Unresolved
    );
}

#[test]
fn registering_system_fonts_is_idempotent() {
    let mut manager = FontManager::new();
    let _ = manager.register_system_fonts();
    let count = manager.database().len();
    let second = manager.register_system_fonts();
    assert_eq!(manager.database().len(), count);
    assert_eq!(second.registered, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_platform_default_prefers_system_font_for_latin() {
    let manager = FontManager::platform_default();
    let resolution = manager.resolve_fallback(&FontRequest::default(), 'A');
    assert_eq!(resolution.source, Some(FontSourceKind::System));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn external_fallback_fonts_are_registered_lazily_without_reading_simsun() {
    let manager = FontManager::new();
    let built_in_id = manager.built_in.expect("external cjk fallback registered");
    let data = manager.database.data(built_in_id).expect("face data");
    assert!(
        !data.is_external_loaded(),
        "simsun.ttf must not be read from disk during startup registration"
    );
    let latin = manager.resolve_fallback(&FontRequest::default(), 'A');
    assert_eq!(latin.source, Some(FontSourceKind::BundledFallback));
    assert!(
        !data.is_external_loaded(),
        "simsun.ttf must remain unloaded when Latin is covered earlier in the chain"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn system_fonts_outrank_external_fallbacks_in_resolution_chain() {
    let mut manager = FontManager::empty();
    let report = manager.register_system_fonts();
    let ext_report = manager.register_default_external_fallbacks();
    assert!(ext_report.registered >= 5);
    if report.registered > 0 {
        let latin = manager.resolve_fallback(&FontRequest::default(), 'A');
        assert_eq!(
            latin.source,
            Some(FontSourceKind::System),
            "system font must take precedence over external bundled fallback"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn missing_external_content_root_degrades_gracefully() {
    let registry = cell_content::ContentRegistry::with_roots(None, None);
    assert!(registry.load_font_manifest().is_err());
    let mut manager = FontManager::empty();
    let _ = manager.register_system_fonts();
    let _ = manager.resolve_font(&FontRequest::default());
}

#[cfg(test)]
mod source_ownership_f3_tests {
    use super::super::*;
    #[test]
    fn collection_faces_share_bytes_but_keep_distinct_face_identities_and_metadata() {
        let bytes = super::super::super::data::test_two_face_collection();
        let mut manager = FontManager::empty();
        manager.isolate_parsed_cache();
        let a = manager
            .register_font_collection_face("Collection UI", &bytes, 0)
            .unwrap();
        let b = manager
            .register_font_collection_face("Collection Mono", &bytes, 1)
            .unwrap();
        let alias = manager
            .register_font_collection_face("Collection Alias", &bytes, 0)
            .unwrap();
        let source_a = manager.database.data(a).unwrap();
        let source_b = manager.database.data(b).unwrap();
        assert_ne!(source_a.key, source_b.key);
        assert_eq!(
            (source_a.collection_index, source_b.collection_index),
            (0, 1)
        );
        assert!(Arc::ptr_eq(source_a, manager.database.data(alias).unwrap()));
        let (FaceBytes::Application(bytes_a), FaceBytes::Application(bytes_b)) =
            (&source_a.bytes, &source_b.bytes)
        else {
            panic!("application collection expected")
        };
        assert!(Arc::ptr_eq(bytes_a, bytes_b));
        let stats = manager.source_memory_stats();
        assert_eq!(stats.registered_faces, 3);
        assert_eq!(stats.source_faces, 2);
        assert_eq!(stats.application_owners, 1);
        assert_eq!(stats.application_bytes, bytes.len());
        assert_eq!(stats.opaque_system_heap_bytes, Some(0));
        assert_eq!(manager.backend_cache_stats().metadata_builds, 2);
    }
}

#[test]
fn available_families_deduplicates_weights_and_resolves_family_spec() {
    let mut manager = FontManager::new();
    let bytes = test_font_bytes();
    manager
        .register_font_variant(
            "Custom Brand",
            bytes,
            FontWeight::SEMIBOLD,
            FontStyle::Normal,
        )
        .unwrap();
    manager
        .register_font_variant(
            "custom brand",
            bytes,
            FontWeight::REGULAR,
            FontStyle::Normal,
        )
        .unwrap();

    let catalog = manager.available_families();
    let custom = catalog
        .iter()
        .find(|entry| entry.family.eq_ignore_ascii_case("Custom Brand"))
        .expect("custom brand family should be listed");
    assert_eq!(custom.source, FontSourceKind::Application);
    assert_eq!(custom.weights, vec![FontWeight::REGULAR, FontWeight::SEMIBOLD]);

    let exact = manager.resolve_family_spec(Some("Custom Brand"), FontWeight::REGULAR);
    assert_eq!(exact.status, FontResolutionStatus::Exact);
    assert_eq!(exact.family.as_deref(), Some("custom brand"));

    let fallback = manager.resolve_family_spec(Some("NonExistent Font XYZ"), FontWeight::REGULAR);
    assert_ne!(fallback.status, FontResolutionStatus::Exact);
    assert!(fallback.family.is_some());

    let inherited = manager.resolve_family_spec(None, FontWeight::REGULAR);
    assert!(inherited.family.is_some());
}

#[test]
fn system_fallbacks_prioritize_matching_font_weight() {
    let mut manager = FontManager::new();
    let bytes = test_font_bytes();
    let regular = manager
        .register_font_variant("Mock CJK", bytes, FontWeight::REGULAR, FontStyle::Normal)
        .unwrap();
    let semibold = manager
        .register_font_variant("Mock CJK", bytes, FontWeight::SEMIBOLD, FontStyle::Normal)
        .unwrap();
    manager.push_system_fallback(regular);
    manager.push_system_fallback(semibold);

    let regular_chain = manager.resolve_chain(&FontRequest {
        weight: FontWeight::REGULAR,
        ..FontRequest::default()
    });
    let semibold_chain = manager.resolve_chain(&FontRequest {
        weight: FontWeight::SEMIBOLD,
        ..FontRequest::default()
    });
    let reg_pos_in_regular = regular_chain.iter().position(|&id| id == regular).unwrap();
    let semi_pos_in_regular = regular_chain.iter().position(|&id| id == semibold).unwrap();
    assert!(reg_pos_in_regular < semi_pos_in_regular);

    let reg_pos_in_semibold = semibold_chain.iter().position(|&id| id == regular).unwrap();
    let semi_pos_in_semibold = semibold_chain.iter().position(|&id| id == semibold).unwrap();
    assert!(semi_pos_in_semibold < reg_pos_in_semibold);
}

#[test]
fn pure_rust_sha256_matches_fips_vectors_and_bundled_jetbrains_mono() {
    assert_eq!(
        sha256_bytes(b""),
        [
            0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
            0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
            0x78, 0x52, 0xb8, 0x55,
        ]
    );
    assert_eq!(
        sha256_bytes(b"abc"),
        [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ]
    );
    assert_eq!(
        sha256_bytes(include_bytes!(
            "../../cell_content/runtime/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"
        )),
        JETBRAINS_MONO_REGULAR_SHA256
    );
    assert_eq!(
        sha256_bytes(include_bytes!(
            "../../cell_content/runtime/fonts/jetbrains-mono/JetBrainsMono-SemiBold.ttf"
        )),
        JETBRAINS_MONO_SEMIBOLD_SHA256
    );
}
