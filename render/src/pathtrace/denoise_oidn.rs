//! Native OIDN 2 snapshots. The host supplies the library, worker and GPU admission.
use super::tracer::TraceImage;
#[cfg(target_os = "macos")]
pub use native::metal::MetalViewport;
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

    /// Consume a private viewport snapshot on a CPU worker. Beauty is filtered
    /// in place and the consumed guides are omitted from the returned image.
    /// No additional image-sized Rust buffers are allocated. SDK scratch is external.
    pub fn denoise_viewport(
        &self,
        image: TraceImage,
        cancel: &AtomicBool,
    ) -> Result<TraceImage, String> {
        native::denoise_viewport(self.api.clone(), image, cancel)
    }
}

/// A synchronous CPU session with reusable filter/buffers, confined to its owner thread.
pub struct OidnWorker {
    session: native::Session,
}
/// Auxiliary prefiltering is optional: it costs two extra SDK filter passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OidnOptions {
    pub prefilter_auxiliary: bool,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct OidnStatistics {
    pub auxiliary_passes: u8,
    pub auxiliary_seconds: f64,
    pub beauty_seconds: f64,
}
impl OidnWorker {
    /// Last successful synchronous request; includes filter commit time.
    pub fn last_statistics(&self) -> Option<OidnStatistics> {
        self.session.statistics
    }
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
        self.denoise_with_options(image, cancel, OidnOptions::default())
    }
    pub fn denoise_with_options(
        &mut self,
        image: &TraceImage,
        cancel: &AtomicBool,
        options: OidnOptions,
    ) -> Result<TraceImage, String> {
        self.session.statistics = None;
        if image.debug_mode != 0 {
            return Ok(image.clone());
        }
        self.session.run(image, cancel, options)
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

    fn cpu_threads() -> usize {
        std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 8))
    }

    fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("OIDN cancelled".into());
        }
        Ok(())
    }

    fn validate_snapshot(image: &TraceImage, cancel: &AtomicBool) -> Result<usize, String> {
        let count = (image.width as usize)
            .checked_mul(image.height as usize)
            .filter(|n| *n > 0 && *n <= 16_777_216)
            .ok_or("OIDN snapshot exceeds the 16 megapixel budget or is empty")?;
        if image.pixels.len() != count || image.samples.len() != count {
            return Err("OIDN snapshot dimensions do not match its pixel/sample buffers".into());
        }
        if let Some(catcher) = &image.shadow_catcher {
            if catcher.len() != count || image.background_mode == 0 {
                return Err("OIDN shadow receiver layout or background mismatch".into());
            }
            for (index, (c, p)) in catcher.iter().zip(&image.pixels).enumerate() {
                if index % 16384 == 0 {
                    check_cancelled(cancel)?;
                }
                crate::pathtrace::tracer::validate_catcher_mean(*c, p[3]).map_err(str::to_owned)?;
            }
        }
        check_cancelled(cancel)?;
        Ok(count)
    }

    fn condition_color(input: [f32; 4], premultiplied: bool) -> Result<[f32; 3], String> {
        let mut rgb = [0.; 3];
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
        Ok(rgb)
    }

    fn store_color(
        pixel: &mut [f32; 4],
        filtered: [f32; 3],
        premultiplied: bool,
    ) -> Result<(), String> {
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
        Ok(())
    }

    fn condition_viewport_chunk(
        pixels: &mut [[f32; 4]],
        mut albedo: Option<&mut [[f32; 3]]>,
        mut normals: Option<&mut [[f32; 3]]>,
        premultiplied: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        for (index, pixel) in pixels.iter_mut().enumerate() {
            if index % 16384 == 0 {
                check_cancelled(cancel)?;
            }
            let rgb = condition_color(*pixel, premultiplied)?;
            pixel[..3].copy_from_slice(&rgb);
            let coverage = if premultiplied { pixel[3] } else { 1. };
            if let Some(values) = &mut albedo {
                values[index] = condition_guide(values[index], coverage, 0., 1.)?;
            }
            if let Some(values) = &mut normals {
                values[index] = condition_guide(values[index], coverage, -1., 1.)?;
            }
        }
        Ok(())
    }

    // Partition all present planes identically. No image-sized scratch, and no
    // thread can still access a plane when it is bound to the native filter.
    fn prepare_viewport(
        pixels: &mut [[f32; 4]],
        albedo: Option<&mut [[f32; 3]]>,
        normals: Option<&mut [[f32; 3]]>,
        premultiplied: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        const MIN_PIXELS_PER_WORKER: usize = 128 * 1024;
        let chunks = pixels.len() / MIN_PIXELS_PER_WORKER;
        let workers = if chunks < 2 {
            1
        } else {
            chunks.min(4).min(cpu_threads())
        };
        if workers == 1 {
            return condition_viewport_chunk(pixels, albedo, normals, premultiplied, cancel);
        }
        let size = pixels.len().div_ceil(workers);
        let mut albedo = albedo.unwrap_or_default().chunks_mut(size);
        let mut normals = normals.unwrap_or_default().chunks_mut(size);
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers - 1);
            let (first, rest) = pixels.split_at_mut(size);
            let first_albedo = albedo.next();
            let first_normals = normals.next();
            for chunk in rest.chunks_mut(size) {
                let a = albedo.next();
                let n = normals.next();
                let handle = std::thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        condition_viewport_chunk(chunk, a, n, premultiplied, cancel)
                    })
                    .map_err(|e| e.to_string())?;
                handles.push(handle);
            }
            condition_viewport_chunk(first, first_albedo, first_normals, premultiplied, cancel)?;
            for handle in handles {
                handle
                    .join()
                    .map_err(|_| "OIDN viewport preparation panicked")??;
            }
            Ok(())
        })
    }

    pub(super) fn denoise_viewport(
        api: Arc<Api>,
        mut image: TraceImage,
        cancel: &AtomicBool,
    ) -> Result<TraceImage, String> {
        if image.debug_mode != 0 {
            return Ok(image);
        }
        image.validate_diagnostics()?;
        let count = validate_snapshot(&image, cancel)?;
        let premultiplied = image.background_mode != 0;
        let mut albedo = image.albedo.take().filter(|v| v.len() == count);
        let mut normals = image
            .normals
            .take()
            .filter(|v| albedo.is_some() && v.len() == count);
        prepare_viewport(
            &mut image.pixels,
            albedo.as_deref_mut(),
            normals.as_deref_mut(),
            premultiplied,
            cancel,
        )?;
        check_cancelled(cancel)?;
        {
            // The single-use session drops its filter before any backing Vec
            // can move or be accessed again, including on cancellation/error.
            let session = Session::new(api)?;
            let color = image.pixels.as_mut_ptr().cast::<c_void>();
            for (name, data, stride) in [
                (c"color", Some(color), 16),
                (c"output", Some(color), 16),
                (
                    c"albedo",
                    albedo.as_mut().map(|v| v.as_mut_ptr().cast()),
                    12,
                ),
                (
                    c"normal",
                    normals.as_mut().map(|v| v.as_mut_ptr().cast()),
                    12,
                ),
            ] {
                if let Some(data) = data {
                    // SAFETY: CPU RT supports aliasing color/output. Float3
                    // with a 16-byte pixel stride skips the fourth (alpha) lane.
                    // The checked slices remain exclusive for synchronous execute.
                    unsafe {
                        (session.api.set_image)(
                            session.filter,
                            name.as_ptr(),
                            data,
                            3,
                            image.width as usize,
                            image.height as usize,
                            0,
                            stride,
                            0,
                        );
                    }
                }
            }
            session.api.check(session.device, "bind viewport images")?;
            execute(
                &session.api,
                session.device,
                session.filter,
                cancel,
                true,
                "RT viewport",
            )?;
        }
        drop((albedo, normals));
        for (index, pixel) in image.pixels.iter_mut().enumerate() {
            if index % 16384 == 0 {
                check_cancelled(cancel)?;
            }
            let [r, g, b, _] = *pixel;
            store_color(pixel, [r, g, b], premultiplied)?;
        }
        check_cancelled(cancel)?;
        Ok(image)
    }

    pub(super) struct Session {
        api: Arc<Api>,
        device: Handle,
        filter: Handle,
        auxiliary: [Handle; 2],
        color: Vec<[f32; 3]>,
        output: Vec<[f32; 3]>,
        albedo: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        guide_features: (bool, bool),
        dimensions: (usize, usize),
        bindings_dirty: bool,
        clean_aux: bool,
        pub(super) statistics: Option<OidnStatistics>,
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.reset_filters();
            // SAFETY: all execution is synchronous on this thread; api owns the library.
            unsafe {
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
                auxiliary: [std::ptr::null_mut(); 2],
                color: Vec::new(),
                output: Vec::new(),
                albedo: Vec::new(),
                normals: Vec::new(),
                guide_features: (false, false),
                dimensions: (0, 0),
                bindings_dirty: true,
                clean_aux: false,
                statistics: None,
            };
            session.api.check(device, "create CPU device")?;
            if device.is_null() {
                return Err("OIDN returned a null CPU device".into());
            }
            let threads = cpu_threads() as c_int;
            unsafe {
                (session.api.set_device_int)(device, c"numThreads".as_ptr(), threads);
                (session.api.commit_device)(device);
            }
            session.api.check(device, "commit CPU device")?;
            session.ensure_beauty_filter()?;
            Ok(session)
        }

        fn reset_filters(&mut self) {
            for filter in self
                .auxiliary
                .iter_mut()
                .chain(std::iter::once(&mut self.filter))
            {
                if !filter.is_null() {
                    // All calls are synchronous, and progress guards have already exited.
                    unsafe { (self.api.release_filter)(*filter) };
                    *filter = std::ptr::null_mut();
                }
            }
            self.bindings_dirty = true;
        }
        fn ensure_beauty_filter(&mut self) -> Result<(), String> {
            if self.filter.is_null() {
                self.filter = unsafe { (self.api.new_filter)(self.device, c"RT".as_ptr()) };
                self.api.check(self.device, "create RT filter")?;
                if self.filter.is_null() {
                    return Err("OIDN returned a null RT filter".into());
                }
                unsafe {
                    (self.api.set_bool)(self.filter, c"hdr".as_ptr(), true);
                    (self.api.set_bool)(self.filter, c"srgb".as_ptr(), false);
                    (self.api.set_bool)(self.filter, c"cleanAux".as_ptr(), false);
                }
                self.api.check(self.device, "configure HDR filter")?;
                self.clean_aux = false;
                self.bindings_dirty = true;
            }
            Ok(())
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
            options: OidnOptions,
        ) -> Result<TraceImage, String> {
            self.statistics = None;
            let result = self.run_inner(image, cancel, options);
            if result.is_err() {
                // Native commit/execute failures may leave partial in-place guides or
                // invalid filter state. Keep the device/buffers, recreate every filter.
                self.reset_filters();
            }
            result
        }
        fn run_inner(
            &mut self,
            image: &TraceImage,
            cancel: &AtomicBool,
            options: OidnOptions,
        ) -> Result<TraceImage, String> {
            let dimensions = (image.width as usize, image.height as usize);
            let count = validate_snapshot(image, cancel)?;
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
                *rgb = condition_color(*input, premultiplied)?;
            }
            self.ensure_beauty_filter()?;
            let clean_aux = options.prefilter_auxiliary && guide_features.0;
            let mut statistics = OidnStatistics::default();
            // Always copied from the immutable raw snapshot above, including after
            // cancellation or a failed in-place pass on a preceding request.
            for (index, (name, data, enabled)) in [
                (c"albedo", self.albedo.as_mut_ptr(), clean_aux),
                (
                    c"normal",
                    self.normals.as_mut_ptr(),
                    clean_aux && guide_features.1,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                if !enabled {
                    if !self.auxiliary[index].is_null() {
                        unsafe { (self.api.release_filter)(self.auxiliary[index]) };
                        self.auxiliary[index] = std::ptr::null_mut();
                    }
                    continue;
                }
                let mut rebind = self.bindings_dirty || dimensions != self.dimensions;
                if self.auxiliary[index].is_null() {
                    self.auxiliary[index] =
                        unsafe { (self.api.new_filter)(self.device, c"RT".as_ptr()) };
                    self.api.check(self.device, "create auxiliary RT filter")?;
                    if self.auxiliary[index].is_null() {
                        return Err("OIDN returned a null auxiliary RT filter".into());
                    }
                    unsafe {
                        (self.api.set_bool)(self.auxiliary[index], c"hdr".as_ptr(), false);
                        (self.api.set_bool)(self.auxiliary[index], c"srgb".as_ptr(), false);
                    }
                    rebind = true;
                }
                if rebind {
                    for binding in [name, c"output"] {
                        unsafe {
                            (self.api.set_image)(
                                self.auxiliary[index],
                                binding.as_ptr(),
                                data.cast(),
                                3,
                                dimensions.0,
                                dimensions.1,
                                0,
                                12,
                                0,
                            );
                        }
                    }
                }
                let started = std::time::Instant::now();
                execute(
                    &self.api,
                    self.device,
                    self.auxiliary[index],
                    cancel,
                    rebind,
                    "auxiliary snapshot",
                )?;
                statistics.auxiliary_passes += 1;
                statistics.auxiliary_seconds += started.elapsed().as_secs_f64();
                let filtered = if index == 0 {
                    &self.albedo
                } else {
                    &self.normals
                };
                if filtered.iter().flatten().any(|v| !v.is_finite()) {
                    return Err("OIDN produced non-finite auxiliary output".into());
                }
            }
            // cleanAux is true only after all supplied guides were filtered successfully.
            if clean_aux != self.clean_aux {
                unsafe { (self.api.set_bool)(self.filter, c"cleanAux".as_ptr(), clean_aux) };
            }
            // Stable allocations allow reuse without costly per-snapshot filter commits.
            let reconfigure = self.bindings_dirty
                || dimensions != self.dimensions
                || guide_features != self.guide_features
                || clean_aux != self.clean_aux;
            unsafe {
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
                }
            }
            let started = std::time::Instant::now();
            execute(
                &self.api,
                self.device,
                self.filter,
                cancel,
                reconfigure,
                "RT snapshot",
            )?;
            statistics.beauty_seconds = started.elapsed().as_secs_f64();
            self.dimensions = dimensions;
            self.guide_features = guide_features;
            self.bindings_dirty = false;
            self.clean_aux = clean_aux;
            if cancel.load(Ordering::Acquire) {
                return Err("OIDN cancelled".into());
            }
            let mut result = image.clone();
            for (pixel, filtered) in result.pixels.iter_mut().zip(&self.output) {
                store_color(pixel, *filtered, premultiplied)?;
            }
            if cancel.load(Ordering::Acquire) {
                return Err("OIDN cancelled".into());
            }
            self.statistics = Some(statistics);
            Ok(result)
        }
    }

    struct ProgressGuard<'a> {
        api: &'a Api,
        filter: Handle,
    }
    impl Drop for ProgressGuard<'_> {
        fn drop(&mut self) {
            // Clear the borrowed cancellation pointer on every return path.
            unsafe { (self.api.set_progress)(self.filter, None, std::ptr::null_mut()) };
        }
    }
    fn execute(
        api: &Api,
        device: Handle,
        filter: Handle,
        cancel: &AtomicBool,
        commit: bool,
        context: &str,
    ) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            return Err("OIDN cancelled".into());
        }
        unsafe {
            (api.set_progress)(
                filter,
                Some(progress),
                (cancel as *const AtomicBool).cast_mut().cast(),
            )
        };
        let _guard = ProgressGuard { api, filter };
        if commit {
            unsafe { (api.commit_filter)(filter) };
        }
        api.check(device, &format!("commit {context}"))?;
        if cancel.load(Ordering::Acquire) {
            return Err("OIDN cancelled".into());
        }
        unsafe { (api.execute_filter)(filter) };
        api.check(device, &format!("execute {context}"))?;
        if cancel.load(Ordering::Acquire) {
            return Err("OIDN cancelled".into());
        }
        Ok(())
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

    #[cfg(target_os = "macos")]
    pub(super) mod metal;
    #[cfg(all(test, target_os = "macos"))]
    mod metal_probe;

    #[cfg(all(test, unix))]
    mod lifecycle_tests {
        use super::*;
        use std::{cell::RefCell, collections::BTreeMap};
        #[derive(Default)]
        struct State {
            commits: usize,
            executions: usize,
            fail_commit: usize,
            cancel_execute: usize,
            nonfinite_execute: usize,
            uncleared_releases: usize,
            live_filters: usize,
        }
        thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }
        struct Filter {
            device: Handle,
            images: BTreeMap<String, (*mut [f32; 3], usize, usize)>,
            callback: Option<Progress>,
            user: *mut c_void,
            clean: bool,
        }
        unsafe extern "C" fn new_device(_: c_int) -> Handle {
            Box::into_raw(Box::new(0_i32)).cast()
        }
        unsafe extern "C" fn device_int(_: Handle, _: *const c_char, _: c_int) {}
        unsafe extern "C" fn commit_device(_: Handle) {}
        unsafe extern "C" fn release_device(device: Handle) {
            drop(unsafe { Box::from_raw(device.cast::<i32>()) });
        }
        unsafe extern "C" fn error(device: Handle, message: *mut *const c_char) -> c_int {
            let code = unsafe { &mut *device.cast::<i32>() };
            unsafe { *message = c"injected commit failure".as_ptr() };
            std::mem::take(code)
        }
        unsafe extern "C" fn new_filter(device: Handle, _: *const c_char) -> Handle {
            STATE.with(|s| s.borrow_mut().live_filters += 1);
            Box::into_raw(Box::new(Filter {
                device,
                images: BTreeMap::new(),
                callback: None,
                user: std::ptr::null_mut(),
                clean: false,
            }))
            .cast()
        }
        unsafe extern "C" fn set_image(
            filter: Handle,
            name: *const c_char,
            data: *mut c_void,
            _: c_int,
            width: usize,
            height: usize,
            _: usize,
            stride: usize,
            _: usize,
        ) {
            let f = unsafe { &mut *filter.cast::<Filter>() };
            f.images.insert(
                unsafe { CStr::from_ptr(name) }
                    .to_string_lossy()
                    .into_owned(),
                (data.cast(), width * height, stride),
            );
        }
        unsafe extern "C" fn unset_image(filter: Handle, name: *const c_char) {
            unsafe { &mut *filter.cast::<Filter>() }
                .images
                .remove(unsafe { CStr::from_ptr(name) }.to_str().unwrap());
        }
        unsafe extern "C" fn set_bool(filter: Handle, name: *const c_char, value: bool) {
            if unsafe { CStr::from_ptr(name) }.to_bytes() == b"cleanAux" {
                unsafe { &mut *filter.cast::<Filter>() }.clean = value;
            }
        }
        unsafe extern "C" fn set_progress(
            filter: Handle,
            callback: Option<Progress>,
            user: *mut c_void,
        ) {
            let f = unsafe { &mut *filter.cast::<Filter>() };
            f.callback = callback;
            f.user = user;
        }
        unsafe extern "C" fn commit(filter: Handle) {
            let fail = STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.commits += 1;
                s.fail_commit == s.commits
            });
            if fail {
                unsafe { *(*filter.cast::<Filter>()).device.cast::<i32>() = 3 };
            }
        }
        unsafe extern "C" fn execute_filter(filter: Handle) {
            let f = unsafe { &mut *filter.cast::<Filter>() };
            let (cancel, nonfinite) = STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.executions += 1;
                (
                    s.cancel_execute == s.executions,
                    s.nonfinite_execute == s.executions,
                )
            });
            if cancel {
                unsafe { &*f.user.cast::<AtomicBool>() }.store(true, Ordering::Release);
            }
            if f.callback.is_some_and(|p| !unsafe { p(f.user, 0.5) }) {
                return;
            }
            let (output, count, output_stride) = f.images["output"];
            let beauty = f.images.contains_key("color");
            let (input, _, input_stride) = f.images[if beauty {
                "color"
            } else if f.images.contains_key("albedo") {
                "albedo"
            } else {
                "normal"
            }];
            for i in 0..count {
                let mut value = unsafe { *input.byte_add(i * input_stride) };
                if beauty {
                    if let Some(&(albedo, _, stride)) = f.images.get("albedo") {
                        let a = unsafe { *albedo.byte_add(i * stride) };
                        for c in 0..3 {
                            value[c] += a[c] * if f.clean { 0.2 } else { 0.1 };
                        }
                    }
                } else {
                    for v in &mut value {
                        *v += 0.01;
                    }
                }
                unsafe {
                    *output.byte_add(i * output_stride) =
                        if nonfinite { [f32::NAN; 3] } else { value }
                };
            }
        }
        unsafe extern "C" fn release_filter(filter: Handle) {
            let f = unsafe { Box::from_raw(filter.cast::<Filter>()) };
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.live_filters -= 1;
                s.uncleared_releases += usize::from(f.callback.is_some() || !f.user.is_null());
            });
        }
        fn backend() -> OidnBackend {
            OidnBackend {
                api: Arc::new(Api {
                    _library: libloading::os::unix::Library::this().into(),
                    path: PathBuf::from("mock"),
                    new_device,
                    set_device_int: device_int,
                    commit_device,
                    release_device,
                    get_error: error,
                    new_filter,
                    set_image,
                    unset_image,
                    set_bool,
                    set_progress,
                    commit_filter: commit,
                    execute_filter,
                    release_filter,
                }),
            }
        }
        fn image() -> TraceImage {
            TraceImage {
                width: 4,
                height: 4,
                epoch: 5,
                pixels: vec![[0.4, 0.2, 0.1, 0.5]; 16],
                albedo: Some(vec![[0.4, 0.2, 0.1]; 16]),
                normals: Some(vec![[0., 0., 0.5]; 16]),
                samples: vec![8; 16],
                shadow_catcher: Some(vec![[1., 0.5, 0.5]; 16]),
                invalid_samples: 0,
                diagnostics: Default::default(),
                debug_mode: 0,
                background_mode: 4,
            }
        }
        #[test]
        fn viewport_chunks_match_serial_conditioning_with_optional_guides_and_odd_tail() {
            let cancel = AtomicBool::new(false);
            let count = 513 * 513;
            for guides in 0..=2 {
                let mut pixels = vec![[0.125, 0.25, 0.5, 0.5]; count];
                let mut albedo = (guides >= 1).then(|| vec![[0.2, 0.3, 0.4]; count]);
                let mut normals = (guides == 2).then(|| vec![[-0.5, 0., 0.25]; count]);
                // Vary coverage across the split and at the short final chunk.
                pixels[count / 2][3] = 0.75;
                pixels[count - 1][3] = 1.;
                let mut expected = (pixels.clone(), albedo.clone(), normals.clone());
                condition_viewport_chunk(
                    &mut expected.0,
                    expected.1.as_deref_mut(),
                    expected.2.as_deref_mut(),
                    true,
                    &cancel,
                )
                .unwrap();
                prepare_viewport(
                    &mut pixels,
                    albedo.as_deref_mut(),
                    normals.as_deref_mut(),
                    true,
                    &cancel,
                )
                .unwrap();
                assert_eq!(pixels, expected.0);
                assert_eq!(albedo, expected.1);
                assert_eq!(normals, expected.2);
            }
        }

        #[test]
        fn invalid_tail_or_cancelled_catcher_never_reaches_native_filter() {
            STATE.with(|s| *s.borrow_mut() = State::default());
            let mut raw = image();
            raw.shadow_catcher.as_mut().unwrap()[0][0] = f32::NAN;
            assert_eq!(
                backend()
                    .denoise_viewport(raw, &AtomicBool::new(true))
                    .unwrap_err(),
                "OIDN cancelled"
            );

            let mut raw = image();
            raw.width = 513;
            raw.height = 513;
            let count = 513 * 513;
            raw.shadow_catcher = None;
            raw.pixels.resize(count, [0.; 4]);
            raw.samples.resize(count, 8);
            raw.albedo.as_mut().unwrap().resize(count, [0.; 3]);
            let normals = raw.normals.as_mut().unwrap();
            normals.resize(count, [0.; 3]);
            normals[count - 1][1] = f32::NAN;
            let err = backend()
                .denoise_viewport(raw, &AtomicBool::new(false))
                .unwrap_err();
            assert!(err.contains("auxiliary guide"));
            STATE.with(|s| assert_eq!(s.borrow().executions, 0));
        }

        #[test]
        fn viewport_reuses_rgba_and_matches_the_immutable_worker_with_transparency() {
            STATE.with(|s| *s.borrow_mut() = State::default());
            let cancel = AtomicBool::new(false);
            let mut raw = image();
            raw.pixels[2] = [0.; 4];
            raw.albedo.as_mut().unwrap()[2] = [0.; 3];
            raw.normals.as_mut().unwrap()[2] = [0.; 3];
            let pixels = raw.pixels.as_ptr();
            let reference = backend().worker().unwrap().denoise(&raw, &cancel).unwrap();
            let result = backend().denoise_viewport(raw, &cancel).unwrap();
            assert_eq!(result.pixels.as_ptr(), pixels);
            assert_eq!(result.pixels, reference.pixels);
            assert_eq!(result.samples, reference.samples);
            assert_eq!(result.shadow_catcher, reference.shadow_catcher);
            assert!(result.albedo.is_none() && result.normals.is_none());
            STATE.with(|s| {
                assert_eq!(s.borrow().live_filters, 0);
                assert_eq!(s.borrow().uncleared_releases, 0);
            });
        }

        #[test]
        fn each_auxiliary_or_beauty_failure_clears_callbacks_and_recovers_from_raw() {
            for phase in 1..=3 {
                for failure in 0..3 {
                    STATE.with(|s| *s.borrow_mut() = State::default());
                    let mut worker = backend().worker().unwrap();
                    STATE.with(|s| {
                        let mut s = s.borrow_mut();
                        if failure == 1 {
                            s.cancel_execute = phase;
                        } else if failure == 2 {
                            s.nonfinite_execute = phase;
                        } else {
                            s.fail_commit = phase;
                        }
                    });
                    let image = image();
                    let options = OidnOptions {
                        prefilter_auxiliary: true,
                    };
                    assert!(
                        worker
                            .denoise_with_options(&image, &AtomicBool::new(false), options)
                            .is_err()
                    );
                    assert!(worker.session.filter.is_null());
                    assert!(worker.last_statistics().is_none());
                    assert!(worker.session.auxiliary.iter().all(|f| f.is_null()));
                    STATE.with(|s| {
                        let mut s = s.borrow_mut();
                        assert_eq!(s.live_filters, 0);
                        assert_eq!(s.uncleared_releases, 0);
                        s.fail_commit = 0;
                        s.cancel_execute = 0;
                        s.nonfinite_execute = 0;
                    });
                    let recovered = worker
                        .denoise_with_options(&image, &AtomicBool::new(false), options)
                        .unwrap();
                    let fresh = backend()
                        .worker()
                        .unwrap()
                        .denoise_with_options(&image, &AtomicBool::new(false), options)
                        .unwrap();
                    assert_eq!(recovered.pixels, fresh.pixels);
                    assert_eq!(recovered.albedo, image.albedo);
                    assert_eq!(recovered.normals, image.normals);
                    assert_eq!(recovered.shadow_catcher, image.shadow_catcher);
                    drop(worker);
                    STATE.with(|s| {
                        assert_eq!(s.borrow().live_filters, 0);
                        assert_eq!(s.borrow().uncleared_releases, 0);
                    });
                }
            }
        }
    }
}
