//! 有界只读图像解码，每个结果均为可丢弃显示投影。
//! 容器解析与块解码分离，二者均不访问项目或存储。

mod block;
mod dds;
mod hdr_texture_display;
mod ktx;
pub use hdr_texture_display::*;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::{io::Cursor, sync::Arc};

pub const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_SOURCE_PIXELS: u64 = 64 * 1024 * 1024;
pub const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;
pub const PREVIEW_EDGE: u32 = 4096;
pub const THUMBNAIL_EDGE: u32 = 160;
const MAX_SOURCE_EDGE: u32 = 65_536;

#[derive(Clone, Debug)]
/// 共享 RGBA 显示像素及宽高，不含作者资源或读取授权。
pub struct ImageRaster {
    pub pixels: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
/// 完整图像预览、缩略图及格式/色彩说明的可丢弃解码结果。
pub struct ImagePreview {
    pub thumbnail: ImageRaster,
    pub preview: ImageRaster,
    /// Qualified source document, resident only for a full SVG preview.
    pub vector: Option<SvgPreviewSource>,
    pub source_size: (u32, u32),
    pub format: String,
    pub color_info: String,
    pub note: String,
}

#[derive(Clone)]
pub struct SvgPreviewSource(pub Arc<cell_graphics::svg::SvgDocument>);

impl std::fmt::Debug for SvgPreviewSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SvgPreviewSource")
            .field("size", &self.0.size())
            .field("source_bytes", &self.0.bytes_len())
            .finish()
    }
}

/// 容器解析后的内部 RGBA 缓冲与说明，随后生成有界预览及缩略图。
pub(super) struct DecodedImage {
    pub(super) rgba: Vec<u8>,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) format: String,
    pub(super) color_info: String,
    pub(super) note: String,
}

pub fn decode_image_preview(bytes: &[u8], name: &str) -> Result<ImagePreview, String> {
    decode_image_preview_for_interest(bytes, name, true)
}

/// A thumbnail-only SVG request never creates a full-size RGBA buffer.
pub fn decode_image_preview_for_interest(
    bytes: &[u8],
    name: &str,
    full: bool,
) -> Result<ImagePreview, String> {
    if bytes.is_empty() {
        return Err("图片文件为空".into());
    }
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err("图片来源超过 64 MiB 读取限制".into());
    }
    let extension = name.rsplit_once('.').map(|(_, s)| s.to_ascii_lowercase());
    if cell_graphics::svg::has_svg_extension(name) {
        return decode_svg(bytes, full);
    }
    let decoded = if bytes.starts_with(b"DDS ") || extension.as_deref() == Some("dds") {
        dds::decode(bytes)?
    } else if bytes.starts_with(b"\xabKTX ") || matches!(extension.as_deref(), Some("ktx" | "ktx2"))
    {
        ktx::decode(bytes)?
    } else {
        decode_raster(bytes, extension.as_deref())?
    };
    finish_preview(decoded)
}

fn decode_svg(bytes: &[u8], full: bool) -> Result<ImagePreview, String> {
    use cell_graphics::svg::{MAX_SOURCE_BYTES, SvgDocument};
    let doc = SvgDocument::parse(bytes, SvgDocument::normalization_cost(MAX_SOURCE_BYTES))
        .map_err(|e| e.to_string())?;
    let (width, height) = doc.size();
    let raster = |edge: u32| {
        let longest = u64::from(width.max(height));
        let fit = |n: u32| ((u64::from(n) * u64::from(edge)) / longest).max(1) as u32;
        let (width, height) = if longest > u64::from(edge) {
            (fit(width), fit(height))
        } else {
            (width, height)
        };
        let pixels = doc
            .rasterize(width, height, false)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>(ImageRaster {
            pixels: pixels.into(),
            width,
            height,
        })
    };
    // Render separately at each resolution rather than allocating source-sized RGBA
    // or downsampling a preview for every browser row.
    let thumbnail = raster(THUMBNAIL_EDGE)?;
    let preview = if !full || width.max(height) <= THUMBNAIL_EDGE {
        thumbnail.clone()
    } else {
        raster(2048)?
    };
    Ok(ImagePreview {
        thumbnail,
        preview,
        vector: full.then(|| SvgPreviewSource(Arc::new(doc))),
        source_size: (width, height),
        format: "SVG".into(),
        color_info: "sRGB RGBA".into(),
        note: "项目保留 SVG 原文件".into(),
    })
}

#[cfg(test)]
pub fn preview_from_rgba(
    pixels: Arc<[u8]>,
    width: u32,
    height: u32,
    format: &str,
    color_info: &str,
) -> Result<ImagePreview, String> {
    if pixels.len() != checked_rgba_len(width, height)? {
        return Err("RGBA 像素长度与图片尺寸不一致".into());
    }
    preview_from_owned_rgba(pixels.to_vec(), width, height, format, color_info)
}

/// 调用方可移交已持有的规范 mip，避免中间 Arc/Vec 复制。
pub fn preview_from_owned_rgba(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    format: &str,
    color_info: &str,
) -> Result<ImagePreview, String> {
    if pixels.len() != checked_rgba_len(width, height)? {
        return Err("RGBA 像素长度与图片尺寸不一致".into());
    }
    finish_preview(DecodedImage {
        rgba: pixels,
        width,
        height,
        format: format.into(),
        color_info: color_info.into(),
        note: String::new(),
    })
}

pub(super) fn checked_rgba_len(width: u32, height: u32) -> Result<usize, String> {
    if width == 0 || height == 0 || width > MAX_SOURCE_EDGE || height > MAX_SOURCE_EDGE {
        return Err("图片尺寸为零或边长超过 65536 限制".into());
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .filter(|&v| v <= MAX_SOURCE_PIXELS)
        .ok_or("图片超过 64M 像素预览限制")?;
    let bytes = pixels
        .checked_mul(4)
        .filter(|&v| v <= MAX_DECODED_BYTES)
        .ok_or("图片解码输出超过 256 MiB 限制")?;
    usize::try_from(bytes).map_err(|_| "图片尺寸超出平台容量".into())
}

fn decode_raster(bytes: &[u8], extension: Option<&str>) -> Result<DecodedImage, String> {
    // TGA 没有可靠可猜测的签名，优先匹配其它已识别格式签名。
    let format = image::guess_format(bytes)
        .ok()
        .or_else(|| extension.and_then(ImageFormat::from_extension))
        .ok_or("无法识别图片格式")?;
    let format_name = match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Tga => "TGA",
        ImageFormat::WebP => "WebP",
        ImageFormat::Gif => "GIF",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::Hdr => "HDR / RGBE",
        ImageFormat::OpenExr => "OpenEXR",
        _ => return Err(format!("本版尚不支持 {format:?} 图片解码")),
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_EDGE);
    limits.max_image_height = Some(MAX_SOURCE_EDGE);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| raster_error_message(format_name, error))?;
    let (width, height) = decoder.dimensions();
    checked_rgba_len(width, height)?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return Err("图片实际位深的解码输出超过 256 MiB 限制".into());
    }
    let color = decoder.color_type();
    let orientation = decoder
        .orientation()
        .map_err(|error| raster_error_message(format_name, error))?;
    let mut decoded = DynamicImage::from_decoder(decoder)
        .map_err(|error| raster_error_message(format_name, error))?;
    decoded.apply_orientation(orientation);
    let (width, height) = (decoded.width(), decoded.height());
    let hdr = matches!(color, image::ColorType::Rgb32F | image::ColorType::Rgba32F);
    let rgba = match decoded {
        DynamicImage::ImageRgb32F(image) => {
            let mut rgba = Vec::with_capacity(checked_rgba_len(width, height)?);
            for pixel in image.pixels() {
                rgba.extend_from_slice(&[
                    display_hdr_channel(pixel.0[0]),
                    display_hdr_channel(pixel.0[1]),
                    display_hdr_channel(pixel.0[2]),
                    255,
                ]);
            }
            rgba
        }
        DynamicImage::ImageRgba32F(image) => {
            let mut rgba = Vec::with_capacity(checked_rgba_len(width, height)?);
            for pixel in image.pixels() {
                rgba.extend_from_slice(&[
                    display_hdr_channel(pixel.0[0]),
                    display_hdr_channel(pixel.0[1]),
                    display_hdr_channel(pixel.0[2]),
                    display_alpha(pixel.0[3]),
                ]);
            }
            rgba
        }
        image => image.into_rgba8().into_raw(),
    };
    let mut notes = Vec::new();
    if matches!(format, ImageFormat::Gif | ImageFormat::WebP) {
        notes.push("静态首帧");
    } else if format == ImageFormat::Tiff {
        notes.push("首幅图");
    } else if format == ImageFormat::OpenExr {
        notes.push("首个非 deep RGB 图层 · 最大 mip");
    }
    if hdr {
        notes.push("HDR 显示：0 EV · Reinhard → sRGB；非有限值显示为黑/白");
    } else if color.bits_per_pixel() / u16::from(color.channel_count()) > 8 {
        notes.push("高位深已转换为 8-bit 显示投影");
    }
    Ok(DecodedImage {
        rgba,
        width,
        height,
        format: format_name.into(),
        color_info: format!("{color:?} → RGBA8"),
        note: notes.join("；"),
    })
}

fn raster_error_message(format: &str, error: image::ImageError) -> String {
    // 保留 codec 诊断供调试，但不向 UI 暴露 Rust 内部结构。
    eprintln!("image preview ({format}) failed: {error}");
    let reason = match error {
        image::ImageError::Limits(_) => "图片尺寸或解码内存超出预览限制",
        image::ImageError::Unsupported(_) => "尚不支持这张图片使用的编码或图层格式",
        _ => "文件数据损坏或不完整，请检查原文件后重新导入",
    };
    format!("无法预览 {format} 图片：{reason}。")
}

pub(super) fn display_hdr_channel(value: f32) -> u8 {
    let linear = if value.is_nan() || value <= 0.0 {
        0.0
    } else if value.is_infinite() {
        1.0
    } else {
        value / (1.0 + value)
    };
    let srgb = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn display_alpha(value: f32) -> u8 {
    if value.is_nan() {
        0
    } else {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

fn finish_preview(decoded: DecodedImage) -> Result<ImagePreview, String> {
    finish_preview_with_cancel(decoded, &|| false)
}
fn check_preview_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err("图片显示投影已取消".into())
    } else {
        Ok(())
    }
}
/// 沿用字节空间缩略图算法，在不透明库调用前后检查取消。
/// 不宣称 thumbnail() 内部支持逐行取消。
fn finish_preview_with_cancel(
    decoded: DecodedImage,
    cancelled: &dyn Fn() -> bool,
) -> Result<ImagePreview, String> {
    check_preview_cancel(cancelled)?;
    let DecodedImage {
        rgba,
        width,
        height,
        format,
        color_info,
        mut note,
    } = decoded;
    if rgba.len() != checked_rgba_len(width, height)? {
        return Err("解码像素长度与图片尺寸不一致".into());
    }
    let image = image::RgbaImage::from_raw(width, height, rgba).ok_or("无法构造图片显示投影")?;
    let thumbnail = if width <= THUMBNAIL_EDGE && height <= THUMBNAIL_EDGE {
        image.clone()
    } else {
        thumbnail_bounded(&image, THUMBNAIL_EDGE)
    };
    check_preview_cancel(cancelled)?;
    let preview = if width <= PREVIEW_EDGE && height <= PREVIEW_EDGE {
        image
    } else {
        let preview = thumbnail_bounded(&image, PREVIEW_EDGE);
        if !note.is_empty() {
            note.push('；');
        }
        note.push_str(&format!(
            "显示投影已降采样至 {} × {}",
            preview.width(),
            preview.height()
        ));
        preview
    };
    check_preview_cancel(cancelled)?;
    let raster = |image: image::RgbaImage| ImageRaster {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw().into(),
    };
    let thumbnail = raster(thumbnail);
    check_preview_cancel(cancelled)?;
    let preview = raster(preview);
    check_preview_cancel(cancelled)?;
    Ok(ImagePreview {
        thumbnail,
        preview,
        vector: None,
        source_size: (width, height),
        format,
        color_info,
        note,
    })
}

fn thumbnail_bounded(image: &image::RgbaImage, edge: u32) -> image::RgbaImage {
    // imageops::thumbnail 接受精确输出尺寸，而非包围框。
    // 宽高使用同一个缩放比，只对像素网格取整。
    let longest = u64::from(image.width().max(image.height()));
    let fit = |dimension| ((u64::from(dimension) * u64::from(edge)) / longest).max(1) as u32;
    image::imageops::thumbnail(image, fit(image.width()), fit(image.height()))
}

#[cfg(test)]
mod tests;
