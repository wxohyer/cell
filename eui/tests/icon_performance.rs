//! Manual CPU baseline; no GPU, window, or visual-acceptance claim.
//!
//! Run: cargo test --locked --release -p eui --test icon_performance -- --ignored --nocapture --test-threads=1

#![cfg(not(target_arch = "wasm32"))]

use cell_icons::{
    ColorMode, IconDescriptor, IconPack, IconRef, IconRegistry, IconSource, SourceKind,
};
use eui::widgets::ScrollView;
use eui::{Icon, IconResourceContext, UiInput, UiScene, VBox, WidgetId};
use math::Vec2;
use std::{
    hint::black_box,
    sync::Arc,
    time::{Duration, Instant},
};

const ICONS: usize = 1000;
const SCROLL_FRAMES: usize = 240;
const IDLE_FRAMES: usize = 1000;
const VIEWPORT: Vec2 = Vec2::new(240.0, 360.0);
const KEY: IconRef = IconRef::from_static("performance/row-icon");
const SOURCE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M3 2H10L13 5V14H3Z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/></svg>"#;

fn report(name: &str, samples: &[Duration]) {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let median = (sorted[(sorted.len() - 1) / 2].as_secs_f64()
        + sorted[sorted.len() / 2].as_secs_f64())
        * 500_000.0;
    println!(
        "{name}: samples={} median_us={:.3} p95_us={:.3}",
        sorted.len(),
        median,
        sorted[(sorted.len() * 95).div_ceil(100) - 1].as_secs_f64() * 1_000_000.0,
    );
}

fn set_offset(scene: &mut UiScene, scroll_id: WidgetId, offset: f32) {
    scene
        .with_widget_mut_preserving_structure(scroll_id, |widget| {
            let scroll = widget.as_any_mut().downcast_mut::<ScrollView>().unwrap();
            let previous = scroll.scroll_offset().y;
            scroll.set_scroll_offset(Vec2::new(0.0, offset));
            assert_ne!(
                scroll.scroll_offset().y,
                previous,
                "sample must actually scroll"
            );
        })
        .unwrap();
}

fn offset_for_sample(index: usize, range: f32) -> f32 {
    // Four deterministic sweeps, including both ends, without consecutive duplicates.
    let step = (index + 1) % 120;
    let distance = if step <= 60 { step } else { 120 - step };
    range * distance as f32 / 60.0
}

#[test]
#[ignore = "manual performance baseline; run in release with --ignored --nocapture --test-threads=1"]
fn thousand_registered_icons_scroll_cpu_baseline() {
    let mut registry = IconRegistry::default();
    registry
        .register_pack(IconPack {
            namespace: "performance".into(),
            aliases: Vec::new(),
            icons: vec![IconDescriptor {
                key: KEY,
                category: "test".into(),
                tags: Vec::new(),
                description: "Repeated row icon for the CPU baseline".into(),
                license: "Cell-owned".into(),
                default_size: 16,
                color_mode: ColorMode::Symbolic,
                expected_view_box: Some([0.0, 0.0, 16.0, 16.0]),
                source: IconSource {
                    kind: SourceKind::Svg,
                    path: "row-icon.svg".into(),
                    bytes: Arc::from(SOURCE),
                },
                variants: Vec::new(),
            }],
        })
        .unwrap();
    let resources = IconResourceContext::shared(registry);
    let registry = resources.borrow().registry();
    let mut content = VBox::new();
    content.set_padding(Vec2::ZERO);
    content.set_spacing(4.0);
    for _ in 0..ICONS {
        content.push(Icon::from_ref(KEY));
    }
    let mut scroll = ScrollView::with_content(Box::new(content));
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    scene.set_scale_factor(2.0);
    scene.set_icon_resources(resources.clone());

    let started = Instant::now();
    let first = scene.update(VIEWPORT, UiInput::default());
    let first_elapsed = started.elapsed();
    assert!(first.mesh.vertices.iter().any(|vertex| vertex.mode == 5.0));
    assert!(!scene.needs_frame());
    let range = scene
        .with_widget(scroll_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<ScrollView>()
                .unwrap()
                .vertical_scroll_range()
        })
        .unwrap();
    assert!(
        range > VIEWPORT.y * 10.0,
        "fixture must contain scrollable rows"
    );
    let warm_cpu = registry.borrow().stats();
    let warm_resources = resources.borrow().stats();
    let atlas = scene.image_atlas();
    let warm_entries = atlas.borrow().entry_count();
    let warm_version = atlas.borrow().texture_version();
    let warm_atlas_bytes = atlas.borrow().texture_data().len();
    assert_eq!(warm_cpu.parses, 1);
    assert_eq!(warm_cpu.rasterizations, 1);
    assert_eq!(warm_resources.bindings, 1);
    assert_eq!(warm_resources.failures, 0);
    assert_eq!(warm_resources.pending, 0);

    println!(
        "EUI icon CPU baseline: os={} arch={} debug_assertions={} icons={ICONS} \
         unique_sources=1 viewport={}x{} dpr={} scroll_range={range:.1} source_bytes={} \
         first_update_us={:.3}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(debug_assertions),
        VIEWPORT.x,
        VIEWPORT.y,
        scene.scale_factor(),
        SOURCE.len(),
        first_elapsed.as_secs_f64() * 1_000_000.0,
    );
    println!(
        "CPU only: update includes frame construction; render samples perform separate dirty scrolling. GPU uploads are not measured."
    );
    println!(
        "Scroll offsets are set through ScrollView before each timer; this does not benchmark input routing."
    );

    let mut update_times = Vec::with_capacity(SCROLL_FRAMES);
    let mut update_mesh_times = Vec::with_capacity(SCROLL_FRAMES);
    let mut render_times = Vec::with_capacity(SCROLL_FRAMES);
    let mut max_pending = 0;
    for index in 0..SCROLL_FRAMES {
        set_offset(&mut scene, scroll_id, offset_for_sample(index, range));
        let started = Instant::now();
        let frame = scene.update(VIEWPORT, UiInput::default());
        update_times.push(started.elapsed());
        update_mesh_times.push(frame.timings.mesh);
        assert!(
            frame.mesh_changed,
            "scroll sample reused an unchanged frame"
        );
        assert!(frame.mesh.vertices.iter().any(|vertex| vertex.mode == 5.0));
        max_pending = max_pending.max(resources.borrow().stats().pending);
        black_box(&frame.mesh);
    }
    for index in 0..SCROLL_FRAMES {
        set_offset(&mut scene, scroll_id, offset_for_sample(index, range));
        let started = Instant::now();
        let mesh = scene.render(VIEWPORT);
        render_times.push(started.elapsed());
        assert!(mesh.vertices.iter().any(|vertex| vertex.mode == 5.0));
        max_pending = max_pending.max(resources.borrow().stats().pending);
        black_box(&mesh);
    }
    report("scroll_update_total_cpu", &update_times);
    report("scroll_update_mesh_phase_cpu", &update_mesh_times);
    report("scroll_render_total_cpu", &render_times);

    let mut settle_frames = 0;
    while scene.needs_frame() && settle_frames < 120 {
        scene.update(
            VIEWPORT,
            UiInput {
                delta_seconds: 1.0 / 60.0,
                ..UiInput::default()
            },
        );
        settle_frames += 1;
    }
    assert!(
        !scene.needs_frame(),
        "warm scrolling must settle within a bounded number of frames"
    );
    let idle_mesh = scene.update(VIEWPORT, UiInput::default()).mesh;
    let mut idle_times = Vec::with_capacity(IDLE_FRAMES);
    for _ in 0..IDLE_FRAMES {
        let started = Instant::now();
        let idle = scene.update(VIEWPORT, UiInput::default());
        idle_times.push(started.elapsed());
        assert!(!idle.mesh_changed);
        assert!(Arc::ptr_eq(&idle_mesh, &idle.mesh));
        assert!(!scene.needs_frame());
        black_box(&idle.mesh);
    }
    report("warm_idle_update_cpu", &idle_times);

    let final_cpu = registry.borrow().stats();
    let final_resources = resources.borrow().stats();
    assert_eq!(
        final_cpu.parses, warm_cpu.parses,
        "hot scrolling reparsed the source"
    );
    assert_eq!(
        final_cpu.rasterizations, warm_cpu.rasterizations,
        "hot scrolling rasterized again"
    );
    assert_eq!(final_cpu.raster_bytes, warm_cpu.raster_bytes);
    assert_eq!(final_resources.bindings, warm_resources.bindings);
    assert_eq!(final_resources.atlas_bytes, warm_resources.atlas_bytes);
    assert_eq!(final_resources.failures, 0);
    assert_eq!(final_resources.pending, 0);
    assert_eq!(max_pending, 0);
    assert_eq!(
        atlas.borrow().entry_count(),
        warm_entries,
        "hot scrolling inserted an atlas entry"
    );
    assert_eq!(
        atlas.borrow().texture_version(),
        warm_version,
        "hot scrolling changed atlas pixels or mapping"
    );
    assert_eq!(atlas.borrow().texture_data().len(), warm_atlas_bytes);
    println!(
        "resources: parses={} rasterizations={} hot_parse_delta={} hot_raster_delta={} \
         cpu_source_accounted_bytes={} cpu_raster_bytes={} bindings={} icon_atlas_accounted_bytes={} \
         atlas_entries={} atlas_allocated_bytes={} hot_atlas_insert_delta=0 hot_atlas_version_changes=0 \
         pending={} failures={} settle_frames={settle_frames} needs_frame={}",
        final_cpu.parses,
        final_cpu.rasterizations,
        final_cpu.parses - warm_cpu.parses,
        final_cpu.rasterizations - warm_cpu.rasterizations,
        final_cpu.source_bytes,
        final_cpu.raster_bytes,
        final_resources.bindings,
        final_resources.atlas_bytes,
        warm_entries,
        warm_atlas_bytes,
        final_resources.pending,
        final_resources.failures,
        scene.needs_frame(),
    );
}
