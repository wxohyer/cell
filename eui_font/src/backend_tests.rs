#[cfg(test)]
mod hint_compatibility_tests {
    use super::super::*;
    use crate::data::{FaceBytes, FaceData};
    use skrifa::raw::tables::glyf::Glyph;

    const INTER: &[u8] = include_bytes!("../../cell_content/runtime/fonts/inter/Inter-Regular.ttf");

    fn inter() -> BackendFace {
        BackendFace::new(FaceData::new(FaceBytes::Static(INTER), 0).unwrap())
    }

    fn glyph(face: &BackendFace, text: &str, instance: &InstanceKey) -> u32 {
        let run = face
            .shape(
                text,
                0,
                instance,
                RunScript::Latin,
                BackendLimits::default(),
            )
            .unwrap();
        assert_eq!(run.glyphs.len(), 1);
        run.glyphs[0].glyph
    }

    #[test]
    fn inter_cvt_compatibility_is_glyph_local_and_does_not_pollute_hint_instance() {
        let face = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&face, "A", &instance);
        let arrow = glyph(&face, "↺", &instance);
        assert_eq!(arrow, 1882); // 固定 Inter 与独立 FreeType 对照。
        let before = face
            .outline(a, &instance, BackendLimits::default())
            .unwrap();
        let before_r8 = face
            .rasterize(&before, BackendLimits::default(), false)
            .unwrap();
        let retry_before = face.stats().hint_compatibility_retries;
        let compatible = face
            .outline(arrow, &instance, BackendLimits::default())
            .unwrap();
        assert_eq!(face.stats().hint_compatibility_retries, retry_before + 1);
        let compatible_r8 = face
            .rasterize(&compatible, BackendLimits::default(), false)
            .unwrap();
        assert!(compatible.ink.is_some() && compatible.paint.is_some());
        assert!(compatible_r8.width > 0 && compatible_r8.height > 0);
        assert!(compatible_r8.alpha.iter().any(|value| *value > 0));
        let unhinted = face
            .outline(
                arrow,
                &InstanceKey::new(26.0, &[], false).unwrap(),
                BackendLimits::default(),
            )
            .unwrap();
        let unhinted_r8 = face
            .rasterize(&unhinted, BackendLimits::default(), false)
            .unwrap();
        assert_eq!(compatible.ink, unhinted.ink);
        assert_eq!(compatible.paint, unhinted.paint);
        assert_eq!(compatible_r8.alpha, unhinted_r8.alpha);
        let after = face
            .outline(a, &instance, BackendLimits::default())
            .unwrap();
        let after_r8 = face
            .rasterize(&after, BackendLimits::default(), false)
            .unwrap();
        assert_eq!(before.ink, after.ink);
        assert_eq!(before.paint, after.paint);
        assert_eq!(before_r8.alpha, after_r8.alpha);
        assert_eq!(face.stats().hint_compatibility_retries, retry_before + 1);

        // 独立测试运行器可请求单独 QA 图片；
        // 普通测试不写文件，也不增加生产选择器。
        if let Some(directory) = std::env::var_os("CELL_FONT_COMPAT_OUTPUT_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            for (name, raster) in [
                ("inter-arrow26-compat.png", &compatible_r8),
                ("inter-arrow26-unhinted.png", &unhinted_r8),
            ] {
                image::GrayImage::from_raw(
                    raster.width as u32,
                    raster.height as u32,
                    raster.alpha.clone(),
                )
                .unwrap()
                .save(directory.join(name))
                .unwrap();
            }
        }
    }

    #[test]
    fn inter_other_sizes_and_a_keep_native_hinting_without_retry() {
        for ppem in [13.0, 18.0, 24.0, 26.0, 28.0] {
            let face = inter();
            let instance = InstanceKey::new(ppem, &[], true).unwrap();
            for text in if ppem == 26.0 {
                &["A"][..]
            } else {
                &["A", "↺"][..]
            } {
                let outline = face
                    .outline(
                        glyph(&face, text, &instance),
                        &instance,
                        BackendLimits::default(),
                    )
                    .unwrap();
                assert!(outline.ink.is_some());
                assert_eq!(
                    face.stats().hint_compatibility_retries,
                    0,
                    "{text} at {ppem}"
                );
            }
        }
    }

    #[test]
    fn inter_compatibility_measure_and_paint_share_bounds_and_keep_budgets() {
        let face = inter();
        let measured = crate::layout::measure(
            "↺",
            std::slice::from_ref(&face),
            crate::layout::LayoutOptions {
                font_size: 26.0,
                ..Default::default()
            },
            &[],
            BackendLimits::default(),
        )
        .unwrap();
        assert_eq!(face.stats().rasterizations, 0);
        let item = &measured.glyphs[0];
        assert_eq!(item.glyph, 1882);
        let outlined = face
            .outline(item.glyph, &item.instance, BackendLimits::default())
            .unwrap();
        let raster = face
            .rasterize(&outlined, BackendLimits::default(), false)
            .unwrap();
        assert_eq!(
            item.ink,
            outlined.ink.map(|bounds| bounds.translated(item.x, item.y))
        );
        assert_eq!(
            item.paint,
            outlined
                .paint
                .map(|bounds| bounds.translated(item.x, item.y))
        );
        assert_eq!(raster.bounds, outlined.paint);
        let run = face
            .shape(
                "↺",
                0,
                &item.instance,
                RunScript::Latin,
                BackendLimits::default(),
            )
            .unwrap();
        assert_eq!(item.advance, run.glyphs[0].advance);
        for limits in [
            BackendLimits {
                path_elements: 0,
                ..Default::default()
            },
            BackendLimits {
                draw_scratch_bytes: 0,
                ..Default::default()
            },
        ] {
            assert!(matches!(
                face.outline(item.glyph, &item.instance, limits),
                Err(BackendError::Budget(_))
            ));
        }
        assert!(matches!(
            face.rasterize(
                &outlined,
                BackendLimits {
                    raster_bytes: 0,
                    ..Default::default()
                },
                false
            ),
            Err(BackendError::Budget(_))
        ));
        assert!(matches!(
            face.outline(
                item.glyph,
                &item.instance,
                BackendLimits {
                    source_bytes: 1,
                    ..Default::default()
                }
            ),
            Err(BackendError::Budget(_))
        ));
    }

    #[test]
    fn monospace_loopcall_retry_is_local_to_the_bundled_face_and_failed_glyph() {
        const MONO: &[u8] =
            include_bytes!("../../cell_content/runtime/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf");
        let manager = crate::FontManager::new();
        let mono_id = manager
            .resolve_font(&crate::FontRequest::role(crate::FontRole::Monospace))
            .font
            .expect("external monospace fallback registered");
        let bundled = BackendFace::new(manager.candidate_source(mono_id).unwrap());
        let external =
            BackendFace::new(FaceData::new(FaceBytes::Application(MONO.into()), 0).unwrap());
        let limits = BackendLimits::default();
        let instance = InstanceKey::new(11.0, &[], true).unwrap();
        let unhinted = InstanceKey::new(11.0, &[], false).unwrap();
        let a = glyph(&bundled, "A", &instance);
        let before = bundled.outline(a, &instance, limits).unwrap();
        for text in ["→", "≠"] {
            let id = glyph(&bundled, text, &instance);
            assert!(matches!(
                external.outline(id, &instance, limits),
                Err(BackendError::Budget("glyph hint execution"))
            ));
            let expected = bundled.outline(id, &unhinted, limits).unwrap();
            let actual = bundled.outline(id, &instance, limits).unwrap();
            assert_eq!(actual.ink, expected.ink);
            assert_eq!(actual.paint, expected.paint);
            assert_eq!(
                bundled.rasterize(&actual, limits, false).unwrap().alpha,
                bundled.rasterize(&expected, limits, false).unwrap().alpha,
            );
        }
        let after = bundled.outline(a, &instance, limits).unwrap();
        assert_eq!(
            bundled.rasterize(&before, limits, false).unwrap().alpha,
            bundled.rasterize(&after, limits, false).unwrap().alpha,
        );
        assert_eq!(bundled.stats().hint_compatibility_retries, 2);
        assert_eq!(external.stats().hint_compatibility_retries, 0);
    }

    // 保留真实 Inter 表/元数据，仅替换有界测试字形记录。
    // 将 loca 重建为长偏移，不增加运行时解析。
    fn with_records(replacements: &[(u32, Vec<u8>)]) -> BackendFace {
        fn directory(tag: &[u8; 4]) -> usize {
            let count = u16::from_be_bytes(INTER[4..6].try_into().unwrap()) as usize;
            (0..count)
                .map(|i| 12 + i * 16)
                .find(|at| &INTER[*at..*at + 4] == tag)
                .unwrap()
        }
        fn append_table(font: &mut Vec<u8>, directory: usize, table: &[u8]) {
            while font.len() % 4 != 0 {
                font.push(0);
            }
            let offset = font.len() as u32;
            font.extend_from_slice(table);
            font[directory + 8..directory + 12].copy_from_slice(&offset.to_be_bytes());
            font[directory + 12..directory + 16]
                .copy_from_slice(&(table.len() as u32).to_be_bytes());
        }
        let font = FontRef::from_index(INTER, 0).unwrap();
        let loca = font.loca(None).unwrap();
        let glyf = font.glyf().unwrap();
        let mut rebuilt_glyf = Vec::new();
        let mut rebuilt_loca = Vec::new();
        for glyph in 0..font.maxp().unwrap().num_glyphs() as u32 {
            rebuilt_loca.extend_from_slice(&(rebuilt_glyf.len() as u32).to_be_bytes());
            if let Some((_, replacement)) = replacements.iter().find(|(id, _)| *id == glyph) {
                rebuilt_glyf.extend_from_slice(replacement);
            } else {
                let start = loca.get_raw(glyph as usize).unwrap() as usize;
                let end = loca.get_raw(glyph as usize + 1).unwrap() as usize;
                rebuilt_glyf.extend_from_slice(&glyf.offset_data().as_bytes()[start..end]);
            }
        }
        rebuilt_loca.extend_from_slice(&(rebuilt_glyf.len() as u32).to_be_bytes());
        let mut data = INTER.to_vec();
        append_table(&mut data, directory(b"glyf"), &rebuilt_glyf);
        append_table(&mut data, directory(b"loca"), &rebuilt_loca);
        let head = directory(b"head");
        let offset = u32::from_be_bytes(data[head + 8..head + 12].try_into().unwrap()) as usize;
        data[offset + 50..offset + 52].copy_from_slice(&1i16.to_be_bytes());
        let face = BackendFace::new(FaceData::new(FaceBytes::Application(data.into()), 0).unwrap());
        face.validate(BackendLimits::default()).unwrap();
        face
    }

    fn composite(children: &[(u32, u16)], instructions: Option<&[u8]>) -> Vec<u8> {
        let mut data = vec![0; 10];
        data[..2].copy_from_slice(&(-1i16).to_be_bytes());
        for (i, (child, additional_flags)) in children.iter().enumerate() {
            let flags: u16 = 3 | additional_flags | if i + 1 < children.len() { 32 } else { 0 };
            data.extend_from_slice(&flags.to_be_bytes());
            data.extend_from_slice(&(*child as u16).to_be_bytes());
            data.extend_from_slice(&[0; 4]);
        }
        if let Some(instructions) = instructions {
            data.extend_from_slice(&(instructions.len() as u16).to_be_bytes());
            data.extend_from_slice(instructions);
        }
        data
    }

    #[test]
    fn reader_header_only_zero_contour_is_valid_but_positive_truncation_is_rejected() {
        use skrifa::raw::{FontData, FontRead, tables::glyf::SimpleGlyph};
        assert!(SimpleGlyph::read(FontData::new(&[0; 9])).is_err());
        let zero = [0; 10];
        let simple = SimpleGlyph::read(FontData::new(&zero)).unwrap();
        assert_eq!(simple.number_of_contours(), 0);
        assert_eq!(simple.num_points(), 0);
        assert_eq!(simple.instruction_length(), 0);
        assert!(simple.instructions().is_empty());
        let mut positive = zero.to_vec();
        positive[..2].copy_from_slice(&1i16.to_be_bytes());
        assert_eq!(
            SimpleGlyph::read(FontData::new(&positive))
                .unwrap()
                .number_of_contours(),
            1
        );
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&inter(), "A", &instance);
        let face = with_records(&[(a, positive)]);
        assert!(matches!(
            face.outline(a, &instance, BackendLimits::default()),
            Err(BackendError::Invalid("glyf contour or instruction range"))
        ));
        assert_eq!(face.stats().hint_compatibility_retries, 0);
        assert_eq!(face.stats().rasterizations, 0);
    }

    #[test]
    fn glyf_structure_keeps_legal_spaces_and_zero_contour_records() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let space = glyph(&clean, " ", &instance);
        assert!(
            clean
                .outline(space, &instance, BackendLimits::default())
                .unwrap()
                .paint
                .is_none()
        );
        let a = glyph(&clean, "A", &instance);
        for record in [
            vec![0; 10],
            vec![0; 12],
            [vec![0; 10], vec![0, 1, 0]].concat(),
        ] {
            let face = with_records(&[(a, record)]);
            let outline = face
                .outline(a, &instance, BackendLimits::default())
                .unwrap();
            assert!(outline.ink.is_none() && outline.paint.is_none());
            let raster = face
                .rasterize(&outline, BackendLimits::default(), false)
                .unwrap();
            assert!(raster.alpha.is_empty());
            assert_eq!(face.stats().hint_compatibility_retries, 0);
        }
    }

    fn zero_contour_padding_case(bytes: usize, child: bool) {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        let mut replacements = vec![(a, vec![0; bytes])];
        if child {
            replacements.push((b, composite(&[(a, 0)], None)));
        }
        let face = with_records(&replacements);
        for hint in [false, true] {
            let instance = InstanceKey::new(26.0, &[], hint).unwrap();
            let outline = face
                .outline(
                    if child { b } else { a },
                    &instance,
                    BackendLimits::default(),
                )
                .unwrap();
            assert!(outline.ink.is_none() && outline.paint.is_none());
            let raster = face
                .rasterize(&outline, BackendLimits::default(), false)
                .unwrap();
            assert!(raster.alpha.is_empty());
        }
        assert_eq!(face.stats().hint_compatibility_retries, 0);
    }
    #[test]
    fn zero_contour_padding14_root_is_legal() {
        zero_contour_padding_case(14, false);
    }
    #[test]
    fn zero_contour_padding16_root_is_legal() {
        zero_contour_padding_case(16, false);
    }
    #[test]
    fn zero_contour_padding14_composite_child_is_legal() {
        zero_contour_padding_case(14, true);
    }
    #[test]
    fn zero_contour_padding16_composite_child_is_legal() {
        zero_contour_padding_case(16, true);
    }

    #[test]
    fn zero_contour_padding_reader_fast_and_iterator_keep_empty_buffer_contract() {
        use skrifa::raw::{
            FontData, FontRead, ReadError,
            tables::glyf::{PointFlags, SimpleGlyph},
            types::Point,
        };
        for record in [
            vec![0; 14],
            vec![0; 16],
            [vec![0; 10], vec![0, 1, 0, 0]].concat(),
        ] {
            let simple = SimpleGlyph::read(FontData::new(&record)).unwrap();
            assert_eq!(simple.num_points(), 0);
            assert_eq!(simple.points().count(), 0);
            simple.read_points_fast::<i32>(&mut [], &mut []).unwrap();
            let mut point = [Point::<i32>::default()];
            let mut flag = [PointFlags::default()];
            assert!(matches!(
                simple.read_points_fast::<i32>(&mut point, &mut []),
                Err(ReadError::InvalidArrayLen)
            ));
            assert!(matches!(
                simple.read_points_fast::<i32>(&mut [], &mut flag),
                Err(ReadError::InvalidArrayLen)
            ));
            assert!(matches!(
                simple.read_points_fast::<i32>(&mut point, &mut flag),
                Err(ReadError::InvalidArrayLen)
            ));
        }
    }
    fn zero_contour_phantom_instruction_padding_case(child: bool) {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        // 头部 10 + instructionLength 2 + SVTCA[y] 1 + short-loca 偶数字节填充 1。
        // 这不表示每个字形都必须四字节对齐。
        let record = [vec![0; 10], vec![0, 1, 0, 0]].concat();
        let mut replacements = vec![(a, record)];
        if child {
            replacements.push((b, composite(&[(a, 0)], None)));
        }
        let face = with_records(&replacements);
        for hint in [false, true] {
            let instance = InstanceKey::new(26.0, &[], hint).unwrap();
            let outline = face
                .outline(
                    if child { b } else { a },
                    &instance,
                    BackendLimits::default(),
                )
                .unwrap();
            assert!(outline.ink.is_none() && outline.paint.is_none());
        }
        assert_eq!(face.stats().hint_compatibility_retries, 0);
    }
    #[test]
    fn zero_contour_padding_phantom_instruction_root_is_legal() {
        zero_contour_phantom_instruction_padding_case(false);
    }
    #[test]
    fn zero_contour_padding_phantom_instruction_composite_child_is_legal() {
        zero_contour_phantom_instruction_padding_case(true);
    }

    #[test]
    fn glyf_composite_bad_child_is_rejected_and_empty_child_is_legal() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        let raw = FontRef::from_index(INTER, 0).unwrap();
        let record = raw
            .loca(None)
            .unwrap()
            .get_glyf(GlyphId::new(a), &raw.glyf().unwrap())
            .unwrap()
            .unwrap();
        let mut broken = record.offset_data().as_bytes().to_vec();
        broken[..2].copy_from_slice(&i16::MAX.to_be_bytes());
        let face = with_records(&[(a, broken), (b, composite(&[(a, 0)], None))]);
        assert!(matches!(
            face.outline(b, &instance, BackendLimits::default()),
            Err(BackendError::Invalid(_))
        ));
        assert_eq!(face.stats().hint_compatibility_retries, 0);
        assert_eq!(face.stats().rasterizations, 0);
        for size in [10, 12] {
            let face = with_records(&[
                (a, vec![0; size]),
                (b, composite(&[(a, 0x100), (a, 0)], Some(&[]))),
            ]);
            assert!(
                face.outline(b, &instance, BackendLimits::default())
                    .unwrap()
                    .paint
                    .is_none()
            );
        }
    }

    #[test]
    fn glyf_cycles_depth_visits_and_repeated_point_work_are_bounded() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], false).unwrap();
        let a = glyph(&clean, "A", &instance);
        let b = glyph(&clean, "B", &instance);
        let cyclic = with_records(&[(b, composite(&[(b, 0)], None))]);
        assert!(matches!(
            cyclic.outline(b, &instance, BackendLimits::default()),
            Err(BackendError::Invalid("glyf component identity or cycle"))
        ));
        let face = with_records(&[(b, composite(&[(a, 0)], None))]);
        assert!(matches!(
            face.outline(
                b,
                &instance,
                BackendLimits {
                    glyphs: 1,
                    ..Default::default()
                }
            ),
            Err(BackendError::Budget("glyf component visits"))
        ));
        let mut records: Vec<_> = (0..33)
            .map(|gid| (gid, composite(&[(gid + 1, 0)], None)))
            .collect();
        records.push((33, vec![0; 12]));
        let deep = with_records(&records);
        assert!(matches!(
            deep.outline(0, &instance, BackendLimits::default()),
            Err(BackendError::Budget("glyf component depth"))
        ));
        let mut boundary: Vec<_> = (0..32)
            .map(|gid| (gid, composite(&[(gid + 1, 0)], None)))
            .collect();
        boundary.push((32, vec![0; 10]));
        assert!(
            with_records(&boundary)
                .outline(0, &instance, BackendLimits::default())
                .unwrap()
                .paint
                .is_none()
        );
        let mut branching: Vec<_> = (0..12)
            .map(|gid| (gid, composite(&[(gid + 1, 0), (gid + 1, 0)], None)))
            .collect();
        branching.push((12, vec![0; 10]));
        assert!(matches!(
            with_records(&branching).outline(0, &instance, BackendLimits::default()),
            Err(BackendError::Budget("glyf component visits"))
        ));
        let raw = FontRef::from_index(INTER, 0).unwrap();
        let Glyph::Simple(simple) = raw
            .loca(None)
            .unwrap()
            .get_glyf(GlyphId::new(a), &raw.glyf().unwrap())
            .unwrap()
            .unwrap()
        else {
            panic!("expected frozen simple A")
        };
        let points = simple.num_points();
        let mut maximum_endpoint = simple.offset_data().as_bytes().to_vec();
        let last = simple.end_pts_of_contours_byte_range().end - 2;
        maximum_endpoint[last..last + 2].copy_from_slice(&u16::MAX.to_be_bytes());
        assert!(matches!(
            with_records(&[(a, maximum_endpoint)]).outline(a, &instance, BackendLimits::default()),
            Err(BackendError::Budget("glyf points"))
        ));
        let repeated = with_records(&[(b, composite(&[(a, 0), (a, 0)], None))]);
        assert!(matches!(
            repeated.outline(
                b,
                &instance,
                BackendLimits {
                    path_elements: points,
                    ..Default::default()
                }
            ),
            Err(BackendError::Budget("glyf points"))
        ));
        assert_eq!(repeated.stats().hint_compatibility_retries, 0);
    }

    #[test]
    fn glyf_truncated_points_and_instructions_do_not_become_blank_success() {
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&clean, "A", &instance);
        let raw = FontRef::from_index(INTER, 0).unwrap();
        let Glyph::Simple(simple) = raw
            .loca(None)
            .unwrap()
            .get_glyf(GlyphId::new(a), &raw.glyf().unwrap())
            .unwrap()
            .unwrap()
        else {
            panic!("expected frozen simple A")
        };
        let data = simple.offset_data().as_bytes();
        let mut bad_instruction = data.to_vec();
        let at = simple.instruction_length_byte_range().start;
        bad_instruction[at..at + 2].copy_from_slice(&u16::MAX.to_be_bytes());
        let bad_points = data[..simple.glyph_data_byte_range().start].to_vec();
        for replacement in [bad_instruction, bad_points, vec![0; 8]] {
            let face = with_records(&[(a, replacement)]);
            assert!(matches!(
                face.outline(a, &instance, BackendLimits::default()),
                Err(BackendError::Invalid(_))
            ));
            assert_eq!(face.stats().hint_compatibility_retries, 0);
            assert_eq!(face.stats().rasterizations, 0);
        }
    }

    #[test]
    fn damaged_glyf_contour_data_is_not_a_hint_compatibility_success() {
        fn u16_at(bytes: &[u8], at: usize) -> u16 {
            u16::from_be_bytes(bytes[at..at + 2].try_into().unwrap())
        }
        fn u32_at(bytes: &[u8], at: usize) -> u32 {
            u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
        }
        fn table(bytes: &[u8], tag: &[u8; 4]) -> usize {
            (0..u16_at(bytes, 4) as usize)
                .map(|i| 12 + i * 16)
                .find_map(|at| (&bytes[at..at + 4] == tag).then(|| u32_at(bytes, at + 8) as usize))
                .unwrap()
        }
        let clean = inter();
        let instance = InstanceKey::new(26.0, &[], true).unwrap();
        let a = glyph(&clean, "A", &instance) as usize;
        let mut damaged = INTER.to_vec();
        let loca = table(&damaged, b"loca");
        let glyf = table(&damaged, b"glyf");
        let head = table(&damaged, b"head");
        let offset = if u16_at(&damaged, head + 50) == 0 {
            u16_at(&damaged, loca + a * 2) as usize * 2
        } else {
            u32_at(&damaged, loca + a * 4) as usize
        };
        // 保留全部合法注册元数据，但让该字形宣称的轮廓端点数超出其有界 glyf 记录。
        damaged[glyf + offset..glyf + offset + 2].copy_from_slice(&i16::MAX.to_be_bytes());
        let face =
            BackendFace::new(FaceData::new(FaceBytes::Application(damaged.into()), 0).unwrap());
        face.validate(BackendLimits::default()).unwrap();
        let result = face.outline(a as u32, &instance, BackendLimits::default());
        eprintln!(
            "DAMAGED_GLYF_DIAGNOSTIC glyph={a} head={head} loca={loca} glyf={glyf} glyph_offset={offset} original_contours={} mutated_contours={} result={:?} retries={} rasters={}",
            u16_at(INTER, glyf + offset),
            i16::MAX,
            result.as_ref().map(|outline| (outline.ink, outline.paint)),
            face.stats().hint_compatibility_retries,
            face.stats().rasterizations,
        );
        assert!(matches!(result, Err(BackendError::Invalid(_))));
        assert_eq!(face.stats().hint_compatibility_retries, 0);
        assert_eq!(face.stats().rasterizations, 0);
    }
}

#[cfg(test)]
mod f3_batch_tests {
    use super::super::*;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TargetError {
        Backend(BackendError),
        Admission,
        Commit,
    }
    struct Target {
        admitted: Vec<usize>,
        committed: Vec<usize>,
        reject_admission: Option<usize>,
        reject_commit: Option<usize>,
        expected: Vec<(u16, u16, Vec<u8>)>,
        allocator: usize,
        rollbacks: usize,
        finishes: usize,
        mutate_file_after: Option<(usize, std::path::PathBuf)>,
    }
    impl RasterBatchTarget for Target {
        type Admission = usize;
        type Checkpoint = (usize, usize);
        type Error = TargetError;
        fn backend_error(error: BackendError) -> Self::Error {
            TargetError::Backend(error)
        }
        fn begin(
            &mut self,
            requests: &[RasterBatchRequest<'_>],
        ) -> std::result::Result<Self::Checkpoint, Self::Error> {
            self.committed
                .try_reserve(requests.len())
                .map_err(|_| TargetError::Backend(BackendError::Allocation))?;
            self.admitted
                .try_reserve(requests.len())
                .map_err(|_| TargetError::Backend(BackendError::Allocation))?;
            Ok((self.committed.len(), self.allocator))
        }
        fn admit(
            &mut self,
            request: &RasterBatchRequest<'_>,
            _paint: Option<Bounds>,
        ) -> std::result::Result<Self::Admission, Self::Error> {
            self.admitted.push(request.token);
            if self.reject_admission == Some(request.token) {
                return Err(TargetError::Admission);
            }
            Ok(request.token)
        }
        fn commit(
            &mut self,
            request: &RasterBatchRequest<'_>,
            admission: usize,
            bitmap: RasterGlyph,
        ) -> std::result::Result<(), Self::Error> {
            assert_eq!(admission, request.token);
            if let Some((width, height, alpha)) = self.expected.get(request.token) {
                assert_eq!((bitmap.width, bitmap.height), (*width, *height));
                assert_eq!(&bitmap.alpha, alpha);
            }
            self.committed.push(request.token);
            self.allocator += 1;
            // 即使可失败提交已修改临时状态，也验证回滚。
            if self.reject_commit == Some(request.token) {
                return Err(TargetError::Commit);
            }
            if self
                .mutate_file_after
                .as_ref()
                .is_some_and(|(token, _)| *token == request.token)
            {
                use std::io::Write;
                let (_, path) = self.mutate_file_after.take().unwrap();
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(path)
                    .and_then(|mut file| file.write_all(&[0]))
                    .map_err(|_| TargetError::Commit)?;
            }
            Ok(())
        }
        fn finish(&mut self, _checkpoint: Self::Checkpoint) {
            self.finishes += 1;
        }
        fn rollback(&mut self, checkpoint: Self::Checkpoint, _requests: &[RasterBatchRequest<'_>]) {
            self.committed.truncate(checkpoint.0);
            self.allocator = checkpoint.1;
            self.rollbacks += 1;
        }
    }
    fn face_and_glyphs() -> (BackendFace, InstanceKey, Vec<u32>) {
        let source = FaceData::new(
            FaceBytes::Static(crate::manager::test_font_bytes()),
            0,
        )
        .unwrap();
        let face = BackendFace::new(source);
        let key = InstanceKey::new(24.0, &[], true).unwrap();
        let glyphs = face
            .shape("AB", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap()
            .glyphs
            .into_iter()
            .map(|g| g.glyph)
            .collect();
        (face, key, glyphs)
    }
    fn target() -> Target {
        Target {
            admitted: Vec::new(),
            committed: Vec::new(),
            reject_admission: None,
            reject_commit: None,
            expected: Vec::new(),
            allocator: 0,
            rollbacks: 0,
            finishes: 0,
            mutate_file_after: None,
        }
    }

    #[test]
    fn batch_uses_one_source_scope_and_the_identical_single_glyph_rasterizer() {
        let (face, key, glyphs) = face_and_glyphs();
        let mut target = target();
        let validation_before = face.stats();
        for glyph in &glyphs {
            let outline = face
                .outline(*glyph, &key, BackendLimits::default())
                .unwrap();
            let bitmap = face
                .rasterize(&outline, BackendLimits::default(), true)
                .unwrap();
            target
                .expected
                .push((bitmap.width, bitmap.height, bitmap.alpha));
        }
        let individual_work = face.stats();
        let individual_visits =
            individual_work.glyf_validation_visits - validation_before.glyf_validation_visits;
        let individual_points =
            individual_work.glyf_validation_points - validation_before.glyf_validation_points;
        assert!(individual_visits > 0 && individual_points > 0);
        let requests: Vec<_> = glyphs
            .iter()
            .enumerate()
            .map(|(token, glyph)| RasterBatchRequest {
                token,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: *glyph,
                instance: &key,
            })
            .collect();
        let before = face.stats();
        face.rasterize_batch(&requests, BackendLimits::default(), true, &mut target)
            .unwrap();
        let after = face.stats();
        assert_eq!(after.source_accesses - before.source_accesses, 1);
        assert_eq!(after.rasterizations - before.rasterizations, 2);
        assert_eq!(
            after.glyf_validation_visits - before.glyf_validation_visits,
            individual_visits
        );
        assert_eq!(
            after.glyf_validation_points - before.glyf_validation_points,
            individual_points
        );
        assert_eq!(after.raster_batches - before.raster_batches, 1);
        assert_eq!(target.admitted, vec![0, 1]);
        assert_eq!(target.committed, vec![0, 1]);
        assert_eq!(target.finishes, 1);
        assert_eq!(target.rollbacks, 0);
    }

    #[test]
    fn admission_and_commit_errors_stop_without_rendering_ahead_or_changing_error_domain() {
        let (face, key, glyphs) = face_and_glyphs();
        let requests = [
            RasterBatchRequest {
                token: 0,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[0],
                instance: &key,
            },
            RasterBatchRequest {
                token: 1,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[1],
                instance: &key,
            },
        ];
        let mut reject_first = target();
        reject_first.reject_admission = Some(0);
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(&requests, BackendLimits::default(), true, &mut reject_first),
            Err(TargetError::Admission)
        );
        assert_eq!(face.stats().rasterizations, before.rasterizations);
        assert!(reject_first.committed.is_empty());
        assert_eq!(reject_first.admitted, vec![0]);

        let mut reject_second = target();
        reject_second.reject_admission = Some(1);
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(
                &requests,
                BackendLimits::default(),
                true,
                &mut reject_second
            ),
            Err(TargetError::Admission)
        );
        assert_eq!(face.stats().rasterizations - before.rasterizations, 1);
        assert!(reject_second.committed.is_empty());
        assert_eq!(reject_second.allocator, 0);
        assert_eq!(reject_second.rollbacks, 1);

        let mut commit_failure = target();
        commit_failure.reject_commit = Some(0);
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(
                &requests,
                BackendLimits::default(),
                true,
                &mut commit_failure
            ),
            Err(TargetError::Commit)
        );
        assert_eq!(face.stats().rasterizations - before.rasterizations, 1);
        assert_eq!(commit_failure.admitted, vec![0]);
        assert!(commit_failure.committed.is_empty());
        assert_eq!(commit_failure.allocator, 0);
        assert_eq!(commit_failure.rollbacks, 1);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    #[ignore = "real post-callback file-stamp failure; EUI_F3_MUTABLE_FONT_DIR must be a new artifact directory"]
    fn post_callback_source_stamp_failure_rolls_back_all_new_keys_and_allocator() {
        let root = std::path::PathBuf::from(
            std::env::var_os("EUI_F3_MUTABLE_FONT_DIR")
                .expect("a new absolute artifact directory is required"),
        );
        assert!(root.is_absolute());
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::fs::create_dir(&root).expect("mutable-font artifact directory must be new");
        let path = root.join("Mutable.ttf");
        std::fs::write(&path, crate::manager::test_font_bytes()).unwrap();
        let load_face = || {
            let mut database = fontdb::Database::new();
            database.load_font_file(&path).unwrap();
            let id = database.faces().next().unwrap().id;
            BackendFace::new(crate::data::system_data(Arc::new(database), id).unwrap())
        };
        let face = load_face();
        let key = InstanceKey::new(24.0, &[], true).unwrap();
        let shaped = face
            .shape("AB", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap();
        let requests: Vec<_> = shaped
            .glyphs
            .iter()
            .enumerate()
            .map(|(token, glyph)| RasterBatchRequest {
                token,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyph.glyph,
                instance: &key,
            })
            .collect();
        let mut target = target();
        target.committed.push(99);
        target.allocator = 41;
        // 最后提交后追加字节可安全改变预期文件长度，不使已映射前缀失效。
        // 只有外层回调后戳校验能发现该变化。
        target.mutate_file_after = Some((1, path.clone()));
        let before = face.stats();
        assert!(matches!(
            face.rasterize_batch(&requests, BackendLimits::default(), true, &mut target),
            Err(TargetError::Backend(BackendError::Source(
                FontLoadError::Invalid(_)
            )))
        ));
        assert_eq!(face.stats().rasterizations - before.rasterizations, 2);
        assert_eq!(target.committed, vec![99]);
        assert_eq!(target.allocator, 41);
        assert_eq!(target.rollbacks, 1);
        assert_eq!(target.finishes, 0);
        let fresh = load_face();
        assert_ne!(fresh.source_key(), face.source_key());
        let fresh_requests: Vec<_> = requests
            .iter()
            .map(|request| RasterBatchRequest {
                source: fresh.source_key(),
                collection_index: fresh.collection_index(),
                ..*request
            })
            .collect();
        fresh
            .rasterize_batch(&fresh_requests, BackendLimits::default(), true, &mut target)
            .unwrap();
        assert_eq!(target.committed, vec![99, 0, 1]);
        assert_eq!(target.allocator, 43);
        assert_eq!(target.finishes, 1);
    }

    #[test]
    fn source_scope_chunks_are_bounded_and_empty_work_has_no_source_access() {
        let (face, key, glyphs) = face_and_glyphs();
        let requests = [
            RasterBatchRequest {
                token: 0,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[0],
                instance: &key,
            },
            RasterBatchRequest {
                token: 1,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[1],
                instance: &key,
            },
        ];
        let mut target = target();
        let before = face.stats();
        let mut foreign = requests[0];
        foreign.source = uuid::Uuid::new_v4();
        assert_eq!(
            face.rasterize_batch(&[foreign], BackendLimits::default(), false, &mut target),
            Err(TargetError::Backend(BackendError::Invalid(
                "raster batch face identity"
            )))
        );
        assert_eq!(face.stats().source_accesses, before.source_accesses);
        face.rasterize_batch(&[], BackendLimits::default(), false, &mut target)
            .unwrap();
        assert_eq!(face.stats().source_accesses, before.source_accesses);
        face.rasterize_batch(
            &requests,
            BackendLimits {
                raster_batch_glyphs: 1,
                ..Default::default()
            },
            false,
            &mut target,
        )
        .unwrap();
        assert_eq!(face.stats().source_accesses - before.source_accesses, 2);
        assert_eq!(face.stats().raster_batches - before.raster_batches, 2);
    }

    #[test]
    fn batch_validation_overflow_and_a_late_bad_glyph_rollback_before_reuse() {
        let (face, key, glyphs) = face_and_glyphs();
        let requests = [
            RasterBatchRequest {
                token: 0,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[0],
                instance: &key,
            },
            RasterBatchRequest {
                token: 1,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyphs[1],
                instance: &key,
            },
        ];
        let mut target = target();
        let before = face.stats();
        assert_eq!(
            face.rasterize_batch(
                &requests,
                BackendLimits {
                    path_elements: usize::MAX,
                    ..Default::default()
                },
                true,
                &mut target
            ),
            Err(TargetError::Backend(BackendError::Budget(
                "glyf batch points multiplication"
            )))
        );
        assert_eq!(face.stats().rasterizations, before.rasterizations);
        assert_eq!(face.stats().outline_draws, before.outline_draws);
        assert!(target.admitted.is_empty());
        assert!(target.committed.is_empty());
        assert_eq!(target.allocator, 0);
        assert_eq!(target.rollbacks, 1);
        assert_eq!(target.finishes, 0);
        let mut malformed = requests;
        malformed[1].glyph = u32::MAX;
        assert_eq!(
            face.rasterize_batch(&malformed, BackendLimits::default(), true, &mut target),
            Err(TargetError::Backend(BackendError::Invalid("glyph id")))
        );
        assert_eq!(face.stats().rasterizations - before.rasterizations, 1);
        assert!(target.committed.is_empty());
        assert_eq!(target.allocator, 0);
    }

    #[test]
    fn batch_retains_typed_cvt_compatibility_without_skipping_structure_validation() {
        let source = FaceData::new(
            FaceBytes::Static(crate::manager::test_font_bytes()),
            0,
        )
        .unwrap();
        let face = BackendFace::new(source);
        let key = InstanceKey::new(26.0, &[], true).unwrap();
        let run = face
            .shape("↺A", 0, &key, RunScript::Latin, BackendLimits::default())
            .unwrap();
        let mut target = target();
        for glyph in &run.glyphs {
            let outline = face
                .outline(glyph.glyph, &key, BackendLimits::default())
                .unwrap();
            let bitmap = face
                .rasterize(&outline, BackendLimits::default(), true)
                .unwrap();
            target
                .expected
                .push((bitmap.width, bitmap.height, bitmap.alpha));
        }
        let before = face.stats();
        let requests: Vec<_> = run
            .glyphs
            .iter()
            .enumerate()
            .map(|(token, glyph)| RasterBatchRequest {
                token,
                source: face.source_key(),
                collection_index: face.collection_index(),
                glyph: glyph.glyph,
                instance: &key,
            })
            .collect();
        face.rasterize_batch(&requests, BackendLimits::default(), true, &mut target)
            .unwrap();
        assert_eq!(
            face.stats().hint_compatibility_retries - before.hint_compatibility_retries,
            1
        );
        assert!(face.stats().glyf_validation_visits > before.glyf_validation_visits);
        assert_eq!(target.committed, vec![0, 1]);
    }

    #[test]
    fn residency_distinguishes_known_slot_storage_from_opaque_heap_and_lifetime_counts() {
        let (face, key, glyphs) = face_and_glyphs();
        for ppem in [24.0, 32.0, 40.0] {
            face.outline(
                glyphs[0],
                &key.with_ppem(ppem).unwrap(),
                BackendLimits::default(),
            )
            .unwrap();
        }
        let resident = face.resident_stats();
        assert!(resident.shaper_ready);
        assert_eq!(resident.hint_instances, 2);
        assert!(resident.hint_slots_capacity >= resident.hint_instances);
        assert!(resident.hint_slots_payload_bytes > 0);
        assert_eq!(resident.opaque_heap_bytes, None);
        let lifetime = face.stats();
        face.trim();
        let retired = face.resident_stats();
        assert!(!retired.shaper_ready && !retired.styles_ready);
        assert_eq!(retired.hint_instances, 0);
        assert_eq!(retired.hint_slots_capacity, 0);
        assert_eq!(retired.opaque_heap_bytes, Some(0));
        assert_eq!(face.stats().hint_builds, lifetime.hint_builds);
    }
}

#[cfg(test)]
mod empty_coordinate_copy_tests {
    use super::super::*;
    #[test]
    fn proven_empty_instance_copy_preserves_raw_ppem_and_both_hint_values() {
        use std::hash::{Hash, Hasher};
        for ppem in [0.25_f32, 18.25, 31.5, 4096.0] {
            for hint in [false, true] {
                let original = InstanceKey::new(ppem, &[], hint).unwrap();
                let copied = original.clone_with_proven_empty_coordinates();
                assert_eq!(copied.ppem_bits, original.ppem_bits);
                assert_eq!(copied.hint, original.hint);
                assert!(copied.coords.is_empty());
                assert_eq!(copied.coords.capacity(), 0);
                assert_eq!(copied, original.clone());
                let hash = |key: &InstanceKey| {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    key.hash(&mut h);
                    h.finish()
                };
                assert_eq!(hash(&copied), hash(&original));
            }
        }
    }
}

#[cfg(test)]
mod coordinate_owner_tests {
    use super::super::*;
    use std::hash::{Hash, Hasher};

    fn hash(value: &impl Hash) -> u64 {
        let mut state = std::collections::hash_map::DefaultHasher::new();
        value.hash(&mut state);
        state.finish()
    }
    #[test]
    fn none_and_reserved_empty_keep_slice_identity_but_distinct_capacity_and_charge() {
        for hint in [false, true] {
            for ppem in [0.25, 18.25, 4096.0] {
                let empty = InstanceKey::new(ppem, &[], hint).unwrap();
                assert!(empty.coords.0.is_none()); // 此路径不存在 Arc。
                assert!(empty.clone().coords.0.is_none());
                assert!(empty.with_ppem(ppem).unwrap().coords.0.is_none());
                assert_eq!(empty.coordinates_bytes(), 0);
                assert_eq!(empty.coordinates_conservative_bytes(), Some(0));
                let reserved = InstanceKey::reserved_empty_coordinates_for_test(ppem, hint, 8);
                assert!(reserved.coords.0.is_some());
                assert!(reserved.coords.is_empty());
                assert!(reserved.coordinates_bytes() >= 16);
                assert_eq!(empty, reserved);
                assert_eq!(hash(&empty), hash(&reserved));
                assert_eq!(
                    hash(&reserved),
                    hash(&(reserved.ppem_bits, &[] as &[i16], hint))
                );
                let charged = reserved.coordinates_conservative_bytes().unwrap();
                assert!(charged > reserved.coordinates_bytes());
                // 有意保守保留：不同于旧 Vec::clone(empty)，
                // clone/with_ppem 保留实际预留的拥有者容量。
                for shared in [reserved.clone(), reserved.with_ppem(ppem).unwrap()] {
                    assert_eq!(shared, empty);
                    assert_eq!(shared.coordinates_bytes(), reserved.coordinates_bytes());
                    assert_eq!(shared.coordinates_conservative_bytes(), Some(charged));
                    assert!(Arc::ptr_eq(
                        shared.coords.0.as_ref().unwrap(),
                        reserved.coords.0.as_ref().unwrap()
                    ));
                }
            }
        }
    }
    #[test]
    fn shared_and_independent_values_hash_by_axis_content_and_release_after_last_strong() {
        for coords in [&[0, 0][..], &[8192, -4096][..], &[8192, -4095][..]] {
            let key = InstanceKey::new(18.25, coords, false).unwrap();
            let independent = InstanceKey::new(18.25, coords, false).unwrap();
            assert!(!Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                independent.coords.0.as_ref().unwrap()
            ));
            assert_eq!(key, independent);
            assert_eq!(hash(&key), hash(&independent));
            assert_eq!(hash(&key), hash(&(18.25f32.to_bits(), coords, false)));
            assert_ne!(key, InstanceKey::new(18.25, &[], false).unwrap());
            assert_ne!(key, InstanceKey::new(18.25, coords, true).unwrap());
            let shared = key.clone();
            let resized = key.with_ppem(31.5).unwrap();
            assert_eq!(resized.ppem_bits, 31.5f32.to_bits());
            assert_eq!(resized.hint, key.hint);
            assert_eq!(resized.coords.as_slice(), coords);
            assert!(Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                shared.coords.0.as_ref().unwrap()
            ));
            assert!(Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                resized.coords.0.as_ref().unwrap()
            ));
            let observer = Arc::downgrade(key.coords.0.as_ref().unwrap());
            drop(key);
            assert!(observer.upgrade().is_some());
            drop(shared);
            assert_eq!(observer.strong_count(), 1);
            drop(resized);
            assert_eq!(observer.strong_count(), 0);
            assert!(observer.upgrade().is_none());
            // 最后强引用释放 CoordinateValues/Vec 载荷，遵循 Rust Arc drop_slow。
            // 活动 Weak 仍可能保留控制分配；upgrade(None) 不代表分配器/操作系统已完整回收。
            assert!(independent.coords.0.is_some());
        }
        assert_ne!(
            InstanceKey::new(18.25, &[8192, -4096], true).unwrap(),
            InstanceKey::new(18.25, &[8192, -4095], true).unwrap()
        );
    }
    #[test]
    fn owner_block_layout_and_checked_capacity_charge_match_locked_arc_contract() {
        #[allow(dead_code)]
        #[repr(C, align(2))]
        struct LockedArcInner {
            strong: std::sync::atomic::AtomicUsize,
            weak: std::sync::atomic::AtomicUsize,
            data: CoordinateValues,
        }
        let key = InstanceKey::new(26.0, &[8192, 0], true).unwrap();
        assert_eq!(
            key.coords.owner_block_bytes(),
            Some(std::mem::size_of::<LockedArcInner>())
        );
        assert_eq!(
            key.coordinates_conservative_bytes(),
            key.coordinates_bytes()
                .checked_add(std::mem::size_of::<LockedArcInner>())
        );
        assert_eq!(Coordinates::checked_bytes(usize::MAX, 0), None);
        assert_eq!(Coordinates::checked_bytes(1, usize::MAX), None);
        assert_eq!(Coordinates::checked_bytes(0, 0), Some(0));
        assert_eq!(Coordinates::checked_bytes(0, usize::MAX), Some(usize::MAX));
    }
    #[test]
    fn input_errors_and_with_ppem_validation_keep_the_original_bounds_and_order() {
        let key = InstanceKey::new(18.25, &[8192], true).unwrap();
        for ppem in [f32::NAN, f32::INFINITY, -1.0, 0.0, 4096.25] {
            let expected = BackendError::Invalid("ppem must be finite and in (0, 4096]");
            assert_eq!(
                InstanceKey::new(ppem, &[20000; 65], false).unwrap_err(),
                expected
            );
            assert_eq!(key.with_ppem(ppem).unwrap_err(), expected);
        }
        for coords in [&[0; 65][..], &[16385][..], &[-16385][..]] {
            assert_eq!(
                InstanceKey::new(18.25, coords, true).unwrap_err(),
                BackendError::Invalid("normalized variation coordinates")
            );
        }
        assert_eq!(key.coords.as_slice(), &[8192]);
        assert_eq!(key.ppem_bits, 18.25f32.to_bits());
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires the existing pinned EUI_F1_VARIABLE_FONT real variable fixture"]
    fn real_variable_shared_and_independent_locations_keep_shape_r8_hint_cache_and_retirement() {
        let path = std::path::PathBuf::from(
            std::env::var_os("EUI_F1_VARIABLE_FONT")
                .expect("set the existing pinned variable fixture"),
        );
        assert!(path.is_absolute());
        assert!(std::fs::metadata(&path).unwrap().len() <= 64 * 1024 * 1024);
        let source = FaceData::new(
            FaceBytes::Application(Arc::from(std::fs::read(path).unwrap())),
            0,
        )
        .unwrap();
        let axes = source
            .with_bytes(|bytes| {
                FontRef::from_index(bytes, 0)
                    .map(|font| font.axes().len())
                    .map_err(|_| FontLoadError::Invalid("coordinate-owner variable fixture"))
            })
            .unwrap();
        assert!(axes > 0 && axes <= 64);
        let face = BackendFace::new(source);
        let mut coords = vec![0i16; axes];
        coords[0] = 8192;
        for hint in [false, true] {
            let key = InstanceKey::new(18.25, &coords, hint).unwrap();
            let independent = InstanceKey::new(18.25, &coords, hint).unwrap();
            let resized = key.with_ppem(26.0).unwrap();
            assert!(Arc::ptr_eq(
                key.coords.0.as_ref().unwrap(),
                resized.coords.0.as_ref().unwrap()
            ));
            let first = face
                .shape("A", 0, &key, RunScript::Latin, BackendLimits::default())
                .unwrap();
            let other = face
                .shape(
                    "A",
                    0,
                    &independent,
                    RunScript::Latin,
                    BackendLimits::default(),
                )
                .unwrap();
            assert_eq!(first.advance, other.advance);
            assert_eq!(first.glyphs[0].glyph, other.glyphs[0].glyph);
            let outline = face
                .outline(first.glyphs[0].glyph, &key, BackendLimits::default())
                .unwrap();
            let builds = face.stats().hint_builds;
            let second = face
                .outline(
                    other.glyphs[0].glyph,
                    &independent,
                    BackendLimits::default(),
                )
                .unwrap();
            assert_eq!(face.stats().hint_builds, builds);
            let a = face
                .rasterize(&outline, BackendLimits::default(), false)
                .unwrap();
            let b = face
                .rasterize(&second, BackendLimits::default(), false)
                .unwrap();
            assert_eq!(a.bounds, b.bounds);
            assert_eq!(a.alpha, b.alpha);
            let grown = face
                .outline(first.glyphs[0].glyph, &resized, BackendLimits::default())
                .unwrap();
            assert_eq!(grown.instance.coords.as_slice(), coords.as_slice());
            let observer = Arc::downgrade(key.coords.0.as_ref().unwrap());
            drop(outline);
            drop(second);
            drop(grown);
            drop(key);
            drop(resized);
            if hint {
                assert!(observer.upgrade().is_some()); // hint 槽持有原拥有者
            }
            face.trim();
            assert!(observer.upgrade().is_none());
            assert_eq!(
                face.resident_stats()
                    .hint_key_coordinate_owner_conservative_bytes,
                0
            );
            assert_eq!(face.resident_stats().hint_key_coords_capacity_bytes, 0);
        }
    }
}
