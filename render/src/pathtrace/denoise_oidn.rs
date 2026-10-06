//! Optional native OIDN 2 CPU snapshots. The host supplies the library and worker thread.
use super::tracer::TraceImage;
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// Loaded symbols. No location discovery or process-wide cache is owned by render.
#[derive(Clone)]
pub struct OidnBackend {
    api: Arc<native::Api>,
}
impl OidnBackend {
    /// Load an OIDN 2 library explicitly selected by the native host.
    /// The library remains alive until all workers and backend clones are dropped.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        native::Api::load(path.as_ref().to_owned()).map(|api| Self { api: Arc::new(api) })
    }
    pub fn identity(&self) -> String {
        format!("Open Image Denoise · CPU · {}", self.api.path.display())
    }
    /// Create and use on a dedicated CPU worker. GPU/render threads must not call it.
    pub fn worker(&self) -> Result<OidnWorker, String> {
        native::Session::new(self.api.clone()).map(|session| OidnWorker { session })
    }
}

/// A synchronous CPU session with reusable filter/buffers, confined to its owner thread.
pub struct OidnWorker {
    session: native::Session,
}
impl OidnWorker {
    /// Rust-owned storage only; SDK/filter/weights/threads and allocator overhead
    /// are not represented by these layout counters.
    pub fn retained_buffer_bytes(&self) -> Result<usize, String> {
        self.session.buffer_layout(None)
    }
    /// Full next storage upper bound; old storage remains charged during growth.
    pub fn forecast_buffer_bytes(&self, image: &TraceImage) -> Result<usize, String> {
        self.session.buffer_layout(Some(image))
    }
    pub fn denoise(
        &mut self,
        image: &TraceImage,
        cancel: &AtomicBool,
    ) -> Result<TraceImage, String> {
        if image.debug_mode != 0 {
            return Ok(image.clone());
        }
        self.session.run(image, cancel)
    }
}

/// Raw guides remain box means in TraceImage. Transparent worker inputs use the
/// same foreground conditioning as beauty; this is a compatibility policy, not a
/// claim that OIDN sees unmodified full-pixel reconstruction at alpha boundaries.
fn condition_guide(
    value: [f32; 3],
    coverage: f32,
    minimum: f32,
    maximum: f32,
) -> Result<[f32; 3], String> {
    if !coverage.is_finite()
        || !(0. ..=1.).contains(&coverage)
        || value.iter().any(|v| {
            !v.is_finite() || *v < minimum * coverage - 1e-6 || *v > maximum * coverage + 1e-6
        })
    {
        return Err("OIDN auxiliary guide differs from foreground coverage".into());
    }
    if coverage == 0. {
        return Ok([0.; 3]);
    }
    let result = value.map(|v| v / coverage);
    if result.iter().any(|v| !v.is_finite()) {
        return Err("OIDN conditional guide exceeds finite range".into());
    }
    Ok(result.map(|v| v.clamp(minimum, maximum)))
}

#[cfg(test)]
mod guide_tests {
    use super::*;
    #[test]
    fn conditioning_keeps_mean_length_and_handles_zero_and_tiny_coverage() {
        assert_eq!(
            condition_guide([0.2, 0.1, 0.05], 0.25, 0., 1.).unwrap(),
            [0.8, 0.4, 0.2]
        );
        assert_eq!(
            condition_guide([0., 0., 0.1], 0.5, -1., 1.).unwrap(),
            [0., 0., 0.2]
        );
        assert_eq!(condition_guide([0.; 3], 0., -1., 1.).unwrap(), [0.; 3]);
        assert_eq!(condition_guide([1e-30; 3], 1e-30, 0., 1.).unwrap(), [1.; 3]);
        assert!(condition_guide([0.8; 3], 0.5, 0., 1.).is_err());
        assert!(condition_guide([f32::NAN; 3], 1., -1., 1.).is_err());
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use libloading::Library;
    use std::{
        ffi::{CStr, c_char, c_int, c_void},
        path::PathBuf,
        sync::{Arc, atomic::Ordering},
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
        pub(super) fn load(path: PathBuf) -> Result<Self, String> {
            // SAFETY: The host selects the trusted native library location; render owns
            // its lifetime. Every function uses the official OIDN 2 C ABI.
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

    pub(super) struct Session {
        api: Arc<Api>,
        device: Handle,
        filter: Handle,
        color: Vec<[f32; 3]>,
        output: Vec<[f32; 3]>,
        albedo: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        guide_features: (bool, bool),
        dimensions: (usize, usize),
        bindings_dirty: bool,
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
        pub(super) fn new(api: Arc<Api>) -> Result<Self, String> {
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
                bindings_dirty: true,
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
                // Actual jittered primary guides have Monte Carlo noise. No auxiliary
                // prefilter has run, and conditional transparent inputs are not claimed
                // to be clean; retain the SDK's noisy-auxiliary model.
                (session.api.set_bool)(session.filter, c"cleanAux".as_ptr(), false);
            }
            session.api.check(device, "configure HDR filter")?;
            Ok(session)
        }

        pub(super) fn buffer_layout(&self, image: Option<&TraceImage>) -> Result<usize, String> {
            let (count, guides) = if let Some(image) = image.filter(|i| i.debug_mode == 0) {
                let count = (image.width as usize)
                    .checked_mul(image.height as usize)
                    .filter(|n| *n > 0 && *n <= 16_777_216)
                    .ok_or("invalid OIDN buffer dimensions")?;
                if image.pixels.len() != count || image.samples.len() != count {
                    return Err("OIDN snapshot dimensions do not match its buffers".into());
                }
                let a = image.albedo.as_ref().is_some_and(|v| v.len() == count);
                let n = a && image.normals.as_ref().is_some_and(|v| v.len() == count);
                (count, (a, n))
            } else {
                (0, (false, false))
            };
            let mut bytes = std::mem::size_of::<super::OidnWorker>();
            for (capacity, requested) in [
                (self.color.capacity(), count),
                (self.output.capacity(), count),
                (self.albedo.capacity(), if guides.0 { count } else { 0 }),
                (self.normals.capacity(), if guides.1 { count } else { 0 }),
            ] {
                bytes = bytes
                    .checked_add(
                        capacity
                            .max(requested)
                            .checked_mul(12)
                            .ok_or("OIDN buffer layout overflow")?,
                    )
                    .ok_or("OIDN buffer layout overflow")?;
            }
            Ok(bytes)
        }
        pub(super) fn run(
            &mut self,
            image: &TraceImage,
            cancel: &AtomicBool,
        ) -> Result<TraceImage, String> {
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
            if let Some(catcher) = &image.shadow_catcher {
                if catcher.len() != count || image.background_mode == 0 {
                    return Err("OIDN shadow receiver layout or background mismatch".into());
                }
                for (c, p) in catcher.iter().zip(&image.pixels) {
                    crate::pathtrace::tracer::validate_catcher_mean(*c, p[3])
                        .map_err(str::to_owned)?;
                }
            }
            if cancel.load(Ordering::Acquire) {
                return Err("OIDN cancelled".into());
            }
            grow(&mut self.color, count, &mut self.bindings_dirty)?;
            grow(&mut self.output, count, &mut self.bindings_dirty)?;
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
                        .any(|v| !v.is_finite() || *v < minimum - 1e-6 || *v > maximum + 1e-6)
                    {
                        return Err(format!(
                            "OIDN {name} guide contains non-finite or out-of-range values"
                        ));
                    }
                    // Own contiguous, stable storage for the complete synchronous
                    // filter call, independent of the caller's image lifetime.
                    grow(owned, count, &mut self.bindings_dirty)?;
                    owned.resize(count, [0.0; 3]);
                    for (index, (value, target)) in source.iter().zip(owned).enumerate() {
                        let coverage = if image.background_mode != 0 {
                            image.pixels[index][3]
                        } else {
                            1.
                        };
                        *target = condition_guide(*value, coverage, minimum, maximum)?;
                    }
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
            let reconfigure = self.bindings_dirty
                || dimensions != self.dimensions
                || guide_features != self.guide_features;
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
            self.bindings_dirty = false;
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

    fn grow(v: &mut Vec<[f32; 3]>, count: usize, dirty: &mut bool) -> Result<(), String> {
        if v.capacity() < count {
            v.try_reserve_exact(count - v.len())
                .map_err(|_| "OIDN Rust buffer allocation failed")?;
            // Even at identical dimensions, any new address must be rebound
            // before the next synchronous filter commit/execute.
            *dirty = true;
        }
        Ok(())
    }
    unsafe extern "C" fn progress(user: *mut c_void, _fraction: f64) -> bool {
        // OIDN's synchronous commit/execute cannot outlive the borrowed AtomicBool.
        // The callback neither panics nor calls OIDN APIs.
        !unsafe { &*user.cast::<AtomicBool>() }.load(Ordering::Acquire)
    }
}
