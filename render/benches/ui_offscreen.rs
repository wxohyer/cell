#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{sync::Arc, time::Duration};

    use cell_graphics::{UiMesh, UiMeshBuilder};
    use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
    use math::{Color32, Rect, Vec2};
    use render::{RenderContext, UiMeshRenderer};
    use wgpu::{
        Color, DeviceDescriptor, InstanceDescriptor, RequestAdapterOptions, TextureFormat,
        TextureUsages,
    };

    const PRIMITIVE_COUNTS: [usize; 3] = [1_000, 10_000, 100_000];
    const TARGET_WIDTH: u32 = 1920;
    const TARGET_HEIGHT: u32 = 1080;
    const GPU_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

    struct OffscreenRenderer {
        context: RenderContext<'static>,
        renderer: UiMeshRenderer,
        target_view: wgpu::TextureView,
    }

    impl OffscreenRenderer {
        async fn new() -> Self {
            let instance = Arc::new(wgpu::Instance::new(
                InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = match instance
                .request_adapter(&RequestAdapterOptions {
                    apply_limit_buckets: false,
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                })
                .await
            {
                Ok(adapter) => adapter,
                Err(_) => instance
                    .request_adapter(&RequestAdapterOptions {
                        apply_limit_buckets: false,
                        force_fallback_adapter: true,
                        ..RequestAdapterOptions::default()
                    })
                    .await
                    .expect("offscreen benchmark requires a wgpu adapter"),
            };
            let required_limits =
                wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
            let (device, queue) = adapter
                .request_device(&DeviceDescriptor {
                    label: Some("render.benchmark.device"),
                    required_limits,
                    ..DeviceDescriptor::default()
                })
                .await
                .expect("offscreen benchmark requires a wgpu device");
            let context = RenderContext::new(instance, device, queue, None, None);
            let format = TextureFormat::Rgba8UnormSrgb;
            let renderer = UiMeshRenderer::new_with_format(&context, format);
            let target = context.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("render.benchmark.target"),
                size: wgpu::Extent3d {
                    width: TARGET_WIDTH,
                    height: TARGET_HEIGHT,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
            Self {
                context,
                renderer,
                target_view,
            }
        }

        fn render_and_wait(&self) {
            self.renderer
                .render_to_view(&self.context, &self.target_view, Color::BLACK);
            self.context
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(GPU_WAIT_TIMEOUT),
                })
                .expect("offscreen benchmark GPU wait failed");
        }
    }

    fn mesh_with_rectangles(count: usize) -> UiMesh {
        let mut builder = UiMeshBuilder::new();
        for index in 0..count {
            let column = index % 160;
            let row = (index / 160) % 90;
            let min = Vec2::new(column as f32 * 12.0, row as f32 * 12.0);
            builder.add_rect(
                Rect::from_min_max(min, min + Vec2::new(10.0, 10.0)),
                Some(Color32::from_rgb(54, 132, 194)),
                None,
            );
        }
        builder.finish()
    }

    fn bench_render_reuse(criterion: &mut Criterion) {
        let mut state = pollster::block_on(OffscreenRenderer::new());
        let mut group = criterion.benchmark_group("render/ui_offscreen_reuse");
        group.sample_size(20);
        for primitive_count in PRIMITIVE_COUNTS {
            let mesh = mesh_with_rectangles(primitive_count);
            state.renderer.upload_mesh(&state.context, &mesh);
            state.render_and_wait();
            group.throughput(Throughput::Elements(primitive_count as u64));
            group.bench_function(BenchmarkId::from_parameter(primitive_count), |bencher| {
                bencher.iter(|| state.render_and_wait());
            });
        }
        group.finish();
    }

    fn bench_upload_and_render(criterion: &mut Criterion) {
        let mut state = pollster::block_on(OffscreenRenderer::new());
        let mut group = criterion.benchmark_group("render/ui_offscreen_upload_render");
        group.sample_size(20);
        for primitive_count in PRIMITIVE_COUNTS {
            let mesh = mesh_with_rectangles(primitive_count);
            group.throughput(Throughput::Elements(primitive_count as u64));
            group.bench_function(BenchmarkId::from_parameter(primitive_count), |bencher| {
                bencher.iter(|| {
                    state.renderer.upload_mesh(&state.context, &mesh);
                    state.render_and_wait();
                });
            });
        }
        group.finish();
    }

    criterion_group!(ui_offscreen, bench_render_reuse, bench_upload_and_render);
    criterion_main!(ui_offscreen);

    pub(super) fn run() {
        main();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::run();
}

// This blocking GPU benchmark is Native-only. The empty WASM entry satisfies
// all-target compilation; it does not run or measure a browser benchmark.
#[cfg(target_arch = "wasm32")]
fn main() {}
