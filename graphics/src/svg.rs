//! Strict CPU SVG documents. Public types contain no backend or GPU handles.
use math::{Color32, Vec2};
use resvg::{tiny_skia, usvg};
mod style;
mod validation;
#[path = "svg/vector.rs"]
mod vector;
pub use vector::{VectorGeometry, VectorVertex};
mod gradient;
pub use gradient::{VectorGradient, VectorSpan, VectorStop};

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// File-picker/asset metadata classification only; callers still qualify the bytes.
pub fn has_svg_extension(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("svg"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgError {
    Invalid(String),
    Unsupported(String),
    Budget(String),
}
impl std::fmt::Display for SvgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(s) => write!(f, "invalid SVG: {s}"),
            Self::Unsupported(s) => write!(f, "unsupported SVG: {s}"),
            Self::Budget(s) => write!(f, "SVG budget exceeded: {s}"),
        }
    }
}
impl std::error::Error for SvgError {}

pub struct SvgDocument {
    tree: usvg::Tree,
    view_box: Option<[f32; 4]>,
    bytes_len: usize,
}
impl SvgDocument {
    pub fn parse(bytes: &[u8], available: usize) -> Result<Self, SvgError> {
        if bytes.len() > MAX_SOURCE_BYTES {
            return Err(SvgError::Budget("source exceeds 1 MiB".into()));
        }
        if Self::normalization_cost(bytes.len()) > available {
            return Err(SvgError::Budget("normalized sources".into()));
        }
        let (source, view_box) = validation::normalize_svg(bytes)?;
        let tree = usvg::Tree::from_data(&source, &usvg::Options::default())
            .map_err(|e| SvgError::Invalid(e.to_string()))?;
        if tree.size().width() > 4096. || tree.size().height() > 4096. {
            return Err(SvgError::Budget("SVG viewport".into()));
        }
        Ok(Self {
            tree,
            view_box,
            bytes_len: bytes.len(),
        })
    }
    /// Exact SVG viewport in source coordinates; raster sizes round these up.
    pub fn viewport_size(&self) -> Vec2 {
        Vec2::new(self.tree.size().width(), self.tree.size().height())
    }
    pub fn size(&self) -> (u32, u32) {
        (
            self.tree.size().width().ceil() as u32,
            self.tree.size().height().ceil() as u32,
        )
    }
    pub fn view_box(&self) -> Option<[f32; 4]> {
        self.view_box
    }
    pub fn bytes_len(&self) -> usize {
        self.bytes_len
    }
    pub fn normalization_cost(bytes: usize) -> usize {
        bytes.saturating_mul(32).max(1024)
    }
    pub fn cost(&self) -> usize {
        Self::normalization_cost(self.bytes_len)
    }
    pub fn validate_symbolic(&self) -> Result<(), SvgError> {
        validation::validate_symbolic(self.tree.root())
    }
    /// Straight RGBA8. The icon profile's coverage and rounding remain unchanged.
    pub fn rasterize(&self, width: u32, height: u32, symbolic: bool) -> Result<Vec<u8>, SvgError> {
        if width == 0
            || height == 0
            || width > 4096
            || height > 4096
            || u64::from(width) * u64::from(height) > 4 * 1024 * 1024
        {
            return Err(SvgError::Budget("raster dimensions/pixels".into()));
        }
        if symbolic {
            self.validate_symbolic()?;
        }
        let t = &self.tree;
        let scale = (width as f32 / t.size().width()).min(height as f32 / t.size().height());
        let x = (width as f32 - t.size().width() * scale) * 0.5;
        let y = (height as f32 - t.size().height() * scale) * 0.5;
        let mut pixmap = tiny_skia::Pixmap::new(width, height)
            .ok_or_else(|| SvgError::Budget("raster allocation".into()))?;
        resvg::render(
            t,
            tiny_skia::Transform::from_row(scale, 0., 0., scale, x, y),
            &mut pixmap.as_mut(),
        );
        let mut result = pixmap.take();
        for p in result.as_chunks_mut::<4>().0 {
            if p[3] != 0 {
                for c in 0..3 {
                    p[c] = ((u32::from(p[c]) * 255 + u32::from(p[3]) / 2) / u32::from(p[3]))
                        .min(255) as u8;
                }
            }
            if symbolic {
                p[..3].fill(255);
            } else if p[3] == 0 {
                p[..3].fill(0);
            }
        }
        Ok(result)
    }
    /// tolerance is the maximum geometric error in source viewport coordinates.
    /// No GPU antialiasing or hard wall-clock budget is implied by this method.
    pub fn tessellate(&self, tolerance: f32, symbolic: bool) -> Result<VectorGeometry, SvgError> {
        vector::tessellate(self, tolerance, symbolic)
    }
}

#[cfg(test)]
#[path = "svg/tests.rs"]
mod tests;
