use eui::{FontAtlas, Renderer};
use math::{Color32, Rect, Vec2};
use std::{hint::black_box, time::Instant};

// CPU mesh construction only: no GPU submission or font work occurs in this measurement.
#[test]
fn color_picker_render_microbench() {
    let mut font = FontAtlas::default();
    for part in [
        "palette",
        "hue",
        "alpha",
        "checkerboard",
        "rounded-checkerboard",
        "rounded-alpha-checkerboard",
        "trigger-checkerboard-rounded",
        "alpha-checkerboard",
        "legacy-checkerboard",
        "legacy-trigger-checkerboard",
        "legacy-alpha-checkerboard",
    ] {
        let start = Instant::now();
        let mut counts = (0, 0);
        for _ in 0..2000 {
            let mut r = Renderer::new(&mut font, None);
            let rect = Rect::from_min_max(
                Vec2::ZERO,
                Vec2::new(
                    rect_size(part).0,
                    if part == "palette" {
                        160.
                    } else {
                        rect_size(part).1
                    },
                ),
            );
            match part {
                "palette" => r.draw_color_picker_palette(rect, 0.42, 1.0),
                "hue" => r.draw_color_picker_hue_bar(rect, 1.0),
                "alpha" => r.draw_color_picker_alpha_bar(rect, 0.42, 0.7, 0.8),
                "checkerboard" | "alpha-checkerboard" => r.draw_color_picker_checkerboard(
                    rect,
                    5.0,
                    Color32::from_rgb(235, 235, 235),
                    Color32::from_rgb(190, 190, 190),
                ),
                "trigger-checkerboard-rounded"
                | "rounded-checkerboard"
                | "rounded-alpha-checkerboard" => r.draw_color_picker_checkerboard_rounded(
                    rect,
                    5.0,
                    Color32::from_rgb(235, 235, 235),
                    Color32::from_rgb(190, 190, 190),
                    4.0,
                ),
                _ => {
                    for row in 0..(rect.height() / 5.0).ceil() as usize {
                        for col in 0..(rect.width() / 5.0).ceil() as usize {
                            let min = Vec2::new(col as f32 * 5.0, row as f32 * 5.0);
                            let max = Vec2::new(
                                (min.x + 5.0).min(rect.max.x),
                                (min.y + 5.0).min(rect.max.y),
                            );
                            r.draw_rect(
                                Rect::from_min_max(min, max),
                                Some(if (row + col) % 2 == 0 {
                                    Color32::from_rgb(235, 235, 235)
                                } else {
                                    Color32::from_rgb(190, 190, 190)
                                }),
                                None,
                            );
                        }
                    }
                }
            }
            let mesh = black_box(r.into_mesh());
            counts = (mesh.vertices.len(), mesh.indices.len());
        }
        eprintln!(
            "COLOR_PICKER_CPU part={part} vertices={} indices={} iterations=2000 ns_per_iter={}",
            counts.0,
            counts.1,
            start.elapsed().as_nanos() / 2000
        );
        if part.contains("rounded") {
            // Match the widget's rounded helper, including its boundary geometry.
            let old_quads =
                ((rect_size(part).0 / 5.0).ceil() * (rect_size(part).1 / 5.0).ceil()) as usize;
            assert!(
                counts.0 < old_quads * 4 && counts.1 < old_quads * 6,
                "{counts:?}"
            );
        } else if !part.starts_with("legacy-") {
            assert_eq!(counts, (4, 6));
        } else {
            let quads =
                ((rect_size(part).0 / 5.0).ceil() * (rect_size(part).1 / 5.0).ceil()) as usize;
            assert_eq!(counts, (quads * 4, quads * 6));
        }
    }
}

fn rect_size(part: &str) -> (f32, f32) {
    match part {
        "legacy-trigger-checkerboard" | "trigger-checkerboard-rounded" => (22.0, 22.0),
        "legacy-alpha-checkerboard" | "alpha-checkerboard" | "rounded-alpha-checkerboard" => {
            (260.0, 12.0)
        }
        _ => (240.0, 12.0),
    }
}
