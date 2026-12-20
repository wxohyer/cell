//! 字体后端候选结果、编辑几何、缓存与资源预算的回归对照。
use super::{FontManager, FontRequest, backend::*, layout::*};
use unicode_segmentation::UnicodeSegmentation;

fn faces(platform: bool) -> Vec<BackendFace> {
    let manager = if platform {
        FontManager::platform_default()
    } else {
        FontManager::new()
    };
    manager
        .resolve_chain(&FontRequest::default())
        .iter()
        .copied()
        .map(|id| BackendFace::new(fresh_source(manager.candidate_source(id).unwrap())))
        .collect()
}
// 每个测试拥有独立惰性计数，不复制 TTC/应用字节。
// 同一测试内别名仍共享来源及同一后端拥有者。
fn fresh_source(
    source: std::sync::Arc<super::data::FaceData>,
) -> std::sync::Arc<super::data::FaceData> {
    use super::data::{FaceBytes, FaceData};
    let bytes = match &source.bytes {
        FaceBytes::Static(bytes) => FaceBytes::Static(*bytes),
        FaceBytes::Application(bytes) => FaceBytes::Application(bytes.clone()),
        #[cfg(not(target_arch = "wasm32"))]
        FaceBytes::System {
            database,
            id,
            stamp,
        } => FaceBytes::System {
            database: database.clone(),
            id: *id,
            stamp: stamp.clone(),
        },
        #[cfg(not(target_arch = "wasm32"))]
        FaceBytes::ExternalFile {
            path,
            expected_sha256,
            hint_compat_loopcall,
            ..
        } => FaceBytes::ExternalFile {
            path: path.clone(),
            expected_sha256: *expected_sha256,
            hint_compat_loopcall: *hint_compat_loopcall,
            loaded: std::sync::Arc::new(std::sync::OnceLock::new()),
        },
    };
    FaceData::new(bytes, source.collection_index).unwrap()
}
fn measured(text: &str, faces: &[BackendFace], options: LayoutOptions) -> MeasuredText {
    measure(text, faces, options, &[], BackendLimits::default()).unwrap()
}
fn ligature_fixture_faces() -> Vec<BackendFace> {
    use super::data::{FaceBytes, FaceData};
    let source = FaceData::new(
        FaceBytes::Static(include_bytes!(
            "../../eui/tests/fixtures/font-memory/shaping/NotoSerif-Regular.ttf"
        )),
        0,
    )
    .unwrap();
    vec![BackendFace::new(source)]
}

#[test]
fn candidate_measurement_has_real_ink_without_rasterizing() {
    let faces = faces(false);
    let before: u64 = faces.iter().map(|f| f.stats().rasterizations).sum();
    let text = measured("Cell 中文 Abg", &faces, LayoutOptions::default());
    assert!(text.width > 0.0);
    assert!(text.bounds.is_some());
    assert!(text.glyphs.iter().any(|g| g.ink.is_some()));
    assert_eq!(
        before,
        faces.iter().map(|f| f.stats().rasterizations).sum::<u64>()
    );
    assert!(faces.iter().map(|f| f.stats().outline_draws).sum::<u64>() > 0);
}

#[test]
fn candidate_ligatures_and_combining_marks_keep_all_grapheme_stops() {
    let faces = faces(false);
    for input in ["office ffi fi", "a\u{301} cafe\u{301}", "中文 Cell"] {
        let text = measured(input, &faces, LayoutOptions::default());
        let expected: Vec<_> = input
            .grapheme_indices(true)
            .map(|(at, _)| at)
            .chain([input.len()])
            .collect();
        let stops: Vec<_> = text.geometry.lines[0]
            .boundaries
            .iter()
            .map(|b| b.byte)
            .collect();
        assert_eq!(stops, expected);
        assert!(
            text.geometry.lines[0]
                .boundaries
                .windows(2)
                .all(|w| w[0].x <= w[1].x)
        );
        for byte in expected {
            let caret = text.geometry.caret(byte);
            assert!(caret.min.x.is_finite());
        }
    }
    let fixture = ligature_fixture_faces();
    let ffi = measured("ffi", &fixture, LayoutOptions::default());
    // 固定 Noto Serif SHA；独立 C HarfBuzz 14.6 按默认 LTR/Latn/en 核验：
    // UPEM1000 下 ffi 为 glyph2144、advance1002，fi 为 2146/663。
    assert_eq!(ffi.glyphs.len(), 1);
    assert_eq!(ffi.glyphs[0].glyph, 2144);
    assert_eq!(ffi.glyphs[0].cluster, 0..3);
    assert!((ffi.width - 16.0 * 1002.0 / 1000.0).abs() < 1.0 / 64.0);
    let fi = measured("fi", &fixture, LayoutOptions::default());
    assert_eq!(fi.glyphs.len(), 1);
    assert_eq!(fi.glyphs[0].glyph, 2146);
    assert!((fi.width - 16.0 * 663.0 / 1000.0).abs() < 1.0 / 64.0);
    let stops = &ffi.geometry.lines[0].boundaries;
    assert!((stops[1].x * 3.0 - stops[3].x).abs() < 1.0 / 64.0);
    assert!((stops[2].x * 3.0 - stops[3].x * 2.0).abs() < 1.0 / 64.0);
}

#[test]
fn fitting_paragraph_uses_one_shaping_pass_and_preserves_ligatures() {
    let faces = ligature_fixture_faces();
    let natural = measured("ffi", &faces, LayoutOptions::default());
    assert_eq!(natural.shape_calls, 1);

    let exact = measured(
        "ffi\r\nffi",
        &faces,
        LayoutOptions {
            max_width: Some(natural.width),
            max_runs: 2,
            ..Default::default()
        },
    );
    assert_eq!(exact.shape_calls, 2);
    assert_eq!(exact.geometry.lines.len(), 2);
    assert_eq!(exact.glyphs.len(), 2);
    for (line, glyph) in exact.geometry.lines.iter().zip(&exact.glyphs) {
        assert_eq!(glyph.glyph, natural.glyphs[0].glyph);
        assert_eq!(line.advance_width, natural.width);
        assert_eq!(line.boundaries.len(), 4);
    }

    let wrapped = measured(
        "ffi",
        &faces,
        LayoutOptions {
            max_width: Some(natural.width - 1.0),
            ..Default::default()
        },
    );
    assert!(wrapped.geometry.lines.len() > 1);
    assert!(wrapped.shape_calls > 1);
    assert!(
        wrapped
            .glyphs
            .iter()
            .all(|g| g.glyph != natural.glyphs[0].glyph)
    );
}

#[test]
fn candidate_hard_lines_controls_and_dpr_are_logical() {
    let faces = faces(false);
    let empty = measured("", &faces, LayoutOptions::default());
    assert!(empty.geometry.lines.is_empty());
    assert!(empty.bounds.is_none() && empty.glyphs.is_empty());
    assert_eq!((empty.width, empty.height), (0.0, 0.0));
    assert_eq!(
        measured("\n", &faces, LayoutOptions::default())
            .geometry
            .lines
            .len(),
        1
    );
    let zero_width = measured(
        "ABC",
        &faces,
        LayoutOptions {
            max_width: Some(0.0),
            ..Default::default()
        },
    );
    assert_eq!(zero_width.geometry.lines.len(), 3);
    let text = measured("A\t B\r\n\n", &faces, LayoutOptions::default());
    assert_eq!(text.geometry.lines.len(), 2);
    // 固定 F0 的空硬换行行只保留消耗终止符后的规范停点；
    // 相同 x 的 LF 前别名不构成额外可编辑停点。
    assert_eq!(text.geometry.lines[1].boundaries.len(), 1);
    assert_eq!(text.geometry.lines[1].boundaries[0].byte, 7);
    assert_eq!(text.geometry.lines[1].boundaries.last().unwrap().byte, 7);
    let a = measured(
        "AV office 中文",
        &faces,
        LayoutOptions {
            scale: 1.0,
            max_width: Some(60.0),
            ..Default::default()
        },
    );
    let b = measured(
        "AV office 中文",
        &faces,
        LayoutOptions {
            scale: 2.0,
            max_width: Some(60.0),
            ..Default::default()
        },
    );
    assert_eq!(a.geometry.lines.len(), b.geometry.lines.len());
    for (a, b) in a.geometry.lines.iter().zip(&b.geometry.lines) {
        assert!((a.advance_width - b.advance_width).abs() < 1.0 / 64.0);
    }
}

#[test]
fn candidate_multiline_vertical_positions_match_frozen_f0_metrics() {
    // F0 commit988b72b7、内置字体、夹具 v1、size18/DPR1/width360/line-height1.15。
    // 数值来自独立旧后端 p4-shaping 与 p4-cjk-bundled 报告。
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../eui/tests/fixtures/font-memory/corpora.json"
    ))
    .unwrap();
    let faces = faces(false);
    let options = LayoutOptions {
        font_size: 18.0,
        max_width: Some(360.0),
        ..Default::default()
    };
    for (name, tops, baselines, height) in [
        (
            "shaping",
            vec![0.0, 25.3, 50.6, 75.9],
            vec![18.0, 43.3, 68.6, 93.9],
            97.9,
        ),
        ("cjk", vec![0.0, 25.3, 50.6], vec![18.0, 43.3, 66.6], 71.6),
        (
            "grapheme",
            vec![0.0, 25.3, 50.6, 75.9, 101.2],
            vec![18.0, 43.3, 68.6, 93.9, 119.2],
            123.2,
        ),
    ] {
        let result = measured(fixture[name].as_str().unwrap(), &faces, options);
        assert_eq!(result.geometry.lines.len(), tops.len());
        for ((line, top), baseline) in result.geometry.lines.iter().zip(tops).zip(baselines) {
            assert!(
                (line.top - top).abs() < 1.0 / 64.0,
                "{name}: top {} vs {top}",
                line.top
            );
            assert!(
                (line.baseline - baseline).abs() < 1.0 / 64.0,
                "{name}: baseline {} vs {baseline}",
                line.baseline
            );
            assert!((line.height - 20.7).abs() < 1.0 / 64.0);
        }
        assert!(
            (result.height - height).abs() < 1.0 / 64.0,
            "{name}: total {} vs {height}",
            result.height
        );
    }
}

#[test]
fn candidate_limits_fail_before_pixel_allocation() {
    let faces = faces(false);
    let face = &faces[0];
    assert!(InstanceKey::new(f32::NAN, &[], true).is_err());
    assert!(InstanceKey::new(16.0, &[i16::MAX], true).is_err());
    let instance = InstanceKey::new(16.0, &[], true).unwrap();
    assert!(matches!(
        face.outline(u32::MAX, &instance, BackendLimits::default()),
        Err(BackendError::Invalid(_))
    ));
    assert!(matches!(
        face.validate(BackendLimits {
            source_bytes: 1,
            ..Default::default()
        }),
        Err(BackendError::Budget(_))
    ));
    assert!(matches!(
        face.shape(
            "overflow",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits {
                text_bytes: 1,
                ..Default::default()
            }
        ),
        Err(BackendError::Budget(_))
    ));
    let run = face
        .shape(
            "A",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    assert!(matches!(
        face.outline(
            run.glyphs[0].glyph,
            &instance,
            BackendLimits {
                path_elements: 0,
                ..Default::default()
            }
        ),
        Err(BackendError::Budget(_))
    ));
    let outline = face
        .outline(run.glyphs[0].glyph, &instance, BackendLimits::default())
        .unwrap();
    let before = face.stats().rasterizations;
    assert!(matches!(
        face.rasterize(
            &outline,
            BackendLimits {
                raster_bytes: 0,
                ..Default::default()
            },
            false
        ),
        Err(BackendError::Budget(_))
    ));
    assert_eq!(face.stats().rasterizations, before);
    assert!(
        measure(
            "A",
            &faces,
            LayoutOptions {
                font_size: 1e30,
                scale: 1e-40,
                ..Default::default()
            },
            &[],
            BackendLimits::default()
        )
        .is_err()
    );
    assert!(
        measure(
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            &faces,
            LayoutOptions {
                font_size: 1e38,
                scale: 1e-37,
                line_height: 1.0,
                ..Default::default()
            },
            &[],
            BackendLimits::default()
        )
        .is_err()
    );
}

#[test]
fn candidate_alpha_is_coverage_and_shared_source_reuses_lazy_metadata() {
    let manager = FontManager::new();
    let id = manager.resolve_chain(&FontRequest::default())[0];
    let source = fresh_source(manager.candidate_source(id).unwrap());
    let a = BackendFace::new(source.clone());
    let b = BackendFace::new(source);
    let instance = InstanceKey::new(24.0, &[], true).unwrap();
    let run = a
        .shape(
            "A",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    let outline = a
        .outline(run.glyphs[0].glyph, &instance, BackendLimits::default())
        .unwrap();
    let raster = b
        .rasterize(&outline, BackendLimits::default(), false)
        .unwrap();
    assert_eq!(
        raster.alpha.len(),
        raster.width as usize * raster.height as usize
    );
    assert!(raster.alpha.iter().any(|v| *v == 0));
    assert!(raster.alpha.iter().any(|v| *v > 0 && *v < 255));
    assert!(raster.alpha.iter().any(|v| *v == 255));
    assert_eq!(a.stats().rasterizations, b.stats().rasterizations);
    assert_eq!(a.stats().shaper_builds, b.stats().shaper_builds);
    assert_eq!(a.source_key(), b.source_key());
}

#[test]
fn candidate_repeated_glyph_bounds_are_sparse_and_source_access_is_batched() {
    let faces = faces(false);
    let result = measured(&"A".repeat(1024), &faces, LayoutOptions::default());
    assert_eq!(result.glyphs.len(), 1024);
    assert_eq!(
        faces.iter().map(|f| f.stats().outline_draws).sum::<u64>(),
        1
    );
    // 一次 cmap 批查询、一次整段整形和一次唯一边界批查询。
    assert_eq!(
        faces.iter().map(|f| f.stats().source_accesses).sum::<u64>(),
        3
    );
}

#[test]
fn candidate_missing_scalars_and_zwj_clusters_remain_editable_with_diagnostics() {
    let faces = faces(false);
    for input in ["A\u{10ffff}B", "👨‍👩‍👧‍👦"] {
        let result = measured(input, &faces, LayoutOptions::default());
        let expected: Vec<_> = input
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .chain([input.len()])
            .collect();
        assert_eq!(
            result.geometry.lines[0]
                .boundaries
                .iter()
                .map(|b| b.byte)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(!result.missing_clusters.is_empty());
        assert!(
            result
                .glyphs
                .iter()
                .any(|glyph| glyph.missing && glyph.glyph == 0)
        );
        assert!(result.width.is_finite());
        for range in &result.missing_clusters {
            assert!(expected.contains(&range.start) && expected.contains(&range.end));
        }
    }
}

#[test]
fn candidate_unshaped_scripts_keep_ltr_editing_with_nonfatal_compatibility_diagnostic() {
    let faces = faces(false);
    for input in ["Cell العربية 中文", "A हिन्दी B", "שלום Cell"] {
        let result = measured(input, &faces, LayoutOptions::default());
        let expected: Vec<_> = input
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .chain([input.len()])
            .collect();
        assert_eq!(
            result.geometry.lines[0]
                .boundaries
                .iter()
                .map(|b| b.byte)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(!result.compatibility_clusters.is_empty());
        assert!(result.width.is_finite() && !result.glyphs.is_empty());
        assert!(
            result.geometry.lines[0]
                .boundaries
                .windows(2)
                .all(|pair| pair[0].x <= pair[1].x)
        );
    }
}

#[test]
fn candidate_bad_source_falls_back_with_diagnostic_and_all_bad_sources_fail() {
    use super::data::{FaceBytes, FaceData};
    let manager = FontManager::new();
    let primary = manager
        .candidate_source(manager.resolve_chain(&FontRequest::default())[0])
        .unwrap();
    let bytes: std::sync::Arc<[u8]> = match &primary.bytes {
        FaceBytes::Static(bytes) => std::sync::Arc::from(*bytes),
        FaceBytes::Application(bytes) => bytes.clone(),
        #[cfg(not(target_arch = "wasm32"))]
        FaceBytes::ExternalFile { path, .. } => {
            std::sync::Arc::from(std::fs::read(path).expect("external fallback font bytes"))
        }
        _ => panic!("unexpected primary font source"),
    };
    // 模拟注册后目录/来源身份失效。
    let bad = BackendFace::new(std::sync::Arc::new(FaceData {
        key: uuid::Uuid::new_v4(),
        collection_index: u32::MAX,
        bytes: FaceBytes::Application(bytes),
    }));
    let mut candidates = vec![bad.clone()];
    candidates.extend(faces(false));
    let result = measured("A\u{10ffff}", &candidates, LayoutOptions::default());
    assert_eq!(result.source_diagnostics.len(), 1);
    assert_eq!(result.source_diagnostics[0].source, bad.source_key());
    assert_eq!(result.source_diagnostics[0].face, 0);
    assert!(!result.missing_clusters.is_empty());
    assert!(
        measure(
            "A",
            &[bad],
            LayoutOptions::default(),
            &[],
            BackendLimits::default()
        )
        .is_err()
    );
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires a real variable primary font plus independent CJK fallback"]
fn candidate_variable_primary_and_static_fallback_use_their_own_locations() {
    use skrifa::MetadataProvider as _;
    let (source, axes) = if let Some(path) = std::env::var_os("EUI_F1_VARIABLE_FONT") {
        use super::data::{FaceBytes, FaceData};
        let path = std::path::PathBuf::from(path);
        assert!(path.is_absolute());
        assert!(std::fs::metadata(&path).unwrap().len() <= 64 * 1024 * 1024);
        let source = FaceData::new(
            FaceBytes::Application(std::sync::Arc::from(std::fs::read(&path).unwrap())),
            0,
        )
        .unwrap();
        let axes = source
            .with_bytes(|bytes| {
                skrifa::FontRef::from_index(bytes, 0)
                    .map(|face| face.axes().len())
                    .map_err(|_| super::FontLoadError::Invalid("explicit variable fixture"))
            })
            .unwrap();
        assert!(axes > 0 && axes <= 64);
        println!(
            "external variable fixture (not a system-directory variable acceptance): {}",
            path.display()
        );
        (source, axes)
    } else {
        let manager = FontManager::platform_default();
        let found = (0..manager.database().len()).find_map(|index| {
            let source = manager.candidate_source(super::FontId(index as u16)).ok()?;
            let (axes, latin, cjk) = source
                .with_bytes(|bytes| {
                    skrifa::FontRef::from_index(bytes, source.collection_index)
                        .map(|face| {
                            (
                                face.axes().len(),
                                face.charmap().map('A').is_some_and(|g| g.to_u32() != 0),
                                face.charmap().map('中').is_some_and(|g| g.to_u32() != 0),
                            )
                        })
                        .map_err(|_| super::FontLoadError::Invalid("variable test face"))
                })
                .ok()?;
            (axes > 0 && axes <= 64 && latin && !cjk).then_some((source, axes))
        });

        found.expect("no registered variable platform face; set EUI_F1_VARIABLE_FONT to a fixed official variable fixture")
    };
    let mut sample_faces = vec![BackendFace::new(fresh_source(source))];
    sample_faces.extend(faces(false));
    let mut coords = vec![0i16; axes];
    coords[0] = 8192;
    let instances: Vec<_> = sample_faces
        .iter()
        .enumerate()
        .map(|(i, _)| InstanceKey::new(20.0, if i == 0 { &coords } else { &[] }, true).unwrap())
        .collect();
    let result = measure_with_instances(
        "A中文",
        &sample_faces,
        LayoutOptions {
            font_size: 20.0,
            ..Default::default()
        },
        &instances,
        BackendLimits::default(),
    )
    .unwrap();
    assert!(result.glyphs.iter().any(|g| g.face == 0));
    assert!(result.glyphs.iter().any(|g| g.face > 0));
    for glyph in &result.glyphs {
        assert_eq!(glyph.instance, instances[glyph.face]);
    }
    let default_key = InstanceKey::new(20.0, &[], true).unwrap();
    let default_run = sample_faces[0]
        .shape(
            "A",
            0,
            &default_key,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    let changed_run = sample_faces[0]
        .shape(
            "A",
            0,
            &instances[0],
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    let default_outline = sample_faces[0]
        .outline(
            default_run.glyphs[0].glyph,
            &default_key,
            BackendLimits::default(),
        )
        .unwrap();
    let changed_outline = sample_faces[0]
        .outline(
            changed_run.glyphs[0].glyph,
            &instances[0],
            BackendLimits::default(),
        )
        .unwrap();
    let default_pixels = sample_faces[0]
        .rasterize(&default_outline, BackendLimits::default(), false)
        .unwrap();
    let changed_pixels = sample_faces[0]
        .rasterize(&changed_outline, BackendLimits::default(), false)
        .unwrap();
    assert!(
        default_run.advance != changed_run.advance
            || default_pixels.bounds != changed_pixels.bounds
            || default_pixels.alpha != changed_pixels.alpha,
        "the nondefault location must affect real metrics or pixels"
    );
    println!(
        "variable source: {}",
        sample_faces[0].source_manifest().unwrap()
    );
}

#[test]
fn candidate_shaping_budget_failure_is_rejected_and_next_shape_is_clean() {
    let faces = ligature_fixture_faces();
    let face = &faces[0];
    let instance = InstanceKey::new(16.0, &[], true).unwrap();
    assert!(matches!(
        face.shape(
            "office",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits {
                shape_operations: 0,
                ..Default::default()
            }
        ),
        Err(BackendError::Budget(_))
    ));
    // 以正预算调用真实字体整形器；预算耗尽时，
    // 不能发布残留的表面合法部分字形。
    assert!(matches!(
        face.shape(
            "office ffi AV",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits {
                shape_operations: 1,
                ..Default::default()
            }
        ),
        Err(BackendError::Budget(_))
    ));
    let first = face
        .shape(
            "office",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    let warm = face
        .shape(
            "office",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    assert_eq!(first.advance, warm.advance);
    assert_eq!(
        first.glyphs.iter().map(|g| g.glyph).collect::<Vec<_>>(),
        warm.glyphs.iter().map(|g| g.glyph).collect::<Vec<_>>()
    );
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires a real system TTC with two registered faces; independent Native gate"]
fn candidate_platform_ttc_faces_keep_source_scope_and_reject_foreign_outline() {
    use super::data::{FaceBytes, FaceData};
    use std::{collections::HashMap, path::PathBuf, sync::Arc};
    let manager = FontManager::platform_default();
    let mut sources = HashMap::<PathBuf, Vec<Arc<FaceData>>>::new();
    for index in 0..manager.database().len() {
        let source = manager
            .candidate_source(super::FontId(index as u16))
            .unwrap();
        if let FaceBytes::System { database, id, .. } = &source.bytes {
            if let Some((fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _), _)) =
                database.face_source(*id)
            {
                sources.entry(path).or_default().push(source);
            }
        }
    }
    let pair = sources
        .into_values()
        .find_map(|sources| {
            for a in &sources {
                for b in &sources {
                    if a.collection_index != b.collection_index {
                        let a = BackendFace::new(a.clone());
                        let b = BackendFace::new(b.clone());
                        if a.covers("A", BackendLimits::default()).unwrap_or(false)
                            && b.covers("A", BackendLimits::default()).unwrap_or(false)
                        {
                            return Some((a, b));
                        }
                    }
                }
            }
            None
        })
        .expect("no real platform TTC pair with A; record this environment gate as unavailable");
    let instance = InstanceKey::new(20.0, &[], true).unwrap();
    let run_a = pair
        .0
        .shape(
            "A",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    let run_b = pair
        .1
        .shape(
            "A",
            0,
            &instance,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    let outline = pair
        .0
        .outline(run_a.glyphs[0].glyph, &instance, BackendLimits::default())
        .unwrap();
    assert!(run_a.advance > 0.0 && run_b.advance > 0.0);
    assert_ne!(pair.0.collection_index(), pair.1.collection_index());
    assert_ne!(pair.0.source_key(), pair.1.source_key());
    assert!(matches!(
        pair.1.rasterize(&outline, BackendLimits::default(), false),
        Err(BackendError::Invalid(_))
    ));
    assert!(
        pair.0
            .rasterize(&outline, BackendLimits::default(), false)
            .is_ok()
    );
}

#[test]
#[ignore = "independent F1 CPU pipeline probe; writes review artifacts only when explicitly run"]
fn candidate_pipeline_probe() {
    let output = std::env::var_os("EUI_F1_OUTPUT_DIR")
        .map(std::path::PathBuf::from)
        .expect("EUI_F1_OUTPUT_DIR must name a new absolute artifact directory");
    assert!(output.is_absolute());
    std::fs::create_dir_all(
        output
            .parent()
            .expect("artifact directory requires a parent"),
    )
    .unwrap();
    std::fs::create_dir(&output)
        .expect("artifact directory already exists; choose a fresh path to preserve prior samples");
    let mut report = Vec::new();
    for platform in [false, true] {
        let mut sample_faces = faces(platform);
        // 数学样例显式请求数学字体面；UI 默认后备不得获取它。
        let math_manager = FontManager::new();
        let math_request =
            FontRequest::families(super::FontFamilyList::new([super::FontFamily::named(
                super::manager::MATH_FAMILY,
            )]));
        let math_faces: Vec<_> = math_manager
            .resolve_chain(&math_request)
            .iter()
            .copied()
            .map(|id| BackendFace::new(math_manager.candidate_source(id).unwrap()))
            .collect();
        for (name, input) in [
            ("mixed", "Cell 中文字体\nAV office ffi a\u{301}"),
            ("math", "x² + y² = √2  ∑ ∫ π"),
        ] {
            if name == "math" {
                sample_faces = math_faces.clone();
            }
            for scale in [1.0, 2.0] {
                let options = LayoutOptions {
                    font_size: 24.0,
                    scale,
                    ..Default::default()
                };
                let begin = std::time::Instant::now();
                let measured = measured(input, &sample_faces, options);
                let measure_us = begin.elapsed().as_micros();
                let width = ((measured.width + 20.0) * scale).ceil() as u32;
                let height = ((measured.height + 20.0) * scale).ceil() as u32;
                let mut image = ::image::RgbaImage::from_pixel(
                    width,
                    height,
                    ::image::Rgba([255, 255, 255, 255]),
                );
                let paint_begin = std::time::Instant::now();
                for glyph in &measured.glyphs {
                    let face = &sample_faces[glyph.face];
                    let outline = face
                        .outline(glyph.glyph, &glyph.instance, BackendLimits::default())
                        .unwrap();
                    let raster = face
                        .rasterize(&outline, BackendLimits::default(), false)
                        .unwrap();
                    let Some(bounds) = raster.bounds else {
                        continue;
                    };
                    let left = ((glyph.x + 10.0) * scale + bounds.left).round() as i32;
                    let top = ((glyph.y + 10.0) * scale + bounds.top).round() as i32;
                    for y in 0..raster.height as usize {
                        for x in 0..raster.width as usize {
                            let target_x = left + x as i32;
                            let target_y = top + y as i32;
                            if target_x >= 0
                                && target_y >= 0
                                && target_x < width as i32
                                && target_y < height as i32
                            {
                                let alpha = raster.alpha[y * raster.width as usize + x] as u16;
                                let pixel = image.get_pixel_mut(target_x as u32, target_y as u32);
                                for c in 0..3 {
                                    pixel[c] =
                                        ((pixel[c] as u16 * (255 - alpha) + 127) / 255) as u8;
                                }
                            }
                        }
                    }
                }
                let paint_us = paint_begin.elapsed().as_micros();
                let filename = format!(
                    "{name}-{}-{scale}x.png",
                    if platform { "platform" } else { "bundled" }
                );
                image.save(output.join(&filename)).unwrap();
                let glyphs: Vec<_>=measured.glyphs.iter().map(|g| serde_json::json!({"source":g.source.to_string(),"face_index":g.collection_index,"glyph":g.glyph,"script":g.script.code(),"language":g.script.language_code(),"direction":"ltr","features":"OpenType defaults (kern/liga/mark)","variation":[],"hint":"Normal/preserve_linear/symmetric_false","missing":g.missing,"cluster":[g.cluster.start,g.cluster.end],"origin":[g.x,g.y],"advance":g.advance,"ink":g.ink.map(|b|[b.left,b.top,b.right,b.bottom]),"paint":g.paint.map(|b|[b.left,b.top,b.right,b.bottom])})).collect();
                let lines: Vec<_>=measured.geometry.lines.iter().map(|line|serde_json::json!({"baseline":line.baseline,"width":line.advance_width,"boundaries":line.boundaries.iter().map(|b|[b.byte as f32,b.x]).collect::<Vec<_>>()})).collect();
                report.push(serde_json::json!({"file":filename,"input":input,"platform":platform,"font_size":24.0,"dpr":scale,"measure_us":measure_us,"paint_us":paint_us,"shape_calls":measured.shape_calls,"heap_bytes":measured.heap_bytes(),"glyphs":glyphs,"lines":lines,"faces":sample_faces.iter().map(|f|serde_json::json!({"source":f.source_key().to_string(),"face_index":f.collection_index(),"stats":format!("{:?}",f.stats()),"manifest":f.source_manifest().unwrap()})).collect::<Vec<_>>()}));
            }
        }
    }
    let reference_faces = faces(false);
    let reference_text = "AV office ffi a\u{301}";
    let key = InstanceKey::new(24.0, &[], true).unwrap();
    let reference = reference_faces[0]
        .shape(
            reference_text,
            0,
            &key,
            RunScript::Latin,
            BackendLimits::default(),
        )
        .unwrap();
    let mut pen = 0.0;
    let raw_glyphs:Vec<_>=reference.glyphs.iter().map(|glyph| {
        let value=serde_json::json!({"glyph":glyph.glyph,"cluster":[glyph.cluster.start,glyph.cluster.end],
            "x_advance_px":glyph.advance,"x_offset_px":glyph.x-pen,"y_offset_px_y_up":-glyph.y});
        pen+=glyph.advance;value
    }).collect();
    std::fs::write(output.join("inter-regular-ltr-raw-shape.json"),serde_json::to_vec_pretty(&serde_json::json!({
        "text":reference_text,"font":reference_faces[0].source_manifest().unwrap(),"physical_ppem":24.0,
        "direction":"ltr","script":"Latn","language":"en","features":"OpenType defaults (kern/liga/mark)",
        "normalized_variation":[],"hint_target":"Normal/preserve_linear/symmetric_false","glyphs":raw_glyphs})).unwrap()).unwrap();
    std::fs::write(
        output.join("candidate-probe.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    println!("F1 candidate artifacts: {}", output.display());
}

#[path = "candidate_probe.rs"]
mod cold_probe;
