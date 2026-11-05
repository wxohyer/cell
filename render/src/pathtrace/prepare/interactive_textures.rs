//! Explicit transient Model view policy. Source descriptors and proofs stay untouched.
use super::*;
use cell_3d::asset::{DecodedTextureMip, TexturePixels};
use std::{collections::BTreeMap, mem::size_of};
use textures::purpose;

const CACHED_ROWS: usize = 3;
const MAX_SCRATCH_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct InteractiveTextureEstimate {
    pub additional_peak_bytes: usize,
    /// Conservative RGBA8 output and mip descriptor bound, counted per binding.
    pub output_bytes: usize,
    /// Largest row working set plus conservative variant/index metadata.
    /// Source RGBA8 storage and output are excluded.
    pub scratch_bytes: usize,
}

struct TexturePlan {
    sizes: [[u32; 2]; 15],
    levels: usize,
    first: usize,
    output_bytes: usize,
    scratch_bytes: usize,
}

impl TexturePlan {
    fn new(texture: &TraceTexture, max_edge: u32) -> TraceResult<Self> {
        let (mut size, levels, _) = textures::dimensions(texture, true)?;
        let levels = levels as usize;
        let mut plan = Self {
            sizes: [[0; 2]; 15],
            levels,
            first: levels,
            output_bytes: 0,
            scratch_bytes: 0,
        };
        let mut output_texels = 0usize;
        for level in 0..levels {
            plan.sizes[level] = size;
            if size[0] <= max_edge && size[1] <= max_edge {
                plan.first = plan.first.min(level);
                output_texels = output_texels
                    .checked_add(size[0] as usize * size[1] as usize)
                    .ok_or("interactive texture overflow")?;
            }
            if texture.mips.len() == 1 && levels > 1 {
                let rows = (size[1] as usize).min(CACHED_ROWS);
                plan.scratch_bytes = plan
                    .scratch_bytes
                    .checked_add(size[0] as usize * rows * size_of::<[f32; 4]>())
                    .and_then(|n| n.checked_add(size_of::<RowCache>()))
                    .ok_or("interactive texture overflow")?;
            }
            size = size.map(|n| (n / 2).max(1));
        }
        if plan.first == levels {
            return Err("authored texture chain has no admitted interactive level".into());
        }
        // 限制派生输出，不再把未展开的高分辨率源当作 float scratch 收费。
        if output_texels > MAX_TEXELS {
            return Err("interactive texture output exceeds texel limit".into());
        }
        if plan.scratch_bytes > MAX_SCRATCH_BYTES {
            return Err("interactive texture row scratch exceeds limit".into());
        }
        plan.output_bytes = output_texels
            .checked_mul(4)
            .and_then(|n| n.checked_add((levels - plan.first) * size_of::<DecodedTextureMip>()))
            .ok_or("interactive texture overflow")?;
        Ok(plan)
    }
}

fn keys(
    scene: &TraceScene,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<BTreeMap<(usize, u8), usize>> {
    let mut keys = BTreeMap::new();
    for material in &scene.materials {
        for (role, b) in material.texture_bindings() {
            check()?;
            if b.texture >= scene.textures.len() {
                return Err("interactive texture index invalid".into());
            }
            keys.entry((b.texture, purpose(role))).or_insert(0);
        }
    }
    for (n, value) in keys.values_mut().enumerate() {
        check()?;
        *value = n;
    }
    Ok(keys)
}

pub fn estimate(scene: &TraceScene, max_edge: u32) -> TraceResult<InteractiveTextureEstimate> {
    estimate_with_check(scene, max_edge, &|| Ok(()))
}

fn estimate_with_check(
    scene: &TraceScene,
    max_edge: u32,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<InteractiveTextureEstimate> {
    check()?;
    if max_edge == 0 {
        return Err("interactive texture edge must be positive".into());
    }
    let mut bindings = 0usize;
    let mut output_bytes = 0usize;
    let mut row_bytes = 0usize;
    // 预估不创建索引；共享绑定的输出允许保守重复计费。
    for (_, binding) in scene.materials.iter().flat_map(|m| m.texture_bindings()) {
        check()?;
        bindings = bindings
            .checked_add(1)
            .ok_or("interactive texture overflow")?;
        let texture = scene
            .textures
            .get(binding.texture)
            .ok_or("interactive texture index invalid")?;
        let plan = TexturePlan::new(texture, max_edge)?;
        output_bytes = output_bytes
            .checked_add(plan.output_bytes)
            .ok_or("interactive texture overflow")?;
        row_bytes = row_bytes.max(plan.scratch_bytes);
    }
    // Covers the BTreeMap, result/source vectors and fixed planning state.
    let metadata = bindings
        .checked_mul(2048)
        .and_then(|n| n.checked_add(1024))
        .ok_or("interactive texture overflow")?;
    let scratch_bytes = row_bytes
        .checked_add(metadata)
        .ok_or("interactive texture overflow")?;
    if scratch_bytes > MAX_SCRATCH_BYTES {
        return Err("interactive texture scratch exceeds limit".into());
    }
    Ok(InteractiveTextureEstimate {
        additional_peak_bytes: output_bytes
            .checked_add(scratch_bytes)
            .ok_or("interactive texture overflow")?,
        output_bytes,
        scratch_bytes,
    })
}

struct RowCache {
    size: [u32; 2],
    rows: Vec<[f32; 4]>,
    cached: [Option<u32>; CACHED_ROWS],
}

impl RowCache {
    fn new(size: [u32; 2]) -> TraceResult<Self> {
        let count = size[0] as usize * (size[1] as usize).min(CACHED_ROWS);
        let mut rows = memory::reserved(count)?;
        rows.resize(count, [0.; 4]);
        Ok(Self {
            size,
            rows,
            cached: [None; CACHED_ROWS],
        })
    }

    fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        let slot = y as usize % CACHED_ROWS;
        debug_assert_eq!(self.cached[slot], Some(y));
        self.rows[slot * self.size[0] as usize + x as usize]
    }
}

fn encode(pixel: [f32; 4], purpose: u8) -> [u8; 4] {
    std::array::from_fn(|channel| {
        let v = pixel[channel];
        let v = if purpose == 0 && channel < 3 {
            if v <= 0.0031308 {
                12.92 * v
            } else {
                1.055 * v.powf(1. / 2.4) - 0.055
            }
        } else {
            v
        };
        (v.clamp(0., 1.) * 255.).round() as u8
    })
}

// 从 1×1 逐行请求父级；相邻 box 至多重叠一行，每一级只需三行缓存。
// 先在 f32 父级上执行原面积核，再写 RGBA8；输出量化不参与下一层过滤。
fn ensure_row(
    caches: &mut [RowCache],
    source: &DecodedTextureMip,
    purpose: u8,
    output: &mut [DecodedTextureMip],
    first: usize,
    y: u32,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<()> {
    let level = caches.len() - 1;
    let (current, parents) = caches.split_last_mut().unwrap();
    let slot = y as usize % CACHED_ROWS;
    if current.cached[slot] == Some(y) {
        return Ok(());
    }
    check()?;
    let width = current.size[0] as usize;
    let start = slot * width;
    if let Some(parent) = parents.last() {
        let [ya, yb] = textures::box_interval(parent.size[1], current.size[1], y);
        debug_assert!(yb.ceil() - ya.floor() <= CACHED_ROWS as f64);
        for sy in ya.floor() as u32..yb.ceil() as u32 {
            ensure_row(parents, source, purpose, output, first, sy, check)?;
        }
        let parent = parents.last().unwrap();
        for x in 0..width {
            if x % 4096 == 0 {
                check()?;
            }
            let x_bounds = textures::box_interval(parent.size[0], current.size[0], x as u32);
            current.rows[start + x] =
                textures::area_box(x_bounds, [ya, yb], |sx, sy| parent.pixel(sx, sy));
        }
    } else {
        let rgba = source.bytes().as_chunks::<4>().0;
        for x in 0..width {
            if x % 4096 == 0 {
                check()?;
            }
            current.rows[start + x] = textures::decode(&rgba[y as usize * width + x], purpose);
        }
    }
    current.cached[slot] = Some(y);
    if level >= first {
        let bytes = output[level - first].rgba8_bytes_mut().unwrap();
        debug_assert_eq!(bytes.len(), y as usize * width * 4);
        for (x, &pixel) in current.rows[start..start + width].iter().enumerate() {
            if x % 4096 == 0 {
                check()?;
            }
            bytes.extend_from_slice(&encode(pixel, purpose));
        }
    }
    Ok(())
}

fn derive_texture(
    texture: &TraceTexture,
    purpose: u8,
    plan: &TexturePlan,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<TraceTexture> {
    let mut mips = memory::reserved(plan.levels - plan.first)?;
    for &[width, height] in &plan.sizes[plan.first..plan.levels] {
        check()?;
        mips.push(DecodedTextureMip {
            width,
            height,
            pixels: TexturePixels::Rgba8Unorm(memory::reserved(
                width as usize * height as usize * 4,
            )?),
        });
    }
    if texture.mips.len() > 1 || plan.levels == 1 {
        // 作者链逐字节选层，不重建、不补尾，也不为复制创建 float 缓冲。
        for (output, source) in mips.iter_mut().zip(&texture.mips[plan.first..]) {
            for chunk in source.bytes().chunks(4096 * 4) {
                check()?;
                output.rgba8_bytes_mut().unwrap().extend_from_slice(chunk);
            }
        }
    } else {
        let mut caches = memory::reserved(plan.levels)?;
        for &size in &plan.sizes[..plan.levels] {
            check()?;
            caches.push(RowCache::new(size)?);
        }
        ensure_row(
            &mut caches,
            &texture.mips[0],
            purpose,
            &mut mips,
            plan.first,
            0,
            check,
        )?;
    }
    Ok(TraceTexture { mips })
}

pub fn derive(
    scene: &mut TraceScene,
    max_edge: u32,
    allowance: usize,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Vec<usize>> {
    let check = || {
        if cancelled() {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    };
    let forecast = estimate_with_check(scene, max_edge, &check)?;
    if forecast.additional_peak_bytes > allowance {
        return Err("interactive texture derivation exceeds admitted budget".into());
    }
    let mapping = keys(scene, &check)?;
    let mut result = memory::reserved(mapping.len())?;
    let mut sources = memory::reserved(mapping.len())?;
    for &(index, purpose) in mapping.keys() {
        check()?;
        let texture = &scene.textures[index];
        let plan = TexturePlan::new(texture, max_edge)?;
        result.push(derive_texture(texture, purpose, &plan, &check)?);
        sources.push(index);
    }
    check()?;
    for material in &mut scene.materials {
        for (role, b) in material
            .maps
            .iter_mut()
            .chain(material.specular_maps.iter_mut())
            .enumerate()
        {
            if let Some(b) = b {
                b.texture = mapping[&(b.texture, purpose(role))];
            }
        }
    }
    scene.textures = result;
    Ok(sources)
}

#[cfg(test)]
#[path = "interactive_texture_tests.rs"]
mod tests;
