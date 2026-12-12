//! One synchronous RT filter bound to the host's existing Metal command queue.
use super::{
    Api, Handle, OidnBackend, TraceImage, check_cancelled, execute, prepare_viewport, store_color,
    validate_snapshot,
};
use std::{
    ffi::{CStr, c_char, c_int},
    ptr,
    sync::{Arc, atomic::AtomicBool},
};

const METAL: c_int = 5;
const FLOAT3: c_int = 3;
type SetBufferImage =
    unsafe extern "C" fn(Handle, *const c_char, Handle, c_int, usize, usize, usize, usize, usize);

// SAFETY: T must be the exact OIDN 2 signature for name and the API must
// outlive every use of the function pointer.
unsafe fn symbol<T: Copy>(api: &Api, name: &CStr) -> Result<T, String> {
    unsafe { api._library.get::<T>(name.to_bytes_with_nul()) }
        .map(|function| *function)
        .map_err(|e| e.to_string())
}

/// A single worker owns this fixed-size session. The host keeps its device
/// reservation alive for the session and admits each synchronous GPU operation.
pub struct MetalViewport {
    api: Arc<Api>,
    _queue: wgpu::Queue,
    size: [u32; 2],
    device: Handle,
    filter: Handle,
    buffer: Handle,
    data: *mut f32,
    release_buffer: unsafe extern "C" fn(Handle),
}

impl Drop for MetalViewport {
    fn drop(&mut self) {
        // SAFETY: synchronous calls have returned. Release bindings before the
        // buffer, device and queue, including on partially initialized paths.
        unsafe {
            if !self.filter.is_null() {
                (self.api.release_filter)(self.filter);
            }
            if !self.buffer.is_null() {
                (self.release_buffer)(self.buffer);
            }
            if !self.device.is_null() {
                (self.api.release_device)(self.device);
            }
        }
    }
}

impl OidnBackend {
    /// Create on the worker that will own the filter. Missing Metal support
    /// leaves the CPU API usable, including with older OIDN 2 libraries.
    pub fn metal_viewport(
        &self,
        queue: &wgpu::Queue,
        size: [u32; 2],
    ) -> Result<MetalViewport, String> {
        let bytes = MetalViewport::buffer_bytes(size)? as usize;
        let [w, h] = size.map(|v| v as usize);
        let count = w * h;
        let api = &self.api;
        // SAFETY: borrow the native queue without destroying it or accessing
        // wgpu resources. The cloned Queue outlives the OIDN device. All extra
        // functions follow the OIDN 2 C ABI and the session retains the library.
        unsafe {
            let queue_guard = queue
                .as_hal::<wgpu::hal::api::Metal>()
                .ok_or("OIDN needs a Metal queue")?;
            let raw: Handle = ptr::from_ref(queue_guard.as_raw()).cast_mut().cast();
            let new_device: unsafe extern "C" fn(*const Handle, c_int) -> Handle =
                symbol(api, c"oidnNewMetalDevice")?;
            let device_int: unsafe extern "C" fn(Handle, *const c_char) -> c_int =
                symbol(api, c"oidnGetDeviceInt")?;
            let allocate: unsafe extern "C" fn(Handle, usize) -> Handle =
                symbol(api, c"oidnNewBuffer")?;
            let data: unsafe extern "C" fn(Handle) -> Handle = symbol(api, c"oidnGetBufferData")?;
            let bind: SetBufferImage = symbol(api, c"oidnSetFilterImage")?;
            let set_int: unsafe extern "C" fn(Handle, *const c_char, c_int) =
                symbol(api, c"oidnSetFilterInt")?;
            let mut m = MetalViewport {
                api: api.clone(),
                _queue: queue.clone(),
                size,
                release_buffer: symbol(api, c"oidnReleaseBuffer")?,
                device: new_device(&raw, 1),
                filter: ptr::null_mut(),
                buffer: ptr::null_mut(),
                data: ptr::null_mut(),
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

            // oidnNewBuffer guarantees host and device access. Initialize the
            // complete allocation before ever forming a typed slice over it.
            m.buffer = allocate(d, bytes);
            api.check(d, "allocate Metal buffer")?;
            if m.buffer.is_null() {
                return Err("missing Metal buffer".into());
            }
            m.data = data(m.buffer).cast();
            api.check(d, "map Metal buffer")?;
            if m.data.is_null() || !m.data.is_aligned() {
                return Err("invalid Metal buffer mapping".into());
            }
            m.data.write_bytes(0, bytes / size_of::<f32>());
            m.filter = (api.new_filter)(d, c"RT".as_ptr());
            api.check(d, "create Metal RT")?;
            if m.filter.is_null() {
                return Err("missing Metal filter".into());
            }
            (api.set_bool)(m.filter, c"hdr".as_ptr(), true);
            set_int(
                m.filter,
                c"maxMemoryMB".as_ptr(),
                MetalViewport::MAX_MEMORY_MB as c_int,
            );
            // Float3 beauty and output alias the RGB lanes of an RGBA pixel.
            for (name, offset, stride) in [
                (c"color", 0, 16),
                (c"output", 0, 16),
                (c"albedo", count * 16, 12),
                (c"normal", count * 28, 12),
            ] {
                bind(
                    m.filter,
                    name.as_ptr(),
                    m.buffer,
                    FLOAT3,
                    w,
                    h,
                    offset,
                    stride,
                    0,
                );
            }
            api.check(d, "configure Metal RT")?;
            (api.commit_filter)(m.filter);
            api.check(d, "commit Metal RT")?;
            Ok(m)
        }
    }
}

struct Planes<'a> {
    pixels: &'a mut [[f32; 4]],
    albedo: &'a mut [[f32; 3]],
    normals: &'a mut [[f32; 3]],
}

impl MetalViewport {
    /// Requested OIDN scratch target. SDK and driver allocations may exceed it.
    pub const MAX_MEMORY_MB: u32 = 128;

    /// Explicit host-visible allocation, separate from the filter scratch target.
    pub fn buffer_bytes([width, height]: [u32; 2]) -> Result<u64, String> {
        let count = u64::from(width) * u64::from(height);
        if !(1..=16_777_216).contains(&count) {
            return Err("OIDN snapshot exceeds the 16 megapixel budget or is empty".into());
        }
        Ok(count * 40)
    }

    fn planes(&mut self) -> Planes<'_> {
        let count = self.size[0] as usize * self.size[1] as usize;
        // SAFETY: the checked, aligned buffer contains 10 initialized f32s per
        // pixel. Exclusive borrowing ends before each synchronous GPU call.
        let all = unsafe { std::slice::from_raw_parts_mut(self.data, count * 10) };
        let (pixels, guides) = all.split_at_mut(count * 4);
        let (albedo, normals) = guides.split_at_mut(count * 3);
        Planes {
            pixels: bytemuck::cast_slice_mut(pixels),
            albedo: bytemuck::cast_slice_mut(albedo),
            normals: bytemuck::cast_slice_mut(normals),
        }
    }

    /// Exercise the committed filter, including lazy SDK initialization, using
    /// only the session's own allocation. Every request replaces all planes.
    pub fn warm(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        check_cancelled(cancel)?;
        let planes = self.planes();
        planes.pixels.fill([0.25, 0.125, 0.0625, 1.]);
        planes.albedo.fill([0.4, 0.2, 0.1]);
        planes.normals.fill([0., 0., 1.]);
        self.run(cancel)
    }

    fn run(&self, cancel: &AtomicBool) -> Result<(), String> {
        execute(
            &self.api,
            self.device,
            self.filter,
            cancel,
            false,
            "Metal RT",
        )
    }

    /// On error the complete, original snapshot remains available to the CPU.
    pub fn denoise(&mut self, image: &mut TraceImage, cancel: &AtomicBool) -> Result<(), String> {
        self.denoise_with_ready(image, cancel, || {})
    }

    pub(super) fn denoise_with_ready(
        &mut self,
        image: &mut TraceImage,
        cancel: &AtomicBool,
        ready: impl FnOnce(),
    ) -> Result<(), String> {
        check_cancelled(cancel)?;
        image.validate_diagnostics()?;
        if image.debug_mode != 0 || self.size != [image.width, image.height] {
            return Err("Metal RT requires a matching beauty snapshot".into());
        }
        let count = validate_snapshot(image, cancel)?;
        let (Some(albedo), Some(normals)) = (&image.albedo, &image.normals) else {
            return Err("Metal RT requires both guides".into());
        };
        if albedo.len() != count || normals.len() != count {
            return Err("Metal RT guide dimensions do not match".into());
        }
        let planes = self.planes();
        planes.pixels.copy_from_slice(&image.pixels);
        planes.albedo.copy_from_slice(albedo);
        planes.normals.copy_from_slice(normals);
        prepare_viewport(
            planes.pixels,
            Some(planes.albedo),
            Some(planes.normals),
            image.background_mode != 0,
            cancel,
        )?;
        ready();
        self.run(cancel)?;
        publish(image, self.planes().pixels, cancel)
    }
}

fn publish(
    image: &mut TraceImage,
    pixels: &mut [[f32; 4]],
    cancel: &AtomicBool,
) -> Result<(), String> {
    for (i, (out, raw)) in pixels.iter_mut().zip(&image.pixels).enumerate() {
        if i % 16384 == 0 {
            check_cancelled(cancel)?;
        }
        let [r, g, b, _] = *out;
        out[3] = raw[3];
        store_color(out, [r, g, b], image.background_mode != 0)?;
    }
    // Everything fallible, including cancellation, precedes the sole write.
    check_cancelled(cancel)?;
    image.pixels.copy_from_slice(pixels);
    image.albedo = None;
    image.normals = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_buffer_includes_all_planes_and_rejects_invalid_sizes() {
        assert_eq!(MetalViewport::buffer_bytes([960, 600]).unwrap(), 23_040_000);
        assert_eq!(MetalViewport::buffer_bytes([4096, 4096]).unwrap(), 40 << 24);
        for size in [[0, 1], [4096, 4097], [u32::MAX, u32::MAX]] {
            assert!(MetalViewport::buffer_bytes(size).is_err());
        }
    }

    #[test]
    fn reject_entire_metal_result_before_touching_cpu_snapshot() {
        let mut image = TraceImage {
            width: 2,
            height: 1,
            epoch: 5,
            debug_mode: 0,
            background_mode: 4,
            pixels: vec![[0.125, 0., 0., 0.25], [0.; 4]],
            samples: vec![4, 8],
            albedo: Some(vec![[0.125; 3], [0.; 3]]),
            normals: Some(vec![[0., 0., 0.25], [0.; 3]]),
            shadow_catcher: Some(vec![[0.5, 0.25, 0.25]; 2]),
            invalid_samples: 0,
            diagnostics: Default::default(),
        };
        let original = image.clone();
        let filtered = [[1., -1., 0.5, 1.], [1.; 4]];
        let mut invalid = filtered;
        invalid[1][2] = f32::NAN;
        let cancel = AtomicBool::new(false);
        assert!(publish(&mut image, &mut invalid, &cancel).is_err());
        let mut valid = filtered;
        assert!(publish(&mut image, &mut valid, &AtomicBool::new(true)).is_err());
        assert_eq!(image.pixels, original.pixels);
        assert_eq!(image.normals, original.normals);
        assert_eq!(image.albedo, original.albedo);
        publish(&mut image, &mut valid, &cancel).unwrap();
        assert_eq!(image.pixels, [[0.25, 0., 0.125, 0.25], [0.; 4]]);
        assert!(image.albedo.is_none() && image.normals.is_none());
        assert_eq!(image.epoch, original.epoch);
        assert_eq!(image.shadow_catcher, original.shadow_catcher);
        assert_eq!(image.samples, original.samples);
    }
}
