use cell_3d::document::SceneDocument;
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
    let mut schema = ProjectDomainSchema {
        schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
        domain: "cell.scene".parse().unwrap(),
        operations: vec![
            op(
                "scene.gaussian_instantiate",
                parent,
                "Create an entity with a Transform and typed Gaussian renderer in the current Scene format.",
                vec![
                    p(
                        "scene.gaussian",
                        Some(Text),
                        true,
                        "Gaussian source AssetId string",
                    ),
                    p("scene.name", Some(Text), false, "Instance name"),
                ],
            ),
            op(
                "scene.effect_instantiate",
                parent,
                "Create an entity and bind every declared Effect anchor to its Transform.",
                vec![
                    p(
                        "scene.effect_asset",
                        Some(Text),
                        true,
                        "Effect AssetId string",
                    ),
                    p(
                        "scene.effect_anchors",
                        Some(List),
                        true,
                        "Declared Effect anchor IDs",
                    ),
                    p("scene.name", Some(Text), false, "Instance name"),
                ],
            ),
            op(
                "scene.effect_add",
                entity,
                "Add a complete typed Effect binding in the current Scene format.",
                vec![p(
                    "scene.effect",
                    Some(Text),
                    true,
                    "EffectComponent JSON; complete identities and bound resources",
                )],
            ),
            op(
                "scene.effect_set",
                component,
                "Atomically replace a complete typed Effect binding.",
                vec![p(
                    "scene.effect",
                    Some(Text),
                    true,
                    "EffectComponent JSON; complete identities and bound resources",
                )],
            ),
            op(
                "scene.parametric_mesh_create",
                parent,
                "Create Entity, Transform and one versioned parametric Mesh in the current Scene format; Y-up meters, X length/Z width/Y height. Full combination budgets apply.",
                vec![
                    p("scene.name", Some(Text), true, "Name"),
                    p(
                        "scene.parametric_mesh",
                        Some(Text),
                        true,
                        "Complete ParametricMesh JSON; max 64 KiB; finite dimensions and integer subdivision budget",
                    ),
                    p(
                        "scene.initial_transform",
                        Some(Text),
                        true,
                        "Complete SceneTransform JSON",
                    ),
                ],
            ),
            op(
                "scene.parametric_mesh_set",
                component,
                "Replace complete same-type Mesh parameters/surface atomically; exact component owner identity and revision required.",
                vec![p(
                    "scene.parametric_mesh",
                    Some(Text),
                    true,
                    "Complete ParametricMesh JSON; max 64 KiB; unchanged component type",
                )],
            ),
            op(
                "scene.curve_create",
                parent,
                "Create Entity, Transform and Curve component from either a standard preset (`scene.curve_preset`) or complete Curve JSON (`scene.curve`).",
                vec![
                    p("scene.name", Some(Text), true, "Name"),
                    p(
                        "scene.curve_preset",
                        Some(Text),
                        false,
                        "Standard preset: bezier_curve, bezier_circle, nurbs_curve, nurbs_circle, or path (mutually exclusive with scene.curve)",
                    ),
                    p(
                        "scene.curve",
                        Some(Text),
                        false,
                        "Complete Curve JSON; max 256 KiB; max 256 control points, 16384 sampled segments (mutually exclusive with scene.curve_preset)",
                    ),
                    p(
                        "scene.initial_transform",
                        Some(Text),
                        false,
                        "Optional SceneTransform JSON; defaults to identity transform when omitted",
                    ),
                ],
            ),
            op(
                "scene.curve_set",
                component,
                "Replace complete Blender Curve component atomically.",
                vec![p(
                    "scene.curve",
                    Some(Text),
                    true,
                    "Complete Curve JSON; max 256 KiB; finite local meters, positive weights and validated splines",
                )],
            ),
            op(
                "scene.curve_edit",
                component,
                "Apply a granular Blender-aligned curve edit operation to an existing Curve component (translate/rotate/scale points, set_handle, set_handle_type, set_spline_type, toggle_cyclic, switch_direction, subdivide, extrude, duplicate, make_segment, delete_vertices, dissolve_vertices, adjust_tilt, clear_tilt, scale_radius, set_output, set_dimensions, set_resolution, set_path).",
                vec![p(
                    "scene.curve_edit",
                    Some(Text),
                    true,
                    "Tagged JSON edit command with `op` field (e.g. {\"op\":\"subdivide\",\"points\":[...]} or {\"op\":\"set_output\",\"output\":{\"output\":\"tube\",\"radius\":0.05,\"radial_segments\":12,\"cap_ends\":true}}); max 64 KiB",
                )],
            ),
            op(
                "scene.light_create",
                parent,
                "Create one entity, Transform and physical light in one Scene transaction.",
                [
                    vec![
                        p("scene.name", Some(Text), true, "Name"),
                        p(
                            "scene.initial_transform",
                            Some(Text),
                            false,
                            "Complete SceneTransform JSON",
                        ),
                    ],
                    light_parameters(),
                ]
                .concat(),
            ),
            op(
                "scene.area_light_create",
                parent,
                "Create one entity, Transform and rectangular AreaLight.",
                vec![
                    p("scene.name", Some(Text), true, "Name"),
                    p(
                        "scene.area_light",
                        Some(Text),
                        true,
                        "Validated AreaLight JSON, max 4 KiB",
                    ),
                    p(
                        "scene.initial_transform",
                        Some(Text),
                        true,
                        "Complete SceneTransform JSON",
                    ),
                ],
            ),
            op(
                "scene.camera_add",
                entity,
                "Add a Camera with complete optics to an existing entity in one transaction.",
                vec![p(
                    "scene.camera",
                    Some(Text),
                    true,
                    "Validated complete SceneCamera JSON, max 4 KiB",
                )],
            ),
            op(
                "scene.camera_create",
                parent,
                "Create one entity, Transform and Camera.",
                vec![
                    p("scene.name", Some(Text), true, "Name"),
                    p(
                        "scene.camera",
                        Some(Text),
                        true,
                        "Validated SceneCamera JSON, max 4 KiB",
                    ),
                    p(
                        "scene.initial_transform",
                        Some(Text),
                        true,
                        "Complete SceneTransform JSON",
                    ),
                ],
            ),
            op(
                "scene.controlled_camera_create",
                parent,
                "Create Entity, Transform, Camera and a typed controller in one transaction; preserve existing main Camera.",
                vec![
                    p(
                        "scene.camera_controller",
                        Some(Text),
                        true,
                        "Validated complete CameraControllerConfig JSON, max 16 KiB",
                    ),
                    p("scene.name", Some(Text), true, "Name"),
                    p(
                        "scene.camera",
                        Some(Text),
                        true,
                        "Validated SceneCamera JSON, max 4 KiB",
                    ),
                    p(
                        "scene.initial_transform",
                        Some(Text),
                        true,
                        "Complete SceneTransform JSON",
                    ),
                ],
            ),
            op(
                "scene.light_set",
                component,
                "Replace complete physical light parameters atomically.",
                light_parameters(),
            ),
            op(
                "scene.area_light_set",
                component,
                "Replace complete AreaLight parameters atomically.",
                vec![p(
                    "scene.area_light",
                    Some(Text),
                    true,
                    "Validated AreaLight JSON, max 4 KiB",
                )],
            ),
            op(
                "scene.camera_set",
                component,
                "Replace complete Camera optical parameters atomically.",
                vec![p(
                    "scene.camera",
                    Some(Text),
                    true,
                    "Validated SceneCamera JSON, max 4 KiB",
                )],
            ),
            op(
                "scene.camera_main_set",
                &["scene.document"],
                "Set or clear the Scene's exact authored Camera component identity.",
                vec![p(
                    "scene.main_camera",
                    None,
                    true,
                    "Camera SceneComponentId string or null",
                )],
            ),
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
                "scene.entities_delete",
                &["scene.document"],
                "Delete selected outermost author subtrees in one transaction.",
                vec![p(
                    "scene.entities",
                    Some(List),
                    true,
                    "Nonempty list of complete entity references, at most 8192",
                )],
            ),
            op(
                "scene.entities_clone",
                &["scene.document"],
                "Duplicate complete selected author subtrees beside their sources with fresh identities.",
                vec![p(
                    "scene.entities",
                    Some(List),
                    true,
                    "Nonempty list of complete entity references, at most 8192",
                )],
            ),
            op(
                "scene.fragment_paste",
                parent,
                "Insert an immutable Scene author fragment with fresh identities under this parent; one transaction.",
                vec![p(
                    "scene.fragment",
                    Some(Text),
                    true,
                    "Scene fragment v1 JSON, at most 8 MiB and 8192 entities; external entity references require the original Scene",
                )],
            ),
            op(
                "scene.entity_rename",
                entity,
                "Rename an entity without changing its identity or hierarchy.",
                vec![p("scene.name", Some(Text), true, "Nonempty entity name")],
            ),
            op(
                "scene.section_plane_set",
                entity,
                "Set a local section plane for this subtree; null inherits, disabled stops inheritance.",
                vec![p(
                    "scene.section_plane",
                    None,
                    true,
                    "Complete SceneSectionPlane JSON (unit normal, finite offset), at most 1024 bytes, or null",
                )],
            ),
            op(
                "scene.entity_active_set",
                entity,
                "Set the authored entity active flag.",
                vec![p(
                    "scene.active",
                    Some(Bool),
                    true,
                    "Active in Scene and Run",
                )],
            ),
            op(
                "scene.entities_active_set",
                &["scene.document"],
                "Set the authored active flag for multiple entities atomically in one transaction.",
                vec![
                    p(
                        "scene.entities",
                        Some(List),
                        true,
                        "Nonempty list of complete entity references, at most 8192",
                    ),
                    p(
                        "scene.active",
                        Some(Bool),
                        true,
                        "Active in Scene and Run",
                    ),
                ],
            ),
            op(
                "scene.entity_clone",
                entity,
                "Clone a complete entity subtree beside its source with fresh entity, component and instance identities.",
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
                "scene.entities_reparent",
                &["scene.document"],
                "Move selected outermost author subtrees to a parent or root atomically; cycles rejected.",
                vec![
                    p(
                        "scene.entities",
                        Some(List),
                        true,
                        "Nonempty list of complete entity references, at most 8192",
                    ),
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
                "scene.transforms_set",
                &["scene.document"],
                "Set complete Transforms for multiple entities atomically in one transaction.",
                vec![p(
                    "scene.transforms",
                    Some(Text),
                    true,
                    "JSON array of [SceneEntityId, SceneTransform] pairs; 1..=8192 unique entities, max 2 MiB",
                )],
            ),
            op(
                "scene.component_add",
                entity,
                "Renderer requires model; animator accepts controller/clips; camera and custom.<name> have defaults.",
                vec![
                    p(
                        "scene.component_kind",
                        Some(Text),
                        true,
                        "mesh_renderer, skinned_mesh_renderer, animator, camera, custom.<name>",
                    ),
                    p(
                        "scene.model",
                        Some(Text),
                        false,
                        "Required for renderers; typed AssetId string",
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
                "Animator autoplay/speed; Custom key/value.",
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
                    p(
                        "scene.clips",
                        Some(List),
                        false,
                        "Exactly associated imported Animation AssetId strings",
                    ),
                ],
            ),
            op(
                "scene.asset_reference_set",
                component,
                "Renderer model/material or Animator controller/clip slot.",
                vec![
                    p(
                        "scene.asset_slot",
                        Some(Text),
                        true,
                        "Choose an exact allowed value from this target node affordance. Read its scene.asset_slots (Prefab: prefab.asset_slots) property for slot.name, expected kind, current assets, full owner and write mode. No indices or inferred delimiters; list slots replace the entire list with one asset.",
                    ),
                    p("scene.asset", Some(Text), true, "AssetId string"),
                ],
            ),
            op(
                "scene.material_binding_set",
                component,
                "Set or remove a stable material target in the current Scene format; one instance or Renderer only.",
                vec![
                    p(
                        "scene.binding_mode",
                        Some(Text),
                        true,
                        "inherit, none or material",
                    ),
                    p(
                        "scene.model",
                        Some(Text),
                        false,
                        "Target Model AssetId for Renderer; absent for generated surface",
                    ),
                    p(
                        "scene.slot",
                        Some(Text),
                        true,
                        "Stable Model material slot LocalId",
                    ),
                    p(
                        "scene.prefab",
                        Some(Text),
                        false,
                        "Required for PrefabInstance: Definition AssetId",
                    ),
                    p(
                        "scene.definition_entity",
                        Some(Text),
                        false,
                        "Required for PrefabInstance: Definition entity ID",
                    ),
                    p(
                        "scene.definition_component",
                        Some(Text),
                        false,
                        "Required for PrefabInstance: Definition Renderer component ID",
                    ),
                    p(
                        "scene.material",
                        Some(Text),
                        false,
                        "Required for material mode: Material AssetId",
                    ),
                    p(
                        "scene.material_revision",
                        Some(Text),
                        false,
                        "Optional exact Material revision owned by that asset",
                    ),
                ],
            ),
        ],
    };
    schema
        .operations
        .extend(blueprint_editor::behavior::behavior_operation_schema().operations);
    crate::camera_controller_editing::register(&mut schema);
    crate::ui_surface_editing::register(&mut schema);
    crate::audio_editing::register(&mut schema);
    schema
}
fn light_parameters() -> Vec<cell_semantics::SemanticParameter> {
    vec![
        p(
            "scene.light_type",
            Some(Text),
            true,
            "directional, point or spot",
        ),
        p("scene.color_r", Some(Number), true, "Linear color 0..1"),
        p("scene.color_g", Some(Number), true, "Linear color 0..1"),
        p("scene.color_b", Some(Number), true, "Linear color 0..1"),
        p(
            "scene.intensity",
            Some(Number),
            true,
            "Nonnegative lux for directional; candela for point or spot",
        ),
        p(
            "scene.range_meters",
            Some(Number),
            false,
            "Point or Spot; positive cutoff distance, omitted means unbounded",
        ),
        p(
            "scene.inner_cone_angle_rad",
            Some(Number),
            false,
            "Spot inner half-angle in radians",
        ),
        p(
            "scene.outer_cone_angle_rad",
            Some(Number),
            false,
            "Spot outer half-angle in radians",
        ),
    ]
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
pub(crate) fn referenced_assets(
    scene: &SceneDocument,
) -> Vec<cell_project::ProjectDomainAssetReference> {
    let project_ref = |value: cell_3d::document::resource_refs::SceneResourceReference| {
        cell_project::ProjectDomainAssetReference {
            asset: value.asset,
            pinned_revision: value.pinned_revision,
            expected_kind: value.expected_kind,
        }
    };
    let mut refs: Vec<_> = cell_3d::document::resource_refs::scene_base_references(scene)
        .into_iter()
        .map(project_ref)
        .collect();
    refs.extend(crate::behavior::references(scene));
    refs.extend(crate::material_bindings::references(scene));
    refs.extend(crate::effect_bindings::references(scene));
    refs.extend(
        cell_3d::document::resource_refs::scene_audio_references(scene)
            .into_iter()
            .map(project_ref),
    );
    refs
}
