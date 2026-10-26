//! Explicit CPU-only consumer audit. This is separate from Native/Web visual acceptance.
use super::*;
use eui::Widget;
use std::time::Instant;

fn widget_counts(widget: &dyn Widget, all: bool) -> usize {
    let mut count = 1;
    let mut visit = |child: &dyn Widget| count += widget_counts(child, all);
    if all {
        widget.visit_all_children(&mut visit);
    } else {
        widget.visit_children(&mut visit);
    }
    count
}

fn semantics_count(node: &eui::SemanticsNode) -> usize {
    1 + node.children.iter().map(semantics_count).sum::<usize>()
}

fn same_mesh(a: &cell_graphics::paint::UiMesh, b: &cell_graphics::paint::UiMesh) -> bool {
    use cell_graphics::paint_image::PaintImage;
    a.vertices == b.vertices
        && a.indices == b.indices
        && a.glyphs == b.glyphs
        && a.primitives == b.primitives
        && a.draw_ranges == b.draw_ranges
        && a.font_mapping == b.font_mapping
        && a.image_mapping == b.image_mapping
        && a.paint_images.len() == b.paint_images.len()
        && a.paint_images
            .iter()
            .zip(&b.paint_images)
            .all(|(a, b)| match (a, b) {
                (PaintImage::Vector(a), PaintImage::Vector(b)) => std::sync::Arc::ptr_eq(a, b),
                (PaintImage::External(a), PaintImage::External(b)) => a == b,
                (
                    PaintImage::Raster {
                        pixels: a,
                        width: aw,
                        height: ah,
                    },
                    PaintImage::Raster {
                        pixels: b,
                        width: bw,
                        height: bh,
                    },
                ) => aw == bw && ah == bh && std::sync::Arc::ptr_eq(a, b),
                _ => false,
            })
}

fn observe(
    showcase: &mut UiShowcase,
    input: &eui::UiInputFrame,
    previous: &mut Option<std::sync::Arc<cell_graphics::paint::UiMesh>>,
) -> serde_json::Value {
    let started = Instant::now();
    let frame = showcase.update(input, INITIAL_SIZE);
    let timings = frame.timings;
    let animations = frame.animations_active;
    let before = frame.mesh.clone();
    let output = showcase.process_frame(frame, INITIAL_SIZE);
    let elapsed = started.elapsed().as_secs_f64() * 1_000_000.;
    // Equality is diagnostic only and deliberately excluded from the frame timer.
    let same_content = previous
        .as_ref()
        .is_some_and(|old| same_mesh(old, &output.mesh));
    let same_arc = previous
        .as_ref()
        .is_some_and(|old| std::sync::Arc::ptr_eq(old, &output.mesh));
    *previous = Some(output.mesh.clone());
    serde_json::json!({
        "cpu_us": elapsed,
        "same_content_as_previous": same_content,
        "same_arc_as_previous": same_arc,
        "layouts": timings.layout_passes,
        "base_mesh_reused": timings.base_mesh_reused,
        "mesh_changed": output.mesh_changed,
        "host_rendered_again": !std::sync::Arc::ptr_eq(&before, &output.mesh),
        "animations": animations,
        "vertices": output.mesh.vertices.len(),
        "indices": output.mesh.indices.len(),
        "glyphs": output.mesh.glyphs.len(),
        "prepared_images": output.mesh.paint_images.len(),
    })
}

#[test]
fn settled_showcase_pointer_motion_reuses_the_final_mesh() {
    let mut showcase = UiShowcase::new();
    let mut collector = input::UiInputCollector::default();
    let mut previous = None;
    for _ in 0..32 {
        let input = collector.next_frame_with_delta(None, 1. / 60.);
        observe(&mut showcase, &input, &mut previous);
    }
    for index in 0..8 {
        collector.pointer_moved(Vec2::new(-20. - index as f32, -20.));
        let input = collector.next_frame_with_delta(None, 1. / 60.);
        let result = observe(&mut showcase, &input, &mut previous);
        assert_eq!(result["layouts"], 0);
        assert_eq!(result["mesh_changed"], false);
        assert_eq!(result["same_content_as_previous"], true);
        assert_eq!(result["same_arc_as_previous"], true);
    }
}

#[test]
#[ignore = "explicit 16-page CPU UI walk; set CELL_UI_WALK_OUTPUT for the evidence JSON"]
fn all_pages_runtime_performance_walkthrough() {
    let routes = [
        "nav-overview",
        "nav-foundations",
        "nav-general",
        "nav-navigation",
        "nav-data-entry",
        "nav-data-display",
        "nav-feedback",
        "nav-layout",
        "nav-composites",
        "nav-diagnostics",
        "nav-icons",
        "nav-vectors",
        "nav-slot-layout",
        "nav-formulas",
        "nav-plots",
        "nav-border-beam",
    ];
    let mut showcase = UiShowcase::new();
    let mut collector = input::UiInputCollector::default();
    let mut observations = Vec::new();
    let mut previous = None;
    // Route twice: distinguish one-time initialization from repeated navigation.
    for tour in 0..2 {
        for route in routes {
            assert!(
                showcase.execute(route),
                "all documented routes must resolve"
            );
            for _ in 0..32 {
                let input = collector.next_frame_with_delta(None, 1. / 60.);
                observe(&mut showcase, &input, &mut previous);
            }
            let idle = (0..8)
                .map(|_| {
                    let input = collector.next_frame_with_delta(None, 1. / 60.);
                    observe(&mut showcase, &input, &mut previous)
                })
                .collect::<Vec<_>>();
            let outside_moves = (0..8)
                .map(|index| {
                    // Real ordered input, outside all content: no widget should acquire hover.
                    collector.pointer_moved(Vec2::new(-20. - index as f32, -20.));
                    let input = collector.next_frame_with_delta(None, 1. / 60.);
                    observe(&mut showcase, &input, &mut previous)
                })
                .collect::<Vec<_>>();
            let scene = showcase.declarative.runtime().scene();
            observations.push(serde_json::json!({
                "tour": tour, "route": route,
                "active_widgets": widget_counts(scene.root(), false),
                "retained_widgets": widget_counts(scene.root(), true),
                "semantics_nodes": scene.semantics_tree().as_ref().map_or(0, semantics_count),
                "idle": idle, "outside_moves": outside_moves,
            }));
        }
    }
    let report = serde_json::json!({
        "scope": "UiShowcase EuiApplication update + process_frame; fixed 1600x1000; debug CPU wall time; consumer retains previous mesh Arc; payload and source identity comparisons excluded from timing; no host metrics, AX publishing, renderer, GPU or window; active animation is recorded rather than assumed invalid",
        "warmup_frames_per_route": 32,
        "observations": observations,
    });
    let json = serde_json::to_string_pretty(&report).unwrap();
    if let Some(path) = std::env::var_os("CELL_UI_WALK_OUTPUT") {
        std::fs::write(path, &json).expect("write CPU UI walkthrough report");
    }
    println!("{json}");
}
