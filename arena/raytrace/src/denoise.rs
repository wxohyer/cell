//! Native host library discovery and worker lifetime; filtering belongs to render.
use crate::tracer::TraceImage;
use render::pathtrace::denoise_oidn::{OidnBackend, OidnWorker};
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
            let mut paths = Vec::new();
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            paths.push(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target/oidn/oidn-2.5.1.arm64.macos/lib/libOpenImageDenoise.dylib"));
            #[cfg(target_os = "macos")]
            paths.push(PathBuf::from("/Applications/Blender.app/Contents/Resources/lib/libOpenImageDenoise.dylib"));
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
pub fn denoise(image: &TraceImage, cancel: &AtomicBool) -> Result<TraceImage, String> {
    if image.debug_mode != 0 {
        return Ok(image.clone());
    }
    thread_local! { static WORKER: RefCell<Option<OidnWorker>> = const { RefCell::new(None) }; }
    WORKER.with(|state| {
        let mut state = state.borrow_mut();
        if state.is_none() {
            *state = Some(backend_api()?.worker()?);
        }
        let result = state
            .as_mut()
            .expect("worker initialized")
            .denoise(image, cancel);
        // Failed commits may invalidate filter storage. Recreate the session next time.
        if result.is_err() {
            *state = None;
        }
        result
    })
}
