//! Explicit transient Model view policy. Source descriptors and proofs stay untouched.
use super::*;
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug)]
pub struct InteractiveTextureEstimate {
    pub additional_peak_bytes: usize,
}
fn purpose(role: usize) -> u8 {
    match role {
        0 | 3 | 5 => 0,
        2 => 1,
        _ => 2,
    }
}
fn keys(scene: &TraceScene) -> TraceResult<BTreeMap<(usize, u8), usize>> {
    let mut keys = BTreeMap::new();
    for material in &scene.materials {
        for (role, b) in material.texture_bindings() {
            if b.texture >= scene.textures.len() {
                return Err("interactive texture index invalid".into());
            }
            let n = keys.len();
            keys.entry((b.texture, purpose(role))).or_insert(n);
        }
    }
    Ok(keys)
}
pub fn estimate(scene: &TraceScene, max_edge: u32) -> TraceResult<InteractiveTextureEstimate> {
    if max_edge == 0 {
        return Err("interactive texture edge must be positive".into());
    }
    let mut bindings = 0usize;
    let mut output = 0usize;
    let mut scratch = 0usize;
    for (_, binding) in scene.materials.iter().flat_map(|m| m.texture_bindings()) {
        bindings = bindings
            .checked_add(1)
            .ok_or("interactive texture overflow")?;
        let texture = scene
            .textures
            .get(binding.texture)
            .ok_or("interactive texture index invalid")?;
        let (mut size, levels, count) = textures::dimensions(texture, true)?;
        if count > MAX_TEXELS {
            return Err("interactive source texture exceeds texel scratch limit".into());
        }
        scratch = scratch.max(
            count
                .checked_mul(16)
                .ok_or("interactive texture overflow")?,
        );
        for _ in 0..levels {
            if size[0] <= max_edge && size[1] <= max_edge {
                output = output
                    .checked_add(
                        size[0] as usize * size[1] as usize * 4
                            + std::mem::size_of::<cell_3d::asset::DecodedTextureMip>(),
                    )
                    .ok_or("interactive texture overflow")?;
            }
            size = size.map(|n| (n / 2).max(1));
        }
    }
    let metadata = bindings
        .checked_mul(2048)
        .and_then(|n| n.checked_add(1024))
        .ok_or("interactive texture overflow")?;
    Ok(InteractiveTextureEstimate {
        additional_peak_bytes: output
            .checked_add(scratch)
            .and_then(|n| n.checked_add(metadata))
            .ok_or("interactive texture overflow")?,
    })
}
pub fn derive(
    scene: &mut TraceScene,
    max_edge: u32,
    allowance: usize,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Vec<usize>> {
    if cancelled() {
        return Err("cancelled".into());
    }
    let forecast = estimate(scene, max_edge)?;
    if forecast.additional_peak_bytes > allowance {
        return Err("interactive texture derivation exceeds admitted budget".into());
    }
    let check = || {
        if cancelled() {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    };
    check()?;
    let mut keys = keys(scene)?;
    for (n, value) in keys.values_mut().enumerate() {
        *value = n;
    }
    let mut result = Vec::with_capacity(keys.len());
    let mut sources = Vec::with_capacity(keys.len());
    let mapping = keys;
    for &(index, purpose) in mapping.keys() {
        check()?;
        let texture = &scene.textures[index];
        let (mut size, levels, count) = textures::dimensions(texture, true)?;
        let mut decoded = Vec::with_capacity(count);
        textures::append(texture, purpose, true, &mut decoded, &check)?;
        let mut offset = 0usize;
        let mut mips = Vec::with_capacity(levels as usize);
        for _ in 0..levels {
            let pixels = size[0] as usize * size[1] as usize;
            if size[0] <= max_edge && size[1] <= max_edge {
                let mut bytes = Vec::with_capacity(pixels * 4);
                for (i, pixel) in decoded[offset..offset + pixels].iter().enumerate() {
                    if i % 4096 == 0 {
                        check()?;
                    }
                    for (channel, &v) in pixel.iter().enumerate() {
                        let v = if purpose == 0 && channel < 3 {
                            if v <= 0.0031308 {
                                12.92 * v
                            } else {
                                1.055 * v.powf(1. / 2.4) - 0.055
                            }
                        } else {
                            v
                        };
                        bytes.push((v.clamp(0., 1.) * 255.).round() as u8);
                    }
                }
                mips.push(cell_3d::asset::DecodedTextureMip {
                    width: size[0],
                    height: size[1],
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(bytes),
                });
            }
            offset += pixels;
            size = size.map(|n| (n / 2).max(1));
        }
        if mips.is_empty() {
            return Err("authored texture chain has no admitted interactive level".into());
        }
        result.push(TraceTexture { mips });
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
