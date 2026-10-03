//! Stable, typed Scene material edits. Persistent writes remain Project operations.
use std::collections::BTreeMap;

use cell_3d::{
    asset::{AssetRef, LocalId},
    document::{
        MeshMaterialBinding, PrefabMaterialBinding, SceneComponentId, SceneComponentKind,
        SceneDocument, SceneEntityId,
    },
};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use db::AssetId;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SceneMaterialTarget {
    Generated {
        entity: SceneEntityId,
        component: SceneComponentId,
    },
    Renderer {
        entity: SceneEntityId,
        component: SceneComponentId,
        model: AssetId,
        slot: LocalId,
    },
    Prefab {
        entity: SceneEntityId,
        component: SceneComponentId,
        prefab: AssetId,
        definition_entity: SceneEntityId,
        definition_component: SceneComponentId,
        model: AssetId,
        slot: LocalId,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneMaterialValue {
    Inherit,
    Material(AssetRef),
    None,
}
impl SceneMaterialValue {
    pub(crate) fn from_override(value: Option<Option<AssetRef>>) -> Self {
        match value {
            None => Self::Inherit,
            Some(None) => Self::None,
            Some(Some(value)) => Self::Material(value),
        }
    }
    fn override_value(self) -> Option<Option<AssetRef>> {
        match self {
            Self::Inherit => None,
            Self::None => Some(None),
            Self::Material(value) => Some(Some(value)),
        }
    }
}
impl SceneMaterialTarget {
    pub fn entity(&self) -> SceneEntityId {
        match self {
            Self::Generated { entity, .. }
            | Self::Renderer { entity, .. }
            | Self::Prefab { entity, .. } => *entity,
        }
    }
    pub fn component(&self) -> SceneComponentId {
        match self {
            Self::Generated { component, .. }
            | Self::Renderer { component, .. }
            | Self::Prefab { component, .. } => *component,
        }
    }
    /// Opaque transient UI identity, not a persisted schema or a display label.
    pub fn selection_key(&self) -> String {
        format!("{self:?}")
    }
    pub(crate) fn arguments(
        &self,
        value: SceneMaterialValue,
    ) -> BTreeMap<SemanticName, SemanticValue> {
        if matches!(self, Self::Generated { .. }) {
            let mut args = BTreeMap::from([
                (name("scene.slot"), SemanticValue::Text("surface".into())),
                (
                    name("scene.binding_mode"),
                    SemanticValue::Text(
                        match value {
                            SceneMaterialValue::Material(_) => "material",
                            SceneMaterialValue::None => "none",
                            SceneMaterialValue::Inherit => "inherit",
                        }
                        .into(),
                    ),
                ),
            ]);
            if let SceneMaterialValue::Material(material) = value {
                args.insert(
                    name("scene.material"),
                    SemanticValue::Text(material.asset.to_string()),
                );
                if let Some(rev) = material.revision {
                    args.insert(
                        name("scene.material_revision"),
                        SemanticValue::Text(rev.to_string()),
                    );
                }
            }
            return args;
        }
        let (model, slot) = match self {
            Self::Renderer { model, slot, .. } | Self::Prefab { model, slot, .. } => (model, slot),
            Self::Generated { .. } => unreachable!(),
        };
        let mut args = BTreeMap::from([
            (name("scene.model"), SemanticValue::Text(model.to_string())),
            (
                name("scene.slot"),
                SemanticValue::Text(slot.as_str().to_owned()),
            ),
            (
                name("scene.binding_mode"),
                SemanticValue::Text(
                    match value {
                        SceneMaterialValue::Inherit => "inherit",
                        SceneMaterialValue::None => "none",
                        SceneMaterialValue::Material(_) => "material",
                    }
                    .into(),
                ),
            ),
        ]);
        if let Self::Prefab {
            prefab,
            definition_entity,
            definition_component,
            ..
        } = self
        {
            for (key, value) in [
                ("scene.prefab", prefab.to_string()),
                ("scene.definition_entity", definition_entity.to_string()),
                (
                    "scene.definition_component",
                    definition_component.to_string(),
                ),
            ] {
                args.insert(name(key), SemanticValue::Text(value));
            }
        }
        if let SceneMaterialValue::Material(material) = value {
            args.insert(
                name("scene.material"),
                SemanticValue::Text(material.asset.to_string()),
            );
            if let Some(revision) = material.revision {
                args.insert(
                    name("scene.material_revision"),
                    SemanticValue::Text(revision.to_string()),
                );
            }
        }
        args
    }
}

pub(crate) fn apply(
    scene: &mut SceneDocument,
    target: &SceneMaterialTarget,
    value: SceneMaterialValue,
) -> Result<bool, ProjectCommandError> {
    if scene.schema_version < 2 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "enable Scene material bindings through explicit project migration first",
        ));
    }
    let component = scene
        .components
        .get_mut(&target.component())
        .filter(|component| component.entity == target.entity())
        .ok_or_else(|| invalid("material binding component owner does not match"))?;
    if matches!(target, SceneMaterialTarget::Generated { .. }) {
        let Some(old) = crate::parametric_editing::surface(&component.kind) else {
            return Err(invalid("target is not a generated surface"));
        };
        let material = match value {
            SceneMaterialValue::Material(value) => Some(value),
            _ => None,
        };
        if old.material == material {
            return Ok(false);
        }
        crate::parametric_editing::map_surface(&mut component.kind, |surface| {
            surface.material = material;
            Ok(())
        })?;
        return Ok(true);
    }
    match (target, &mut component.kind) {
        (
            SceneMaterialTarget::Renderer { model, slot, .. },
            SceneComponentKind::MeshRenderer {
                model: actual,
                material_bindings,
                ..
            },
        ) if model == actual => {
            let before = material_bindings
                .iter()
                .find(|b| b.model == *model && b.slot == *slot)
                .map(|b| b.material);
            if value == SceneMaterialValue::Inherit && before.is_none() {
                return Err(invalid("no material override exists at this target"));
            }
            if before == value.override_value() {
                return Ok(false);
            }
            material_bindings.retain(|b| b.model != *model || b.slot != *slot);
            if let Some(material) = value.override_value() {
                material_bindings.push(MeshMaterialBinding {
                    model: *model,
                    slot: slot.clone(),
                    material,
                });
            }
        }
        (
            SceneMaterialTarget::Prefab {
                prefab,
                definition_entity,
                definition_component,
                model,
                slot,
                ..
            },
            SceneComponentKind::PrefabInstance {
                prefab: actual,
                material_bindings,
                ..
            },
        ) if prefab == actual => {
            let matches = |b: &PrefabMaterialBinding| {
                b.prefab == *prefab
                    && b.entity == *definition_entity
                    && b.component == *definition_component
                    && b.model == *model
                    && b.slot == *slot
            };
            let before = material_bindings
                .iter()
                .find(|b| matches(b))
                .map(|b| b.material);
            if value == SceneMaterialValue::Inherit && before.is_none() {
                return Err(invalid("no material override exists at this target"));
            }
            if before == value.override_value() {
                return Ok(false);
            }
            material_bindings.retain(|b| !matches(b));
            if let Some(material) = value.override_value() {
                material_bindings.push(PrefabMaterialBinding {
                    prefab: *prefab,
                    entity: *definition_entity,
                    component: *definition_component,
                    model: *model,
                    slot: slot.clone(),
                    material,
                });
            }
        }
        _ => {
            return Err(invalid(
                "material binding target does not match its renderer or Definition",
            ));
        }
    }
    Ok(true)
}

pub(crate) fn apply_request(
    scene: &mut SceneDocument,
    component: SceneComponentId,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let owner = scene
        .components
        .get(&component)
        .ok_or_else(|| invalid("material binding component is absent"))?;
    if crate::parametric_editing::surface(&owner.kind).is_some() {
        if required(request, "scene.slot")? != "surface"
            || [
                "scene.model",
                "scene.prefab",
                "scene.definition_entity",
                "scene.definition_component",
            ]
            .iter()
            .any(|key| request.arguments.contains_key(&name(key)))
        {
            return Err(invalid(
                "generated surface target must use surface without Model or Definition identities",
            ));
        }
        let target = SceneMaterialTarget::Generated {
            entity: owner.entity,
            component,
        };
        let value = match required(request, "scene.binding_mode")? {
            "inherit" | "none" => {
                if request.arguments.contains_key(&name("scene.material"))
                    || request
                        .arguments
                        .contains_key(&name("scene.material_revision"))
                {
                    return Err(invalid("default surface cannot carry material"));
                }
                SceneMaterialValue::None
            }
            "material" => SceneMaterialValue::Material(AssetRef {
                asset: required(request, "scene.material")?
                    .parse()
                    .map_err(|_| invalid("invalid Material AssetId"))?,
                revision: request
                    .arguments
                    .get(&name("scene.material_revision"))
                    .map(|v| match v {
                        SemanticValue::Text(v) => {
                            v.parse().map_err(|_| invalid("invalid Material revision"))
                        }
                        _ => Err(invalid("Material revision must be text")),
                    })
                    .transpose()?,
            }),
            _ => return Err(invalid("invalid generated material binding mode")),
        };
        apply(scene, &target, value)?;
        return Ok(());
    }
    let model = required(request, "scene.model")?
        .parse()
        .map_err(|_| invalid("invalid Model AssetId"))?;
    let slot = LocalId::new(required(request, "scene.slot")?)
        .map_err(|_| invalid("invalid material slot LocalId"))?;
    let target = match &owner.kind {
        SceneComponentKind::MeshRenderer { .. } => {
            if [
                "scene.prefab",
                "scene.definition_entity",
                "scene.definition_component",
            ]
            .iter()
            .any(|key| request.arguments.contains_key(&name(key)))
            {
                return Err(invalid(
                    "direct Renderer cannot specify a Definition target",
                ));
            }
            SceneMaterialTarget::Renderer {
                entity: owner.entity,
                component,
                model,
                slot,
            }
        }
        SceneComponentKind::PrefabInstance { .. } => SceneMaterialTarget::Prefab {
            entity: owner.entity,
            component,
            model,
            slot,
            prefab: required(request, "scene.prefab")?
                .parse()
                .map_err(|_| invalid("invalid Prefab AssetId"))?,
            definition_entity: required(request, "scene.definition_entity")?
                .parse()
                .map_err(|_| invalid("invalid Definition entity"))?,
            definition_component: required(request, "scene.definition_component")?
                .parse()
                .map_err(|_| invalid("invalid Definition component"))?,
        },
        _ => {
            return Err(invalid(
                "material binding requires a static Renderer or Prefab instance",
            ));
        }
    };
    let value = match required(request, "scene.binding_mode")? {
        "inherit" | "none"
            if request.arguments.contains_key(&name("scene.material"))
                || request
                    .arguments
                    .contains_key(&name("scene.material_revision")) =>
        {
            return Err(invalid(
                "inherited or unmaterialed bindings cannot carry a Material value",
            ));
        }
        "inherit" => SceneMaterialValue::Inherit,
        "none" => SceneMaterialValue::None,
        "material" => SceneMaterialValue::Material(AssetRef {
            asset: required(request, "scene.material")?
                .parse()
                .map_err(|_| invalid("invalid Material AssetId"))?,
            revision: request
                .arguments
                .get(&name("scene.material_revision"))
                .map(|value| match value {
                    SemanticValue::Text(value) => value
                        .parse()
                        .map_err(|_| invalid("invalid Material revision")),
                    _ => Err(invalid("Material revision must be a typed ID string")),
                })
                .transpose()?,
        }),
        _ => return Err(invalid("unknown material binding mode")),
    };
    apply(scene, &target, value)?;
    Ok(())
}
fn name(value: &str) -> SemanticName {
    value.parse().expect("built-in Scene parameter")
}
fn required<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        Some(SemanticValue::Text(value)) => Ok(value),
        _ => Err(invalid(format!("{key} must be a string"))),
    }
}
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, message)
}
