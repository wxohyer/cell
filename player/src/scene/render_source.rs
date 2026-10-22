//! Canonical immutable CPU-to-render resource adapter.
use cell_3d::{asset::*, projection::*};
use cell_resources::scene::SceneRuntimeSnapshot as SceneResourceSnapshot;
use render::three_d::{
    SceneRenderSource, SourceMaterialOwner, SourceModelOwner, SourceTextureOwner,
};
use std::sync::Arc;
pub struct SnapshotSource<'a>(pub &'a SceneResourceSnapshot);
impl SceneRenderSource for SnapshotSource<'_> {
    fn material_owner(&self, version: ResourceVersion) -> Option<SourceMaterialOwner> {
        self.0
            .materials
            .get(&version)
            .cloned()
            .map(SourceMaterialOwner::Plain)
    }
    fn texture_owner(&self, version: ResourceVersion) -> Option<SourceTextureOwner> {
        self.0
            .textures
            .get(&version)
            .cloned()
            .map(SourceTextureOwner::Plain)
    }
    fn model_owner(&self, version: ResourceVersion) -> Option<SourceModelOwner> {
        self.0
            .resources
            .models
            .get(&version.asset)
            .filter(|model| model.version == version)
            .cloned()
            .map(SourceModelOwner::Versioned)
    }
    fn decoded_primitive(
        &self,
        key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
        self.0.prepared.primitive(key, self.model(key.model)?)
    }
    fn generated_primitive(
        &self,
        key: &cell_3d::projection::GeneratedGeometryKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
        self.0.prepared.generated(key)
    }
    fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.0.prepared.mips(version, self.texture(version)?)
    }

    fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
        self.0.demand
    }
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        reference
            .revision
            .map(|revision| ResourceVersion {
                asset: reference.asset,
                revision,
            })
            .or_else(|| self.0.current_versions.get(&reference.asset).copied())
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        self.0
            .resources
            .models
            .get(&version.asset)
            .filter(|model| model.version == version)
            .map(|model| &model.document)
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        self.0.materials.get(&version).map(AsRef::as_ref)
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.0.textures.get(&version).map(AsRef::as_ref)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        self.0.blocks.get(&block.blob).map(AsRef::as_ref)
    }
}
