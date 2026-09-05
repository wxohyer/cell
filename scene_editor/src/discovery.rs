use crate::{SceneComponentKind as C, SceneDocument, SceneValue};
use cell_project::{ProjectDomainSchema, domain_operation as op, domain_parameter as p};
use cell_semantics::SemanticValueKind::*;

pub(crate) fn schema() -> ProjectDomainSchema {
    let entity = &["scene.entity"][..];
    let parent = &["scene.document", "scene.entity"][..];
    let component = &["scene.component"][..];
    let transform = [
        "translation_x",
        "translation_y",
        "translation_z",
        "rotation_x",
        "rotation_y",
        "rotation_z",
        "rotation_w",
        "scale_x",
        "scale_y",
        "scale_z",
    ]
    .into_iter()
    .map(|key| {
        p(
            &format!("scene.{key}"),
            Some(Number),
            true,
            "Finite number; quaternion normalized, scale nonzero",
        )
    })
    .collect();
    ProjectDomainSchema {
        schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
        domain: "cell.scene".parse().unwrap(),
        operations: vec![
            op(
                "scene.entity_create",
                parent,
                "Create an entity with a Transform under the target.",
                vec![p("scene.name", Some(Text), true, "Name")],
            ),
            op(
                "scene.entity_delete",
                entity,
                "Delete an entity subtree.",
                vec![],
            ),
            op(
                "scene.entity_reparent",
                entity,
                "Move to a parent or root; cycles rejected.",
                vec![
                    p(
                        "scene.parent",
                        None,
                        false,
                        "Entity reference or null for root",
                    ),
                    index(),
                ],
            ),
            op(
                "scene.entity_reorder",
                entity,
                "Move to absolute sibling index.",
                vec![index()],
            ),
            op(
                "scene.transform_set",
                entity,
                "Set the complete Transform.",
                transform,
            ),
            op(
                "scene.component_add",
                entity,
                "Renderer requires model/materials; animator accepts controller/clips; camera, light and custom.<name> have defaults.",
                vec![
                    p(
                        "scene.component_kind",
                        Some(Text),
                        true,
                        "mesh_renderer, skinned_mesh_renderer, animator, camera, light or custom.<name>",
                    ),
                    p(
                        "scene.model",
                        Some(Text),
                        false,
                        "Required for renderers; typed AssetId string",
                    ),
                    p(
                        "scene.materials",
                        Some(List),
                        false,
                        "AssetId strings; empty when omitted",
                    ),
                    p(
                        "scene.controller",
                        Some(Text),
                        false,
                        "Animator AssetId string",
                    ),
                    p("scene.clips", Some(List), false, "Animator AssetId strings"),
                ],
            ),
            op(
                "scene.component_remove",
                component,
                "Remove a non-Transform component.",
                vec![],
            ),
            op(
                "scene.component_property_set",
                component,
                "Animator autoplay/speed; Camera field_of_view/near/far; Light intensity/range; Custom key/value.",
                vec![
                    p("scene.property_name", Some(Text), true, "Property key"),
                    p(
                        "scene.property_value",
                        None,
                        true,
                        "Value matching the component property",
                    ),
                ],
            ),
            op(
                "scene.prefab_instantiate",
                parent,
                "Create the supported Prefab instance root reference; nested expansion is unsupported.",
                vec![
                    p("scene.prefab", Some(Text), true, "Prefab AssetId string"),
                    p("scene.name", Some(Text), false, "Instance name"),
                ],
            ),
            op(
                "scene.asset_reference_set",
                component,
                "Renderer model/material or Animator controller/clip slot.",
                vec![
                    p("scene.asset_slot", Some(Text), true, "Typed slot name"),
                    p("scene.asset", Some(Text), true, "AssetId string"),
                ],
            ),
        ],
    }
}
fn index() -> cell_semantics::SemanticParameter {
    let mut p = p(
        "scene.index",
        Some(Integer),
        true,
        "Nonnegative absolute sibling index",
    );
    p.schema.minimum = Some(0.0);
    p
}
pub(crate) fn referenced_assets(scene: &SceneDocument) -> std::collections::BTreeSet<db::AssetId> {
    let mut refs = std::collections::BTreeSet::new();
    for entity in scene.entities.values() {
        if let Some(source) = &entity.prefab_source {
            refs.insert(source.prefab);
        }
    }
    for component in scene.components.values() {
        match &component.kind {
            C::MeshRenderer {
                model, materials, ..
            }
            | C::SkinnedMeshRenderer {
                model, materials, ..
            } => {
                refs.insert(*model);
                refs.extend(materials);
            }
            C::Animator {
                controller, clips, ..
            } => {
                refs.extend(controller);
                refs.extend(clips);
            }
            C::PrefabInstance {
                prefab, overrides, ..
            } => {
                refs.insert(*prefab);
                for value in overrides {
                    if let SceneValue::Asset(id) = value.value {
                        refs.insert(id);
                    }
                }
            }
            C::Custom { properties, .. } => {
                for value in properties.values() {
                    if let SceneValue::Asset(id) = value {
                        refs.insert(*id);
                    }
                }
            }
            _ => {}
        }
    }
    refs
}
