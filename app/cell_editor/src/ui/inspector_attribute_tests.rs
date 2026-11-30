//! Attribute controls share the real Project Command and history path.
use super::*;
use cell_id::IdGeneratorExt;

fn save_fixture_before_headless_command(editor: &mut CellEditor) {
    let outcome = editor.project_controller.save_project();
    settle(editor, Some(outcome));
    assert!(!editor.project_controller.has_pending_operation());
    assert!(!editor.project_controller.has_pending_publication());
    #[cfg(feature = "memory-authoring-test")]
    {
        let session = editor.project_controller.automation_session().unwrap();
        assert!(
            session
                .session_is_fully_published(
                    session.manifest().project_id,
                    session.edit_cursor().unwrap(),
                )
                .unwrap(),
            "headless durable command requires the real fixture to be published"
        );
    }
}

fn attributes_open(editor: &mut CellEditor) {
    for (id, key, expanded) in [
        ("ui-slot-group", "slot", false),
        ("ui-attribute-group", "attributes", true),
    ] {
        let id = editor.declarative.output().id(id).unwrap();
        editor
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded(key, expanded);
            });
    }
    let mut collector = UiInputCollector::default();
    for _ in 0..4 {
        let frame = editor.update(&collector.next_frame_with_delta(None, 0.1), SIZE);
        editor.process_frame(frame, SIZE);
    }
}

fn control(editor: &mut CellEditor, label: &str, kind: &str) -> WidgetId {
    let rows = editor
        .inspector_host
        .ui
        .outputs_mut()
        .into_iter()
        .filter_map(|row| Some((row.id("ui-row-label")?, row.id(kind)?)))
        .collect::<Vec<_>>();
    rows.into_iter()
        .find_map(|(text, input)| {
            editor
                .declarative
                .runtime()
                .scene()
                .with_widget(text, |widget| {
                    (widget.as_any().downcast_ref::<eui::Label>().unwrap().text() == label)
                        .then_some(input)
                })
                .flatten()
        })
        .expect("attribute control")
}

fn text_edit(editor: &mut CellEditor, label: &str, value: &str) {
    let input = control(editor, label, "ui-row-text");
    editor
        .declarative
        .runtime_mut()
        .perform_semantics_action_after_input(
            eui::SemanticsActionRequest {
                target: input,
                action: eui::SemanticsAction::SetValue(value.into()),
            },
            0,
        );
    let frame = editor.update(&Default::default(), SIZE);
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == input && action.kind == eui::UiActionKind::ValueChanged)
    );
    editor.process_frame(frame, SIZE);
    let mut collector = UiInputCollector::default();
    collector.key_input(input::UiInputKey::Enter, true, false);
    collector.key_input(input::UiInputKey::Enter, false, false);
    let frame = editor.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    editor.process_frame(frame, SIZE);
    settle(editor, None);
}

fn input_node(editor: &CellEditor) -> ui_editor::UiNodeId {
    editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "TextInput")
        .unwrap()
        .id
}

#[test]
fn declared_input_attributes_keyboard_and_semantics_survive_save_reopen() {
    let (temp, mut editor, asset) = fixture(ProjectAssetTemplate::Ui);
    let outcome = editor
        .project_controller
        .ui_create_widget("TextInput", None);
    settle(&mut editor, Some(outcome));
    let node = input_node(&editor);
    let outcome = editor.project_controller.ui_select_node(node);
    settle(&mut editor, Some(outcome));
    attributes_open(&mut editor);
    text_edit(&mut editor, "占位文字", "  账号或邮箱  ");
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&node]
            .attributes["placeholder"],
        "  账号或邮箱  "
    );
    let password = control(&mut editor, "密码遮罩", "ui-row-choice");
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(password);
    let frame = editor.update(&Default::default(), SIZE);
    editor.process_frame(frame, SIZE);
    let mut collector = UiInputCollector::default();
    for key in [
        input::UiInputKey::Space,
        input::UiInputKey::ArrowDown,
        input::UiInputKey::Enter,
    ] {
        collector.key_input(key.clone(), true, false);
        collector.key_input(key, false, false);
    }
    let frame = editor.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&node]
            .attributes["password"],
        "true"
    );
    let outcome = editor.project_controller.ui_save();
    settle(&mut editor, Some(outcome));
    drop(editor);
    let mut reopened = app(&temp);
    let outcome = reopened
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temp.path()
                .join("hierarchy.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    let actual = &reopened
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes[&node];
    assert_eq!(actual.attributes["placeholder"], "  账号或邮箱  ");
    assert_eq!(actual.attributes["password"], "true");
}

#[test]
fn gui_reset_while_attribute_text_focused_is_one_null_command() {
    let (_temp, mut editor, _) = fixture(ProjectAssetTemplate::Ui);
    let node = ui_node(&mut editor, "Label", None);
    let outcome = editor.project_controller.ui_select_node(node);
    settle(&mut editor, Some(outcome));
    attributes_open(&mut editor);
    text_edit(&mut editor, "字号", "29");
    let before = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let reset = control(&mut editor, "字号", "ui-row-reset");
    editor
        .declarative
        .runtime_mut()
        .perform_semantics_action_after_input(
            eui::SemanticsActionRequest {
                target: reset,
                action: eui::SemanticsAction::Activate,
            },
            0,
        );
    let frame = editor.update(&Default::default(), SIZE);
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == reset && action.kind == eui::UiActionKind::Activated)
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    let snapshot = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(snapshot.document_revision, before + 1);
    assert!(
        !snapshot.document.as_ref().unwrap().nodes[&node]
            .attributes
            .contains_key("font-size")
    );
    assert!(editor.author_views.drain_actions().is_empty());
}

#[test]
fn gui_multi_property_batch_matches_headless_semantic_diff_and_one_undo() {
    let (_temp, mut editor, asset) = fixture(ProjectAssetTemplate::Ui);
    for _ in 0..2 {
        let outcome = editor.project_controller.ui_create_widget("Label", None);
        settle(&mut editor, Some(outcome));
    }
    let nodes = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .filter(|node| node.tag == "Label")
        .map(|node| node.id)
        .collect::<Vec<_>>();
    // Publish setup before capturing either the GUI rows or the headless source.
    save_fixture_before_headless_command(&mut editor);
    let outcome = editor
        .project_controller
        .ui_select_nodes(Some(nodes[0]), nodes.clone());
    settle(&mut editor, Some(outcome));
    attributes_open(&mut editor);
    let session = editor.project_controller.automation_session().unwrap();
    let command = |revision| {
        let edits = nodes
            .iter()
            .map(|node| ui_editor::author_commands::UiPropertyEdit {
                node: *node,
                property: "attribute.font-size".into(),
                value: cell_semantics::SemanticValue::Text("29".into()),
            })
            .collect();
        let plan =
            ui_editor::author_commands::UiAuthorCommandPlan::properties_set(Some(asset), edits)
                .unwrap();
        cell_project::ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: cell_semantics::SemanticRef::document_path(
                    cell_semantics::SemanticName::new("ui.widget").unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{}", plan.target))
                        .unwrap(),
                ),
                operation: cell_semantics::SemanticName::new(plan.operation).unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    };
    let before_history = session.history_state().unwrap();
    let before = editor.project_controller.ui_snapshot().unwrap();
    let prepared = pollster::block_on(session.prepare_command(
        command(before.document_revision),
        "headless prepare".into(),
        before.project_revision,
    ))
    .unwrap();
    let semantic = |changes: &[cell_project::ProjectChange]| {
        changes
            .iter()
            .find_map(|change| {
                if let cell_project::ProjectChange::Semantic { diff, .. } = change {
                    Some(diff.clone())
                } else {
                    None
                }
            })
            .unwrap()
    };
    let expected = semantic(&prepared.preview().changes);
    let revision = before.document_revision;
    text_edit(&mut editor, "字号", "29");
    let snapshot = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(snapshot.document_revision, revision + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before_history.undo_len + 1,
        "GUI multi-property confirmation is one real Command"
    );
    assert!(nodes.iter().all(
        |node| snapshot.document.as_ref().unwrap().nodes[node].attributes["font-size"] == "29"
    ));
    editor.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Undo,
    });
    settle(&mut editor, None);
    assert!(
        nodes.iter().all(|node| !editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[node]
            .attributes
            .contains_key("font-size")),
        "one Undo restores both nodes"
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before_history.undo_len
    );
    assert_eq!(session.history_state().unwrap().redo_len, 1);
    // Undo is accepted in memory too. Publish that restored body before durable replay.
    save_fixture_before_headless_command(&mut editor);
    assert!(std::sync::Arc::ptr_eq(
        &session,
        &editor.project_controller.automation_session().unwrap()
    ));
    let snapshot = editor.project_controller.ui_snapshot().unwrap();
    let replay = pollster::block_on(session.prepare_command(
        command(snapshot.document_revision),
        "headless replay".into(),
        snapshot.project_revision,
    ))
    .unwrap();
    assert_eq!(semantic(&replay.preview().changes), expected);
    let result = pollster::block_on(session.apply_prepared(replay)).unwrap();
    assert_eq!(result.status, cell_project::ProjectCommandStatus::Applied);
    assert_eq!(semantic(&result.diff.changes), expected);
    let project = editor.project_controller.current_project_id().unwrap();
    let generation = editor.project_controller.automation_generation();
    let outcome = editor
        .project_controller
        .consume_automation_result(project, generation, result);
    settle(&mut editor, Some(outcome));
    let outcome = editor.project_controller.ui_refresh();
    settle(&mut editor, Some(outcome));
    assert!(nodes.iter().all(|node| {
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[node]
            .attributes["font-size"]
            == "29"
    }));
}
