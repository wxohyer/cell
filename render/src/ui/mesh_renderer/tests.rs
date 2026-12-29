//! UI 网格渲染器与网格编译的单元测试。

use super::{
    GpuVertex, ScreenUniform, UiDebugMode, UiPrimitiveKind, UiPrimitiveRange, UiRenderPlanStats,
    buffer_capacity, compile_ui_mesh, compile_ui_mesh_pair, surface_encoded_clear_color,
    ui_render_stats,
};
use cell_graphics::{GlyphQuad, UiMeshBuilder, Vertex};
use math::{Color32, Rect, Vec2, linear_f32_from_gamma_u8};
use wgpu::Color;

#[test]
fn authored_srgb_vertex_colors_are_linearized_once_for_the_gpu() {
    let vertex = GpuVertex::from_geometry(Vertex::new(
        Vec2::ZERO,
        Color32::from_rgba_unmultiplied(128, 64, 32, 128),
    ));
    let color = vertex.linear_color();

    assert_eq!(color[0], linear_f32_from_gamma_u8(128));
    assert_eq!(color[1], linear_f32_from_gamma_u8(64));
    assert_eq!(color[2], linear_f32_from_gamma_u8(32));
    assert_eq!(color[3], 128.0 / 255.0);
}

#[test]
fn compact_gpu_vertex_layout_and_shared_clip_deduplication() {
    assert_eq!(std::mem::size_of::<GpuVertex>(), 40);
    assert!(std::mem::size_of::<GpuVertex>() <= 40);
    assert_eq!(std::mem::size_of::<super::UiVertexClip>(), 24);
    assert_eq!(GpuVertex::desc().array_stride, 40);

    let clip = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(300.0, 200.0));
    let mut mesh = cell_graphics::UiMesh::default();
    for i in 0..16 {
        let mut v = Vertex::new(
            Vec2::new(i as f32 * 4.0, 0.0),
            Color32::from_rgb(255, 255, 255),
        );
        v.clip_min = clip.min;
        v.clip_max = clip.max;
        v.clip_radius = 6.0;
        mesh.vertices.push(v);
    }
    let compiled = compile_ui_mesh(&mesh);
    // Slot 0 = UNCLIPPED, slot 1 = deduplicated clip shared by all 16 vertices.
    assert_eq!(compiled.vertex_clips.len(), 2);
    assert!(compiled.vertices.iter().all(|v| v.clip_idx == 1));
    assert_eq!(compiled.vertex_data.len(), 1);
    assert!(compiled.vertices.iter().all(|v| v.data_idx == 0));
}

#[test]
fn cached_srgb_channels_match_original_conversion_bits_for_every_byte() {
    let mut mesh = cell_graphics::UiMesh::default();
    let mut expected = Vec::new();
    for red in 0u8..=255 {
        // Every byte appears in each RGB channel and alpha. Differing
        // permutations also detect accidental channel swaps or premultiplication.
        let green = red.wrapping_add(83);
        let blue = red.wrapping_mul(73);
        let alpha = red.wrapping_add(127);
        let color = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
        expected.push(
            [
                linear_f32_from_gamma_u8(red),
                linear_f32_from_gamma_u8(green),
                linear_f32_from_gamma_u8(blue),
                f32::from(alpha) / 255.,
            ]
            .map(f32::to_bits),
        );
        mesh.vertices
            .push(Vertex::new(Vec2::new(f32::from(red), 0.), color));
        mesh.glyphs.push(GlyphQuad {
            min: Vec2::ZERO,
            max: Vec2::splat(4.),
            uv_min: Vec2::ZERO,
            uv_max: Vec2::splat(1.),
            color,
            clip_min: Vec2::ZERO,
            clip_max: Vec2::splat(100.),
            clip_radius: 0.0,
        });
    }
    let compiled = compile_ui_mesh(&mesh);
    assert_eq!(compiled.vertices.len(), 256);
    assert_eq!(compiled.glyph_instances.len(), 256);
    for (index, expected) in expected.into_iter().enumerate() {
        assert_eq!(
            compiled.vertices[index].linear_color().map(f32::to_bits),
            expected
        );
        assert_eq!(compiled.glyph_instances[index].color(), mesh.glyphs[index].color);
    }
}

#[test]
fn dynamic_buffer_capacity_grows_geometrically() {
    assert_eq!(buffer_capacity(1), 256);
    assert_eq!(buffer_capacity(256), 256);
    assert_eq!(buffer_capacity(257), 512);
}

#[test]
fn screen_uniform_and_non_srgb_clear_color_match_web_surface_contract() {
    assert_eq!(std::mem::size_of::<ScreenUniform>(), 32);
    assert_eq!(std::mem::offset_of!(ScreenUniform, translation), 16);
    assert_eq!(std::mem::size_of::<super::WireframeUniform>(), 32);
    assert_eq!(std::mem::size_of::<super::WireframeOverlayUniform>(), 64);
    let linear = Color {
        r: 0.035,
        g: 0.05,
        b: 0.075,
        a: 1.0,
    };
    assert_eq!(surface_encoded_clear_color(linear, false), linear);
    let encoded = surface_encoded_clear_color(linear, true);
    assert!(encoded.r > linear.r);
    assert!(encoded.g > linear.g);
    assert!(encoded.b > linear.b);
    assert_eq!(encoded.a, linear.a);
}

#[test]
fn ui_stats_follow_the_actual_debug_draw_plan() {
    let ranges = [
        UiPrimitiveRange {
            kind: UiPrimitiveKind::Fill,
            index_start: 0,
            index_count: 6,
        },
        UiPrimitiveRange {
            kind: UiPrimitiveKind::Stroke,
            index_start: 6,
            index_count: 12,
        },
    ];

    let stats = |mode, includes_grid| {
        ui_render_stats(UiRenderPlanStats {
            mode,
            wireframe_supported: true,
            includes_grid,
            buffers_ready: true,
            vertices: 12,
            indices: 18,
            primitive_ranges: &ranges,
            draw_range_count: 1,
            normal_indices: 18,
            paint_range_count: 9,
            mesh_upload_bytes: 128,
            atlas_upload_bytes: 64,
            early_z: Default::default(),
        })
    };
    let normal = stats(UiDebugMode::Normal, false);
    assert_eq!(normal.draw_calls, 1);
    assert_eq!(normal.batches, 1);
    assert_eq!(normal.paint_ranges, 9);
    assert_eq!(normal.mesh_upload_bytes, 128);
    assert_eq!(normal.atlas_upload_bytes, 64);
    assert_eq!(normal.submitted_triangles, 6);

    let wireframe = stats(UiDebugMode::Wireframe, false);
    assert_eq!(wireframe.draw_calls, 2);
    assert_eq!(wireframe.submitted_triangles, 6);

    let overlay = stats(UiDebugMode::Overlay, true);
    assert_eq!(overlay.draw_calls, 4);
    assert_eq!(overlay.submitted_triangles, 13);
}

#[test]
fn interleaved_geometry_and_text_compile_to_one_ordered_index_stream() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
        Some(Color32::from_rgb(255, 255, 255)),
        None,
    );
    builder.add_glyph(GlyphQuad {
        min: Vec2::new(1.0, 1.0),
        max: Vec2::new(5.0, 8.0),
        uv_min: Vec2::ZERO,
        uv_max: Vec2::new(0.5, 0.5),
        color: Color32::from_rgb(255, 255, 255),
        clip_min: Vec2::ZERO,
        clip_max: Vec2::new(100.0, 100.0),
        clip_radius: 0.0,
    });
    builder.add_rect(
        Rect::from_min_max(Vec2::new(2.0, 2.0), Vec2::new(8.0, 8.0)),
        Some(Color32::from_rgb(0, 0, 0)),
        None,
    );
    let mesh = builder.finish();

    let compiled = compile_ui_mesh(&mesh);
    assert_eq!(compiled.paint_range_count, 3);
    assert_eq!(compiled.indices.len(), mesh.indices.len());
    assert_eq!(compiled.glyph_instances.len(), 1);
    assert_eq!(
        compiled.painter_steps,
        vec![
            super::mesh_compile::CompiledPainterStep::Geometry { start: 0, end: 6 },
            super::mesh_compile::CompiledPainterStep::Glyph { start: 0, end: 1 },
            super::mesh_compile::CompiledPainterStep::Geometry { start: 6, end: 12 },
        ]
    );
}

#[test]
fn compile_ui_mesh_pair_matches_appended_mesh_compile() {
    let glyph = |x| GlyphQuad {
        min: Vec2::new(x, 1.0),
        max: Vec2::new(x + 4.0, 8.0),
        uv_min: Vec2::ZERO,
        uv_max: Vec2::new(0.5, 0.5),
        color: Color32::from_rgb(255, 255, 255),
        clip_min: Vec2::ZERO,
        clip_max: Vec2::new(100.0, 100.0),
        clip_radius: 0.0,
    };

    let mut base_builder = UiMeshBuilder::new();
    base_builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
        Some(Color32::from_rgb(255, 0, 0)),
        None,
    );
    base_builder.add_glyph(glyph(1.0));
    let base = base_builder.finish();

    let mut overlay_builder = UiMeshBuilder::new();
    overlay_builder.add_rect(
        Rect::from_min_max(Vec2::new(20.0, 20.0), Vec2::new(40.0, 40.0)),
        Some(Color32::from_rgb(0, 255, 0)),
        None,
    );
    overlay_builder.add_glyph(glyph(22.0));
    let overlay = overlay_builder.finish();

    let mut appended = base.clone();
    appended.append(&overlay);
    let expected = compile_ui_mesh(&appended);
    let paired = compile_ui_mesh_pair(&base, &overlay);

    assert_eq!(paired.vertices.len(), expected.vertices.len());
    assert_eq!(paired.indices.len(), expected.indices.len());
    assert_eq!(paired.glyph_instances, expected.glyph_instances);
    assert_eq!(paired.glyph_clips, expected.glyph_clips);
    assert_eq!(paired.painter_steps, expected.painter_steps);
    assert_eq!(paired.primitive_ranges, expected.primitive_ranges);
    assert_eq!(paired.live_index_ranges, expected.live_index_ranges);

    // Every resolved triangle vertex position must match exactly in painter order.
    for (pair_idx, exp_idx) in paired.indices.iter().zip(&expected.indices) {
        assert!(paired.vertices[*pair_idx as usize] == expected.vertices[*exp_idx as usize]);
    }
}

#[test]
fn render_bundle_key_distinguishes_version_format_and_early_z() {
    use super::UiRenderBundleKey;
    use wgpu::TextureFormat;
    let base = UiRenderBundleKey {
        state_version: 1,
        external_revision: 0,
        surface_revision: 0,
        target_format: TextureFormat::Bgra8UnormSrgb,
        early_z: true,
    };
    assert_eq!(base, UiRenderBundleKey { ..base });
    assert_ne!(
        base,
        UiRenderBundleKey {
            state_version: 2,
            ..base
        }
    );
    assert_ne!(
        base,
        UiRenderBundleKey {
            external_revision: 1,
            ..base
        }
    );
    assert_ne!(
        base,
        UiRenderBundleKey {
            surface_revision: 1,
            ..base
        }
    );
    assert_ne!(
        base,
        UiRenderBundleKey {
            target_format: TextureFormat::Rgba8UnormSrgb,
            ..base
        }
    );
    assert_ne!(
        base,
        UiRenderBundleKey {
            early_z: false,
            ..base
        }
    );
}

#[test]
fn transform_slots_compile_remap_across_overlay_and_skip_early_z_opaque_bucket() {
    use cell_graphics::{GlyphQuad, UiMesh, UiMeshBuilder, UiTransformSlot};
    use math::{Color32, Rect, Vec2};

    let mut base = UiMeshBuilder::new();
    base.add_rect(
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(200.0, 200.0)),
        Some(Color32::from_rgb(255, 255, 255)),
        None,
    );
    let mut base_mesh = base.finish();
    let v_start = base_mesh.vertices.len();
    let mut scrolled = UiMeshBuilder::new();
    scrolled.add_rect(
        Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(130.0, 90.0)),
        Some(Color32::from_rgb(255, 0, 0)),
        None,
    );
    let scrolled_mesh = scrolled.finish();
    base_mesh.append(&scrolled_mesh);
    let slot_a = base_mesh.alloc_transform_slot(UiTransformSlot::translation(0.0, -42.0));
    assert_eq!(slot_a, 1);
    base_mesh.tag_transform_range(slot_a, v_start, 0, 0);

    let glyph = GlyphQuad {
        min: Vec2::new(20.0, 20.0),
        max: Vec2::new(32.0, 34.0),
        uv_min: Vec2::ZERO,
        uv_max: Vec2::new(1.0, 1.0),
        color: Color32::from_rgb(255, 255, 255),
        clip_min: Vec2::ZERO,
        clip_max: Vec2::new(400.0, 400.0),
        clip_radius: 0.0,
    };
    let mut overlay_builder = UiMeshBuilder::new();
    overlay_builder.add_glyph(glyph);
    overlay_builder.add_glyph(glyph);
    let mut overlay: UiMesh = overlay_builder.finish();
    let slot_b = overlay.alloc_transform_slot(UiTransformSlot::floating_translation(24.0, 12.0));
    assert_eq!(slot_b, 1);
    overlay.tag_transform_range(slot_b, 0, 1, 0);

    let compiled = compile_ui_mesh_pair(&base_mesh, &overlay);
    // Slot 0 = identity, slot 1 = base scroll, slot 2 = remapped overlay floating panel
    assert_eq!(compiled.transform_slots.len(), 3);
    assert_eq!(compiled.transform_slots[0], UiTransformSlot::IDENTITY);
    assert_eq!(compiled.transform_slots[1], UiTransformSlot::translation(0.0, -42.0));
    assert_eq!(
        compiled.transform_slots[2],
        UiTransformSlot::floating_translation(24.0, 12.0)
    );

    // Static base quad keeps transform_id 0 and enters Early-Z Pass 1; scrolled quad has transform_id 1 and stays out of Pass 1
    assert!(compiled.vertices[..v_start].iter().all(|v| v.transform_id == 0));
    assert!(compiled.vertices[v_start..].iter().all(|v| v.transform_id == 1));
    assert_eq!(compiled.opaque_indices.len(), 6);

    // Two identical glyph clip rects with transform_id 0 vs 2 must intern to distinct GlyphClipRect entries
    assert_eq!(compiled.glyph_clips.len(), 2);
    assert_eq!(compiled.glyph_clips[0].transform_id, 0);
    assert_eq!(compiled.glyph_clips[1].transform_id, 2);
}

#[test]
fn resolve_damage_scissor_rects_scales_clamps_and_enforces_50_percent_cutoff() {
    use super::UiMeshRenderer;
    use math::{Rect, Vec2};

    let logical = Vec2::new(400.0, 300.0);
    let physical = (800, 600);
    let rects = [Rect::from_min_max(
        Vec2::new(10.5, 20.2),
        Vec2::new(110.3, 120.8),
    )];
    let scissors = UiMeshRenderer::resolve_damage_scissor_rects(&rects, logical, physical)
        .expect("small damage rect yields scissor");
    assert_eq!(scissors, vec![[21, 40, 200, 202]]);

    // >50% of physical area returns None to trigger full-screen fallback.
    let huge = [Rect::from_min_max(Vec2::ZERO, Vec2::new(300.0, 250.0))];
    assert_eq!(
        UiMeshRenderer::resolve_damage_scissor_rects(&huge, logical, physical),
        None
    );

    // Invalid/empty inputs safely fall back.
    assert_eq!(
        UiMeshRenderer::resolve_damage_scissor_rects(&[], logical, physical),
        None
    );
    assert_eq!(
        UiMeshRenderer::resolve_damage_scissor_rects(&rects, logical, (0, 600)),
        None
    );
}

#[test]
fn scenario_40b_vertex_and_clip_table_bandwidth_savings() {
    let clips = [
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(400.0, 300.0)),
        Rect::from_min_max(Vec2::new(400.0, 0.0), Vec2::new(800.0, 300.0)),
        Rect::from_min_max(Vec2::new(0.0, 300.0), Vec2::new(400.0, 600.0)),
        Rect::from_min_max(Vec2::new(400.0, 300.0), Vec2::new(800.0, 600.0)),
    ];
    let mut mesh = cell_graphics::UiMesh::default();
    for card in 0..200u32 {
        let clip = clips[(card % 4) as usize];
        let x0 = (card % 20) as f32 * 40.0;
        let y0 = (card / 20) as f32 * 30.0;
        for corner in [
            Vec2::new(x0, y0),
            Vec2::new(x0 + 36.0, y0),
            Vec2::new(x0 + 36.0, y0 + 26.0),
            Vec2::new(x0, y0 + 26.0),
        ] {
            let mut v = Vertex::new(corner, Color32::from_rgb(200, 210, 220));
            v.clip_min = clip.min;
            v.clip_max = clip.max;
            v.clip_radius = 6.0;
            v.data = if card % 2 == 0 {
                [0.0; 4]
            } else {
                [18.0, 13.0, 6.0, 0.0]
            };
            mesh.vertices.push(v);
        }
    }
    let compiled = compile_ui_mesh(&mesh);
    let old_bytes = mesh.vertices.len() * 80;
    let new_bytes = compiled.vertices.len() * std::mem::size_of::<GpuVertex>()
        + compiled.vertex_clips.len() * std::mem::size_of::<super::UiVertexClip>()
        + compiled.vertex_data.len() * 16;
    assert_eq!(compiled.vertex_clips.len(), 5); // slot 0 UNCLIPPED + 4 deduplicated clips
    assert_eq!(compiled.vertex_data.len(), 2); // slot 0 zero + 1 shared SDF payload
    assert!(
        (new_bytes as f64) < (old_bytes as f64) * 0.52,
        "expected <52% of 80B vertex baseline, got new={new_bytes} old={old_bytes}"
    );
}

#[test]
fn scenario_multi_damage_scissor_rects_and_exact_50_percent_boundary() {
    use super::UiMeshRenderer;
    let logical = Vec2::new(200.0, 100.0);
    let physical = (400, 200); // 80,000 px

    // Exact 50.0% stays eligible (40,000 / 80,000).
    let half = [Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 100.0))];
    assert_eq!(
        UiMeshRenderer::resolve_damage_scissor_rects(&half, logical, physical),
        Some(vec![[0, 0, 200, 200]])
    );
    // Just over 50.0% falls back to full screen.
    let over_half = [Rect::from_min_max(Vec2::ZERO, Vec2::new(101.0, 100.0))];
    assert_eq!(
        UiMeshRenderer::resolve_damage_scissor_rects(&over_half, logical, physical),
        None
    );
    // Multiple disjoint rects clamp cleanly to physical bounds.
    let disjoint = [
        Rect::from_min_max(Vec2::new(-10.0, -5.0), Vec2::new(20.0, 15.0)),
        Rect::from_min_max(Vec2::new(180.0, 80.0), Vec2::new(220.0, 120.0)),
    ];
    assert_eq!(
        UiMeshRenderer::resolve_damage_scissor_rects(&disjoint, logical, physical),
        Some(vec![[0, 0, 40, 30], [360, 160, 40, 40]])
    );
}
