use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use ui_showcase_lib::UiShowcase;

fn bench_showcase(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("ui_showcase");
    group.sample_size(20);

    group.bench_function("steady_frame", |bencher| {
        let mut showcase = UiShowcase::new();
        black_box(showcase.benchmark_frame(0.0));
        bencher.iter(|| black_box(showcase.benchmark_frame(0.0)));
    });

    group.bench_function("settled_idle_frame", |bencher| {
        let mut showcase = UiShowcase::new();
        let mut frame = showcase.benchmark_frame(0.0);
        for _ in 0..120 {
            if !frame.animations_active {
                break;
            }
            frame = showcase.benchmark_frame(1.0 / 60.0);
        }
        assert!(!frame.animations_active, "initial motion must settle");
        bencher.iter(|| black_box(showcase.benchmark_frame(0.0)));
    });

    group.bench_function("drawer_animation_12_frames", |bencher| {
        // Exclude heavyweight host destruction from the twelve-frame measurement.
        bencher.iter_batched_ref(
            || {
                let mut showcase = UiShowcase::new();
                black_box(showcase.benchmark_frame(0.0));
                showcase.benchmark_set_drawer_open(true);
                showcase
            },
            |showcase| {
                for _ in 0..12 {
                    black_box(showcase.benchmark_frame(1.0 / 60.0));
                }
            },
            BatchSize::PerIteration,
        );
    });

    group.finish();
}

criterion_group!(showcase, bench_showcase);
criterion_main!(showcase);
