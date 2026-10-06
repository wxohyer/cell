//! Derived rendering levels. Consecutive authored levels are decoded verbatim;
//! base-only inputs use an area box in the binding's linear color/vector/data space.
use super::*;

pub(super) type TextureKey = (usize, u8, bool);
pub(super) fn key(
    binding: &TraceTextureBinding,
    usage: usize,
    texture: &TraceTexture,
) -> TextureKey {
    // Normal and linear data remain distinct even where this box kernel coincides.
    (
        binding.texture,
        match usage {
            0 | 3 => 0,
            2 => 1,
            _ => 2,
        },
        texture.mips.len() == 1 && binding.sampler.mip.is_some(),
    )
}

pub(super) fn dimensions(
    texture: &TraceTexture,
    generate: bool,
) -> TraceResult<([u32; 2], u32, usize)> {
    if texture.mips.is_empty() || texture.mips.len() > 15 {
        return Err("texture mip count invalid".into());
    }
    let base = &texture.mips[0];
    if base.width == 0 || base.height == 0 || base.width > 16384 || base.height > 16384 {
        return Err("texture dimensions invalid".into());
    }
    let mut size = [base.width, base.height];
    let mut count = 0usize;
    for (i, mip) in texture.mips.iter().enumerate() {
        if i > 0 {
            if size == [1, 1] {
                return Err("extra mip after 1x1".into());
            }
            size = size.map(|n| (n / 2).max(1));
        }
        let pixels = (size[0] as usize)
            .checked_mul(size[1] as usize)
            .ok_or("texture overflow")?;
        if [mip.width, mip.height] != size
            || mip.rgba8.len() != pixels.checked_mul(4).ok_or("texture overflow")?
        {
            return Err("texture mip dimensions/bytes invalid".into());
        }
        count = count.checked_add(pixels).ok_or("texture overflow")?;
    }
    let mut levels = texture.mips.len() as u32;
    // Never rebuild or complete an explicit multi-level source chain.
    if texture.mips.len() == 1 && generate {
        while size != [1, 1] {
            size = size.map(|n| (n / 2).max(1));
            count = count
                .checked_add(size[0] as usize * size[1] as usize)
                .ok_or("texture overflow")?;
            levels += 1;
        }
    }
    Ok(([base.width, base.height], levels, count))
}

pub(super) fn append(
    texture: &TraceTexture,
    purpose: u8,
    generate: bool,
    texels: &mut Vec<[f32; 4]>,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<(u32, u32, u32, u32)> {
    let (size, levels, count) = dimensions(texture, generate)?;
    if texels
        .len()
        .checked_add(count)
        .is_none_or(|n| n > MAX_TEXELS || n > texels.capacity())
    {
        return Err("texture chain exceeds admitted texel budget".into());
    }
    let offset = texels.len();
    for mip in &texture.mips {
        for (i, rgba) in mip.rgba8.chunks_exact(4).enumerate() {
            if i % 4096 == 0 {
                check()?;
            }
            let mut value = std::array::from_fn(|k| rgba[k] as f32 / 255.);
            if purpose == 0 {
                for v in &mut value[..3] {
                    *v = if *v <= 0.04045 {
                        *v / 12.92
                    } else {
                        ((*v + 0.055) / 1.055).powf(2.4)
                    };
                }
            }
            texels.push(value);
        }
    }
    let mut previous = offset;
    let mut width = size[0];
    let mut height = size[1];
    if texture.mips.len() == 1 && generate {
        while width > 1 || height > 1 {
            let next = [(width / 2).max(1), (height / 2).max(1)];
            let start = texels.len();
            for y in 0..next[1] {
                check()?;
                let ya = y as f64 * height as f64 / next[1] as f64;
                let yb = (y + 1) as f64 * height as f64 / next[1] as f64;
                for x in 0..next[0] {
                    let xa = x as f64 * width as f64 / next[0] as f64;
                    let xb = (x + 1) as f64 * width as f64 / next[0] as f64;
                    let mut sum = [0f64; 4];
                    for sy in ya.floor() as u32..yb.ceil() as u32 {
                        for sx in xa.floor() as u32..xb.ceil() as u32 {
                            let weight = (yb.min((sy + 1) as f64) - ya.max(sy as f64))
                                * (xb.min((sx + 1) as f64) - xa.max(sx as f64));
                            let source =
                                texels[previous + sy as usize * width as usize + sx as usize];
                            for k in 0..4 {
                                sum[k] += source[k] as f64 * weight;
                            }
                        }
                    }
                    let area = (xb - xa) * (yb - ya);
                    // Affine encoding of signed normal vectors commutes with this mean.
                    // Retain vector length; the surface normal is normalized on consumption.
                    texels.push(sum.map(|v| (v / area) as f32));
                }
            }
            previous = start;
            width = next[0];
            height = next[1];
        }
    }
    Ok((offset as u32, size[0], size[1], levels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::asset::DecodedTextureMip;
    fn mip(w: u32, h: u32, values: Vec<u8>) -> DecodedTextureMip {
        DecodedTextureMip {
            width: w,
            height: h,
            rgba8: values,
        }
    }
    #[test]
    fn area_box_covers_odd_edges_and_linear_color_alpha_vector_data() {
        let source = TraceTexture {
            mips: vec![mip(
                3,
                1,
                vec![255, 0, 0, 0, 0, 255, 0, 127, 0, 0, 255, 255],
            )],
        };
        assert_eq!(dimensions(&source, true).unwrap(), ([3, 1], 2, 4));
        for purpose in 0..3 {
            let mut output = memory::reserved(4).unwrap();
            assert_eq!(
                append(&source, purpose, true, &mut output, &|| Ok(())).unwrap(),
                (0, 3, 1, 2)
            );
            for channel in 0..3 {
                assert!((output[3][channel] - 1. / 3.).abs() < 1e-7);
            }
            assert!((output[3][3] - 382. / 765.).abs() < 1e-7);
        }
        let gray = TraceTexture {
            mips: vec![mip(2, 1, vec![128; 8])],
        };
        let mut color = memory::reserved(3).unwrap();
        let mut data = memory::reserved(3).unwrap();
        append(&gray, 0, true, &mut color, &|| Ok(())).unwrap();
        append(&gray, 2, true, &mut data, &|| Ok(())).unwrap();
        assert!((color[2][0] - 0.2158605).abs() < 1e-6);
        assert_eq!(color[2][3], data[2][3]);
        assert!(data[2][0] > 0.5);
    }
    #[test]
    fn authored_chain_is_preserved_without_completion_and_budgets_are_exact() {
        let source = TraceTexture {
            mips: vec![mip(4, 1, vec![0; 16]), mip(2, 1, vec![255; 8])],
        };
        assert_eq!(dimensions(&source, true).unwrap(), ([4, 1], 2, 6));
        let mut output = memory::reserved(6).unwrap();
        append(&source, 2, true, &mut output, &|| Ok(())).unwrap();
        assert_eq!(&output[4..], &[[1.; 4]; 2]);
        assert!(append(&source, 2, true, &mut output, &|| Ok(())).is_err());
        let mut invalid = source.clone();
        invalid.mips[1].width = 1;
        assert!(dimensions(&invalid, true).is_err());
        invalid = source.clone();
        invalid.mips[1].rgba8.pop();
        assert!(dimensions(&invalid, true).is_err());
        let long = TraceTexture {
            mips: vec![mip(1, 8, vec![0; 32])],
        };
        assert_eq!(dimensions(&long, true).unwrap(), ([1, 8], 4, 15));
        assert_eq!(dimensions(&long, false).unwrap(), ([1, 8], 1, 8));
        let mut output = memory::reserved(15).unwrap();
        assert!(append(&long, 2, true, &mut output, &|| Err("cancelled".into())).is_err());
        assert!(output.is_empty());
    }
}
