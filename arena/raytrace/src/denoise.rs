//! Optional native OIDN CPU snapshot denoising. No work is performed on the render thread.
//!
//! The caller owns the worker, cancellation and generation checks. OIDN is deliberately
//! loaded at runtime so a missing installation never prevents the renderer from starting.
use crate::tracer::TraceImage;
use std::sync::atomic::AtomicBool;

/// Whether a library with all required OIDN symbols can be loaded (not a device probe).
pub fn available() -> bool {
    backend().is_ok()
}

/// Human-readable backend/library identity, or an actionable loading error.
pub fn backend() -> Result<String, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        native::api().map(|api| format!("Open Image Denoise · CPU · {}", api.path.display()))
    }
    #[cfg(target_arch = "wasm32")]
    Err("Open Image Denoise CPU snapshots require a native host".into())
}

/// Denoise one completed linear HDR snapshot; preserve its sample metadata and coverage.
///
/// Call on a dedicated worker. Device, filter and RGB allocations are reused on that
/// thread. Cancellation is best effort inside OIDN and is checked again before publication.
pub fn denoise(image: &TraceImage, cancel: &AtomicBool) -> Result<TraceImage, String> {
    if image.debug_mode != 0 {
        return Ok(image.clone());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        native::denoise(image, cancel)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = cancel;
        Err("Open Image Denoise CPU snapshots require a native host".into())
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use libloading::Library;
    use std::{
        cell::RefCell,
        ffi::{CStr, c_char, c_int, c_void},
        path::PathBuf,
        sync::{Arc, OnceLock, atomic::Ordering},
    };

    type Handle = *mut c_void;
    type Progress = unsafe extern "C" fn(*mut c_void, f64) -> bool;
    type SetImage = unsafe extern "C" fn(
        Handle,
        *const c_char,
        *mut c_void,
        c_int,
        usize,
        usize,
        usize,
        usize,
        usize,
    );

    pub(super) struct Api {
        // This owner must outlive every symbol, filter and device.
        _library: Library,
        pub path: PathBuf,
        new_device: unsafe extern "C" fn(c_int) -> Handle,
        set_device_int: unsafe extern "C" fn(Handle, *const c_char, c_int),
        commit_device: unsafe extern "C" fn(Handle),
        release_device: unsafe extern "C" fn(Handle),
        get_error: unsafe extern "C" fn(Handle, *mut *const c_char) -> c_int,
        new_filter: unsafe extern "C" fn(Handle, *const c_char) -> Handle,
        set_image: SetImage,
        unset_image: unsafe extern "C" fn(Handle, *const c_char),
        set_bool: unsafe extern "C" fn(Handle, *const c_char, bool),
        set_progress: unsafe extern "C" fn(Handle, Option<Progress>, *mut c_void),
        commit_filter: unsafe extern "C" fn(Handle),
        execute_filter: unsafe extern "C" fn(Handle),
        release_filter: unsafe extern "C" fn(Handle),
    }

    impl Api {
        fn load(path: PathBuf) -> Result<Self, String> {
            // SAFETY: Only explicit user paths, our pinned cache, or known local OIDN
            // libraries are candidates. Every function uses the official OIDN 2 C ABI.
            unsafe {
                let library = Library::new(&path).map_err(|e| e.to_string())?;
                macro_rules! symbol {
                    ($name:literal) => {
                        *library
                            .get(concat!($name, "\0").as_bytes())
                            .map_err(|e| e.to_string())?
                    };
                }
                Ok(Self {
                    new_device: symbol!("oidnNewDevice"),
                    set_device_int: symbol!("oidnSetDeviceInt"),
                    commit_device: symbol!("oidnCommitDevice"),
                    release_device: symbol!("oidnReleaseDevice"),
                    get_error: symbol!("oidnGetDeviceError"),
                    new_filter: symbol!("oidnNewFilter"),
                    set_image: symbol!("oidnSetSharedFilterImage"),
                    unset_image: symbol!("oidnUnsetFilterImage"),
                    set_bool: symbol!("oidnSetFilterBool"),
                    set_progress: symbol!("oidnSetFilterProgressMonitorFunction"),
                    commit_filter: symbol!("oidnCommitFilter"),
                    execute_filter: symbol!("oidnExecuteFilter"),
                    release_filter: symbol!("oidnReleaseFilter"),
                    _library: library,
                    path,
                })
            }
        }

        fn check(&self, device: Handle, context: &str) -> Result<(), String> {
            let mut message = std::ptr::null();
            // SAFETY: device is live or null (the documented global-error query).
            let code = unsafe { (self.get_error)(device, &mut message) };
            if code == 0 {
                return Ok(());
            }
            let detail = if message.is_null() {
                "no additional detail".into()
            } else {
                // Copy immediately: OIDN owns the string until the next error query.
                unsafe { CStr::from_ptr(message) }
                    .to_string_lossy()
                    .into_owned()
            };
            Err(format!("OIDN {context} failed ({code}): {detail}"))
        }
    }

    pub(super) fn api() -> Result<Arc<Api>, String> {
        static API: OnceLock<Result<Arc<Api>, String>> = OnceLock::new();
        API.get_or_init(|| {
            // An explicit override is authoritative; never silently replace a broken one.
            let candidates = if let Some(path) = std::env::var_os("RAYTRACE_OIDN_LIBRARY") {
                vec![PathBuf::from(path)]
            } else {
                let mut paths = Vec::new();
                #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
                paths.push(
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("target/oidn/oidn-2.5.1.arm64.macos/lib/libOpenImageDenoise.dylib"),
                );
                #[cfg(target_os = "macos")]
                paths.push(PathBuf::from(
                    "/Applications/Blender.app/Contents/Resources/lib/libOpenImageDenoise.dylib",
                ));
                paths
            };
            let mut failures = Vec::new();
            for path in candidates {
                match Api::load(path.clone()) {
                    Ok(api) => return Ok(Arc::new(api)),
                    Err(error) => failures.push(format!("{}: {error}", path.display())),
                }
            }
            Err(format!(
                "OIDN unavailable. Run arena/raytrace/scripts/setup-denoise.sh on Apple silicon, \
                 or set RAYTRACE_OIDN_LIBRARY to an OIDN 2 library and restart. {}",
                failures.join("; ")
            ))
        })
        .clone()
    }

    struct Session {
        api: Arc<Api>,
        device: Handle,
        filter: Handle,
        color: Vec<[f32; 3]>,
        output: Vec<[f32; 3]>,
        albedo: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        guide_features: (bool, bool),
        dimensions: (usize, usize),
    }

    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: all execution is synchronous on this thread; api owns the library.
            unsafe {
                if !self.filter.is_null() {
                    (self.api.release_filter)(self.filter);
                }
                if !self.device.is_null() {
                    (self.api.release_device)(self.device);
                }
            }
        }
    }

    impl Session {
        fn new() -> Result<Self, String> {
            let api = api()?;
            // CPU explicitly permits Rust-owned system memory as shared image buffers.
            let device = unsafe { (api.new_device)(1) };
            let mut session = Self {
                api,
                device,
                filter: std::ptr::null_mut(),
                color: Vec::new(),
                output: Vec::new(),
                albedo: Vec::new(),
                normals: Vec::new(),
                guide_features: (false, false),
                dimensions: (0, 0),
            };
            session.api.check(device, "create CPU device")?;
            if device.is_null() {
                return Err("OIDN returned a null CPU device".into());
            }
            let threads = std::thread::available_parallelism()
                .map_or(1, |n| n.get().saturating_sub(1).clamp(1, 8))
                as c_int;
            unsafe {
                (session.api.set_device_int)(device, c"numThreads".as_ptr(), threads);
                (session.api.commit_device)(device);
            }
            session.api.check(device, "commit CPU device")?;
            session.filter = unsafe { (session.api.new_filter)(device, c"RT".as_ptr()) };
            session.api.check(device, "create RT filter")?;
            if session.filter.is_null() {
                return Err("OIDN returned a null RT filter".into());
            }
            unsafe {
                (session.api.set_bool)(session.filter, c"hdr".as_ptr(), true);
                (session.api.set_bool)(session.filter, c"srgb".as_ptr(), false);
                // The current guides use one deterministic center ray while beauty
                // uses jittered box samples. They have no Monte Carlo noise but are
                // aliased at boundaries, so do not promise fully clean auxiliary data.
                // OIDN recommends matching reconstruction filters for all features.
                (session.api.set_bool)(session.filter, c"cleanAux".as_ptr(), false);
            }
            session.api.check(device, "configure HDR filter")?;
            Ok(session)
        }

        fn run(&mut self, image: &TraceImage, cancel: &AtomicBool) -> Result<TraceImage, String> {
            let dimensions = (image.width as usize, image.height as usize);
            let count = dimensions
                .0
                .checked_mul(dimensions.1)
                .filter(|n| *n > 0 && *n <= 16_777_216)
                .ok_or("OIDN snapshot exceeds the 16 megapixel budget or is empty")?;
            if image.pixels.len() != count || image.samples.len() != count {
                return Err(
                    "OIDN snapshot dimensions do not match its pixel/sample buffers".into(),
                );
            }
            if cancel.load(Ordering::Acquire) {
                return Err("OIDN cancelled".into());
            }
            self.color.resize(count, [0.0; 3]);
            self.output.resize(count, [0.0; 3]);
            let albedo = image.albedo.as_deref().filter(|v| v.len() == count);
            // OIDN's shipped beauty models pair normal guidance with albedo.
            // A missing/mismatched albedo therefore keeps the RGB-only path.
            let normals = image
                .normals
                .as_deref()
                .filter(|v| albedo.is_some() && v.len() == count);
            let guide_features = (albedo.is_some(), normals.is_some());
            for (name, source, owned, minimum, maximum) in [
                ("albedo", albedo, &mut self.albedo, 0.0, 1.0),
                ("normal", normals, &mut self.normals, -1.0, 1.0),
            ] {
                if let Some(source) = source {
                    if source
                        .iter()
                        .flatten()
                        .any(|v| !v.is_finite() || *v < minimum || *v > maximum)
                    {
                        return Err(format!(
                            "OIDN {name} guide contains non-finite or out-of-range values"
                        ));
                    }
                    // Own contiguous, stable storage for the complete synchronous
                    // filter call, independent of the caller's image lifetime.
                    owned.resize(count, [0.0; 3]);
                    owned.copy_from_slice(source);
                }
            }
            let premultiplied = image.background_mode != 0;
            for (input, rgb) in image.pixels.iter().zip(&mut self.color) {
                if !input.iter().all(|v| v.is_finite()) {
                    return Err("OIDN input contains non-finite color or coverage".into());
                }
                if !(0.0..=1.0).contains(&input[3]) {
                    return Err("OIDN input coverage is outside [0, 1]".into());
                }
                let coverage = if premultiplied {
                    input[3].clamp(0.0, 1.0)
                } else {
                    1.0
                };
                for channel in 0..3 {
                    rgb[channel] = if coverage > 0.0 {
                        (input[channel] / coverage).max(0.0)
                    } else {
                        0.0
                    };
                    if !rgb[channel].is_finite() {
                        return Err("OIDN unpremultiplied color exceeds finite HDR range".into());
                    }
                }
            }
            // Stable allocations allow reuse without costly per-snapshot filter commits.
            let reconfigure =
                dimensions != self.dimensions || guide_features != self.guide_features;
            unsafe {
                (self.api.set_progress)(
                    self.filter,
                    Some(progress),
                    (cancel as *const AtomicBool).cast_mut().cast(),
                );
                if reconfigure {
                    for (name, data) in [
                        (c"color", self.color.as_mut_ptr()),
                        (c"output", self.output.as_mut_ptr()),
                    ] {
                        (self.api.set_image)(
                            self.filter,
                            name.as_ptr(),
                            data.cast(),
                            3,
                            dimensions.0,
                            dimensions.1,
                            0,
                            12,
                            0,
                        );
                    }
                    for (name, data, enabled) in [
                        (c"albedo", self.albedo.as_mut_ptr(), guide_features.0),
                        (c"normal", self.normals.as_mut_ptr(), guide_features.1),
                    ] {
                        if enabled {
                            (self.api.set_image)(
                                self.filter,
                                name.as_ptr(),
                                data.cast(),
                                3,
                                dimensions.0,
                                dimensions.1,
                                0,
                                12,
                                0,
                            );
                        } else {
                            // A later RGB-only snapshot must not inherit old guides.
                            (self.api.unset_image)(self.filter, name.as_ptr());
                        }
                    }
                    (self.api.commit_filter)(self.filter);
                }
            }
            let committed = self.api.check(self.device, "commit RT snapshot");
            if committed.is_ok() {
                unsafe { (self.api.execute_filter)(self.filter) };
            }
            // The synchronous API is finished. Never retain the caller's cancel pointer.
            unsafe { (self.api.set_progress)(self.filter, None, std::ptr::null_mut()) };
            committed?;
            self.api.check(self.device, "execute RT snapshot")?;
            self.dimensions = dimensions;
            self.guide_features = guide_features;
            if cancel.load(Ordering::Acquire) {
                return Err("OIDN cancelled".into());
            }
            let mut result = image.clone();
            for (pixel, filtered) in result.pixels.iter_mut().zip(&self.output) {
                let coverage = if premultiplied {
                    pixel[3].clamp(0.0, 1.0)
                } else {
                    1.0
                };
                for channel in 0..3 {
                    if !filtered[channel].is_finite() {
                        return Err("OIDN produced non-finite output".into());
                    }
                    pixel[channel] = filtered[channel].max(0.0) * coverage;
                }
            }
            Ok(result)
        }
    }

    unsafe extern "C" fn progress(user: *mut c_void, _fraction: f64) -> bool {
        // OIDN's synchronous commit/execute cannot outlive the borrowed AtomicBool.
        // The callback neither panics nor calls OIDN APIs.
        !unsafe { &*user.cast::<AtomicBool>() }.load(Ordering::Acquire)
    }

    pub(super) fn denoise(image: &TraceImage, cancel: &AtomicBool) -> Result<TraceImage, String> {
        if cancel.load(Ordering::Acquire) {
            return Err("OIDN cancelled".into());
        }
        thread_local! {
            static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
        }
        SESSION.with(|state| {
            let mut state = state.borrow_mut();
            if state.is_none() {
                *state = Some(Session::new()?);
            }
            let result = state
                .as_mut()
                .expect("session initialized")
                .run(image, cancel);
            // A failed commit may invalidate filter storage. Recreate cleanly next time.
            if result.is_err() {
                *state = None;
            }
            result
        })
    }
}
