//! Complete, bounded command candidates. These types are not a persistent format
//! or author authority; Project validates them against its current author image.
use super::*;
use cell_3d::asset::{
    AlphaMode, AssetRef, ColorSpace, LocalId, MaterialAsset, PbrTransmission,
    PbrTransmissionProfile, Sampler, TextureBinding, TextureChannels, TextureTransform,
    TextureUsage,
};
use std::collections::BTreeMap;

pub(super) const OPERATION: &str = "material.definition_set";
pub(super) const ARGUMENT: &str = "material.definition";

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialTextureBindingEdit {
    /// Some must name a retained binding in the exact author baseline. None
    /// requests a fresh Project identity; callers cannot nominate a new LocalId.
    pub existing_id: Option<LocalId>,
    pub texture: AssetRef,
    pub usage: TextureUsage,
    pub color_space: ColorSpace,
    pub channels: TextureChannels,
    pub uv_set: u8,
    pub transform: TextureTransform,
    pub sampler: Sampler,
}
impl From<&TextureBinding> for MaterialTextureBindingEdit {
    fn from(binding: &TextureBinding) -> Self {
        Self {
            existing_id: Some(binding.id.clone()),
            texture: binding.texture,
            usage: binding.usage,
            color_space: binding.color_space,
            channels: binding.channels,
            uv_set: binding.uv_set,
            transform: binding.transform,
            sampler: binding.sampler,
        }
    }
}
impl MaterialTextureBindingEdit {
    fn binding(&self, id: LocalId) -> TextureBinding {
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

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialDefinitionEdit {
    pub base: PbrBaseParameters,
    pub extensions: PbrExtensions,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    /// Retained bindings in their original relative order, followed by new ones.
    /// Omitted baseline bindings are removed. At most 14 unique PBR usages.
    pub textures: Vec<MaterialTextureBindingEdit>,
}
impl MaterialDefinitionEdit {
    pub fn from_material(material: &MaterialAsset) -> Result<Self, ProjectCommandError> {
        let MaterialModel::Pbr { extensions, .. } = material.model else {
            return Err(invalid("complete material editing requires PBR"));
        };
        Ok(Self {
            base: material.model.base_parameters().expect("PBR model checked"),
            extensions,
            alpha: material.alpha.clone(),
            double_sided: material.double_sided,
            textures: material
                .textures
                .iter()
                .map(MaterialTextureBindingEdit::from)
                .collect(),
        })
    }

    /// Build the same formal action used by GUI, Agent and headless callers.
    /// The author revision and request identity must come from the caller's
    /// frozen baseline. Project preparation supplies authorization and sources.
    pub fn semantic_request(
        &self,
        asset: AssetId,
        author_revision: u64,
        request_id: SemanticRequestId,
    ) -> Result<SemanticActionRequest, ProjectCommandError> {
        if self.textures.len() > TextureUsage::MAX_PBR_BINDINGS {
            return Err(budget_error());
        }
        self.base.validate().map_err(super::super::asset_error)?;
        self.extensions
            .validate()
            .map_err(super::super::asset_error)?;
        let base = &self.base;
        let vector =
            |v: &[f64]| SemanticValue::List(v.iter().copied().map(SemanticValue::Number).collect());
        let base_value = SemanticValue::Object(BTreeMap::from([
            (name("base_color"), vector(&base.base_color)),
            (name("metallic"), SemanticValue::Number(base.metallic)),
            (name("roughness"), SemanticValue::Number(base.roughness)),
            (name("emissive"), vector(&base.emissive)),
            (
                name("normal_scale"),
                SemanticValue::Number(base.normal_scale),
            ),
            (
                name("occlusion_strength"),
                SemanticValue::Number(base.occlusion_strength),
            ),
        ]));
        let alpha = match self.alpha {
            AlphaMode::Opaque => ("opaque", SemanticValue::Null),
            AlphaMode::Blend => ("blend", SemanticValue::Null),
            AlphaMode::Mask { cutoff } => ("mask", SemanticValue::Number(cutoff)),
        };
        let mut bindings = Vec::with_capacity(self.textures.len());
        for binding in &self.textures {
            // Reuse the existing typed binding projection. The placeholder never
            // enters Project IO or an author candidate; replace id with null.
            let temporary =
                binding.binding(LocalId::new("command-placeholder").expect("constant id"));
            let SemanticValue::Object(mut value) =
                super::super::ThreeDResourceAdapter::material_texture_binding_set_value(
                    &temporary,
                )?
            else {
                unreachable!()
            };
            value.insert(
                name("id"),
                binding
                    .existing_id
                    .as_ref()
                    .map(|id| SemanticValue::Text(id.as_str().into()))
                    .unwrap_or(SemanticValue::Null),
            );
            bindings.push(SemanticValue::Object(value));
        }
        let result = SemanticActionRequest {
            request_id,
            target: root_ref(asset),
            operation: name(OPERATION),
            expected_revision: Some(author_revision),
            dry_run: false,
            arguments: BTreeMap::from([(
                name(ARGUMENT),
                SemanticValue::Object(BTreeMap::from([
                    (name("base"), base_value),
                    (name("extensions"), extension_value(&self.extensions)),
                    (
                        name("alpha"),
                        SemanticValue::Object(BTreeMap::from([
                            (name("mode"), SemanticValue::Text(alpha.0.into())),
                            (name("cutoff"), alpha.1),
                        ])),
                    ),
                    (name("double_sided"), SemanticValue::Bool(self.double_sided)),
                    (name("textures"), SemanticValue::List(bindings)),
                ])),
            )]),
        };
        request_budget(&result)?;
        Ok(result)
    }

    /// Pure typed validation shared by Commands and disposable Draft previews.
    /// No serialization, Project reads, persistent identity allocation or body mutation.
    pub fn validate_against_material(
        &self,
        baseline: &MaterialAsset,
    ) -> Result<(), ProjectCommandError> {
        if self.textures.len() > TextureUsage::MAX_PBR_BINDINGS {
            return Err(budget_error());
        }
        if !matches!(baseline.model, MaterialModel::Pbr { .. }) {
            return Err(invalid("complete material editing requires PBR"));
        }
        let (mut last_index, mut saw_new) = (None, false);
        let mut candidate = baseline.clone();
        candidate
            .model
            .apply_base_parameters(self.base)
            .map_err(super::super::asset_error)?;
        let MaterialModel::Pbr { extensions, .. } = &mut candidate.model else {
            unreachable!()
        };
        *extensions = self.extensions;
        candidate.alpha = self.alpha.clone();
        candidate.double_sided = self.double_sided;
        candidate.textures.clear();
        for (ordinal, binding) in self.textures.iter().enumerate() {
            let id = if let Some(id) = &binding.existing_id {
                let index = baseline
                    .textures
                    .iter()
                    .position(|old| &old.id == id)
                    .ok_or_else(|| {
                        invalid("retained texture identity is absent from author baseline")
                    })?;
                if saw_new
                    || last_index.is_some_and(|previous| index <= previous)
                    || baseline.textures[index].usage != binding.usage
                {
                    return Err(invalid(
                        "retained bindings must preserve usage and relative order; new bindings append",
                    ));
                }
                last_index = Some(index);
                id.clone()
            } else {
                saw_new = true;
                // Validation-only slots never leave this function or enter a Command.
                (0..=TextureUsage::MAX_PBR_BINDINGS)
                    .map(|suffix| {
                        LocalId::new(format!("validation-{ordinal}-{suffix}"))
                            .expect("bounded constant identity")
                    })
                    .find(|id| {
                        !self
                            .textures
                            .iter()
                            .any(|item| item.existing_id.as_ref() == Some(id))
                    })
                    .expect("14 bindings cannot occupy 15 candidates")
            };
            candidate.textures.push(binding.binding(id));
        }
        candidate.validate().map_err(super::super::asset_error)
    }

    pub(super) fn apply(
        self,
        material: &mut MaterialAsset,
        asset: AssetId,
        context: Option<&cell_project::ProjectDomainActionContext<'_>>,
    ) -> Result<bool, ProjectCommandError> {
        let mut candidate = material.clone();
        candidate
            .model
            .apply_base_parameters(self.base)
            .map_err(super::super::asset_error)?;
        let MaterialModel::Pbr { extensions, .. } = &mut candidate.model else {
            unreachable!()
        };
        *extensions = self.extensions;
        candidate.alpha = self.alpha;
        candidate.double_sided = self.double_sided;
        candidate.textures.clear();
        for binding in self.textures {
            let id = if let Some(id) = &binding.existing_id {
                id.clone()
            } else {
                let context = context.ok_or_else(|| {
                    invalid("material definition requires Project allocation context")
                })?;
                let nonce = context.allocated_identity().ok_or_else(|| {
                    invalid("material definition requires Project allocation identity")
                })?;
                LocalId::new(format!(
                    "md1-{}-{}-{:016x}-{}-{}",
                    context.project().into_raw().as_uuid().simple(),
                    asset.into_raw().as_uuid().simple(),
                    context.commit_revision().value(),
                    nonce.as_uuid().simple(),
                    usage_index(binding.usage)
                ))
                .map_err(super::super::asset_error)?
            };
            candidate.textures.push(binding.binding(id));
        }
        candidate.validate().map_err(super::super::asset_error)?;
        let changed = candidate != *material;
        *material = candidate;
        Ok(changed)
    }
}
fn usage_index(usage: TextureUsage) -> u8 {
    match usage {
        TextureUsage::BaseColor => 0,
        TextureUsage::MetallicRoughness => 1,
        TextureUsage::Normal => 2,
        TextureUsage::Occlusion => 3,
        TextureUsage::Emissive => 4,
        TextureUsage::SpecularWeight => 5,
        TextureUsage::SpecularColor => 6,
        TextureUsage::MatCap => 7,
        TextureUsage::Transmission => 8,
        TextureUsage::Clearcoat => 9,
        TextureUsage::ClearcoatRoughness => 10,
        TextureUsage::ClearcoatNormal => 11,
        TextureUsage::SheenColor => 12,
        TextureUsage::SheenRoughness => 13,
        TextureUsage::Anisotropy => 14,
    }
}

pub(super) fn parse(
    material: &MaterialAsset,
    request: &SemanticActionRequest,
) -> Result<MaterialDefinitionEdit, ProjectCommandError> {
    cell_project::validate_domain_request(&schema(), request)?;
    let values = textures::object(
        &request.arguments[&name(ARGUMENT)],
        &["base", "extensions", "alpha", "double_sided", "textures"],
    )?;
    let base = textures::object(
        &values[&name("base")],
        &[
            "base_color",
            "metallic",
            "roughness",
            "emissive",
            "normal_scale",
            "occlusion_strength",
        ],
    )?;
    let base = PbrBaseParameters {
        base_color: vector(&base[&name("base_color")])?,
        metallic: number(&base[&name("metallic")])?,
        roughness: number(&base[&name("roughness")])?,
        emissive: vector(&base[&name("emissive")])?,
        normal_scale: number(&base[&name("normal_scale")])?,
        occlusion_strength: number(&base[&name("occlusion_strength")])?,
    };
    base.validate().map_err(super::super::asset_error)?;
    let ext = textures::object(
        &values[&name("extensions")],
        &[
            "ior",
            "specular_weight",
            "specular_color",
            "transmission",
            "clearcoat",
            "volume",
            "anisotropy",
            "sheen",
            "subsurface",
        ],
    )?;
    let extensions = PbrExtensions {
        anisotropy: anisotropy_fields(&ext[&name("anisotropy")])?,
        ior: number(&ext[&name("ior")])?,
        specular_weight: number(&ext[&name("specular_weight")])?,
        specular_color: vector(&ext[&name("specular_color")])?,
        transmission: {
            let value = textures::object(&ext[&name("transmission")], &["profile", "factor"])?;
            let profile = match textures::text(&value[&name("profile")], 32)? {
                "thin_sheet" => PbrTransmissionProfile::ThinSheet,
                "solid" => PbrTransmissionProfile::Solid,
                _ => return Err(invalid("unknown material transmission profile")),
            };
            PbrTransmission {
                profile,
                factor: number(&value[&name("factor")])?,
            }
        },
        clearcoat: {
            let value = textures::object(
                &ext[&name("clearcoat")],
                &["weight", "roughness", "ior", "tint"],
            )?;
            cell_3d::asset::PbrClearcoat {
                weight: number(&value[&name("weight")])?,
                roughness: number(&value[&name("roughness")])?,
                ior: number(&value[&name("ior")])?,
                tint: vector(&value[&name("tint")])?,
            }
        },
        sheen: {
            let value = textures::object(&ext[&name("sheen")], &["weight", "roughness", "tint"])?;
            cell_3d::asset::PbrSheen {
                weight: number(&value[&name("weight")])?,
                roughness: number(&value[&name("roughness")])?,
                tint: vector(&value[&name("tint")])?,
            }
        },
        subsurface: {
            let value = textures::object(
                &ext[&name("subsurface")],
                &["weight", "radius", "scale", "anisotropy"],
            )?;
            cell_3d::asset::PbrSubsurface {
                weight: number(&value[&name("weight")])?,
                radius: vector(&value[&name("radius")])?,
                scale: number(&value[&name("scale")])?,
                anisotropy: number(&value[&name("anisotropy")])?,
            }
        },
        volume: {
            let value = textures::object(
                &ext[&name("volume")],
                &["attenuation_color", "attenuation_distance"],
            )?;
            cell_3d::asset::PbrVolume {
                attenuation_color: vector(&value[&name("attenuation_color")])?,
                attenuation_distance: number(&value[&name("attenuation_distance")])?,
            }
        },
    };
    extensions.validate().map_err(super::super::asset_error)?;
    let alpha = textures::object(&values[&name("alpha")], &["mode", "cutoff"])?;
    let alpha = match (
        textures::text(&alpha[&name("mode")], 16)?,
        &alpha[&name("cutoff")],
    ) {
        ("opaque", SemanticValue::Null) => AlphaMode::Opaque,
        ("blend", SemanticValue::Null) => AlphaMode::Blend,
        ("mask", cutoff) => {
            let cutoff = number(cutoff)?;
            if !(0.0..=1.0).contains(&cutoff) {
                return Err(invalid("alpha cutoff must be from 0 to 1"));
            }
            AlphaMode::Mask { cutoff }
        }
        _ => {
            return Err(invalid(
                "alpha requires opaque/blend with null cutoff or mask with finite cutoff",
            ));
        }
    };
    let SemanticValue::Bool(double_sided) = values[&name("double_sided")] else {
        return Err(invalid("double_sided requires bool"));
    };
    let SemanticValue::List(bindings) = &values[&name("textures")] else {
        return Err(invalid("textures requires a complete list"));
    };
    if bindings.len() > TextureUsage::MAX_PBR_BINDINGS {
        return Err(budget_error());
    }
    let mut result = Vec::with_capacity(bindings.len());
    for value in bindings {
        let fields = textures::object(
            value,
            &[
                "id",
                "texture",
                "usage",
                "color_space",
                "channels",
                "uv_set",
                "transform",
                "sampler",
            ],
        )?;
        let existing_id = match &fields[&name("id")] {
            SemanticValue::Null => None,
            value => {
                Some(LocalId::new(textures::text(value, 128)?).map_err(super::super::asset_error)?)
            }
        };
        let mut nonidentity = fields.clone();
        nonidentity.remove(&name("id"));
        let (_, fields) = textures::fields(&SemanticValue::Object(nonidentity), false)?;
        result.push(MaterialTextureBindingEdit {
            existing_id,
            texture: fields.texture,
            usage: fields.usage,
            color_space: fields.color_space,
            channels: fields.channels,
            uv_set: fields.uv_set,
            transform: fields.transform,
            sampler: fields.sampler,
        });
    }
    let result = MaterialDefinitionEdit {
        base,
        extensions,
        alpha,
        double_sided,
        textures: result,
    };
    result.validate_against_material(material)?;
    Ok(result)
}
