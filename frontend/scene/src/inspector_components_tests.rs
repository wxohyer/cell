use super::*;
use cell_3d::{
    asset::LocalId,
    document::SceneDocument,
    projection::{MaterialBindingSource, ResolvedMaterialBinding},
};
use cell_id::IdGeneratorExt;
use cell_project::ProjectRevision;
use eui::{Theme, UiActionKind, UiActionValue, UiSelectionKey, font::FontAtlas};
use scene_editor::{SceneMaterialTarget, SceneMaterialValue};

/// 组件属性回归夹具：组合授权快照、两个独立组件、材质上下文与真实声明式界面。
struct Fixture {
    snapshot: SceneResourceSnapshot,
    entity: SceneEntityId,
    components: [SceneComponentId; 2],
    context: MaterialContext,
    ui: DeclarativeUi,
    groups: ComponentInspectors,
}

fn slot(
    entity: SceneEntityId,
    component: SceneComponentId,
    model: AssetId,
    name: &str,
) -> MaterialSlot {
    MaterialSlot {
        target: SceneMaterialTarget::Renderer {
            entity,
            component,
            model,
            slot: LocalId::new(name).unwrap(),
        },
        label: name.into(),
        binding: ResolvedMaterialBinding {
            model_default: None,
            renderer_override: None,
            instance_override: None,
            effective: None,
            source: MaterialBindingSource::Model,
        },
        value: SceneMaterialValue::Inherit,
    }
}

fn fixture(enabled: bool) -> Fixture {
    let mut ids = cell_id::SystemIdGenerator;
    let mut snapshot = SceneResourceSnapshot {
        provenance: None,
        project_revision: ProjectRevision::new(1),
        author_revision: 1,
        author_dirty: false,
        stats: Default::default(),
        runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
            project: ids.generate(),
            scene_asset: ids.generate(),
            scene: SceneDocument::new("Independent component Inspectors"),
            resources: Default::default(),
            effects: Default::default(),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations: Default::default(),
            gaussians: Default::default(),
            audios: Default::default(),
            blocks: Default::default(),
            current_versions: Default::default(),
            projection: Default::default(),
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            residency_generation: 0,
            readiness: Default::default(),
            root_kind: editor_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
    };
    snapshot.scene.schema_version = 1;
    let entity = snapshot
        .scene
        .create_entity(&mut ids, None, "Two renderers")
        .unwrap();
    let models = [ids.generate(), ids.generate()];
    let components = models.map(|model| {
        snapshot
            .scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model,
                    material_bindings: vec![],
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap()
    });
    let context = MaterialContext {
        version: (
            snapshot.project,
            snapshot.scene_asset,
            snapshot.project_revision,
            snapshot.author_revision,
        ),
        entity: Some(entity),
        slots: vec![
            slot(entity, components[0], models[0], "first-surface"),
            slot(entity, components[0], models[0], "first-detail"),
            slot(entity, components[1], models[1], "second-surface"),
        ]
        .into(),
        selected: Some(0),
        options: vec![(
            ids.generate(),
            "Shared catalog material".into(),
            ids.generate(),
        )]
        .into(),

        enabled,
    };
    let ui = DeclarativeUi::new_with_theme(
        r#"<VBox padding="0" spacing="0"><Dropdown id="scene-component-add" label="添加组件"/><VBox id="scene-component-rows" padding="0" spacing="0"/></VBox>"#,
        "",
        &eui::WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let groups = ComponentInspectors::new(ui.output()).unwrap();
    let mut fixture = Fixture {
        snapshot,
        entity,
        components,
        context,
        ui,
        groups,
    };
    sync(&mut fixture);
    fixture
}

fn sync(fixture: &mut Fixture) {
    fixture
        .groups
        .sync(
            &mut fixture.ui,
            ComponentInspectorFrame {
                snapshot: Some(&fixture.snapshot),
                selected: Some(fixture.entity),
                context: Some(&fixture.context),
                status: MaterialTextStatus {
                    preview_blocked: false,
                    author_pending: false,
                    has_snapshot: true,
                    writable: fixture.context.enabled,
                    entity: Some(fixture.entity),
                    failure: None,
                },
                pointer_down: false,
                author_ready: true,
            },
        )
        .unwrap();
}

fn view(fixture: &Fixture, component: SceneComponentId) -> &ComponentView {
    fixture
        .groups
        .views
        .iter()
        .find(|(key, _)| key.targets[0].3 == component)
        .unwrap()
        .1
}

fn control(fixture: &Fixture, component: SceneComponentId, name: &str) -> WidgetId {
    fixture.groups.control_id(Some(component), name).unwrap()
}

fn selection(source: WidgetId, key: String) -> UiAction {
    UiAction::new(source, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
        index: 0,
        key: Some(UiSelectionKey::Text(key)),
    })
}

fn gate(context: &MaterialContext) -> MaterialActionGate {
    MaterialActionGate {
        version: Some(context.version),
        selected_entity: context.entity,
        active_asset: Some(context.version.1),
        editor_active: true,
        has_scene_error: false,
        edit_ready: true,
        preview_blocked: false,
        cancelled: false,
    }
}

#[test]
fn sibling_renderers_have_distinct_identity_and_component_scoped_slot_options() {
    let fixture = fixture(true);
    assert_eq!(
        fixture.groups.order.len(),
        2,
        "Transform uses its dedicated editor"
    );
    let group_ids = fixture
        .components
        .map(|component| control(&fixture, component, "scene-component-group"));
    assert_ne!(group_ids[0], group_ids[1]);
    for (index, component) in fixture.components.into_iter().enumerate() {
        assert_eq!(
            fixture.groups.order[index].targets,
            vec![(
                fixture.snapshot.project,
                fixture.snapshot.scene_asset,
                fixture.entity,
                component
            )]
        );
        assert_eq!(
            fixture
                .ui
                .runtime()
                .scene()
                .with_widget(group_ids[index], |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Collapse>()
                        .unwrap()
                        .item("component")
                        .unwrap()
                        .label()
                        .to_owned()
                })
                .as_deref(),
            Some("MeshRenderer")
        );
        let presentation = view(&fixture, component).material.presented().unwrap();
        assert!(
            presentation
                .context
                .slots
                .iter()
                .all(|slot| slot.target.component() == component)
        );
        let options = fixture
            .ui
            .runtime()
            .scene()
            .with_widget(
                control(&fixture, component, "scene-material-slot"),
                |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .options()
                        .iter()
                        .map(|option| (option.value().to_owned(), option.label().to_owned()))
                        .collect::<Vec<_>>()
                },
            )
            .unwrap();
        let expected = presentation
            .context
            .slots
            .iter()
            .map(|slot| (presentation.slot_key(slot), slot.label.clone()))
            .collect::<Vec<_>>();
        assert_eq!(options, expected);
        assert_eq!(options.len(), if index == 0 { 2 } else { 1 });
    }
}

#[test]
fn readonly_revision_and_theme_refresh_preserve_groups_inputs_and_fold_state() {
    let mut fixture = fixture(false);
    let author = fixture.snapshot.scene.clone();
    let names = [
        "scene-component-group",
        "scene-material-slot",
        "scene-material-select",
        "scene-material-pin",
    ];
    let before = fixture
        .components
        .map(|component| names.map(|name| control(&fixture, component, name)));
    fixture
        .ui
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(before[0][0], |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("component", false);
        });
    let frame = fixture.ui.runtime_mut().scene_mut().update(
        math::Vec2::new(360., 900.),
        eui::UiInput {
            delta_seconds: 0.5,
            ..Default::default()
        },
    );
    assert!(
        frame.actions.is_empty(),
        "programmatic folding is view state"
    );
    fixture.snapshot.project_revision = ProjectRevision::new(2);
    fixture.snapshot.author_revision = 2;
    fixture.context.version.2 = fixture.snapshot.project_revision;
    fixture.context.version.3 = fixture.snapshot.author_revision;
    sync(&mut fixture);
    fixture
        .ui
        .set_theme_with_mounted_outputs(Theme::light(), &mut fixture.groups.outputs_mut())
        .unwrap();
    sync(&mut fixture);
    for (index, component) in fixture.components.into_iter().enumerate() {
        assert_eq!(
            names.map(|name| control(&fixture, component, name)),
            before[index]
        );
        assert_eq!(
            fixture
                .ui
                .runtime()
                .scene()
                .with_widget(before[index][0], |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Collapse>()
                        .unwrap()
                        .item("component")
                        .unwrap()
                        .is_expanded()
                }),
            Some(index != 0)
        );
        assert_eq!(
            fixture
                .ui
                .runtime()
                .scene()
                .with_widget(before[index][2], |widget| widget.is_enabled()),
            Some(false)
        );
    }
    assert_eq!(fixture.snapshot.scene, author);
    assert!(!fixture.snapshot.author_dirty);
    assert!(
        fixture
            .ui
            .runtime_mut()
            .scene_mut()
            .update(math::Vec2::new(360., 900.), Default::default())
            .actions
            .is_empty()
    );
}

#[test]
fn selecting_one_components_slot_retires_only_its_old_binding_controls() {
    let mut fixture = fixture(true);
    let first = fixture.components[0];
    let second = fixture.components[1];
    let old_input = control(&fixture, first, "scene-material-select");
    let sibling_input = control(&fixture, second, "scene-material-select");
    let presentation = view(&fixture, first).material.presented().unwrap();
    let stale_value = presentation.key("none");
    let next_target = presentation.context.slots[1].target.clone();
    let slot_action = selection(
        control(&fixture, first, "scene-material-slot"),
        presentation.slot_key(&presentation.context.slots[1]),
    );
    fixture
        .groups
        .begin_frame(false, false, false, false, false);
    assert!(matches!(
        fixture.groups.action(&slot_action, gate(&fixture.context)),
        Some(MaterialDecision::SelectedSlot)
    ));
    sync(&mut fixture);
    let new_input = control(&fixture, first, "scene-material-select");
    assert_ne!(new_input, old_input);
    assert_eq!(
        control(&fixture, second, "scene-material-select"),
        sibling_input
    );
    fixture
        .groups
        .begin_frame(false, false, false, false, false);
    assert!(
        fixture
            .groups
            .action(
                &selection(old_input, stale_value.clone()),
                gate(&fixture.context)
            )
            .is_none()
    );
    assert!(matches!(
        fixture
            .groups
            .action(&selection(new_input, stale_value), gate(&fixture.context)),
        Some(MaterialDecision::Rejected)
    ));
    let current_key = view(&fixture, first)
        .material
        .presented()
        .unwrap()
        .key("none");
    match fixture
        .groups
        .action(&selection(new_input, current_key), gate(&fixture.context))
    {
        Some(MaterialDecision::SetBinding(target, SceneMaterialValue::None)) => {
            assert_eq!(target, next_target)
        }
        _ => panic!("current input must address only its newly selected slot"),
    }
}

#[test]
fn delayed_action_cannot_follow_selection_to_another_entity_component() {
    let mut fixture = fixture(true);
    let first = fixture.components[0];
    let old_input = control(&fixture, first, "scene-material-select");
    let old_key = view(&fixture, first)
        .material
        .presented()
        .unwrap()
        .key("none");
    fixture
        .groups
        .begin_frame(false, false, false, false, false);
    let mut ids = cell_id::SystemIdGenerator;
    let next_entity = fixture
        .snapshot
        .scene
        .create_entity(&mut ids, None, "Next target")
        .unwrap();
    let model = ids.generate();
    let next_component = fixture
        .snapshot
        .scene
        .add_component(
            &mut ids,
            next_entity,
            SceneComponentKind::MeshRenderer {
                model,

                material_bindings: vec![],
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    fixture.context.entity = Some(next_entity);
    fixture.context.slots = vec![slot(next_entity, next_component, model, "next-surface")].into();
    let delayed = selection(old_input, old_key);
    assert!(
        matches!(
            fixture.groups.action(&delayed, gate(&fixture.context)),
            Some(MaterialDecision::Rejected)
        ),
        "a selection change must reject an already queued old-frame action"
    );
    fixture.entity = next_entity;
    sync(&mut fixture);
    fixture
        .groups
        .begin_frame(false, false, false, false, false);
    assert!(
        fixture
            .groups
            .action(&delayed, gate(&fixture.context))
            .is_none()
    );
    assert!(
        fixture
            .ui
            .runtime()
            .scene()
            .with_widget(old_input, |_| ())
            .is_none()
    );
    let current = control(&fixture, next_component, "scene-material-select");
    assert_ne!(current, old_input);
    let key = view(&fixture, next_component)
        .material
        .presented()
        .unwrap()
        .key("none");
    match fixture
        .groups
        .action(&selection(current, key), gate(&fixture.context))
    {
        Some(MaterialDecision::SetBinding(target, SceneMaterialValue::None)) => {
            assert_eq!(target.entity(), next_entity);
            assert_eq!(target.component(), next_component);
        }
        _ => panic!("fresh selection must address the new component"),
    }
}

#[test]
fn scene_inspector_shell_builds_with_its_declared_component_mount() {
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    let xml = format!("<TabView>{}</TabView>", crate::INSPECTOR_TEMPLATE);
    let ui = DeclarativeUi::new_with_theme(
        &xml,
        crate::INSPECTOR_STYLES,
        &factories,
        Default::default(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    assert!(ui.output().id("scene-component-rows").is_some());
    assert!(ui.output().id("scene-transform-visible").is_some());
    assert!(
        ui.output().id("scene-material-tabs").is_none(),
        "material UI belongs to component instances"
    );
}

#[test]
fn scene_inspector_groups_paint_shared_header_colors_and_use_shared_body_styles() {
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    let xml = format!(
        "<TabView tab-bar=\"hidden\" outer-padding=\"0\" content-padding=\"0\" selected-key=\"scene\">{}</TabView>",
        crate::INSPECTOR_TEMPLATE
    );
    let theme = Theme::dark();
    let [normal, group_hover, subgroup_hover] = [
        theme.palette.field,
        theme.palette.elevated,
        theme.palette.surface,
    ];
    assert_ne!(normal, group_hover);
    assert_ne!(normal, subgroup_hover);
    let mut ui = DeclarativeUi::new_with_theme(
        &xml,
        crate::INSPECTOR_STYLES,
        &factories,
        Default::default(),
        theme,
        FontAtlas::default(),
    )
    .unwrap();

    for (visibility, group, hover_color) in [
        ("scene-entity-visible", "scene-entity-group", group_hover),
        ("section-visible", "section-group", subgroup_hover),
    ] {
        let visibility = ui.output().id(visibility).unwrap();
        let group = ui.output().id(group).unwrap();
        let scene = ui.runtime_mut().scene_mut();
        scene.with_widget_mut_preserving_structure(visibility, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Visibility>()
                .unwrap()
                .set_visibility(eui::WidgetVisibility::Visible);
        });
        let size = math::Vec2::new(300., 400.);
        scene.update(size, Default::default());
        let header = scene
            .with_widget(group, |widget| {
                let collapse = widget.as_any().downcast_ref::<eui::Collapse>().unwrap();
                assert!(!collapse.ghost());
                assert!(!collapse.bordered());
                assert_eq!(collapse.style().body_background.a(), 0);
                widget.bounds().min + math::Vec2::new(48., 12.)
            })
            .unwrap();
        for (pointer, color) in [(None, normal), (Some(header), hover_color)] {
            scene.update(
                size,
                eui::UiInput {
                    pointer: pointer.map(|position| eui::PointerState {
                        position,
                        pressed: false,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            let mut font = FontAtlas::default();
            let mut renderer = eui::Renderer::new(&mut font, None);
            scene.with_widget(group, |widget| widget.render(&mut renderer));
            let mesh = renderer.into_mesh();
            assert!(
                mesh.vertices.iter().any(|vertex| vertex.color == color),
                "group {group} must paint {color:?} with pointer {pointer:?}"
            );
        }
    }
}

#[test]
fn parametric_fields_keep_identity_across_revision_and_independent_component_instances() {
    let mut f = fixture(true);
    f.snapshot.scene.schema_version = 1;
    for component in f.components {
        f.snapshot
            .scene
            .components
            .get_mut(&component)
            .unwrap()
            .kind = cell_3d::parametric::ParametricMeshKind::Plane
            .default_mesh()
            .into_component();
    }
    sync(&mut f);
    let first = control(&f, f.components[0], "scene-geometry-length");
    let second = control(&f, f.components[1], "scene-geometry-length");
    assert_ne!(first, second);
    f.groups.begin_frame(false, false, false, false, false);
    let action =
        UiAction::new(first, UiActionKind::ValueChanged).with_value(UiActionValue::Number(3.));
    let intent = f.groups.parameter_action(&action).unwrap();
    assert_eq!(intent.component, f.components[0]);
    assert_eq!(intent.version.2, f.snapshot.project_revision);
    f.snapshot.project_revision = ProjectRevision::new(2);
    f.snapshot.author_revision = 2;
    sync(&mut f);
    assert_eq!(first, control(&f, f.components[0], "scene-geometry-length"));
    assert_eq!(
        second,
        control(&f, f.components[1], "scene-geometry-length")
    );
}

#[test]
fn control_point_selection_retires_previous_field_lease_and_freezes_full_point_identity() {
    let mut f = fixture(true);
    let mut ids = cell_id::SystemIdGenerator;
    let curve = cell_3d::parametric::CurvePreset::BezierCurve.default_curve(&mut ids);
    let points = curve.point_ids();
    f.snapshot.scene.schema_version = 1;
    f.snapshot
        .scene
        .components
        .get_mut(&f.components[0])
        .unwrap()
        .kind = curve.into_component();
    sync(&mut f);
    f.groups.begin_frame(false, false, false, false, false);
    let number = control(&f, f.components[0], "scene-geometry-point-x");
    let picker = control(&f, f.components[0], "scene-geometry-point");
    let edit =
        UiAction::new(number, UiActionKind::ValueChanged).with_value(UiActionValue::Number(2.));
    assert!(
        matches!(f.groups.parameter_action(&edit).unwrap().intent,ParameterIntent::Parametric(crate::inspector_parametric::ParametricIntent::Number{point:Some(point),..}) if point==points[0])
    );
    let change = selection(picker, points[1].to_string());
    assert_eq!(
        f.groups.parameter_action(&change).unwrap().intent,
        ParameterIntent::SelectCurveControlPoint(points[1])
    );
    assert!(
        f.groups.parameter_action(&edit).is_none(),
        "late old-point input must not redirect to the new point"
    );
    sync(&mut f);
    f.groups.begin_frame(false, false, false, false, false);
    assert!(
        matches!(f.groups.parameter_action(&edit).unwrap().intent,ParameterIntent::Parametric(crate::inspector_parametric::ParametricIntent::Number{point:Some(point),..}) if point==points[1])
    );
}

#[test]
fn cancel_parametric_invalid_candidate_restores_author_value_and_clears_field_error() {
    let mut f = fixture(true);
    f.snapshot.scene.schema_version = 1;
    f.snapshot
        .scene
        .components
        .get_mut(&f.components[0])
        .unwrap()
        .kind = cell_3d::parametric::ParametricMeshKind::Plane
        .default_mesh()
        .into_component();
    sync(&mut f);
    let input = control(&f, f.components[0], "scene-geometry-length");
    f.ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |w| {
            let number = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
            number.set_value(-1.);
            number.set_error("尺寸无效");
        });
    f.groups.cancel_parameter_edits(&mut f.ui);
    sync(&mut f);
    f.ui.runtime()
        .scene()
        .with_widget(input, |w| {
            let number = w.as_any().downcast_ref::<eui::InputNumber>().unwrap();
            assert_eq!(number.value(), 2.);
            assert!(number.error().is_none());
        })
        .unwrap();
}

#[test]
fn readonly_curve_control_mode_button_is_view_only_and_follows_host_state() {
    let mut f = fixture(false);
    let mut ids = cell_id::SystemIdGenerator;
    f.snapshot.scene.schema_version = 1;
    for component in f.components {
        f.snapshot
            .scene
            .components
            .get_mut(&component)
            .unwrap()
            .kind = cell_3d::parametric::CurvePreset::BezierCurve
            .default_curve(&mut ids)
            .into_component();
    }
    let author = f.snapshot.scene.clone();
    sync(&mut f);
    f.groups.begin_frame(false, false, false, false, false);
    let buttons = f
        .components
        .map(|component| control(&f, component, "scene-geometry-edit-controls"));
    let number = control(&f, f.components[0], "scene-geometry-point-x");
    f.ui.runtime()
        .scene()
        .with_widget(number, |w| {
            assert!(
                !w.as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .is_enabled()
            )
        })
        .unwrap();
    f.ui.runtime()
        .scene()
        .with_widget(buttons[0], |w| {
            let button = w.as_any().downcast_ref::<eui::Button>().unwrap();
            assert!(button.is_enabled());
            assert_eq!(button.label(), "编辑控制点");
        })
        .unwrap();
    let action = UiAction::new(buttons[0], UiActionKind::Activated);
    assert_eq!(
        f.groups.parameter_action(&action).unwrap().intent,
        ParameterIntent::EditCurveControls(true)
    );
    f.groups.set_curve_control_mode(f.components[0], true);
    sync(&mut f);
    f.groups.begin_frame(false, false, false, false, false);
    assert_eq!(
        f.groups.parameter_action(&action).unwrap().intent,
        ParameterIntent::EditCurveControls(false)
    );
    f.groups.set_curve_control_mode(f.components[1], true);
    sync(&mut f);
    f.ui.runtime()
        .scene()
        .with_widget(buttons[0], |w| {
            assert_eq!(
                w.as_any().downcast_ref::<eui::Button>().unwrap().label(),
                "编辑控制点"
            )
        })
        .unwrap();
    f.ui.runtime()
        .scene()
        .with_widget(buttons[1], |w| {
            assert_eq!(
                w.as_any().downcast_ref::<eui::Button>().unwrap().label(),
                "完成控制点编辑"
            )
        })
        .unwrap();
    assert_eq!(f.snapshot.scene, author);
}

fn camera_fixture(kind: Option<cell_3d::camera_controller::CameraControllerKind>) -> Fixture {
    let mut f = fixture(true);
    for component in f.components {
        f.snapshot.scene.components.remove(&component);
    }
    f.snapshot
        .scene
        .entities
        .get_mut(&f.entity)
        .unwrap()
        .components
        .retain(|id| !f.components.contains(id));
    let mut ids = cell_id::SystemIdGenerator;
    let camera = f
        .snapshot
        .scene
        .add_component(
            &mut ids,
            f.entity,
            cell_3d::document::SceneCamera::perspective_default().into_component(),
        )
        .unwrap();
    let controller = kind.map(|kind| {
        f.snapshot
            .scene
            .add_component(&mut ids, f.entity, kind.default_config().into_component())
            .unwrap()
    });
    f.components = [camera, controller.unwrap_or(camera)];
    f.snapshot.author_revision += 1;
    sync(&mut f);
    f
}
fn menu_commands(f: &Fixture, id: WidgetId) -> Vec<(String, String, bool)> {
    f.ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Dropdown>()
                .unwrap()
                .menu()
                .entries()
                .iter()
                .filter_map(|entry| match entry {
                    eui::MenuEntry::Item(item) => {
                        Some((item.key.clone(), item.label.clone(), item.enabled))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap()
}
#[test]
fn component_add_options_follow_domain_capabilities_and_reject_old_menu_leases() {
    use cell_3d::camera_controller::CameraControllerKind;
    let mut f = camera_fixture(None);
    let menu = f.groups.control_id(None, "scene-component-add").unwrap();
    let commands = menu_commands(&f, menu);
    assert_eq!(commands.len(), 6);
    assert!(commands.iter().any(|(key, label, enabled)| {
        key.ends_with(":ui-surface") && label == "UI 表面" && *enabled
    }));
    assert!(
        commands
            .iter()
            .filter(|(key, _, _)| !key.contains(":audio-") && !key.ends_with(":ui-surface"))
            .all(|(_, label, _)| label.contains("控制器"))
    );
    f.groups.begin_frame(false, false, false, false, false);
    let key = commands
        .iter()
        .find(|(key, _, _)| key.ends_with(":fly"))
        .unwrap()
        .0
        .clone();
    let action = UiAction::new(menu, UiActionKind::Activated).with_value(UiActionValue::Text(key));
    let intent = f.groups.parameter_action(&action).unwrap();
    assert_eq!(intent.entity, f.entity);
    assert!(matches!(intent.kind, SceneComponentKind::Transform(_)));
    assert_eq!(
        intent.intent,
        ParameterIntent::AddCameraController(CameraControllerKind::Fly)
    );
    let controller = f
        .snapshot
        .scene
        .add_component(
            &mut cell_id::SystemIdGenerator,
            f.entity,
            CameraControllerKind::Fly.default_config().into_component(),
        )
        .unwrap();
    f.snapshot.project_revision = ProjectRevision::new(2);
    f.snapshot.author_revision += 1;
    sync(&mut f);
    assert!(
        menu_commands(&f, menu)
            .iter()
            .all(|(key, _, _)| key.contains(":audio-") || key.ends_with(":ui-surface")),
        "domain removes mutually exclusive Add choices"
    );
    assert!(
        f.groups.parameter_action(&action).is_none(),
        "old popup must not acquire a new command lease"
    );
    f.snapshot.scene.components.remove(&controller);
    f.snapshot
        .scene
        .entities
        .get_mut(&f.entity)
        .unwrap()
        .components
        .retain(|id| *id != controller);
    f.snapshot.scene.components.remove(&f.components[0]);
    f.snapshot
        .scene
        .entities
        .get_mut(&f.entity)
        .unwrap()
        .components
        .retain(|id| *id != f.components[0]);
    f.snapshot.author_revision += 1;
    sync(&mut f);
    assert_eq!(
        menu_commands(&f, menu)
            .iter()
            .map(|(_, label, _)| label.as_str())
            .collect::<Vec<_>>(),
        vec![
            "相机 Camera",
            "声音源 AudioSource",
            "UI 表面",
            "声音监听器 AudioListener"
        ]
    );
    f.context.enabled = false;
    sync(&mut f);
    assert!(
        f.ui.runtime()
            .scene()
            .with_widget(menu, |widget| widget
                .as_any()
                .downcast_ref::<eui::Dropdown>()
                .unwrap()
                .is_disabled())
            .unwrap()
    );
}
#[test]
fn three_controller_panels_emit_full_owner_intents_and_remove_camera_describes_cascade() {
    use crate::inspector_camera_controller::{ControllerField, ControllerIntent};
    use cell_3d::camera_controller::CameraControllerKind;
    for kind in CameraControllerKind::ALL {
        let mut f = camera_fixture(Some(kind));
        let [camera, controller] = f.components;
        let field = if kind == CameraControllerKind::Orbit {
            "scene-controller-focus-distance"
        } else {
            "scene-controller-movement-speed"
        };
        let input = control(&f, controller, field);
        let camera_remove = control(&f, camera, "scene-component-remove");
        assert_eq!(menu_commands(&f, camera_remove)[0].1, "移除相机及控制器");
        f.groups.begin_frame(false, false, false, false, false);
        let action =
            UiAction::new(input, UiActionKind::ValueChanged).with_value(UiActionValue::Number(9.));
        let intent = f.groups.parameter_action(&action).unwrap();
        assert_eq!(intent.component, controller);
        assert_eq!(intent.entity, f.entity);
        assert_eq!(intent.version.3, f.snapshot.author_revision);
        assert!(
            matches!(intent.intent,ParameterIntent::Controller(ControllerIntent::Number(field,9.)) if field == if kind==CameraControllerKind::Orbit {ControllerField::FocusDistance}else{ControllerField::MovementSpeed})
        );
        let old = input;
        let remove = UiAction::new(camera_remove, UiActionKind::Activated)
            .with_value(UiActionValue::Text("remove".into()));
        assert_eq!(
            f.groups.parameter_action(&remove).unwrap().intent,
            ParameterIntent::RemoveComponent
        );
        // 替换操作退役旧组件及 Widget 身份，也包括排队中的字段输入。
        f.snapshot.scene.components.remove(&controller);
        f.snapshot
            .scene
            .entities
            .get_mut(&f.entity)
            .unwrap()
            .components
            .retain(|id| *id != controller);
        let replacement = f
            .snapshot
            .scene
            .add_component(
                &mut cell_id::SystemIdGenerator,
                f.entity,
                if kind == CameraControllerKind::Orbit {
                    CameraControllerKind::Fly
                } else {
                    CameraControllerKind::Orbit
                }
                .default_config()
                .into_component(),
            )
            .unwrap();
        f.snapshot.author_revision += 1;
        sync(&mut f);
        assert_ne!(
            control(
                &f,
                replacement,
                if kind == CameraControllerKind::Orbit {
                    "scene-controller-movement-speed"
                } else {
                    "scene-controller-focus-distance"
                }
            ),
            old
        );
        assert!(f.groups.parameter_action(&action).is_none());
        f.context.enabled = false;
        sync(&mut f);
        f.groups.begin_frame(false, false, false, false, false);
        assert!(
            f.groups.parameter_action(&remove).is_none(),
            "read-only cannot emit a component mutation"
        );
    }
}

#[test]
fn accepted_controller_values_remain_visible_when_author_edit_authority_is_not_ready() {
    let mut f = camera_fixture(Some(
        cell_3d::camera_controller::CameraControllerKind::Orbit,
    ));
    let controller = f.components[1];
    f.groups
        .sync(
            &mut f.ui,
            ComponentInspectorFrame {
                snapshot: Some(&f.snapshot),
                selected: Some(f.entity),
                context: Some(&f.context),
                status: MaterialTextStatus {
                    preview_blocked: false,
                    author_pending: false,
                    has_snapshot: true,
                    writable: true,
                    entity: Some(f.entity),
                    failure: None,
                },
                pointer_down: false,
                author_ready: false,
            },
        )
        .unwrap();
    let id = control(&f, controller, "scene-controller-focus-distance");
    f.ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            let number = widget.as_any().downcast_ref::<eui::InputNumber>().unwrap();
            assert_eq!(number.value(), 10.);
            assert!(!number.is_enabled());
        })
        .unwrap();
    f.groups.begin_frame(false, false, false, false, false);
    let action =
        UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(30.));
    assert!(f.groups.parameter_action(&action).is_none());
    let remove = control(&f, controller, "scene-component-remove");
    let action = UiAction::new(remove, UiActionKind::Activated)
        .with_value(UiActionValue::Text("remove".into()));
    assert!(f.groups.parameter_action(&action).is_none());
}

#[test]
fn scene_main_camera_action_uses_document_affordance_and_prefab_hides_that_action() {
    let mut f = camera_fixture(None);
    let camera = f.components[0];
    let main = control(&f, camera, "scene-param-main-camera");
    f.groups.begin_frame(false, false, false, false, false);
    let action = UiAction::new(main, UiActionKind::Activated);
    assert_eq!(
        f.groups.parameter_action(&action).unwrap().intent,
        ParameterIntent::SetMainCamera
    );
    // 使用真实 Prefab 帧所用的同一份领域 Owner 投影。
    f.groups.capabilities = Some(
        scene_editor::SceneProjectAdapter::new()
            .current_authoring_snapshot(
                f.snapshot.project,
                f.snapshot.scene_asset,
                &f.snapshot.scene,
                f.snapshot.author_revision,
                true,
            )
            .unwrap(),
    );
    sync(&mut f);
    assert!(
        !f.ui
            .runtime()
            .scene()
            .with_widget(main, |widget| widget
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .is_enabled())
            .unwrap()
    );
    assert!(f.groups.parameter_action(&action).is_none());
    let observe = control(&f, camera, "scene-param-view-camera");
    assert_eq!(
        f.groups
            .parameter_action(&UiAction::new(observe, UiActionKind::Activated))
            .unwrap()
            .intent,
        ParameterIntent::ViewCamera,
        "a Prefab camera can still be inspected without an author main reference"
    );
}

#[test]
fn bounded_inspector_scroll_reaches_every_controller_field_with_real_wheel_and_pointer_input() {
    use cell_3d::camera_controller::CameraControllerKind;
    let names = [
        "focus-distance",
        "min-distance",
        "max-distance",
        "rotation-sensitivity",
        "pan-multiplier",
        "zoom-multiplier",
        "min-pitch",
        "max-pitch",
        "inertia-decay",
        "min-ortho-height",
        "max-ortho-height",
        "movement-speed",
        "boost-multiplier",
        "world-up-x",
        "world-up-y",
        "world-up-z",
        "look-sensitivity",
        "smoothing-seconds",
    ];
    for kind in CameraControllerKind::ALL {
        let mut f = camera_fixture(Some(kind));
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        // 压低视口以覆盖紧凑字段行的滚动路径，组件保持展开。
        let xml = format!(
            "<TabView id=\"inspector-tabs\" tab-bar=\"hidden\" selected-key=\"scene\">{}</TabView>",
            crate::INSPECTOR_TEMPLATE
        );
        let style = format!(
            "{}\n.ce-side-page {{padding:0;}}\n.ce-side-content {{padding:10 12;spacing:8;}}",
            crate::INSPECTOR_STYLES
        );
        f.ui = DeclarativeUi::new_with_theme(
            &xml,
            &style,
            &factories,
            Default::default(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        f.groups = ComponentInspectors::new(f.ui.output()).unwrap();
        let transform = f.ui.output().id("scene-transform-visible").unwrap();
        f.ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(transform, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Visibility>()
                    .unwrap()
                    .set_visibility(eui::WidgetVisibility::Visible)
            });
        sync(&mut f);
        let size = math::Vec2::new(300., 480.);
        f.ui.runtime_mut().update(size);
        let scroll = f.ui.output().id("scene-inspector-scroll").unwrap();
        let (viewport, range) =
            f.ui.runtime()
                .scene()
                .with_widget(scroll, |widget| {
                    let scroll = widget
                        .as_any()
                        .downcast_ref::<eui::widgets::ScrollView>()
                        .unwrap();
                    (scroll.viewport_rect(), scroll.vertical_scroll_range())
                })
                .unwrap();
        assert!(
            viewport.height() <= size.y && range > 0.,
            "{kind:?} actual viewport={viewport:?} range={range}"
        );
        let accepted = f.snapshot.scene.clone();
        let camera = f.components[0];
        let controller = f.components[1];
        let fov = control(&f, camera, "scene-param-fov");
        let tree = f.ui.runtime().scene().semantics_tree().unwrap();
        let wheel_bounds = tree.find(fov).unwrap().bounds;
        let wheel_point = (wheel_bounds.min + wheel_bounds.max) * 0.5;
        assert_eq!(
            f.ui.runtime().scene().hit_test_widget(wheel_point),
            Some(fov)
        );
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(wheel_point);
        // Collector Wheel 已是归一化内容位移；顶部的负值向上滚动。
        collector.scroll(math::Vec2::new(0., -120.));
        let frame = f.ui.runtime_mut().update_with_input(
            size,
            &collector.next_frame_with_delta(Some(wheel_point), 0.),
        );
        assert!(!frame.actions.iter().any(|action| matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::EditStarted | UiActionKind::EditConfirmed
        )));
        assert_eq!(
            f.ui.runtime()
                .scene()
                .with_widget(scroll, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap()
                    .scroll_offset()
                    .y)
                .unwrap(),
            0.
        );
        collector.scroll(math::Vec2::new(0., 120.));
        let frame = f.ui.runtime_mut().update_with_input(
            size,
            &collector.next_frame_with_delta(Some(wheel_point), 0.),
        );
        assert!(frame.wheel_consumed);
        assert!(
            !frame.actions.iter().any(|action| matches!(
                action.kind,
                UiActionKind::ValueChanged
                    | UiActionKind::EditStarted
                    | UiActionKind::EditConfirmed
            )),
            "wheel over an unfocused number must scroll without starting author edits"
        );
        assert!(
            f.ui.runtime()
                .scene()
                .with_widget(scroll, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap()
                    .scroll_offset()
                    .y)
                .unwrap()
                > 0.
        );
        assert_eq!(
            f.ui.runtime()
                .scene()
                .with_widget(fov, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value())
                .unwrap(),
            60.
        );
        let visible = names
            .into_iter()
            .filter_map(|name| {
                let id = control(&f, controller, &format!("scene-controller-{name}"));
                f.ui.runtime()
                    .scene()
                    .semantics_tree()
                    .unwrap()
                    .find(id)
                    .map(|_| id)
            })
            .collect::<Vec<_>>();
        assert_eq!(
            visible.len(),
            if kind == CameraControllerKind::Orbit {
                11
            } else {
                9
            }
        );
        for id in visible {
            for _ in 0..24 {
                let bounds =
                    f.ui.runtime()
                        .scene()
                        .semantics_tree()
                        .unwrap()
                        .find(id)
                        .unwrap()
                        .bounds;
                let point = (bounds.min + bounds.max) * 0.5;
                if f.ui.runtime().scene().hit_test_widget(point) == Some(id) {
                    break;
                }
                let direction = if point.y > viewport.max.y {
                    120.
                } else {
                    -120.
                };
                let wheel_point = math::Vec2::new(viewport.max.x - 20., viewport.max.y - 30.);
                collector.pointer_moved(wheel_point);
                collector.scroll(math::Vec2::new(0., direction));
                let frame = f.ui.runtime_mut().update_with_input(
                    size,
                    &collector.next_frame_with_delta(Some(wheel_point), 0.),
                );
                assert!(!frame.actions.iter().any(|action| matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::EditConfirmed
                )));
            }
            let actual =
                f.ui.runtime()
                    .scene()
                    .semantics_tree()
                    .unwrap()
                    .find(id)
                    .unwrap()
                    .bounds;
            let point = (actual.min + actual.max) * 0.5;
            assert_eq!(
                f.ui.runtime().scene().hit_test_widget(point),
                Some(id),
                "{kind:?}: field {id} actual={actual:?}, viewport={viewport:?}"
            );
            collector.pointer_moved(point);
            collector.primary_pressed();
            f.ui.runtime_mut()
                .update_with_input(size, &collector.next_frame_with_delta(Some(point), 0.));
            collector.primary_released();
            f.ui.runtime_mut()
                .update_with_input(size, &collector.next_frame_with_delta(Some(point), 0.));
            assert_eq!(f.ui.runtime().scene().focused_widget(), Some(id));
        }
        assert_eq!(
            f.snapshot.scene, accepted,
            "scroll and input focus never mutate the author model"
        );
    }
}

#[test]
fn audio_source_inspector_sync_uses_label_status_widget_without_panicking() {
    let mut f = fixture(true);
    let source = f
        .snapshot
        .scene
        .add_component(
            &mut cell_id::SystemIdGenerator,
            f.entity,
            SceneComponentKind::AudioSource(cell_3d::audio::AudioSource::default()),
        )
        .unwrap();
    sync(&mut f);
    let status = control(&f, source, "scene-audio-status");
    assert_eq!(
        f.ui.runtime()
            .scene()
            .with_widget(status, |widget| widget.as_any().is::<eui::Label>()),
        Some(true),
    );
    assert!(
        f.groups
            .control_id(Some(source), "scene-audio-volume")
            .is_some()
    );
}

fn cube_bounded_inspector_fixture() -> Fixture {
    let mut f = fixture(true);
    for component in f.components {
        f.snapshot
            .scene
            .components
            .get_mut(&component)
            .unwrap()
            .kind = cell_3d::parametric::ParametricMeshKind::Cube
            .default_mesh()
            .into_component();
    }
    mount_cube_bounded_inspector(f)
}

fn mount_cube_bounded_inspector(mut f: Fixture) -> Fixture {
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    // 沿用生产 Owner、次级 Host 和隐藏 Tab 链，
    // 挂载实际 Scene 属性模板及动态组件模板。
    let xml = format!(
        r#"<ApplicationLayerHost><Content>
      <Workbench primary-visible="false" secondary-visible="true" panel-visible="false" secondary-size="300">
      <PrimarySideBar><Label text="Primary"/></PrimarySideBar>
      <EditorArea><Label text="Scene viewport"/></EditorArea>
      <SecondarySideBar><SideBarHost selected-key="properties"><SideBarPage key="properties" title="属性">
      <TabView id="scene-properties-tabs" tab-bar="hidden" selected-key="scene">
      <Tab key="other" title="Other"><Label text="Other"/></Tab>{}
      </TabView></SideBarPage></SideBarHost></SecondarySideBar>
      <PanelRegion><Label text="Panel"/></PanelRegion></Workbench>
      </Content></ApplicationLayerHost>"#,
        crate::INSPECTOR_TEMPLATE
    );
    let style = format!(
        "{}\n.ce-side-page {{padding:0;}}\n.ce-side-content {{padding:10 12;spacing:8;}}",
        crate::INSPECTOR_STYLES
    );
    f.ui = DeclarativeUi::new_with_theme(
        &xml,
        &style,
        &factories,
        Default::default(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    f.groups = ComponentInspectors::new(f.ui.output()).unwrap();
    sync(&mut f);
    f.ui.runtime_mut().update(math::Vec2::new(1200., 500.));
    f
}

#[test]
fn bounded_cube_inspector_leaf_uses_real_shell_templates_identity_scroll_and_visibility() {
    use eui::{SemanticsSnapshotError as Error, Widget};
    let mut f = cube_bounded_inspector_fixture();
    let size = math::Vec2::new(1200., 500.);
    let author = serde_json::to_vec(&f.snapshot.scene).unwrap();
    let version = (
        f.snapshot.project,
        f.snapshot.scene_asset,
        f.snapshot.project_revision,
        f.snapshot.author_revision,
        f.snapshot.author_dirty,
    );
    let focused = f.ui.runtime().scene().focused_widget();
    let numbers = f
        .components
        .map(|component| control(&f, component, "scene-geometry-length"));
    for component in f.components {
        assert!(f.groups.views.keys().any(|key| key.targets
            == vec![(
                f.snapshot.project,
                f.snapshot.scene_asset,
                f.entity,
                component
            )]));
    }
    assert_ne!(numbers[0], numbers[1]);
    let scroll = f.ui.output().id("scene-inspector-scroll").unwrap();
    for number in numbers {
        let scene = f.ui.runtime().scene();
        let initial = scene
            .semantics_subtree_bounded(number, Default::default())
            .unwrap();
        assert_eq!(
            initial.nodes.len(),
            1,
            "do not request semantics from unsupported siblings"
        );
        assert_eq!(initial.nodes[0].id, number);
        assert_eq!(initial.nodes[0].owner, number);
        assert_eq!(initial.nodes[0].semantics.value.as_deref(), Some("2"));
        let retained = scene
            .with_widget_bounded(number, Default::default(), |widget| {
                assert!(widget.as_any().is::<eui::InputNumber>());
                widget.bounds()
            })
            .unwrap();
        let (viewport, offset) = scene
            .with_widget(scroll, |w| {
                let scroll = w
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap();
                (scroll.viewport_rect(), scroll.scroll_offset())
            })
            .unwrap();
        assert_eq!(initial.nodes[0].bounds.min, retained.min - offset);
        let desired_y = offset.y + initial.nodes[0].bounds.min.y - viewport.min.y - 20.;
        f.ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(scroll, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::widgets::ScrollView>()
                    .unwrap()
                    .set_scroll_offset(math::Vec2::new(0., desired_y.max(0.)));
            });
        let frame = f.ui.runtime_mut().update(size);
        assert!(
            frame.actions.is_empty(),
            "observation/scroll must not emit author edits"
        );
        let snapshot =
            f.ui.runtime()
                .scene()
                .semantics_subtree_bounded(number, Default::default())
                .unwrap();
        let leaf = &snapshot.nodes[0];
        let visible = leaf.clip.unwrap();
        assert!(visible.min.x >= viewport.min.x && visible.max.x <= viewport.max.x);
        assert!(visible.min.y >= viewport.min.y && visible.max.y <= viewport.max.y);
        let min = math::Vec2::new(
            leaf.bounds.min.x.max(visible.min.x),
            leaf.bounds.min.y.max(visible.min.y),
        );
        let max = math::Vec2::new(
            leaf.bounds.max.x.min(visible.max.x),
            leaf.bounds.max.y.min(visible.max.y),
        );
        assert!(max.x > min.x && max.y > min.y);
        assert_eq!(
            f.ui.runtime().scene().hit_test_widget((min + max) * 0.5),
            Some(number)
        );
    }
    assert_eq!(f.ui.runtime().scene().focused_widget(), focused);
    assert_eq!(serde_json::to_vec(&f.snapshot.scene).unwrap(), author);
    assert_eq!(
        (
            f.snapshot.project,
            f.snapshot.scene_asset,
            f.snapshot.project_revision,
            f.snapshot.author_revision,
            f.snapshot.author_dirty
        ),
        version
    );
    let number = numbers[0];
    let visibility_ids = {
        let outputs = f.groups.outputs_mut();
        let output = outputs
            .into_iter()
            .find(|out| out.id("scene-geometry-length") == Some(number))
            .unwrap();
        ["scene-component-parametric", "scene-geometry-length-row"]
            .map(|name| output.id(name).unwrap())
    };
    for wrapper in visibility_ids {
        for state in [
            eui::WidgetVisibility::Hidden,
            eui::WidgetVisibility::Collapsed,
        ] {
            f.ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(wrapper, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(state)
                });
            f.ui.runtime_mut().update(size);
            assert_eq!(
                f.ui.runtime()
                    .scene()
                    .semantics_subtree_bounded(number, Default::default()),
                Err(Error::RootUnavailable)
            );
            f.ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(wrapper, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(eui::WidgetVisibility::Visible)
                });
            f.ui.runtime_mut().update(size);
        }
    }
    let disclosure = control(&f, f.components[0], "scene-component-group");
    f.ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(disclosure, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("component", false);
        });
    let mut input = input::UiInputCollector::default();
    f.ui.runtime_mut()
        .update_with_input(size, &input.next_frame_with_delta(None, 1.));
    assert_eq!(
        f.ui.runtime()
            .scene()
            .semantics_subtree_bounded(number, Default::default()),
        Err(Error::RootUnavailable)
    );
    f.ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(disclosure, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("component", true);
        });
    f.ui.runtime_mut()
        .update_with_input(size, &input.next_frame_with_delta(None, 1.));
    assert_eq!(
        f.ui.runtime()
            .scene()
            .with_widget_bounded(number, Default::default(), Widget::id),
        Ok(number)
    );
    let tabs = f.ui.output().id("scene-properties-tabs").unwrap();
    f.ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(tabs, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TabView>()
                .unwrap()
                .set_active_key("other");
        });
    f.ui.runtime_mut().update(size);
    assert_eq!(
        f.ui.runtime()
            .scene()
            .semantics_subtree_bounded(number, Default::default()),
        Err(Error::RootUnavailable)
    );
    f.ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(tabs, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TabView>()
                .unwrap()
                .set_active_key("scene");
        });
    f.ui.runtime_mut().update(size);
    assert_eq!(
        f.ui.runtime()
            .scene()
            .with_widget_bounded(number, Default::default(), Widget::id),
        Ok(number)
    );
    // 作者正文序列化重开后保持来源 ID；
    // 视图 Widget ID 不成为项目权威，观察不改作者字节。
    let reopened: SceneDocument = serde_json::from_slice(&author).unwrap();
    assert_eq!(reopened, f.snapshot.scene);
    f.snapshot.scene = reopened;
    let mut f = mount_cube_bounded_inspector(f);
    let reopened_number = control(&f, f.components[0], "scene-geometry-length");
    assert_ne!(reopened_number, number);
    assert_eq!(
        f.ui.runtime()
            .scene()
            .semantics_subtree_bounded(number, Default::default()),
        Err(Error::RootUnavailable)
    );
    assert_eq!(
        f.ui.runtime()
            .scene()
            .semantics_subtree_bounded(reopened_number, Default::default())
            .unwrap()
            .nodes[0]
            .semantics
            .value
            .as_deref(),
        Some("2")
    );
    sync(&mut f);
    assert_eq!(serde_json::to_vec(&f.snapshot.scene).unwrap(), author);
    assert_eq!(f.ui.runtime().scene().focused_widget(), focused);
    assert_eq!(
        (
            f.snapshot.project,
            f.snapshot.scene_asset,
            f.snapshot.project_revision,
            f.snapshot.author_revision,
            f.snapshot.author_dirty
        ),
        version
    );
}

#[test]
fn bounded_cube_component_and_entity_retirement_rejects_old_widget_identity() {
    use eui::SemanticsSnapshotError as Error;
    let mut f = cube_bounded_inspector_fixture();
    let size = math::Vec2::new(1200., 500.);
    let old = control(&f, f.components[0], "scene-geometry-length");
    let mut ids = cell_id::SystemIdGenerator;
    let next_entity = f
        .snapshot
        .scene
        .create_entity(&mut ids, None, "Next cube")
        .unwrap();
    let next_component = f
        .snapshot
        .scene
        .add_component(
            &mut ids,
            next_entity,
            cell_3d::parametric::ParametricMeshKind::Cube
                .default_mesh()
                .into_component(),
        )
        .unwrap();
    f.entity = next_entity;
    f.context.entity = Some(next_entity);
    f.context.slots = Vec::new().into();
    sync(&mut f);
    f.ui.runtime_mut().update(size);
    assert_eq!(
        f.ui.runtime()
            .scene()
            .semantics_subtree_bounded(old, Default::default()),
        Err(Error::RootUnavailable)
    );
    let current = control(&f, next_component, "scene-geometry-length");
    assert_ne!(old, current);
    assert_eq!(
        f.ui.runtime()
            .scene()
            .semantics_subtree_bounded(current, Default::default())
            .unwrap()
            .nodes[0]
            .id,
        current
    );
    assert!(f.snapshot.scene.remove_component(next_component));
    sync(&mut f);
    f.ui.runtime_mut().update(size);
    assert_eq!(
        f.ui.runtime()
            .scene()
            .semantics_subtree_bounded(current, Default::default()),
        Err(Error::RootUnavailable)
    );
}
