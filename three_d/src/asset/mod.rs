//! Canonical static 3D resources. No I/O, project mutation or GPU objects.
mod blob;
mod decode;
mod draft;
mod material;
mod model;
mod subsurface;
mod texture;
mod validated;
mod verified_decode;

pub use blob::*;
pub use decode::*;
pub use draft::*;
pub use material::*;
pub use model::*;
pub use subsurface::*;
pub use texture::*;
pub use validated::*;
pub use verified_decode::*;

use db::{AssetId, AssetKind, AssetRevisionId, BlobReference};
use serde::{Deserialize, Serialize};

pub const MAX_DESCRIPTOR_BYTES: usize = 1024 * 1024;
pub const MAX_ANIMATION_DESCRIPTOR_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_ITEMS: usize = 16_384;
pub const MAX_BLOB_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("unsupported Cell 3D schema or profile")]
    Unsupported,
    #[error("invalid Cell 3D resource: {0}")]
    Invalid(&'static str),
    #[error("Cell 3D validation budget exceeded")]
    Budget,
    #[error("invalid Cell 3D JSON: {0}")]
    Json(#[from] serde_json::Error),
}
pub type AssetResult<T> = Result<T, AssetError>;

/// Stable source-assigned or generated identity, never an array position.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct LocalId(String);
impl LocalId {
    pub fn new(value: impl Into<String>) -> AssetResult<Self> {
        let value = value.into();
        if !text_valid(&value, 128) {
            return Err(AssetError::Invalid("local identity"));
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Directly owned string capacity for Host allocation accounting. This is
    /// transient layout information, never part of identity or serialization.
    pub fn heap_capacity_bytes(&self) -> usize {
        self.0.capacity()
    }
}
impl<'de> Deserialize<'de> for LocalId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetRef {
    pub asset: AssetId,
    pub revision: Option<AssetRevisionId>,
}

/// Strict v1 envelope. Future semantics require a schema revision, never silent defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetDocument {
    pub schema_id: String,
    pub schema_version: u32,
    pub data: AssetData,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum AssetData {
    Model(ModelAsset),
    Material(MaterialAsset),
    Texture(TextureAsset),
    Animation(crate::animation::AnimationAsset),
    Effect(crate::effects::EffectAsset),
}

impl AssetDocument {
    pub fn new(data: AssetData) -> Self {
        Self {
            schema_id: data.schema().into(),
            schema_version: crate::CURRENT_SCHEMA_VERSION,
            data,
        }
    }
    pub fn decode(bytes: &[u8]) -> AssetResult<Self> {
        if bytes.len() > MAX_ANIMATION_DESCRIPTOR_BYTES {
            return Err(AssetError::Budget);
        }
        let document: Self = serde_json::from_slice(bytes)?;
        if matches!(document.data, AssetData::Effect(_)) {
            crate::effects::validate_json(bytes)?;
        }
        if bytes.len() > document.descriptor_budget() {
            return Err(AssetError::Budget);
        }
        document.validate()?;
        Ok(document)
    }
    pub fn encode(&self) -> AssetResult<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > self.descriptor_budget() {
            return Err(AssetError::Budget);
        }
        Ok(bytes)
    }
    fn descriptor_budget(&self) -> usize {
        if matches!(self.data, AssetData::Animation(_)) {
            MAX_ANIMATION_DESCRIPTOR_BYTES
        } else {
            MAX_DESCRIPTOR_BYTES
        }
    }
    pub fn kind(&self) -> AssetKind {
        match self.data {
            AssetData::Model(_) => AssetKind::Model,
            AssetData::Material(_) => AssetKind::Material,
            AssetData::Texture(_) => AssetKind::Texture,
            AssetData::Animation(_) => AssetKind::Animation,
            AssetData::Effect(_) => AssetKind::Custom("cell.effect".into()),
        }
    }
    pub fn validate(&self) -> AssetResult<()> {
        if self.schema_version != crate::CURRENT_SCHEMA_VERSION
            || self.schema_id != self.data.schema()
        {
            return Err(AssetError::Unsupported);
        }
        match &self.data {
            AssetData::Model(v) => v.validate(),
            AssetData::Material(v) => v.validate(),
            AssetData::Texture(v) => v.validate(),
            AssetData::Animation(v) => v.validate().map_err(|_| AssetError::Invalid("animation")),
            AssetData::Effect(v) => v.validate(),
        }
    }
    pub fn blobs(&self) -> &[DataBlock] {
        match &self.data {
            AssetData::Model(v) => &v.blocks,
            AssetData::Texture(v) => &v.blocks,
            AssetData::Material(_) => &[],
            AssetData::Animation(_) => &[],
            AssetData::Effect(_) => &[],
        }
    }
    /// Match exactly the Revision's auxiliary roles (the primary `content` is excluded).
    pub fn validate_blob_manifest(&self, blobs: &[BlobReference]) -> AssetResult<()> {
        self.validated()?.validate_blob_manifest(blobs)
    }
    fn validate_blob_manifest_contents(&self, blobs: &[BlobReference]) -> AssetResult<()> {
        if blobs.len() != self.blobs().len() {
            return Err(AssetError::Invalid("blob manifest cardinality"));
        }
        let actual: std::collections::BTreeMap<_, _> = blobs
            .iter()
            .map(|b| (b.role.as_str(), (b.blob, b.len)))
            .collect();
        if actual.len() != blobs.len() {
            return Err(AssetError::Invalid("duplicate manifest role"));
        }
        for block in self.blobs() {
            if actual.get(block.role.as_str()) != Some(&(block.blob, block.len)) {
                return Err(AssetError::Invalid("blob manifest mismatch"));
            }
        }
        Ok(())
    }
    /// Validate every span referencing this role; the caller reads one bounded block at a time.
    pub fn validate_blob(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        self.validate()?;
        self.validate_blob_identity(role, bytes)?;
        if let AssetData::Model(model) = &self.data {
            model.validate_blob(role, bytes)?;
        }
        if let AssetData::Texture(texture) = &self.data {
            texture.validate_blob_contents(role, bytes)?;
        }
        Ok(())
    }
    fn validate_blob_identity(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        let block = self
            .blobs()
            .iter()
            .find(|b| b.role == role)
            .ok_or(AssetError::Invalid("unknown blob role"))?;
        if bytes.len() as u64 != block.len || db::BlobId::for_bytes(bytes) != block.blob {
            return Err(AssetError::Invalid("blob length or digest"));
        }
        Ok(())
    }
    /// Descriptor graph for resource loading. Effect audio remains a runtime
    /// dependency; only the workbench animation is added separately by Project.
    pub fn references(&self) -> Vec<(AssetRef, AssetKind)> {
        match &self.data {
            AssetData::Model(v) => v
                .material_slots
                .iter()
                .filter_map(|s| s.material.map(|a| (a, AssetKind::Material)))
                .collect(),
            AssetData::Material(v) => v
                .textures
                .iter()
                .map(|b| (b.texture, AssetKind::Texture))
                .collect(),
            AssetData::Texture(_) => Vec::new(),
            AssetData::Animation(_) => Vec::new(),
            AssetData::Effect(v) => {
                let mut refs: Vec<(AssetRef, AssetKind)> = v
                    .resources
                    .iter()
                    .filter_map(|r| match r.source {
                        crate::effects::EffectResourceSource::Asset(reference) => Some((
                            reference,
                            match r.kind {
                                crate::effects::ResourceKind::Texture => AssetKind::Texture,
                                crate::effects::ResourceKind::Model => AssetKind::Model,
                            },
                        )),
                        _ => None,
                    })
                    .collect();
                if let Some(attachment) = &v.attachment {
                    for resource in attachment.slot.resources.values() {
                        refs.push((
                            AssetRef {
                                asset: resource.asset,
                                revision: resource.revision,
                            },
                            resource.kind.clone(),
                        ));
                    }
                    if let blueprint_definition::BehaviorSource::Shared { resource, .. } =
                        &attachment.source
                    {
                        refs.push((
                            AssetRef {
                                asset: resource.asset,
                                revision: resource.revision,
                            },
                            resource.kind.clone(),
                        ));
                    }
                }
                for clip in v.sound_clips() {
                    let reference = (clip, AssetKind::Audio);
                    if !refs.contains(&reference) {
                        refs.push(reference);
                    }
                }
                refs
            }
        }
    }
    /// Slots are stable local IDs in the material slots or texture bindings, never array offsets.
    pub fn bind(&mut self, slot: &str, reference: AssetRef) -> AssetResult<()> {
        match &mut self.data {
            AssetData::Model(v) => {
                let target = v
                    .material_slots
                    .iter_mut()
                    .find(|s| s.id.as_str() == slot)
                    .ok_or(AssetError::Invalid("unknown material slot"))?;
                target.material = Some(reference);
            }
            AssetData::Material(v) => {
                let target = v
                    .textures
                    .iter_mut()
                    .find(|s| s.id.as_str() == slot)
                    .ok_or(AssetError::Invalid("unknown texture binding"))?;
                target.texture = reference;
            }
            AssetData::Effect(v) => {
                let target = v
                    .resources
                    .iter_mut()
                    .find(|r| r.id.as_str() == slot)
                    .ok_or(AssetError::Invalid("unknown effect resource slot"))?;
                target.source = crate::effects::EffectResourceSource::Asset(reference);
            }
            AssetData::Texture(_) => {
                return Err(AssetError::Invalid("texture has no asset binding"));
            }
            AssetData::Animation(_) => {
                return Err(AssetError::Invalid("animation has no asset binding"));
            }
        }
        Ok(())
    }
    /// Resolve only floating references for publication. Existing pins retain their
    /// exact historical revision. The original author descriptor is never changed.
    /// Resource slots use the same domain `bind` operation as existing edits.
    pub fn freeze_runtime_references(
        &self,
        versions: &std::collections::BTreeMap<AssetId, crate::projection::ResourceVersion>,
    ) -> AssetResult<Self> {
        let slots: Vec<(String, AssetRef)> = match &self.data {
            AssetData::Model(model) => model
                .material_slots
                .iter()
                .filter_map(|slot| {
                    slot.material
                        .map(|reference| (slot.id.as_str().into(), reference))
                })
                .collect(),
            AssetData::Material(material) => material
                .textures
                .iter()
                .map(|binding| (binding.id.as_str().into(), binding.texture))
                .collect(),
            AssetData::Texture(_) | AssetData::Animation(_) => Vec::new(),
            AssetData::Effect(effect) => effect
                .resources
                .iter()
                .filter_map(|resource| match resource.source {
                    crate::effects::EffectResourceSource::Asset(reference) => {
                        Some(Ok((resource.id.as_str().into(), reference)))
                    }
                    crate::effects::EffectResourceSource::Builtin { .. } => None,
                    crate::effects::EffectResourceSource::Alias { .. } => Some(Err(
                        AssetError::Invalid("unresolved runtime FX resource alias"),
                    )),
                })
                .collect::<AssetResult<Vec<_>>>()?,
        };
        let mut frozen = self.clone();
        for (slot, mut reference) in slots {
            if reference.revision.is_none() {
                let version = versions
                    .get(&reference.asset)
                    .filter(|value| value.asset == reference.asset)
                    .ok_or(AssetError::Invalid("resource has no exact runtime version"))?;
                reference.revision = Some(version.revision);
            }
            frozen.bind(&slot, reference)?;
        }
        // Author behavior attachment is compiled into a separate runtime program/binding chunk.
        if let AssetData::Effect(effect) = &mut frozen.data {
            effect.attachment = None;
            for track in effect
                .sound_clips_mut()
                .filter(|clip| clip.revision.is_none())
            {
                let version = versions
                    .get(&track.asset)
                    .filter(|version| version.asset == track.asset)
                    .ok_or(AssetError::Invalid(
                        "effect audio has no exact runtime version",
                    ))?;
                track.revision = Some(version.revision);
            }
            for resource in &mut effect.resources {
                resource.preview_animation = None;
            }
        }
        Ok(frozen)
    }

    pub fn remap_assets(
        &mut self,
        assets: &std::collections::BTreeMap<AssetId, AssetId>,
    ) -> AssetResult<()> {
        let remap = |reference: &mut AssetRef| -> AssetResult<()> {
            if let Some(destination) = assets.get(&reference.asset) {
                // The copy plan does not supply a revision identity mapping.
                if reference.revision.is_some() {
                    return Err(AssetError::Invalid("pinned copy requires revision mapping"));
                }
                reference.asset = *destination;
            }
            Ok(())
        };
        match &mut self.data {
            AssetData::Model(v) => {
                for slot in &mut v.material_slots {
                    if let Some(r) = &mut slot.material {
                        remap(r)?;
                    }
                }
            }
            AssetData::Material(v) => {
                // Reject unsupported pinned copies before changing any binding,
                // including the complete seven-role PBR reference closure.
                if v.textures.iter().any(|binding| {
                    binding.texture.revision.is_some()
                        && assets.contains_key(&binding.texture.asset)
                }) {
                    return Err(AssetError::Invalid("pinned copy requires revision mapping"));
                }
                for binding in &mut v.textures {
                    remap(&mut binding.texture)?;
                }
            }
            AssetData::Texture(_) => {}
            AssetData::Animation(_) => {}
            AssetData::Effect(v) => {
                // Reject every unsupported pinned remap before changing any resource slot.
                for r in &v.resources {
                    if r.preview_animation
                        .is_some_and(|clip| assets.contains_key(&clip.asset))
                    {
                        return Err(AssetError::Invalid("pinned copy requires revision mapping"));
                    }
                    if let crate::effects::EffectResourceSource::Asset(reference) = r.source
                        && reference.revision.is_some()
                        && assets.contains_key(&reference.asset)
                    {
                        return Err(AssetError::Invalid("pinned copy requires revision mapping"));
                    }
                }
                if let Some(attachment) = &v.attachment {
                    for resource in attachment.slot.resources.values() {
                        if resource.revision.is_some() && assets.contains_key(&resource.asset) {
                            return Err(AssetError::Invalid(
                                "pinned copy requires revision mapping",
                            ));
                        }
                    }
                    if let blueprint_definition::BehaviorSource::Shared { resource, .. } =
                        &attachment.source
                        && resource.revision.is_some()
                        && assets.contains_key(&resource.asset)
                    {
                        return Err(AssetError::Invalid("pinned copy requires revision mapping"));
                    }
                }
                if v.sound_clips()
                    .any(|clip| clip.revision.is_some() && assets.contains_key(&clip.asset))
                {
                    return Err(AssetError::Invalid("pinned copy requires revision mapping"));
                }
                for audio in v.sound_clips_mut() {
                    remap(audio)?;
                }
                for r in &mut v.resources {
                    if let crate::effects::EffectResourceSource::Asset(reference) = &mut r.source {
                        remap(reference)?;
                    }
                }
                if let Some(attachment) = &mut v.attachment {
                    for resource in attachment.slot.resources.values_mut() {
                        if let Some(destination) = assets.get(&resource.asset) {
                            resource.asset = *destination;
                        }
                    }
                    if let blueprint_definition::BehaviorSource::Shared { resource, .. } =
                        &mut attachment.source
                        && let Some(destination) = assets.get(&resource.asset)
                    {
                        resource.asset = *destination;
                    }
                }
            }
        }
        Ok(())
    }
}
impl AssetData {
    fn schema(&self) -> &'static str {
        match self {
            Self::Model(_) => "cell.model",
            Self::Material(_) => "cell.material",
            Self::Texture(_) => "cell.texture",
            Self::Animation(_) => "cell.animation",
            Self::Effect(_) => "cell.effect",
        }
    }
}
/// An optional object may be absent, but an explicitly present extension must be an object.
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}
pub(crate) fn text_valid(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit && !value.chars().any(char::is_control)
}
pub(crate) fn require(condition: bool, why: &'static str) -> AssetResult<()> {
    if condition {
        Ok(())
    } else {
        Err(AssetError::Invalid(why))
    }
}
pub(crate) fn finite(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite())
}
