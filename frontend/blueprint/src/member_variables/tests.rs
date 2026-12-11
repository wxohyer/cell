use super::*;
use blueprint_editor::{GraphData, GraphDefinition, NodeData, NodeTemplate};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::{FontAtlas, Typography, UiInput, widgets::ScrollView};
use math::Vec2;

fn author() -> MemberVariablesAuthor {
    let mut ids = SystemIdGenerator;
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    definition.main_event_graph = Some(graph);
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "主事件图".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    definition.variables.push(VariableDeclaration {
        id: ids.generate(),
        name: "Speed".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(12),
    });
    let mut author = MemberVariablesAuthor {
        context: DeclarationContext {
            project: ids.generate(),
            asset: ids.generate(),
            definition: definition.id,
            graph: Some(graph),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        },
        definition: Arc::new(definition),
        availability: BlueprintAvailability::default(),
    };
    author.availability.context = author.context.graph_context();
    for operation in [
        Operation::Create,
        Operation::Edit(author.definition.variables[0].id),
        Operation::Delete(author.definition.variables[0].id),
    ] {
        author.availability.operations.insert(
            operation.name().into(),
            crate::blueprint_availability::BlueprintOperationState {
                enabled: true,
                reason: None,
            },
        );
    }
    author
}

fn fixture() -> (MemberVariablesPanel, DeclarativeUi, MemberVariablesAuthor) {
    let theme = Theme::default();
    let (root, mut panel) = MemberVariablesPanel::new(&theme);
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<OverlayPanel id="mount"/>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        theme,
        FontAtlas::default(),
    )
    .unwrap();
    let mount = ui.output().id("mount").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(mount, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<OverlayPanel>()
                .unwrap()
                .add_child(
                    root,
                    OverlaySlot {
                        horizontal: Align::Stretch,
                        vertical: Align::Stretch,
                        ..Default::default()
                    },
                )
                .unwrap();
        });
    let author = author();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    (panel, ui, author)
}

fn click(
    panel: &mut MemberVariablesPanel,
    ui: &mut DeclarativeUi,
    key: &str,
) -> MemberVariablesEvent {
    let action = UiAction::new(panel.control_id(key).unwrap(), UiActionKind::Activated);
    panel.action(ui, &action)
}

fn edit_text(panel: &mut MemberVariablesPanel, ui: &mut DeclarativeUi, key: &str, value: &str) {
    let action = UiAction::new(panel.control_id(key).unwrap(), UiActionKind::ValueChanged)
        .with_value(UiActionValue::Text(value.into()));
    assert!(matches!(
        panel.action(ui, &action),
        MemberVariablesEvent::Handled
    ));
}

fn advance(author: &mut MemberVariablesAuthor) {
    author.context.document_revision += 1;
    author.availability.context = author.context.graph_context();
}

fn pointer_click(
    panel: &mut MemberVariablesPanel,
    ui: &mut DeclarativeUi,
    viewport: Vec2,
    key: &str,
) -> Vec<MemberVariablesEvent> {
    let id = panel.control_id(key).unwrap();
    let runtime = ui.runtime_mut();
    let bounds = runtime
        .scene()
        .with_widget(id, |widget| widget.bounds())
        .unwrap();
    assert!(bounds.width() > 0.0 && bounds.height() > 0.0, "{key}");
    assert!(
        bounds.min.x >= 0.0
            && bounds.min.y >= 0.0
            && bounds.max.x <= viewport.x
            && bounds.max.y <= viewport.y,
        "{key} is outside the viewport: {bounds:?}"
    );
    runtime.pointer_moved((bounds.min + bounds.max) * 0.5);
    runtime.pointer_pressed();
    runtime.pointer_released();
    runtime
        .update(viewport)
        .actions
        .iter()
        .map(|action| panel.action(ui, action))
        .collect()
}

#[test]
fn first_confirmation_is_one_request_and_matching_acceptance_selects_author_row() {
    let (mut panel, mut ui, mut author) = fixture();
    click(&mut panel, &mut ui, "member-add");
    edit_text(&mut panel, &mut ui, "member-name", "Boost");
    edit_text(&mut panel, &mut ui, "member-initial", "4");
    let MemberVariablesEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
    else {
        panic!("valid draft should submit");
    };
    assert_eq!(submission.context, author.context);
    assert_eq!(
        submission.request.operation.as_str(),
        "behavior.variable_create"
    );
    assert_eq!(panel.visible.len(), author.definition.variables.len());
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberVariablesEvent::Handled
    ));
    panel.finish_submission(&mut ui, &submission, Err("同名变量".into()));
    assert!(panel.control_id("member-name").is_some());
    let MemberVariablesEvent::Submit(retry) = click(&mut panel, &mut ui, "member-apply") else {
        panic!("rejected submission should retain valid draft");
    };
    assert_eq!(retry.request.arguments, submission.request.arguments);
    assert_ne!(retry.token, submission.token);
    panel.finish_submission(&mut ui, &submission, Ok(MemberVariablesOutcome::Changed));
    assert!(
        panel.control_id("member-name").is_some(),
        "late result must not close retry"
    );
    panel.finish_submission(&mut ui, &retry, Ok(MemberVariablesOutcome::Changed));
    assert!(panel.control_id("member-name").is_none());
    let id = SystemIdGenerator.generate();
    Arc::make_mut(&mut author.definition)
        .variables
        .push(VariableDeclaration {
            id,
            name: "Boost".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(4),
        });
    advance(&mut author);
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert_eq!(panel.selected, Some(id));
}

#[test]
fn availability_and_identity_are_rechecked_and_escape_cancels_the_draft() {
    let (mut panel, mut ui, mut author) = fixture();
    let variable = author.definition.variables[0].id;
    let row = panel.row_id(variable).unwrap();
    let viewport = Vec2::new(700.0, 540.0);
    ui.runtime_mut()
        .scene_mut()
        .update(viewport, UiInput::default());
    let grid = panel.control_id("member-grid").unwrap();
    assert!(
        ui.runtime()
            .scene()
            .with_widget(grid, |view| view.bounds().height())
            .unwrap()
            > 250.0
    );
    panel.action(
        &mut ui,
        &UiAction::new(grid, UiActionKind::SelectionChanged).with_value(UiActionValue::Item {
            index: 1,
            id: row,
            key: None,
        }),
    );
    author
        .availability
        .operations
        .get_mut("behavior.variable_create")
        .unwrap()
        .enabled = false;
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "member-add");
    assert!(panel.control_id("member-name").is_none());
    click(&mut panel, &mut ui, "member-edit");
    edit_text(&mut panel, &mut ui, "member-name", "draft");
    let old_apply = panel.control_id("member-apply").unwrap();
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberVariablesEvent::Handled
    ));
    let scene = ui.runtime_mut().scene_mut();
    scene.update(viewport, UiInput::default());
    let frame = scene.update(
        viewport,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    for action in &frame.actions {
        panel.action(&mut ui, action);
    }
    assert!(panel.control_id("member-apply").is_none());
    click(&mut panel, &mut ui, "member-remove");
    assert!(panel.control_id("member-confirm-delete").is_some());
    assert!(matches!(
        panel.action(&mut ui, &UiAction::new(old_apply, UiActionKind::Activated)),
        MemberVariablesEvent::Ignored
    ));
    let MemberVariablesEvent::Submit(deletion) =
        click(&mut panel, &mut ui, "member-confirm-delete")
    else {
        panic!("delete requires a separate confirmation")
    };
    assert!(deletion.request.target == variable_ref(author.context, variable));
    assert_eq!(
        deletion.request.operation.as_str(),
        "behavior.variable_delete"
    );
    let other = self::author();
    panel.set_author(&mut ui, Some(other)).unwrap();
    panel.finish_submission(&mut ui, &deletion, Ok(MemberVariablesOutcome::Changed));
    assert!(panel.control_id("member-confirm-delete").is_none());
    assert!(panel.row_id(variable).is_none());
}

#[test]
fn an_unchanged_receipt_releases_buttons_at_the_same_revision() {
    let (mut panel, mut ui, author) = fixture();
    let variable = author.definition.variables[0].id;
    panel.selected = Some(variable);
    click(&mut panel, &mut ui, "member-edit");
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberVariablesEvent::Handled
    ));
    assert!(panel.control_id("member-apply").is_none());
    click(&mut panel, &mut ui, "member-edit");
    edit_text(&mut panel, &mut ui, "member-initial", "5");
    let MemberVariablesEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
    else {
        panic!("the current declaration can be confirmed");
    };
    panel.finish_submission(&mut ui, &submission, Ok(MemberVariablesOutcome::Unchanged));
    panel.set_author(&mut ui, Some(author)).unwrap();
    click(&mut panel, &mut ui, "member-edit");
    assert!(panel.control_id("member-apply").is_some());
    assert_eq!(panel.selected, Some(variable));
}

#[test]
fn delete_dialog_keeps_both_actions_reachable_with_many_long_reference_names() {
    let (mut panel, mut ui, mut author) = fixture();
    let variable = author.definition.variables[0].id;
    let definition = Arc::make_mut(&mut author.definition);
    let graph = &mut definition.graphs[0];
    graph.name = format!("主事件图{}", "较长的图名称".repeat(35));
    let mut ids = SystemIdGenerator;
    let mut node_ids = Vec::new();
    for index in 0..40 {
        let mut node = NodeData::new(ids.generate(), NodeTemplate::GetVariable);
        node.title = format!("读取速度 {index} {}", "较长的节点名称".repeat(35));
        node.property = NodeProperty::Variable(Some(variable));
        node_ids.push(node.id);
        graph.data.push_node(node, [0.0, 0.0]);
    }
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    panel.selected = Some(variable);

    for viewport in [Vec2::new(760.0, 640.0), Vec2::new(530.0, 430.0)] {
        click(&mut panel, &mut ui, "member-remove");
        ui.runtime_mut().update(viewport);
        let usages = panel.control_id("member-delete-usages").unwrap();
        ui.runtime()
            .scene()
            .with_widget(usages, |widget| {
                let text = widget
                    .as_any()
                    .downcast_ref::<Typography>()
                    .unwrap()
                    .text_content();
                let graph = &author.definition.graphs[0];
                assert!(text.contains("40 处引用"));
                assert!(text.contains(&format!("{} / 读取速度 0 ", graph.name)));
                assert!(text.contains("读取速度 31 "));
                assert!(!text.contains("读取速度 32 "));
                assert!(text.contains("另有 8 处引用"));
                for id in &node_ids {
                    assert!(!text.contains(&id.to_string()));
                }
            })
            .unwrap();
        let scroll = panel.control_id("member-delete-scroll").unwrap();
        let runtime = ui.runtime_mut();
        let bounds = runtime
            .scene()
            .with_widget(scroll, |widget| widget.bounds())
            .unwrap();
        runtime.pointer_moved((bounds.min + bounds.max) * 0.5);
        runtime.scroll(Vec2::new(0.0, 120.0));
        runtime.update(viewport);
        assert!(
            runtime
                .scene()
                .with_widget(scroll, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ScrollView>()
                        .unwrap()
                        .scroll_offset()
                        .y
                })
                .unwrap()
                > 0.0
        );
        let events = pointer_click(&mut panel, &mut ui, viewport, "member-cancel");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, MemberVariablesEvent::Submit(_)))
        );
        assert!(panel.control_id("member-confirm-delete").is_none());

        click(&mut panel, &mut ui, "member-remove");
        ui.runtime_mut().update(viewport);
        let events = pointer_click(&mut panel, &mut ui, viewport, "member-confirm-delete");
        let mut submissions = events.iter().filter_map(|event| match event {
            MemberVariablesEvent::Submit(submission) => Some(submission),
            _ => None,
        });
        let submission = submissions.next().expect("confirm should be clickable");
        assert!(submissions.next().is_none());
        assert_eq!(
            submission.request.target,
            variable_ref(author.context, variable)
        );
        panel.finish_submission(&mut ui, submission, Err("变量仍被引用".into()));
        ui.runtime_mut().update(viewport);
        pointer_click(&mut panel, &mut ui, viewport, "member-cancel");
        assert!(panel.control_id("member-confirm-delete").is_none());
    }
}
