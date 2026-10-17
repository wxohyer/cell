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
    // Importing and placing the two instances adds real setup edits after the
    // parent fixture's publication. Save and drain them before capturing controls.
    let saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(saved));
    assert!(!fixture.app.project_controller.has_pending_publication());
    #[cfg(feature = "memory-first-authoring")]
    {
        let (source, _) = fixture
            .app
            .project_controller
            .project_settings_source()
            .unwrap();
        assert!(
            source
                .session_is_fully_published(
                    source.manifest().project_id,
                    source.edit_cursor().unwrap()
                )
                .unwrap()
        );
    }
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

fn material_id(app: &CellEditor, name: &str) -> WidgetId {
    app.scene_ui
        .material_control_id(name)
        .or_else(|| app.declarative.output().id(name))
        .expect("mounted Scene material control")
}

fn select_action(
    app: &CellEditor,
    name: &str,
    pick: impl Fn(&eui::SelectOption) -> bool,
) -> UiAction {
    let id = material_id(app, name);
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

fn pin_action(app: &CellEditor, checked: bool) -> UiAction {
    UiAction::new(
        material_id(app, "scene-material-pin"),
        UiActionKind::ValueChanged,
    )
    .with_value(UiActionValue::Bool(checked))
}

fn submit(app: &mut CellEditor, action: UiAction) {
    queue_frame(app, &eui::UiInputFrame::default(), vec![action]);
    settle(app, None);
}

fn assert_current_material_format(app: &CellEditor) {
    assert_eq!(
        app.project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
}

fn material_controls_enabled(app: &CellEditor) -> (bool, bool, bool) {
    let enabled = |name: &str| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(material_id(app, name), |widget| widget.is_enabled())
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
        .with_widget(material_id(app, "scene-material-slot"), |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .value()
                .unwrap()
                .to_owned()
        })
        .unwrap()
}

#[test]
fn prefab_inspector_summary_belongs_to_the_prefab_component() {
    let fixture = fixture("PrefabMeshSummary");
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    let component = snapshot.scene.entities[&fixture.first]
        .components
        .iter()
        .filter_map(|id| snapshot.scene.components.get(id))
        .find(|component| {
            matches!(
                component.kind,
                cell_3d::document::SceneComponentKind::PrefabInstance { .. }
            )
        })
        .unwrap();
    let summary = scene_editor_frontend::inspector::component_summary(snapshot, component);
    assert_eq!(
        scene_editor_frontend::inspector::component_name(&component.kind),
        "PrefabInstance"
    );
    assert!(summary.contains("渲染图元：2"), "{summary}");
}

#[test]
fn material_summary_row_keeps_identity_across_revision_and_theme_but_retires_on_slot_change() {
    let mut fixture = fixture("MaterialSummaryKeyedRows");
    let original = fixture.app.scene_ui.material_summary_label_ids().unwrap();
    let original_control = material_select_id(&fixture.app);
    let original_text = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(original.0, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap();
    assert!(original_text.starts_with("继承来源："));

    assert_current_material_format(&fixture.app);
    assert_eq!(
        fixture.app.scene_ui.material_summary_label_ids(),
        Some(original)
    );
    assert_eq!(material_select_id(&fixture.app), original_control);
    fixture.app.set_theme(eui::Theme::light()).unwrap();
    assert_eq!(
        fixture.app.scene_ui.material_summary_label_ids(),
        Some(original)
    );
    assert_eq!(material_select_id(&fixture.app), original_control);

    let second_target = slots(&fixture.app, fixture.first)[1].target.selection_key();
    let switch_slot = select_action(&fixture.app, "scene-material-slot", |option| {
        option.value().ends_with(&second_target)
    });
    submit(&mut fixture.app, switch_slot);
    let next = fixture.app.scene_ui.material_summary_label_ids().unwrap();
    assert_ne!(next, original);
    assert_ne!(material_select_id(&fixture.app), original_control);
    assert!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(original.0, |_| ())
            .is_none()
    );
    assert!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(original_control, |_| ())
            .is_none()
    );
    assert!(selected_slot(&fixture.app).ends_with(&second_target));

    let selected = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.second);
    settle(&mut fixture.app, Some(selected));
    let other_entity = fixture.app.scene_ui.material_summary_label_ids().unwrap();
    assert_ne!(other_entity, next);
    assert!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(next.0, |_| ())
            .is_none()
    );
}

#[test]
fn modern_material_inspector_preserves_format_and_edits_inherit_clear_pin_with_history() {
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
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(material_controls_enabled(&fixture.app), (true, true, false));
    assert_current_material_format(&fixture.app);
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
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(
                fixture.app.scene_ui.material_pin_status_id().unwrap(),
                |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Label>()
                        .unwrap()
                        .text()
                        .contains("已固定版本")
                }
            )
            .unwrap()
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
    assert_current_material_format(&fixture.app);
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
    assert_current_material_format(&fixture.app);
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
    // Imported Prefab/resources are separate accepted author assets. Publish
    // the fixture before replacing its writable source with a readonly one.
    let saved = fixture.app.project_controller.save_project();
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
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(
                material_id(&fixture.app, "scene-material-state"),
                |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Label>()
                        .unwrap()
                        .text()
                        .contains("只读")
                }
            )
            .unwrap()
    );
    let before = revision(&fixture.app);
    let action = material_action(&fixture.app, material);
    submit(&mut fixture.app, action);
    assert_eq!(revision(&fixture.app), before);
}

const MATERIAL_INPUT_SIZE: Vec2 = Vec2::new(1440., 1000.);

/// Keep the runtime-generated actions and target trace; never replace a frame's action queue.
fn real_material_input(app: &mut CellEditor, input: &eui::UiInputFrame) -> (Vec<UiAction>, String) {
    let frame = app.update(input, MATERIAL_INPUT_SIZE);
    let actions = frame.actions.clone();
    let trace = format!("{:?}", frame.ui_events);
    app.process_frame(frame, MATERIAL_INPUT_SIZE);
    (actions, trace)
}

fn material_select_id(app: &CellEditor) -> eui::WidgetId {
    material_id(app, "scene-material-select")
}

fn read_material_select<T>(app: &CellEditor, read: impl FnOnce(&eui::Select) -> T) -> T {
    app.declarative
        .runtime()
        .scene()
        .with_widget(material_select_id(app), |widget| {
            read(widget.as_any().downcast_ref::<eui::Select>().unwrap())
        })
        .unwrap()
}

fn open_material_menu_with_pointer(app: &mut CellEditor) -> UiInputCollector {
    // Let the actual Workbench, ScrollView and TabView establish their visible geometry.
    real_material_input(app, &eui::UiInputFrame::default());
    real_material_input(app, &eui::UiInputFrame::default());
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(material_select_id(app), |widget| widget.bounds())
        .unwrap();
    assert!(bounds.width() > 0. && bounds.height() > 0., "{bounds:?}");
    let center = (bounds.min + bounds.max) * 0.5;
    assert!(
        center.x >= 0.
            && center.x < MATERIAL_INPUT_SIZE.x
            && center.y >= 0.
            && center.y < MATERIAL_INPUT_SIZE.y,
        "material field is outside the actual viewport: {bounds:?}"
    );
    let mut input = UiInputCollector::default();
    input.pointer_moved(center);
    input.primary_pressed();
    let (actions, trace) = real_material_input(app, &input.next_frame_with_delta(None, 0.));
    assert!(
        actions
            .iter()
            .any(|action| action.source == material_select_id(app)
                && action.kind == UiActionKind::Opened),
        "pointer Down must open the visible material field; actions={actions:?}; events={trace}"
    );
    input.primary_released();
    real_material_input(app, &input.next_frame_with_delta(None, 0.));
    assert!(read_material_select(app, eui::Select::is_open));
    input
}

fn assert_material_input_published(
    fixture: &Fixture,
    material: db::AssetId,
    before: u64,
    actions: &[UiAction],
    trace: &str,
) {
    assert_eq!(
        slots(&fixture.app, fixture.first)[0].value,
        SceneMaterialValue::Material(AssetRef {
            asset: material,
            revision: None,
        }),
        "real input must publish the material selection; actions={actions:?}; events={trace}"
    );
    assert_eq!(revision(&fixture.app), before + 1);
    assert!(
        slots(&fixture.app, fixture.second)
            .iter()
            .all(|slot| slot.value == SceneMaterialValue::Inherit)
    );
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_dirty
    );
}

#[test]
fn material_inspector_real_pointer_selects_popup_option_and_publishes_one_edit() {
    let mut fixture = fixture("MaterialInspectorRealPointer");
    assert_current_material_format(&fixture.app);
    let material = fixture
        .app
        .project_controller
        .scene_material_options()
        .unwrap()[0]
        .0;
    let before = revision(&fixture.app);
    let mut input = open_material_menu_with_pointer(&mut fixture.app);
    let select_id = material_select_id(&fixture.app);
    let (index, option_key, padding, row_height) = read_material_select(&fixture.app, |select| {
        let (index, option) = select
            .options()
            .iter()
            .enumerate()
            .find(|(_, option)| option.value().ends_with(&material.to_string()))
            .unwrap();
        (
            index,
            option.value().to_owned(),
            select.style().popup_padding,
            select.style().option_height,
        )
    });
    let popup = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == select_id)
        .expect("open Select must register an overlay")
        .bounds;
    let point = Vec2::new(
        (popup.min.x + popup.max.x) * 0.5,
        popup.min.y + padding.y + row_height * (index as f32 + 0.5),
    );
    assert!(
        point.y < popup.max.y && point.y < MATERIAL_INPUT_SIZE.y,
        "{popup:?}, {point:?}"
    );
    input.pointer_moved(point);
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    input.primary_pressed();
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    input.primary_released();
    let (actions, trace) =
        real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    assert!(actions.iter().any(|action| action.source == select_id
        && action.kind == UiActionKind::SelectionChanged
        && matches!(&action.value, UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. } if key == &option_key)),
        "popup pointer Up must emit the clicked option; actions={actions:?}; events={trace}");
    settle(&mut fixture.app, None);
    assert_material_input_published(&fixture, material, before, &actions, &trace);
    undo(&mut fixture.app);
    assert_eq!(
        slots(&fixture.app, fixture.first)[0].value,
        SceneMaterialValue::Inherit
    );
}

#[test]
fn material_inspector_real_down_keys_and_enter_publish_highlighted_material() {
    let mut fixture = fixture("MaterialInspectorRealKeyboard");
    assert_current_material_format(&fixture.app);
    let material = fixture
        .app
        .project_controller
        .scene_material_options()
        .unwrap()[0]
        .0;
    let before = revision(&fixture.app);
    let mut input = open_material_menu_with_pointer(&mut fixture.app);
    assert_eq!(
        fixture.app.declarative.runtime().scene().focused_widget(),
        Some(material_select_id(&fixture.app))
    );
    let material_index = read_material_select(&fixture.app, |select| {
        assert_eq!(
            select.selected(),
            Some(0),
            "fixture must start at inherited material"
        );
        select
            .options()
            .iter()
            .position(|option| option.value().ends_with(&material.to_string()))
            .unwrap()
    });
    assert_eq!(
        material_index, 2,
        "inherit, none, then first saved Material"
    );
    // Each physical key has its own frame, as in Down, Down, Return in the running app.
    for _ in 0..material_index {
        input.key_input(UiInputKey::ArrowDown, true, false);
        real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
        input.key_input(UiInputKey::ArrowDown, false, false);
        real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
        assert!(read_material_select(&fixture.app, eui::Select::is_open));
        assert_eq!(
            revision(&fixture.app),
            before,
            "navigation must not publish an edit"
        );
    }
    input.key_input(UiInputKey::Enter, true, false);
    let (actions, trace) =
        real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    input.key_input(UiInputKey::Enter, false, false);
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    settle(&mut fixture.app, None);
    assert_material_input_published(&fixture, material, before, &actions, &trace);
}

#[test]
fn material_inspector_rejects_invalidated_pointer_release_then_accepts_fresh_keyboard() {
    let mut fixture = fixture("MaterialInspectorGestureEnds");
    // Selection invalidation is the source transition under test. Independent
    // autosave can also replace the material options/lease during a slow suite.
    #[cfg(feature = "memory-authoring-test")]
    fixture
        .app
        .project_controller
        .hold_background_publication_for_test(true);
    settle(&mut fixture.app, None);
    assert_current_material_format(&fixture.app);
    let material = fixture
        .app
        .project_controller
        .scene_material_options()
        .unwrap()[0]
        .0;
    let before = revision(&fixture.app);
    let mut input = open_material_menu_with_pointer(&mut fixture.app);
    let select_id = material_select_id(&fixture.app);
    let (index, padding, row_height) = read_material_select(&fixture.app, |select| {
        (
            select
                .options()
                .iter()
                .position(|option| option.value().ends_with(&material.to_string()))
                .unwrap(),
            select.style().popup_padding,
            select.style().option_height,
        )
    });
    let popup = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == select_id)
        .unwrap()
        .bounds;
    input.pointer_moved(Vec2::new(
        (popup.min.x + popup.max.x) * 0.5,
        popup.min.y + padding.y + row_height * (index as f32 + 0.5),
    ));
    input.primary_pressed();
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    // Change the author target while the option press is still held. A late Up must not
    // acquire this new entity, but the user must subsequently be able to use the keyboard.
    let selected = fixture
        .app
        .project_controller
        .select_scene_entity(fixture.second);
    fixture.app.apply_project_outcome(selected);
    assert!(!read_material_select(&fixture.app, eui::Select::is_open));
    input.primary_released();
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    assert_eq!(
        revision(&fixture.app),
        before,
        "the invalidated release must not publish"
    );
    assert!(
        slots(&fixture.app, fixture.first)
            .iter()
            .chain(slots(&fixture.app, fixture.second).iter())
            .all(|slot| slot.value == SceneMaterialValue::Inherit)
    );
    let next_select_id = material_select_id(&fixture.app);
    assert_ne!(next_select_id, select_id);
    assert_eq!(
        fixture.app.declarative.runtime().scene().focused_widget(),
        Some(next_select_id)
    );
    assert_eq!(
        fixture.app.project_controller.scene_selected_entity(),
        Some(fixture.second)
    );
    assert!(fixture.app.project_controller.scene_edit_ready());
    assert!(!fixture.app.project_controller.has_pending_publication());
    assert_eq!(material_controls_enabled(&fixture.app), (true, true, false));
    assert_eq!(
        read_material_select(&fixture.app, |select| {
            select
                .options()
                .iter()
                .position(|option| option.value().ends_with(&material.to_string()))
        }),
        Some(index),
        "fresh keyboard navigation must use the current entity's material options"
    );

    // No fresh pointer press occurs from here. Space opens the still-focused control;
    // independent physical Down/Return events must commit to the newly displayed entity.
    input.key_input(UiInputKey::Space, true, false);
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    input.key_input(UiInputKey::Space, false, false);
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    assert!(read_material_select(&fixture.app, eui::Select::is_open));
    for _ in 0..index {
        input.key_input(UiInputKey::ArrowDown, true, false);
        real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
        input.key_input(UiInputKey::ArrowDown, false, false);
        real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    }
    input.key_input(UiInputKey::Enter, true, false);
    let (actions, trace) =
        real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    input.key_input(UiInputKey::Enter, false, false);
    real_material_input(&mut fixture.app, &input.next_frame_with_delta(None, 0.));
    settle(&mut fixture.app, None);
    assert_eq!(
        slots(&fixture.app, fixture.second)[0].value,
        SceneMaterialValue::Material(AssetRef {
            asset: material,
            revision: None
        }),
        "fresh keyboard must not remain blocked after mouse release; actions={actions:?}; events={trace}"
    );
    assert_eq!(revision(&fixture.app), before + 1);
    assert!(
        slots(&fixture.app, fixture.first)
            .iter()
            .all(|slot| slot.value == SceneMaterialValue::Inherit)
    );
}
