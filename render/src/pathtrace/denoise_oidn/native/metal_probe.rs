//! Exercise the production adapter on an isolated wgpu Metal queue.
use super::*;
use std::{
    fs::File,
    io::{Read, Write},
    time::{Duration, Instant},
};

const W: usize = 960;
const H: usize = 600;
const N: usize = W * H;
const SIZE: [u32; 2] = [W as u32, H as u32];

fn gpu() -> (wgpu::Device, wgpu::Queue) {
    pollster::block_on(async {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::METAL;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap()
    })
}

fn frame(root: &Path, tag: &str, spp: u32) -> TraceImage {
    let read = |suffix: &str, dst: &mut [u8]| {
        let path = root.join(tag).join(format!("{W}x{H}_{spp}spp{suffix}"));
        let mut file = File::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(file.metadata().unwrap().len(), dst.len() as u64);
        file.read_exact(dst).unwrap();
    };
    let mut pixels = vec![[0.; 4]; N];
    let mut albedo = vec![[0.; 3]; N];
    let mut normals = vec![[0.; 3]; N];
    read(".rgba32f", bytemuck::cast_slice_mut(&mut pixels));
    read("_albedo.bin", bytemuck::cast_slice_mut(&mut albedo));
    read("_normal.bin", bytemuck::cast_slice_mut(&mut normals));
    TraceImage {
        width: W as u32,
        height: H as u32,
        pixels,
        albedo: Some(albedo),
        normals: Some(normals),
        samples: vec![spp; N],
        shadow_catcher: None,
        background_mode: 4,
        epoch: 1,
        debug_mode: 0,
        invalid_samples: 0,
        diagnostics: Default::default(),
    }
}

fn compare(raw: &TraceImage, cpu: &TraceImage, gpu: &TraceImage) -> (f64, f32) {
    for out in [cpu, gpu] {
        assert_eq!(out.samples, raw.samples);
        assert_eq!(out.epoch, raw.epoch);
        assert_eq!(out.pixels.len(), N);
        assert!(out.albedo.is_none() && out.normals.is_none());
    }
    let mut sum = 0.;
    let mut peak = 0.0f32;
    for ((p, c), g) in raw.pixels.iter().zip(&cpu.pixels).zip(&gpu.pixels) {
        assert_eq!(p[3].to_bits(), c[3].to_bits());
        assert_eq!(p[3].to_bits(), g[3].to_bits());
        for i in 0..3 {
            let d = (c[i] - g[i]).abs();
            assert!(d.is_finite());
            sum += d as f64;
            peak = peak.max(d);
        }
    }
    let mae = sum / (N * 3) as f64;
    // Loose regression guard for these fixtures, not a bit-exact backend contract.
    assert!(
        mae < 0.001 && peak < 0.1,
        "linear RGB MAE {mae}, peak {peak}"
    );
    (mae, peak)
}

#[test]
#[ignore = "requires Apple Silicon, CELL_OIDN_LIBRARY and CELL_OIDN_FRAMES"]
fn compare_metal_viewport() {
    let root = PathBuf::from(std::env::var_os("CELL_OIDN_FRAMES").unwrap());
    let output = std::env::var_os("CELL_OIDN_OUTPUT").map(PathBuf::from);
    if let Some(path) = &output {
        std::fs::create_dir(path).unwrap();
    }
    let backend = OidnBackend::load(std::env::var_os("CELL_OIDN_LIBRARY").unwrap()).unwrap();
    let (_device, queue) = gpu();
    let start = Instant::now();
    let mut metal = backend.metal_viewport(&queue, SIZE).unwrap();
    println!(
        "metal_setup_ms {:.3}",
        start.elapsed().as_secs_f64() * 1000.
    );
    let cancel = AtomicBool::new(false);
    for round in 0..4 {
        for model in ["rock", "wood", "engine"] {
            for sky in ["lebombo", "forest_slope", "venice_sunset"] {
                let tag = format!("{model}-{sky}");
                for spp in [16, 64] {
                    let raw = frame(&root, &tag, spp);
                    let cpu = || {
                        let image = raw.clone();
                        let t = Instant::now();
                        let out = backend.denoise_viewport(image, &cancel).unwrap();
                        (out, t.elapsed().as_secs_f64() * 1000.)
                    };
                    let mut gpu = || {
                        let mut image = raw.clone();
                        let t = Instant::now();
                        metal.denoise(&mut image, &cancel).unwrap();
                        (image, t.elapsed().as_secs_f64() * 1000.)
                    };
                    let ((a, tc), (b, tg)) = if round % 2 == 0 {
                        (cpu(), gpu())
                    } else {
                        let g = gpu();
                        (cpu(), g)
                    };
                    let (mae, peak) = compare(&raw, &a, &b);
                    if round == 0
                        && let Some(path) = &output
                    {
                        let file = path.join(format!("{tag}-{spp}.rgba32f"));
                        File::create_new(file)
                            .unwrap()
                            .write_all(bytemuck::cast_slice(&b.pixels))
                            .unwrap();
                    }
                    println!("pair {round} {tag} {spp} {tc:.3} {tg:.3} {mae:.8} {peak:.8}");
                }
            }
        }
    }
}

#[test]
#[ignore = "requires Apple Silicon and CELL_OIDN_LIBRARY"]
fn metal_cancellation_and_reuse() {
    let backend = OidnBackend::load(std::env::var_os("CELL_OIDN_LIBRARY").unwrap()).unwrap();
    let (_device, queue) = gpu();
    let mut metal = backend.metal_viewport(&queue, SIZE).unwrap();
    let cancel = AtomicBool::new(false);
    // Keep this regression runnable without the external comparison frames.
    let mut raw = TraceImage {
        width: W as u32,
        height: H as u32,
        epoch: 1,
        debug_mode: 0,
        background_mode: 4,
        pixels: vec![[0.25, 0.125, 0.0625, 0.5]; N],
        samples: vec![16; N],
        albedo: Some(vec![[0.4, 0.2, 0.1]; N]),
        normals: Some(vec![[0., 0., 0.5]; N]),
        shadow_catcher: None,
        invalid_samples: 0,
        diagnostics: Default::default(),
    };
    metal.warm(&cancel).unwrap();
    let mut warm = raw.clone();
    metal.denoise(&mut warm, &cancel).unwrap();
    raw.epoch += 1;
    for pixel in &mut raw.pixels[..N / 2] {
        pixel.swap(0, 2);
    }
    let mut snapshot = raw.clone();
    assert!(
        metal
            .denoise(&mut snapshot, &AtomicBool::new(true))
            .is_err()
    );
    let sent = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = &cancel;
        let timer = scope.spawn(move || {
            rx.recv().unwrap();
            std::thread::sleep(Duration::from_millis(5));
            stop.store(true, Ordering::Release);
            Instant::now()
        });
        let result = metal.denoise_with_ready(&mut snapshot, &cancel, move || tx.send(()).unwrap());
        let error = result.unwrap_err();
        assert!(
            error == "OIDN cancelled" || error.contains("failed (6)"),
            "{error}"
        );
        timer.join().unwrap()
    });
    println!(
        "cancel_return_ms {:.3}",
        sent.elapsed().as_secs_f64() * 1000.
    );
    cancel.store(false, Ordering::Release);
    assert_eq!(snapshot.pixels, raw.pixels);
    assert_eq!(snapshot.albedo, raw.albedo);
    assert_eq!(snapshot.normals, raw.normals);
    let mut recovered = snapshot;
    metal.denoise(&mut recovered, &cancel).unwrap();
    let cpu = backend.denoise_viewport(raw.clone(), &cancel).unwrap();
    assert_ne!(warm.pixels[N / 4], recovered.pixels[N / 4]);
    let (mae, peak) = compare(&raw, &cpu, &recovered);
    println!("recovered {mae:.8} {peak:.8}");
}
