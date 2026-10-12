//! Native host library discovery and worker lifetime; filtering belongs to render.
use crate::tracer::TraceImage;
use render::pathtrace::denoise_oidn::{OidnBackend, OidnOptions, OidnWorker};
use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{OnceLock, atomic::AtomicBool},
};

pub fn available() -> bool {
    backend_api().is_ok()
}
pub fn backend() -> Result<String, String> {
    backend_api().map(OidnBackend::identity)
}

fn backend_api() -> Result<&'static OidnBackend, String> {
    static API: OnceLock<Result<OidnBackend, String>> = OnceLock::new();
    API.get_or_init(|| {
        // An explicit override is authoritative; do not hide a broken installation.
        let candidates = if let Some(path) = std::env::var_os("RAYTRACE_OIDN_LIBRARY") {
            vec![PathBuf::from(path)]
        } else {
            let paths: Vec<PathBuf> = vec![
                #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("target/oidn/oidn-2.5.1.arm64.macos/lib/libOpenImageDenoise.dylib"),
                #[cfg(target_os = "macos")]
                PathBuf::from("/Applications/Blender.app/Contents/Resources/lib/libOpenImageDenoise.dylib"),
            ];
            let mut failures = Vec::new();
            for path in paths {
                match OidnBackend::load(&path) {
                    Ok(api) => return Ok(api),
                    Err(e) => failures.push(format!("{}: {e}", path.display())),
                }
            }
            return Err(format!("OIDN unavailable. Run arena/raytrace/scripts/setup-denoise.sh on Apple silicon, or set RAYTRACE_OIDN_LIBRARY to an OIDN 2 library and restart. {}", failures.join("; ")));
        };
        OidnBackend::load(&candidates[0])
    }).as_ref().map_err(Clone::clone)
}

/// The GUI and CLI call this only on their CPU worker, preserving cancellation/epoch checks.
pub fn denoise(
    image: &std::sync::Arc<TraceImage>,
    cancel: &AtomicBool,
) -> Result<std::sync::Arc<TraceImage>, String> {
    denoise_with_options(image, cancel, OidnOptions::default())
}
pub fn denoise_with_options(
    image: &std::sync::Arc<TraceImage>,
    cancel: &AtomicBool,
    options: OidnOptions,
) -> Result<std::sync::Arc<TraceImage>, String> {
    if image.debug_mode != 0 {
        return Ok(image.clone());
    }
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err("OIDN cancelled".into());
    }
    thread_local! { static WORKER: RefCell<Option<crate::cpu_budget::CpuOwned<OidnWorker>>> = const { RefCell::new(None) }; }
    WORKER.with(|state| {
        let mut state = state.borrow_mut();
        denoise_with_state(
            image,
            cancel,
            crate::cpu_budget::host_cpu_budget(),
            &mut state,
            options,
        )
    })
}

fn denoise_with_state(
    image: &std::sync::Arc<TraceImage>,
    cancel: &AtomicBool,
    budget: &crate::cpu_budget::CpuBudget,
    state: &mut Option<crate::cpu_budget::CpuOwned<OidnWorker>>,
    options: OidnOptions,
) -> Result<std::sync::Arc<TraceImage>, String> {
    if state.is_none() {
        let mut phase = budget
            .reserve(std::mem::size_of::<OidnWorker>())
            .map_err(|e| e.to_string())?;
        let worker = backend_api()?.worker()?;
        let bytes = worker.retained_buffer_bytes()?;
        *state = Some(phase.own(worker, bytes).map_err(|e| e.to_string())?);
    }
    let worker = state.as_ref().expect("worker initialized");
    let old_bytes = worker.lease().bytes();
    let next_bytes = worker.forecast_buffer_bytes(image)?;
    let growth = next_bytes != old_bytes;
    // A full next charge during growth keeps every old buffer live until
    // replacement is complete. No-growth calls retain the current lease.
    let output = crate::cpu_resources::add(
        image.cloned_layout_bytes()?,
        crate::cpu_resources::ARC_HEADER,
    )?;
    let mut phase = budget
        .reserve(crate::cpu_resources::add(
            output,
            if growth { next_bytes } else { 0 },
        )?)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        let worker = state.as_mut().expect("worker initialized");
        let image = worker.denoise_with_options(image, cancel, options)?;
        if let Some(stats) = worker.last_statistics() {
            eprintln!(
                "OIDN CPU: auxiliary_passes={} auxiliary_seconds={:.6} beauty_seconds={:.6}",
                stats.auxiliary_passes, stats.auxiliary_seconds, stats.beauty_seconds
            );
        }
        let retained = worker.retained_buffer_bytes()?;
        if growth {
            worker
                .recharge(&mut phase, retained)
                .map_err(|e| e.to_string())?;
        } else if retained != old_bytes {
            return Err("OIDN changed storage without admission".into());
        }
        crate::cpu_image::freeze(image, &mut phase)
    })();
    // Failed commits may invalidate filter storage. Recreate the session next time.
    if result.is_err() {
        *state = None;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cpu_budget::CpuBudget, cpu_image, cpu_resources::ARC_HEADER};
    use std::sync::Arc;

    #[test]
    #[ignore = "requires the native OIDN library selected by the Host"]
    fn native_storage_growth_and_image_aliases_keep_admitted_charges() {
        let budget = CpuBudget::new(2 * 1024 * 1024);
        let mut state = None;
        let mut retained = Vec::new();
        for (width, guided) in [(32, true), (16, false), (64, true), (32, true)] {
            let count = width as usize * 16;
            let raw = TraceImage {
                shadow_catcher: Some(vec![[1., 0.5, 0.5]; count]),
                width,
                height: 16,
                epoch: 41,
                pixels: vec![[0.8, 0.4, 0.2, 0.5]; count],
                albedo: guided.then(|| vec![[0.4, 0.2, 0.1]; count]),
                normals: guided.then(|| vec![[0., 0., 0.5]; count]),
                samples: vec![4; count],
                invalid_samples: 0,
                diagnostics: Default::default(),
                debug_mode: 0,
                background_mode: 4,
            };
            let mut phase = budget
                .reserve(raw.retained_layout_bytes().unwrap() + ARC_HEADER)
                .unwrap();
            let input = cpu_image::freeze(raw, &mut phase).unwrap();
            drop(phase);
            let output = denoise_with_state(
                &input,
                &AtomicBool::new(false),
                &budget,
                &mut state,
                OidnOptions {
                    prefilter_auxiliary: true,
                },
            )
            .unwrap();
            assert!(!Arc::ptr_eq(&input, &output));
            assert_eq!(output.samples, input.samples);
            assert_eq!(output.shadow_catcher, input.shadow_catcher);
            assert!(
                output
                    .pixels
                    .iter()
                    .all(|p| p[3] == 0.5 && p.iter().all(|v| v.is_finite()))
            );
            retained.push(output);
            drop(input);
            let worker = state.as_ref().unwrap();
            assert_eq!(
                worker.lease().bytes(),
                worker.retained_buffer_bytes().unwrap()
            );
            assert_eq!(
                budget.stats().unwrap().used,
                worker.lease().bytes()
                    + retained
                        .iter()
                        .map(|v| v.retained_layout_bytes().unwrap() + ARC_HEADER)
                        .sum::<usize>()
            );
        }
        let hold = budget
            .reserve(budget.stats().unwrap().limit - budget.stats().unwrap().used)
            .unwrap();
        let old = retained.last().unwrap().clone();
        let charged = budget.stats().unwrap().used;
        assert!(
            denoise_with_state(
                &old,
                &AtomicBool::new(false),
                &budget,
                &mut state,
                OidnOptions::default()
            )
            .is_err()
        );
        assert_eq!(budget.stats().unwrap().used, charged);
        assert!(Arc::ptr_eq(&old, retained.last().unwrap()));
        drop(hold);
        drop((retained, old, state));
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
