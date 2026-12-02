//! Scene/Prefab surface authoring through the existing semantic transaction.

use cell_3d::{
    document::{SceneComponentKind, SceneDocument},
    ui_surface::UiSurface,
};
use cell_id::IdGenerator;
use cell_project::{
    ProjectCommandError, ProjectDomainSchema, ProjectErrorCode, domain_operation as op,
    domain_parameter as parameter,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticProperty, SemanticValue, SemanticValueKind,
};
use std::collections::BTreeMap;

const ADD: &str = "scene.ui_surface_add";
const SET: &str = "scene.ui_surface_set";
const VALUE: &str = "scene.ui_surface";

pub(crate) fn register(schema: &mut ProjectDomainSchema) {
    for (name, target, description) in [
        (ADD, "scene.entity", "Attach a UI surface to an entity."),
        (
            SET,
            "scene.component",
            "Replace UI surface settings, preserving component identity.",
        ),
    ] {
        schema.operations.push(op(
            name,
            &[target],
            description,
            vec![parameter(
                VALUE,
                Some(SemanticValueKind::Text),
                true,
                "Complete UI surface configuration JSON, at most 4 KiB",
            )],
        ));
    }
}

pub(crate) fn arguments(
    surface: &UiSurface,
) -> Result<BTreeMap<SemanticName, SemanticValue>, ProjectCommandError> {
    surface.validate().map_err(invalid)?;
    let json = serde_json::to_string(surface).map_err(invalid)?;
    Ok(BTreeMap::from([(
        VALUE.parse().unwrap(),
        SemanticValue::Text(json),
    )]))
}

pub(crate) fn apply(
    scene: &mut SceneDocument,
    request: &SemanticActionRequest,
    ids: &mut impl IdGenerator,
) -> Result<(), ProjectCommandError> {
    use super::project_adapter::{argument_text, target_component, target_entity};
    let payload = argument_text(request, VALUE)?;
    if payload.len() > 4096 {
        return Err(invalid("UI surface configuration exceeds 4 KiB"));
    }
    let surface: UiSurface = serde_json::from_str(payload).map_err(invalid)?;
    surface.validate().map_err(invalid)?;
    if request.operation.as_str() == ADD {
        scene
            .add_component(
                ids,
                target_entity(&request.target)?,
                SceneComponentKind::UiSurface(surface),
            )
            .map_err(invalid)?;
    } else {
        let target = scene
            .component_mut(target_component(&request.target)?)
            .ok_or_else(|| invalid("missing UI surface component"))?;
        if !matches!(target.kind, SceneComponentKind::UiSurface(_)) {
            return Err(invalid("target is not a UI surface component"));
        }
        target.kind = SceneComponentKind::UiSurface(surface);
    }
    Ok(())
}

pub(crate) fn properties(
    kind: &SceneComponentKind,
) -> Option<(SemanticName, BTreeMap<SemanticName, SemanticProperty>)> {
    let SceneComponentKind::UiSurface(surface) = kind else {
        return None;
    };
    Some((
        "scene.component.ui_surface".parse().unwrap(),
        arguments(surface)
            .expect("validated UI surface")
            .into_iter()
            .map(|(name, value)| {
                (
                    name,
                    SemanticProperty {
                        value,
                        mutable: false,
                        sensitive: false,
                    },
                )
            })
            .collect(),
    ))
}

fn invalid(value: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, value.to_string())
}
