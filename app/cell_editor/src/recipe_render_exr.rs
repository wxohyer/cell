//! Bounded single-part scanline FLOAT OpenEXR. Scene-linear Rec.709, associated alpha.
//! No exposure, display curve, compression, full-image copy, seek or offset-table allocation.
use render::pathtrace::tracer::TraceImage;
use sha2::Digest;
use std::io::Write;

const CHANNEL_BYTES: usize = 4 * 18 + 1;
const fn attribute_bytes(name: &[u8], kind: &[u8], payload: usize) -> usize {
    name.len() + kind.len() + 4 + payload
}
const HEADER_BYTES: usize = 8
    + attribute_bytes(b"channels\0", b"chlist\0", CHANNEL_BYTES)
    + attribute_bytes(b"compression\0", b"compression\0", 1)
    + attribute_bytes(b"dataWindow\0", b"box2i\0", 16)
    + attribute_bytes(b"displayWindow\0", b"box2i\0", 16)
    + attribute_bytes(b"lineOrder\0", b"lineOrder\0", 1)
    + attribute_bytes(b"pixelAspectRatio\0", b"float\0", 4)
    + attribute_bytes(b"screenWindowCenter\0", b"v2f\0", 8)
    + attribute_bytes(b"screenWindowWidth\0", b"float\0", 4)
    + attribute_bytes(b"chromaticities\0", b"chromaticities\0", 32)
    + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExrEstimate {
    pub output_bytes: u64,
    pub scratch_bytes: usize,
    pub row_bytes: usize,
}
#[derive(Clone, Debug)]
pub struct ExrReceipt {
    pub bytes: u64,
    pub sha256: [u8; 32],
    pub scratch_capacity_bytes: usize,
}
pub fn estimate(width: u32, height: u32) -> Result<ExrEstimate, String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("EXR dimensions must be 1..8192".into());
    }
    let row_bytes = (width as usize).checked_mul(16).ok_or("EXR row overflow")?;
    let output_bytes = (HEADER_BYTES as u64)
        .checked_add(
            u64::from(height)
                .checked_mul(8)
                .ok_or("EXR offsets overflow")?,
        )
        .and_then(|n| n.checked_add(u64::from(height) * (8 + row_bytes as u64)))
        .ok_or("EXR output overflow")?;
    // Declared logical scratch: one row Vec/header, Stream/hash and receipt,
    // plus 128 bytes for window16 + primaries32 + offset8 + channel scalars16
    // + magic/version/attribute/row/value scalars24 (96 bytes, with spare32).
    // Compiler/iterator frames, allocator overhead, borrowed image and caller
    // IO are excluded; this is not a complete CPU heap/stack/RSS qualification.
    let scratch_bytes = row_bytes
        .checked_add(std::mem::size_of::<Vec<u8>>())
        .and_then(|n| n.checked_add(std::mem::size_of::<Stream<'static, std::io::Sink>>()))
        .and_then(|n| n.checked_add(std::mem::size_of::<ExrReceipt>() + 128))
        .ok_or("EXR scratch overflow")?;
    Ok(ExrEstimate {
        output_bytes,
        scratch_bytes,
        row_bytes,
    })
}
struct Stream<'a, W: Write> {
    writer: &'a mut W,
    hash: sha2::Sha256,
    bytes: u64,
    max: u64,
}
impl<W: Write> Stream<'_, W> {
    fn bytes(&mut self, data: &[u8]) -> Result<(), String> {
        let next = self
            .bytes
            .checked_add(data.len() as u64)
            .ok_or("EXR byte overflow")?;
        if next > self.max {
            return Err("EXR output exceeds admission".into());
        }
        self.writer.write_all(data).map_err(|e| e.to_string())?;
        self.hash.update(data);
        self.bytes = next;
        Ok(())
    }
    fn attribute_header(&mut self, name: &[u8], kind: &[u8], len: usize) -> Result<(), String> {
        self.bytes(name)?;
        self.bytes(kind)?;
        self.bytes(
            &i32::try_from(len)
                .map_err(|_| "EXR attribute overflow")?
                .to_le_bytes(),
        )
    }
    fn attribute(&mut self, name: &[u8], kind: &[u8], value: &[u8]) -> Result<(), String> {
        self.attribute_header(name, kind, value.len())?;
        self.bytes(value)
    }
    fn header(&mut self, width: u32, height: u32) -> Result<(), String> {
        self.bytes(&20000630u32.to_le_bytes())?;
        self.bytes(&2u32.to_le_bytes())?;
        self.attribute_header(b"channels\0", b"chlist\0", CHANNEL_BYTES)?;
        for name in [b"A\0", b"B\0", b"G\0", b"R\0"] {
            self.bytes(name)?;
            self.bytes(&2i32.to_le_bytes())?; // FLOAT
            self.bytes(&[0, 0, 0, 0])?; // pLinear=false, reserved
            self.bytes(&1i32.to_le_bytes())?;
            self.bytes(&1i32.to_le_bytes())?;
        }
        self.bytes(&[0])?;
        self.attribute(b"compression\0", b"compression\0", &[0])?;
        let mut window = [0u8; 16];
        window[8..12].copy_from_slice(&((width - 1) as i32).to_le_bytes());
        window[12..].copy_from_slice(&((height - 1) as i32).to_le_bytes());
        self.attribute(b"dataWindow\0", b"box2i\0", &window)?;
        self.attribute(b"displayWindow\0", b"box2i\0", &window)?;
        self.attribute(b"lineOrder\0", b"lineOrder\0", &[0])?;
        self.attribute(b"pixelAspectRatio\0", b"float\0", &1f32.to_le_bytes())?;
        self.attribute(b"screenWindowCenter\0", b"v2f\0", &[0; 8])?;
        self.attribute(b"screenWindowWidth\0", b"float\0", &1f32.to_le_bytes())?;
        let mut primaries = [0u8; 32];
        for (slot, value) in primaries
            .chunks_exact_mut(4)
            .zip([0.64f32, 0.33, 0.30, 0.60, 0.15, 0.06, 0.3127, 0.3290])
        {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        self.attribute(b"chromaticities\0", b"chromaticities\0", &primaries)?;
        self.bytes(&[0])?;
        if self.bytes != HEADER_BYTES as u64 {
            return Err("EXR header forecast mismatch".into());
        }
        Ok(())
    }
}
/// Validate before writing or allocating. The Host separately proves completed
/// Job/source/permission/export identity; this validates the encoded image model.
pub fn validate_image(image: &TraceImage) -> Result<ExrEstimate, String> {
    validate_image_with_cancel(image, &|| false)
}
fn validate_image_with_cancel(
    image: &TraceImage,
    cancel: &dyn Fn() -> bool,
) -> Result<ExrEstimate, String> {
    let layout = estimate(image.width, image.height)?;
    image.validate_diagnostics()?;
    if image.debug_mode != 0 || image.shadow_catcher.is_some() || image.background_mode > 4 {
        return Err("linear EXR currently supports Beauty without shadow catcher".into());
    }
    if image.pixels.len() != image.width as usize * image.height as usize {
        return Err("EXR pixel length mismatch".into());
    }
    for row in image.pixels.chunks_exact(image.width as usize) {
        if cancel() {
            return Err("EXR cancelled".into());
        }
        if row.iter().any(|pixel| {
            pixel.iter().any(|value| !value.is_finite() || *value < 0.) || pixel[3] > 1.
        }) {
            return Err("EXR requires finite nonnegative radiance and valid coverage".into());
        }
    }
    Ok(layout)
}
/// FLOAT channels preserve original foreground radiance bits. Transparent output
/// keeps associated RGB and coverage; fixed backgrounds composite in linear light.
/// Environment background is already in raw RGB. No whole-image RGBA is allocated.
pub fn write_trace_image<W: Write, G>(
    writer: &mut W,
    image: &TraceImage,
    cancel: &dyn Fn() -> bool,
    admit: impl FnOnce(usize) -> Result<G, String>,
) -> Result<ExrReceipt, String> {
    if cancel() {
        return Err("EXR cancelled".into());
    }
    let layout = validate_image_with_cancel(image, cancel)?;
    let _admission = admit(layout.scratch_bytes)?;
    let mut row = Vec::new();
    row.try_reserve_exact(layout.row_bytes)
        .map_err(|_| "EXR row allocation failed")?;
    if row.capacity() > layout.row_bytes {
        return Err("EXR row capacity exceeds admission".into());
    }
    let mut stream = Stream {
        writer,
        hash: sha2::Sha256::new(),
        bytes: 0,
        max: layout.output_bytes,
    };
    stream.header(image.width, image.height)?;
    let first_chunk = HEADER_BYTES as u64 + u64::from(image.height) * 8;
    for y in 0..image.height {
        if cancel() {
            return Err("EXR cancelled".into());
        }
        let offset = first_chunk + u64::from(y) * (8 + layout.row_bytes as u64);
        stream.bytes(&offset.to_le_bytes())?;
    }
    let background = match image.background_mode {
        1 => 1.,
        2 => 0.18,
        _ => 0.,
    };
    for (y, pixels) in image.pixels.chunks_exact(image.width as usize).enumerate() {
        if cancel() {
            return Err("EXR cancelled".into());
        }
        row.clear();
        for channel in [3usize, 2, 1, 0] {
            for pixel in pixels {
                let coverage = pixel[3];
                let value = if channel == 3 {
                    if image.background_mode == 4 {
                        coverage
                    } else {
                        1.
                    }
                } else if background != 0. {
                    pixel[channel] + (1. - coverage) * background
                } else {
                    pixel[channel]
                };
                if !value.is_finite() {
                    return Err("EXR linear composite overflow".into());
                }
                row.extend_from_slice(&value.to_le_bytes());
            }
        }
        stream.bytes(&(y as i32).to_le_bytes())?;
        stream.bytes(&(layout.row_bytes as i32).to_le_bytes())?;
        stream.bytes(&row)?;
    }
    if cancel() {
        return Err("EXR cancelled".into());
    }
    if stream.bytes != layout.output_bytes {
        return Err("EXR output forecast mismatch".into());
    }
    Ok(ExrReceipt {
        bytes: stream.bytes,
        sha256: stream.hash.finalize().into(),
        scratch_capacity_bytes: row.capacity(),
    })
}

#[cfg(test)]
#[path = "recipe_render_exr_tests.rs"]
mod tests;
