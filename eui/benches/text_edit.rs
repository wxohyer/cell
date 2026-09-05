//! Deterministic latency samples. Run the same release binary conditions before/after changes.
use eui::{FontAtlas, TextInput, UiRuntime, UiScene, Widget};
use math::Vec2;
use std::{hint::black_box, time::Instant};
fn report(name: &str, mut samples: Vec<u128>) {
    samples.sort_unstable();
    println!(
        "{name},samples={},p50_ns={},p95_ns={}",
        samples.len(),
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
}
fn main() {
    println!(
        "conditions: release, platform default fonts (system + bundled fallback), 800x240 logical, scale=1, 30 warmup, 120 samples"
    );
    let samples = std::env::var("EUI_BENCH_SAMPLES")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(120);
    let warmup = std::env::var("EUI_BENCH_WARMUP")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(30);
    println!("effective samples={samples}, warmup={warmup}");
    if std::env::var("EUI_BENCH_CASE").as_deref() == Ok("interaction") {
        for count in [1_000, 10_000] {
            let mut editor = TextInput::new();
            editor.set_text("中e\u{301}".repeat(count / 3));
            editor.style_mut().min_size = Vec2::new(800.0, 240.0);
            let id = editor.id();
            let mut runtime = UiRuntime::new(UiScene::new(editor));
            runtime.focus_widget(id);
            runtime.update(Vec2::new(800.0, 240.0));
            for mode in ["idle", "hover", "typing"] {
                let mut times = Vec::new();
                for index in 0..samples + warmup {
                    let start = Instant::now();
                    match mode {
                        "hover" => runtime.pointer_moved(Vec2::new(
                            if index % 2 == 0 { 770.0 } else { 30.0 },
                            20.0,
                        )),
                        "typing" => {
                            runtime.insert_text("中e\u{301}");
                            black_box(runtime.update(Vec2::new(800.0, 240.0)));
                            runtime.backspace();
                            runtime.backspace();
                        }
                        _ => {}
                    }
                    black_box(runtime.update(Vec2::new(800.0, 240.0)));
                    if index >= warmup {
                        times.push(start.elapsed().as_nanos());
                    }
                }
                report(&format!("{mode}/cjk_combining/{count}"), times);
            }
        }
        return;
    }
    for count in [1_000, 10_000] {
        if std::env::var("EUI_BENCH_CASE").as_deref() == Ok("cache") {
            continue;
        }
        for (label, unit, multiline) in [
            ("latin", "a", false),
            ("cjk_combining", "中e\u{301}", false),
            ("multiline", "中e\u{301} line\n", true),
        ] {
            if let Ok(filter) = std::env::var("EUI_BENCH_FILTER")
                && !format!("{label}/{count}").contains(&filter)
            {
                continue;
            }
            let mut editor = TextInput::new();
            editor.set_text(unit.repeat(count / unit.chars().count()));
            editor.set_multiline(multiline);
            editor.style_mut().min_size = Vec2::new(800.0, 240.0);
            let id = editor.id();
            let mut runtime = UiRuntime::new(UiScene::new(editor));
            runtime.focus_widget(id);
            runtime.update(Vec2::new(800.0, 240.0));
            let mut times = Vec::new();
            for index in 0..samples + warmup {
                let t = Instant::now();
                // Alternate end-of-line/near-start positions, with y varying over rows.
                runtime.pointer_moved(Vec2::new(
                    if index % 2 == 0 { 770.0 } else { 30.0 },
                    20.0 + (index % 8) as f32 * 24.0,
                ));
                runtime.pointer_pressed();
                runtime.pointer_moved(Vec2::new(400.0, 150.0));
                runtime.pointer_released();
                black_box(runtime.update(Vec2::new(800.0, 240.0)));
                if index >= warmup {
                    times.push(t.elapsed().as_nanos());
                }
            }
            report(&format!("drag/{label}/{count}"), times);
        }
    }
    for count in [64, 4_000, 4_200] {
        let mut font = FontAtlas::default();
        let text = (0..count)
            .map(|i| format!("Cache row {i:05}: 中a"))
            .collect::<Vec<_>>();
        for value in &text {
            black_box(font.layout_text(value, 14.0, Vec2::ZERO, None));
        }
        let before = font.text_layout_cache_stats();
        let mut times = Vec::new();
        for _ in 0..3 {
            for value in &text {
                let t = Instant::now();
                black_box(font.layout_text(value, 14.0, Vec2::ZERO, None));
                times.push(t.elapsed().as_nanos());
            }
        }
        let after = font.text_layout_cache_stats();
        report(
            &format!(
                "cache/{count}/hits={}/misses={}/entries={}",
                after.0 - before.0,
                after.1 - before.1,
                after.2
            ),
            times,
        );
    }
}
