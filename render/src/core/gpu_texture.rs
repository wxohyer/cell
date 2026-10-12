//! Compatible immutable RGBA8 allocation shared by mesh and FX bindings.
use super::{resource_budget::PhysicalKey, shared_gpu_pool::SharedGpuPool};
use cell_3d::asset::{DecodedTextureMip, PixelFormat};
pub(crate) struct TextureAllocation {
    _texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub linear_view: wgpu::TextureView,
    pub bytes: u64,
    pub mips: u32,
    pub format: PixelFormat,
}
pub(crate) type TexturePool = SharedGpuPool<TextureAllocation>;
pub(crate) fn texture_key_from_fingerprint(digest: [u8; 32]) -> PhysicalKey {
    texture_key_from_format_fingerprint(PixelFormat::Rgba8Unorm, digest)
}
pub(crate) fn texture_key_from_format_fingerprint(
    format: PixelFormat,
    digest: [u8; 32],
) -> PhysicalKey {
    let mut representation = [0; 32];
    let tag: &[u8] = match format {
        PixelFormat::Rgba8Unorm => b"cell.rgba8.srgb-linear.v1",
        PixelFormat::Rgba16Float => b"cell.rgba16f.linear.v1",
    };
    representation[..tag.len()].copy_from_slice(tag);
    PhysicalKey {
        digest,
        representation,
    }
}
pub(crate) fn upload_texture<'a>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mips: impl IntoIterator<Item = &'a DecodedTextureMip>,
) -> TextureAllocation {
    let mips: Vec<_> = mips.into_iter().collect();
    let format = mips[0].format();
    assert!(
        mips.iter()
            .all(|m| m.format() == format && m.validate().is_ok()),
        "GPU texture factory requires checked same-format mips"
    );
    let gpu_format = match format {
        PixelFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8UnormSrgb,
        PixelFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
    };
    let linear_format = match format {
        PixelFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
        PixelFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("render.three_d.texture.color-and-data"),
        size: wgpu::Extent3d {
            width: mips[0].width,
            height: mips[0].height,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: gpu_format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: if format == PixelFormat::Rgba8Unorm {
            &[wgpu::TextureFormat::Rgba8Unorm]
        } else {
            &[]
        },
    });
    for (level, mip) in mips.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            mip.bytes(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(mip.width * format.bytes_per_pixel() as u32),
                rows_per_image: Some(mip.height),
            },
            wgpu::Extent3d {
                width: mip.width,
                height: mip.height,
                depth_or_array_layers: 1,
            },
        );
    }
    let view = texture.create_view(&Default::default());
    let linear_view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(linear_format),
        ..Default::default()
    });
    TextureAllocation {
        _texture: texture,
        view,
        linear_view,
        bytes: mips.iter().map(|m| m.bytes().len() as u64).sum(),
        mips: mips.len() as u32,
        format,
    }
}

/// Transfer a sealed completed sRGB upload into the typed pool without reallocating or rewriting
/// its key. Canonical and plain source namespaces remain distinct. Both require real dual views.
pub(crate) fn adopt_uploaded_texture(
    pool: &TexturePool,
    upload: &super::upload_scheduler::ReadyUpload,
) -> Result<
    std::sync::Arc<super::shared_gpu_pool::SharedGpuResource<TextureAllocation>>,
    super::resource_budget::ResourceBudgetError,
> {
    let uploaded = upload
        .resource
        .texture_allocation()
        .ok_or(super::resource_budget::ResourceBudgetError::KeyConflict)?;
    let format = match uploaded.texture.format() {
        wgpu::TextureFormat::Rgba8UnormSrgb => PixelFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba16Float => PixelFormat::Rgba16Float,
        _ => return Err(super::resource_budget::ResourceBudgetError::KeyConflict),
    };
    if !matches!(
        uploaded.texture.format(),
        wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Rgba16Float
    ) || !uploaded
        .texture
        .usage()
        .contains(wgpu::TextureUsages::TEXTURE_BINDING)
        || uploaded.physical.info().class != super::resource_budget::ResourceClass::Texture
    {
        return Err(super::resource_budget::ResourceBudgetError::KeyConflict);
    }
    let info = uploaded.physical.info();
    let mips = uploaded.texture.mip_level_count();
    pool.adopt_existing(
        TextureAllocation {
            _texture: uploaded.texture,
            view: uploaded.view,
            linear_view: uploaded.linear_view,
            bytes: info.bytes,
            mips,
            format,
        },
        uploaded.physical,
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "hdr_texture_gpu_tests.rs"]
mod hdr_tests;
