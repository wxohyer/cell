use super::*;
use cell_graphics::UiMeshBuilder;
use math::{Color32, Rect, Vec2};

#[test]
fn compile_ui_mesh_collects_contiguous_live_index_ranges() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
        Some(Color32::white()),
        None,
    );
    builder.begin_live_region();
    builder.add_rect(
        Rect::from_min_max(Vec2::new(10.0, 0.0), Vec2::new(30.0, 20.0)),
        Some(Color32::from_rgb(40, 80, 120)),
        None,
    );
    builder.add_rect(
        Rect::from_min_max(Vec2::new(12.0, 2.0), Vec2::new(28.0, 18.0)),
        Some(Color32::from_rgb(80, 120, 160)),
        None,
    );
    builder.end_live_region();
    builder.add_rect(
        Rect::from_min_max(Vec2::new(30.0, 0.0), Vec2::new(40.0, 10.0)),
        Some(Color32::white()),
        None,
    );
    let compiled = compile_ui_mesh(&builder.finish());
    assert_eq!(compiled.indices.len(), 24);
    assert_eq!(compiled.live_index_ranges, vec![6..18]);
    assert!(
        compiled.effect_steps.is_empty(),
        "normal frames without barriers must keep effect_steps empty"
    );
}

#[test]
fn compile_ui_mesh_splits_filter_and_backdrop_effect_steps() {
    let mut builder = UiMeshBuilder::new();
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 60.0));
    builder.add_rect(rect, Some(Color32::white()), None);
    builder.push_backdrop_snapshot(cell_graphics::UiBackdropRequest::new(1, rect, 16.0, true));
    builder.add_effect_glass_with_clip(
        rect,
        math::CornerRadii::same(12.0),
        0.7,
        0.5,
        0.6,
        0.15,
        315.0,
        None,
    );
    let id = builder
        .begin_filter_layer(rect, cell_graphics::UiFilterBlur::Uniform { radius: 8.0 })
        .unwrap();
    builder.add_rect(rect, Some(Color32::from_rgb(20, 40, 80)), None);
    builder.end_filter_layer(id);

    let compiled = compile_ui_mesh(&builder.finish());
    assert_eq!(
        compiled.effect_steps,
        vec![
            CompiledEffectStep::Draw { start: 0, end: 6 },
            CompiledEffectStep::CaptureBackdrop { request_index: 0 },
            CompiledEffectStep::BackdropDraw { start: 6, end: 12 },
            CompiledEffectStep::BeginFilter { layer_index: 0 },
            CompiledEffectStep::Draw { start: 12, end: 18 },
            CompiledEffectStep::EndFilter { layer_index: 0 },
        ]
    );
}

#[test]
fn compile_ui_mesh_into_reuses_capacity_and_clears_previous_frame_data() {
    let mut scratch = CompiledUiMesh::default();

    // Large frame
    let mut large = UiMeshBuilder::new();
    for i in 0..32 {
        let x = i as f32 * 4.0;
        large.add_rect(
            Rect::from_min_max(Vec2::new(x, 0.0), Vec2::new(x + 2.0, 2.0)),
            Some(Color32::white()),
            None,
        );
    }
    large.begin_live_region();
    large.add_rect(
        Rect::from_min_max(Vec2::new(0.0, 10.0), Vec2::new(10.0, 20.0)),
        Some(Color32::from_rgb(10, 20, 30)),
        None,
    );
    large.end_live_region();
    compile_ui_mesh_into(&large.finish(), &mut scratch);
    let cap_v = scratch.vertices.capacity();
    let cap_i = scratch.indices.capacity();
    assert_eq!(scratch.live_index_ranges.len(), 1);
    assert!(cap_v >= 33 * 4);

    // Empty frame clears everything without dropping capacity
    compile_ui_mesh_into(&UiMeshBuilder::new().finish(), &mut scratch);
    assert!(scratch.vertices.is_empty());
    assert!(scratch.indices.is_empty());
    assert!(scratch.live_index_ranges.is_empty());
    assert!(scratch.effect_steps.is_empty());
    assert!(scratch.effect_segments.is_empty());
    assert_eq!(scratch.paint_range_count, 0);
    assert_eq!(scratch.vertices.capacity(), cap_v);
    assert_eq!(scratch.indices.capacity(), cap_i);

    // Small frame reuses the exact same buffers
    let mut small = UiMeshBuilder::new();
    small.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 8.0)),
        Some(Color32::white()),
        None,
    );
    compile_ui_mesh_into(&small.finish(), &mut scratch);
    assert_eq!(scratch.vertices.len(), 4);
    assert_eq!(scratch.indices.len(), 6);
    assert!(scratch.live_index_ranges.is_empty());
    assert_eq!(scratch.vertices.capacity(), cap_v);
    assert_eq!(scratch.indices.capacity(), cap_i);
}

#[test]
fn fifty_contiguous_surfaces_batch_into_single_instanced_draw_call() {
    let mut builder = UiMeshBuilder::new();
    for i in 0..50 {
        let mut inst = cell_graphics::SurfaceInstance::default();
        let x = (i % 10) as f32 * 80.0 + 40.0;
        let y = (i / 10) as f32 * 80.0 + 40.0;
        inst.rect = [x, y, 64.0, 64.0];
        inst.corner_radii = [12.0, 12.0, 12.0, 12.0];
        inst.fill_color = [0.12, 0.14, 0.18, 1.0];
        builder.push_surface_instance(inst, None);
    }
    let mesh = builder.finish();
    let compiled = compile_ui_mesh(&mesh);

    assert_eq!(compiled.surface_instances.len(), 50);
    assert_eq!(
        compiled.painter_steps,
        vec![CompiledPainterStep::Surface { start: 0, end: 50 }],
        "50 contiguous Surface instances must merge into 1 instanced draw call"
    );
    assert!(
        compiled.filter_layers.is_empty(),
        "Surface rendering must allocate 0 offscreen filter/blur RTs"
    );
    assert!(
        compiled.backdrop_requests.is_empty(),
        "Surface rendering must allocate 0 backdrop RTs"
    );
}

#[test]
fn order_to_depth_is_strictly_monotonic_across_nested_ui_hierarchy() {
    let total = 10_000u32;
    let mut prev_z = 1.0_f32;
    for order in 0..total {
        let z = order_to_depth(order, total);
        assert!(z > 0.0 && z < 1.0, "depth must stay in (0, 1), got {z}");
        assert!(
            z < prev_z,
            "order {order} depth {z} must be strictly closer (<) than previous {prev_z}"
        );
        prev_z = z;
    }
    let z_parent = order_to_depth(0, 4);
    let z_child_a = order_to_depth(1, 4);
    let z_grandchild = order_to_depth(2, 4);
    let z_child_b = order_to_depth(3, 4);
    assert!(z_child_b < z_grandchild && z_grandchild < z_child_a && z_child_a < z_parent);
}

#[test]
fn opaque_and_transparent_bucketing_routes_solid_quads_front_to_back_and_keeps_translucent_in_pass2() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect_with_clip(
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(400.0, 300.0)),
        Some(Color32::from_rgb(20, 24, 30)),
        None,
        None,
    );
    builder.add_rect_with_clip(
        Rect::from_min_max(Vec2::new(50.0, 50.0), Vec2::new(250.0, 200.0)),
        Some(Color32::from_rgba_unmultiplied(40, 80, 160, 128)),
        None,
        None,
    );
    builder.add_rect_with_clip(
        Rect::from_min_max(Vec2::new(80.0, 80.0), Vec2::new(280.0, 220.0)),
        Some(Color32::from_rgb(45, 52, 66)),
        None,
        None,
    );
    let mesh = builder.finish();
    let compiled = compile_ui_mesh(&mesh);

    assert_eq!(compiled.early_z_stats.opaque_quad_count, 2);
    assert_eq!(compiled.opaque_indices.len(), 12);
    assert_eq!(compiled.transparent_indices.len(), 6);
    let first_opaque_z = compiled.opaque_vertices[0].depth;
    let second_opaque_z = compiled.opaque_vertices[4].depth;
    assert!(
        first_opaque_z < second_opaque_z,
        "Pass 1 Opaque must submit top quad (z={first_opaque_z}) before bottom quad (z={second_opaque_z})"
    );
}

#[test]
fn clipped_opaque_quads_are_truncated_on_cpu_and_fully_clipped_quads_never_write_depth() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect_with_clip(
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(200.0, 200.0)),
        Some(Color32::from_rgb(30, 35, 45)),
        None,
        Some(Rect::from_min_max(Vec2::new(50.0, 40.0), Vec2::new(150.0, 120.0))),
    );
    builder.add_rect_with_clip(
        Rect::from_min_max(Vec2::new(300.0, 300.0), Vec2::new(400.0, 400.0)),
        Some(Color32::from_rgb(90, 95, 105)),
        None,
        None,
    );
    let mut mesh = builder.finish();
    // Simulate a solid quad lying completely outside its clip_rect (e.g. scrolled retained mesh).
    let cmin = Vec2::new(0.0, 0.0);
    let cmax = Vec2::new(100.0, 100.0);
    for v in &mut mesh.vertices[4..8] {
        v.clip_min = cmin;
        v.clip_max = cmax;
    }
    let compiled = compile_ui_mesh(&mesh);

    assert_eq!(compiled.early_z_stats.opaque_quad_count, 1);
    assert_eq!(compiled.early_z_stats.fully_clipped_opaque_quads, 1);
    assert_eq!(compiled.opaque_vertices[0].position, [50.0, 40.0]);
    assert_eq!(compiled.opaque_vertices[2].position, [150.0, 120.0]);
}

#[test]
fn contiguous_border_beams_coalesce_into_single_painter_step_with_monotonic_depths() {
    let mut builder = UiMeshBuilder::new();
    builder.push_surface_instance(cell_graphics::SurfaceInstance::default(), None);
    for i in 0..4 {
        let mut beam = cell_graphics::BorderBeamInstance::default();
        beam.rect = [100.0 + i as f32 * 50.0, 100.0, 40.0, 30.0];
        builder.push_border_beam(beam);
    }
    let compiled = compile_ui_mesh(&builder.finish());

    assert_eq!(compiled.border_beam_instances.len(), 4);
    assert_eq!(compiled.early_z_stats.border_beam_count, 4);
    assert_eq!(
        compiled.painter_steps,
        vec![
            CompiledPainterStep::Surface { start: 0, end: 1 },
            CompiledPainterStep::BorderBeam { start: 0, end: 4 },
        ]
    );
    assert_eq!(compiled.border_beam_depths.len(), 4);
    assert!(compiled.border_beam_depths[0] < compiled.surface_depths[0]);
    for pair in compiled.border_beam_depths.windows(2) {
        assert!(pair[1] < pair[0]);
    }
}

#[test]
fn segmented_effects_preserve_surface_and_border_beam_steps() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 200.0)),
        Some(Color32::from_rgb(20, 24, 34)),
        None,
    );
    builder.push_backdrop_snapshot(cell_graphics::UiBackdropRequest::new(
        1,
        Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(180.0, 120.0)),
        16.0,
        false,
    ));
    builder.push_surface_instance(cell_graphics::SurfaceInstance::default(), None);
    builder.push_border_beam(cell_graphics::BorderBeamInstance::default());

    let mut compiled = CompiledUiMesh::default();
    compile_ui_mesh_into(&builder.finish(), &mut compiled);
    assert!(
        compiled
            .effect_steps
            .iter()
            .any(|s| matches!(s, CompiledEffectStep::CaptureBackdrop { .. })),
        "backdrop snapshot must trigger segmented effect_steps"
    );
    let surf_pos = compiled
        .effect_steps
        .iter()
        .position(|s| matches!(s, CompiledEffectStep::Surface { start: 0, end: 1 }))
        .expect("CompiledEffectStep::Surface must be emitted in segmented mode");
    let beam_pos = compiled
        .effect_steps
        .iter()
        .position(|s| matches!(s, CompiledEffectStep::BorderBeam { start: 0, end: 1 }))
        .expect("CompiledEffectStep::BorderBeam must be emitted in segmented mode");
    assert!(
        surf_pos < beam_pos,
        "Surface step must precede BorderBeam step in segmented effect_steps"
    );
}

#[test]
fn segmented_effects_coalesce_passes_and_isolate_opaque_quads_per_segment() {
    let mut builder = UiMeshBuilder::new();
    // Segment 0 (before CaptureBackdrop): opaque bg rect + opaque Surface + BorderBeam
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0)),
        Some(Color32::from_rgb(16, 20, 28)),
        None,
    );
    let mut bg_surf = cell_graphics::SurfaceInstance::default();
    bg_surf.rect = [200.0, 150.0, 240.0, 180.0];
    bg_surf.fill_color = [0.2, 0.25, 0.3, 1.0];
    bg_surf.corner_radii = [12.0; 4];
    bg_surf.concentric_cfg[3] = 1.0;
    builder.push_surface_instance(bg_surf, None);
    builder.push_border_beam(cell_graphics::BorderBeamInstance::default());

    // Barrier
    builder.push_backdrop_snapshot(cell_graphics::UiBackdropRequest::new(
        1,
        Rect::from_min_max(Vec2::new(100.0, 100.0), Vec2::new(500.0, 400.0)),
        16.0,
        false,
    ));

    // Segment 1 (after CaptureBackdrop): opaque foreground modal rect + Surface
    builder.add_rect(
        Rect::from_min_max(Vec2::new(150.0, 120.0), Vec2::new(450.0, 360.0)),
        Some(Color32::from_rgb(40, 48, 64)),
        None,
    );
    let mut fg_surf = cell_graphics::SurfaceInstance::default();
    fg_surf.rect = [300.0, 240.0, 120.0, 120.0];
    fg_surf.fill_color = [0.4, 0.45, 0.5, 1.0];
    fg_surf.corner_radii = [8.0; 4];
    fg_surf.concentric_cfg[3] = 1.0;
    builder.push_surface_instance(fg_surf, None);

    let mut compiled = CompiledUiMesh::default();
    compile_ui_mesh_into(&builder.finish(), &mut compiled);

    assert_eq!(
        compiled.effect_segments.len(),
        2,
        "barrier-free steps before and after CaptureBackdrop must coalesce into 2 segments"
    );
    let seg0 = &compiled.effect_segments[0];
    let seg1 = &compiled.effect_segments[1];
    assert!(!seg0.is_filter && !seg1.is_filter);
    assert_eq!(
        seg0.opaque_range.len(),
        12,
        "segment 0 must contain exactly 2 opaque quads (bg rect + bg surface)"
    );
    assert_eq!(
        seg1.opaque_range.len(),
        12,
        "segment 1 must contain exactly 2 opaque quads (fg rect + fg surface)"
    );
    // Verify segment 0 depths are strictly greater (farther) than segment 1 depths.
    let max_depth_seg1 = compiled.opaque_indices
        [seg1.opaque_range.start as usize..seg1.opaque_range.end as usize]
        .iter()
        .map(|&vi| compiled.opaque_vertices[vi as usize].depth)
        .fold(0.0_f32, f32::max);
    let min_depth_seg0 = compiled.opaque_indices
        [seg0.opaque_range.start as usize..seg0.opaque_range.end as usize]
        .iter()
        .map(|&vi| compiled.opaque_vertices[vi as usize].depth)
        .fold(1.0_f32, f32::min);
    assert!(
        min_depth_seg0 > max_depth_seg1,
        "segment 0 opaque quads must stay strictly behind segment 1 ({min_depth_seg0} vs {max_depth_seg1})"
    );
    // Also verify culled opaque solid quads received exact non-zero depth on `compiled.vertices`.
    assert!(
        compiled.vertices.iter().take(4).all(|v| v.depth > 0.0 && v.depth < 1.0),
        "culled opaque solid quad vertices must have stamped depth for LessEqual segmented draws"
    );
}

#[test]
fn early_z_pass2_interleaves_surface_before_child_transparent_geometry() {
    let mut builder = UiMeshBuilder::new();
    // Opaque backdrop (goes to Pass 1)
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 300.0)),
        Some(Color32::from_rgb(16, 20, 28)),
        None,
    );
    // Surface card (Pass 2)
    builder.push_surface_instance(cell_graphics::SurfaceInstance::default(), None);
    // Semi-transparent child content / text overlay on top of Surface (Pass 2)
    builder.add_rect(
        Rect::from_min_max(Vec2::new(20.0, 20.0), Vec2::new(120.0, 60.0)),
        Some(Color32::from_rgba_unmultiplied(255, 255, 255, 180)),
        None,
    );
    // BorderBeam on top of card (Pass 2)
    builder.push_border_beam(cell_graphics::BorderBeamInstance::default());

    let mut compiled = CompiledUiMesh::default();
    compile_ui_mesh_into(&builder.finish(), &mut compiled);
    assert_eq!(compiled.early_z_stats.opaque_quad_count, 1);
    assert_eq!(
        compiled.transparent_painter_steps,
        vec![
            CompiledPainterStep::Surface { start: 0, end: 1 },
            CompiledPainterStep::Geometry { start: 0, end: 6 },
            CompiledPainterStep::BorderBeam { start: 0, end: 1 },
        ],
        "Pass 2 must strictly interleave Surface -> child Geometry -> BorderBeam in painter order"
    );
}

#[test]
fn degenerate_diagonal_polyline_core_is_never_extracted_as_opaque_quad() {
    let mut builder = UiMeshBuilder::new();
    let stroke = math::Stroke::new(1.8, Color32::from_rgb(148, 163, 184));
    // FloatingWindow collapse chevron (V)
    builder.add_polyline_with_clip(
        &[
            Vec2::new(15.5, 17.75),
            Vec2::new(20.0, 22.25),
            Vec2::new(24.5, 17.75),
        ],
        stroke,
        false,
        None,
    );
    // FloatingWindow close icon (X)
    builder.add_polyline_with_clip(
        &[Vec2::new(100.0, 16.0), Vec2::new(108.0, 24.0)],
        stroke,
        false,
        None,
    );
    builder.add_polyline_with_clip(
        &[Vec2::new(108.0, 16.0), Vec2::new(100.0, 24.0)],
        stroke,
        false,
        None,
    );
    let compiled = compile_ui_mesh(&builder.finish());
    assert_eq!(
        compiled.early_z_stats.opaque_quad_count, 0,
        "thin opaque polylines must never be turned into solid axis-aligned opaque quads"
    );
    assert!(
        !compiled.transparent_indices.is_empty(),
        "polyline triangles must stay in transparent Pass 2"
    );
}

fn make_opaque_surface(cx: f32, cy: f32, half_w: f32, half_h: f32, radius: f32) -> cell_graphics::SurfaceInstance {
    let mut inst = cell_graphics::SurfaceInstance::default();
    inst.rect = [cx, cy, half_w, half_h];
    inst.corner_radii = [radius; 4];
    inst.fill_color = [0.12, 0.15, 0.22, 1.0];
    inst.concentric_cfg = [0.0, 0.0, 0.0, 1.0]; // opacity_mul = 1.0
    inst
}

#[test]
fn opaque_surface_and_rounded_frame_emit_inscribed_pass1_quads() {
    let mut builder = UiMeshBuilder::new();

    // 1. Opaque Surface with outer shadow + outer glow + squircle (all outside interior)
    let mut surf = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 16.0);
    surf.shape_cfg = [0.6, 1.0, 0.0, 0.0]; // squircle=0.6, 1px Inside stroke
    surf.shadow_offset = [0.0, 8.0, 24.0, 0.45];
    surf.outer_glow = [0.3, 0.6, 1.0, 0.5];
    surf.edge_cfg = [12.0, 0.0, 0.0, 0.0]; // glow_radius=12, glass_frost=0
    builder.push_surface_instance(surf, None);

    // Child semi-transparent overlay drawn AFTER Surface
    builder.add_rect(
        Rect::from_min_max(Vec2::new(100.0, 100.0), Vec2::new(260.0, 140.0)),
        Some(Color32::from_rgba_unmultiplied(255, 255, 255, 180)),
        None,
    );

    // 2. Opaque uniform analytic rounded Frame (radius = 12)
    builder.add_analytic_rounded_rect_with_clip(
        Rect::from_min_max(Vec2::new(400.0, 50.0), Vec2::new(640.0, 210.0)),
        12.0,
        1.0,
        Some(Color32::from_rgb(30, 36, 48)),
        None,
        None,
    );

    // 3. Opaque 4-corner effect rounded Frame (radii = [16, 12, 8, 4])
    builder.add_effect_rounded_rect_with_clip(
        Rect::from_min_max(Vec2::new(400.0, 240.0), Vec2::new(640.0, 400.0)),
        math::CornerRadii {
            top_left: 16.0,
            top_right: 12.0,
            bottom_right: 8.0,
            bottom_left: 4.0,
        },
        1.0,
        Some(Color32::from_rgb(40, 46, 60)),
        None,
        None,
    );

    let compiled = compile_ui_mesh(&builder.finish());
    assert_eq!(
        compiled.early_z_stats.opaque_quad_count, 3,
        "opaque Surface, uniform analytic rounded Frame, and 4-corner effect rounded Frame must all emit Pass 1 inscribed quads"
    );
    assert_eq!(compiled.opaque_vertices.len(), 12);
    assert_eq!(compiled.opaque_indices.len(), 18);

    // Pass 1 is sorted front-to-back: quad 0 = 4-corner Frame, quad 1 = uniform Frame, quad 2 = Surface.
    let surf_q = &compiled.opaque_vertices[8..12];
    // Surface rect is [50..350, 50..250], radius=16, edge_margin=3.0 => inset=19.0 => [69..331, 69..231]
    assert!((surf_q[0].position[0] - 69.0).abs() < 1e-3);
    assert!((surf_q[0].position[1] - 69.0).abs() < 1e-3);
    assert!((surf_q[2].position[0] - 331.0).abs() < 1e-3);
    assert!((surf_q[2].position[1] - 231.0).abs() < 1e-3);
    // Surface Pass 1 quad shares exact depth with Surface Pass 2 (LessEqual => zero self-occlusion)
    assert_eq!(surf_q[0].depth, compiled.surface_depths[0]);

    // Uniform rounded Frame rect is [400..640, 50..210], radius=12 => inset=12 => [412..628, 62..198]
    let frame_q = &compiled.opaque_vertices[4..8];
    assert!((frame_q[0].position[0] - 412.0).abs() < 1e-3);
    assert!((frame_q[0].position[1] - 62.0).abs() < 1e-3);
    assert!((frame_q[2].position[0] - 628.0).abs() < 1e-3);
    assert!((frame_q[2].position[1] - 198.0).abs() < 1e-3);

    // Child semi-transparent overlay (first transparent geometry) has strictly smaller depth than Surface
    let child_first_vert = compiled.vertices[compiled.transparent_indices[0] as usize];
    assert!(
        child_first_vert.depth < compiled.surface_depths[0],
        "child widget drawn after Surface must have smaller depth so Pass 1 never occludes it"
    );
    // Both rounded Frames remain in transparent Pass 2 so their SDF corners & AA edges still render
    assert!(
        compiled.transparent_indices.len() >= 18,
        "rounded Frames must remain in Pass 2 alongside child geometry"
    );
}

#[test]
fn translucent_optical_and_small_panels_never_write_pass1_depth() {
    let mut builder = UiMeshBuilder::new();

    // Translucent fill Surface
    let mut s_alpha = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
    s_alpha.fill_color[3] = 0.85;
    builder.push_surface_instance(s_alpha, None);

    // Reduced node opacity Surface
    let mut s_op = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
    s_op.concentric_cfg[3] = 0.9;
    builder.push_surface_instance(s_op, None);

    // Glass frost Surface
    let mut s_glass = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
    s_glass.edge_cfg[3] = 0.35;
    builder.push_surface_instance(s_glass, None);

    // Gradient fill Surface
    let mut s_grad = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
    s_grad.surface_fx[1] = 0.25;
    builder.push_surface_instance(s_grad, None);

    // Pointer highlight Surface
    let mut s_ptr = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
    s_ptr.pointer_cfg[2] = 0.4;
    builder.push_surface_instance(s_ptr, None);

    // Soft-UI inset Surface
    let mut s_inset = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
    s_inset.focus_ring_geom[2] = 0.5;
    builder.push_surface_instance(s_inset, None);

    // Tiny pill Surface (inscribed width < 24px)
    let s_tiny = make_opaque_surface(50.0, 50.0, 20.0, 12.0, 8.0);
    builder.push_surface_instance(s_tiny, None);

    // Translucent rounded Frame
    builder.add_analytic_rounded_rect_with_clip(
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(200.0, 150.0)),
        12.0,
        1.0,
        Some(Color32::from_rgba_unmultiplied(30, 36, 48, 220)),
        None,
        None,
    );

    // Tiny rounded Frame (inscribed height < 24px)
    builder.add_analytic_rounded_rect_with_clip(
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(80.0, 30.0)),
        8.0,
        1.0,
        Some(Color32::from_rgb(30, 36, 48)),
        None,
        None,
    );

    let compiled = compile_ui_mesh(&builder.finish());
    assert_eq!(
        compiled.early_z_stats.opaque_quad_count, 0,
        "translucent, frosted, gradient, pointer-lit, soft-inset, and tiny panels must never write Pass 1 depth"
    );
}

#[test]
fn inscribed_quad_strictly_respects_clip_rect() {
    let mut builder = UiMeshBuilder::new();
    let surf = make_opaque_surface(200.0, 150.0, 200.0, 150.0, 10.0);
    // Clipped to [50..150, 60..140] (100x80 >= 24x24) -> accepted and clamped
    builder.push_surface_instance(surf, Some([50.0, 60.0, 150.0, 140.0]));
    // Clipped to thin strip [50..62, 60..140] (12x80 < 24px wide) -> rejected
    builder.push_surface_instance(surf, Some([50.0, 60.0, 62.0, 140.0]));

    let compiled = compile_ui_mesh(&builder.finish());
    assert_eq!(compiled.early_z_stats.opaque_quad_count, 1);
    let q = &compiled.opaque_vertices[0..4];
    assert_eq!(q[0].position, [50.0, 60.0]);
    assert_eq!(q[2].position, [150.0, 140.0]);
}
