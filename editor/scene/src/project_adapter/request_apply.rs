//! 场景语义动作请求应用、实体/组件构造、光照相机参数解析与资源槽位写入。

use super::*;

pub(super) struct ConfirmedSceneIds {
    namespace: cell_id::NamespacedIdGenerator,
    scope: String,
    ordinal: u64,
}
impl ConfirmedSceneIds {
    pub(super) fn new(asset: AssetId, revision: u64, request: &SemanticActionRequest) -> Self {
        Self {
            namespace: cell_id::NamespacedIdGenerator::new(*request.request_id.as_raw()),
            scope: format!(
                "scene/confirmed/{asset}/{revision}/{}/{}",
                request.operation,
                serde_json::to_string(&request.target).expect("typed scene target")
            ),
            ordinal: 0,
        }
    }
}
impl cell_id::IdGenerator for ConfirmedSceneIds {
    fn next_raw(&mut self) -> cell_id::CellId {
        let ordinal = self.ordinal;
        self.ordinal = self
            .ordinal
            .checked_add(1)
            .expect("scene domain allocation budget");
        self.namespace
            .derive_raw(format!("{}/{ordinal}", self.scope))
    }
}

pub(super) fn apply_request(
    scene: &mut SceneDocument,
    asset: AssetId,
    revision: u64,
    request: &SemanticActionRequest,
    is_prefab: bool,
) -> Result<(), ProjectCommandError> {
    // 正式语义请求在重新准备、确认和冷恢复时必须分配同一批局部身份。
    // request 与 owner／基线共同限定命名空间，后续新请求不会复活已删除对象。
    let mut ids = ConfirmedSceneIds::new(asset, revision, request);
    match request.operation.as_str() {
        "scene.effect_instantiate" => {
            let parent = target_parent(&request.target)?;
            let effect = argument_asset(request, "scene.effect_asset")?;
            let instance_name = request
                .arguments
                .get(&name("scene.name"))
                .map(text)
                .transpose()?
                .unwrap_or("Effect Instance");
            let anchor_values = match argument(request, "scene.effect_anchors")? {
                SemanticValue::List(values) if !values.is_empty() && values.len() <= 16 => values,
                _ => return Err(invalid("Effect requires between 1 and 16 anchors")),
            };
            let entity = scene
                .create_entity(&mut ids, parent, instance_name)
                .map_err(adapter_error)?;
            let transform = scene
                .entity(entity)
                .and_then(|entity| {
                    entity.components.iter().copied().find(|component| {
                        scene.component(*component).is_some_and(|component| {
                            matches!(component.kind, SceneComponentKind::Transform(_))
                        })
                    })
                })
                .ok_or_else(|| invalid("Effect entity Transform absent"))?;
            let mut anchors = BTreeMap::new();
            for value in anchor_values {
                let id =
                    cell_3d::asset::LocalId::new(text(value)?.to_owned()).map_err(adapter_error)?;
                if anchors
                    .insert(
                        id,
                        cell_3d::document::EffectAnchorBinding {
                            target: if is_prefab {
                                cell_3d::document::EffectTarget::PrefabLocal {
                                    entity,
                                    component: transform,
                                    model_node: None,
                                }
                            } else {
                                cell_3d::document::EffectTarget::Scene {
                                    scene: asset,
                                    entity,
                                    component: transform,
                                    instance_path: vec![],
                                    model_node: None,
                                }
                            },
                            offset: SceneTransform::default(),
                        },
                    )
                    .is_some()
                {
                    return Err(invalid("Effect anchor IDs must be unique"));
                }
            }
            let binding = cell_3d::document::EffectComponent {
                effect: cell_3d::asset::AssetRef {
                    asset: effect,
                    revision: None,
                },
                enabled: true,
                seed_override: None,
                tint: [1.0; 4],
                intensity: 1.0,
                anchors,
                clock: cell_3d::document::EffectClockBinding::Scene {
                    group: cell_3d::asset::LocalId::new("scene")
                        .expect("static Effect clock group"),
                },
                clip_phase_maps: vec![],
                phase_offset_ticks: 0,
            };
            binding.validate().map_err(adapter_error)?;
            scene
                .add_component(&mut ids, entity, SceneComponentKind::Effect(binding))
                .map_err(adapter_error)?;
        }
        "scene.gaussian_instantiate" => {
            let parent = target_parent(&request.target)?;
            let source = argument_asset(request, "scene.gaussian")?;
            let instance_name = request
                .arguments
                .get(&name("scene.name"))
                .map(text)
                .transpose()?
                .unwrap_or("Gaussian Instance");
            scene
                .instantiate_gaussian(&mut ids, parent, source, instance_name)
                .map_err(adapter_error)?;
        }
        "scene.effect_add" | "scene.effect_set" => {
            let payload = argument_text(request, "scene.effect")?;
            if payload.len() > 65536 {
                return Err(invalid("effect binding exceeds 64 KiB"));
            }
            let effect: cell_3d::document::EffectComponent =
                serde_json::from_str(payload).map_err(adapter_error)?;
            effect.validate().map_err(adapter_error)?;
            if request.operation.as_str() == "scene.effect_add" {
                scene
                    .add_component(
                        &mut ids,
                        target_entity(&request.target)?,
                        SceneComponentKind::Effect(effect),
                    )
                    .map_err(adapter_error)?;
            } else {
                let component = scene
                    .component_mut(target_component(&request.target)?)
                    .ok_or_else(|| invalid("missing Effect component"))?;
                if !matches!(component.kind, SceneComponentKind::Effect(_)) {
                    return Err(invalid("target is not an Effect component"));
                }
                component.kind = SceneComponentKind::Effect(effect);
            }
        }

        "scene.parametric_mesh_create"
        | "scene.parametric_mesh_set"
        | "scene.curve_create"
        | "scene.curve_set"
        | "scene.curve_edit" => {
            crate::parametric_editing::apply(scene, request, &mut ids)?;
        }
        "scene.ui_surface_add" | "scene.ui_surface_set" => {
            crate::ui_surface_editing::apply(scene, request, &mut ids)?;
        }
        "scene.audio_source_create"
        | "scene.audio_source_add"
        | "scene.audio_source_set"
        | "scene.audio_listener_add"
        | "scene.audio_listener_set"
        | "scene.audio_listener_main_set" => {
            crate::audio_editing::apply(scene, request, &mut ids)?;
        }
        "scene.camera_controller_add"
        | "scene.camera_controller_set"
        | "scene.camera_controller_replace"
        | "scene.camera_controller_remove" => {
            crate::camera_controller_editing::apply(scene, request, &mut ids)?;
        }
        "scene.light_create" => {
            let light = light_from_request(request)?;
            let initial_transform = initial_transform_from_request(request)?;
            let entity = scene
                .create_entity(
                    &mut ids,
                    target_parent(&request.target)?,
                    argument_text(request, "scene.name")?,
                )
                .map_err(adapter_error)?;
            if let Some(transform) = initial_transform {
                scene
                    .set_transform(entity, transform)
                    .map_err(adapter_error)?;
            }
            let kind = match light {
                cell_3d::light::PunctualLight::Directional {
                    color_linear,
                    illuminance_lux,
                } => SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
                    color_linear,
                    illuminance_lux,
                }),
                cell_3d::light::PunctualLight::Point {
                    color_linear,
                    intensity_candela,
                    range_meters,
                } => SceneComponentKind::PointLight(cell_3d::light::PointLight {
                    color_linear,
                    intensity_candela,
                    range_meters,
                }),
                cell_3d::light::PunctualLight::Spot {
                    color_linear,
                    intensity_candela,
                    range_meters,
                    inner_cone_angle_rad,
                    outer_cone_angle_rad,
                } => SceneComponentKind::SpotLight(cell_3d::light::SpotLight {
                    color_linear,
                    intensity_candela,
                    range_meters,
                    inner_cone_angle_rad,
                    outer_cone_angle_rad,
                }),
            };
            scene
                .add_component(&mut ids, entity, kind)
                .map_err(adapter_error)?;
        }
        "scene.camera_add" => {
            scene
                .add_component(
                    &mut ids,
                    target_entity(&request.target)?,
                    camera_from_request(request)?.into_component(),
                )
                .map_err(adapter_error)?;
        }
        "scene.area_light_create" | "scene.camera_create" | "scene.controlled_camera_create" => {
            let controller = if request.operation.as_str() == "scene.controlled_camera_create" {
                Some(crate::camera_controller_editing::config(request)?)
            } else {
                None
            };
            let kind = if request.operation.as_str() == "scene.area_light_create" {
                SceneComponentKind::AreaLight(area_light_from_request(request)?)
            } else {
                camera_from_request(request)?.into_component()
            };
            let transform = initial_transform_from_request(request)?.unwrap_or_default();
            let entity = scene
                .create_entity(
                    &mut ids,
                    target_parent(&request.target)?,
                    argument_text(request, "scene.name")?,
                )
                .map_err(adapter_error)?;
            scene
                .set_transform(entity, transform)
                .map_err(adapter_error)?;
            scene
                .add_component(&mut ids, entity, kind)
                .map_err(adapter_error)?;
            if let Some(controller) = controller {
                scene
                    .add_component(&mut ids, entity, controller.into_component())
                    .map_err(adapter_error)?;
            }
        }
        "scene.area_light_set" | "scene.camera_set" => {
            let component = scene
                .component_mut(target_component(&request.target)?)
                .ok_or_else(|| invalid("missing author component"))?;
            let kind = if request.operation.as_str() == "scene.area_light_set" {
                if !matches!(component.kind, SceneComponentKind::AreaLight(_)) {
                    return Err(invalid("target is not an AreaLight"));
                }
                SceneComponentKind::AreaLight(area_light_from_request(request)?)
            } else {
                if !matches!(component.kind, SceneComponentKind::Camera { .. }) {
                    return Err(invalid("target is not a Camera"));
                }
                camera_from_request(request)?.into_component()
            };
            component.kind = kind;
        }
        "scene.camera_main_set" => {
            let camera = match request.arguments.get(&name("scene.main_camera")) {
                Some(SemanticValue::Null) => None,
                Some(SemanticValue::Text(value)) => Some(
                    value
                        .parse()
                        .map_err(|_| invalid("invalid Camera component ID"))?,
                ),
                _ => return Err(invalid("main camera must be a Camera component ID or null")),
            };
            scene.set_main_camera(camera).map_err(adapter_error)?;
        }
        "scene.light_set" => {
            let component = scene
                .component_mut(target_component(&request.target)?)
                .ok_or_else(|| invalid("missing light"))?;
            let new_light = light_from_request(request)?;
            let compatible = match (&component.kind, &new_light) {
                (
                    SceneComponentKind::PointLight(_),
                    cell_3d::light::PunctualLight::Point { .. },
                )
                | (
                    SceneComponentKind::DirectionalLight(_),
                    cell_3d::light::PunctualLight::Directional { .. },
                )
                | (SceneComponentKind::SpotLight(_), cell_3d::light::PunctualLight::Spot { .. }) => {
                    request.operation.as_str() == "scene.light_set"
                }
                _ => false,
            };
            if !compatible {
                return Err(invalid("light action does not match the component type"));
            }
            component.kind = match new_light {
                cell_3d::light::PunctualLight::Directional {
                    color_linear,
                    illuminance_lux,
                } => SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
                    color_linear,
                    illuminance_lux,
                }),
                cell_3d::light::PunctualLight::Point {
                    color_linear,
                    intensity_candela,
                    range_meters,
                } => SceneComponentKind::PointLight(cell_3d::light::PointLight {
                    color_linear,
                    intensity_candela,
                    range_meters,
                }),
                cell_3d::light::PunctualLight::Spot {
                    color_linear,
                    intensity_candela,
                    range_meters,
                    inner_cone_angle_rad,
                    outer_cone_angle_rad,
                } => SceneComponentKind::SpotLight(cell_3d::light::SpotLight {
                    color_linear,
                    intensity_candela,
                    range_meters,
                    inner_cone_angle_rad,
                    outer_cone_angle_rad,
                }),
            };
        }
        "scene.entity_create" => {
            let parent = target_parent(&request.target)?;
            let entity_name = argument_text(request, "scene.name")?;
            scene
                .create_entity(&mut ids, parent, entity_name)
                .map_err(adapter_error)?;
        }
        "scene.entity_delete" => {
            crate::fragment::delete_scene_entities(scene, &[target_entity(&request.target)?])?;
        }
        "scene.entities_delete" => {
            crate::fragment::delete_scene_entities(scene, &argument_entities(request)?)?;
        }
        "scene.entities_clone" => {
            crate::fragment::duplicate_scene_entities(
                scene,
                &argument_entities(request)?,
                &mut ids,
            )?;
        }
        "scene.fragment_paste" => {
            crate::fragment::paste_scene_fragment(
                scene,
                asset,
                argument_text(request, "scene.fragment")?,
                target_parent(&request.target)?,
                &mut ids,
            )?;
        }
        "scene.entity_rename" => {
            let entity = target_entity(&request.target)?;
            let name = argument_text(request, "scene.name")?.trim();
            if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                return Err(invalid("scene entity name is invalid"));
            }
            scene
                .entities
                .get_mut(&entity)
                .ok_or_else(|| invalid("scene entity does not exist"))?
                .name = name.into();
        }
        "scene.section_plane_set" => {
            let plane = match argument(request, "scene.section_plane")? {
                SemanticValue::Null => None,
                SemanticValue::Text(json) if json.len() <= 1024 => {
                    let plane: cell_3d::document::SceneSectionPlane =
                        serde_json::from_str(json).map_err(adapter_error)?;
                    plane.validate().map_err(adapter_error)?;
                    Some(plane)
                }
                _ => {
                    return Err(invalid(
                        "scene.section_plane must be complete bounded JSON or null",
                    ));
                }
            };
            scene
                .entities
                .get_mut(&target_entity(&request.target)?)
                .ok_or_else(|| invalid("Scene entity does not exist"))?
                .section_plane = plane;
        }
        "scene.entity_active_set" => {
            let active = boolean(argument(request, "scene.active")?)?;
            scene
                .entities
                .get_mut(&target_entity(&request.target)?)
                .ok_or_else(|| invalid("Scene entity does not exist"))?
                .active = active;
        }
        "scene.entities_active_set" => {
            let entities = argument_entities(request)?;
            let active = boolean(argument(request, "scene.active")?)?;
            for &entity in &entities {
                if !scene.entities.contains_key(&entity) {
                    return Err(invalid("Scene entity does not exist"));
                }
            }
            for entity in entities {
                scene.entities.get_mut(&entity).unwrap().active = active;
            }
        }
        "scene.entity_clone" => {
            crate::fragment::duplicate_scene_entities(
                scene,
                &[target_entity(&request.target)?],
                &mut ids,
            )?;
        }
        "scene.entity_reparent" => {
            let entity = target_entity(&request.target)?;
            let parent = match request.arguments.get(&name("scene.parent")) {
                Some(SemanticValue::Reference(reference)) => Some(target_entity(reference)?),
                Some(SemanticValue::Null) | None => None,
                _ => return Err(invalid("scene.parent must be an entity reference or null")),
            };
            let index = argument_integer(request, "scene.index")?.max(0) as usize;
            scene
                .reparent(entity, parent, index)
                .map_err(adapter_error)?;
        }
        "scene.entities_reparent" => {
            let entities = argument_entities(request)?;
            let parent = match request.arguments.get(&name("scene.parent")) {
                Some(SemanticValue::Reference(reference)) => Some(target_entity(reference)?),
                Some(SemanticValue::Null) | None => None,
                _ => return Err(invalid("scene.parent must be an entity reference or null")),
            };
            let index = argument_integer(request, "scene.index")?.max(0) as usize;
            reparent_scene_entities(scene, &entities, parent, index)?;
        }
        "scene.entity_reorder" => {
            scene
                .reorder(
                    target_entity(&request.target)?,
                    argument_integer(request, "scene.index")?.max(0) as usize,
                )
                .map_err(adapter_error)?;
        }
        "scene.transform_set" => {
            let entity = target_entity(&request.target)?;
            let transform = SceneTransform {
                translation: [
                    argument_number(request, "scene.translation_x")?,
                    argument_number(request, "scene.translation_y")?,
                    argument_number(request, "scene.translation_z")?,
                ],
                rotation: [
                    argument_number(request, "scene.rotation_x")?,
                    argument_number(request, "scene.rotation_y")?,
                    argument_number(request, "scene.rotation_z")?,
                    argument_number(request, "scene.rotation_w")?,
                ],
                scale: [
                    argument_number(request, "scene.scale_x")?,
                    argument_number(request, "scene.scale_y")?,
                    argument_number(request, "scene.scale_z")?,
                ],
            };
            scene
                .set_transform(entity, transform)
                .map_err(adapter_error)?;
        }
        "scene.transforms_set" => {
            let payload = argument_text(request, "scene.transforms")?;
            if payload.len() > 2 * 1024 * 1024 {
                return Err(invalid("scene.transforms exceeds 2 MiB budget"));
            }
            let entries: Vec<(SceneEntityId, SceneTransform)> =
                serde_json::from_str(payload).map_err(adapter_error)?;
            if entries.is_empty() || entries.len() > 8192 {
                return Err(invalid("scene.transforms requires between 1 and 8192 entries"));
            }
            let mut seen = std::collections::BTreeSet::new();
            for &(entity, transform) in &entries {
                if !seen.insert(entity) {
                    return Err(invalid("duplicate entity in scene.transforms"));
                }
                if !scene.entities.contains_key(&entity) {
                    return Err(invalid("Scene entity does not exist"));
                }
                transform.validate().map_err(adapter_error)?;
            }
            for (entity, transform) in entries {
                scene
                    .set_transform(entity, transform)
                    .map_err(adapter_error)?;
            }
        }
        "scene.component_add" => {
            let entity = target_entity(&request.target)?;
            let kind = component_from_request(request)?;
            scene
                .add_component(&mut ids, entity, kind)
                .map_err(adapter_error)?;
        }
        "scene.component_remove" => {
            let component = target_component(&request.target)?;
            if !scene.remove_component(component) {
                return Err(invalid("Transform or missing component cannot be removed"));
            }
        }
        "scene.component_property_set" => {
            if scene
                .component(target_component(&request.target)?)
                .is_some_and(|component| {
                    matches!(component.kind, SceneComponentKind::Camera { .. })
                })
            {
                return Err(invalid("Camera optics require scene.camera_set"));
            }
            let component = target_component(&request.target)?;
            let property = argument_text(request, "scene.property_name")?;
            let value = argument(request, "scene.property_value")?;
            set_component_property(
                scene
                    .component_mut(component)
                    .ok_or_else(|| invalid("Scene component does not exist"))?,
                property,
                value,
            )?;
        }
        "scene.prefab_instantiate" => {
            let parent = target_parent(&request.target)?;
            let prefab = argument_asset(request, "scene.prefab")?;
            let instance_name = request
                .arguments
                .get(&name("scene.name"))
                .map(text)
                .transpose()?
                .unwrap_or("Prefab Instance");
            let entity = scene
                .instantiate_prefab(&mut ids, parent, prefab, instance_name)
                .map_err(adapter_error)?;
            let clips = argument_assets(request, "scene.clips")?;
            if !clips.is_empty() {
                scene
                    .add_component(
                        &mut ids,
                        entity,
                        SceneComponentKind::Animator {
                            controller: None,
                            clips,
                            autoplay: true,
                            speed: 1.0,
                        },
                    )
                    .map_err(adapter_error)?;
            }
        }
        "scene.material_binding_set" => {
            crate::material_editing::apply_request(
                scene,
                target_component(&request.target)?,
                request,
            )?;
        }
        "scene.asset_reference_set" => {
            let component = target_component(&request.target)?;
            let slot = argument_text(request, "scene.asset_slot")?;
            let asset = argument_asset(request, "scene.asset")?;
            set_asset_reference(
                scene
                    .component_mut(component)
                    .ok_or_else(|| invalid("Scene component does not exist"))?,
                slot,
                asset,
            )?;
        }
        operation => return Err(invalid(format!("unsupported Scene operation {operation}"))),
    }
    Ok(())
}

pub(super) fn component_from_request(
    request: &SemanticActionRequest,
) -> Result<SceneComponentKind, ProjectCommandError> {
    Ok(match argument_text(request, "scene.component_kind")? {
        "mesh_renderer" => SceneComponentKind::MeshRenderer {
            model: argument_asset(request, "scene.model")?,
            material_bindings: Vec::new(),
            cast_shadows: true,
            receive_shadows: true,
        },
        "skinned_mesh_renderer" => SceneComponentKind::SkinnedMeshRenderer {
            model: argument_asset(request, "scene.model")?,
            skin: None,
        },
        "animator" => SceneComponentKind::Animator {
            controller: request
                .arguments
                .get(&name("scene.controller"))
                .map(asset)
                .transpose()?,
            clips: argument_assets(request, "scene.clips")?,
            autoplay: true,
            speed: 1.0,
        },
        "camera" => SceneComponentKind::Camera {
            projection: CameraProjection::Perspective,
            field_of_view: 60.0,
            orthographic_height: cell_3d::document::default_orthographic_height(),
            near: 0.1,
            far: 1_000.0,
        },

        custom if custom.starts_with("custom.") => SceneComponentKind::Custom {
            type_name: custom.to_owned(),
            properties: BTreeMap::new(),
        },
        value => return Err(invalid(format!("unknown Scene component kind {value}"))),
    })
}

pub(super) fn light_from_request(
    request: &SemanticActionRequest,
) -> Result<cell_3d::light::PunctualLight, ProjectCommandError> {
    use cell_3d::light::PunctualLight;
    let color_linear = [
        argument_number(request, "scene.color_r")?,
        argument_number(request, "scene.color_g")?,
        argument_number(request, "scene.color_b")?,
    ];
    let intensity = argument_number(request, "scene.intensity")?;
    let range = request
        .arguments
        .get(&name("scene.range_meters"))
        .map(number)
        .transpose()?;
    let light = match argument_text(request, "scene.light_type")? {
        "directional" if range.is_none() => PunctualLight::Directional {
            color_linear,
            illuminance_lux: intensity,
        },
        "point" => PunctualLight::Point {
            color_linear,
            intensity_candela: intensity,
            range_meters: range,
        },
        "spot" => PunctualLight::Spot {
            color_linear,
            intensity_candela: intensity,
            range_meters: range,
            inner_cone_angle_rad: argument_number(request, "scene.inner_cone_angle_rad")?,
            outer_cone_angle_rad: argument_number(request, "scene.outer_cone_angle_rad")?,
        },
        _ => {
            return Err(invalid(
                "light type must be directional (without range), point or spot",
            ));
        }
    };
    light.validate().map_err(adapter_error)?;
    Ok(light)
}
pub(crate) fn light_arguments(
    light: &cell_3d::light::PunctualLight,
) -> BTreeMap<SemanticName, SemanticValue> {
    use cell_3d::light::PunctualLight;
    let [r, g, b] = light.color();
    let mut args = BTreeMap::from([
        (
            name("scene.light_type"),
            SemanticValue::Text(
                match light {
                    PunctualLight::Directional { .. } => "directional",
                    PunctualLight::Point { .. } => "point",
                    PunctualLight::Spot { .. } => "spot",
                }
                .into(),
            ),
        ),
        (name("scene.color_r"), SemanticValue::Number(r)),
        (name("scene.color_g"), SemanticValue::Number(g)),
        (name("scene.color_b"), SemanticValue::Number(b)),
        (
            name("scene.intensity"),
            SemanticValue::Number(light.intensity()),
        ),
    ]);
    if let PunctualLight::Point {
        range_meters: Some(range),
        ..
    }
    | PunctualLight::Spot {
        range_meters: Some(range),
        ..
    } = light
    {
        args.insert(name("scene.range_meters"), SemanticValue::Number(*range));
    }
    if let PunctualLight::Spot {
        inner_cone_angle_rad,
        outer_cone_angle_rad,
        ..
    } = light
    {
        args.insert(
            name("scene.inner_cone_angle_rad"),
            SemanticValue::Number(*inner_cone_angle_rad),
        );
        args.insert(
            name("scene.outer_cone_angle_rad"),
            SemanticValue::Number(*outer_cone_angle_rad),
        );
    }
    args
}

pub(super) fn bounded_json_argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    let payload = argument_text(request, key)?;
    if payload.len() > 4096 {
        return Err(invalid(format!("{key} exceeds the 4 KiB parameter budget")));
    }
    Ok(payload)
}

pub(super) fn area_light_from_request(
    request: &SemanticActionRequest,
) -> Result<cell_3d::light::AreaLight, ProjectCommandError> {
    let value = serde_json::from_str::<cell_3d::light::AreaLight>(bounded_json_argument(
        request,
        "scene.area_light",
    )?)
    .map_err(adapter_error)?;
    value.validate().map_err(adapter_error)?;
    Ok(value)
}

pub(super) fn camera_from_request(
    request: &SemanticActionRequest,
) -> Result<cell_3d::document::SceneCamera, ProjectCommandError> {
    let value = serde_json::from_str::<cell_3d::document::SceneCamera>(bounded_json_argument(
        request,
        "scene.camera",
    )?)
    .map_err(adapter_error)?;
    value.validate().map_err(adapter_error)?;
    Ok(value)
}

pub(crate) fn initial_transform_from_request(
    request: &SemanticActionRequest,
) -> Result<Option<SceneTransform>, ProjectCommandError> {
    let Some(_) = request.arguments.get(&name("scene.initial_transform")) else {
        return Ok(None);
    };
    let value = serde_json::from_str::<SceneTransform>(bounded_json_argument(
        request,
        "scene.initial_transform",
    )?)
    .map_err(adapter_error)?;
    value.validate().map_err(adapter_error)?;
    Ok(Some(value))
}

pub(super) fn set_component_property(
    component: &mut SceneComponent,
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    match &mut component.kind {
        SceneComponentKind::Animator {
            autoplay, speed, ..
        } => match property {
            "autoplay" => *autoplay = boolean(value)?,
            "speed" => *speed = number(value)?,
            _ => return Err(invalid(format!("unsupported Animator property {property}"))),
        },
        SceneComponentKind::Camera {
            field_of_view,
            near,
            far,
            ..
        } => match property {
            "field_of_view" => *field_of_view = number(value)?,
            "near" => *near = number(value)?,
            "far" => *far = number(value)?,
            _ => return Err(invalid(format!("unsupported Camera property {property}"))),
        },

        SceneComponentKind::Custom { properties, .. } => {
            properties.insert(property.into(), scene_value(value)?);
        }
        _ => return Err(invalid("component properties use a typed Scene action")),
    }
    Ok(())
}

pub(super) fn set_asset_reference(
    component: &mut SceneComponent,
    slot: &str,
    asset: AssetId,
) -> Result<(), ProjectCommandError> {
    asset_slots::set(component, slot, asset)
}

pub(crate) fn reparent_scene_entities(
    scene: &mut SceneDocument,
    entities: &[SceneEntityId],
    parent: Option<SceneEntityId>,
    base_index: usize,
) -> Result<(), ProjectCommandError> {
    let roots = crate::scene_selection_roots(scene, entities)?;
    if let Some(parent_id) = parent
        && !scene.entities.contains_key(&parent_id)
    {
        return Err(invalid("target parent entity does not exist"));
    }
    let mut candidate = scene.clone();
    let mut next_index = base_index;
    for entity in roots {
        let old_parent = candidate
            .entity(entity)
            .ok_or_else(|| invalid("Scene entity does not exist"))?
            .parent;
        let insert_at = if old_parent == parent {
            let siblings = match parent {
                Some(parent_id) => candidate
                    .entity(parent_id)
                    .map(|p| p.children.as_slice())
                    .unwrap_or(&[]),
                None => candidate.roots.as_slice(),
            };
            if siblings
                .iter()
                .position(|id| *id == entity)
                .is_some_and(|old_idx| old_idx < next_index)
            {
                next_index.saturating_sub(1)
            } else {
                next_index
            }
        } else {
            next_index
        };
        candidate
            .reparent(entity, parent, insert_at)
            .map_err(adapter_error)?;
        let dest_siblings = match parent {
            Some(parent_id) => candidate
                .entity(parent_id)
                .map(|p| p.children.as_slice())
                .unwrap_or(&[]),
            None => candidate.roots.as_slice(),
        };
        if let Some(actual_pos) = dest_siblings.iter().position(|id| *id == entity) {
            next_index = actual_pos + 1;
        }
    }
    candidate.validate().map_err(adapter_error)?;
    *scene = candidate;
    Ok(())
}
