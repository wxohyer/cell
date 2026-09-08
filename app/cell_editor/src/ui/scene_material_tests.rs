//! Inspector actions retain displayed ownership across queued input and project completion.
use super::*;
use cell_3d::asset::AssetRef;
use cell_project::ProjectAccessMode;
use scene_editor::{SceneMaterialSlot, SceneMaterialValue};

const CUBE_GLB: &[u8] = include_bytes!("../../fixtures/two-material-cube.glb");

fn fixture(name: &str) -> Fixture {
    let mut fixture = Fixture::new(name);
    let imported = fixture
        .app
        .project_controller
        .scene_import_glb(CUBE_GLB.to_vec(), "material-inspector.glb".into());
    settle(&mut fixture.app, Some(imported));
    let first = fixture
        .app
        .project_controller
        .scene_instantiate_selected_prefab();
    settle(&mut fixture.app, Some(first));
    fixture.first = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let second = fixture
        .app
        .project_controller
        .scene_instantiate_selected_prefab();
    settle(&mut fixture.app, Some(second));
    fixture.second = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let selected = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.first);
    settle(&mut fixture.app, Some(selected));
    fixture.app.inspector_owner = InspectorOwner::Editor;
    fixture.app.refresh_scene_ui();
    assert_eq!(slots(&fixture.app, fixture.first).len(), 2);
    fixture
}

fn slots(app: &CellEditor, entity: SceneEntityId) -> Vec<SceneMaterialSlot> {
    app.project_controller
        .scene_snapshot()
        .unwrap()
        .material_slots(entity, 16)
        .unwrap()
}

fn select_action(
    app: &CellEditor,
    name: &str,
    pick: impl Fn(&eui::SelectOption) -> bool,
) -> UiAction {
    let id = app.declarative.output().id(name).unwrap();
    let (index, key) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
            let (index, option) = select
                .options()
                .iter()
                .enumerate()
                .find(|(_, option)| pick(option))
                .unwrap();
            (index, option.value().to_owned())
        })
        .unwrap();
    UiAction::new(id, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
        index,
        key: Some(UiSelectionKey::Text(key)),
    })
}

fn material_action(app: &CellEditor, asset: db::AssetId) -> UiAction {
    select_action(app, "scene-material-select", |option| {
        option.value().ends_with(&asset.to_string())
    })
}

fn enable_action(app: &CellEditor) -> UiAction {
    UiAction::new(
        app.declarative
            .output()
            .id("scene-material-enable")
            .unwrap(),
        UiActionKind::Activated,
    )
}

fn pin_action(app: &CellEditor, checked: bool) -> UiAction {
    UiAction::new(
        app.declarative.output().id("scene-material-pin").unwrap(),
        UiActionKind::ValueChanged,
    )
    .with_value(UiActionValue::Bool(checked))
}

fn submit(app: &mut CellEditor, action: UiAction) {
    queue_frame(app, &eui::UiInputFrame::default(), vec![action]);
    settle(app, None);
}

fn enable(app: &mut CellEditor) {
    assert!(button_enabled(app, "scene-material-enable"));
    let action = enable_action(app);
    submit(app, action);
    assert_eq!(
        app.project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .schema_version,
        2
    );
}

fn material_controls_enabled(app: &CellEditor) -> (bool, bool, bool) {
    let enabled = |name: &str| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.declarative.output().id(name).unwrap(), |widget| {
                widget.is_enabled()
            })
            .unwrap()
    };
    (
        enabled("scene-material-slot"),
        enabled("scene-material-select"),
        enabled("scene-material-pin"),
    )
}

fn selected_slot(app: &CellEditor) -> String {
    app.declarative
        .runtime()
        .scene()
        .with_widget(
            app.declarative.output().id("scene-material-slot").unwrap(),
            |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .unwrap()
                    .to_owned()
            },
        )
        .unwrap()
}

#[test]
fn material_inspector_migrates_explicitly_and_edits_inherit_clear_pin_with_history() {
    let mut fixture = fixture("MaterialInspectorValues");
    let before_roots = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .roots
        .clone();
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .schema_version,
        1
    );
    assert_eq!(
        material_controls_enabled(&fixture.app),
        (false, false, false)
    );
    enable(&mut fixture.app);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots,
        before_roots
    );
    let material = fixture
        .app
        .project_controller
        .scene_material_options()
        .unwrap()[0]
        .clone();
    let action = material_action(&fixture.app, material.0);
    submit(&mut fixture.app, action);
    assert_eq!(
        slots(&fixture.app, fixture.first)[0].value,
        SceneMaterialValue::Material(AssetRef {
            asset: material.0,
            revision: None
        })
    );
    assert!(
        slots(&fixture.app, fixture.second)
            .iter()
            .all(|slot| slot.value == SceneMaterialValue::Inherit)
    );
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .projection
            .unique_primitives,
        2
    );

    let action = pin_action(&fixture.app, true);
    submit(&mut fixture.app, action);
    assert_eq!(
        slots(&fixture.app, fixture.first)[0].value,
        SceneMaterialValue::Material(AssetRef {
            asset: material.0,
            revision: Some(material.2)
        })
    );
    assert!(
        matches!(fixture.app.declarative.view_model().get("scene.material-pin-status"),
        Some(UiValue::Text(value)) if value.contains("已固定版本"))
    );

    let action = select_action(&fixture.app, "scene-material-select", |option| {
        option.label() == "无材质"
    });
    submit(&mut fixture.app, action);
    let row = &slots(&fixture.app, fixture.first)[0];
    assert_eq!(row.value, SceneMaterialValue::None);
    assert_eq!(row.binding.effective, None);
    assert_eq!(material_controls_enabled(&fixture.app), (true, true, false));

    let action = select_action(&fixture.app, "scene-material-select", |option| {
        option.label() == "继承"
    });
    submit(&mut fixture.app, action);
    let row = &slots(&fixture.app, fixture.first)[0];
    assert_eq!(row.value, SceneMaterialValue::Inherit);
    assert_eq!(row.binding.effective, row.binding.model_default);
    undo(&mut fixture.app);
    assert_eq!(
        slots(&fixture.app, fixture.first)[0].value,
        SceneMaterialValue::None
    );
}

#[test]
fn material_inspector_rejects_old_entity_slot_and_option_keys_and_retains_second_slot() {
    let mut fixture = fixture("MaterialInspectorOwnership");
    enable(&mut fixture.app);
    let material = fixture
        .app
        .project_controller
        .scene_material_options()
        .unwrap()[0]
        .0;
    let old = material_action(&fixture.app, material);
    let before = revision(&fixture.app);
    let select_entity = selection(&fixture.app, fixture.second);
    queue_frame(
        &mut fixture.app,
        &eui::UiInputFrame::default(),
        vec![select_entity, old.clone()],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);
    // Even on a later frame, an old popup's key cannot acquire the newly presented entity.
    submit(&mut fixture.app, old);
    assert_eq!(revision(&fixture.app), before);
    assert!(
        slots(&fixture.app, fixture.first)
            .iter()
            .chain(slots(&fixture.app, fixture.second).iter())
            .all(|slot| slot.value == SceneMaterialValue::Inherit)
    );

    let rows = slots(&fixture.app, fixture.second);
    let second_target = rows[1].target.selection_key();
    let first_slot_material = material_action(&fixture.app, material);
    let switch_slot = select_action(&fixture.app, "scene-material-slot", |option| {
        option.value().ends_with(&second_target)
    });
    queue_frame(
        &mut fixture.app,
        &eui::UiInputFrame::default(),
        vec![switch_slot, first_slot_material.clone()],
    );
    settle(&mut fixture.app, None);
    submit(&mut fixture.app, first_slot_material);
    assert_eq!(revision(&fixture.app), before);
    assert!(selected_slot(&fixture.app).ends_with(&second_target));

    // A valid edit enters busy/loading and then presents a new revision; keep the full target.
    let action = material_action(&fixture.app, material);
    submit(&mut fixture.app, action);
    assert!(selected_slot(&fixture.app).ends_with(&second_target));
    let rows = slots(&fixture.app, fixture.second);
    assert_eq!(rows[0].value, SceneMaterialValue::Inherit);
    assert_eq!(
        rows[1].value,
        SceneMaterialValue::Material(AssetRef {
            asset: material,
            revision: None
        })
    );
    let action = pin_action(&fixture.app, true);
    submit(&mut fixture.app, action);
    assert!(selected_slot(&fixture.app).ends_with(&second_target));
    assert!(matches!(
        slots(&fixture.app, fixture.second)[1].value,
        SceneMaterialValue::Material(AssetRef {
            revision: Some(_),
            ..
        })
    ));
}

#[test]
fn material_inspector_blocks_preview_busy_read_only_and_old_recovery_input() {
    let name = "MaterialInspectorAvailability";
    let mut fixture = fixture(name);
    let mut queued = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
    queued.actions = vec![enable_action(&fixture.app)];
    fixture
        .app
        .set_scene_preview_error(Some("injected material preview failure".into()));
    fixture.app.process_frame(queued, SIZE);
    settle(&mut fixture.app, None);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .schema_version,
        1
    );
    assert!(!button_enabled(&fixture.app, "scene-material-enable"));
    let mut queued = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
    queued.actions = vec![enable_action(&fixture.app)];
    fixture.app.set_scene_preview_error(None);
    fixture.app.process_frame(queued, SIZE);
    settle(&mut fixture.app, None);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .schema_version,
        1
    );
    enable(&mut fixture.app);

    let material = fixture
        .app
        .project_controller
        .scene_material_options()
        .unwrap()[0]
        .0;
    let before = revision(&fixture.app);
    let mut queued = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
    queued.actions = vec![material_action(&fixture.app, material)];
    fixture
        .app
        .set_scene_preview_error(Some("injected material preview failure".into()));
    fixture.app.process_frame(queued, SIZE);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(
        material_controls_enabled(&fixture.app),
        (false, false, false)
    );
    fixture.app.set_scene_preview_error(None);

    let old_action = material_action(&fixture.app, material);
    let moving = fixture
        .app
        .project_controller
        .scene_set_translation([2., 0., 0.]);
    fixture.app.apply_project_outcome(moving);
    assert_eq!(
        material_controls_enabled(&fixture.app),
        (false, false, false)
    );
    submit(&mut fixture.app, old_action);
    assert!(
        slots(&fixture.app, fixture.first)
            .iter()
            .all(|slot| slot.value == SceneMaterialValue::Inherit)
    );

    let scene = fixture.app.project_controller.active_scene_asset().unwrap();
    let saved = fixture.app.project_controller.scene_save();
    settle(&mut fixture.app, Some(saved));
    let closed = fixture.app.project_controller.close_project();
    settle(&mut fixture.app, Some(closed));
    let opened = fixture
        .app
        .project_controller
        .open_project_path_with_access(
            &fixture._temporary.path().join(format!("{name}.cell")),
            "只读材质测试",
            ProjectAccessMode::ReadOnly,
        );
    settle(&mut fixture.app, Some(opened));
    let opened = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut fixture.app, Some(opened));
    let selected = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.first);
    settle(&mut fixture.app, Some(selected));
    fixture.app.inspector_owner = InspectorOwner::Editor;
    fixture.app.refresh_scene_ui();
    assert_eq!(
        material_controls_enabled(&fixture.app),
        (false, false, false)
    );
    assert!(
        matches!(fixture.app.declarative.view_model().get("scene.material-state"),
        Some(UiValue::Text(value)) if value.contains("只读"))
    );
    let before = revision(&fixture.app);
    let action = material_action(&fixture.app, material);
    submit(&mut fixture.app, action);
    assert_eq!(revision(&fixture.app), before);
}
