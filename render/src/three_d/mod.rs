//! Revision-keyed Scene and standalone Model previews with linear HDR composition.
//!
//! Views choose BaseColor, scene lights or the fixed-light MaterialPreview profile.
//! PBR factors and five independently bound texture roles use linear HDR shading
//! followed by one display transform. HDR studio IBL and a budgeted main-directional shadow are opt-in.
//! Each view owns camera/depth/instances; geometry and textures are shared.
//! Host-owned linear overlay passes can share opaque scene depth before the common display mapping
//! without becoming scene resources. This module performs no project or source-file IO.
mod area_lighting;
mod auxiliary;
mod environment;
mod environment_image;
pub mod environment_texture;
mod gizmo;
mod lighting;
mod lighting_scattering;
mod lines;
mod orbit;
mod outline;
mod policy;
mod recipe_camera;
pub use recipe_camera::fixed_camera_from_recipe;
mod preview_display;
mod preview_lighting;
mod scene;
mod shader_source;
mod shadow;
mod shared_resources;
mod studio_environment;
pub mod ui_surface;
mod view;
mod viewport_palette;
pub use viewport_palette::ViewportPalette;

pub use auxiliary::StaticAuxiliaryStats;
pub use environment::{GridPlane, StaticEnvironment};
pub use gizmo::{GizmoMesh, GizmoVertex, MAX_GIZMO_VERTICES, SceneHighlight, StaticEditorOverlay};
pub(crate) use lighting::GpuLightBatch;
pub use lighting::{ShadingMode, ShadingSettings};
/// Expand an editor-only projection candidate with the same bounded area sampling as Scene update.
pub fn editor_projected_lights(
    projection: &cell_3d::projection::SceneProjection,
) -> Result<Vec<cell_3d::projection::ProjectedLight>, StaticRenderError> {
    area_lighting::render_lights(projection)
}
pub use orbit::{CameraBasis, CameraProjection, OrbitCamera, StandardView};
pub use policy::{
    RasterFilters, RenderPolicyBudget, RenderPolicyCapabilities, RenderPolicyReason,
    ResolvedRenderPlan,
};
pub use preview_display::{PreviewBackground, PreviewDisplay};
pub use preview_lighting::{PreparedPreviewLights, PreviewLight, PreviewLightPayload};
pub use scene::{
    DynamicUiMaterialOverride, MaterialBindingUpdate, MaterialReplacement, PreparedMaterialOwner,
    PreparedMaterialSlot, PreviewDiagnostic, StaticSceneRenderer, StaticSceneStats,
    StreamedPumpReport, StreamedResourceError, StreamedResourceStatus,
};
pub use shader_source::{static_preview_shader_source, tonemap_shader_source};
pub use shadow::{DirectionalShadowSettings, DirectionalShadowStatus};
pub use shared_resources::StaticPreparationStats;
pub use studio_environment::{EnvironmentPrepareLimits, PreparedEnvironment, StudioEnvironment};
pub use view::{
    FireOptics, MeshPreviewShading, StaticCamera, StaticSceneFrame, StaticSceneView,
    StaticViewLimits, StaticViewStats,
};

use cell_3d::{
    asset::{AssetRef, DataBlock, MaterialAsset, ModelAsset, TextureAsset},
    projection::ResourceVersion,
};

/// Strong immutable owner for a Model borrow. The renderer still validates new owners;
/// this is a lifetime token, never a caller assertion that the document is valid or authorized.
#[derive(Clone)]
pub enum SourceModelOwner {
    Plain(std::sync::Arc<ModelAsset>),
    Versioned(std::sync::Arc<cell_3d::projection::Versioned<ModelAsset>>),
}
impl SourceModelOwner {
    pub fn model(&self) -> &ModelAsset {
        match self {
            Self::Plain(value) => value,
            Self::Versioned(value) => &value.document,
        }
    }
    pub(crate) fn matches(&self, version: ResourceVersion, model: &ModelAsset) -> bool {
        (!matches!(self,Self::Versioned(value) if value.version!=version))
            && std::ptr::eq(self.model(), model)
    }
    pub(crate) fn same_allocation(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Plain(a), Self::Plain(b)) => std::sync::Arc::ptr_eq(a, b),
            (Self::Versioned(a), Self::Versioned(b)) => std::sync::Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Strong immutable lifetime owner, not a caller validation or authorization assertion.
#[derive(Clone)]
pub enum SourceMaterialOwner {
    Plain(std::sync::Arc<MaterialAsset>),
    Versioned(std::sync::Arc<cell_3d::projection::Versioned<MaterialAsset>>),
}
impl SourceMaterialOwner {
    pub fn document(&self) -> &MaterialAsset {
        match self {
            Self::Plain(v) => v,
            Self::Versioned(v) => &v.document,
        }
    }
    pub(crate) fn matches(&self, version: ResourceVersion, document: &MaterialAsset) -> bool {
        (!matches!(self, Self::Versioned(v) if v.version != version))
            && std::ptr::eq(self.document(), document)
    }
}

/// Strong immutable lifetime owner, not a caller validation or authorization assertion.
#[derive(Clone)]
pub enum SourceTextureOwner {
    Plain(std::sync::Arc<TextureAsset>),
    Versioned(std::sync::Arc<cell_3d::projection::Versioned<TextureAsset>>),
}
impl SourceTextureOwner {
    pub fn document(&self) -> &TextureAsset {
        match self {
            Self::Plain(v) => v,
            Self::Versioned(v) => &v.document,
        }
    }
    pub(crate) fn matches(&self, version: ResourceVersion, document: &TextureAsset) -> bool {
        (!matches!(self, Self::Versioned(v) if v.version != version))
            && std::ptr::eq(self.document(), document)
    }
}

/// A host supplies one authorized, immutable snapshot. A version must always identify the same
/// document and bytes. References are resolved within that snapshot, never against live heads.
pub trait SceneRenderSource {
    fn material_owner(&self, _version: ResourceVersion) -> Option<SourceMaterialOwner> {
        None
    }
    fn texture_owner(&self, _version: ResourceVersion) -> Option<SourceTextureOwner> {
        None
    }
    fn model_owner(&self, _version: ResourceVersion) -> Option<SourceModelOwner> {
        None
    }
    fn decoded_primitive(
        &self,
        _key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<std::sync::Arc<cell_3d::asset::VerifiedPrimitive>> {
        None
    }
    fn generated_primitive(
        &self,
        _key: &cell_3d::projection::GeneratedGeometryKey,
    ) -> Option<std::sync::Arc<cell_3d::asset::VerifiedPrimitive>> {
        None
    }
    fn decoded_mips(
        &self,
        _version: ResourceVersion,
    ) -> Option<std::sync::Arc<cell_3d::asset::VerifiedTextureMips>> {
        None
    }

    fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
        cell_3d::display::ResourceDemand::FULL
    }
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion>;
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset>;
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset>;
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset>;
    fn block(&self, block: &DataBlock) -> Option<&[u8]>;
}

/// Logical live resource limits. Transactional replacement can temporarily retain both old and
/// new snapshots. Driver staging/in-flight allocations and CPU decode scratch are not included.
#[derive(Clone, Copy, Debug)]
pub struct StaticSceneLimits {
    pub max_draws: usize,
    pub max_geometries: usize,
    pub max_materials: usize,
    pub max_textures: usize,
    pub max_geometry_bytes: u64,
    pub max_texture_bytes: u64,
    pub max_decode_bytes: u64,
    /// Dynamic pose uniforms; excludes the fixed 16 KiB identity palette.
    pub max_skin_palette_bytes: u64,
}
impl Default for StaticSceneLimits {
    fn default() -> Self {
        Self {
            max_draws: 200_000,
            max_geometries: 16_384,
            max_materials: 16_384,
            max_textures: 4096,
            max_geometry_bytes: 256 * 1024 * 1024,
            max_texture_bytes: 128 * 1024 * 1024,
            max_decode_bytes: 128 * 1024 * 1024,
            max_skin_palette_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StaticRenderError {
    #[error("static preview preparation cancelled")]
    Cancelled,
    #[error(transparent)]
    FrameResource(#[from] crate::core::frame_resources::FrameResourceError),
    #[error(
        "fixed initialization {required} bytes exceeds whole frame upload allowance {limit} bytes"
    )]
    InitializationBudgetExceeded { required: u64, limit: u64 },
    #[error(transparent)]
    ResourceBudget(#[from] crate::core::resource_budget::ResourceBudgetError),
    #[error("invalid canonical resource: {0}")]
    Asset(#[from] cell_3d::asset::AssetError),
    #[error("missing or mismatched snapshot resource: {0}")]
    Missing(&'static str),
    #[error("static rendering budget exceeded: {0}")]
    Budget(&'static str),
    #[error("unsupported preview feature: {0}")]
    Unsupported(&'static str),
    #[error("unsupported texture {texture:?} ({format:?}): {reason}")]
    UnsupportedTexture {
        texture: cell_3d::projection::ResourceVersion,
        format: cell_3d::asset::PixelFormat,
        reason: &'static str,
    },
    #[error("invalid or overflowing camera, transform or material value")]
    NonFinite,
    #[error("view or target belongs to a different shared device ownership domain")]
    WrongDevice,
    #[error("preview target must use Rgba8UnormSrgb")]
    TargetFormat,
}

fn add_bytes(
    total: &mut u64,
    bytes: u64,
    max: u64,
    label: &'static str,
) -> Result<(), StaticRenderError> {
    *total = total
        .checked_add(bytes)
        .ok_or(StaticRenderError::Budget(label))?;
    if *total > max {
        return Err(StaticRenderError::Budget(label));
    }
    Ok(())
}

fn resolve(
    source: &dyn SceneRenderSource,
    reference: &AssetRef,
) -> Result<ResourceVersion, StaticRenderError> {
    let version = source
        .resolve(reference)
        .ok_or(StaticRenderError::Missing("reference"))?;
    if version.asset != reference.asset
        || reference
            .revision
            .is_some_and(|pin| pin != version.revision)
    {
        return Err(StaticRenderError::Missing("reference identity or pin"));
    }
    Ok(version)
}
