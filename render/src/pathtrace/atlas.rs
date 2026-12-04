//! Skyline Bottom-Left `RGBA8Unorm` 2D array texture atlas packer.
//! Packs arbitrary-resolution material textures into tight `texture_2d_array<f32>` pages,
//! avoiding WebGPU storage-buffer size limits and per-texel `[f32; 4]` expansion.
use super::input::{TraceMaterial, TraceResult, TraceTexture, TraceTextureBinding};
use bytemuck::{Pod, Zeroable};
use cell_3d::asset::{FilterMode, WrapMode};

/// 48 bytes (3 × `vec4<u32>`) describing one bound texture role in `scene_materials_lights`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuTextureInfo {
    /// `offset_x`, `offset_y`, `width`, `height` in texels within `layer`.
    pub rect: [u32; 4],
    /// `[0]`: layer index, `[1]`: flags (`wrap_u | wrap_v<<2 | nearest<<4 | srgb<<5 | uv_set<<6`),
    /// `[2..4]`: UV offset `(tx, ty)` as `f32` bits.
    pub meta_and_offset: [u32; 4],
    /// `[0..2]`: UV scale `(sx, sy)` as `f32` bits, `[2..4]`: `(cos r, sin r)` as `f32` bits.
    pub scale_and_rot: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct PackedAtlas {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    /// Tightly packed `width * height * 4` bytes per layer (`layers` layers total).
    pub data: Vec<u8>,
    pub infos: Vec<GpuTextureInfo>,
}

impl Default for PackedAtlas {
    fn default() -> Self {
        Self {
            width: 1,
            height: 1,
            layers: 1,
            data: vec![255, 255, 255, 255],
            infos: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
struct PlacedRect {
    layer: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

struct SkylinePage {
    width: u32,
    height: u32,
    /// `(x, width, y_top)` segments sorted by `x`.
    nodes: Vec<(u32, u32, u32)>,
}

impl SkylinePage {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            nodes: vec![(0, width, 0)],
        }
    }

    fn try_insert(&mut self, rw: u32, rh: u32) -> Option<(u32, u32)> {
        if rw > self.width || rh > self.height {
            return None;
        }
        let mut best_y = u32::MAX;
        let mut best_x = u32::MAX;
        let mut best_idx = None;

        for i in 0..self.nodes.len() {
            let x = self.nodes[i].0;
            if x + rw > self.width {
                break;
            }
            let mut width_left = rw;
            let mut j = i;
            let mut y = 0u32;
            while width_left > 0 {
                if j >= self.nodes.len() {
                    y = u32::MAX;
                    break;
                }
                y = y.max(self.nodes[j].2);
                if y + rh > self.height {
                    y = u32::MAX;
                    break;
                }
                width_left = width_left.saturating_sub(self.nodes[j].1);
                j += 1;
            }
            if y < best_y || (y == best_y && x < best_x) {
                best_y = y;
                best_x = x;
                best_idx = Some(i);
            }
        }

        let idx = best_idx?;
        let new_node = (best_x, rw, best_y + rh);
        self.nodes.insert(idx, new_node);

        let i = idx + 1;
        while i < self.nodes.len() {
            let prev_end = self.nodes[idx].0 + self.nodes[idx].1;
            if self.nodes[i].0 < prev_end {
                let shrink = prev_end - self.nodes[i].0;
                if self.nodes[i].1 <= shrink {
                    self.nodes.remove(i);
                    continue;
                } else {
                    self.nodes[i].0 += shrink;
                    self.nodes[i].1 -= shrink;
                    break;
                }
            } else {
                break;
            }
        }
        // Merge adjacent colinear skyline segments.
        let mut k = 0;
        while k + 1 < self.nodes.len() {
            if self.nodes[k].2 == self.nodes[k + 1].2 {
                self.nodes[k].1 += self.nodes[k + 1].1;
                self.nodes.remove(k + 1);
            } else {
                k += 1;
            }
        }
        Some((best_x, best_y))
    }
}

fn wrap_code(mode: WrapMode) -> u32 {
    match mode {
        WrapMode::Repeat => 0,
        WrapMode::ClampToEdge => 1,
        WrapMode::MirroredRepeat => 2,
    }
}

fn role_is_srgb(slot: usize) -> bool {
    // 0: BaseColor, 3: Emissive, 5: SpecularColor, 10: SheenColor.
    matches!(slot, 0 | 3 | 5 | 10)
}

fn select_mip<'a>(tex: &'a TraceTexture, max_dim: u32) -> TraceResult<(u32, u32, &'a [u8])> {
    let count = tex.mip_count();
    if count == 0 {
        return Err("Trace texture has no mip levels".into());
    }
    let chosen = (0..count)
        .filter_map(|i| tex.mip_at(i))
        .find(|m| m.width <= max_dim && m.height <= max_dim)
        .or_else(|| tex.mip_at(count - 1))
        .unwrap();
    if chosen.width == 0 || chosen.height == 0 || chosen.width > max_dim || chosen.height > max_dim
    {
        return Err("Trace texture exceeds device 2D dimension limit".into());
    }
    let rgba = chosen
        .rgba8_bytes()
        .ok_or("Material texture atlas requires RGBA8Unorm mip data")?;
    let expected = (chosen.width as usize)
        .checked_mul(chosen.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Trace texture byte size overflow")?;
    if rgba.len() != expected {
        return Err("Trace texture RGBA8 byte length mismatch".into());
    }
    Ok((chosen.width, chosen.height, rgba))
}

pub fn pack_material_atlas(
    textures: &[TraceTexture],
    materials: &[TraceMaterial],
    max_dim: u32,
    max_layers: u32,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<(PackedAtlas, Vec<[i32; 13]>)> {
    let max_dim = max_dim.clamp(64, 4096);
    let max_layers = max_layers.clamp(1, 256);

    // Collect referenced texture indices so unused textures never consume GPU VRAM.
    let mut used = vec![false; textures.len()];
    for mat in materials {
        for (_, binding) in mat.texture_bindings() {
            let slot = used
                .get_mut(binding.texture)
                .ok_or("Material texture index out of bounds")?;
            *slot = true;
        }
    }

    let mut active: Vec<(usize, u32, u32, &[u8])> = Vec::new();
    let mut max_w = 1u32;
    let mut max_h = 1u32;
    let mut total_area = 0u64;
    for (idx, tex) in textures.iter().enumerate() {
        if !used[idx] {
            continue;
        }
        if cancelled() {
            return Err("Texture atlas packing cancelled".into());
        }
        let (w, h, bytes) = select_mip(tex, max_dim)?;
        max_w = max_w.max(w);
        max_h = max_h.max(h);
        total_area += u64::from(w) * u64::from(h);
        active.push((idx, w, h, bytes));
    }

    if active.is_empty() {
        return Ok((PackedAtlas::default(), vec![[-1; 13]; materials.len()]));
    }

    // Choose compact power-of-two page dimensions sized to the actual textures.
    let target_side = ((total_area as f64 * 1.25).sqrt().ceil() as u32)
        .next_power_of_two()
        .clamp(64, max_dim);
    let page_w = max_w.next_power_of_two().max(target_side).min(max_dim);
    let page_h = max_h
        .next_power_of_two()
        .max(((total_area.div_ceil(u64::from(page_w)) as u32).next_power_of_two()).min(target_side))
        .min(max_dim);

    // Sort descending by height then width for Skyline efficiency.
    active.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.1.cmp(&a.1)));

    let mut pages: Vec<SkylinePage> = Vec::new();
    let mut placements: Vec<Option<PlacedRect>> = vec![None; textures.len()];
    for &(tex_idx, w, h, _) in &active {
        let mut placed = None;
        for (layer_idx, page) in pages.iter_mut().enumerate() {
            if let Some((x, y)) = page.try_insert(w, h) {
                placed = Some(PlacedRect {
                    layer: layer_idx as u32,
                    x,
                    y,
                    width: w,
                    height: h,
                });
                break;
            }
        }
        if placed.is_none() {
            if pages.len() as u32 >= max_layers {
                return Err("Material texture atlas exceeds max 2D array layers".into());
            }
            let layer_idx = pages.len() as u32;
            let mut page = SkylinePage::new(page_w, page_h);
            let (x, y) = page
                .try_insert(w, h)
                .ok_or("Texture exceeds atlas page dimensions")?;
            pages.push(page);
            placed = Some(PlacedRect {
                layer: layer_idx,
                x,
                y,
                width: w,
                height: h,
            });
        }
        placements[tex_idx] = placed;
    }

    let layers = pages.len() as u32;
    let layer_bytes = (page_w as usize)
        .checked_mul(page_h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Atlas page byte overflow")?;
    let total_bytes = layer_bytes
        .checked_mul(layers as usize)
        .ok_or("Atlas total byte overflow")?;
    let mut data = Vec::new();
    data.try_reserve_exact(total_bytes)
        .map_err(|_| "Cannot allocate CPU atlas staging buffer")?;
    data.resize(total_bytes, 0u8);

    for (tex_idx, w, h, src) in active {
        if cancelled() {
            return Err("Texture atlas copy cancelled".into());
        }
        let rect = placements[tex_idx].expect("placed texture");
        let dst_layer = rect.layer as usize * layer_bytes;
        let row_bytes = w as usize * 4;
        for row in 0..(h as usize) {
            let src_off = row * row_bytes;
            let dst_off =
                dst_layer + ((rect.y as usize + row) * page_w as usize + rect.x as usize) * 4;
            data[dst_off..dst_off + row_bytes].copy_from_slice(&src[src_off..src_off + row_bytes]);
        }
    }

    let mut infos = Vec::new();
    let mut material_slots = Vec::with_capacity(materials.len());
    for mat in materials {
        let mut slots = [-1i32; 13];
        for (role, binding) in mat.texture_bindings() {
            let rect = placements[binding.texture].ok_or("Missing placed atlas texture")?;
            let info_index = i32::try_from(infos.len()).map_err(|_| "Too many texture bindings")?;
            infos.push(encode_texture_info(rect, role, binding));
            slots[role] = info_index;
        }
        material_slots.push(slots);
    }

    Ok((
        PackedAtlas {
            width: page_w,
            height: page_h,
            layers,
            data,
            infos,
        },
        material_slots,
    ))
}

fn encode_texture_info(
    rect: PlacedRect,
    role: usize,
    binding: &TraceTextureBinding,
) -> GpuTextureInfo {
    let wrap_u = wrap_code(binding.sampler.wrap_u);
    let wrap_v = wrap_code(binding.sampler.wrap_v);
    let nearest = u32::from(binding.sampler.mag == FilterMode::Nearest);
    let srgb = u32::from(role_is_srgb(role));
    let uv_set = u32::from(binding.uv_set.min(3));
    let flags = wrap_u | (wrap_v << 2) | (nearest << 4) | (srgb << 5) | (uv_set << 6);

    let tx = binding.transform.offset[0] as f32;
    let ty = binding.transform.offset[1] as f32;
    let sx = binding.transform.scale[0] as f32;
    let sy = binding.transform.scale[1] as f32;
    let cos_r = binding.transform.rotation.cos() as f32;
    let sin_r = binding.transform.rotation.sin() as f32;

    GpuTextureInfo {
        rect: [rect.x, rect.y, rect.width, rect.height],
        meta_and_offset: [rect.layer, flags, tx.to_bits(), ty.to_bits()],
        scale_and_rot: [sx, sy, cos_r, sin_r],
    }
}
