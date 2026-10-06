#![cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
use render::pathtrace::{denoise_oidn::OidnBackend, tracer::TraceImage};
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
        albedo: Some(vec![[0.8, 0.4, 0.2]; 512]),
        normals: Some(vec![[0., 0., 1.]; 512]),
        samples: vec![4; 512],
        invalid_samples: 0,
        debug_mode: 0,
        background_mode: 4,
    };
    for guided in [true, false, true] {
        image.albedo = guided.then(|| vec![[0.8, 0.4, 0.2]; 512]);
        image.normals = guided.then(|| vec![[0., 0., 1.]; 512]);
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
    assert!(worker.denoise(&image, &AtomicBool::new(true)).is_err());
    image.pixels[0][3] = 2.;
    assert!(worker.denoise(&image, &AtomicBool::new(false)).is_err());
    image.pixels[0][3] = 0.5;
    image.pixels[0][0] = f32::NAN;
    assert!(worker.denoise(&image, &AtomicBool::new(false)).is_err());
}
