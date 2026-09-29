use super::*;
use eui::{SemanticsRole, UiActionKind};
use ui_editor::layout_document::{LayoutDocument, UiLayoutNode};

fn fixture() -> (LayoutDocument, LayoutPreview, Vec<UiNodeId>) {
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut document = LayoutDocument::new("Login", UiLayoutNode::new("OverlayPanel"));
    let root = document.root;
    let form = document
        .add_node(
            root,
            0,
            UiLayoutNode::new("VBox"),
            document.default_slot(root, &registry).unwrap(),
            &registry,
            budget,
        )
        .unwrap();
    let mut ids = vec![root, form];
    for (index, tag) in [
        "Label",
        "Label",
        "Label",
        "TextInput",
        "Label",
        "TextInput",
        "Button",
        "Label",
        "Label",
    ]
    .into_iter()
    .enumerate()
    {
        let mut node = UiLayoutNode::new(tag);
        node.name = format!("field_{index}");
        if tag == "Label" || tag == "Button" {
            node.text = format!("label_{index}");
        }
        if index == 5 {
            node.attributes.insert("password".into(), "true".into());
            node.text = "initial-secret".into();
        }
        let id = document
            .add_node(
                form,
                index,
                node,
                document.default_slot(form, &registry).unwrap(),
                &registry,
                budget,
            )
            .unwrap();
        ids.push(id);
    }
    let mut preview = LayoutPreview::build(&document, 42, &registry, budget).unwrap();
    preview.arrange(Vec2::new(640., 480.)).unwrap();
    (document, preview, ids)
}
fn target(observation: &PreviewAutomationObservation, source: UiNodeId) -> PreviewAutomationTarget {
    let node = observation
        .nodes
        .iter()
        .find(|node| node.source == source)
        .unwrap();
    PreviewAutomationTarget {
        generation: observation.generation.clone(),
        source,
        target: node.target,
    }
}

#[test]
fn preview_automation_observes_all_sources_and_redacts_password_without_mutation() {
    let (document, preview, ids) = fixture();
    let before = preview.generation;
    let observation = preview.observe_automation().unwrap();
    assert_eq!(observation.nodes.len(), 11);
    assert_eq!(observation.document_revision, 42);
    assert_eq!(preview.generation, before);
    assert_eq!(observation, preview.observe_automation().unwrap());
    assert_eq!(observation.nodes[0].source, document.root);
    for source in &ids[2..] {
        assert_eq!(
            observation
                .nodes
                .iter()
                .find(|node| node.source == *source)
                .unwrap()
                .parent,
            Some(ids[1])
        );
    }
    let password = observation
        .nodes
        .iter()
        .find(|node| node.source == ids[7])
        .unwrap();
    assert!(password.semantics.sensitive);
    assert_eq!(password.semantics.role, SemanticsRole::TextInput);
    assert!(password.semantics.value.is_none());
    assert!(password.semantics.text_selection.is_none());
    assert!(
        !password
            .semantics
            .actions
            .contains(&SemanticsActionKind::SetTextSelection)
    );
    assert!(!format!("{observation:?}").contains("initial-secret"));
}

#[test]
fn preview_automation_uses_real_focus_edit_selection_activation_and_keeps_author_bytes() {
    let (document, mut preview, ids) = fixture();
    let original = document.clone();
    let first = preview.observe_automation().unwrap();
    let input = target(&first, ids[5]);
    preview
        .perform_automation(&input, SemanticsAction::Focus)
        .unwrap();
    let focused = preview.observe_automation().unwrap();
    assert!(
        focused
            .nodes
            .iter()
            .find(|node| node.source == ids[5])
            .unwrap()
            .focused
    );
    let input = target(&focused, ids[5]);
    let frame = preview
        .perform_automation(&input, SemanticsAction::SetValue("中文🙂".into()))
        .unwrap();
    assert!(
        frame
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::ValueChanged)
    );
    let edited = preview.observe_automation().unwrap();
    assert_ne!(edited.generation, focused.generation);
    assert_eq!(
        edited
            .nodes
            .iter()
            .find(|node| node.source == ids[5])
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("中文🙂")
    );
    assert!(
        preview
            .perform_automation(&input, SemanticsAction::SetValue("old action".into()))
            .is_err()
    );
    let input = target(&edited, ids[5]);
    assert!(
        preview
            .perform_automation(
                &input,
                SemanticsAction::SetTextSelection {
                    anchor: 1,
                    focus: 3
                }
            )
            .is_err()
    );
    preview
        .perform_automation(
            &input,
            SemanticsAction::SetTextSelection {
                anchor: 0,
                focus: 6,
            },
        )
        .unwrap();
    let selected = preview.observe_automation().unwrap();
    assert_eq!(
        selected
            .nodes
            .iter()
            .find(|node| node.source == ids[5])
            .unwrap()
            .semantics
            .text_selection,
        Some((0, 6))
    );
    let button = target(&selected, ids[8]);
    let frame = preview
        .perform_automation(&button, SemanticsAction::Activate)
        .unwrap();
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.source == button.target && a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert_eq!(document, original);
    assert_eq!(preview.revision, 42);
}

#[test]
fn preview_automation_password_actions_remain_sensitive_and_stale_or_unsupported_targets_fail() {
    let (document, mut preview, ids) = fixture();
    let observation = preview.observe_automation().unwrap();
    let password = target(&observation, ids[7]);
    let frame = preview
        .perform_automation(
            &password,
            SemanticsAction::SetValue("runtime-secret".into()),
        )
        .unwrap();
    assert!(
        frame
            .actions
            .iter()
            .filter(|action| action.kind == UiActionKind::ValueChanged)
            .all(|action| action.sensitive)
    );
    let updated = preview.observe_automation().unwrap();
    assert!(!format!("{updated:?}").contains("runtime-secret"));
    assert_ne!(updated.generation, observation.generation);
    assert!(
        preview
            .perform_automation(
                &target(&updated, ids[7]),
                SemanticsAction::SetTextSelection {
                    anchor: 0,
                    focus: 1
                }
            )
            .is_err()
    );
    let mut forged = target(&updated, ids[7]);
    forged.source = ids[5];
    assert!(
        preview
            .perform_automation(&forged, SemanticsAction::Focus)
            .is_err()
    );
    assert!(
        preview
            .perform_automation(
                &target(&updated, ids[2]),
                SemanticsAction::SetValue("wrong kind".into())
            )
            .is_err()
    );
    assert!(
        preview
            .perform_automation(
                &target(&updated, ids[5]),
                SemanticsAction::SetValue("x".repeat(PREVIEW_ACTION_MAX_TEXT_BYTES + 1))
            )
            .is_err()
    );
    preview
        .rebuild(
            &document,
            43,
            &WidgetFactoryRegistry::default(),
            LayoutBudget::default(),
        )
        .unwrap();
    preview.arrange(Vec2::new(640., 480.)).unwrap();
    assert!(
        preview
            .perform_automation(&password, SemanticsAction::Focus)
            .is_err()
    );
}

#[test]
fn preview_automation_scrolls_through_existing_semantics_and_reports_clip_and_hidden_nodes() {
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut document = LayoutDocument::new("scroll", UiLayoutNode::new("ScrollView"));
    let root = document.root;
    // Single-content roots must be assembled as one complete valid fixture.
    let content = UiLayoutNode::new("VBox");
    let body = content.id;
    let slot = document.default_slot(root, &registry).unwrap();
    document
        .nodes
        .get_mut(&root)
        .unwrap()
        .children
        .push(ui_editor::layout_document::ChildLink {
            public_slot: None,
            child: body,
            slot,
        });
    document.nodes.insert(body, content);
    let mut last = body;
    let mut hidden = None;
    for i in 0..20 {
        let mut node = UiLayoutNode::new("Label");
        node.name = format!("row_{i}");
        node.text = format!("Row {i}");
        if i == 3 {
            node.visible = false;
            hidden = Some(node.id);
        }
        last = document
            .add_node(
                body,
                i,
                node,
                document.default_slot(body, &registry).unwrap(),
                &registry,
                budget,
            )
            .unwrap();
    }
    let mut preview = LayoutPreview::build(&document, 0, &registry, budget).unwrap();
    preview.arrange(Vec2::new(240., 80.)).unwrap();
    let observation = preview.observe_automation().unwrap();
    assert!(
        !observation
            .nodes
            .iter()
            .find(|node| node.source == hidden.unwrap())
            .unwrap()
            .visible
    );
    assert!(
        !observation
            .nodes
            .iter()
            .find(|node| node.source == last)
            .unwrap()
            .visible
    );
    preview
        .perform_automation(&target(&observation, last), SemanticsAction::ScrollIntoView)
        .unwrap();
    let moved = preview.observe_automation().unwrap();
    assert!(
        moved
            .nodes
            .iter()
            .find(|node| node.source == last)
            .unwrap()
            .visible
    );
    assert_ne!(observation.generation, moved.generation);
}

#[test]
fn preview_automation_actual_host_focus_is_checked_and_scroll_does_not_activate_inner_focus() {
    let (_, mut preview, ids) = fixture();
    preview
        .update(
            Vec2::new(640., 480.),
            UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    let observed = preview.observe_automation().unwrap();
    let input = target(&observed, ids[5]);
    assert!(
        preview
            .perform_automation_with_host_focus(&input, SemanticsAction::Focus, false)
            .is_err()
    );
    preview
        .perform_automation_with_host_focus(&input, SemanticsAction::ScrollIntoView, true)
        .unwrap();
    assert!(!preview.scene().is_window_focused());
    let input = target(&preview.observe_automation().unwrap(), ids[5]);
    preview
        .perform_automation_with_host_focus(&input, SemanticsAction::Focus, true)
        .unwrap();
    assert!(preview.scene().is_window_focused());
    assert!(
        preview
            .observe_automation()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.source == ids[5])
            .unwrap()
            .focused
    );
}

#[test]
fn preview_automation_password_equal_and_different_values_have_no_equality_oracle() {
    let (_, mut preview, ids) = fixture();
    let observed = preview.observe_automation().unwrap();
    preview
        .perform_automation(&target(&observed, ids[7]), SemanticsAction::Focus)
        .unwrap();
    let baseline = preview.observe_automation().unwrap();
    let original_revision = preview.revision;
    preview
        .perform_automation(
            &target(&baseline, ids[7]),
            SemanticsAction::SetValue("initial-secret".into()),
        )
        .unwrap();
    let equal = preview.observe_automation().unwrap();
    let equal_epoch = preview.automation_epoch;
    assert_ne!(equal.generation, baseline.generation);
    assert_eq!(equal.nodes, baseline.nodes);
    preview
        .perform_automation(
            &target(&equal, ids[7]),
            SemanticsAction::SetValue("different-secret-value".into()),
        )
        .unwrap();
    let different = preview.observe_automation().unwrap();
    assert_ne!(different.generation, equal.generation);
    assert_eq!(different.nodes, equal.nodes);
    assert_eq!(preview.revision, original_revision);
    // Even a caller who knows the counter cannot distinguish the secret-dependent edit
    // revision: with the same action epoch, all public lease material is exactly identical.
    preview.automation_epoch = equal_epoch;
    assert_eq!(
        preview.observe_automation().unwrap().generation,
        equal.generation
    );
    assert!(!format!("{different:?}").contains("different-secret-value"));
}

#[test]
fn preview_automation_gui_edit_transactions_invalidate_leases_without_effect_dependent_counts() {
    let (_, mut preview, ids) = fixture();
    let size = Vec2::new(640., 480.);
    let observed = preview.observe_automation().unwrap();
    preview
        .perform_automation(&target(&observed, ids[7]), SemanticsAction::Focus)
        .unwrap();
    let baseline = preview.observe_automation().unwrap();
    let epoch = preview.automation_epoch;
    preview.arrange(size).unwrap();
    assert_eq!(preview.automation_epoch, epoch);
    assert_eq!(
        preview.observe_automation().unwrap().generation,
        baseline.generation
    );
    // A real text-edit transaction counts once even if the resulting protected text is identical.
    preview
        .update(
            size,
            UiInput {
                text_edit: Some(eui::TextEditState {
                    select_all: true,
                    insert: Some("initial-secret".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(preview.automation_epoch, epoch + 1);
    let equal = preview.observe_automation().unwrap();
    assert_ne!(equal.generation, baseline.generation);
    preview
        .update(
            size,
            UiInput {
                text_edit: Some(eui::TextEditState {
                    select_all: true,
                    insert: Some("another-secret".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(preview.automation_epoch, epoch + 2);
    let changed = preview.observe_automation().unwrap();
    assert_eq!(changed.nodes, equal.nodes);
    preview.automation_epoch = epoch + 1;
    assert_eq!(
        preview.observe_automation().unwrap().generation,
        equal.generation
    );
    let before = preview.observe_automation().unwrap();
    let epoch = preview.automation_epoch;
    preview
        .update_event(
            size,
            UiInput::default(),
            eui::UiEventKind::Ime(eui::UiImeEvent {
                preedit: "private composition".into(),
                cursor: Some((0, 7)),
            }),
        )
        .unwrap();
    assert_eq!(preview.automation_epoch, epoch + 1);
    assert_ne!(
        preview.observe_automation().unwrap().generation,
        before.generation
    );
    let epoch = preview.automation_epoch;
    preview
        .update_event(
            size,
            UiInput::default(),
            eui::UiEventKind::Command(eui::UiCommandEvent {
                command: eui::UiCommand::Copy,
                text: None,
            }),
        )
        .unwrap();
    assert_eq!(preview.automation_epoch, epoch + 1);
    assert!(
        !format!("{:?}", preview.observe_automation().unwrap()).contains("private composition")
    );
    assert!(
        preview
            .perform_automation(
                &target(&before, ids[7]),
                SemanticsAction::SetValue("old".into())
            )
            .is_err()
    );
}
