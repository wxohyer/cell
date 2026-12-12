//! Isolated OIDN 2 benchmark. Never create a second GPU queue in the editor.
use super::*;
use std::{
    fs::File,
    io::{Read, Write},
    ptr,
    time::{Duration, Instant},
};

const METAL: c_int = 5;
const FLOAT3: c_int = 3;
const W: usize = 960;
const H: usize = 600;
const N: usize = W * H;
const RGBA: usize = N * 16;
const RGB: usize = N * 12;
const BYTES: usize = RGBA + 2 * RGB;

type SetBufferImage =
    unsafe extern "C" fn(Handle, *const c_char, Handle, c_int, usize, usize, usize, usize, usize);

// One fixed-size SDK allocation for the whole run. The two guides are packed
// Float3, while beauty aliases output with a fourth lane reserved for alpha.
struct Metal<'a> {
    api: &'a Api,
    device: Handle,
    filter: Handle,
    buffer: Handle,
    release: unsafe extern "C" fn(Handle),
    write: unsafe extern "C" fn(Handle, usize, usize, *const c_void),
    read: unsafe extern "C" fn(Handle, usize, usize, *mut c_void),
}

impl Drop for Metal<'_> {
    fn drop(&mut self) {
        // SAFETY: all transfers and filter calls are synchronous. Drop bindings
        // first, including on partial construction, cancellation and failure.
        unsafe {
            if !self.filter.is_null() {
                (self.api.release_filter)(self.filter);
            }
            if !self.buffer.is_null() {
                (self.release)(self.buffer);
            }
            if !self.device.is_null() {
                (self.api.release_device)(self.device);
            }
        }
    }
}

impl<'a> Metal<'a> {
    fn new(api: &'a Api) -> Result<Self, String> {
        // SAFETY: the caller supplies the trusted OIDN 2 library. The additional
        // symbols use its C ABI and cannot outlive the borrowed API.
        unsafe {
            let lib = &api._library;
            macro_rules! symbol {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes())
                        .map_err(|e| e.to_string())?
                };
            }
            let allocate: unsafe extern "C" fn(Handle, usize) -> Handle = symbol!("oidnNewBuffer");
            let bind: SetBufferImage = symbol!("oidnSetFilterImage");
            let device_int: unsafe extern "C" fn(Handle, *const c_char) -> c_int =
                symbol!("oidnGetDeviceInt");
            let mut m = Self {
                api,
                release: symbol!("oidnReleaseBuffer"),
                write: symbol!("oidnWriteBuffer"),
                read: symbol!("oidnReadBuffer"),
                device: (api.new_device)(METAL),
                filter: ptr::null_mut(),
                buffer: ptr::null_mut(),
            };
            let d = m.device;
            api.check(d, "create Metal device")?;
            if d.is_null() {
                return Err("Metal device unavailable".into());
            }
            (api.commit_device)(d);
            api.check(d, "commit Metal device")?;
            let ty = device_int(d, c"type".as_ptr());
            api.check(d, "query Metal device")?;
            if ty != METAL {
                return Err("unexpected OIDN device".into());
            }
            m.buffer = allocate(d, BYTES);
            api.check(d, "allocate Metal buffer")?;
            if m.buffer.is_null() {
                return Err("missing Metal buffer".into());
            }
            m.filter = (api.new_filter)(d, c"RT".as_ptr());
            api.check(d, "create Metal RT")?;
            if m.filter.is_null() {
                return Err("missing Metal filter".into());
            }
            (api.set_bool)(m.filter, c"hdr".as_ptr(), true);
            for (name, offset, stride) in [
                (c"color", 0, 16),
                (c"output", 0, 16),
                (c"albedo", RGBA, 12),
                (c"normal", RGBA + RGB, 12),
            ] {
                bind(
                    m.filter,
                    name.as_ptr(),
                    m.buffer,
                    FLOAT3,
                    W,
                    H,
                    offset,
                    stride,
                    0,
                );
            }
            api.check(d, "bind Metal images")?;
            (api.commit_filter)(m.filter);
            api.check(d, "commit Metal RT")?;
            Ok(m)
        }
    }

    fn denoise(
        &mut self,
        mut image: TraceImage,
        cancel: &AtomicBool,
        ready: impl FnOnce(),
    ) -> Result<TraceImage, String> {
        check_cancelled(cancel)?;
        image.validate_diagnostics()?;
        assert_eq!(
            (image.width, image.height, image.background_mode),
            (W as u32, H as u32, 4)
        );
        assert_eq!(validate_snapshot(&image, cancel)?, N);
        let mut albedo = image.albedo.take().unwrap();
        let mut normals = image.normals.take().unwrap();
        assert_eq!((albedo.len(), normals.len()), (N, N));
        prepare_viewport(
            &mut image.pixels,
            Some(&mut albedo),
            Some(&mut normals),
            true,
            cancel,
        )?;
        for (offset, bytes) in [
            (0, bytemuck::cast_slice::<_, u8>(&image.pixels)),
            (RGBA, bytemuck::cast_slice(&albedo)),
            (RGBA + RGB, bytemuck::cast_slice(&normals)),
        ] {
            check_cancelled(cancel)?;
            // SAFETY: exact plane lengths checked above. OIDN copies synchronously.
            unsafe { (self.write)(self.buffer, offset, bytes.len(), bytes.as_ptr().cast()) };
            self.api.check(self.device, "write Metal plane")?;
        }
        ready();
        execute(
            self.api,
            self.device,
            self.filter,
            cancel,
            false,
            "Metal RT",
        )?;
        // SAFETY: N RGBA pixels match the first RGBA bytes of the buffer.
        unsafe { (self.read)(self.buffer, 0, RGBA, image.pixels.as_mut_ptr().cast()) };
        self.api.check(self.device, "read Metal beauty")?;
        for pixel in &mut image.pixels {
            let [r, g, b, _] = *pixel;
            store_color(pixel, [r, g, b], true)?;
        }
        check_cancelled(cancel)?;
        Ok(image)
    }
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
    let start = Instant::now();
    let mut metal = Metal::new(&backend.api).unwrap();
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
                        let image = raw.clone();
                        let t = Instant::now();
                        let out = metal.denoise(image, &cancel, || {}).unwrap();
                        (out, t.elapsed().as_secs_f64() * 1000.)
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
    let mut metal = Metal::new(&backend.api).unwrap();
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
    let warm = metal.denoise(raw.clone(), &cancel, || {}).unwrap();
    raw.epoch += 1;
    for pixel in &mut raw.pixels[..N / 2] {
        pixel.swap(0, 2);
    }
    assert!(
        metal
            .denoise(raw.clone(), &AtomicBool::new(true), || panic!(
                "pre-cancelled"
            ))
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
        let result = metal.denoise(raw.clone(), &cancel, move || tx.send(()).unwrap());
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
    let recovered = metal.denoise(raw.clone(), &cancel, || {}).unwrap();
    let cpu = backend.denoise_viewport(raw.clone(), &cancel).unwrap();
    assert_ne!(warm.pixels[N / 4], recovered.pixels[N / 4]);
    let (mae, peak) = compare(&raw, &cpu, &recovered);
    println!("recovered {mae:.8} {peak:.8}");
}
