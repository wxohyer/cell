//! Versioned procedural author operations. Derived geometry never enters project history.
use cell_3d::{
    document::{SceneComponentKind, SceneDocument},
    parametric::{
        CurveDimensions, CurveOutput, CurvePointId, CurvePreset, HandleSide, HandleType,
        ParametricCurve, ParametricMesh, SplineType,
    },
};
use cell_id::IdGenerator;
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticProperty, SemanticValue};
use std::collections::{BTreeMap, BTreeSet};
fn invalid(value: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, value.to_string())
}
fn name(value: &str) -> SemanticName {
    value.parse().expect("builtin parametric name")
}
pub(crate) fn validate_curve_replacement(
    _before: &ParametricCurve,
    after: &ParametricCurve,
) -> Result<(), ProjectCommandError> {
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

#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum CurveEditCommand {
    TranslatePoints {
        points: Vec<CurvePointId>,
        delta: [f64; 3],
    },
    RotatePoints {
        points: Vec<CurvePointId>,
        #[serde(default)]
        pivot: Option<[f64; 3]>,
        axis: [f64; 3],
        angle_rad: f64,
    },
    ScalePoints {
        points: Vec<CurvePointId>,
        #[serde(default)]
        pivot: Option<[f64; 3]>,
        scale: [f64; 3],
    },
    SetHandle {
        point: CurvePointId,
        side: HandleSide,
        position: [f64; 3],
    },
    SetHandleType {
        #[serde(default)]
        points: Vec<CurvePointId>,
        handle_type: HandleType,
    },
    SetSplineType {
        #[serde(default)]
        points: Vec<CurvePointId>,
        spline_type: SplineType,
    },
    ToggleCyclic {
        #[serde(default)]
        points: Vec<CurvePointId>,
    },
    SwitchDirection {
        #[serde(default)]
        points: Vec<CurvePointId>,
    },
    Subdivide {
        points: Vec<CurvePointId>,
    },
    Extrude {
        points: Vec<CurvePointId>,
    },
    Duplicate {
        points: Vec<CurvePointId>,
    },
    MakeSegment {
        points: Vec<CurvePointId>,
    },
    DeleteVertices {
        points: Vec<CurvePointId>,
    },
    DissolveVertices {
        points: Vec<CurvePointId>,
    },
    AdjustTilt {
        points: Vec<CurvePointId>,
        delta_rad: f64,
    },
    ClearTilt {
        #[serde(default)]
        points: Vec<CurvePointId>,
    },
    ScaleRadius {
        points: Vec<CurvePointId>,
        factor: f64,
    },
    SetOutput {
        output: CurveOutput,
    },
    SetDimensions {
        dimensions: CurveDimensions,
    },
    SetResolution {
        resolution_u: u32,
        #[serde(default)]
        spline_index: Option<usize>,
    },
    SetPath {
        #[serde(default)]
        use_path: Option<bool>,
        #[serde(default)]
        path_duration: Option<u32>,
        #[serde(default)]
        eval_time: Option<f64>,
    },
}

fn parse_curve_preset(value: &str) -> Result<CurvePreset, ProjectCommandError> {
    match value {
        "bezier_curve" => Ok(CurvePreset::BezierCurve),
        "bezier_circle" => Ok(CurvePreset::BezierCircle),
        "nurbs_curve" => Ok(CurvePreset::NurbsCurve),
        "nurbs_circle" => Ok(CurvePreset::NurbsCircle),
        "path" => Ok(CurvePreset::Path),
        _ => Err(invalid(format!(
            "unknown curve preset `{value}`; expected bezier_curve, bezier_circle, nurbs_curve, nurbs_circle, or path"
        ))),
    }
}

fn require_nonempty_points(points: Vec<CurvePointId>) -> Result<BTreeSet<CurvePointId>, ProjectCommandError> {
    if points.is_empty() {
        return Err(invalid("curve edit requires at least one CurvePointId"));
    }
    Ok(points.into_iter().collect())
}

fn apply_curve_edit<G: IdGenerator>(
    curve: &mut ParametricCurve,
    edit: CurveEditCommand,
    ids: &mut G,
) -> Result<(), ProjectCommandError> {
    match edit {
        CurveEditCommand::TranslatePoints { points, delta } => {
            if !delta.iter().all(|v| v.is_finite()) {
                return Err(invalid("delta must be finite"));
            }
            let selected = require_nonempty_points(points)?;
            curve.translate_points(&selected, delta);
        }
        CurveEditCommand::RotatePoints {
            points,
            pivot,
            axis,
            angle_rad,
        } => {
            if !axis.iter().all(|v| v.is_finite()) || !angle_rad.is_finite() {
                return Err(invalid("axis and angle_rad must be finite"));
            }
            let selected = require_nonempty_points(points)?;
            let pivot = match pivot {
                Some(p) => {
                    if !p.iter().all(|v| v.is_finite()) {
                        return Err(invalid("pivot must be finite"));
                    }
                    p
                }
                None => curve
                    .selection_pivot(&selected)
                    .ok_or_else(|| invalid("none of the selected points exist in curve"))?,
            };
            curve.rotate_points(&selected, pivot, axis, angle_rad);
        }
        CurveEditCommand::ScalePoints {
            points,
            pivot,
            scale,
        } => {
            if !scale.iter().all(|v| v.is_finite()) {
                return Err(invalid("scale must be finite"));
            }
            let selected = require_nonempty_points(points)?;
            let pivot = match pivot {
                Some(p) => {
                    if !p.iter().all(|v| v.is_finite()) {
                        return Err(invalid("pivot must be finite"));
                    }
                    p
                }
                None => curve
                    .selection_pivot(&selected)
                    .ok_or_else(|| invalid("none of the selected points exist in curve"))?,
            };
            curve.scale_points(&selected, pivot, scale);
        }
        CurveEditCommand::SetHandle {
            point,
            side,
            position,
        } => {
            let mut found = false;
            for spline in &mut curve.splines {
                if spline.spline_type != SplineType::Bezier {
                    continue;
                }
                if let Some(bp) = spline.bezier_points.iter_mut().find(|p| p.id == point) {
                    bp.set_handle(side, position).map_err(invalid)?;
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(invalid("target Bezier control point not found"));
            }
        }
        CurveEditCommand::SetHandleType {
            points,
            handle_type,
        } => {
            let selected: BTreeSet<_> = points.into_iter().collect();
            curve.set_handle_type(&selected, handle_type);
        }
        CurveEditCommand::SetSplineType {
            points,
            spline_type,
        } => {
            let selected: BTreeSet<_> = points.into_iter().collect();
            curve.set_spline_type(&selected, spline_type);
        }
        CurveEditCommand::ToggleCyclic { points } => {
            let selected: BTreeSet<_> = points.into_iter().collect();
            curve.toggle_cyclic(&selected);
        }
        CurveEditCommand::SwitchDirection { points } => {
            let selected: BTreeSet<_> = points.into_iter().collect();
            curve.switch_direction(&selected);
        }
        CurveEditCommand::Subdivide { points } => {
            let selected = require_nonempty_points(points)?;
            curve.subdivide(&selected, ids).map_err(invalid)?;
        }
        CurveEditCommand::Extrude { points } => {
            let selected = require_nonempty_points(points)?;
            curve.extrude(&selected, ids).map_err(invalid)?;
        }
        CurveEditCommand::Duplicate { points } => {
            let selected = require_nonempty_points(points)?;
            curve.duplicate(&selected, ids).map_err(invalid)?;
        }
        CurveEditCommand::MakeSegment { points } => {
            let selected = require_nonempty_points(points)?;
            curve.make_segment(&selected).map_err(invalid)?;
        }
        CurveEditCommand::DeleteVertices { points } => {
            let selected = require_nonempty_points(points)?;
            curve.delete_vertices(&selected).map_err(invalid)?;
        }
        CurveEditCommand::DissolveVertices { points } => {
            let selected = require_nonempty_points(points)?;
            curve.dissolve_vertices(&selected).map_err(invalid)?;
        }
        CurveEditCommand::AdjustTilt { points, delta_rad } => {
            if !delta_rad.is_finite() {
                return Err(invalid("delta_rad must be finite"));
            }
            let selected = require_nonempty_points(points)?;
            curve.adjust_tilt(&selected, delta_rad);
        }
        CurveEditCommand::ClearTilt { points } => {
            let selected: BTreeSet<_> = points.into_iter().collect();
            curve.clear_tilt(&selected);
        }
        CurveEditCommand::ScaleRadius { points, factor } => {
            if !factor.is_finite() || factor <= 0.0 {
                return Err(invalid("factor must be finite and positive"));
            }
            let selected = require_nonempty_points(points)?;
            curve.scale_radius(&selected, factor);
        }
        CurveEditCommand::SetOutput { output } => {
            curve.output = output;
        }
        CurveEditCommand::SetDimensions { dimensions } => {
            curve.dimensions = dimensions;
        }
        CurveEditCommand::SetResolution {
            resolution_u,
            spline_index,
        } => {
            if let Some(index) = spline_index {
                let spline = curve
                    .splines
                    .get_mut(index)
                    .ok_or_else(|| invalid("spline_index out of range"))?;
                spline.resolution_u = resolution_u;
            } else {
                curve.resolution_u = resolution_u;
                for spline in &mut curve.splines {
                    spline.resolution_u = resolution_u;
                }
            }
        }
        CurveEditCommand::SetPath {
            use_path,
            path_duration,
            eval_time,
        } => {
            if let Some(v) = use_path {
                curve.use_path = v;
            }
            if let Some(v) = path_duration {
                curve.path_duration = v;
            }
            if let Some(v) = eval_time {
                if !v.is_finite() {
                    return Err(invalid("eval_time must be finite"));
                }
                curve.eval_time = v;
            }
        }
    }
    Ok(())
}

pub(crate) fn apply<G: IdGenerator>(
    scene: &mut SceneDocument,
    request: &SemanticActionRequest,
    ids: &mut G,
) -> Result<(), ProjectCommandError> {
    match request.operation.as_str() {
        "scene.parametric_mesh_create" | "scene.curve_create" => {
            let (kind, transform) = if request.operation.as_str() == "scene.parametric_mesh_create" {
                let mesh: ParametricMesh = payload(request, "scene.parametric_mesh", 65536)?;
                mesh.validate().map_err(invalid)?;
                let transform = super::project_adapter::initial_transform_from_request(request)?
                    .ok_or_else(|| invalid("complete initial Transform required"))?;
                (mesh.into_component(), transform)
            } else {
                let has_curve = request.arguments.contains_key(&name("scene.curve"));
                let has_preset = request.arguments.contains_key(&name("scene.curve_preset"));
                if has_curve == has_preset {
                    return Err(invalid(
                        "provide exactly one of scene.curve or scene.curve_preset",
                    ));
                }
                let curve = if has_preset {
                    let preset_name =
                        super::project_adapter::argument_text(request, "scene.curve_preset")?;
                    let preset = parse_curve_preset(preset_name)?;
                    let curve = preset.default_curve(ids);
                    curve.validate().map_err(invalid)?;
                    curve
                } else {
                    let mut curve: ParametricCurve = payload(request, "scene.curve", 262144)?;
                    curve.validate().map_err(invalid)?;
                    curve.remap_point_ids(ids);
                    curve
                };
                let transform = super::project_adapter::initial_transform_from_request(request)?
                    .unwrap_or_default();
                (curve.into_component(), transform)
            };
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
        "scene.curve_set" => {
            let component = scene
                .component_mut(super::project_adapter::target_component(&request.target)?)
                .ok_or_else(|| invalid("missing Curve component"))?;
            let old = ParametricCurve::from_component(&component.kind)
                .ok_or_else(|| invalid("target is not a Curve"))?;
            let value: ParametricCurve = payload(request, "scene.curve", 262144)?;
            validate_curve_replacement(&old, &value)?;
            component.kind = value.into_component();
        }
        "scene.curve_edit" => {
            let component = scene
                .component_mut(super::project_adapter::target_component(&request.target)?)
                .ok_or_else(|| invalid("missing Curve component"))?;
            let old = ParametricCurve::from_component(&component.kind)
                .ok_or_else(|| invalid("target is not a Curve"))?;
            let edit: CurveEditCommand = payload(request, "scene.curve_edit", 65536)?;
            let mut next = old.clone();
            apply_curve_edit(&mut next, edit, ids)?;
            validate_curve_replacement(&old, &next)?;
            component.kind = next.into_component();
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
        SceneComponentKind::Curve(c) => {
            if c.use_path {
                "Path"
            } else {
                match c.splines.first().map(|s| s.spline_type) {
                    Some(SplineType::Bezier) => "Bezier Curve",
                    Some(SplineType::Nurbs) => "NURBS Curve",
                    Some(SplineType::Poly) => "Poly Curve",
                    None => "Curve",
                }
            }
        }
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
    } else {
        let curve = ParametricCurve::from_component(kind)?;
        values.insert(
            name("scene.curve"),
            SemanticProperty {
                value: SemanticValue::Text(serde_json::to_string(&curve).expect("validated curve")),
                mutable: true,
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
        match curve.splines.first().map(|s| s.spline_type) {
            Some(SplineType::Bezier) => "scene.component.curve.bezier",
            Some(SplineType::Poly) => "scene.component.curve.poly",
            _ => "scene.component.curve.nurbs",
        }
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
        SceneComponentKind::Curve(value) => value.surface.clone(),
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
