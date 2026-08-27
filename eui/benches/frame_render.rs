use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use eui::{FontAtlas, NineSlice, Renderer, Shadow, StrokeStyle, UiTextureAtlas};
use math::{Color32, CornerRadii, Rect, Stroke, Vec2};

const FRAME_COUNT: usize = 1_000;

fn frame_rect(index: usize) -> Rect {
    let x = (index % 25) as f32 * 56.0;
    let y = (index / 25) as f32 * 24.0;
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + 52.0, y + 20.0))
}

fn bench_frame_render(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("frame/render_1000");
    group.sample_size(10);

    group.bench_function("analytic_fill_stroke_shadow", |bencher| {
        bencher.iter_batched(
            FontAtlas::default,
            |mut font| {
                let mut renderer = Renderer::new(&mut font, None);
                for index in 0..FRAME_COUNT {
                    renderer.draw_rounded_rect_with_shadow(
                        frame_rect(index),
                        CornerRadii::same(6.0),
                        Some(Color32::from_rgb(30, 38, 48)),
                        Some(StrokeStyle::new(Color32::from_rgb(70, 88, 108), 1.0)),
                        Some(Shadow {
                            offset: Vec2::new(0.0, 2.0),
                            spread: 0.0,
                            blur: 6.0,
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 90),
                        }),
                    );
                }
                black_box(renderer.into_mesh())
            },
            BatchSize::SmallInput,
        );
    });

    let mut image_atlas = UiTextureAtlas::new(64, 64);
    let image = image_atlas.insert_rgba8(16, 16, &[255; 16 * 16 * 4]);
    let image_info = image_atlas.image_info(image).unwrap();
    group.bench_function("nine_slice_shared_grid", |bencher| {
        bencher.iter_batched(
            FontAtlas::default,
            |mut font| {
                let mut renderer = Renderer::new(&mut font, Some(&image_atlas));
                for index in 0..FRAME_COUNT {
                    renderer.draw_nine_slice(
                        frame_rect(index),
                        &image_info,
                        NineSlice::new(4.0, 4.0, 4.0, 4.0),
                        Color32::white(),
                        false,
                        false,
                    );
                }
                black_box(renderer.into_mesh())
            },
            BatchSize::SmallInput,
        );
    });

    let mut sdf_atlas = UiTextureAtlas::new(64, 64);
    let sdf = sdf_atlas.insert_sdf_rgba8(32, 32, &[128; 32 * 32 * 4], 12.0);
    let sdf_info = sdf_atlas.image_info(sdf).unwrap();
    group.bench_function("sdf_fill_stroke_glow", |bencher| {
        bencher.iter_batched(
            FontAtlas::default,
            |mut font| {
                let mut renderer = Renderer::new(&mut font, Some(&sdf_atlas));
                for index in 0..FRAME_COUNT {
                    let rect = frame_rect(index);
                    let slice = NineSlice::new(8.0, 8.0, 8.0, 8.0);
                    renderer.draw_sdf_glow_nine_slice(
                        rect,
                        &sdf_info,
                        slice,
                        12.0,
                        6.0,
                        Color32::from_rgba_unmultiplied(63, 178, 255, 100),
                    );
                    renderer.draw_sdf_fill_nine_slice(
                        rect,
                        &sdf_info,
                        slice,
                        12.0,
                        Color32::from_rgb(22, 44, 60),
                    );
                    renderer.draw_sdf_stroke_nine_slice(
                        rect,
                        &sdf_info,
                        slice,
                        12.0,
                        Stroke::new(2.0, Color32::from_rgb(63, 178, 255)),
                    );
                }
                black_box(renderer.into_mesh())
            },
            BatchSize::SmallInput,
        );
    });

    group.finish();
}

criterion_group!(frame_render, bench_frame_render);
criterion_main!(frame_render);
