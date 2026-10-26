//! Image 平铺预算、浮点前进性与已有采样/裁剪语义的回归。
use cell_graphics::UiMesh;
use eui::{
    FontAtlas, Image, ImageDrawType, ImageSource, ImageStyle, ImageTiling, Renderer,
    UiTextureAtlas, Widget,
};
use math::{Color32, Rect, Vec2};

fn render(
    origin: Vec2,
    size: Vec2,
    tiling: ImageTiling,
    flip: bool,
    clip: Option<Rect>,
) -> (UiMesh, (Vec2, Vec2)) {
    let mut atlas = UiTextureAtlas::new(16, 16);
    let handle = atlas.insert_rgba8(1, 1, &[255; 4]);
    let info = atlas.image_info(handle).unwrap();
    let mut source = ImageSource::new(handle, Vec2::new(1.0, 1.0));
    if flip {
        source = source.flipped_x().flipped_y();
    }
    let mut image = Image::with_style(
        Some(source),
        ImageStyle {
            desired_size: Some(size),
            tint: Color32::from_rgba_unmultiplied(255, 255, 255, 128),
            draw: ImageDrawType::Tiled(tiling),
            ..Default::default()
        },
    );
    image.layout(origin, size);
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, Some(&atlas));
    if let Some(clip) = clip {
        renderer.push_clip(clip);
    }
    image.render(&mut renderer);
    (renderer.into_mesh(), (info.uv_min, info.uv_max))
}

fn tiling(tile: Vec2) -> ImageTiling {
    ImageTiling {
        tile_size: Some(tile),
        ..Default::default()
    }
}

#[test]
#[ignore = "只由有界父回归测试调用"]
fn tiled_tiny_tile_child() {
    if std::env::var_os("CELL_IMAGE_TINY_TILE_CHILD").is_none() {
        return;
    }
    let (mesh, _) = render(
        Vec2::new(1.0, 0.0),
        Vec2::new(2.0, 2.0),
        tiling(Vec2::new(1e-10, 1.0)),
        false,
        None,
    );
    assert!(mesh.indices.is_empty());
    assert!(mesh.vertices.is_empty());
}

#[test]
fn original_tiny_tile_hang_is_rejected_in_a_bounded_child_process() {
    use std::{process::Command, time::Duration};
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tiled_tiny_tile_child",
            "--ignored",
            "--nocapture",
        ])
        .env("CELL_IMAGE_TINY_TILE_CHILD", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let output = child.wait_with_output().unwrap();
            assert!(
                status.success(),
                "tiny tile child failed: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            break;
        }
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            let _ = child.wait();
            panic!("Image tiled render failed to return within the child deadline");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn tile_budget_is_inclusive_and_rejection_is_whole_image() {
    let tile = tiling(Vec2::new(1.0, 1.0));
    let (allowed, _) = render(
        Vec2::ZERO,
        Vec2::new(Image::MAX_TILED_QUADS as f32, 1.0),
        tile,
        false,
        None,
    );
    assert_eq!(allowed.indices.len(), Image::MAX_TILED_QUADS * 6);
    for size in [
        Vec2::new(Image::MAX_TILED_QUADS as f32 + 1.0, 1.0),
        Vec2::new(129.0, 128.0),
    ] {
        let (rejected, _) = render(Vec2::ZERO, size, tile, false, None);
        assert!(
            rejected.indices.is_empty(),
            "partial image at size={size:?}"
        );
        assert!(rejected.vertices.is_empty());
    }
}

#[test]
fn precision_failure_in_a_later_column_keeps_earlier_column_unsubmitted() {
    // x=0 的首个微小格子可表示，但 x=1+1e-10 会舍入回 x=1。
    let (mesh, _) = render(
        Vec2::ZERO,
        Vec2::new(2.0, 2.0),
        ImageTiling {
            tile_size: Some(Vec2::new(1e-10, 1.0)),
            spacing: Vec2::new(1.0, 0.0),
            offset: Vec2::ZERO,
        },
        false,
        None,
    );
    assert!(mesh.indices.is_empty());
    assert!(mesh.vertices.is_empty());
}

#[test]
fn nonfinite_and_nonpositive_tile_parameters_submit_no_image_geometry() {
    let valid = tiling(Vec2::new(1.0, 1.0));
    let mut invalid = vec![
        tiling(Vec2::new(0.0, 1.0)),
        tiling(Vec2::new(-1.0, 1.0)),
        ImageTiling {
            spacing: Vec2::new(-1.0, 0.0),
            ..valid
        },
        ImageTiling {
            tile_size: Some(Vec2::new(f32::MAX, 1.0)),
            spacing: Vec2::new(f32::MAX, 0.0),
            ..valid
        },
    ];
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        invalid.extend([
            tiling(Vec2::new(value, 1.0)),
            tiling(Vec2::new(1.0, value)),
            ImageTiling {
                spacing: Vec2::new(value, 0.0),
                ..valid
            },
            ImageTiling {
                spacing: Vec2::new(0.0, value),
                ..valid
            },
            ImageTiling {
                offset: Vec2::new(value, 0.0),
                ..valid
            },
            ImageTiling {
                offset: Vec2::new(0.0, value),
                ..valid
            },
        ]);
    }
    for tile in invalid {
        let (mesh, _) = render(Vec2::ZERO, Vec2::new(2.0, 2.0), tile, false, None);
        assert!(mesh.indices.is_empty(), "accepted invalid tiling {tile:?}");
        assert!(mesh.vertices.is_empty());
    }
    let (mesh, _) = render(
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(2.0, 2.0),
        valid,
        false,
        None,
    );
    assert!(mesh.indices.is_empty());
}

#[test]
fn overlapping_negative_spacing_preserves_quads_and_alpha() {
    let (mesh, _) = render(
        Vec2::ZERO,
        Vec2::new(3.0, 2.0),
        ImageTiling {
            tile_size: Some(Vec2::new(2.0, 2.0)),
            spacing: Vec2::new(-1.0, -1.0),
            offset: Vec2::ZERO,
        },
        false,
        None,
    );
    assert_eq!(mesh.indices.len(), 6 * 6);
    assert_eq!(mesh.vertices.len(), 6 * 4);
    assert!(mesh.vertices.iter().all(|v| v.color.a() == 128));
    for (quad, (min, max)) in mesh.vertices.chunks_exact(4).zip([
        (Vec2::new(0.0, 0.0), Vec2::new(2.0, 2.0)),
        (Vec2::new(1.0, 0.0), Vec2::new(3.0, 2.0)),
        (Vec2::new(2.0, 0.0), Vec2::new(3.0, 2.0)),
        (Vec2::new(0.0, 1.0), Vec2::new(2.0, 2.0)),
        (Vec2::new(1.0, 1.0), Vec2::new(3.0, 2.0)),
        (Vec2::new(2.0, 1.0), Vec2::new(3.0, 2.0)),
    ]) {
        let actual_min = quad.iter().fold(Vec2::splat(f32::INFINITY), |v, p| {
            Vec2::new(v.x.min(p.pos.x), v.y.min(p.pos.y))
        });
        let actual_max = quad.iter().fold(Vec2::splat(f32::NEG_INFINITY), |v, p| {
            Vec2::new(v.x.max(p.pos.x), v.y.max(p.pos.y))
        });
        assert_eq!(actual_min, min);
        assert_eq!(actual_max, max);
    }
}

#[test]
fn offset_clipped_tiles_preserve_uv_flips_and_the_renderer_clip() {
    let tile = ImageTiling {
        tile_size: Some(Vec2::new(2.0, 2.0)),
        spacing: Vec2::ZERO,
        offset: Vec2::new(1.0, 1.0),
    };
    let clip = Rect::from_min_max(Vec2::new(0.5, 0.5), Vec2::new(2.0, 1.5));
    let (normal, (uv_min, uv_max)) =
        render(Vec2::ZERO, Vec2::new(3.0, 2.0), tile, false, Some(clip));
    let (flipped, _) = render(Vec2::ZERO, Vec2::new(3.0, 2.0), tile, true, Some(clip));
    assert_eq!(normal.indices.len(), 24);
    assert_eq!(normal.vertices.len(), flipped.vertices.len());
    let mut first_uv_min = Vec2::splat(f32::INFINITY);
    let mut first_uv_max = Vec2::splat(f32::NEG_INFINITY);
    for (a, b) in normal.vertices.iter().zip(&flipped.vertices) {
        assert_eq!(a.pos, b.pos);
        assert_eq!(a.color, b.color);
        assert_eq!(a.clip_min, clip.min);
        assert_eq!(a.clip_max, clip.max);
        assert!((a.uv.x + b.uv.x - uv_min.x - uv_max.x).abs() < 1e-6);
        assert!((a.uv.y + b.uv.y - uv_min.y - uv_max.y).abs() < 1e-6);
        assert!(a.uv.x >= uv_min.x && a.uv.x <= uv_max.x);
        assert!(a.uv.y >= uv_min.y && a.uv.y <= uv_max.y);
        assert!(a.pos.x >= 0.0 && a.pos.x <= 3.0);
        assert!(a.pos.y >= 0.0 && a.pos.y <= 2.0);
    }
    for vertex in &normal.vertices[..4] {
        first_uv_min = Vec2::new(
            first_uv_min.x.min(vertex.uv.x),
            first_uv_min.y.min(vertex.uv.y),
        );
        first_uv_max = Vec2::new(
            first_uv_max.x.max(vertex.uv.x),
            first_uv_max.y.max(vertex.uv.y),
        );
    }
    assert_eq!(first_uv_min, (uv_min + uv_max) * 0.5);
    assert_eq!(first_uv_max, uv_max);
}

#[test]
fn offsets_repeat_in_both_directions_and_large_finite_offsets_remain_bounded() {
    let base = ImageTiling {
        tile_size: Some(Vec2::new(2.0, 2.0)),
        spacing: Vec2::ZERO,
        offset: Vec2::new(1.0, 1.0),
    };
    let (reference, _) = render(Vec2::ZERO, Vec2::new(3.0, 2.0), base, false, None);
    let (negative, _) = render(
        Vec2::ZERO,
        Vec2::new(3.0, 2.0),
        ImageTiling {
            offset: Vec2::new(-39.0, -39.0),
            ..base
        },
        false,
        None,
    );
    assert_eq!(reference.vertices, negative.vertices);
    let (large, _) = render(
        Vec2::ZERO,
        Vec2::new(3.0, 2.0),
        ImageTiling {
            offset: Vec2::splat(f32::MAX),
            ..base
        },
        false,
        None,
    );
    assert!(large.indices.len() <= Image::MAX_TILED_QUADS * 6);
    assert!(
        large
            .vertices
            .iter()
            .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite())
    );
}
