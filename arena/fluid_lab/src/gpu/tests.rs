use super::*;
use cell_fluid::Scene;
use std::time::{Duration, Instant};

#[test]
fn picking_matches_rendered_plane_after_orbit_and_zoom() {
    let sim = Simulation::new(128, Scene::Still).unwrap();
    let dry = Simulation::new(128, Scene::Inlet).unwrap();
    let mut camera = Camera::default();
    for aspect in [1.5, 0.5, 2.] {
        let [eye, f, r, u] = camera.pose(aspect);
        let d = Vec3::new(2., 1., 4.) - eye;
        let uv = Vec2::new(
            0.5 + 0.5 * d.dot(r) / (aspect * HALF_FOV_TAN * d.dot(f)),
            0.5 - 0.5 * d.dot(u) / (HALF_FOV_TAN * d.dot(f)),
        );
        let [x, z] = camera.pick(uv, aspect, &sim).unwrap();
        assert!((x - 2.).abs() < 0.0625 && (z - 4.).abs() < 0.0625);
        assert!(camera.pick(uv, aspect, &dry).is_none());
        camera.navigate(ViewportIntent::Orbit(Vec2::new(43., 24.)));
        camera.navigate(ViewportIntent::Zoom(Vec2::new(0., -40.)));
    }
}

fn wait(device: &wgpu::Device) {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn offscreen_water_is_visible_across_actual_grid_resolutions() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("Fluid Lab {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .unwrap();
    let device = Arc::new(device);
    let mut gpu = FluidGpu::new(device.clone());
    let (width, height) = (1024, 768);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fluid lab QA"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fluid lab readback"),
        size: (width * height * 4) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let readback = || {
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
            },
            target.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
        wait(&device);
        let bytes = slice.get_mapped_range().unwrap().to_vec();
        buffer.unmap();
        bytes
    };
    for n in [64, 128, 256] {
        let mut sim = Simulation::new(n, Scene::Ripples).unwrap();
        for _ in 0..24 {
            sim.step().unwrap();
        }
        let mut times = Vec::new();
        for i in 0..65 {
            let mut encoder = device.create_command_encoder(&Default::default());
            let start = Instant::now();
            gpu.encode(
                &mut encoder,
                &queue,
                &view,
                (width, height),
                &sim,
                Camera::default(),
                0,
            );
            let encoded = start.elapsed().as_secs_f64() * 1000.;
            queue.submit([encoder.finish()]);
            wait(&device);
            if i >= 5 {
                times.push([encoded, start.elapsed().as_secs_f64() * 1000.]);
            }
        }
        for (k, label) in ["pack+upload+encode", "pack through submit+wait"]
            .iter()
            .enumerate()
        {
            times.sort_by(|a, b| a[k].total_cmp(&b[k]));
            eprintln!(
                "{n}² {label} P50 {:.3}ms P95 {:.3}ms",
                times[29][k], times[56][k]
            );
        }
        let bytes = readback();
        let wet = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > 135 && p[0] < 120 && p[1] > 100)
            .count();
        assert!(
            wet > (width * height / 6) as usize,
            "only {wet} water pixels at {n}²"
        );
        // Time the CPU-side field packaging and write to the staging queue
        // separately. Submission is outside this interval so it is not a GPU timer.
        let grid = gpu.grid.as_mut().unwrap();
        let mut upload = Vec::new();
        for _ in 0..60 {
            let start = Instant::now();
            grid.upload(&sim, &queue);
            upload.push(start.elapsed().as_secs_f64() * 1000.);
            queue.submit([]);
            wait(&device);
        }
        upload.sort_by(f64::total_cmp);
        eprintln!(
            "{n}² pack+queue.write_texture P50 {:.3}ms P95 {:.3}ms",
            upload[29], upload[56]
        );
    }

    // One renderer is reused across replacements, with the same dimensions and tick.
    // Compare the central patch against the dry floor and the baffle top.
    let mut draw = |scene, mode| {
        let sim = Simulation::new(128, scene).unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        gpu.encode(
            &mut encoder,
            &queue,
            &view,
            (width, height),
            &sim,
            Camera::default(),
            mode,
        );
        queue.submit([encoder.finish()]);
        readback()
    };
    let surface = draw(Scene::Still, 0);
    let dry = draw(Scene::Inlet, 0);
    let wall = draw(Scene::Baffle, 0);
    let depth = draw(Scene::Dam, 1);
    let velocity = draw(Scene::Dam, 2);
    let grid = draw(Scene::Still, 3);
    let changed = |left: &[u8], right: &[u8]| {
        left.as_chunks::<4>()
            .0
            .iter()
            .zip(right.as_chunks::<4>().0.iter())
            .filter(|(a, b)| {
                a[0].abs_diff(b[0]) > 8 || a[1].abs_diff(b[1]) > 8 || a[2].abs_diff(b[2]) > 8
            })
            .count()
    };
    assert!(changed(&surface, &dry) > 100_000);
    assert!(changed(&surface, &grid) > 25_000);
    assert!(changed(&depth, &velocity) > 100_000);
    let metal = wall
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 190 && p[1] > 190 && p[2] > 190)
        .count();
    assert!(metal > 1_000, "only {metal} pixels in wall top");
}
