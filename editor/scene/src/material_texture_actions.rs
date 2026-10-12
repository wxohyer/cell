//! Texture-binding parser, identities and authorized saved-descriptor requirements.
//! No storage/UI/GPU access; Project supplies source images and allocation identity.
use super::*;
use cell_3d::asset::{
    AssetRef, ColorSpace, FilterMode, LocalId, MaterialAsset, Sampler, TextureBinding,
    TextureChannels, TextureTransform, TextureUsage, WrapMode,
};
use cell_project::{
    ProjectDomainActionContext, ProjectDomainAssetReference, ProjectDomainDescriptors,
    ProjectDomainRelationCheck,
};
use db::{AssetKind, AssetRevisionId};
use std::collections::BTreeMap;

pub(super) const ADD: &str = "material.texture_binding_add";
pub(super) const SET: &str = "material.texture_binding_set";
pub(super) const REMOVE: &str = "material.texture_binding_remove";
pub(super) const ARGUMENT: &str = "material.binding";

#[derive(Clone)]
pub(super) struct BindingFields {
    pub(super) texture: AssetRef,
    pub(super) usage: TextureUsage,
    pub(super) color_space: ColorSpace,
    pub(super) channels: TextureChannels,
    pub(super) uv_set: u8,
    pub(super) transform: TextureTransform,
    pub(super) sampler: Sampler,
}
impl BindingFields {
    fn with_id(self, id: LocalId) -> TextureBinding {
        TextureBinding {
            id,
            texture: self.texture,
            usage: self.usage,
            color_space: self.color_space,
            channels: self.channels,
            uv_set: self.uv_set,
            transform: self.transform,
            sampler: self.sampler,
        }
    }
}
pub(super) enum Edit {
    Add(BindingFields),
    Set {
        index: usize,
        binding: TextureBinding,
    },
    Remove {
        index: usize,
    },
}
impl Edit {
    pub(super) fn references(&self, material: &MaterialAsset) -> Vec<AssetRef> {
        let removed = match self {
            Self::Set { index, .. } | Self::Remove { index } => Some(*index),
            _ => None,
        };
        let mut references = material
            .textures
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != removed)
            .map(|(_, binding)| binding.texture)
            .collect::<Vec<_>>();
        match self {
            Self::Add(v) => references.push(v.texture),
            Self::Set { binding, .. } => references.push(binding.texture),
            Self::Remove { .. } => {}
        }
        references
    }
    pub(super) fn apply(
        self,
        material: &mut MaterialAsset,
        asset: AssetId,
        context: Option<&ProjectDomainActionContext<'_>>,
    ) -> Result<bool, ProjectCommandError> {
        match self {
            Self::Add(fields) => {
                let context = context.ok_or_else(|| {
                    invalid("texture add requires Project-owned allocation context")
                })?;
                let nonce = context.allocated_identity().ok_or_else(|| {
                    invalid("texture add requires Project-owned allocation identity")
                })?;
                let id = LocalId::new(format!(
                    "mt1-{}-{}-{:016x}-{}",
                    context.project().into_raw().as_uuid().simple(),
                    asset.into_raw().as_uuid().simple(),
                    context.commit_revision().value(),
                    nonce.as_uuid().simple()
                ))
                .map_err(super::super::asset_error)?;
                material.textures.push(fields.with_id(id));
                Ok(true)
            }
            Self::Set { index, binding } => {
                let changed = material.textures[index] != binding;
                if changed {
                    material.textures[index] = binding;
                }
                Ok(changed)
            }
            Self::Remove { index } => {
                material.textures.remove(index);
                Ok(true)
            }
        }
    }
}
pub(super) fn object<'a>(
    value: &'a SemanticValue,
    keys: &[&str],
) -> Result<&'a BTreeMap<SemanticName, SemanticValue>, ProjectCommandError> {
    let SemanticValue::Object(value) = value else {
        return Err(invalid("material binding requires an object"));
    };
    if value.len() != keys.len() || keys.iter().any(|key| !value.contains_key(&name(key))) {
        return Err(invalid(
            "material binding object has missing or unknown fields",
        ));
    }
    Ok(value)
}
pub(super) fn text(value: &SemanticValue, maximum: usize) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value)
            if !value.is_empty()
                && value.len() <= maximum
                && !value.chars().any(char::is_control) =>
        {
            Ok(value)
        }
        _ => Err(invalid("material binding requires bounded text")),
    }
}
fn enumeration<T: serde::de::DeserializeOwned>(
    value: &SemanticValue,
) -> Result<T, ProjectCommandError> {
    serde_json::from_value(serde_json::Value::String(text(value, 64)?.into()))
        .map_err(|_| invalid("unknown material binding enum"))
}
pub(super) fn fields(
    value: &SemanticValue,
    with_id: bool,
) -> Result<(Option<LocalId>, BindingFields), ProjectCommandError> {
    const KEYS: &[&str] = &[
        "texture",
        "usage",
        "color_space",
        "channels",
        "uv_set",
        "transform",
        "sampler",
    ];
    const SET_KEYS: &[&str] = &[
        "id",
        "texture",
        "usage",
        "color_space",
        "channels",
        "uv_set",
        "transform",
        "sampler",
    ];
    let fields = object(value, if with_id { SET_KEYS } else { KEYS })?;
    let id = if with_id {
        Some(LocalId::new(text(&fields[&name("id")], 128)?).map_err(super::super::asset_error)?)
    } else {
        None
    };
    let reference = object(&fields[&name("texture")], &["asset", "revision"])?;
    let raw_asset = text(&reference[&name("asset")], 128)?;
    let asset: AssetId = raw_asset
        .parse()
        .map_err(|_| invalid("texture requires a typed AssetId"))?;
    if asset.to_string() != raw_asset {
        return Err(invalid("texture AssetId must use canonical typed encoding"));
    }
    let revision = match &reference[&name("revision")] {
        SemanticValue::Null => None,
        value => {
            let raw = text(value, 128)?;
            let revision: AssetRevisionId = raw
                .parse()
                .map_err(|_| invalid("texture pin requires a typed AssetRevisionId"))?;
            if revision.to_string() != raw {
                return Err(invalid(
                    "texture revision must use canonical typed encoding",
                ));
            }
            Some(revision)
        }
    };
    let usage: TextureUsage = enumeration(&fields[&name("usage")])?;
    let color_space: ColorSpace = enumeration(&fields[&name("color_space")])?;
    let channels: TextureChannels = enumeration(&fields[&name("channels")])?;
    let expected = match usage {
        TextureUsage::BaseColor => (ColorSpace::Srgb, TextureChannels::Rgba),
        TextureUsage::MetallicRoughness => (
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        TextureUsage::Normal => (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY),
        TextureUsage::Occlusion => (ColorSpace::Linear, TextureChannels::Red),
        TextureUsage::SpecularWeight => (ColorSpace::Linear, TextureChannels::Alpha),
        TextureUsage::SpecularColor | TextureUsage::Emissive => {
            (ColorSpace::Srgb, TextureChannels::Rgb)
        }
        TextureUsage::MatCap => {
            return Err(invalid("PBR texture action accepts only seven PBR usages"));
        }
    };
    if (color_space, channels) != expected {
        return Err(invalid("texture usage/color_space/channels mismatch"));
    }
    let uv = number(&fields[&name("uv_set")])?;
    if !(0. ..=3.).contains(&uv) || uv.fract() != 0. {
        return Err(invalid("texture uv_set must be an integer from 0 to 3"));
    }
    let transform = object(
        &fields[&name("transform")],
        &["offset", "scale", "rotation"],
    )?;
    let transform = TextureTransform {
        offset: vector(&transform[&name("offset")])?,
        scale: vector(&transform[&name("scale")])?,
        rotation: number(&transform[&name("rotation")])?,
    };
    let sampler = object(
        &fields[&name("sampler")],
        &["wrap_u", "wrap_v", "min", "mag", "mip"],
    )?;
    let mip = match &sampler[&name("mip")] {
        SemanticValue::Null => None,
        v => Some(enumeration::<FilterMode>(v)?),
    };
    let sampler = Sampler {
        wrap_u: enumeration::<WrapMode>(&sampler[&name("wrap_u")])?,
        wrap_v: enumeration::<WrapMode>(&sampler[&name("wrap_v")])?,
        min: enumeration(&sampler[&name("min")])?,
        mag: enumeration(&sampler[&name("mag")])?,
        mip,
    };
    Ok((
        id,
        BindingFields {
            texture: AssetRef { asset, revision },
            usage,
            color_space,
            channels,
            uv_set: uv as u8,
            transform,
            sampler,
        },
    ))
}
pub(super) fn binding_ref(asset: AssetId, id: &LocalId) -> SemanticRef {
    let segment = id
        .as_str()
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    SemanticRef::document_path(
        name("material.texture_binding"),
        asset.into_raw(),
        SemanticPath::new(format!("resource3d/textures/{segment}")).expect("bounded LocalId path"),
    )
}
fn target_index(
    asset: AssetId,
    material: &MaterialAsset,
    target: &SemanticRef,
) -> Result<usize, ProjectCommandError> {
    let valid = target.kind == name("material.texture_binding")
        && matches!(&target.identity, SemanticIdentity::DocumentPath {document,path} if *document==asset.into_raw() && path.as_str().starts_with("resource3d/textures/"));
    if !valid {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "texture target identity does not match its owning Material",
        ));
    }
    material
        .textures
        .iter()
        .position(|binding| binding_ref(asset, &binding.id) == *target)
        .ok_or_else(|| {
            error(
                ProjectErrorCode::TargetNotFound,
                "Material texture binding target does not exist",
            )
        })
}
pub(super) fn parse(
    asset: AssetId,
    material: &MaterialAsset,
    request: &SemanticActionRequest,
) -> Result<Edit, ProjectCommandError> {
    request_budget(request)?;
    cell_project::validate_domain_request(&schema(), request)?;
    match request.operation.as_str() {
        ADD => {
            if request.target != root_ref(asset) {
                return Err(error(
                    ProjectErrorCode::InvalidTarget,
                    "texture add requires the complete Material root target",
                ));
            }
            let (_, fields) = fields(&request.arguments[&name(ARGUMENT)], false)?;
            if material
                .textures
                .iter()
                .any(|binding| binding.usage == fields.usage)
            {
                return Err(invalid("Material already has this texture usage"));
            }
            if material.textures.len() >= 7 {
                return Err(error(
                    ProjectErrorCode::BudgetExceeded,
                    "PBR material supports at most seven texture usages",
                ));
            }
            Ok(Edit::Add(fields))
        }
        SET => {
            let index = target_index(asset, material, &request.target)?;
            let (id, fields) = fields(&request.arguments[&name(ARGUMENT)], true)?;
            let id = id.expect("set parser requires id");
            if id != material.textures[index].id || fields.usage != material.textures[index].usage {
                return Err(invalid("texture set must preserve LocalId and usage"));
            }
            Ok(Edit::Set {
                index,
                binding: fields.with_id(id),
            })
        }
        REMOVE => Ok(Edit::Remove {
            index: target_index(asset, material, &request.target)?,
        }),
        _ => Err(error(
            ProjectErrorCode::Unsupported,
            "unknown texture binding operation",
        )),
    }
}
pub(super) fn requirements(
    references: impl IntoIterator<Item = AssetRef>,
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let mut missing = Vec::new();
    // Keep exact/current identities per binding. A matching descriptor may be
    // reused across usages, but requesting one pin never replaces another pin.
    for reference in references {
        if let Some(descriptor) = descriptors.get(reference.asset, reference.revision) {
            if descriptor.asset != reference.asset
                || reference
                    .revision
                    .is_some_and(|pin| pin != descriptor.revision)
                || descriptor.kind != AssetKind::Texture
            {
                return Err(error(
                    ProjectErrorCode::InvalidTarget,
                    "texture source identity/kind differs from the binding",
                ));
            }
            if !matches!(
                AssetDocument::decode(&descriptor.bytes)
                    .map_err(super::super::asset_error)?
                    .data,
                AssetData::Texture(_)
            ) {
                return Err(error(
                    ProjectErrorCode::InvalidTarget,
                    "texture binding source must contain a Texture descriptor",
                ));
            }
        } else {
            missing.push(ProjectDomainAssetReference {
                asset: reference.asset,
                expected_kind: Some(AssetKind::Texture),
                pinned_revision: reference.revision,
            });
        }
    }
    Ok(if missing.is_empty() {
        ProjectDomainRelationCheck::Complete
    } else {
        ProjectDomainRelationCheck::Require(missing)
    })
}
pub(super) fn append_snapshot(
    asset: AssetId,
    material: &MaterialAsset,
    pbr: bool,
    out: &mut SemanticSnapshot,
) -> Result<(), ProjectCommandError> {
    let root = root_ref(asset);
    out.nodes
        .iter_mut()
        .find(|node| node.reference == root)
        .expect("material root")
        .properties
        .insert(
            name("texture_order"),
            SemanticProperty {
                value: SemanticValue::List(
                    material
                        .textures
                        .iter()
                        .map(|binding| SemanticValue::Text(binding.id.as_str().into()))
                        .collect(),
                ),
                mutable: false,
                sensitive: false,
            },
        );
    for binding in &material.textures {
        let reference = binding_ref(asset, &binding.id);
        let mut properties = BTreeMap::new();
        let serde_json::Value::Object(values) =
            serde_json::to_value(binding).map_err(|e| invalid(e.to_string()))?
        else {
            unreachable!()
        };
        for (key, value) in values {
            properties.insert(
                name(&key),
                SemanticProperty {
                    value: semantic_json(value)?,
                    mutable: pbr
                        && !matches!(key.as_str(), "id" | "usage" | "color_space" | "channels"),
                    sensitive: false,
                },
            );
        }
        let mut relations = vec![
            SemanticRelation {
                kind: name("semantic.contained_by"),
                source: reference.clone(),
                target: root.clone(),
                label: None,
            },
            SemanticRelation {
                kind: name("material.texture_asset"),
                source: reference.clone(),
                target: SemanticRef::persistent(
                    name("resource.asset"),
                    binding.texture.asset.into_raw(),
                ),
                label: None,
            },
        ];
        if let Some(pin) = binding.texture.revision {
            relations.push(SemanticRelation {
                kind: name("material.texture_revision"),
                source: reference.clone(),
                target: SemanticRef::persistent(name("resource.asset_revision"), pin.into_raw()),
                label: None,
            });
        }
        out.nodes.push(SemanticNode {
            reference,
            kind: name("material.texture_binding"),
            label: binding.id.as_str().into(),
            description: None,
            state: SemanticState {
                enabled: true,
                read_only: !pbr,
                ..Default::default()
            },
            properties,
            relations,
            affordances: if pbr {
                schema()
                    .operations
                    .into_iter()
                    .filter(|op| op.target_kinds.contains(&name("material.texture_binding")))
                    .map(|op| op.action)
                    .collect()
            } else {
                vec![]
            },
            origin: None,
        });
    }
    Ok(())
}
impl super::super::ThreeDResourceAdapter {
    pub fn material_texture_binding_ref(asset: AssetId, id: &LocalId) -> SemanticRef {
        binding_ref(asset, id)
    }
    /// Serialize complete set fields through the shared typed author model.
    pub fn material_texture_binding_set_value(
        binding: &TextureBinding,
    ) -> Result<SemanticValue, ProjectCommandError> {
        semantic_json(serde_json::to_value(binding).map_err(|e| invalid(e.to_string()))?)
    }
    /// Copy only nonidentity fields. Add never accepts the template's LocalId;
    /// Project supplies a fresh identity in the prepared/applied semantic diff.
    pub fn material_texture_binding_add_value(
        binding: &TextureBinding,
    ) -> Result<SemanticValue, ProjectCommandError> {
        let mut value = serde_json::to_value(binding).map_err(|e| invalid(e.to_string()))?;
        value
            .as_object_mut()
            .expect("TextureBinding object")
            .remove("id");
        semantic_json(value)
    }
}
