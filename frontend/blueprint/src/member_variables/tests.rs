use super::*;
use blueprint_editor::{GraphData, GraphDefinition, NodeData, NodeTemplate, VariableDeclaration};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::{FontAtlas, Typography, UiInput, widgets::ScrollView};
use math::Vec2;

mod defaults;
mod row_drag;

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
        Operation::Edit(MemberKey::Instance(author.definition.variables[0].id)),
        Operation::Delete(MemberKey::Instance(author.definition.variables[0].id)),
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
fn duplicate_name_in_a_narrow_panel_keeps_the_draft_and_focus_above_the_buttons() {
    let (mut panel, mut ui, author) = fixture();
    let viewport = Vec2::new(260., 240.);
    ui.runtime_mut().update(viewport);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "member-add");
    edit_text(&mut panel, &mut ui, "member-name", "Speed");
    edit_text(&mut panel, &mut ui, "member-initial", "42");
    ui.runtime_mut().update(viewport);
    let field = panel.control_id("member-name").unwrap();
    let events = pointer_click(&mut panel, &mut ui, viewport, "member-apply");
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, MemberVariablesEvent::Submit(_)))
    );
    ui.runtime_mut().update(viewport);
    let scene = ui.runtime().scene();
    assert!(panel.pending.is_none() && panel.has_draft(scene));
    assert_eq!(scene.focused_widget(), Some(field));
    assert_eq!(
        projection::read::<eui::TextInput, _>(scene, field, |w| w.text().to_owned()).as_deref(),
        Some("Speed")
    );
    let status = panel.control_id("member-status").unwrap();
    let message =
        projection::read::<Typography, _>(scene, status, |w| w.text_content().to_owned()).unwrap();
    assert_eq!(message, "实例变量 Speed 已存在，请换个名称");
    let rect = scene.with_widget(status, |w| w.bounds()).unwrap();
    assert!(rect.height() > 0. && rect.min.x >= 0. && rect.max.x <= viewport.x);
    for key in ["member-cancel", "member-apply"] {
        let button = scene
            .with_widget(panel.control_id(key).unwrap(), |w| w.bounds())
            .unwrap();
        assert!(
            rect.max.y <= button.min.y && button.max.y <= viewport.y,
            "{rect:?} {button:?}"
        );
    }
    edit_text(&mut panel, &mut ui, "member-name", "speed");
    ui.runtime_mut().update(viewport);
    let events = pointer_click(&mut panel, &mut ui, viewport, "member-apply");
    let mut submissions = events.iter().filter_map(|event| match event {
        MemberVariablesEvent::Submit(s) => Some(s),
        _ => None,
    });
    let submission = submissions.next().expect("corrected name should submit");
    assert!(submissions.next().is_none());
    assert_eq!(
        submission.request.arguments.get("behavior.value"),
        Some(&blueprint_editor::behavior::author_value_semantic(
            &AuthorValue::Integer(42)
        ))
    );
    assert_eq!(author.definition.variables.len(), 1);
}

#[test]
fn rename_checks_even_filtered_declarations_but_never_reports_a_stale_draft_as_duplicate() {
    let (mut panel, mut ui, mut author) = fixture();
    let mut second = author.definition.variables[0].clone();
    second.id = SystemIdGenerator.generate();
    second.name = "Limit".into();
    Arc::make_mut(&mut author.definition).variables.push(second);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "member-toggle-search");
    edit_text(&mut panel, &mut ui, "member-search", "Speed");
    assert_eq!(panel.visible.len(), 1);
    panel.selected = Some(MemberKey::Instance(author.definition.variables[0].id));
    click(&mut panel, &mut ui, "member-edit");
    edit_text(&mut panel, &mut ui, "member-name", "Limit");
    click(&mut panel, &mut ui, "member-apply");
    assert_eq!(
        panel.dialog.as_ref().unwrap().error.as_deref(),
        Some("实例变量 Limit 已存在，请换个名称")
    );
    advance(&mut author);
    panel.set_author(&mut ui, Some(author)).unwrap();
    click(&mut panel, &mut ui, "member-apply");
    assert_eq!(
        panel.dialog.as_ref().unwrap().error.as_deref(),
        Some("作者版本已变化，请取消草稿后重新编辑")
    );
    assert!(panel.pending.is_none());
}

#[test]
fn duplicate_check_is_scoped_to_the_current_graph_and_ignores_the_edited_identity() {
    let (mut panel, mut ui, mut author) = fixture();
    let graph = author.context.graph.unwrap();
    let mut ids = SystemIdGenerator;
    let local = ids.generate();
    let definition = Arc::make_mut(&mut author.definition);
    definition.graphs[0].locals.push(LocalVariableDeclaration {
        id: local,
        name: "Amount".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(1),
    });
    definition.graphs.push(GraphDefinition {
        id: ids.generate(),
        name: "Other".into(),
        locals: vec![LocalVariableDeclaration {
            id: ids.generate(),
            name: "Speed".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(3),
        }],
        data: GraphData::default(),
    });
    for operation in [LOCAL_CREATE, LOCAL_SET] {
        author.availability.operations.insert(
            operation.into(),
            crate::blueprint_availability::BlueprintOperationState {
                enabled: true,
                reason: None,
            },
        );
    }
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "member-add-local");
    edit_text(&mut panel, &mut ui, "member-name", "Amount");
    let enter = UiAction::new(
        panel.control_id("member-name").unwrap(),
        UiActionKind::Submitted,
    );
    assert!(matches!(
        panel.action(&mut ui, &enter),
        MemberVariablesEvent::Handled
    ));
    assert_eq!(
        panel.dialog.as_ref().unwrap().error.as_deref(),
        Some("局部变量 Amount 已存在，请换个名称")
    );
    edit_text(&mut panel, &mut ui, "member-name", "Speed");
    let MemberVariablesEvent::Submit(submission) = panel.action(&mut ui, &enter) else {
        panic!("same name in a different graph or instance should be allowed");
    };
    assert_eq!(submission.request.operation.as_str(), LOCAL_CREATE);
    panel.finish_submission(&mut ui, &submission, Err("作者版本已变化".into()));
    assert_eq!(
        panel.dialog.as_ref().unwrap().error.as_deref(),
        Some("作者版本已变化")
    );
    click(&mut panel, &mut ui, "member-cancel");
    panel.selected = Some(MemberKey::Local(graph, local));
    click(&mut panel, &mut ui, "member-edit");
    edit_text(&mut panel, &mut ui, "member-initial", "2");
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberVariablesEvent::Submit(_)
    ));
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
    assert_eq!(panel.selected, Some(MemberKey::Instance(id)));
}

#[test]
fn create_receipt_crosses_only_a_temporary_read_gap_in_the_same_scope() {
    for case in [
        "before", "during", "after", "session", "project", "asset", "graph", "rejected",
    ] {
        let (mut panel, mut ui, mut author) = fixture();
        click(&mut panel, &mut ui, "member-add");
        edit_text(&mut panel, &mut ui, "member-name", "Boost");
        edit_text(&mut panel, &mut ui, "member-initial", "4");
        let MemberVariablesEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
        else {
            panic!("valid draft should submit");
        };
        if case == "before" {
            panel.finish_submission(&mut ui, &submission, Ok(MemberVariablesOutcome::Changed));
        }
        panel.clear_for_read_gap(&mut ui).unwrap();
        panel.clear_for_read_gap(&mut ui).unwrap();
        assert!(panel.context().is_none() && panel.visible.is_empty() && panel.dialog.is_none());
        match case {
            "session" => panel.set_author(&mut ui, None).unwrap(),
            "project" => author.context.project = SystemIdGenerator.generate(),
            "asset" => author.context.asset = SystemIdGenerator.generate(),
            "graph" => author.context.graph = None,
            _ => (),
        }
        if case == "rejected" {
            panel.finish_submission(&mut ui, &submission, Err("已拒绝".into()));
        } else if !matches!(case, "before" | "after") {
            panel.finish_submission(&mut ui, &submission, Ok(MemberVariablesOutcome::Changed));
        }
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
        if case == "after" {
            panel.finish_submission(&mut ui, &submission, Ok(MemberVariablesOutcome::Changed));
        }
        let expected =
            matches!(case, "before" | "during" | "after").then_some(MemberKey::Instance(id));
        assert_eq!(panel.selected, expected, "{case}");
        assert!(panel.pending.is_none(), "{case}");
    }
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
    panel.selected = Some(MemberKey::Instance(variable));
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
    assert_eq!(panel.selected, Some(MemberKey::Instance(variable)));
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
    panel.selected = Some(MemberKey::Instance(variable));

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

#[test]
fn sidebar_preserves_typed_draft_across_busy_and_submits_one_vector() {
    let (mut panel, mut ui, author) = fixture();
    let viewport = Vec2::new(296., 280.);
    ui.runtime_mut().update(viewport);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    ui.runtime_mut().update(viewport);
    pointer_click(&mut panel, &mut ui, viewport, "member-add");
    ui.runtime_mut().update(viewport);
    edit_text(&mut panel, &mut ui, "member-name", "Position");
    let index = PANEL_TYPES
        .iter()
        .position(|&(_, ty)| ty == PinType::Vector)
        .unwrap();
    let select = UiAction::new(
        panel.control_id("member-type").unwrap(),
        UiActionKind::SelectionChanged,
    )
    .with_value(UiActionValue::Selection {
        index,
        key: Some(eui::UiSelectionKey::Text(index.to_string())),
    });
    assert!(matches!(
        panel.action(&mut ui, &select),
        MemberVariablesEvent::Handled
    ));
    edit_text(&mut panel, &mut ui, "member-initial", "1, 2, 3");
    panel.suspend(&mut ui);
    assert!(panel.has_draft(ui.runtime().scene()));
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberVariablesEvent::Handled
    ));
    assert!(panel.pending.is_none());
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    ui.runtime_mut().update(viewport);
    let events = pointer_click(&mut panel, &mut ui, viewport, "member-apply");
    let mut submissions = events.into_iter().filter_map(|event| match event {
        MemberVariablesEvent::Submit(submission) => Some(submission),
        _ => None,
    });
    let submission = submissions
        .next()
        .expect("reachable submit in a small sidebar");
    assert!(submissions.next().is_none());
    assert_eq!(submission.context, author.context);
    assert_eq!(
        submission.request.operation.as_str(),
        "behavior.variable_create"
    );
    assert!(
        submission
            .request
            .arguments
            .iter()
            .any(|(key, value)| key.as_str() == "behavior.value"
                && value
                    == &blueprint_editor::behavior::author_value_semantic(&AuthorValue::Vector([
                        1., 2., 3.
                    ])))
    );
    panel.cancel_unconfirmed_draft(&mut ui);
    assert!(panel.pending.is_some());
    assert_eq!(author.definition.variables.len(), 1);
}

#[test]
fn graph_read_gap_preserves_variable_navigation_but_retires_the_old_form() {
    let (mut panel, mut ui, mut author) = fixture();
    let graph = SystemIdGenerator.generate();
    let definition = Arc::make_mut(&mut author.definition);
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "移动".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    let variable = &mut definition.variables[0];
    let id = variable.id;
    variable.data_type = PinType::Vector;
    variable.default = AuthorValue::Vector([1., 2., 3.]);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "member-toggle-search");
    edit_text(&mut panel, &mut ui, "member-search", "vector3");
    let row = panel.row_id(id).unwrap();
    let grid = panel.id("member-grid");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(grid, |widget| {
            let grid = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
            grid.set_expanded(row, true);
            grid.set_selected(Some(row));
        });
    panel.action(
        &mut ui,
        &UiAction::new(grid, UiActionKind::Activated).with_value(UiActionValue::Item {
            index: 0,
            id: row,
            key: None,
        }),
    );
    edit_text(&mut panel, &mut ui, "member-name", "DiscardMe");
    let apply = panel.control_id("member-apply").unwrap();
    panel.suspend_for_graph_change(&mut ui).unwrap();
    assert!(panel.control_id("member-name").is_none());
    assert!(
        panel
            .operation_reason(Operation::Edit(MemberKey::Instance(id)))
            .is_some()
    );
    author.context.graph = Some(graph);
    author.availability.context = author.context.graph_context();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert!(matches!(
        panel.action(&mut ui, &UiAction::new(apply, UiActionKind::Activated)),
        MemberVariablesEvent::Ignored
    ));
    assert!(panel.searching);
    assert_eq!(panel.query, "vector3");
    assert_eq!(panel.selected, Some(MemberKey::Instance(id)));
    ui.runtime()
        .scene()
        .with_widget(grid, |widget| {
            let grid = widget.as_any().downcast_ref::<TreeGrid>().unwrap();
            assert_eq!(grid.selected(), Some(row));
            assert_eq!(grid.is_expanded(row), Some(true));
        })
        .unwrap();
    click(&mut panel, &mut ui, "member-edit");
    assert_eq!(panel.dialog.as_ref().unwrap().baseline, author.context);
    author.context.project = SystemIdGenerator.generate();
    author.availability.context = author.context.graph_context();
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert!(!panel.searching && panel.query.is_empty());
    assert!(panel.selected.is_none() && panel.dialog.is_none());
}

#[test]
fn components_expand_without_producing_a_deletable_member_and_filter_by_type() {
    use eui::BoundedSemanticsWidget;
    let (mut panel, mut ui, mut author) = fixture();
    let id = SystemIdGenerator.generate();
    Arc::make_mut(&mut author.definition)
        .variables
        .push(VariableDeclaration {
            id,
            name: "Position".into(),
            data_type: PinType::Vector,
            default: AuthorValue::Vector([1., 2., 3.]),
        });
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "member-toggle-search");
    edit_text(&mut panel, &mut ui, "member-search", "vector3");
    let parent = panel.row_id(id).unwrap();
    assert_eq!(panel.visible.len(), 1);
    ui.runtime_mut().update(Vec2::new(328., 320.));
    let grid = panel.id("member-grid");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(grid, |widget| {
            let grid = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
            assert!(grid.set_expanded(parent, true));
            assert_eq!(
                grid.cell_marker(parent, 1),
                Some(BlueprintTypePalette::marker(PinType::Vector))
            );
            assert_eq!(
                grid.cell_marker(TreeGridRowId::new_v5(&parent, b"Z"), 1),
                Some(BlueprintTypePalette::marker(PinType::Number))
            );
            let rows = grid.semantics_children();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].semantics.label.as_deref(), Some("Position"));
            assert_eq!(
                rows[0].semantics.value.as_deref(),
                Some("类型: Vector3\n默认值: (1, 2, 3)")
            );
            assert_eq!(rows[0].children.len(), 3);
            assert_eq!(rows[0].children[2].semantics.label.as_deref(), Some("Z"));
        })
        .unwrap();
    let component = TreeGridRowId::new_v5(&parent, b"Z");
    panel.action(
        &mut ui,
        &UiAction::new(grid, UiActionKind::SelectionChanged).with_value(UiActionValue::Item {
            index: 3,
            id: component,
            key: None,
        }),
    );
    assert!(panel.selected.is_none());
    click(&mut panel, &mut ui, "member-remove");
    assert!(panel.control_id("member-confirm-delete").is_none());
    click(&mut panel, &mut ui, "member-toggle-search");
    assert_eq!(panel.visible.len(), 2);
}

#[test]
fn object_defaults_show_the_binding_and_rename_preserves_its_identity() {
    let (mut panel, mut ui, mut author) = fixture();
    let binding = SystemIdGenerator.generate();
    let id = SystemIdGenerator.generate();
    let definition = Arc::make_mut(&mut author.definition);
    definition
        .bindings
        .push(blueprint_editor::BindingDeclaration {
            id: binding,
            name: "Player".into(),
            kind: blueprint_editor::BindingKind::LocalTarget,
        });
    definition.variables.push(VariableDeclaration {
        id,
        name: "Target".into(),
        data_type: PinType::Object,
        default: AuthorValue::Binding(binding),
    });
    advance(&mut author);
    panel.set_author(&mut ui, Some(author)).unwrap();
    panel.selected = Some(MemberKey::Instance(id));
    click(&mut panel, &mut ui, "member-edit");
    let label = panel.control_id("member-object").unwrap();
    ui.runtime()
        .scene()
        .with_widget(label, |widget| {
            assert_eq!(
                widget.as_any().downcast_ref::<eui::Label>().unwrap().text(),
                "Player"
            );
        })
        .unwrap();
    edit_text(&mut panel, &mut ui, "member-name", "NewTarget");
    let MemberVariablesEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
    else {
        panic!("a rename should preserve the existing object binding")
    };
    let expected =
        blueprint_editor::behavior::author_value_semantic(&AuthorValue::Binding(binding));
    assert!(
        submission
            .request
            .arguments
            .iter()
            .any(|(key, value)| key.as_str() == "behavior.value" && value == &expected)
    );
}

#[test]
fn named_struct_uses_declared_field_order_and_edits_the_original_field_ids() {
    use blueprint_editor::StructFieldDeclaration;
    use eui::BoundedSemanticsWidget;
    let (mut panel, mut ui, mut author) = fixture();
    let type_id = SystemIdGenerator.generate();
    let ty = PinType::NamedType(type_id);
    let id = SystemIdGenerator.generate();
    let fields: Vec<_> = ["X", "Y", "Z", "W"]
        .into_iter()
        .map(|name| StructFieldDeclaration {
            id: SystemIdGenerator.generate(),
            name: name.into(),
            data_type: PinType::Number,
            numeric: None,
        })
        .collect();
    let w = fields[3].id;
    let initial: BTreeMap<_, _> = fields
        .iter()
        .enumerate()
        .map(|(index, field)| (field.id, AuthorValue::Number(index as f64)))
        .collect();
    let definition = Arc::make_mut(&mut author.definition);
    definition.types.push(TypeDeclaration {
        id: type_id,
        name: "ProjectRotation".into(),
        body: TypeDeclarationKind::Struct { fields },
    });
    definition.variables.push(VariableDeclaration {
        id,
        name: "Rotation".into(),
        data_type: ty,
        default: AuthorValue::Struct {
            ty,
            fields: initial.clone(),
        },
    });
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let parent = panel.row_id(id).unwrap();
    ui.runtime_mut().update(Vec2::new(328., 320.));
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(panel.id("member-grid"), |widget| {
            let grid = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
            assert!(grid.set_expanded(parent, true));
            let rows = grid.semantics_children();
            assert_eq!(
                rows[1].semantics.value.as_deref(),
                Some("类型: ProjectRotation\n默认值: (0, 1, 2, 3)")
            );
            assert_eq!(rows[1].children[3].semantics.label.as_deref(), Some("W"));
        })
        .unwrap();

    panel.selected = Some(MemberKey::Instance(id));
    click(&mut panel, &mut ui, "member-edit");
    let path = panel
        .outputs_mut()
        .iter()
        .find_map(|out| out.id("slot-path"))
        .unwrap();
    let index = ui
        .runtime()
        .scene()
        .with_widget(path, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .options()
                .iter()
                .position(|option| option.label() == "值.W")
                .unwrap()
        })
        .unwrap();
    let select =
        UiAction::new(path, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
            index,
            key: Some(eui::UiSelectionKey::Text(index.to_string())),
        });
    assert!(matches!(
        panel.action(&mut ui, &select),
        MemberVariablesEvent::Handled
    ));
    let field = panel
        .outputs_mut()
        .iter()
        .find_map(|out| out.id("slot-value"))
        .unwrap();
    let edit = UiAction::new(field, UiActionKind::ValueChanged)
        .with_value(UiActionValue::Text("1".into()));
    assert!(matches!(
        panel.action(&mut ui, &edit),
        MemberVariablesEvent::Handled
    ));
    assert!(panel.pending.is_none());
    let MemberVariablesEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
    else {
        panic!("typed field edit should confirm once")
    };
    assert!(submission.request.target == variable_ref(author.context, id));
    let mut fields = initial;
    fields.insert(w, AuthorValue::Number(1.));
    let expected =
        blueprint_editor::behavior::author_value_semantic(&AuthorValue::Struct { ty, fields });
    assert!(
        submission
            .request
            .arguments
            .iter()
            .any(|(key, value)| key.as_str() == "behavior.value" && value == &expected)
    );
}

#[test]
fn read_gap_restores_only_a_visible_selection_until_session_reset() {
    let (mut panel, mut ui, mut author) = fixture();
    let id = author.definition.variables[0].id;
    let row = panel.row_id(id).unwrap();
    let grid = panel.control_id("member-grid").unwrap();
    panel.action(
        &mut ui,
        &UiAction::new(grid, UiActionKind::SelectionChanged).with_value(UiActionValue::Item {
            index: 1,
            id: row,
            key: None,
        }),
    );
    for _ in 0..2 {
        panel.clear_for_read_gap(&mut ui).unwrap();
        assert!(panel.context().is_none());
        assert!(panel.row_id(id).is_none());
    }
    std::sync::Arc::make_mut(&mut author.definition).variables[0].name = "Offset".into();
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert_eq!(panel.selected, Some(MemberKey::Instance(id)));
    panel.clear_for_read_gap(&mut ui).unwrap();
    panel.set_author(&mut ui, None).unwrap();
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert!(panel.selected.is_none());
}

#[test]
fn local_rows_are_scoped_and_old_dialog_cannot_follow_a_graph_switch() {
    let (mut panel, mut ui, mut author) = fixture();
    let mut ids = SystemIdGenerator;
    let graph = author.context.graph.unwrap();
    let other = ids.generate();
    let local = ids.generate();
    let definition = Arc::make_mut(&mut author.definition);
    definition.graphs[0].locals.push(LocalVariableDeclaration {
        id: local,
        name: "Speed".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(3),
    });
    definition.graphs.push(GraphDefinition {
        id: other,
        name: "Other".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    let key = MemberKey::Local(graph, local);
    let row = key.row(author.context);
    author.availability.operations.insert(
        LOCAL_SET.into(),
        crate::blueprint_availability::BlueprintOperationState {
            enabled: true,
            reason: None,
        },
    );
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert_eq!(panel.visible.len(), 2);
    assert_eq!(panel.visible[&row], key);
    panel.selected = Some(key);
    panel.clear_for_read_gap(&mut ui).unwrap();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert_eq!(panel.selected, Some(key));
    click(&mut panel, &mut ui, "member-edit");
    edit_text(&mut panel, &mut ui, "member-name", "DiscardMe");
    let apply = panel.control_id("member-apply").unwrap();
    author.context.graph = Some(other);
    author.availability.context = author.context.graph_context();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert!(panel.dialog.is_none() && panel.selected.is_none());
    assert_eq!(panel.visible.len(), 1);
    assert!(!panel.visible.contains_key(&row));
    assert!(panel.row_id(author.definition.variables[0].id).is_some());
    assert!(matches!(
        panel.action(&mut ui, &UiAction::new(apply, UiActionKind::Activated)),
        MemberVariablesEvent::Ignored
    ));
    assert!(panel.operation_reason(Operation::Edit(key)).is_some());
}

#[test]
fn variable_navigation_reveals_hidden_rows_and_cycles_only_matching_bindings() {
    let (mut panel, mut ui, mut author) = fixture();
    panel.enable_reference_navigation();
    let definition = Arc::make_mut(&mut author.definition);
    let variable = definition.variables[0].id;
    let local = SystemIdGenerator.generate();
    let graph = &mut definition.graphs[0];
    graph.locals.push(LocalVariableDeclaration {
        id: local,
        name: "Speed".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(3),
    });
    let mut add = |template, property| {
        let mut node = NodeData::new(SystemIdGenerator.generate(), template);
        node.title = "同名节点".into();
        node.property = property;
        let id = node.id;
        graph.data.push_node(node, [0., 0.]);
        id
    };
    let get = add(
        NodeTemplate::GetVariable,
        NodeProperty::Variable(Some(variable)),
    );
    let other = add(NodeTemplate::GetLocal, NodeProperty::Local(Some(local)));
    let set = add(
        NodeTemplate::SetVariable,
        NodeProperty::Variable(Some(variable)),
    );
    let context = author.context.graph_context().unwrap();
    let graph_id = graph.id;
    panel.set_author(&mut ui, Some(author)).unwrap();
    click(&mut panel, &mut ui, "member-toggle-search");
    edit_text(&mut panel, &mut ui, "member-search", "missing");
    assert!(panel.row_id(variable).is_none());
    panel.reveal_declaration(&mut ui, context, get).unwrap();
    assert_eq!(panel.selected, Some(MemberKey::Instance(variable)));
    assert_eq!(panel.next_reference(context, None), Some((get, 1, 2)));
    assert_eq!(panel.next_reference(context, Some(get)), Some((set, 2, 2)));
    assert_eq!(panel.next_reference(context, Some(set)), Some((get, 1, 2)));
    let source = panel.context().unwrap();
    let parent = TreeGridRowId::new_v5(&group_id(source), graph_id.to_string().as_bytes());
    let grid = panel.id("member-grid");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(grid, |w| {
            w.as_any_mut()
                .downcast_mut::<TreeGrid>()
                .unwrap()
                .set_expanded(parent, false);
        });
    panel.reveal_declaration(&mut ui, context, other).unwrap();
    let key = MemberKey::Local(graph_id, local);
    assert_eq!(panel.selected, Some(key));
    assert_eq!(panel.next_reference(context, None), Some((other, 1, 1)));
    ui.runtime()
        .scene()
        .with_widget(grid, |w| {
            let grid = w.as_any().downcast_ref::<TreeGrid>().unwrap();
            assert_eq!(grid.is_expanded(parent), Some(true));
            assert_eq!(grid.selected(), Some(key.row(source)));
        })
        .unwrap();
    let stale = crate::blueprint_actions::BlueprintEditContext {
        document_revision: 2,
        ..context
    };
    assert!(panel.reveal_declaration(&mut ui, stale, get).is_err());
    assert_eq!(panel.selected, Some(key));
    assert!(panel.next_reference(stale, None).is_none());
    assert!(panel.dialog.is_none() && panel.pending.is_none());
}
