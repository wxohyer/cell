//! Reproducible L6 CPU samples; no window, GPU submission, or FPS claim.
//! Run: cargo bench --locked -p eui --bench layout_slots
//! Allocation counters include alloc/alloc_zeroed/realloc requests, not retained/RSS bytes.
use eui::{
    AnchorAxis, AnchorPanel, AnchorSlot, Button, FontAtlas, FontRole, LayoutLength, Renderer,
    SizeBox, UiRuntime, UiScene, Widget, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    time::Instant,
};

struct CountingAllocator;
static ENABLED: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
fn count(size: usize) {
    if ENABLED.load(Relaxed) {
        CALLS.fetch_add(1, Relaxed);
        BYTES.fetch_add(size as u64, Relaxed);
    }
}
// SAFETY: every operation forwards the original pointer/layout unchanged to System.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn samples(name: &str, warmup: usize, total: usize, mut run: impl FnMut(usize)) {
    let mut ns = Vec::with_capacity(total);
    let mut allocations = Vec::with_capacity(total);
    let mut bytes = Vec::with_capacity(total);
    for index in 0..warmup + total {
        CALLS.store(0, Relaxed);
        BYTES.store(0, Relaxed);
        ENABLED.store(true, Relaxed);
        let start = Instant::now();
        run(index);
        let elapsed = start.elapsed().as_nanos();
        ENABLED.store(false, Relaxed);
        if index >= warmup {
            ns.push(elapsed);
            allocations.push(CALLS.load(Relaxed));
            bytes.push(BYTES.load(Relaxed));
        }
    }
    ns.sort_unstable();
    allocations.sort_unstable();
    bytes.sort_unstable();
    println!(
        "{name},samples={total},p50_ns={},p95_ns={},alloc_calls_p50={},alloc_bytes_p50={}",
        ns[total / 2],
        ns[total * 95 / 100],
        allocations[total / 2],
        bytes[total / 2]
    );
}

fn slot(index: usize) -> AnchorSlot {
    let mut slot = AnchorSlot::default();
    slot.item.size.width = LayoutLength::Pixels(48.0);
    slot.item.size.height = LayoutLength::Pixels(18.0);
    slot.x = AnchorAxis::Point {
        at: 0.0,
        offset: (index % 40) as f32 * 50.0,
    };
    slot.y = AnchorAxis::Point {
        at: 0.0,
        offset: (index / 40) as f32 * 20.0,
    };
    slot
}

fn identities(widget: &dyn Widget, output: &mut Vec<(WidgetId, usize)>) {
    output.push((
        widget.id(),
        widget as *const dyn Widget as *const () as usize,
    ));
    widget.visit_children(&mut |child| identities(child, output));
}

fn main() {
    let total = std::env::var("EUI_BENCH_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120usize)
        .max(1);
    let warmup = std::env::var("EUI_BENCH_WARMUP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30usize);
    println!(
        "conditions: release={},arch={},os={},logical=2000x600,scale=1,system+bundled_fonts,warmup={warmup},samples={total},allocation_instrumentation=true",
        !cfg!(debug_assertions),
        std::env::consts::ARCH,
        std::env::consts::OS
    );
    let size = Vec2::new(2000.0, 600.0);
    for count in [100, 1_000] {
        let mut panel = AnchorPanel::new();
        for index in 0..count {
            panel.push(SizeBox::new(), slot(index)).unwrap();
        }
        samples(
            &format!("arrange_no_text/{count}"),
            warmup,
            total,
            |index| {
                panel
                    .arrange_checked(Rect::from_min_max(
                        Vec2::ZERO,
                        size + Vec2::new((index % 2) as f32, 0.0),
                    ))
                    .unwrap();
                black_box(panel.bounds());
            },
        );

        let mut font = FontAtlas::default();
        let text: Vec<_> = (0..count)
            .map(|i| format!("Layout 行 {i:04} e\u{301} measurement"))
            .collect();
        // Vary width for misses while keeping strings and glyphs fixed; no string allocation in timed path.
        for label in &text {
            black_box(font.measure_text_with_role(label, 14.0, Some(200.0), FontRole::Ui));
        }
        let cached_before = font.text_layout_cache_stats();
        samples(
            &format!("text_measure_cached/{count}"),
            warmup,
            total,
            |_| {
                for label in &text {
                    black_box(font.measure_text_with_role(label, 14.0, Some(200.0), FontRole::Ui));
                }
            },
        );
        let cached_after = font.text_layout_cache_stats();
        assert_eq!(cached_after.1, cached_before.1);
        let miss_before = cached_after;
        samples(
            &format!("text_measure_new_width/{count}"),
            warmup,
            total,
            |index| {
                for label in &text {
                    black_box(font.measure_text_with_role(
                        label,
                        14.0,
                        Some(210.0 + index as f32),
                        FontRole::Ui,
                    ));
                }
            },
        );
        let miss_after = font.text_layout_cache_stats();
        assert_eq!(
            miss_after.1 - miss_before.1,
            ((warmup + total) * count) as u64
        );
        println!(
            "text_cache/{count},warm_hits={},new_width_misses={}",
            cached_after.0 - cached_before.0,
            miss_after.1 - miss_before.1
        );
        let rectangles: Vec<_> = (0..count)
            .map(|index| {
                slot(index)
                    .resolve(Rect::from_min_max(Vec2::ZERO, size), Vec2::ZERO)
                    .unwrap()
            })
            .collect();
        samples(
            &format!("cpu_mesh_rectangles/{count}"),
            warmup,
            total,
            |_| {
                let mut renderer = Renderer::new(&mut font, None);
                for &rect in &rectangles {
                    renderer.draw_rect(rect, Some(Color32::from_rgb(50, 100, 150)), None);
                }
                black_box(renderer.into_mesh());
            },
        );

        let mut panel = AnchorPanel::new();
        let root_id = panel.id();
        let mut child_ids = Vec::with_capacity(count);
        for index in 0..count {
            child_ids.push(panel.push(Button::new("Go"), slot(index)).unwrap());
        }
        let mut scene = UiScene::new(panel);
        scene.set_root_slot_layout(true);
        let mut runtime = UiRuntime::new(scene);
        runtime.update(size);
        runtime.advance_time(1.0);
        runtime.update(size);
        let mut before = Vec::new();
        identities(runtime.scene().root(), &mut before);
        assert_eq!(before.len(), count + 1);
        samples(&format!("idle_frame/{count}"), warmup, total, |_| {
            let frame = runtime.update(size);
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.timings.mesh_rebuilt);
            black_box(frame);
        });
        samples(&format!("hover_frame/{count}"), warmup, total, |index| {
            runtime.pointer_moved(Vec2::new(if index % 2 == 0 { 4.0 } else { 54.0 }, 4.0));
            runtime.advance_time(1.0 / 60.0);
            let frame = runtime.update(size);
            assert_eq!(frame.timings.layout_passes, 0);
            black_box(frame);
        });
        let mut layout_ns = 0u128;
        let mut mesh_ns = 0u128;
        samples(
            &format!("slot_update_frame/{count}"),
            warmup,
            total,
            |index| {
                runtime
                    .scene_mut()
                    .with_widget_mut_preserving_structure(root_id, |widget| {
                        let panel = widget.as_any_mut().downcast_mut::<AnchorPanel>().unwrap();
                        let mut changed = slot(0);
                        changed.x = AnchorAxis::Point {
                            at: 0.0,
                            offset: 10.0 + (index % 20) as f32,
                        };
                        assert!(panel.set_slot(child_ids[0], changed).unwrap());
                    })
                    .unwrap();
                let frame = runtime.update(size);
                assert!(frame.timings.layout_passes > 0);
                if index >= warmup {
                    layout_ns += frame.timings.layout.as_nanos();
                    mesh_ns += frame.timings.mesh.as_nanos();
                }
                black_box(frame);
            },
        );
        let mut after = Vec::new();
        identities(runtime.scene().root(), &mut after);
        assert_eq!(
            before, after,
            "Slot updates must retain all widget IDs, order, and object addresses"
        );
        println!(
            "slot_update_components/{count},layout_mean_ns={},cpu_mesh_mean_ns={},stable_widget_ids_and_addresses={},idle_and_hover_layout_passes=0",
            layout_ns / total as u128,
            mesh_ns / total as u128,
            after.len()
        );
    }
}
