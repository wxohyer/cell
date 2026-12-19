//! Hierarchy input and floating viewport tools exercised against real project sessions.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::hierarchy_views::HierarchyKind;
use crate::project_controller::ProjectAssetTemplate;
use eui::{TreeNode, TreeView};
use eui_winit::PlatformKind;
use input::UiInputCollector;
use math::Rect;

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn app(temp: &tempfile::TempDir) -> CellEditor {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_isolated_user_state_provider_for_test(temp.path().join("user-state"));
    app
}
fn settle(app: &mut CellEditor, outcome: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = outcome {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if app.project_controller.has_pending_operation() {
            let outcome = app
                .project_controller
                .complete_pending_for_test(Default::default());
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        } else if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        for _ in 0..2 {
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
        }
        if !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_publication()
            && !app.project_controller.document_work_pending_for_test()
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "hierarchy operation did not settle: author={} publication={}",
            app.project_controller.has_pending_author_operation(),
            app.project_controller.has_pending_publication(),
        );
        std::thread::yield_now();
    }
}
fn fixture(template: ProjectAssetTemplate) -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let temp = tempfile::tempdir().unwrap();
    let mut app = app(&temp);
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temp.path()
                .join("hierarchy.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let asset = create_asset(&mut app, template);
    open(&mut app, asset);
    (temp, app, asset)
}
fn create_asset(app: &mut CellEditor, template: ProjectAssetTemplate) -> db::AssetId {
    let before: Vec<_> = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    let outcome = app.project_controller.create_asset(None, template);
    settle(app, Some(outcome));
    app.project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, _)| !before.contains(id))
        .unwrap()
        .0
}
fn open(app: &mut CellEditor, asset: db::AssetId) {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    settle(app, None);
}

#[test]
fn declared_ui_inspector_fields_commit_once_and_survive_save_reopen() {
    let (temp, mut editor, asset) = fixture(ProjectAssetTemplate::Ui);
    let outcome = editor.project_controller.ui_create_widget("Label", None);
    settle(&mut editor, Some(outcome));
    let selected = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let outcome = editor.project_controller.ui_select_node(selected);
    settle(&mut editor, Some(outcome));
    assert!(
        editor
            .author_views
            .begin_rename(editor.declarative.runtime_mut().scene_mut())
    );
    let frame = editor.update(&Default::default(), SIZE);
    editor.process_frame(frame, SIZE);
    let title = editor
        .declarative
        .runtime()
        .scene()
        .focused_widget()
        .unwrap();
    assert!(
        editor
            .declarative
            .runtime()
            .scene()
            .with_widget(title, |widget| { widget.as_any().is::<eui::TextInput>() })
            .unwrap()
    );
    let before = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let before_history = editor.project_controller.history_state_for_test();
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        eui::UiAction::new(title, eui::UiActionKind::Submitted)
            .with_value(eui::UiActionValue::Text("Inspector Renamed Label".into())),
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    let snapshot = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(snapshot.document_revision, before + 1);
    assert_eq!(
        editor.project_controller.history_state_for_test().undo_len,
        before_history.undo_len + 1
    );
    assert_eq!(
        snapshot.document.as_ref().unwrap().nodes[&selected].name,
        "Inspector Renamed Label"
    );
    let candidates = editor
        .inspector_host
        .ui
        .outputs_mut()
        .into_iter()
        .filter_map(|row| Some((row.id("ui-row-label")?, row.id("ui-row-text")?)))
        .collect::<Vec<_>>();
    let padding = candidates
        .into_iter()
        .find_map(|(label, input)| {
            editor
                .declarative
                .runtime()
                .scene()
                .with_widget(label, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Label>()
                        .is_some_and(|label| label.text() == "左")
                })
                .filter(|matches| *matches)
                .map(|_| input)
        })
        .expect("retained Padding left input");
    let before_margin = editor.project_controller.ui_snapshot().unwrap().clone();
    let before_margin_history = editor.project_controller.history_state_for_test();
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        eui::UiAction::new(padding, eui::UiActionKind::ValueChanged)
            .with_value(eui::UiActionValue::Number(12.5)),
    );
    editor.process_frame(frame, SIZE);
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before + 1
    );
    let draft = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(draft.document, before_margin.document);
    assert_eq!(draft.project_revision, before_margin.project_revision);
    #[cfg(feature = "memory-authoring-test")]
    assert_eq!(draft.edit_cursor, before_margin.edit_cursor);
    assert_eq!(draft.dirty, before_margin.dirty);
    assert_eq!(
        editor.project_controller.history_state_for_test(),
        before_margin_history,
        "inspector Update must leave author state and history unchanged"
    );
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        eui::UiAction::new(padding, eui::UiActionKind::EditConfirmed)
            .with_value(eui::UiActionValue::Number(12.5)),
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before + 2
    );
    assert_eq!(
        editor.project_controller.history_state_for_test().undo_len,
        before_margin_history.undo_len + 1,
        "inspector confirmation must create exactly one history entry"
    );
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .layout(selected)
            .unwrap()
            .item()
            .unwrap()
            .margin[0],
        12.5
    );
    let summary = editor
        .inspector_host
        .ui
        .outputs_mut()
        .into_iter()
        .find_map(|row| {
            row.id("ui-margin-summary-row")?;
            row.id("ui-row-text")
        })
        .unwrap();
    let margin = |editor: &CellEditor| {
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .layout(selected)
            .unwrap()
            .item()
            .unwrap()
            .margin
    };
    for (offset, value, expected) in [(3, "8", [8.; 4]), (4, "4,8,12,16", [4., 8., 12., 16.])] {
        let mut frame = eui::UiFrame::default();
        frame.actions.push(
            eui::UiAction::new(summary, eui::UiActionKind::Submitted)
                .with_value(eui::UiActionValue::Text(value.into())),
        );
        editor.process_frame(frame, SIZE);
        settle(&mut editor, None);
        assert_eq!(margin(&editor), expected);
        assert_eq!(
            editor
                .project_controller
                .ui_snapshot()
                .unwrap()
                .document_revision,
            before + offset
        );
    }
    editor.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Undo,
    });
    settle(&mut editor, None);
    assert_eq!(margin(&editor), [8.; 4]);
    editor.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Redo,
    });
    settle(&mut editor, None);
    assert_eq!(margin(&editor), [4., 8., 12., 16.]);
    let outcome = editor.project_controller.ui_save();
    settle(&mut editor, Some(outcome));
    eprintln!(
        "hierarchy save drain: author={} publication={} background={}",
        editor.project_controller.has_pending_author_operation(),
        editor.project_controller.has_pending_publication(),
        editor.project_controller.needs_background_poll(),
    );
    drop(editor);

    let mut reopened = app(&temp);
    let head = std::fs::read(
        temp.path()
            .join("hierarchy.cell")
            .join(cell_project::publication::PROJECT_HEAD_PATH),
    )
    .unwrap();
    eprintln!(
        "hierarchy reopen current_head={}",
        db::BlobId::for_bytes(&head).hex()
    );
    let decoded_head: cell_project::publication::ProjectHead =
        serde_json::from_slice(&head).unwrap();
    eprintln!(
        "hierarchy reopen canonical_head={}",
        db::BlobId::for_bytes(&serde_json::to_vec(&decoded_head).unwrap()).hex()
    );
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
    assert_eq!(
        reopened
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&selected]
            .name,
        "Inspector Renamed Label"
    );
    assert_eq!(
        reopened
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .layout(selected)
            .unwrap()
            .item()
            .unwrap()
            .margin,
        [4., 8., 12., 16.]
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn gui_ui_inspector_title_uses_session_acceptance_before_save() {
    let (temp, mut editor, asset) = fixture(ProjectAssetTemplate::Ui);
    editor.project_controller.enable_ui_session_edits_for_test();
    settle(&mut editor, None);
    let outcome = editor.project_controller.ui_create_widget("Label", None);
    settle(&mut editor, Some(outcome));
    let selected = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let outcome = editor.project_controller.ui_select_node(selected);
    settle(&mut editor, Some(outcome));
    let published = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .project_revision;
    assert!(
        editor
            .author_views
            .begin_rename(editor.declarative.runtime_mut().scene_mut())
    );
    let frame = editor.update(&Default::default(), SIZE);
    editor.process_frame(frame, SIZE);
    let title = editor
        .declarative
        .runtime()
        .scene()
        .focused_widget()
        .unwrap();
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        eui::UiAction::new(title, eui::UiActionKind::Submitted)
            .with_value(eui::UiActionValue::Text("Session UI label".into())),
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    let snapshot = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(
        snapshot.document.as_ref().unwrap().nodes[&selected].name,
        "Session UI label"
    );
    assert_eq!(snapshot.project_revision, published);
    assert!(snapshot.dirty);
    let saved = editor.project_controller.save_project();
    settle(&mut editor, Some(saved));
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
    assert_eq!(
        reopened
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&selected]
            .name,
        "Session UI label"
    );
}

#[test]
fn label_font_command_reuses_the_real_workbench_preview() {
    let (_temp, mut app, _asset) = fixture(ProjectAssetTemplate::Ui);
    let outcome = app.project_controller.ui_create_widget("Label", None);
    settle(&mut app, Some(outcome));
    let target = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let outcome = app.project_controller.ui_select_node(target);
    settle(&mut app, Some(outcome));
    let generation = app.author_views.geometry_generation().unwrap();
    let before = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let outcome = app.project_controller.ui_set_property(
        "attribute.font-size",
        cell_semantics::SemanticValue::Text("29".into()),
    );
    settle(&mut app, Some(outcome));
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    assert!(
        app.project_controller.ui_font_receipt().is_some(),
        "controller must produce the checked font receipt"
    );
    assert_eq!(snapshot.document_revision, before + 1);
    assert_eq!(
        snapshot.document.as_ref().unwrap().nodes[&target].attributes["font-size"],
        "29"
    );
    assert!(
        app.author_views
            .geometry_generation()
            .unwrap()
            .same_instance(generation),
        "confirmed font edit must not recreate the Workbench preview"
    );
    assert_eq!(app.project_controller.ui_selected_node(), Some(target));
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Undo,
    });
    settle(&mut app, None);
    assert!(app.project_controller.ui_font_receipt().is_none());
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before
    );
    let outcome = app.project_controller.ui_set_property(
        "text",
        cell_semantics::SemanticValue::Text("text after undo".into()),
    );
    settle(&mut app, Some(outcome));
    assert!(app.project_controller.ui_font_receipt().is_none());
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before + 1
    );
    assert_eq!(
        app.author_views.preview_label_text(target).as_deref(),
        Some("text after undo")
    );
}
fn tree<R>(app: &CellEditor, kind: HierarchyKind, f: impl FnOnce(&TreeView) -> R) -> R {
    let id = app
        .hierarchy_views
        .tree_id(kind)
        .expect("retained TreeView ID");
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |w| {
            f(w.as_any()
                .downcast_ref::<TreeView>()
                .expect("real TreeView, not custom painted rows"))
        })
        .unwrap()
}
fn node<'a>(roots: &'a [TreeNode], key: &str) -> Option<&'a TreeNode> {
    roots.iter().find_map(|n| {
        if n.key == key {
            Some(n)
        } else {
            node(&n.children, key)
        }
    })
}
fn tree_point(app: &CellEditor, kind: HierarchyKind, key: &str, fraction: f32) -> Vec2 {
    let id = tree(app, kind, |tree| {
        node(tree.roots(), key).expect("source node").id
    });
    let semantics = app.declarative.runtime().scene().semantics_tree().unwrap();
    let row = semantics.find(id).unwrap_or_else(|| {
        panic!(
            "visible {kind:?} TreeItem semantics for {key}; roots={:?}",
            tree(app, kind, |t| t.roots().to_vec())
        )
    });
    assert_eq!(row.semantics.role, eui::SemanticsRole::TreeItem);
    assert!(row.bounds.width() > 0. && row.bounds.height() > 0.);
    Vec2::new(
        row.bounds.min.x + row.bounds.width().min(180.) * 0.7,
        row.bounds.min.y + row.bounds.height() * fraction,
    )
}
fn expand_all(app: &mut CellEditor, kind: HierarchyKind) {
    fn ids(nodes: &[TreeNode], output: &mut Vec<WidgetId>) {
        for node in nodes {
            output.push(node.id);
            ids(&node.children, output);
        }
    }
    let mut expanded = Vec::new();
    tree(app, kind, |t| ids(t.roots(), &mut expanded));
    let tree_id = app.hierarchy_views.tree_id(kind).unwrap();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(tree_id, |w| {
            let tree = w.as_any_mut().downcast_mut::<TreeView>().unwrap();
            for id in expanded {
                tree.set_node_expanded(id, true);
            }
        });
    settle(app, None);
}
fn input(app: &mut CellEditor, collector: &mut UiInputCollector) {
    let frame = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
}
fn begin_drag(app: &mut CellEditor, kind: HierarchyKind, source: &str) -> UiInputCollector {
    let point = tree_point(app, kind, source, 0.5);
    let mut input_state = UiInputCollector::default();
    input_state.pointer_moved(point);
    input_state.primary_pressed();
    input(app, &mut input_state);
    input_state.pointer_moved(point + Vec2::new(10., 0.));
    input(app, &mut input_state);
    input_state
}
fn finish_drag(app: &mut CellEditor, collector: &mut UiInputCollector, point: Vec2) {
    collector.pointer_moved(point);
    input(app, collector);
    collector.primary_released();
    input(app, collector);
    settle(app, None);
}
fn drag(app: &mut CellEditor, kind: HierarchyKind, source: &str, target: &str, fraction: f32) {
    let point = tree_point(app, kind, target, fraction);
    let mut collector = begin_drag(app, kind, source);
    finish_drag(app, &mut collector, point);
}
fn history(app: &mut CellEditor, command: &str) {
    assert!(app.execute_command_id(command));
    settle(app, None);
}
fn scene_entity(app: &mut CellEditor) -> cell_3d::document::SceneEntityId {
    let outcome = app.project_controller.scene_create_entity();
    settle(app, Some(outcome));
    app.project_controller.scene_selected_entity().unwrap()
}
fn ui_node(
    app: &mut CellEditor,
    tag: &str,
    parent: Option<ui_editor::UiNodeId>,
) -> ui_editor::UiNodeId {
    let before: Vec<_> = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .keys()
        .copied()
        .collect();
    let outcome = app.project_controller.ui_create_widget(tag, parent);
    settle(app, Some(outcome));
    *app.project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .keys()
        .find(|id| !before.contains(id))
        .unwrap()
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn palette_catalog_widgets_create_and_preview() {
    use std::collections::{BTreeMap, BTreeSet};
    use ui_editor::layout_document::{
        LayoutBudget, StoredSlot, author_registry, author_widget_tags,
    };

    let settle_document = |editor: &mut CellEditor, outcome| {
        settle(editor, outcome);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while editor.project_controller.project_open_recovery_pending() {
            settle(editor, None);
            assert!(
                std::time::Instant::now() < deadline,
                "Palette document recovery did not settle"
            );
        }
    };
    let temp = tempfile::tempdir().unwrap();
    let mut editor = app(&temp);
    editor
        .project_controller
        .set_product_user_state_provider_for_test(temp.path().join("product-state"));
    let outcome = editor
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temp.path()
                .join("Palette.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle_document(&mut editor, Some(outcome));
    let asset = create_asset(&mut editor, ProjectAssetTemplate::Ui);
    open(&mut editor, asset);
    settle_document(&mut editor, None);
    let registry = author_registry();
    let mut tags = author_widget_tags(&registry);
    tags.sort();
    assert!(!tags.is_empty());
    let mut other_registered_tags: Vec<_> = registry
        .iter_descriptors()
        .map(|descriptor| &descriptor.tag)
        .filter(|tag| tags.binary_search(tag).is_err())
        .collect();
    other_registered_tags.sort();
    eprintln!("registered outside the Palette: {other_registered_tags:?}");
    let root = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let mut first_instances = BTreeMap::new();
    for (tag_index, tag) in tags.iter().enumerate() {
        eprintln!("checking Palette widget {tag}");
        for instance in 0..2 {
            let previous_selection = editor.project_controller.ui_selected_node();
            let outcome = if instance == 0 {
                editor.project_controller.ui_create_widget(tag, Some(root))
            } else {
                editor
                    .project_controller
                    .ui_create_widget_from_palette(tag, root)
            };
            assert!(
                outcome.error_code.is_none(),
                "{tag} #{instance}: {outcome:?}"
            );
            assert_eq!(
                editor.project_controller.ui_selected_node(),
                previous_selection,
                "{tag} #{instance}: selection changed before acceptance"
            );
            settle_document(&mut editor, Some(outcome));
            let snapshot = editor.project_controller.ui_snapshot().unwrap();
            let document = snapshot.document.as_ref().unwrap();
            assert_eq!(
                document.nodes[&root].children.len(),
                2 * tag_index + instance + 1
            );
            let id = document.nodes[&root].children.last().unwrap().child;
            let node = &document.nodes[&id];
            assert_eq!(node.tag, *tag);
            if instance == 0 {
                first_instances.insert(tag.as_str(), id);
            } else {
                let first = &document.nodes[&first_instances[tag.as_str()]];
                assert_ne!(first.id, node.id, "{tag}");
                assert_ne!(first.name, node.name, "{tag}");
            }
            if registry.descriptor(tag).unwrap().child_policy == eui::WidgetChildPolicy::Single {
                let [content] = node.children.as_slice() else {
                    panic!("{tag} must have exactly one default content child");
                };
                assert_eq!(content.slot, StoredSlot::Content {});
                assert_eq!(document.nodes[&content.child].tag, "AnchorPanel");
            }
            if instance == 0 {
                assert_eq!(
                    editor.project_controller.ui_selected_node(),
                    previous_selection,
                    "{tag}: programmatic creation changed the selection"
                );
                let outcome = editor.project_controller.ui_select_node(id);
                settle(&mut editor, Some(outcome));
            } else {
                assert_eq!(
                    editor.project_controller.ui_selected_nodes(),
                    &[id],
                    "{tag}: select the accepted widget, including for default-content wrappers"
                );
            }
            let inspector = editor.author_views.inspector_snapshot().unwrap();
            assert_eq!(inspector.selected, id, "{tag}");
            assert!(
                inspector
                    .fields
                    .iter()
                    .any(|field| field.key == "widget.name"),
                "{tag}"
            );
            assert!(inspector.editable, "{tag}");
            assert!(inspector.error.is_none(), "{tag}: {:?}", inspector.error);
            assert!(inspector.geometry.is_some(), "{tag}");
        }
    }
    let canvas = first_instances["Canvas"];
    let canvas_content = ui_node(&mut editor, "AnchorPanel", Some(canvas));
    settle_document(&mut editor, None);
    let rejected = editor
        .project_controller
        .ui_create_widget("Button", Some(canvas));
    let rejected = if rejected.error_code.is_some() {
        rejected
    } else {
        editor.apply_project_outcome(rejected);
        editor
            .project_controller
            .complete_pending_for_test(Default::default())
    };
    assert!(rejected.error_code.is_some(), "{rejected:?}");
    assert!(
        rejected.status.contains("at most one child allowed"),
        "{rejected:?}"
    );
    editor.apply_project_outcome(rejected);
    settle(&mut editor, None);
    let document = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap();
    assert_eq!(document.nodes[&canvas].children.len(), 1);
    assert_eq!(document.nodes[&canvas].children[0].child, canvas_content);
    let scroll = first_instances["ScrollView"];
    let scroll_content = document.nodes[&scroll].children[0].child;
    for (tag, parent) in [
        ("AnchorPanel", first_instances["AnchorPanel"]),
        ("HBox", first_instances["HBox"]),
        ("VBox", first_instances["VBox"]),
        ("GridPanel", first_instances["GridPanel"]),
        ("UniformGridPanel", first_instances["UniformGridPanel"]),
        ("DockPanel", first_instances["DockPanel"]),
        ("WrapBox", first_instances["WrapBox"]),
        ("Canvas content", canvas_content),
        ("ScrollView content", scroll_content),
    ] {
        let first = ui_node(&mut editor, "Button", Some(parent));
        settle_document(&mut editor, None);
        let second = ui_node(&mut editor, "Button", Some(parent));
        settle_document(&mut editor, None);
        let snapshot = editor.project_controller.ui_snapshot().unwrap();
        let document = snapshot.document.as_ref().unwrap();
        let [a, b] = document.nodes[&parent].children.as_slice() else {
            panic!("{tag} must have two separately attached children");
        };
        assert_eq!((a.child, b.child), (first, second), "{tag}");
        if matches!(tag, "GridPanel" | "UniformGridPanel" | "DockPanel") {
            assert_ne!(a.slot, b.slot, "{tag}");
        }
    }
    let snapshot = editor.project_controller.ui_snapshot().unwrap();
    let document = snapshot.document.as_ref().unwrap();
    document
        .validate_tree(&registry, LayoutBudget::default())
        .unwrap();
    let preview = editor.author_views.observe_preview_automation().unwrap();
    assert_eq!(preview.document_revision, snapshot.document_revision);
    let mut targets = BTreeSet::new();
    let mut sources = BTreeSet::new();
    for node in &preview.nodes {
        assert!(targets.insert(node.target));
        assert!(sources.insert(node.source));
        assert_eq!(node.parent, document.parent_of(node.source));
        assert!(node.bounds.min.x.is_finite());
        assert!(node.bounds.min.y.is_finite());
        assert!(node.bounds.max.x.is_finite());
        assert!(node.bounds.max.y.is_finite());
    }
    assert_eq!(sources, document.nodes.keys().copied().collect());
    eprintln!(
        "checked {} Palette entries and {} preview nodes",
        tags.len(),
        sources.len()
    );
}

#[test]
fn scene_tree_pointer_reparents_reorders_and_cancels_stale_or_readonly_drag() {
    let (temp, mut editor, asset) = fixture(ProjectAssetTemplate::Scene);
    let parent = scene_entity(&mut editor);
    let first = scene_entity(&mut editor);
    let last = scene_entity(&mut editor);
    let outcome = editor.project_controller.select_scene_entity(first);
    settle(&mut editor, Some(outcome));
    let outcome = editor
        .project_controller
        .scene_set_translation([4., -3., 9.]);
    settle(&mut editor, Some(outcome));
    let before = editor
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let tree_id = editor
        .hierarchy_views
        .tree_id(HierarchyKind::Scene)
        .unwrap();
    drag(
        &mut editor,
        HierarchyKind::Scene,
        &first.to_string(),
        &parent.to_string(),
        0.5,
    );
    let reparented = editor
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    assert_eq!(reparented.entities[&first].parent, Some(parent));
    assert_eq!(reparented.entities[&parent].children, vec![first]);
    assert_eq!(reparented.transform(first), before.transform(first));
    history(&mut editor, "edit.undo");
    assert_eq!(
        editor.project_controller.scene_snapshot().unwrap().scene,
        before
    );
    history(&mut editor, "edit.redo");
    assert_eq!(
        editor.project_controller.scene_snapshot().unwrap().scene,
        reparented
    );
    drag(
        &mut editor,
        HierarchyKind::Scene,
        &first.to_string(),
        &last.to_string(),
        0.9,
    );
    assert_eq!(
        editor
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots,
        vec![parent, last, first]
    );
    drag(
        &mut editor,
        HierarchyKind::Scene,
        &first.to_string(),
        &parent.to_string(),
        0.1,
    );
    assert_eq!(
        editor
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots,
        vec![first, parent, last]
    );
    assert_eq!(
        editor.hierarchy_views.tree_id(HierarchyKind::Scene),
        Some(tree_id)
    );

    let mut collector = begin_drag(&mut editor, HierarchyKind::Scene, &last.to_string());
    let old = editor
        .project_controller
        .scene_snapshot()
        .unwrap()
        .author_revision;
    let outcome = editor
        .project_controller
        .scene_set_translation([10., 11., 12.]);
    settle(&mut editor, Some(outcome));
    assert_eq!(
        editor
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_revision,
        old + 1,
        "an accepted edit invalidates the drag by author revision before publication"
    );
    let point = tree_point(&editor, HierarchyKind::Scene, &parent.to_string(), 0.5);
    finish_drag(&mut editor, &mut collector, point);
    assert_eq!(
        editor
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities[&last]
            .parent,
        None
    );

    let outcome = editor.project_controller.scene_save();
    settle(&mut editor, Some(outcome));
    let saved = editor
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    drop(editor);
    let mut readonly = app(&temp);
    let outcome = readonly.project_controller.open_project_path_with_access(
        &temp.path().join("hierarchy.cell"),
        "只读层级",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut readonly, Some(outcome));
    open(&mut readonly, asset);
    assert!(!readonly.project_controller.can_modify_project());
    drag(
        &mut readonly,
        HierarchyKind::Scene,
        &last.to_string(),
        &parent.to_string(),
        0.5,
    );
    assert_eq!(
        readonly.project_controller.scene_snapshot().unwrap().scene,
        saved
    );
}

#[test]
fn ui_tree_pointer_moves_use_project_history_and_keep_tree_identity_and_expansion() {
    let (_temp, mut editor, _) = fixture(ProjectAssetTemplate::Ui);
    let left = ui_node(&mut editor, "VBox", None);
    let right = ui_node(&mut editor, "VBox", None);
    let first = ui_node(&mut editor, "Label", Some(left));
    let last = ui_node(&mut editor, "Button", Some(right));
    // New container branches start collapsed; explicitly disclose the source and destination.
    expand_all(&mut editor, HierarchyKind::Ui);
    let tree_id = editor.hierarchy_views.tree_id(HierarchyKind::Ui).unwrap();
    let before = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    drag(
        &mut editor,
        HierarchyKind::Ui,
        &first.to_string(),
        &right.to_string(),
        0.5,
    );
    let reparented = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    assert_eq!(reparented.parent_of(first), Some(right));
    assert_eq!(
        reparented.nodes[&right]
            .children
            .iter()
            .map(|c| c.child)
            .collect::<Vec<_>>(),
        vec![last, first]
    );
    history(&mut editor, "edit.undo");
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap(),
        &before
    );
    history(&mut editor, "edit.redo");
    drag(
        &mut editor,
        HierarchyKind::Ui,
        &first.to_string(),
        &last.to_string(),
        0.1,
    );
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&right]
            .children
            .iter()
            .map(|c| c.child)
            .collect::<Vec<_>>(),
        vec![first, last]
    );
    assert_eq!(
        editor.hierarchy_views.tree_id(HierarchyKind::Ui),
        Some(tree_id)
    );
    let right_id = tree(&editor, HierarchyKind::Ui, |t| {
        node(t.roots(), &right.to_string()).unwrap().id
    });
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(tree_id, |w| {
            w.as_any_mut()
                .downcast_mut::<TreeView>()
                .unwrap()
                .set_node_expanded(right_id, false)
        });
    editor.sync_hierarchy_trees();
    settle(&mut editor, None);
    let outcome = editor.project_controller.ui_reorder_node(last, 0);
    settle(&mut editor, Some(outcome));
    tree(&editor, HierarchyKind::Ui, |t| {
        let branch = node(t.roots(), &right.to_string()).unwrap();
        assert_eq!(branch.id, right_id);
        assert!(
            !branch.expanded,
            "same-document refresh after a transaction must preserve user collapse"
        );
    });
}

#[test]
fn blueprint_tree_drop_only_locates_existing_node_without_author_changes() {
    let (_temp, mut editor, _) = fixture(ProjectAssetTemplate::Blueprint);
    let context = editor.project_controller.blueprint_edit_context().unwrap();
    editor.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::BeginPlay,
            position: Vec2::new(1400., 900.),
        },
    });
    settle(&mut editor, None);
    let outcome = editor.project_controller.blueprint_select_node(None);
    settle(&mut editor, Some(outcome));
    let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
    let document = snapshot.document.clone();
    let project_revision = snapshot.project_revision;
    let revision = snapshot.document_revision;
    let id = document.nodes[0].id;
    let tree_id = editor
        .hierarchy_views
        .tree_id(HierarchyKind::Blueprint)
        .unwrap();
    let geometry = editor.blueprint_views.canvas_geometry().unwrap();
    let mut collector = begin_drag(&mut editor, HierarchyKind::Blueprint, &id.to_string());
    finish_drag(
        &mut editor,
        &mut collector,
        (geometry.bounds.min + geometry.bounds.max) * 0.5,
    );
    assert_eq!(
        editor.project_controller.blueprint_selected_node(),
        Some(id)
    );
    let after = editor.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.project_revision, project_revision);
    assert_eq!(after.document_revision, revision);
    assert_eq!(after.document.nodes.len(), document.nodes.len());
    assert_eq!(
        after.document.node(id).unwrap().position,
        document.node(id).unwrap().position
    );
    assert_eq!(
        editor.hierarchy_views.tree_id(HierarchyKind::Blueprint),
        Some(tree_id)
    );
    let geometry = editor.blueprint_views.canvas_geometry().unwrap();
    let screen = geometry.origin + document.node(id).unwrap().position * geometry.scale;
    assert!(
        screen.x >= geometry.bounds.min.x
            && screen.x <= geometry.bounds.max.x
            && screen.y >= geometry.bounds.min.y
            && screen.y <= geometry.bounds.max.y,
        "locate must actually bring the existing node into its canvas"
    );
}

#[test]
fn hierarchy_duplicate_selects_only_the_new_root_and_records_one_undo() {
    let (_temp, mut app, _) = fixture(ProjectAssetTemplate::Ui);
    let original = ui_node(&mut app, "VBox", None);
    let leaf = ui_node(&mut app, "Label", Some(original));
    let select = app
        .project_controller
        .ui_select_nodes(Some(original), vec![leaf, original]);
    settle(&mut app, Some(select));
    let history = app.project_controller.document_history_for_test();
    app.hierarchy_basic_command(
        HierarchyKind::Ui,
        &[leaf.to_string(), original.to_string()],
        &original.to_string(),
        crate::hierarchy_views::HierarchyCommand::Duplicate,
    );
    settle(&mut app, None);
    let copy = app.project_controller.ui_selected_node().unwrap();
    assert_ne!(copy, original);
    assert_eq!(app.project_controller.ui_selected_nodes(), &[copy]);
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let layout = snapshot.document.as_ref().unwrap();
    assert_eq!(layout.nodes.len(), 5);
    assert_eq!(layout.nodes[&copy].children.len(), 1);
    assert_ne!(layout.nodes[&copy].children[0].child, leaf);
    assert_eq!(
        app.project_controller.document_history_for_test().undo_len,
        history.undo_len + 1
    );
    let undo = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(undo));
    let layout = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap();
    assert_eq!(layout.nodes.len(), 3);
    assert_eq!(layout.nodes[&original].children[0].child, leaf);
}

#[test]
fn hierarchy_rename_and_ui_paste_use_project_commands() {
    let (_temp, mut scene_editor, _) = fixture(ProjectAssetTemplate::Scene);
    let entity = scene_entity(&mut scene_editor);
    let outcome = scene_editor
        .project_controller
        .scene_rename_entity(entity, "Renamed Entity");
    settle(&mut scene_editor, Some(outcome));
    assert_eq!(
        scene_editor
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities[&entity]
            .name,
        "Renamed Entity"
    );
    let outcome = scene_editor
        .project_controller
        .scene_duplicate_entity(entity);
    settle(&mut scene_editor, Some(outcome));
    let scene = &scene_editor
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene;
    assert_eq!(scene.entities.len(), 2);
    assert!(
        scene
            .entities
            .values()
            .any(|entity| entity.name == "Renamed Entity Copy")
    );

    let (_temp, mut ui_editor, _) = fixture(ProjectAssetTemplate::Ui);
    let root = ui_editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let source = ui_node(&mut ui_editor, "Label", Some(root));
    let outcome = ui_editor.project_controller.ui_paste_node(source, root);
    settle(&mut ui_editor, Some(outcome));
    let document = ui_editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .clone()
        .unwrap();
    assert_eq!(document.nodes[&root].children.len(), 2);
    let renamed = document.nodes[&root].children[1].child;
    let outcome = ui_editor.project_controller.ui_select_node(renamed);
    settle(&mut ui_editor, Some(outcome));
    let outcome = ui_editor.project_controller.ui_set_property(
        "name",
        cell_semantics::SemanticValue::Text("Renamed Label".into()),
    );
    settle(&mut ui_editor, Some(outcome));
    assert_eq!(
        ui_editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&renamed]
            .name,
        "Renamed Label"
    );

    let (_temp, mut blueprint_editor, _) = fixture(ProjectAssetTemplate::Blueprint);
    let baseline = blueprint_editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    let context = blueprint_editor
        .project_controller
        .blueprint_edit_context()
        .unwrap();
    blueprint_editor.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Boolean,
            position: Vec2::new(80., 80.),
        },
    });
    settle(&mut blueprint_editor, None);
    let snapshot = blueprint_editor
        .project_controller
        .blueprint_snapshot()
        .unwrap();
    let node = snapshot.document.nodes.last().unwrap().id;
    blueprint_editor.apply_blueprint_action(BlueprintEditAction {
        context: blueprint_editor
            .project_controller
            .blueprint_edit_context()
            .unwrap(),
        kind: BlueprintEditKind::Clone {
            node,
            position: Vec2::new(112., 112.),
        },
    });
    settle(&mut blueprint_editor, None);
    let snapshot = blueprint_editor
        .project_controller
        .blueprint_snapshot()
        .unwrap();
    assert_eq!(snapshot.document.nodes.len(), baseline.len() + 2);
    assert!(
        baseline
            .iter()
            .all(|id| snapshot.document.node(*id).is_some())
    );
    blueprint_editor.apply_blueprint_action(BlueprintEditAction {
        context: blueprint_editor
            .project_controller
            .blueprint_edit_context()
            .unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: cell_semantics::SemanticValue::Text("Renamed Blueprint Node".into()),
        },
    });
    settle(&mut blueprint_editor, None);
    assert_eq!(
        blueprint_editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Renamed Blueprint Node"
    );
}

fn content_tools(app: &CellEditor, asset: db::AssetId) -> (WidgetId, WidgetId, Rect) {
    let key = format!(
        "{}/{asset}",
        app.project_controller.current_project_id().unwrap()
    );
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |w| {
            let mut result = None;
            w.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<eui::TabView>()
                    && let Some(page) = tabs.pages().iter().find(|p| p.key() == Some(&key))
                {
                    let content = page.content();
                    let canvas = content
                        .as_any()
                        .downcast_ref::<eui_components::ViewportTools>()
                        .map_or(content.id(), |tools| tools.content_id());
                    result = Some((content.id(), canvas, content.bounds()));
                }
            });
            result.unwrap()
        })
        .unwrap()
}

#[test]
fn canvas_tools_stay_outside_viewport_input() {
    let (_temp, mut editor, scene) = fixture(ProjectAssetTemplate::Scene);
    let ui = create_asset(&mut editor, ProjectAssetTemplate::Ui);
    let blueprint = create_asset(&mut editor, ProjectAssetTemplate::Blueprint);
    for (asset, kind, label) in [
        (scene, HierarchyKind::Scene, "视图 ▾"),
        (ui, HierarchyKind::Ui, "放大"),
        (blueprint, HierarchyKind::Blueprint, "适应视图"),
    ] {
        open(&mut editor, asset);
        tree(&editor, kind, |_| ());
        let (_, canvas, bounds) = content_tools(&editor, asset);
        let canvas = if kind == HierarchyKind::Scene {
            editor.editor_documents.active_scene_ids().unwrap().viewport
        } else {
            canvas
        };
        let canvas_bounds = editor
            .declarative
            .runtime()
            .scene()
            .with_widget(canvas, |w| w.bounds())
            .unwrap();
        assert!(bounds.width() > 0. && bounds.height() > 0.);
        if kind != HierarchyKind::Scene {
            assert_eq!(canvas_bounds, bounds);
        } else {
            assert_eq!(canvas_bounds.width(), bounds.width());
        }
        fn find<'a>(node: &'a eui::SemanticsNode, label: &str) -> Option<&'a eui::SemanticsNode> {
            if node.semantics.label.as_deref() == Some(label) {
                return Some(node);
            }
            node.children.iter().find_map(|n| find(n, label))
        }
        let semantic_tree = editor
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .unwrap();
        let control = find(&semantic_tree, label).expect("visible editor toolbar action");
        let tool_owner = control.owner;
        let point = (control.bounds.min + control.bounds.max) * 0.5;
        assert!(
            point.y < canvas_bounds.min.y,
            "toolbar must remain outside the viewport"
        );
        assert!(
            !editor
                .editor_documents
                .canvas_point_available(&editor.declarative, point)
        );
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(point);
        collector.primary_pressed();
        for release in [false, true] {
            if release {
                collector.primary_released();
            }
            let frame = editor.update(&collector.next_frame_with_delta(None, 0.), SIZE);
            assert!(frame.ui_events.iter().any(|r| r.phase == eui::UiEventPhase::Target && r.widget == tool_owner && matches!(r.event.kind, eui::UiEventKind::Pointer(p) if p.kind == if release { eui::PointerEventKind::Up } else { eui::PointerEventKind::Down })), "pointer must actually reach floating {kind:?} tool");
            assert!(!frame.ui_events.iter().any(|r| r.phase == eui::UiEventPhase::Target && r.widget == canvas && matches!(r.event.kind, eui::UiEventKind::Pointer(p) if matches!(p.kind, eui::PointerEventKind::Down | eui::PointerEventKind::Up))), "floating tool click reached {kind:?} canvas");
            editor.process_frame(frame, SIZE);
        }
        settle(&mut editor, None);
        assert!(!editor.project_controller.has_pending_operation());
    }
}

#[path = "inspector_submission_tests.rs"]
mod inspector_submission_tests;

#[path = "context_menu_tests.rs"]
mod context_menu_tests;

#[path = "inspector_attribute_tests.rs"]
mod inspector_attribute_tests;
