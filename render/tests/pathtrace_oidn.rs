#![cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
use render::pathtrace::{
    denoise_oidn::{OidnBackend, OidnOptions},
    tracer::TraceImage,
};
use std::sync::atomic::AtomicBool;
#[test]
fn missing_library_is_an_explicit_optional_backend_failure() {
    assert!(OidnBackend::load("/missing/cell/oidn/backend").is_err());
}
#[test]
#[ignore = "requires OIDN 2: set CELL_TEST_OIDN_LIBRARY to the actual native library"]
fn native_worker_reuses_storage_preserves_coverage_and_checks_cancellation() {
    let library = std::env::var_os("CELL_TEST_OIDN_LIBRARY").expect("explicit OIDN library");
    let backend = OidnBackend::load(library).unwrap();
    let mut worker = backend.worker().unwrap();
    let mut image = TraceImage {
        shadow_catcher: Some(vec![[1., 0.5, 0.5]; 512]),
        width: 32,
        height: 16,
        epoch: 41,
        pixels: vec![[0.8, 0.4, 0.2, 0.5]; 512],
        albedo: Some(vec![[0.4, 0.2, 0.1]; 512]),
        normals: Some(vec![[0., 0., 0.5]; 512]),
        samples: vec![4; 512],
        invalid_samples: 0,
        diagnostics: Default::default(),
        debug_mode: 0,
        background_mode: 4,
    };
    for guided in [true, false, true] {
        image.albedo = guided.then(|| vec![[0.4, 0.2, 0.1]; 512]);
        image.normals = guided.then(|| vec![[0., 0., 0.5]; 512]);
        let forecast = worker.forecast_buffer_bytes(&image).unwrap();
        let result = worker.denoise(&image, &AtomicBool::new(false)).unwrap();
        assert_eq!(worker.retained_buffer_bytes().unwrap(), forecast);
        assert_eq!(result.epoch, 41);
        assert_eq!(result.samples, image.samples);
        assert_eq!(result.shadow_catcher, image.shadow_catcher);
        assert!(
            result
                .pixels
                .iter()
                .all(|pixel| pixel[3] == 0.5 && pixel.iter().all(|v| v.is_finite()))
        );
    }
    let retained = worker.retained_buffer_bytes().unwrap();
    image.width = 16;
    image.pixels.truncate(256);
    image.samples.truncate(256);
    image.shadow_catcher.as_mut().unwrap().truncate(256);
    image.albedo.as_mut().unwrap().truncate(256);
    image.normals.as_mut().unwrap().truncate(256);
    assert_eq!(worker.forecast_buffer_bytes(&image).unwrap(), retained);
    worker.denoise(&image, &AtomicBool::new(false)).unwrap();
    assert_eq!(worker.retained_buffer_bytes().unwrap(), retained);
    for coverage in [0., 1e-8, 1.] {
        image
            .pixels
            .fill([0.8 * coverage, 0.4 * coverage, 0.2 * coverage, coverage]);
        image
            .albedo
            .as_mut()
            .unwrap()
            .fill([0.8 * coverage, 0.4 * coverage, 0.2 * coverage]);
        image.normals.as_mut().unwrap().fill([0., 0., coverage]);
        let receiver = (1. - coverage) * 0.5;
        image
            .shadow_catcher
            .as_mut()
            .unwrap()
            .fill(if receiver == 0. {
                [0.; 3]
            } else {
                [1., 0.5, receiver]
            });
        let output = worker
            .denoise_with_options(
                &image,
                &AtomicBool::new(false),
                OidnOptions {
                    prefilter_auxiliary: true,
                },
            )
            .unwrap();
        assert_eq!(output.albedo, image.albedo);
        assert_eq!(output.normals, image.normals);
        assert_eq!(output.shadow_catcher, image.shadow_catcher);
        assert!(
            output
                .pixels
                .iter()
                .all(|p| p[3] == coverage && p.iter().all(|v| v.is_finite()))
        );
        if coverage == 0. {
            assert!(output.pixels.iter().all(|p| p[..3] == [0.; 3]));
        }
    }
    image.pixels.fill([0.8, 0.4, 0.2, 0.5]);
    image.albedo.as_mut().unwrap().fill([0.4, 0.2, 0.1]);
    image.normals.as_mut().unwrap().fill([0., 0., 0.5]);
    image.shadow_catcher.as_mut().unwrap().fill([1., 0.5, 0.5]);
    assert!(worker.denoise(&image, &AtomicBool::new(true)).is_err());
    image.pixels[0][3] = 2.;
    assert!(worker.denoise(&image, &AtomicBool::new(false)).is_err());
    image.pixels[0][3] = 0.5;
    image.pixels[0][0] = f32::NAN;
    assert!(worker.denoise(&image, &AtomicBool::new(false)).is_err());
}

#[test]
#[ignore = "requires OIDN 2: set CELL_TEST_OIDN_LIBRARY to the actual native library"]
fn native_prefilter_mode_size_and_guide_changes_match_fresh_workers() {
    let backend = OidnBackend::load(std::env::var_os("CELL_TEST_OIDN_LIBRARY").unwrap()).unwrap();
    let mut worker = backend.worker().unwrap();
    for (width, guides, prefilter) in [
        (16, 2, false),
        (16, 2, true),
        (16, 2, false),
        (64, 2, true),
        (16, 1, true),
        (64, 0, true),
        (16, 3, true),
        (16, 2, true),
    ] {
        let count = width as usize * 16;
        let coverage = 0.5;
        let image = TraceImage {
            shadow_catcher: Some(vec![[1., 0.5, 0.5]; count]),
            width,
            height: 16,
            epoch: 41,
            pixels: (0..count)
                .map(|i| [if i % 3 == 0 { 0.7 } else { 0.3 }, 0.2, 0.1, coverage])
                .collect(),
            albedo: (guides == 1 || guides == 2).then(|| {
                (0..count)
                    .map(|i| [if i % 3 == 0 { 0.4 } else { 0.2 }, 0.2, 0.1])
                    .collect()
            }),
            normals: (guides > 1).then(|| vec![[0., 0., coverage]; count]),
            samples: vec![4; count],
            invalid_samples: 0,
            diagnostics: Default::default(),
            debug_mode: 0,
            background_mode: 4,
        };
        let options = OidnOptions {
            prefilter_auxiliary: prefilter,
        };
        let forecast = worker.forecast_buffer_bytes(&image).unwrap();
        let result = worker
            .denoise_with_options(&image, &AtomicBool::new(false), options)
            .unwrap();
        assert_eq!(
            worker.last_statistics().unwrap().auxiliary_passes,
            if prefilter && guides != 3 { guides } else { 0 }
        );
        let fresh = backend
            .worker()
            .unwrap()
            .denoise_with_options(&image, &AtomicBool::new(false), options)
            .unwrap();
        assert_eq!(worker.retained_buffer_bytes().unwrap(), forecast);
        assert_eq!(result.pixels, fresh.pixels);
        assert_eq!(result.albedo, image.albedo);
        assert_eq!(result.normals, image.normals);
        assert_eq!(result.samples, image.samples);
        assert_eq!(result.shadow_catcher, image.shadow_catcher);
        let mut invalid = image.clone();
        invalid.pixels[0][0] = f32::NAN;
        assert!(
            worker
                .denoise_with_options(&invalid, &AtomicBool::new(false), options)
                .is_err()
        );
        let recovered = worker
            .denoise_with_options(&image, &AtomicBool::new(false), options)
            .unwrap();
        assert_eq!(recovered.pixels, fresh.pixels);
    }
}

#[test]
#[ignore = "requires OIDN and CELL_TEST_TRACE_CAPTURE pointing to 256x256 actual raw NPY capture"]
fn native_prefilter_cold_and_reused_worker_pass_timings() {
    let path = std::path::PathBuf::from(std::env::var_os("CELL_TEST_TRACE_CAPTURE").unwrap());
    let read = |name: &str, channels: usize| {
        let bytes = std::fs::read(path.join(name)).unwrap();
        assert_eq!(&bytes[..8], b"\x93NUMPY\x01\x00");
        let offset = 10 + usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        let header = std::str::from_utf8(&bytes[10..offset]).unwrap();
        assert!(header.contains("'<f4'"));
        assert!(header.contains("'fortran_order': False"));
        assert!(header.contains(&format!("(256, 256, {channels})")));
        assert_eq!(bytes.len() - offset, 256 * 256 * channels * 4);
        bytes[offset..]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect::<Vec<_>>()
    };
    let color = read("beauty-rgba.npy", 4);
    let albedo = read("albedo-rgb.npy", 3);
    let normal = read("normal-rgb.npy", 3);
    let image = TraceImage {
        width: 256,
        height: 256,
        epoch: 5,
        pixels: color
            .chunks_exact(4)
            .map(|p| p.try_into().unwrap())
            .collect(),
        albedo: Some(
            albedo
                .chunks_exact(3)
                .map(|p| p.try_into().unwrap())
                .collect(),
        ),
        normals: Some(
            normal
                .chunks_exact(3)
                .map(|p| p.try_into().unwrap())
                .collect(),
        ),
        samples: vec![16; 256 * 256],
        invalid_samples: 0,
        diagnostics: Default::default(),
        debug_mode: 0,
        background_mode: 4,
        shadow_catcher: None,
    };
    let backend = OidnBackend::load(std::env::var_os("CELL_TEST_OIDN_LIBRARY").unwrap()).unwrap();
    for prefilter in [false, true] {
        let mut worker = backend.worker().unwrap();
        let mut first = None;
        for iteration in 0..=5 {
            let start = std::time::Instant::now();
            let result = worker
                .denoise_with_options(
                    &image,
                    &AtomicBool::new(false),
                    OidnOptions {
                        prefilter_auxiliary: prefilter,
                    },
                )
                .unwrap();
            let elapsed = start.elapsed().as_secs_f64();
            if let Some(expected) = &first {
                assert_eq!(&result.pixels, expected);
            } else {
                first = Some(result.pixels);
            }
            let stats = worker.last_statistics().unwrap();
            println!(
                "OIDN_BENCH prefilter={prefilter} iteration={iteration} wall_seconds={elapsed:.6} auxiliary_passes={} auxiliary_seconds={:.6} beauty_seconds={:.6}",
                stats.auxiliary_passes, stats.auxiliary_seconds, stats.beauty_seconds
            );
        }
    }
}
