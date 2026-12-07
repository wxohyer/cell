use super::*;
use crate::TextureVersion;

/// 缓存几何所依赖图集的像素位置已不存在时的错误。
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum StaleMeshError {
    #[error("text geometry belongs to another or reset font atlas")]
    FontAtlas,
    #[error("image geometry belongs to another or reset image atlas")]
    ImageAtlas,
}

impl From<crate::font::FontProjectionError> for StaleMeshError {
    fn from(error: crate::font::FontProjectionError) -> Self {
        match error {
            crate::font::FontProjectionError::StaleFontAtlas => Self::FontAtlas,
        }
    }
}

fn compatible(mapping: cell_graphics::TextureMapping, current: Option<TextureVersion>) -> bool {
    current.is_some_and(|current| {
        mapping.identity == current.identity.as_u128()
            && mapping.content_epoch == current.content_epoch
    })
}

pub(crate) fn validate_mesh(
    mesh: &UiMesh,
    font: TextureVersion,
    images: Option<TextureVersion>,
) -> Result<(), StaleMeshError> {
    if mesh
        .font_mapping
        .is_some_and(|mapping| !compatible(mapping, Some(font)))
    {
        return Err(StaleMeshError::FontAtlas);
    }
    if mesh
        .image_mapping
        .is_some_and(|mapping| !compatible(mapping, images))
    {
        return Err(StaleMeshError::ImageAtlas);
    }
    Ok(())
}

pub(crate) fn mesh_sampling_current(
    mesh: &UiMesh,
    font: TextureVersion,
    images: Option<TextureVersion>,
) -> bool {
    mesh.font_mapping
        .is_none_or(|mapping| mapping == font.mapping())
        && mesh
            .image_mapping
            .is_none_or(|mapping| images.map(TextureVersion::mapping) == Some(mapping))
}

fn scale(uv: Vec2, x: f32, y: f32) -> Vec2 {
    Vec2::new(uv.x * x, uv.y * y)
}

fn image_vertex(vertex: &cell_graphics::Vertex) -> bool {
    matches!(
        vertex.mode,
        IMAGE_MODE | SDF_FILL_MODE | SDF_STROKE_MODE | SDF_GLOW_MODE
    )
}

pub(crate) fn rebase_mesh(
    mesh: &mut UiMesh,
    font: TextureVersion,
    images: Option<TextureVersion>,
) -> Result<(), StaleMeshError> {
    validate_mesh(mesh, font, images)?;
    if let Some(previous) = mesh.font_mapping
        && previous != font.mapping()
    {
        let x = previous.dimensions.0 as f32 / font.dimensions.0 as f32;
        let y = previous.dimensions.1 as f32 / font.dimensions.1 as f32;
        for glyph in &mut mesh.glyphs {
            glyph.uv_min = scale(glyph.uv_min, x, y);
            glyph.uv_max = scale(glyph.uv_max, x, y);
        }
        mesh.font_mapping = Some(font.mapping());
    }
    if let (Some(previous), Some(current)) = (mesh.image_mapping, images)
        && previous != current.mapping()
    {
        let x = previous.dimensions.0 as f32 / current.dimensions.0 as f32;
        let y = previous.dimensions.1 as f32 / current.dimensions.1 as f32;
        for vertex in mesh
            .vertices
            .iter_mut()
            .filter(|vertex| image_vertex(vertex))
        {
            vertex.uv = scale(vertex.uv, x, y);
        }
        mesh.image_mapping = Some(current.mapping());
    }
    Ok(())
}

pub(super) fn finalize_mesh(
    mut mesh: UiMesh,
    font: TextureVersion,
    images: Option<TextureVersion>,
) -> UiMesh {
    for glyph in &mut mesh.glyphs {
        glyph.uv_min = scale(
            glyph.uv_min,
            1.0 / font.dimensions.0 as f32,
            1.0 / font.dimensions.1 as f32,
        );
        glyph.uv_max = scale(
            glyph.uv_max,
            1.0 / font.dimensions.0 as f32,
            1.0 / font.dimensions.1 as f32,
        );
    }
    mesh.font_mapping = (!mesh.glyphs.is_empty()).then(|| font.mapping());
    mesh.image_mapping = images
        .filter(|_| mesh.vertices.iter().any(image_vertex))
        .map(TextureVersion::mapping);
    mesh
}

pub(super) fn into_build_coordinates(mesh: &mut UiMesh, font: TextureVersion) {
    for glyph in &mut mesh.glyphs {
        glyph.uv_min = scale(
            glyph.uv_min,
            font.dimensions.0 as f32,
            font.dimensions.1 as f32,
        );
        glyph.uv_max = scale(
            glyph.uv_max,
            font.dimensions.0 as f32,
            font.dimensions.1 as f32,
        );
    }
    // 内部字形在捕获/整帧结束前使用像素坐标。
    mesh.font_mapping = None;
    mesh.image_mapping = None;
}
