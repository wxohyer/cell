//! 向共享层级控件投影 Scene 实体树。
use std::collections::{BTreeMap, BTreeSet};

use cell_3d::document::{SceneComponentKind, SceneDocument, SceneEntity};
use eui::{IconRef, TreeNode, TreeNodeIcon};
use math::Color32;

pub fn roots(document: &SceneDocument) -> Vec<TreeNode> {
    let mut stack: Vec<_> = document
        .roots
        .iter()
        .rev()
        .map(|id| (*id, false, false))
        .collect();
    let mut visited = BTreeSet::new();
    let mut built = BTreeMap::new();
    while let Some((id, exit, parent_hidden)) = stack.pop() {
        let Some(entity) = document.entities.get(&id) else {
            continue;
        };
        let own_hidden = !entity.active;
        let effective_hidden = parent_hidden || own_hidden;
        if exit {
            let (icon, tooltip) = entity_icon(document, entity);
            let mut node = TreeNode::new(&entity.name)
                .with_key(id.to_string())
                .with_icon(TreeNodeIcon::reference(IconRef::from_static(icon)))
                .with_row_action(
                    IconRef::from_static(if effective_hidden {
                        "cell/actions/hidden"
                    } else {
                        "cell/actions/visibility"
                    }),
                    format!(
                        "{} {}",
                        if parent_hidden {
                            "父节点已隐藏"
                        } else if own_hidden {
                            "显示"
                        } else {
                            "隐藏"
                        },
                        entity.name
                    ),
                    !parent_hidden,
                );
            if effective_hidden {
                node.icon_color = Some(Color32::from_rgb(118, 132, 147));
            }
            if let Some(tooltip) = tooltip {
                node = node.with_tooltip(tooltip);
            }
            node.children = entity
                .children
                .iter()
                .filter_map(|id| built.remove(id))
                .collect();
            built.insert(id, node);
        } else if visited.insert(id) {
            stack.push((id, true, parent_hidden));
            stack.extend(
                entity
                    .children
                    .iter()
                    .rev()
                    .map(|id| (*id, false, effective_hidden)),
            );
        }
    }
    document
        .roots
        .iter()
        .filter_map(|id| built.remove(id))
        .collect()
}

fn entity_icon(document: &SceneDocument, entity: &SceneEntity) -> (&'static str, Option<String>) {
    let components = entity
        .components
        .iter()
        .filter_map(|id| document.components.get(id))
        .filter(|component| !matches!(component.kind, SceneComponentKind::Transform(_)))
        .collect::<Vec<_>>();
    if components.len() == 2
        && components
            .iter()
            .any(|component| matches!(component.kind, SceneComponentKind::Camera { .. }))
        && let Some(controller) = components.iter().find_map(|component| {
            cell_3d::camera_controller::CameraControllerConfig::from_component(&component.kind)
        })
    {
        return (
            crate::inspector_camera_controller::icon(controller.kind()),
            None,
        );
    }
    if components.len() == 1 {
        if let Some(icon) = crate::inspector_parametric::component_icon(&components[0].kind) {
            return (icon, None);
        }
        return match &components[0].kind {
            SceneComponentKind::AudioSource(_) | SceneComponentKind::AudioListener(_) => {
                ("cell/resources/audio", None)
            }
            SceneComponentKind::PointLight(_) => ("cell/resources/light-point", None),
            SceneComponentKind::DirectionalLight(_) => ("cell/resources/light-sun", None),
            SceneComponentKind::SpotLight(_) => ("cell/resources/light-spot", None),
            SceneComponentKind::AreaLight(_) => ("cell/resources/light-area", None),
            SceneComponentKind::Camera { .. } => ("cell/resources/camera", None),
            _ => ("cell/resources/component", None),
        };
    }
    let types = components
        .iter()
        .filter_map(|component| {
            if let Some(kind) = crate::inspector_parametric::component_create_kind(&component.kind)
            {
                Some(kind.name())
            } else {
                match component.kind {
                    SceneComponentKind::AudioSource(_) => Some("AudioSource"),
                    SceneComponentKind::AudioListener(_) => Some("AudioListener"),
                    SceneComponentKind::PointLight(_) => Some("Point"),
                    SceneComponentKind::DirectionalLight(_) => Some("Sun"),
                    SceneComponentKind::SpotLight(_) => Some("Spot"),
                    SceneComponentKind::AreaLight(_) => Some("Area"),
                    SceneComponentKind::Camera { .. } => Some("Camera"),
                    _ => None,
                }
            }
        })
        .collect::<Vec<_>>();
    let tooltip = (!types.is_empty()).then(|| format!("组件：{}", types.join("、")));
    ("cell/resources/component", tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_preserve_author_order_and_child_identity() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut document = SceneDocument::new("Hierarchy");
        let first = document.create_entity(&mut ids, None, "First").unwrap();
        let child = document
            .create_entity(&mut ids, Some(first), "Child")
            .unwrap();
        let second = document.create_entity(&mut ids, None, "Second").unwrap();
        let nodes = roots(&document);
        assert_eq!(
            nodes
                .iter()
                .map(|node| node.key.clone())
                .collect::<Vec<_>>(),
            vec![first.to_string(), second.to_string()]
        );
        assert_eq!(nodes[0].children[0].key, child.to_string());
    }
    #[test]
    fn controlled_camera_uses_the_registered_controller_icon_without_name_heuristics() {
        for kind in cell_3d::camera_controller::CameraControllerKind::ALL {
            let mut ids = cell_id::SystemIdGenerator;
            let mut document = SceneDocument::new("Icons");
            let entity = document
                .create_entity(&mut ids, None, "任意对象名称")
                .unwrap();
            document
                .add_component(
                    &mut ids,
                    entity,
                    cell_3d::document::SceneCamera::perspective_default().into_component(),
                )
                .unwrap();
            document
                .add_component(&mut ids, entity, kind.default_config().into_component())
                .unwrap();
            assert_eq!(
                entity_icon(&document, &document.entities[&entity]).0,
                crate::inspector_camera_controller::icon(kind)
            );
        }
    }
    #[test]
    fn hierarchy_uses_component_identity_for_light_and_camera_icons() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut document = SceneDocument::new("icons");
        let entity = document.create_entity(&mut ids, None, "任意名称").unwrap();
        document
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::PointLight(cell_3d::light::PointLight {
                    color_linear: [1.; 3],
                    intensity_candela: 100.,
                    range_meters: Some(10.),
                }),
            )
            .unwrap();
        assert_eq!(
            entity_icon(&document, &document.entities[&entity]).0,
            "cell/resources/light-point"
        );
        document
            .add_component(
                &mut ids,
                entity,
                cell_3d::document::SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        let (icon, tooltip) = entity_icon(&document, &document.entities[&entity]);
        assert_eq!(icon, "cell/resources/component");
        assert!(tooltip.unwrap().contains("Camera"));
    }
    #[test]
    fn hierarchy_uses_parametric_family_identity_and_distinguishes_circle_modes() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut document = SceneDocument::new("icons");
        for mesh in cell_3d::parametric::ParametricMeshKind::ALL {
            let entity = document
                .create_entity(&mut ids, None, "same display name")
                .unwrap();
            let kind = mesh.default_mesh().into_component();
            let expected = crate::inspector_parametric::component_icon(&kind).unwrap();
            document.add_component(&mut ids, entity, kind).unwrap();
            assert_eq!(
                entity_icon(&document, &document.entities[&entity]).0,
                expected
            );
        }
        for curve in cell_3d::parametric::CurvePreset::ALL {
            let entity = document
                .create_entity(&mut ids, None, "same display name")
                .unwrap();
            let kind = curve.default_curve(&mut ids).into_component();
            let expected = crate::inspector_parametric::component_icon(&kind).unwrap();
            document.add_component(&mut ids, entity, kind).unwrap();
            assert_eq!(
                entity_icon(&document, &document.entities[&entity]).0,
                expected
            );
        }
    }

    #[test]
    fn visibility_row_action_and_dimmed_icon_track_entity_and_parent_active_state() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut document = SceneDocument::new("Visibility");
        let parent = document.create_entity(&mut ids, None, "Parent").unwrap();
        let child = document
            .create_entity(&mut ids, Some(parent), "Child")
            .unwrap();
        let sibling = document.create_entity(&mut ids, None, "Sibling").unwrap();

        let visible_roots = roots(&document);
        assert!(visible_roots[0].icon_color.is_none());
        assert!(visible_roots[0].children[0].icon_color.is_none());
        assert!(visible_roots[1].icon_color.is_none());

        document.entities.get_mut(&parent).unwrap().active = false;
        let hidden_roots = roots(&document);
        assert!(hidden_roots[0].icon_color.is_some());
        assert!(hidden_roots[0].children[0].icon_color.is_some());
        assert!(hidden_roots[1].icon_color.is_none());
        assert!(!visible_roots[0].same_row_action(&hidden_roots[0]));
        assert!(!visible_roots[0].children[0].same_row_action(&hidden_roots[0].children[0]));
        assert!(visible_roots[1].same_row_action(&hidden_roots[1]));
        let _ = (child, sibling);
    }
}
