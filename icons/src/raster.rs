use crate::{ColorMode, IconError, IconSource, SourceKind};
use cell_graphics::svg::{SvgDocument, SvgError};
use std::{io::Cursor, sync::Arc};
impl From<SvgError> for IconError {
    fn from(error: SvgError) -> Self {
        match error {
            SvgError::Invalid(s) => Self::Invalid(s),
            SvgError::Unsupported(s) => Self::Unsupported(s),
            SvgError::Budget(s) => Self::Budget(s),
        }
    }
}
pub(crate) enum Document {
    Svg(Arc<SvgDocument>),
    Png(image::RgbaImage),
}

impl Document {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Self::Svg(doc) => doc.size(),
            Self::Png(i) => i.dimensions(),
        }
    }
    pub fn cost(&self, source_bytes: usize) -> usize {
        let pixels = match self {
            Self::Png(i) => Some(i.dimensions()),
            _ => None,
        };
        normalization_cost(source_bytes, pixels)
    }
    pub fn validate(&self, mode: ColorMode, expected: Option<[f32; 4]>) -> Result<(), IconError> {
        match self {
            Self::Svg(doc) => {
                if expected.is_some() && expected != doc.view_box() {
                    return Err(IconError::Invalid("root/viewBox mismatch".into()));
                }
                if mode == ColorMode::Symbolic {
                    doc.validate_symbolic()?;
                }
            }
            Self::Png(i) => {
                if expected.is_some() {
                    return Err(IconError::Invalid(
                        "PNG cannot declare an SVG viewBox".into(),
                    ));
                }
                if mode == ColorMode::Symbolic {
                    let mut color = None;
                    for p in i.pixels().filter(|p| p[3] != 0) {
                        let rgb = [p[0], p[1], p[2]];
                        if color.is_some_and(|c| c != rgb) {
                            return Err(IconError::Invalid(
                                "multicolor PNG declared symbolic mask".into(),
                            ));
                        }
                        color = Some(rgb);
                    }
                }
            }
        }
        Ok(())
    }
}

fn normalization_cost(source_bytes: usize, pixels: Option<(u32, u32)>) -> usize {
    let reserved = source_bytes.saturating_mul(32).max(1024);
    pixels.map_or(reserved, |(w, h)| {
        reserved.max(
            (w as usize)
                .saturating_mul(h as usize)
                .saturating_mul(4)
                .saturating_add(source_bytes),
        )
    })
}

pub(crate) fn parse(source: &IconSource, available: usize) -> Result<Document, IconError> {
    if source.bytes.len() > 1024 * 1024 {
        return Err(IconError::Budget("source exceeds 1 MiB".into()));
    }
    if normalization_cost(source.bytes.len(), None) > available {
        return Err(IconError::Budget("normalized sources".into()));
    }
    match source.kind {
        SourceKind::Svg => Ok(Document::Svg(Arc::new(SvgDocument::parse(
            &source.bytes,
            available,
        )?))),
        SourceKind::Png => {
            // PNG header inspection may also allocate for auxiliary chunks. Apply
            // backend limits to both passes, before reading or decoding pixels.
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(2048);
            limits.max_image_height = Some(2048);
            limits.max_alloc = Some(available.min(16 * 1024 * 1024) as u64);
            let reader = || {
                let mut reader = image::ImageReader::with_format(
                    Cursor::new(source.bytes.as_ref()),
                    image::ImageFormat::Png,
                );
                reader.limits(limits.clone());
                reader
            };
            let (w, h) = reader().into_dimensions().map_err(png_error)?;
            if w == 0
                || h == 0
                || w > 2048
                || h > 2048
                || u64::from(w) * u64::from(h) * 4 > 16 * 1024 * 1024
            {
                return Err(IconError::Budget("PNG decoded pixels".into()));
            }
            if normalization_cost(source.bytes.len(), Some((w, h))) > available {
                return Err(IconError::Budget("normalized PNG pixels".into()));
            }
            let i = reader().decode().map_err(png_error)?.into_rgba8();
            Ok(Document::Png(i))
        }
    }
}

fn png_error(error: image::ImageError) -> IconError {
    if matches!(error, image::ImageError::Limits(_)) {
        IconError::Budget(format!("PNG decoder: {error}"))
    } else {
        IconError::Invalid(error.to_string())
    }
}

pub(crate) fn render(
    doc: &Document,
    width: u32,
    height: u32,
    mode: ColorMode,
) -> Result<Vec<u8>, IconError> {
    let mut result = match doc {
        Document::Svg(doc) => doc.rasterize(width, height, mode == ColorMode::Symbolic)?,
        Document::Png(_) => vec![0; (width * height * 4) as usize],
    };
    match doc {
        Document::Svg(_) => {}
        Document::Png(i) => {
            let scale = (width as f32 / i.width() as f32).min(height as f32 / i.height() as f32);
            let w = (i.width() as f32 * scale).round().max(1.0) as u32;
            let h = (i.height() as f32 * scale).round().max(1.0) as u32;
            let offset = |x: u32, y: u32| {
                (((y + (height - h) / 2) * width + x + (width - w) / 2) * 4) as usize
            };
            if (w, h) == i.dimensions() {
                // No resampling means no premultiplication round trip: preserve
                // even the original straight RGB of very low-alpha source pixels.
                for y in 0..h {
                    for x in 0..w {
                        let target = offset(x, y);
                        result[target..target + 4].copy_from_slice(&i.get_pixel(x, y).0);
                    }
                }
            } else {
                // The source was checked to be at most 2048x2048 during parsing.
                // This bounded f32 scratch buffer can be larger than the retained
                // RGBA8 cache budget; quantize only after unpremultiplication.
                let premult = image::Rgba32FImage::from_fn(i.width(), i.height(), |x, y| {
                    let p = i.get_pixel(x, y);
                    let alpha = f32::from(p[3]) / 255.0;
                    image::Rgba([
                        f32::from(p[0]) / 255.0 * alpha,
                        f32::from(p[1]) / 255.0 * alpha,
                        f32::from(p[2]) / 255.0 * alpha,
                        alpha,
                    ])
                });
                let resized =
                    image::imageops::resize(&premult, w, h, image::imageops::FilterType::Triangle);
                drop(premult);
                for y in 0..h {
                    for x in 0..w {
                        let p = resized.get_pixel(x, y);
                        let target = offset(x, y);
                        let alpha = p[3].clamp(0.0, 1.0);
                        result[target + 3] = (alpha * 255.0).round() as u8;
                        if alpha > 0.0 {
                            for c in 0..3 {
                                result[target + c] =
                                    ((p[c] / alpha).clamp(0.0, 1.0) * 255.0).round() as u8;
                            }
                        }
                    }
                }
            }
        }
    }
    if mode == ColorMode::Symbolic {
        for p in result.as_chunks_mut::<4>().0 {
            p[..3].fill(255);
        }
    } else {
        // Extend only RGB into transparent neighbors; coverage is unchanged.
        for _ in 0..2 {
            let old = result.clone();
            for y in 0..height {
                for x in 0..width {
                    let i = ((y * width + x) * 4) as usize;
                    if old[i + 3] != 0 {
                        continue;
                    }
                    for (nx, ny) in [
                        (x.saturating_sub(1), y),
                        ((x + 1).min(width - 1), y),
                        (x, y.saturating_sub(1)),
                        (x, (y + 1).min(height - 1)),
                    ] {
                        let j = ((ny * width + nx) * 4) as usize;
                        if old[j + 3] != 0 || old[j..j + 3].iter().any(|v| *v != 0) {
                            result[i..i + 3].copy_from_slice(&old[j..j + 3]);
                            break;
                        }
                    }
                }
            }
        }
    }
    Ok(result)
}
