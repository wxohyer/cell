//! Read-only Scene Inspector summaries from the authorized resource snapshot.
use cell_3d::{
    document::{
        CameraProjection, EffectClockBinding, LightKind, SceneComponent, SceneComponentKind,
    },
    light::PunctualLight,
};
use scene_editor::SceneResourceSnapshot;

/// The formal type name of one authored component instance.
pub fn component_name(kind: &SceneComponentKind) -> &str {
    if let Some(name) = crate::inspector_parametric::component_name(kind) {
        return name;
    }
    match kind {
        SceneComponentKind::Transform(_) => "Transform",
        SceneComponentKind::Effect(_) => "Effect",
        SceneComponentKind::MeshRenderer { .. } => "MeshRenderer",
        SceneComponentKind::SkinnedMeshRenderer { .. } => "SkinnedMeshRenderer",
        SceneComponentKind::GaussianRenderer { .. } => "GaussianRenderer",
        SceneComponentKind::Animator { .. } => "Animator",
        SceneComponentKind::Camera { .. } => "相机（Camera）",
        SceneComponentKind::PointLight(_) => "点光源（PointLight）",
        SceneComponentKind::DirectionalLight(_) => "太阳光（DirectionalLight）",
        SceneComponentKind::SpotLight(_) => "聚光灯（SpotLight）",
        SceneComponentKind::AreaLight(_) => "面光源（AreaLight）",
        SceneComponentKind::PunctualLight { .. } => "PunctualLight",
        SceneComponentKind::Light { .. } => "Light",
        SceneComponentKind::PrefabInstance { .. } => "PrefabInstance",
        SceneComponentKind::Custom { type_name, .. } if !type_name.trim().is_empty() => type_name,
        SceneComponentKind::Custom { .. } => "Custom",
        _ => unreachable!("parametric component handled above"),
    }
}

/// Read-only fields of this component, never an aggregate of its owning entity.
/// Transform has a dedicated editor and therefore contributes no fallback text.
pub fn component_summary(snapshot: &SceneResourceSnapshot, component: &SceneComponent) -> String {
    let yes_no = |value| if value { "是" } else { "否" };
    match &component.kind {
        kind if crate::inspector_parametric::is_parametric(kind) => String::new(),
        SceneComponentKind::Transform(_) => String::new(),
        SceneComponentKind::MeshRenderer {
            model,
            materials,
            material_bindings,
            cast_shadows,
            receive_shadows,
        } => format!(
            "{}\n材质引用：{} · 槽覆盖：{}\n投射阴影：{} · 接收阴影：{}",
            model_component_summary(snapshot, *model),
            materials.len(),
            material_bindings.len(),
            yes_no(*cast_shadows),
            yes_no(*receive_shadows),
        ),
        SceneComponentKind::SkinnedMeshRenderer {
            model,
            materials,
            skin,
        } => format!(
            "{}\n材质引用：{}\n蒙皮：{}",
            model_component_summary(snapshot, *model),
            materials.len(),
            skin.as_deref().unwrap_or("未指定"),
        ),
        SceneComponentKind::GaussianRenderer { source } => {
            let resource = snapshot
                .resources
                .gaussians
                .get(source)
                .and_then(|version| snapshot.gaussians.get(version));
            let data = resource.map_or_else(
                || "高斯数据：等待资源就绪".into(),
                |cloud| {
                    format!(
                        "高斯数量：{} · 球谐阶数：{}",
                        cloud.len(),
                        cloud.sh_degree()
                    )
                },
            );
            format!("来源：{}\n{data}", short_id(source))
        }
        SceneComponentKind::Animator {
            controller,
            clips,
            autoplay,
            speed,
        } => format!(
            "控制器：{}\n动画片段：{}\n自动播放：{} · 速度：{}",
            controller.map_or_else(|| "未指定".into(), short_id),
            clips.len(),
            yes_no(*autoplay),
            speed,
        ),
        SceneComponentKind::Camera {
            projection,
            field_of_view,
            orthographic_height,
            near,
            far,
        } => format!(
            "投影：{}\n{}\n近裁剪：{} m · 远裁剪：{} m",
            match projection {
                CameraProjection::Perspective => "透视",
                CameraProjection::Orthographic => "正交",
            },
            match projection {
                CameraProjection::Perspective => format!("垂直视场角：{field_of_view}°"),
                CameraProjection::Orthographic => format!("正交高度：{orthographic_height} m"),
            },
            near,
            far,
        ),
        SceneComponentKind::PointLight(light) => format!(
            "线性颜色：{}\n光强：{} cd\n范围：{}",
            color_text(&light.color_linear),
            light.intensity_candela,
            light.range_meters.map_or_else(|| "未限制".into(), |range| format!("{range} m")),
        ),
        SceneComponentKind::DirectionalLight(light) => format!(
            "线性颜色：{}\n照度：{} lx",
            color_text(&light.color_linear),
            light.illuminance_lux,
        ),
        SceneComponentKind::SpotLight(light) => format!(
            "线性颜色：{}\n光强：{} cd\n范围：{}\n内锥角：{}° · 外锥角：{}°",
            color_text(&light.color_linear),
            light.intensity_candela,
            light.range_meters.map_or_else(|| "未限制".into(), |range| format!("{range} m")),
            light.inner_cone_angle_rad.to_degrees() * 2.0,
            light.outer_cone_angle_rad.to_degrees() * 2.0,
        ),
        SceneComponentKind::AreaLight(light) => format!(
            "线性颜色：{}\n光通量：{} lm\n尺寸：{} × {} m · 单面 -Z",
            color_text(&light.color_linear),
            light.luminous_flux_lm,
            light.width_meters,
            light.height_meters,
        ),
        SceneComponentKind::PunctualLight { light } => match light {
            PunctualLight::Directional {
                color_linear,
                illuminance_lux,
            } => format!(
                "类型：方向光\n线性颜色：{}\n照度：{} lx",
                color_text(color_linear),
                illuminance_lux,
            ),
            PunctualLight::Point {
                color_linear,
                intensity_candela,
                range_meters,
            } => format!(
                "类型：点光\n线性颜色：{}\n光强：{} cd\n范围：{}",
                color_text(color_linear),
                intensity_candela,
                range_meters.map_or_else(|| "未限制".into(), |range| format!("{range} m")),
            ),
            PunctualLight::Spot {
                color_linear,
                intensity_candela,
                range_meters,
                inner_cone_angle_rad,
                outer_cone_angle_rad,
            } => format!(
                "类型：聚光\n线性颜色：{}\n光强：{} cd\n范围：{}\n内锥角：{}° · 外锥角：{}°",
                color_text(color_linear),
                intensity_candela,
                range_meters.map_or_else(|| "未限制".into(), |range| format!("{range} m")),
                inner_cone_angle_rad.to_degrees() * 2.0,
                outer_cone_angle_rad.to_degrees() * 2.0,
            ),
        },
        SceneComponentKind::Light {
            kind,
            color,
            intensity,
            range,
        } => format!(
            "类型：{}\n颜色：{}\n强度：{} · 范围：{}",
            match kind {
                LightKind::Directional => "方向光",
                LightKind::Point => "点光",
                LightKind::Spot => "聚光",
            },
            color_text(color),
            intensity,
            range,
        ),
        SceneComponentKind::PrefabInstance {
            prefab,
            instance,
            local_to_entity,
            overrides,
            material_bindings,
        } => format!(
            "Prefab：{}\n实例：{}\n对象映射：{} · 属性覆盖：{}\n材质覆盖：{} · 渲染图元：{}",
            short_id(prefab),
            short_id(instance),
            local_to_entity.len(),
            overrides.len(),
            material_bindings.len(),
            snapshot.projection.draws.iter().filter(|draw| matches!(draw.entity,
                cell_3d::projection::ProjectedEntityId::Prefab { instance: id, .. } if id == *instance)).count(),
        ),
        SceneComponentKind::Effect(effect) => {
            let version = effect.effect.revision.map_or_else(
                || "随资源更新".into(),
                |revision| format!("固定版本 {}", short_id(revision)),
            );
            let clock = match &effect.clock {
                EffectClockBinding::Scene { group } => format!("场景组 {}", group.as_str()),
                EffectClockBinding::Animator { target } => {
                    format!("动画组件 {}", short_id(target.component()))
                }
            };
            format!(
                "特效：{} · {}\n启用：{} · 强度：{}\n色调：{}\n随机种子：{}\n锚点：{}\n时钟：{}\n片段映射：{} · 相位偏移：{} tick",
                short_id(effect.effect.asset),
                version,
                yes_no(effect.enabled),
                effect.intensity,
                effect
                    .tint
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" / "),
                effect
                    .seed_override
                    .map_or_else(|| "使用特效默认值".into(), |seed| seed.to_string()),
                effect.anchors.len(),
                clock,
                effect.clip_phase_maps.len(),
                effect.phase_offset_ticks,
            )
        }
        SceneComponentKind::Custom { properties, .. } => {
            format!("自定义属性：{}", properties.len())
        }
        _ => String::new(),
    }
}

fn short_id(value: impl std::fmt::Display) -> String {
    let value = value.to_string();
    let id = value.rsplit(':').next().unwrap_or(&value);
    format!(
        "…{}",
        id.chars()
            .rev()
            .take(8)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>()
    )
}

fn color_text(color: &[f64; 3]) -> String {
    color
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" / ")
}

fn model_component_summary(snapshot: &SceneResourceSnapshot, model: db::AssetId) -> String {
    let data = snapshot.resources.models.get(&model).map_or_else(
        || "模型数据：等待资源就绪".into(),
        |resource| {
            format!(
                "网格：{} · 图元：{}",
                resource.document.meshes.len(),
                resource
                    .document
                    .meshes
                    .iter()
                    .map(|mesh| mesh.primitives.len())
                    .sum::<usize>(),
            )
        },
    );
    format!("模型：{}\n{data}", short_id(model))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{
        asset::{AssetData, AssetDocument},
        document::{SceneDocument, SceneTransform, SceneValue},
        projection::{ResourceVersion, Versioned},
    };
    use cell_id::IdGeneratorExt;
    use std::{collections::BTreeMap, sync::Arc};

    fn snapshot() -> SceneResourceSnapshot {
        let mut ids = cell_id::SystemIdGenerator;
        SceneResourceSnapshot {
            provenance: None,
            project: ids.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            scene_asset: ids.generate(),
            author_revision: 1,
            author_dirty: false,
            scene: SceneDocument::new("Component summaries"),
            resources: Default::default(),
            effects: Default::default(),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations: Default::default(),
            gaussians: Default::default(),
            blocks: Default::default(),
            current_versions: Default::default(),
            projection: Default::default(),
            stats: Default::default(),
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            residency_generation: 0,
            readiness: Default::default(),
        }
    }

    #[test]
    fn sibling_mesh_components_keep_their_own_references_fields_and_readiness() {
        let mut snapshot = snapshot();
        let mut ids = cell_id::SystemIdGenerator;
        let entity = snapshot
            .scene
            .create_entity(&mut ids, None, "Two renderers")
            .unwrap();
        let loaded = ids.generate();
        let pending = ids.generate();
        let first = snapshot
            .scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model: loaded,
                    materials: vec![loaded],
                    material_bindings: vec![],
                    cast_shadows: true,
                    receive_shadows: false,
                },
            )
            .unwrap();
        let second = snapshot
            .scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model: pending,
                    materials: vec![pending, pending],
                    material_bindings: vec![],
                    cast_shadows: false,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let asset: AssetDocument = serde_json::from_str(include_str!(
            "../../../three_d/tests/fixtures/model-v1.json"
        ))
        .unwrap();
        let AssetData::Model(document) = asset.data else {
            panic!("model fixture")
        };
        snapshot.resources.models.insert(
            loaded,
            Arc::new(Versioned {
                version: ResourceVersion {
                    asset: loaded,
                    revision: ids.generate(),
                },
                document,
            }),
        );
        let first_text = component_summary(&snapshot, &snapshot.scene.components[&first]);
        let second_text = component_summary(&snapshot, &snapshot.scene.components[&second]);
        assert!(first_text.contains(&short_id(loaded)));
        assert!(!first_text.contains(&short_id(pending)));
        assert!(first_text.contains("网格：1 · 图元：1"));
        assert!(first_text.contains("材质引用：1"));
        assert!(first_text.contains("投射阴影：是 · 接收阴影：否"));
        assert!(second_text.contains(&short_id(pending)));
        assert!(!second_text.contains(&short_id(loaded)));
        assert!(!second_text.contains("网格：1"));
        assert!(second_text.contains("模型数据：等待资源就绪"));
        assert!(second_text.contains("材质引用：2"));
        assert!(second_text.contains("投射阴影：否 · 接收阴影：是"));
    }

    #[test]
    fn fallback_fields_are_local_and_formal_names_distinguish_light_types() {
        let snapshot = snapshot();
        let mut ids = cell_id::SystemIdGenerator;
        let mut component = SceneComponent {
            id: ids.generate(),
            entity: ids.generate(),
            kind: SceneComponentKind::PunctualLight {
                light: PunctualLight::Point {
                    color_linear: [1., 0.5, 0.25],
                    intensity_candela: 40.,
                    range_meters: Some(12.),
                },
            },
        };
        assert_eq!(component_name(&component.kind), "PunctualLight");
        let physical = component_summary(&snapshot, &component);
        assert!(physical.contains("光强：40 cd"));
        assert!(physical.contains("范围：12 m"));
        component.kind = SceneComponentKind::Light {
            kind: LightKind::Spot,
            color: [0.2; 3],
            intensity: 7.,
            range: 9.,
        };
        assert_eq!(component_name(&component.kind), "Light");
        let legacy = component_summary(&snapshot, &component);
        assert!(legacy.contains("类型：聚光"));
        assert!(legacy.contains("强度：7 · 范围：9"));
        assert!(!legacy.contains("40"));
        assert!(!legacy.contains(" cd"));
        component.kind = SceneComponentKind::Custom {
            type_name: "WeatherEmitter".into(),
            properties: BTreeMap::from([("clouds".into(), SceneValue::Bool(true))]),
        };
        assert_eq!(component_name(&component.kind), "WeatherEmitter");
        assert_eq!(component_summary(&snapshot, &component), "自定义属性：1");
        component.kind = SceneComponentKind::Transform(SceneTransform::default());
        assert_eq!(component_name(&component.kind), "Transform");
        assert!(component_summary(&snapshot, &component).is_empty());
    }
}
