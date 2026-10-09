//! Fixed-memory RGBA8 PNG encoding. Stored DEFLATE only; no render algorithm.
use std::io::Write;
const BLOCK: usize = 65535;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PngEstimate {
    pub output_bytes: u64,
    pub scratch_bytes: usize,
}
#[derive(Clone, Debug)]
pub struct PngReceipt {
    pub bytes: u64,
    pub sha256: [u8; 32],
    pub scratch_capacity_bytes: usize,
}
pub fn estimate(width: u32, height: u32) -> Result<PngEstimate, String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("PNG dimensions must be 1..8192".into());
    }
    let filtered = u64::from(width)
        .checked_mul(4)
        .and_then(|n| n.checked_add(1))
        .and_then(|n| n.checked_mul(u64::from(height)))
        .ok_or("PNG layout overflow")?;
    let blocks = filtered.div_ceil(BLOCK as u64);
    // signature + IHDR + IEND + zlib header/adler IDATs + one stored-block IDAT per block.
    let output_bytes = filtered
        .checked_add(blocks.checked_mul(17).ok_or("PNG block overflow")?)
        .and_then(|n| n.checked_add(75))
        .ok_or("PNG output overflow")?;
    Ok(PngEstimate {
        output_bytes,
        scratch_bytes: BLOCK
            + std::mem::size_of::<Stream<'static, std::io::Sink>>()
            + std::mem::size_of::<Vec<u8>>()
            + std::mem::size_of::<crc32fast::Hasher>()
            + 13
            + 5
            + 4,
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
        use sha2::Digest;
        let next = self
            .bytes
            .checked_add(data.len() as u64)
            .ok_or("PNG byte overflow")?;
        if next > self.max {
            return Err("PNG output exceeds admission".into());
        }
        self.writer.write_all(data).map_err(|e| e.to_string())?;
        self.hash.update(data);
        self.bytes = next;
        Ok(())
    }
    fn chunk(&mut self, kind: &[u8; 4], prefix: &[u8], payload: &[u8]) -> Result<(), String> {
        let len = prefix
            .len()
            .checked_add(payload.len())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("PNG chunk overflow")?;
        let mut crc = crc32fast::Hasher::new();
        crc.update(kind);
        crc.update(prefix);
        crc.update(payload);
        self.bytes(&len.to_be_bytes())?;
        self.bytes(kind)?;
        self.bytes(prefix)?;
        self.bytes(payload)?;
        self.bytes(&crc.finalize().to_be_bytes())
    }
}
/// Admission precedes the only payload allocation. Caller accounts borrowed RGBA
/// and output/report coexistence; no full encoded-image Vec is created.
pub fn write_rgba8<W: Write, G>(
    writer: &mut W,
    rgba: &[u8],
    width: u32,
    height: u32,
    cancel: &dyn Fn() -> bool,
    admit: impl FnOnce(usize) -> Result<G, String>,
) -> Result<PngReceipt, String> {
    use sha2::Digest;
    let estimate = estimate(width, height)?;
    if cancel() {
        return Err("PNG cancelled".into());
    }
    let row = (width as usize).checked_mul(4).ok_or("PNG row overflow")?;
    if rgba.len()
        != row
            .checked_mul(height as usize)
            .ok_or("PNG input overflow")?
    {
        return Err("PNG RGBA length mismatch".into());
    }
    let _admission_guard = admit(estimate.scratch_bytes)?;
    let mut block = Vec::new();
    block
        .try_reserve_exact(BLOCK)
        .map_err(|_| "PNG block allocation failed")?;
    if block.capacity() > BLOCK {
        return Err("PNG block capacity exceeds admission".into());
    }
    let mut stream = Stream {
        writer,
        hash: sha2::Sha256::new(),
        bytes: 0,
        max: estimate.output_bytes,
    };
    stream.bytes(b"\x89PNG\r\n\x1a\n")?;
    let mut ihdr = [0u8; 13];
    ihdr[..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    stream.chunk(b"IHDR", &[], &ihdr)?;
    stream.chunk(b"IDAT", &[], &[0x78, 0x01])?;
    let filtered = (row + 1)
        .checked_mul(height as usize)
        .ok_or("PNG filtered overflow")?;
    let mut emitted = 0usize;
    let (mut a, mut b) = (1u32, 0u32);
    for line in rgba.chunks_exact(row) {
        if cancel() {
            return Err("PNG cancelled".into());
        }
        for byte in std::iter::once(0u8).chain(line.iter().copied()) {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
            block.push(byte);
            emitted += 1;
            if block.len() == BLOCK || emitted == filtered {
                if cancel() {
                    return Err("PNG cancelled".into());
                }
                let len = block.len() as u16;
                let [l, h] = len.to_le_bytes();
                let [nl, nh] = (!len).to_le_bytes();
                stream.chunk(
                    b"IDAT",
                    &[u8::from(emitted == filtered), l, h, nl, nh],
                    &block,
                )?;
                block.clear();
            }
        }
    }
    stream.chunk(b"IDAT", &[], &((b << 16) | a).to_be_bytes())?;
    stream.chunk(b"IEND", &[], &[])?;
    if stream.bytes != estimate.output_bytes {
        return Err("PNG byte forecast mismatch".into());
    }
    let sha256 = stream.hash.finalize().into();
    Ok(PngReceipt {
        bytes: stream.bytes,
        sha256,
        scratch_capacity_bytes: block.capacity(),
    })
}
#[cfg(test)]
#[path = "recipe_render_png_tests.rs"]
mod tests;
