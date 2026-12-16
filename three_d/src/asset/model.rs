use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateSystem {
    RightHandedYUpMeters,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub translation: [f64; 3],
    pub rotation: [f64; 4],
    pub scale: [f64; 3],
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        }
    }
}
impl Transform {
    pub fn validate(&self) -> AssetResult<()> {
        // Imported Model nodes can use a zero scale to hide geometry until an animation
        // reveals it. Scene author transforms still require invertible scales.
        let mut scene = crate::document::SceneTransform {
            translation: self.translation,
            rotation: self.rotation,
            scale: self.scale,
        };
        for value in &mut scene.scale {
            if *value == 0.0 {
                *value = 1.0;
            }
        }
        scene.validate().map_err(|_| AssetError::Invalid("TRS"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}
impl Bounds {
    fn validate(&self) -> AssetResult<()> {
        require(
            finite(&self.min) && finite(&self.max) && (0..3).all(|i| self.min[i] <= self.max[i]),
            "bounds",
        )
    }
    fn contains(&self, value: &[f64]) -> bool {
        // Positions are authored as f32 streams while bounds are serialized as f64. Allow the
        // tiny decimal round-trip drift introduced by JSON without weakening real bounds checks.
        (0..3).all(|i| {
            let epsilon = 1e-12 * self.min[i].abs().max(self.max[i].abs()).max(1.);
            value[i] >= self.min[i] - epsilon && value[i] <= self.max[i] + epsilon
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelNode {
    pub id: LocalId,
    pub name: String,
    pub parent: Option<LocalId>,
    pub transform: Transform,
    pub mesh: Option<LocalId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialSlot {
    pub id: LocalId,
    pub material: Option<AssetRef>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshPrimitive {
    pub id: LocalId,
    pub positions: TypedStream,
    pub normals: Option<TypedStream>,
    pub tangents: Option<TypedStream>,
    /// Consecutive UV sets starting at zero (at most four).
    pub texcoords: Vec<TypedStream>,
    pub colors: Option<TypedStream>,
    /// Canonical JOINTS_0 and WEIGHTS_0 streams for a skinned Model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joints: Option<TypedStream>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<TypedStream>,
    /// Triangle-list indices, CCW front face, little-endian u32.
    pub indices: TypedStream,
    pub material_slot: Option<LocalId>,
    /// Local-space bounds, conservatively containing all positions.
    pub bounds: Bounds,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelMesh {
    pub id: LocalId,
    pub primitives: Vec<MeshPrimitive>,
}
/// Preferred camera viewpoint for Project Browser model thumbnails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelThumbnailView {
    #[default]
    Front,
    ThreeQuarter,
    Right,
    Left,
    Back,
    Top,
}
impl ModelThumbnailView {
    pub const ALL: [Self; 6] = [
        Self::Front,
        Self::ThreeQuarter,
        Self::Right,
        Self::Left,
        Self::Back,
        Self::Top,
    ];

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn index(self) -> usize {
        match self {
            Self::Front => 0,
            Self::ThreeQuarter => 1,
            Self::Right => 2,
            Self::Left => 3,
            Self::Back => 4,
            Self::Top => 5,
        }
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelAsset {
    pub coordinates: CoordinateSystem,
    pub blocks: Vec<DataBlock>,
    pub nodes: Vec<ModelNode>,
    pub meshes: Vec<ModelMesh>,
    pub material_slots: Vec<MaterialSlot>,
    /// Optional physical lights. A present extension must be an object, never explicit null.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::present"
    )]
    pub lighting: Option<crate::light::ModelLighting>,
    /// Optional skinning. Mesh JOINTS/WEIGHTS bind to this stable skeleton identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skinning: Option<crate::skinning::SkinnedModel>,
    /// Optional preferred Project Browser thumbnail viewpoint (defaults to Front).
    #[serde(default, skip_serializing_if = "ModelThumbnailView::is_default")]
    pub thumbnail_view: ModelThumbnailView,
}
impl ModelAsset {
    pub fn validate(&self) -> AssetResult<()> {
        let blocks = block_map(&self.blocks)?;
        if self.nodes.len() > MAX_ITEMS
            || self.meshes.len() > MAX_ITEMS
            || self.material_slots.len() > MAX_ITEMS
        {
            return Err(AssetError::Budget);
        }
        require(!self.nodes.is_empty(), "empty model hierarchy")?;
        // All identities share a namespace; reordering the arrays cannot change their meaning.
        let mut identities = BTreeSet::new();
        let mut insert =
            |id: &LocalId| require(identities.insert(id.clone()), "duplicate local identity");
        for node in &self.nodes {
            insert(&node.id)?;
        }
        for mesh in &self.meshes {
            insert(&mesh.id)?;
        }
        for slot in &self.material_slots {
            insert(&slot.id)?;
        }
        if let Some(lighting) = &self.lighting {
            require(
                lighting.lights.len() <= crate::light::MAX_PUNCTUAL_LIGHTS
                    && lighting.bindings.len() <= MAX_ITEMS,
                "model light budget",
            )?;
            for light in &lighting.lights {
                insert(&light.id)?;
                require(text_valid(&light.name, 256), "light name")?;
                light.light.validate()?;
            }
            let nodes: BTreeSet<_> = self.nodes.iter().map(|n| &n.id).collect();
            let lights: BTreeSet<_> = lighting.lights.iter().map(|n| &n.id).collect();
            let mut bound = BTreeSet::new();
            for binding in &lighting.bindings {
                require(
                    nodes.contains(&binding.node)
                        && lights.contains(&binding.light)
                        && bound.insert(&binding.node),
                    "model light binding",
                )?;
            }
        }
        if let Some(skinning) = &self.skinning {
            skinning.validate()?;
        }
        let nodes: BTreeMap<_, _> = self.nodes.iter().map(|n| (&n.id, n)).collect();
        let meshes: BTreeSet<_> = self.meshes.iter().map(|m| &m.id).collect();
        let slots: BTreeSet<_> = self.material_slots.iter().map(|m| &m.id).collect();
        let mut done = BTreeSet::new();
        for node in &self.nodes {
            require(text_valid(&node.name, 256), "node name")?;
            node.transform.validate()?;
            require(
                node.mesh.as_ref().is_none_or(|id| meshes.contains(id)),
                "missing mesh",
            )?;
            let mut chain = BTreeSet::new();
            let mut current = Some(&node.id);
            while let Some(id) = current {
                if done.contains(id) {
                    break;
                }
                require(chain.insert(id), "model hierarchy cycle")?;
                let parent = nodes.get(id).ok_or(AssetError::Invalid("missing parent"))?;
                current = parent.parent.as_ref();
            }
            done.extend(chain);
        }
        let mut primitives = 0usize;
        let mut chunks = 0usize;
        let mut used = BTreeSet::new();
        let mut validation_bytes = 0u64;
        for mesh in &self.meshes {
            require(!mesh.primitives.is_empty(), "empty mesh")?;
            primitives = primitives
                .checked_add(mesh.primitives.len())
                .ok_or(AssetError::Budget)?;
            if primitives > MAX_ITEMS {
                return Err(AssetError::Budget);
            }
            for primitive in &mesh.primitives {
                insert(&primitive.id)?;
                primitive.bounds.validate()?;
                require(
                    primitive
                        .material_slot
                        .as_ref()
                        .is_none_or(|id| slots.contains(id)),
                    "missing material slot",
                )?;
                require(
                    primitive.positions.format == ElementFormat::F32x3
                        && primitive.positions.count <= u32::MAX as u64,
                    "position format or count",
                )?;
                require(
                    primitive.indices.format == ElementFormat::U32
                        && primitive.indices.count % 3 == 0,
                    "triangle indices",
                )?;
                require(primitive.texcoords.len() <= 4, "UV set count")?;
                require(
                    primitive.tangents.is_none() || primitive.normals.is_some(),
                    "tangents require normals",
                )?;
                require(
                    primitive.joints.is_some() == primitive.weights.is_some()
                        && primitive
                            .joints
                            .as_ref()
                            .is_none_or(|stream| stream.format == ElementFormat::U16x4)
                        && primitive
                            .weights
                            .as_ref()
                            .is_none_or(|stream| stream.format == ElementFormat::F32x4)
                        && primitive
                            .joints
                            .as_ref()
                            .is_none_or(|stream| stream.count == primitive.positions.count)
                        && primitive
                            .weights
                            .as_ref()
                            .is_none_or(|stream| stream.count == primitive.positions.count),
                    "skinning stream format or count",
                )?;
                require(
                    self.skinning.is_none() || primitive.joints.is_some(),
                    "skinned model primitive lacks JOINTS/WEIGHTS",
                )?;
                for (stream, format) in primitive.attributes() {
                    require(
                        stream.format == format && stream.count == primitive.positions.count,
                        "vertex attribute format or count",
                    )?;
                }
                for stream in primitive.streams() {
                    stream.validate(&blocks)?;
                    chunks = chunks
                        .checked_add(stream.chunks.len())
                        .ok_or(AssetError::Budget)?;
                    if chunks > MAX_ITEMS {
                        return Err(AssetError::Budget);
                    }
                    for chunk in &stream.chunks {
                        used.insert(chunk.role.as_str());
                        validation_bytes = validation_bytes
                            .checked_add(chunk.len)
                            .ok_or(AssetError::Budget)?;
                    }
                }
            }
        }
        if validation_bytes > 1024 * 1024 * 1024 {
            return Err(AssetError::Budget);
        }
        require(used.len() == blocks.len(), "unreferenced model block")
    }
    pub(crate) fn validate_blob(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        self.validate_blob_uses(self.meshes.iter().flat_map(|m| &m.primitives), role, bytes)
    }
    fn validate_blob_uses<'a>(
        &self,
        primitives: impl IntoIterator<Item = &'a MeshPrimitive>,
        role: &str,
        bytes: &[u8],
    ) -> AssetResult<()> {
        for primitive in primitives {
            for (stream, usage) in primitive.stream_uses() {
                for chunk in stream.chunks.iter().filter(|c| c.role == role) {
                    for element in chunk.bytes(bytes)?.chunks_exact(stream.stride as usize) {
                        if matches!(usage, Usage::Index) {
                            let index = u32::from_le_bytes(
                                element
                                    .try_into()
                                    .map_err(|_| AssetError::Invalid("index bytes"))?,
                            );
                            require(
                                (index as u64) < primitive.positions.count,
                                "index out of range",
                            )?;
                            continue;
                        }
                        if matches!(usage, Usage::Joints) {
                            let joint_count = self
                                .skinning
                                .as_ref()
                                .map_or(0, |skin| skin.skeleton.joints.len());
                            for bytes in element.as_chunks::<2>().0 {
                                require(
                                    usize::from(u16::from_le_bytes(*bytes)) < joint_count,
                                    "joint index",
                                )?;
                            }
                            continue;
                        }
                        let mut value = [0f64; 4];
                        for (i, component) in element.as_chunks::<4>().0.iter().enumerate() {
                            value[i] = f32::from_le_bytes(*component) as f64;
                        }
                        require(finite(&value), "non-finite vertex value")?;
                        match usage {
                            Usage::Position => require(
                                primitive.bounds.contains(&value),
                                "position outside bounds",
                            )?,
                            Usage::Normal | Usage::Tangent => {
                                let length: f64 = value[..3].iter().map(|v| v * v).sum();
                                require((length - 1.).abs() <= 1e-3, "non-unit direction")?;
                                if matches!(usage, Usage::Tangent) {
                                    require(value[3].abs() == 1., "tangent handedness")?;
                                }
                            }
                            Usage::Color => require(
                                value.iter().all(|v| (0. ..=1.).contains(v)),
                                "vertex color range",
                            )?,
                            Usage::Joints => {
                                let joint_count = self
                                    .skinning
                                    .as_ref()
                                    .map_or(0, |skin| skin.skeleton.joints.len());
                                for joint in value[..4].iter() {
                                    require(
                                        *joint >= 0. && (*joint as usize) < joint_count,
                                        "joint index",
                                    )?;
                                }
                            }
                            Usage::Weights => require(
                                (value.iter().sum::<f64>() - 1.).abs() <= 1e-3
                                    && value.iter().all(|v| *v >= 0.),
                                "skin weights",
                            )?,
                            Usage::Uv | Usage::Index => {}
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Built only after complete model validation. Every primitive using a role is retained once;
/// validation within that primitive still visits every matching stream and chunk.
pub(super) struct ModelBlobUses<'a> {
    model: &'a ModelAsset,
    index: std::borrow::Cow<'a, ModelBlobUseIndex>,
}

/// Owned positions into an already validated immutable Model. No references or raw addresses
/// survive across progressive loading batches.
#[derive(Clone)]
pub(super) struct ModelBlobUseIndex {
    primitives: BTreeMap<String, Vec<(usize, usize)>>,
}

impl ModelBlobUseIndex {
    pub(super) fn new(model: &ModelAsset) -> Self {
        let mut primitives: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for (mesh_index, mesh) in model.meshes.iter().enumerate() {
            for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
                let roles: BTreeSet<_> = primitive
                    .stream_uses()
                    .into_iter()
                    .flat_map(|(stream, _)| stream.chunks.iter().map(|chunk| chunk.role.as_str()))
                    .collect();
                for role in roles {
                    primitives
                        .entry(role.to_owned())
                        .or_default()
                        .push((mesh_index, primitive_index));
                }
            }
        }
        Self { primitives }
    }
}

impl<'a> ModelBlobUses<'a> {
    pub(super) fn new(model: &'a ModelAsset) -> Self {
        Self {
            model,
            index: std::borrow::Cow::Owned(ModelBlobUseIndex::new(model)),
        }
    }

    pub(super) fn with_index(model: &'a ModelAsset, index: &'a ModelBlobUseIndex) -> Self {
        Self {
            model,
            index: std::borrow::Cow::Borrowed(index),
        }
    }

    pub(super) fn validate_blob(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        let primitives = self
            .index
            .primitives
            .get(role)
            .ok_or(AssetError::Invalid("unknown blob role"))?;
        self.model.validate_blob_uses(
            primitives
                .iter()
                .map(|&(mesh, primitive)| &self.model.meshes[mesh].primitives[primitive]),
            role,
            bytes,
        )
    }
}

enum Usage {
    Position,
    Normal,
    Tangent,
    Uv,
    Color,
    Joints,
    Weights,
    Index,
}
impl MeshPrimitive {
    fn attributes(&self) -> Vec<(&TypedStream, ElementFormat)> {
        let mut result = vec![(&self.positions, ElementFormat::F32x3)];
        if let Some(v) = &self.normals {
            result.push((v, ElementFormat::F32x3));
        }
        if let Some(v) = &self.tangents {
            result.push((v, ElementFormat::F32x4));
        }
        for v in &self.texcoords {
            result.push((v, ElementFormat::F32x2));
        }
        if let Some(v) = &self.colors {
            result.push((v, ElementFormat::F32x4));
        }
        if let Some(v) = &self.joints {
            result.push((v, ElementFormat::U16x4));
        }
        if let Some(v) = &self.weights {
            result.push((v, ElementFormat::F32x4));
        }
        result
    }
    fn streams(&self) -> Vec<&TypedStream> {
        let mut result: Vec<_> = self.attributes().into_iter().map(|(v, _)| v).collect();
        result.push(&self.indices);
        result
    }
    fn stream_uses(&self) -> Vec<(&TypedStream, Usage)> {
        let mut result = vec![
            (&self.positions, Usage::Position),
            (&self.indices, Usage::Index),
        ];
        if let Some(v) = &self.normals {
            result.push((v, Usage::Normal));
        }
        if let Some(v) = &self.tangents {
            result.push((v, Usage::Tangent));
        }
        for v in &self.texcoords {
            result.push((v, Usage::Uv));
        }
        if let Some(v) = &self.colors {
            result.push((v, Usage::Color));
        }
        if let Some(v) = &self.joints {
            result.push((v, Usage::Joints));
        }
        if let Some(v) = &self.weights {
            result.push((v, Usage::Weights));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_model(thumbnail_view: ModelThumbnailView) -> ModelAsset {
        ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: Vec::new(),
            nodes: vec![ModelNode {
                id: LocalId::new("root").unwrap(),
                name: "Root".into(),
                parent: None,
                transform: Transform::default(),
                mesh: None,
            }],
            meshes: Vec::new(),
            material_slots: Vec::new(),
            lighting: None,
            skinning: None,
            thumbnail_view,
        }
    }

    #[test]
    fn model_thumbnail_view_serde_preserves_backward_compatibility() {
        let default_model = sample_model(ModelThumbnailView::Front);
        let default_json = serde_json::to_string(&default_model).unwrap();
        assert!(
            !default_json.contains("thumbnail_view"),
            "default Front view should be omitted from serialized JSON: {default_json}"
        );

        let decoded_legacy: ModelAsset = serde_json::from_str(&default_json).unwrap();
        assert_eq!(decoded_legacy.thumbnail_view, ModelThumbnailView::Front);

        for (expected_index, view) in ModelThumbnailView::ALL.into_iter().enumerate() {
            assert_eq!(view.index(), expected_index);
            assert_eq!(ModelThumbnailView::from_index(expected_index), Some(view));
            let model = sample_model(view);
            let encoded = serde_json::to_string(&model).unwrap();
            let decoded: ModelAsset = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded.thumbnail_view, view);
        }
        assert_eq!(ModelThumbnailView::from_index(ModelThumbnailView::ALL.len()), None);

        let three_quarter = serde_json::to_string(&sample_model(ModelThumbnailView::ThreeQuarter)).unwrap();
        assert!(three_quarter.contains("\"thumbnail_view\":\"three_quarter\""));
    }
}
