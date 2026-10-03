//! Shared spelling and meaning for the existing typed asset-reference setter and query.
use super::*;
#[derive(Clone, Copy)]
enum AssetReferenceSlot {
    Model,
    Material,
    Surface,
    Controller,
    Clip,
    Gaussian,
}
impl AssetReferenceSlot {
    fn choices(kind: &SceneComponentKind) -> &'static [Self] {
        if crate::parametric_editing::surface(kind).is_some() {
            return &[Self::Surface];
        }
        match kind {
            SceneComponentKind::MeshRenderer { .. }
            | SceneComponentKind::SkinnedMeshRenderer { .. } => &[Self::Model, Self::Material],
            SceneComponentKind::Animator { .. } => &[Self::Controller, Self::Clip],
            SceneComponentKind::GaussianRenderer { .. } => &[Self::Gaussian],
            _ => &[],
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Material | Self::Surface => "material",
            Self::Controller => "controller",
            Self::Clip => "clip",
            Self::Gaussian => "gaussian",
        }
    }
    fn kind(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Material | Self::Surface => "material",
            Self::Controller | Self::Clip => "animation",
            Self::Gaussian => "gaussian-splat",
        }
    }
    fn mode(self) -> &'static str {
        match self {
            Self::Material | Self::Clip => "replace_list_with_single",
            _ => "replace_single",
        }
    }
    fn assets(self, kind: &SceneComponentKind) -> Vec<AssetId> {
        if matches!(self, Self::Surface) {
            return crate::parametric_editing::surface(kind)
                .and_then(|v| v.material)
                .map(|v| vec![v.asset])
                .unwrap_or_default();
        }
        match (self, kind) {
            (
                Self::Model,
                SceneComponentKind::MeshRenderer { model, .. }
                | SceneComponentKind::SkinnedMeshRenderer { model, .. },
            ) => vec![*model],
            (
                Self::Material,
                SceneComponentKind::MeshRenderer { materials, .. }
                | SceneComponentKind::SkinnedMeshRenderer { materials, .. },
            ) => materials.clone(),
            (Self::Controller, SceneComponentKind::Animator { controller, .. }) => {
                controller.iter().copied().collect()
            }
            (Self::Clip, SceneComponentKind::Animator { clips, .. }) => clips.clone(),
            (Self::Gaussian, SceneComponentKind::GaussianRenderer { source }) => vec![*source],
            _ => Vec::new(),
        }
    }
}
pub(super) fn set(
    component: &mut SceneComponent,
    slot: &str,
    asset: AssetId,
) -> Result<(), ProjectCommandError> {
    let slot = AssetReferenceSlot::choices(&component.kind)
        .iter()
        .copied()
        .find(|choice| choice.name() == slot)
        .ok_or_else(|| {
            invalid("unsupported component asset slot; use the target's discovered allowed values")
        })?;
    if matches!(slot, AssetReferenceSlot::Surface) {
        crate::parametric_editing::map_surface(&mut component.kind, |surface| {
            surface.material = Some(cell_3d::asset::AssetRef {
                asset,
                revision: None,
            });
            Ok(())
        })?;
        return Ok(());
    }
    match (slot, &mut component.kind) {
        (
            AssetReferenceSlot::Model,
            SceneComponentKind::MeshRenderer { model, .. }
            | SceneComponentKind::SkinnedMeshRenderer { model, .. },
        ) => *model = asset,
        (
            AssetReferenceSlot::Material,
            SceneComponentKind::MeshRenderer { materials, .. }
            | SceneComponentKind::SkinnedMeshRenderer { materials, .. },
        ) => {
            materials.clear();
            materials.push(asset)
        }
        (AssetReferenceSlot::Controller, SceneComponentKind::Animator { controller, .. }) => {
            *controller = Some(asset)
        }
        (AssetReferenceSlot::Clip, SceneComponentKind::Animator { clips, .. }) => {
            clips.clear();
            clips.push(asset)
        }
        (AssetReferenceSlot::Gaussian, SceneComponentKind::GaussianRenderer { source }) => {
            *source = asset
        }
        _ => return Err(invalid("asset slot owner changed")),
    }
    Ok(())
}
pub(super) fn decorate(kind: &SceneComponentKind, node: &mut SemanticNode) {
    let choices = AssetReferenceSlot::choices(kind);
    if choices.is_empty() {
        return;
    }
    let values = choices
        .iter()
        .map(|slot| {
            SemanticValue::Object(BTreeMap::from([
                (name("slot.name"), SemanticValue::Text(slot.name().into())),
                (
                    name("slot.expected_kind"),
                    SemanticValue::Text(slot.kind().into()),
                ),
                (
                    name("slot.write_mode"),
                    SemanticValue::Text(slot.mode().into()),
                ),
                (
                    name("slot.owner"),
                    SemanticValue::Reference(Box::new(node.reference.clone())),
                ),
                (
                    name("slot.current_assets"),
                    SemanticValue::List(
                        slot.assets(kind)
                            .iter()
                            .map(|asset| SemanticValue::Text(asset.to_string()))
                            .collect(),
                    ),
                ),
            ]))
        })
        .collect();
    node.properties.insert(
        name("scene.asset_slots"),
        SemanticProperty {
            value: SemanticValue::List(values),
            mutable: false,
            sensitive: false,
        },
    );
    for action in &mut node.affordances {
        if action.operation.as_str() == "scene.asset_reference_set" {
            if let Some(parameter) = action
                .parameters
                .iter_mut()
                .find(|p| p.name.as_str() == "scene.asset_slot")
            {
                parameter.schema.allowed = choices
                    .iter()
                    .map(|slot| SemanticValue::Text(slot.name().into()))
                    .collect();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn scene_query_slot_allowlist_and_owner_identity_share_the_setter() {
        let mut ids = SequenceIdGenerator::new(779810);
        let asset = ids.generate();
        let model = ids.generate();
        let material = ids.generate();
        let mut scene = SceneDocument::new("slots");
        let entity = scene.create_entity(&mut ids, None, "renderer").unwrap();
        let id = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model,
                    materials: vec![material],
                    material_bindings: vec![],
                    cast_shadows: true,
                    receive_shadows: false,
                },
            )
            .unwrap();
        let adapter = SceneProjectAdapter::new();
        let bytes = adapter.encode(&scene).unwrap();
        let snapshot = adapter.query_snapshot(asset, &bytes, 0).unwrap();
        let node = snapshot
            .nodes
            .iter()
            .find(|n| n.reference == component_ref(asset, entity, id))
            .unwrap();
        let action = node
            .affordances
            .iter()
            .find(|a| a.operation.as_str() == "scene.asset_reference_set")
            .unwrap();
        let allowed = &action
            .parameters
            .iter()
            .find(|p| p.name.as_str() == "scene.asset_slot")
            .unwrap()
            .schema
            .allowed;
        assert_eq!(
            allowed,
            &vec![
                SemanticValue::Text("model".into()),
                SemanticValue::Text("material".into())
            ]
        );
        let SemanticValue::List(slots) = &node.properties[&name("scene.asset_slots")].value else {
            panic!()
        };
        for row in slots {
            let SemanticValue::Object(row) = row else {
                panic!()
            };
            assert_eq!(
                row[&name("slot.owner")],
                SemanticValue::Reference(Box::new(node.reference.clone()))
            );
            let SemanticValue::Text(slot) = &row[&name("slot.name")] else {
                panic!()
            };
            let mut c = scene.component(id).unwrap().clone();
            set(&mut c, slot, ids.generate()).unwrap();
        }
        let mut c = scene.component(id).unwrap().clone();
        let before = c.clone();
        assert!(set(&mut c, "materials.0", ids.generate()).is_err());
        assert_eq!(c, before);
    }
}
