//! 规范 Texture 的可丢弃显示，不包含 I/O、权限、Project 会话或来源写入路径。
//! 身份与驻留申报由 Host 提供。
use super::*;
use cell_3d::asset::{DecodedTextureMip, PixelFormat};

pub const HDR_DISPLAY_PROFILE: &str = "reinhard-srgb-v1";
const HELPER_METADATA_SCRATCH: u64 = 64 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HdrDisplayProfile {
    #[default]
    ReinhardSrgbV1,
}
impl HdrDisplayProfile {
    pub fn key(self) -> &'static str {
        HDR_DISPLAY_PROFILE
    }
    pub fn from_key(key: &str) -> Result<Self, String> {
        if key == HDR_DISPLAY_PROFILE {
            Ok(Self::ReinhardSrgbV1)
        } else {
            Err("未知HDR显示档案".into())
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
/// 规范 HDR 派生显示所需的 profile 与曝光 EV，不改变源贴图。
pub struct HdrDisplayParams {
    pub profile: HdrDisplayProfile,
    pub exposure_ev: f32,
}
impl Default for HdrDisplayParams {
    fn default() -> Self {
        Self {
            profile: Default::default(),
            exposure_ev: 0.,
        }
    }
}
impl HdrDisplayParams {
    pub fn validate(self) -> Result<(), String> {
        if !self.exposure_ev.is_finite() || !(-24.0..=24.0).contains(&self.exposure_ev) {
            Err("HDR显示EV需要有限且位于[-24,24]；不会自动夹取非法请求".into())
        } else {
            Ok(())
        }
    }
}
/// Host 申报的驻留分配，不是授权或内存实测。
/// 须包含所有保留源块容量、容器/头部，或单独准入这些 Host 动态分配。
/// decoded_capacity_bytes 同样覆盖规范 mip 的真实容量及未另记的 proof/元数据；
/// 本辅助函数只能检查其最低要求。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HdrPreviewResidency {
    pub source_blocks_bytes: u64,
    pub decoded_capacity_bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// HDR 显示各阶段字节、目标尺寸及保守峰值估算，供 Host 分配前准入。
pub struct HdrPreviewEstimate {
    pub canonical_pixel_bytes: u64,
    pub display_rgba_bytes: u64,
    pub preview_size: (u32, u32),
    pub thumbnail_size: (u32, u32),
    pub helper_peak_bytes: u64,
    pub total_peak_bytes: u64,
}
/// 来源身份仅供显示；调用方负责精确版本、权限与迟到回执校验，
/// 本函数不为这些资格背书。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexturePreviewSourceInfo {
    pub asset: db::AssetId,
    pub revision: db::AssetRevisionId,
}

fn fit_size(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = u64::from(width.max(height));
    if longest <= u64::from(edge) {
        return (width, height);
    }
    let fit = |value| ((u64::from(value) * u64::from(edge)) / longest).max(1) as u32;
    (fit(width), fit(height))
}
fn rgba_bytes(size: (u32, u32)) -> Result<u64, String> {
    u64::from(size.0)
        .checked_mul(u64::from(size.1))
        .and_then(|n| n.checked_mul(4))
        .ok_or("显示字节数溢出".into())
}
fn estimate(
    width: u32,
    height: u32,
    bpp: u64,
    residency: HdrPreviewResidency,
    params: HdrDisplayParams,
) -> Result<HdrPreviewEstimate, String> {
    params.validate()?;
    let display_rgba_bytes = checked_rgba_len(width, height)? as u64;
    let canonical_pixel_bytes = (display_rgba_bytes / 4)
        .checked_mul(bpp)
        .ok_or("canonical像素字节数溢出")?;
    if residency.source_blocks_bytes == 0 {
        return Err("canonical显示需要声明来源块驻留；Host不能省略读取阶段峰值".into());
    }
    if residency.decoded_capacity_bytes < canonical_pixel_bytes {
        return Err("声明的canonical解码容量小于完整像素数据".into());
    }
    let preview_size = fit_size(width, height, PREVIEW_EDGE);
    let thumbnail_size = fit_size(width, height, THUMBNAIL_EDGE);
    // 只创建一个 RGBA 显示 Vec，缩略图输出和 Vec→Arc 转换可能同时驻留。
    // image::thumbnail 使用输出图及有界栈空间，不复制完整 RGB32。
    // 不缩放分支也采用保守估算。
    let helper_peak_bytes = display_rgba_bytes
        .checked_add(
            rgba_bytes(preview_size)?
                .checked_mul(2)
                .ok_or("预览容量溢出")?,
        )
        .and_then(|n| n.checked_add(rgba_bytes(thumbnail_size).ok()?.checked_mul(2)?))
        .and_then(|n| n.checked_add(HELPER_METADATA_SCRATCH))
        .ok_or("显示峰值容量溢出")?;
    let total_peak_bytes = residency
        .source_blocks_bytes
        .checked_add(residency.decoded_capacity_bytes)
        .and_then(|n| n.checked_add(helper_peak_bytes))
        .ok_or("显示总驻留溢出")?;
    if total_peak_bytes > MAX_DECODED_BYTES {
        return Err("HDR显示来源/解码/投影峰值超过原256MiB限制".into());
    }
    Ok(HdrPreviewEstimate {
        canonical_pixel_bytes,
        display_rgba_bytes,
        preview_size,
        thumbnail_size,
        helper_peak_bytes,
        total_peak_bytes,
    })
}
/// 读取像素前先按描述尺寸/计划驻留调用，显示分配前按真实保留容量复核。
/// 这只是估算器，不是全局分配器、RSS 上限或授权证明。
pub fn estimate_rgba16f_preview(
    width: u32,
    height: u32,
    residency: HdrPreviewResidency,
    params: HdrDisplayParams,
) -> Result<HdrPreviewEstimate, String> {
    estimate(width, height, 8, residency, params)
}
fn admit(estimate: HdrPreviewEstimate, maximum: u64) -> Result<(), String> {
    if estimate.total_peak_bytes > maximum.min(MAX_DECODED_BYTES) {
        Err("HDR显示超过Host已准入峰值".into())
    } else {
        Ok(())
    }
}
fn half(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from((bits >> 10) & 31);
    let fraction = u32::from(bits & 1023);
    if exponent == 0 {
        if fraction == 0 {
            return f32::from_bits(sign);
        }
        let shift = fraction.leading_zeros() - 21;
        f32::from_bits(sign | ((113 - shift) << 23) | ((fraction << (shift + 13)) & 0x7fffff))
    } else {
        f32::from_bits(sign | ((exponent + 112) << 23) | (fraction << 13))
    }
}
fn info_note(source: Option<TexturePreviewSourceInfo>) -> String {
    source.map_or(String::new(), |v| {
        format!(" · Host来源 Asset {} · Revision {}", v.asset, v.revision)
    })
}

/// 借用规范 LE16F，逐像素直接解码到一个显示 Vec；包括 alpha 的所有通道须有限。
/// 负 RGB 仅在显示中夹到零，alpha 仅在显示中线性夹到 [0,1]。
/// 不修改或量化源字节，也不返回替代资产。
pub fn preview_from_rgba16f(
    bytes: &[u8],
    size: (u32, u32),
    params: HdrDisplayParams,
    residency: HdrPreviewResidency,
    admitted_peak: u64,
    source: Option<TexturePreviewSourceInfo>,
    cancelled: &dyn Fn() -> bool,
) -> Result<ImagePreview, String> {
    let (width, height) = size;
    check_preview_cancel(cancelled)?;
    let layout = estimate_rgba16f_preview(width, height, residency, params)?;
    admit(layout, admitted_peak)?;
    if bytes.len() as u64 != layout.canonical_pixel_bytes {
        return Err("RGBA16F像素长度与尺寸不一致".into());
    }
    // 分配前先校验；完整有限值扫描均受取消控制。
    for (pixel, raw) in bytes.as_chunks::<8>().0.iter().enumerate() {
        if pixel % 1024 == 0 {
            check_preview_cancel(cancelled)?;
        }
        for channel in raw.as_chunks::<2>().0.iter() {
            if u16::from_le_bytes(*channel) & 0x7c00 == 0x7c00 {
                return Err("RGBA16F含NaN或Infinity，拒绝显示；不会隐藏为黑/白".into());
            }
        }
    }
    check_preview_cancel(cancelled)?;
    let gain = params.exposure_ev.exp2();
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(layout.display_rgba_bytes as usize)
        .map_err(|_| "RGBA显示分配失败")?;
    for (pixel, raw) in bytes.as_chunks::<8>().0.iter().enumerate() {
        if pixel % 1024 == 0 {
            check_preview_cancel(cancelled)?;
        }
        let values: [f32; 4] = std::array::from_fn(|channel| {
            half(u16::from_le_bytes([raw[channel * 2], raw[channel * 2 + 1]]))
        });
        rgba.extend_from_slice(&[
            display_hdr_channel(values[0].max(0.) * gain),
            display_hdr_channel(values[1].max(0.) * gain),
            display_hdr_channel(values[2].max(0.) * gain),
            display_alpha(values[3]),
        ]);
    }
    if rgba.capacity() as u64 > layout.display_rgba_bytes {
        return Err("RGBA显示分配容量超过预估；未发布结果".into());
    }
    check_preview_cancel(cancelled)?;
    finish_preview_with_cancel(
        DecodedImage {
            rgba,
            width,
            height,
            format: "Cell Texture · RGBA16Float".into(),
            color_info: "线性RGBA16F → 派生RGBA8显示；原始half数据保留".into(),
            note: format!(
                "HDR 显示：{HDR_DISPLAY_PROFILE} · {} EV · 线性radiance → EV → Reinhard → sRGB；负RGB仅显示夹为0；straight alpha线性夹[0,1]，不乘曝光{}",
                params.exposure_ev,
                info_note(source)
            ),
        },
        cancelled,
    )
}

/// 类型化入口：RGBA8 在 EV0 使用原显示字节；
/// 显示 EV 仅适用于 HDR，不重新解释八位颜色/数据语义。
pub fn preview_from_texture_mip(
    mip: &DecodedTextureMip,
    params: HdrDisplayParams,
    residency: HdrPreviewResidency,
    admitted_peak: u64,
    source: Option<TexturePreviewSourceInfo>,
    cancelled: &dyn Fn() -> bool,
) -> Result<ImagePreview, String> {
    match mip.format() {
        PixelFormat::Rgba16Float => preview_from_rgba16f(
            mip.bytes(),
            (mip.width, mip.height),
            params,
            residency,
            admitted_peak,
            source,
            cancelled,
        ),
        PixelFormat::Rgba8Unorm => {
            check_preview_cancel(cancelled)?;
            params.validate()?;
            if params.exposure_ev != 0. {
                return Err("RGBA8显示保持原始字节；EV仅用于HDR投影".into());
            }
            let layout = estimate(mip.width, mip.height, 4, residency, params)?;
            admit(layout, admitted_peak)?;
            if mip.bytes().len() as u64 != layout.canonical_pixel_bytes {
                return Err("RGBA8像素长度与尺寸不一致".into());
            }
            let mut rgba = Vec::new();
            rgba.try_reserve_exact(layout.display_rgba_bytes as usize)
                .map_err(|_| "RGBA显示分配失败")?;
            for chunk in mip.bytes().chunks(4096) {
                check_preview_cancel(cancelled)?;
                rgba.extend_from_slice(chunk);
            }
            if rgba.capacity() as u64 > layout.display_rgba_bytes {
                return Err("RGBA显示容量超过预估".into());
            }
            finish_preview_with_cancel(
                DecodedImage {
                    rgba,
                    width: mip.width,
                    height: mip.height,
                    format: "Cell Texture".into(),
                    color_info: "RGBA8".into(),
                    note: info_note(source),
                },
                cancelled,
            )
        }
    }
}

#[cfg(test)]
#[path = "hdr_texture_display_tests.rs"]
mod tests;
