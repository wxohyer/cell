use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use eui::{FontAtlas, Renderer, Widget};
use eui_components::{LogEntry, LogKind, LogView};
use math::Vec2;

fn rows(count: usize) -> Vec<LogEntry> {
    (0..count)
        .map(|index| {
            let kind = if index % 97 == 0 {
                LogKind::Error
            } else {
                LogKind::Info
            };
            LogEntry::new(
                index as u64,
                kind,
                format!("renderer frame {index} completed with cached resources"),
            )
        })
        .collect()
}

fn bench_log_view(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("log_view");
    group.sample_size(20);

    group.bench_function("filter_50000", |bencher| {
        bencher.iter_batched(
            || {
                let mut view = LogView::new();
                view.set_rows(rows(50_000));
                view
            },
            |mut view| {
                view.set_filter("cached resources", vec![LogKind::Info]);
                black_box(view.filtered_count());
            },
            BatchSize::SmallInput,
        );
    });

    group.bench_function("append_1000_after_50000", |bencher| {
        bencher.iter_batched(
            || {
                let mut view = LogView::new();
                view.set_rows(rows(50_000));
                view
            },
            |mut view| {
                black_box(view.extend(rows(1_000).into_iter().enumerate().map(
                    |(index, mut row)| {
                        row.sequence = 50_000 + index as u64;
                        row
                    },
                )));
            },
            BatchSize::SmallInput,
        );
    });

    group.bench_function("render_visible_rows_of_50000", |bencher| {
        bencher.iter_batched(
            || {
                let mut view = LogView::new();
                view.set_follow_tail(false);
                view.set_rows(rows(50_000));
                view.layout(Vec2::ZERO, Vec2::new(900.0, 320.0));
                view.set_scroll_offset(Vec2::new(0.0, 400_000.0));
                (view, FontAtlas::default())
            },
            |(view, mut font)| {
                let mut renderer = Renderer::new(&mut font, None);
                renderer.push_clip(view.bounds());
                view.render(&mut renderer);
                renderer.pop_clip();
                black_box(renderer.into_mesh());
            },
            BatchSize::SmallInput,
        );
    });

    group.finish();
}

criterion_group!(benches, bench_log_view);
criterion_main!(benches);
