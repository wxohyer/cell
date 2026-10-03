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
        project: ids.generate(),
        project_revision: ProjectRevision::new(1),
        scene_asset: ids.generate(),
        author_revision: 1,
        author_dirty: false,
        scene: SceneDocument::new("Independent component Inspectors"),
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
    };
    snapshot.scene.schema_version = 2;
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
                    materials: vec![],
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
        legacy: false,
        enabled,
    };
    let ui = DeclarativeUi::new_with_theme(
        r#"<VBox id="scene-component-rows" padding="0" spacing="0"/>"#,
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
            Some(&fixture.snapshot),
            Some(fixture.entity),
            Some(&fixture.context),
            MaterialTextStatus {
                preview_blocked: false,
                author_pending: false,
                has_snapshot: true,
                writable: fixture.context.enabled,
                entity: Some(fixture.entity),
                failure: None,
            },
            false,
            false,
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
                materials: vec![],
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
fn parametric_fields_keep_identity_across_revision_and_independent_component_instances() {
    let mut f = fixture(true);
    f.snapshot.scene.schema_version = cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION;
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
    f.snapshot.scene.schema_version = cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION;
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
    f.snapshot.scene.schema_version = cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION;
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
    f.snapshot.scene.schema_version = cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION;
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
