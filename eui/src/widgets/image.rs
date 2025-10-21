use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use crate::renderer::{Renderer, StrokeStyle};

use super::widget::{Widget, WidgetId};

static NEXT_TEXTURE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct ImageTexture {
    id: u64,
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

impl ImageTexture {
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, ImageTextureError> {
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            return Err(ImageTextureError::InvalidPixelLength {
                expected,
                actual: pixels.len(),
            });
        }
        let id = NEXT_TEXTURE_ID.fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            id,
            width,
            height,
            pixels: pixels.into(),
        })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &Arc<[u8]> {
        &self.pixels
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageTextureError {
    InvalidPixelLength { expected: usize, actual: usize },
}

impl fmt::Display for ImageTextureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageTextureError::InvalidPixelLength { expected, actual } => {
                write!(
                    f,
                    "invalid pixel buffer length: expected {}, got {}",
                    expected, actual
                )
            }
        }
    }
}

impl std::error::Error for ImageTextureError {}

#[derive(Clone, Debug)]
pub enum ImageSource {
    None,
    Color(Color32),
    Texture(ImageTexture),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFit {
    Stretch,
    Contain,
    Cover,
    FitWidth,
    FitHeight,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HorizontalAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalAlign {
    Bottom,
    Center,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageAlignment {
    pub horizontal: HorizontalAlign,
    pub vertical: VerticalAlign,
}

impl Default for ImageAlignment {
    fn default() -> Self {
        Self {
            horizontal: HorizontalAlign::Center,
            vertical: VerticalAlign::Center,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageNineSlice {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Default for ImageNineSlice {
    fn default() -> Self {
        Self {
            left: 0.0,
            right: 0.0,
            top: 0.0,
            bottom: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImageBrush {
    pub source: ImageSource,
    pub fit: ImageFit,
    pub alignment: ImageAlignment,
    pub slice: Option<ImageNineSlice>,
}

impl Default for ImageBrush {
    fn default() -> Self {
        Self {
            source: ImageSource::None,
            fit: ImageFit::Stretch,
            alignment: ImageAlignment::default(),
            slice: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImageStyle {
    pub brush: ImageBrush,
    pub tint: Color32,
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub padding: Vec2,
    pub min_size: Option<Vec2>,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self {
            brush: ImageBrush::default(),
            tint: Color32::white(),
            background: None,
            border_color: None,
            border_width: 0.0,
            padding: Vec2::ZERO,
            min_size: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Image {
    id: WidgetId,
    style: ImageStyle,
    bounds: Rect,
    dirty: bool,
}

impl Image {
    pub fn new(source: ImageSource) -> Self {
        let mut style = ImageStyle::default();
        style.brush.source = source;
        Self::with_style(style)
    }

    pub fn from_texture(texture: ImageTexture) -> Self {
        Self::new(ImageSource::Texture(texture))
    }

    pub fn from_color(color: Color32) -> Self {
        Self::new(ImageSource::Color(color))
    }

    pub fn with_style(style: ImageStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn style(&self) -> &ImageStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ImageStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn set_style(&mut self, style: ImageStyle) {
        self.style = style;
        self.dirty = true;
    }

    fn content_rect(&self) -> Rect {
        let padding = self.style.padding;
        let min = Vec2::new(self.bounds.min.x + padding.x, self.bounds.min.y + padding.y);
        let mut max = Vec2::new(self.bounds.max.x - padding.x, self.bounds.max.y - padding.y);
        if max.x < min.x {
            max.x = min.x;
        }
        if max.y < min.y {
            max.y = min.y;
        }
        Rect::from_min_max(min, max)
    }

    fn render_brush(&self, renderer: &mut Renderer, rect: Rect) {
        match &self.style.brush.source {
            ImageSource::None => {}
            ImageSource::Color(color) => {
                let tint = multiply_color(*color, self.style.tint);
                renderer.draw_rect(rect, Some(tint), None);
            }
            ImageSource::Texture(texture) => {
                if texture.width() == 0 || texture.height() == 0 {
                    return;
                }
                let tint = self.style.tint;
                if let Some(slice) = self.style.brush.slice {
                    self.render_nine_slice(renderer, rect, texture, tint, slice);
                } else {
                    self.render_simple_texture(renderer, rect, texture, tint);
                }
            }
        }
    }

    fn render_simple_texture(
        &self,
        renderer: &mut Renderer,
        rect: Rect,
        texture: &ImageTexture,
        tint: Color32,
    ) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let texture_size = Vec2::new(texture.width() as f32, texture.height() as f32);
        if texture_size.x <= 0.0 || texture_size.y <= 0.0 {
            return;
        }
        let texture_index = renderer.register_image_texture(texture);
        let fit = self.style.brush.fit;
        let alignment = self.style.brush.alignment;
        if let Some((target, uv_min, uv_max)) =
            compute_fitted_rect(rect, texture_size, fit, alignment)
        {
            renderer.draw_textured_quad(target, uv_min, uv_max, tint, texture_index);
        }
    }

    fn render_nine_slice(
        &self,
        renderer: &mut Renderer,
        rect: Rect,
        texture: &ImageTexture,
        tint: Color32,
        slice: ImageNineSlice,
    ) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let texture_index = renderer.register_image_texture(texture);
        let tex_width = texture.width() as f32;
        let tex_height = texture.height() as f32;
        if tex_width <= 0.0 || tex_height <= 0.0 {
            return;
        }

        let scale_x = if tex_width > 0.0 {
            rect.width() / tex_width
        } else {
            0.0
        };
        let scale_y = if tex_height > 0.0 {
            rect.height() / tex_height
        } else {
            0.0
        };

        let mut left = slice.left.max(0.0) * scale_x;
        let mut right = slice.right.max(0.0) * scale_x;
        let mut top = slice.top.max(0.0) * scale_y;
        let mut bottom = slice.bottom.max(0.0) * scale_y;

        let width = rect.width();
        let height = rect.height();
        if left + right > width {
            let scale = width / (left + right);
            left *= scale;
            right *= scale;
        }
        if top + bottom > height {
            let scale = height / (top + bottom);
            top *= scale;
            bottom *= scale;
        }

        let x0 = rect.min.x;
        let x1 = (x0 + left).min(rect.max.x);
        let x3 = rect.max.x;
        let x2 = (x3 - right).max(x1);

        let y0 = rect.min.y;
        let y1 = (y0 + bottom).min(rect.max.y);
        let y3 = rect.max.y;
        let y2 = (y3 - top).max(y1);

        let u0 = 0.0;
        let u1 = (slice.left / tex_width).clamp(0.0, 1.0);
        let u3 = 1.0;
        let u2 = 1.0 - (slice.right / tex_width).clamp(0.0, 1.0);

        let v0 = 0.0;
        let v1 = (slice.bottom / tex_height).clamp(0.0, 1.0);
        let v3 = 1.0;
        let v2 = 1.0 - (slice.top / tex_height).clamp(0.0, 1.0);

        let xs = [x0, x1, x2, x3];
        let ys = [y0, y1, y2, y3];
        let us = [u0, u1, u2, u3];
        let vs = [v0, v1, v2, v3];

        for xi in 0..3 {
            for yi in 0..3 {
                let min = Vec2::new(xs[xi], ys[yi]);
                let max = Vec2::new(xs[xi + 1], ys[yi + 1]);
                if max.x - min.x <= 0.0 || max.y - min.y <= 0.0 {
                    continue;
                }
                let rect = Rect::from_min_max(min, max);
                let uv_min = Vec2::new(us[xi], vs[yi]);
                let uv_max = Vec2::new(us[xi + 1], vs[yi + 1]);
                renderer.draw_textured_quad(rect, uv_min, uv_max, tint, texture_index);
            }
        }
    }
}

impl Widget for Image {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let mut size = match &self.style.brush.source {
            ImageSource::Texture(texture) => {
                Vec2::new(texture.width() as f32, texture.height() as f32)
            }
            ImageSource::Color(_) => Vec2::new(1.0, 1.0),
            ImageSource::None => Vec2::new(0.0, 0.0),
        };
        size.x += self.style.padding.x * 2.0;
        size.y += self.style.padding.y * 2.0;
        if let Some(min) = self.style.min_size {
            size.x = size.x.max(min.x);
            size.y = size.y.max(min.y);
        }
        size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let size = Vec2::new(pref.x.min(max_size.x), pref.y.min(max_size.y));
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if new_bounds.min != self.bounds.min || new_bounds.max != self.bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let fill = self.style.background;
        let stroke = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        if fill.is_some() || stroke.is_some() {
            renderer.draw_rect(self.bounds, fill, stroke);
        }
        let content = self.content_rect();
        if content.width() <= 0.0 || content.height() <= 0.0 {
            return;
        }
        self.render_brush(renderer, content);
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn multiply_color(a: Color32, b: Color32) -> Color32 {
    let [ar, ag, ab, aa] = a.to_rgba();
    let [br, bg, bb, ba] = b.to_rgba();
    let mul = |x: u8, y: u8| -> u8 { ((x as u16 * y as u16 + 127) / 255) as u8 };
    Color32::from_rgba_unmultiplied(mul(ar, br), mul(ag, bg), mul(ab, bb), mul(aa, ba))
}

fn compute_fitted_rect(
    container: Rect,
    texture_size: Vec2,
    fit: ImageFit,
    alignment: ImageAlignment,
) -> Option<(Rect, Vec2, Vec2)> {
    if container.width() <= 0.0 || container.height() <= 0.0 {
        return None;
    }
    if texture_size.x <= 0.0 || texture_size.y <= 0.0 {
        return None;
    }

    let uv_min = Vec2::ZERO;
    let uv_max = Vec2::splat(1.0);

    match fit {
        ImageFit::Stretch => Some((container, uv_min, uv_max)),
        ImageFit::Contain => {
            let scale =
                (container.width() / texture_size.x).min(container.height() / texture_size.y);
            if scale <= 0.0 || !scale.is_finite() {
                return None;
            }
            let size = texture_size * scale;
            let dest = align_rect(container, size, alignment);
            Some((dest, uv_min, uv_max))
        }
        ImageFit::Cover => {
            let scale =
                (container.width() / texture_size.x).max(container.height() / texture_size.y);
            if scale <= 0.0 || !scale.is_finite() {
                return None;
            }
            let size = texture_size * scale;
            let dest = align_rect(container, size, alignment);
            clip_rect_with_uv(dest, container, uv_min, uv_max)
        }
        ImageFit::FitWidth => {
            if texture_size.x <= 0.0 {
                return None;
            }
            let scale = container.width() / texture_size.x;
            if scale <= 0.0 || !scale.is_finite() {
                return None;
            }
            let size = Vec2::new(container.width(), texture_size.y * scale);
            let dest = align_rect(container, size, alignment);
            clip_rect_with_uv(dest, container, uv_min, uv_max)
        }
        ImageFit::FitHeight => {
            if texture_size.y <= 0.0 {
                return None;
            }
            let scale = container.height() / texture_size.y;
            if scale <= 0.0 || !scale.is_finite() {
                return None;
            }
            let size = Vec2::new(texture_size.x * scale, container.height());
            let dest = align_rect(container, size, alignment);
            clip_rect_with_uv(dest, container, uv_min, uv_max)
        }
        ImageFit::None => {
            let dest = align_rect(container, texture_size, alignment);
            clip_rect_with_uv(dest, container, uv_min, uv_max)
        }
    }
}

fn align_rect(container: Rect, size: Vec2, alignment: ImageAlignment) -> Rect {
    let width = size.x.max(0.0);
    let height = size.y.max(0.0);
    let x = match alignment.horizontal {
        HorizontalAlign::Left => container.min.x,
        HorizontalAlign::Center => container.min.x + (container.width() - width) * 0.5,
        HorizontalAlign::Right => container.max.x - width,
    };
    let y = match alignment.vertical {
        VerticalAlign::Bottom => container.min.y,
        VerticalAlign::Center => container.min.y + (container.height() - height) * 0.5,
        VerticalAlign::Top => container.max.y - height,
    };
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}

fn clip_rect_with_uv(
    mut rect: Rect,
    container: Rect,
    mut uv_min: Vec2,
    mut uv_max: Vec2,
) -> Option<(Rect, Vec2, Vec2)> {
    let mut width = rect.width();
    let mut height = rect.height();
    if width <= 0.0 || height <= 0.0 {
        return None;
    }

    if rect.min.x < container.min.x {
        let delta = container.min.x - rect.min.x;
        let ratio = delta / width;
        rect.min.x = container.min.x;
        uv_min.x += (uv_max.x - uv_min.x) * ratio;
        width = rect.width();
    }
    if rect.max.x > container.max.x {
        let delta = rect.max.x - container.max.x;
        let ratio = delta / width;
        rect.max.x = container.max.x;
        uv_max.x -= (uv_max.x - uv_min.x) * ratio;
    }

    if rect.min.y < container.min.y {
        let delta = container.min.y - rect.min.y;
        let ratio = delta / height;
        rect.min.y = container.min.y;
        uv_min.y += (uv_max.y - uv_min.y) * ratio;
        height = rect.height();
    }
    if rect.max.y > container.max.y {
        let delta = rect.max.y - container.max.y;
        let ratio = delta / height;
        rect.max.y = container.max.y;
        uv_max.y -= (uv_max.y - uv_min.y) * ratio;
    }

    if rect.min.x >= rect.max.x || rect.min.y >= rect.max.y {
        return None;
    }

    uv_min.x = uv_min.x.clamp(0.0, 1.0);
    uv_min.y = uv_min.y.clamp(0.0, 1.0);
    uv_max.x = uv_max.x.clamp(0.0, 1.0);
    uv_max.y = uv_max.y.clamp(0.0, 1.0);

    Some((rect, uv_min, uv_max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontAtlas;

    fn make_texture() -> ImageTexture {
        let pixels = vec![
            255, 0, 0, 255, 0, 255, 0, 255, // row 0
            0, 0, 255, 255, 255, 255, 0, 255, // row 1
        ];
        ImageTexture::from_rgba(2, 2, pixels).unwrap()
    }

    #[test]
    fn preferred_size_defaults_to_texture_size() {
        let texture = make_texture();
        let image = Image::from_texture(texture.clone());
        assert_eq!(image.preferred_size(), Vec2::new(2.0, 2.0));

        let mut styled = image.clone();
        styled.style_mut().padding = Vec2::splat(4.0);
        assert_eq!(styled.preferred_size(), Vec2::new(10.0, 10.0));
    }

    #[test]
    fn render_produces_textured_vertices() {
        let texture = make_texture();
        let mut image = Image::from_texture(texture.clone());
        image.style_mut().tint = Color32::white();

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font);
        image.layout(Vec2::ZERO, Vec2::new(10.0, 10.0));
        image.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.textures.len(), 1);
        assert!(!mesh.vertices.is_empty());
        let vertex = &mesh.vertices[0];
        assert!(vertex.mode > 4.5);
        assert_eq!(vertex.data[0], 0.0);
    }

    #[test]
    fn contain_fit_stays_inside_bounds() {
        let texture = make_texture();
        let mut image = Image::from_texture(texture);
        image.style_mut().brush.fit = ImageFit::Contain;
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font);
        image.layout(Vec2::ZERO, Vec2::new(8.0, 4.0));
        image.render(&mut renderer);
        let mesh = renderer.into_mesh();
        let rect = mesh.vertices[0].pos;
        assert!(rect.x >= 0.0);
    }

    #[test]
    fn nine_slice_generates_multiple_quads() {
        let texture = ImageTexture::from_rgba(4, 4, vec![255; 4 * 4 * 4]).unwrap();
        let mut style = ImageStyle::default();
        style.brush.source = ImageSource::Texture(texture);
        style.brush.slice = Some(ImageNineSlice {
            left: 1.0,
            right: 1.0,
            top: 1.0,
            bottom: 1.0,
        });
        let mut image = Image::with_style(style);
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font);
        image.layout(Vec2::ZERO, Vec2::new(20.0, 20.0));
        image.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(mesh.vertices.len() >= 9);
    }
}
