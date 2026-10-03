//! Versioned procedural author operations. Derived geometry never enters project history.
use cell_3d::{
    document::{SceneComponentKind, SceneDocument},
    parametric::{BezierShape, NurbsShape, ParametricCurve, ParametricMesh},
};
use cell_id::IdGenerator;
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticProperty, SemanticValue};
use std::collections::BTreeMap;
fn invalid(value: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, value.to_string())
}
fn name(value: &str) -> SemanticName {
    value.parse().expect("builtin parametric name")
}
pub(crate) fn is_circle(curve: &ParametricCurve) -> bool {
    match curve {
        ParametricCurve::Bezier(v) => matches!(v.shape, BezierShape::Circle { .. }),
        ParametricCurve::Nurbs(v) => matches!(v.shape, NurbsShape::Circle { .. }),
    }
}
pub(crate) fn validate_curve_replacement(
    before: &ParametricCurve,
    after: &ParametricCurve,
) -> Result<(), ProjectCommandError> {
    if std::mem::discriminant(before) != std::mem::discriminant(after) {
        return Err(invalid("Curve family cannot change"));
    }
    if is_circle(before) != is_circle(after) {
        return Err(invalid(
            "Curve author mode changes require explicit make-editable operation",
        ));
    }
    if before.is_closed() != after.is_closed() {
        return Err(invalid(
            "Curve closure changes require explicit closed-set operation",
        ));
    }
    let mut old = before.point_ids();
    let mut new = after.point_ids();
    old.sort();
    new.sort();
    if old != new {
        return Err(invalid(
            "Curve ordinary edits must preserve control point identities",
        ));
    }
    after.validate().map_err(invalid)
}
fn payload<T: serde::de::DeserializeOwned>(
    request: &SemanticActionRequest,
    key: &str,
    limit: usize,
) -> Result<T, ProjectCommandError> {
    let Some(SemanticValue::Text(value)) = request.arguments.get(&name(key)) else {
        return Err(invalid(format!("missing JSON {key}")));
    };
    if value.len() > limit {
        return Err(invalid("parametric author payload budget exceeded"));
    }
    serde_json::from_str(value).map_err(invalid)
}
pub(crate) fn apply<G: IdGenerator>(
    scene: &mut SceneDocument,
    request: &SemanticActionRequest,
    ids: &mut G,
) -> Result<(), ProjectCommandError> {
    if scene.schema_version < cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION {
        return Err(invalid(
            "parametric authoring requires explicit Scene/Prefab v9 migration",
        ));
    }
    match request.operation.as_str() {
        "scene.parametric_mesh_create" | "scene.curve_create" => {
            let kind = if request.operation.as_str() == "scene.parametric_mesh_create" {
                let mesh: ParametricMesh = payload(request, "scene.parametric_mesh", 65536)?;
                mesh.validate().map_err(invalid)?;
                mesh.into_component()
            } else {
                let mut curve: ParametricCurve = payload(request, "scene.curve", 262144)?;
                curve.validate().map_err(invalid)?;
                curve.remap_point_ids(ids);
                curve.into_component()
            };
            let transform = super::project_adapter::initial_transform_from_request(request)?
                .ok_or_else(|| invalid("complete initial Transform required"))?;
            let requested = super::project_adapter::argument_text(request, "scene.name")?;
            let mut unique = requested.to_owned();
            let mut suffix = 1usize;
            while scene.entities.values().any(|e| e.name == unique) {
                unique = format!("{requested} {suffix:02}");
                suffix += 1;
            }
            let entity = scene
                .create_entity(
                    ids,
                    super::project_adapter::target_parent(&request.target)?,
                    unique,
                )
                .map_err(invalid)?;
            scene.set_transform(entity, transform).map_err(invalid)?;
            scene.add_component(ids, entity, kind).map_err(invalid)?;
        }
        "scene.parametric_mesh_set" => {
            let mesh: ParametricMesh = payload(request, "scene.parametric_mesh", 65536)?;
            mesh.validate().map_err(invalid)?;
            let component = scene
                .component_mut(super::project_adapter::target_component(&request.target)?)
                .ok_or_else(|| invalid("missing Mesh component"))?;
            let old = ParametricMesh::from_component(&component.kind)
                .ok_or_else(|| invalid("target is not a parametric Mesh"))?;
            if old.kind() != mesh.kind() {
                return Err(invalid("Mesh type must match component"));
            }
            component.kind = mesh.into_component();
        }
        "scene.curve_set" | "scene.curve_make_editable" | "scene.curve_closed_set" => {
            let component = scene
                .component_mut(super::project_adapter::target_component(&request.target)?)
                .ok_or_else(|| invalid("missing Curve component"))?;
            let old = ParametricCurve::from_component(&component.kind)
                .ok_or_else(|| invalid("target is not a Curve"))?;
            let after = if request.operation.as_str() == "scene.curve_closed_set" {
                let Some(SemanticValue::Bool(closed)) =
                    request.arguments.get(&name("scene.closed"))
                else {
                    return Err(invalid("closed must be boolean"));
                };
                let mut curve = old;
                curve.set_closed(*closed, ids).map_err(invalid)?;
                curve
            } else if request.operation.as_str() == "scene.curve_set" {
                let value = payload(request, "scene.curve", 262144)?;
                validate_curve_replacement(&old, &value)?;
                value
            } else {
                if !is_circle(&old) {
                    return Err(invalid("Curve is already editable"));
                }
                old.make_editable(ids).map_err(invalid)?
            };
            component.kind = after.into_component();
        }
        _ => return Err(invalid("unsupported parametric operation")),
    }
    Ok(())
}
pub(crate) fn label(kind: &SceneComponentKind) -> Option<&'static str> {
    Some(match kind {
        SceneComponentKind::PlaneMesh(_) => "Plane",
        SceneComponentKind::CubeMesh(_) => "Cube",
        SceneComponentKind::CircleMesh(_) => "Circle",
        SceneComponentKind::UvSphereMesh(_) => "UV Sphere",
        SceneComponentKind::CylinderMesh(_) => "Cylinder",
        SceneComponentKind::ConeMesh(_) => "Cone",
        SceneComponentKind::TorusMesh(_) => "Torus",
        SceneComponentKind::GridMesh(_) => "Grid",
        SceneComponentKind::BezierCurve(_) => "Bezier Curve",
        SceneComponentKind::NurbsCurve(_) => "NURBS Curve",
        _ => return None,
    })
}
pub(crate) fn properties(
    kind: &SceneComponentKind,
) -> Option<(SemanticName, BTreeMap<SemanticName, SemanticProperty>)> {
    let mut values = BTreeMap::new();
    let semantic = if let Some(mesh) = ParametricMesh::from_component(kind) {
        values.insert(
            name("scene.parametric_mesh"),
            SemanticProperty {
                value: SemanticValue::Text(serde_json::to_string(&mesh).expect("validated mesh")),
                mutable: true,
                sensitive: false,
            },
        );
        match mesh.kind() {
            cell_3d::parametric::ParametricMeshKind::Plane => "scene.component.mesh.plane",
            cell_3d::parametric::ParametricMeshKind::Cube => "scene.component.mesh.cube",
            cell_3d::parametric::ParametricMeshKind::Circle => "scene.component.mesh.circle",
            cell_3d::parametric::ParametricMeshKind::UvSphere => "scene.component.mesh.uv_sphere",
            cell_3d::parametric::ParametricMeshKind::Cylinder => "scene.component.mesh.cylinder",
            cell_3d::parametric::ParametricMeshKind::Cone => "scene.component.mesh.cone",
            cell_3d::parametric::ParametricMeshKind::Torus => "scene.component.mesh.torus",
            cell_3d::parametric::ParametricMeshKind::Grid => "scene.component.mesh.grid",
        }
    } else if let Some(curve) = ParametricCurve::from_component(kind) {
        values.insert(
            name("scene.curve"),
            SemanticProperty {
                value: SemanticValue::Text(serde_json::to_string(&curve).expect("validated curve")),
                mutable: true,
                sensitive: false,
            },
        );
        values.insert(
            name("scene.curve_mode"),
            SemanticProperty {
                value: SemanticValue::Text(
                    if is_circle(&curve) { "circle" } else { "free" }.into(),
                ),
                mutable: false,
                sensitive: false,
            },
        );
        values.insert(
            name("scene.curve_point_ids"),
            SemanticProperty {
                value: SemanticValue::List(
                    curve
                        .point_ids()
                        .into_iter()
                        .map(|id| SemanticValue::Text(id.to_string()))
                        .collect(),
                ),
                mutable: false,
                sensitive: false,
            },
        );
        match curve {
            ParametricCurve::Bezier(_) => "scene.component.curve.bezier",
            ParametricCurve::Nurbs(_) => "scene.component.curve.nurbs",
        }
    } else {
        return None;
    };
    Some((name(semantic), values))
}
pub(crate) fn surface(kind: &SceneComponentKind) -> Option<cell_3d::parametric::ParametricSurface> {
    Some(match kind {
        SceneComponentKind::PlaneMesh(value) => value.surface.clone(),
        SceneComponentKind::CubeMesh(value) => value.surface.clone(),
        SceneComponentKind::CircleMesh(value) => value.surface.clone(),
        SceneComponentKind::UvSphereMesh(value) => value.surface.clone(),
        SceneComponentKind::CylinderMesh(value) => value.surface.clone(),
        SceneComponentKind::ConeMesh(value) => value.surface.clone(),
        SceneComponentKind::TorusMesh(value) => value.surface.clone(),
        SceneComponentKind::GridMesh(value) => value.surface.clone(),
        SceneComponentKind::BezierCurve(value) => value.surface.clone(),
        SceneComponentKind::NurbsCurve(value) => value.surface.clone(),
        _ => return None,
    })
}
pub(crate) fn map_surface(
    kind: &mut SceneComponentKind,
    apply: impl FnOnce(&mut cell_3d::parametric::ParametricSurface) -> Result<(), ProjectCommandError>,
) -> Result<bool, ProjectCommandError> {
    if let Some(mut mesh) = ParametricMesh::from_component(kind) {
        apply(mesh.surface_mut())?;
        *kind = mesh.into_component();
        Ok(true)
    } else if let Some(mut curve) = ParametricCurve::from_component(kind) {
        apply(curve.surface_mut())?;
        *kind = curve.into_component();
        Ok(true)
    } else {
        Ok(false)
    }
}
