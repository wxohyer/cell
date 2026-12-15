use super::*;
use eui::{TextInput, UiInputKey};
use input::UiInputCollector;

const VIEWPORT: Vec2 = Vec2::new(328., 450.);

fn cell(
    panel: &MemberVariablesPanel,
    ui: &DeclarativeUi,
    row: TreeGridRowId,
    column: usize,
) -> Vec2 {
    ui.runtime()
        .scene()
        .with_widget(panel.id("member-grid"), |widget| {
            let grid = widget.as_any().downcast_ref::<TreeGrid>().unwrap();
            let bounds = grid.row_bounds(row).unwrap();
            let left: f32 = grid.columns()[..column]
                .iter()
                .map(TreeGridColumn::width)
                .sum();
            Vec2::new(
                bounds.min.x + left + grid.column_width(column).unwrap() / 2.,
                (bounds.min.y + bounds.max.y) / 2.,
            )
        })
        .unwrap()
}

fn dispatch(
    panel: &mut MemberVariablesPanel,
    ui: &mut DeclarativeUi,
    input: &mut UiInputCollector,
) -> Vec<MemberVariablesSubmission> {
    ui.runtime_mut()
        .update_with_input(VIEWPORT, &input.next_frame_with_delta(None, 0.))
        .actions
        .iter()
        .filter_map(|a| match panel.action(ui, a) {
            MemberVariablesEvent::Submit(s) => Some(s),
            _ => None,
        })
        .collect()
}

fn tap(
    panel: &mut MemberVariablesPanel,
    ui: &mut DeclarativeUi,
    input: &mut UiInputCollector,
    point: Vec2,
) {
    input.pointer_moved(point);
    input.primary_pressed();
    input.primary_released();
    assert!(dispatch(panel, ui, input).is_empty());
}

#[test]
fn double_click_opens_the_selected_column_in_the_original_row_without_a_modal() {
    let (mut panel, mut ui, author) = fixture();
    let row = panel.row_id(author.definition.variables[0].id).unwrap();
    let mut input = UiInputCollector::default();
    dispatch(&mut panel, &mut ui, &mut input);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    for column in 0..=2 {
        let point = cell(&panel, &ui, row, column);
        tap(&mut panel, &mut ui, &mut input, point);
        assert!(panel.dialog.is_none());
        panel.set_author(&mut ui, Some(author.clone())).unwrap();
        tap(&mut panel, &mut ui, &mut input, point);
        assert!(panel.dialog.is_some());
        dispatch(&mut panel, &mut ui, &mut input);
        let field = panel
            .control_id(["member-name", "member-type", "member-initial"][column])
            .unwrap();
        let scene = ui.runtime().scene();
        assert_eq!(scene.navigation_modal_scope(), None);
        assert_eq!(scene.focused_widget(), Some(field));
        let bounds = scene.with_widget(field, |w| w.bounds()).unwrap();
        let anchor = projection::read::<TreeGrid, _>(scene, panel.id("member-grid"), |grid| {
            grid.row_bounds(row).unwrap()
        })
        .unwrap();
        assert!(
            bounds.width() > 0.
                && bounds.height() > 0.
                && bounds.min.y >= anchor.min.y
                && bounds.max.y <= anchor.max.y,
            "{column}: {bounds:?} at {anchor:?}"
        );
        assert!(point.x >= bounds.min.x && point.x <= bounds.max.x);
        if column == 1 {
            assert_eq!(
                projection::read::<eui::Select, _>(scene, field, eui::Select::is_open),
                Some(true)
            );
        }
        if column < 2 {
            panel.cancel_unconfirmed_draft(&mut ui);
            dispatch(&mut panel, &mut ui, &mut input);
        }
    }
    dispatch(&mut panel, &mut ui, &mut input);
    let field = panel.control_id("member-initial").unwrap();
    assert!(panel.control_id("member-name").is_none() && panel.control_id("member-type").is_none());
    assert_eq!(ui.runtime().scene().focused_widget(), Some(field));
    assert_eq!(
        projection::read(ui.runtime().scene(), field, |w: &TextInput| w
            .text()
            .to_owned())
        .unwrap(),
        "12"
    );
}

fn open(
    panel: &mut MemberVariablesPanel,
    ui: &mut DeclarativeUi,
    input: &mut UiInputCollector,
    member: MemberKey,
) {
    dispatch(panel, ui, input);
    let point = cell(panel, ui, member.row(panel.context().unwrap()), 2);
    tap(panel, ui, input, point);
    assert!(panel.dialog.is_none());
    tap(panel, ui, input, point);
    dispatch(panel, ui, input);
}

fn press(input: &mut UiInputCollector, key: UiInputKey) {
    input.key_input(key.clone(), true, false);
    input.key_input(key, false, false);
}

fn check_value(
    submission: &MemberVariablesSubmission,
    member: MemberKey,
    name: &str,
    value: AuthorValue,
) {
    let request = &submission.request;
    assert_eq!(request.target, member.reference(submission.context));
    assert_eq!(request.operation.as_str(), Operation::Edit(member).name());
    let field = |key: &str| {
        request
            .arguments
            .iter()
            .find(|(k, _)| k.as_str() == key)
            .unwrap()
            .1
    };
    assert_eq!(field("behavior.name"), &SemanticValue::Text(name.into()));
    assert_eq!(
        field("behavior.value"),
        &blueprint_editor::behavior::author_value_semantic(&value)
    );
}

#[test]
fn real_integer_edit_preserves_i64_and_only_submits_the_chosen_row_once() {
    let (mut panel, mut ui, mut author) = fixture();
    let id = SystemIdGenerator.generate();
    Arc::make_mut(&mut author.definition)
        .variables
        .push(VariableDeclaration {
            id,
            name: "Other".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(i64::MAX),
        });
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let member = MemberKey::Instance(id);
    let mut input = UiInputCollector::default();
    open(&mut panel, &mut ui, &mut input, member);
    let field = panel.control_id("member-initial").unwrap();
    assert_eq!(
        projection::read(ui.runtime().scene(), field, |w: &TextInput| w
            .text()
            .to_string()),
        Some(i64::MAX.to_string())
    );
    input.insert_text("1.5");
    press(&mut input, UiInputKey::Enter);
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
    assert_eq!(
        projection::read(ui.runtime().scene(), field, |w: &TextInput| w
            .text()
            .to_string())
        .as_deref(),
        Some("1.5")
    );
    input.command(input::UiInputCommand::SelectAll);
    let val = 9007199254740993;
    input.insert_text(&val.to_string());
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
    press(&mut input, UiInputKey::Enter);
    let results = dispatch(&mut panel, &mut ui, &mut input);
    assert_eq!(results.len(), 1);
    check_value(&results[0], member, "Other", AuthorValue::Integer(val));
    assert_eq!(
        author.definition.variables[0].default,
        AuthorValue::Integer(12)
    );
    assert_eq!(
        author.definition.variables[1].default,
        AuthorValue::Integer(i64::MAX)
    );
    press(&mut input, UiInputKey::Enter);
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
}

#[test]
fn numbers_enter_and_pointer_confirm_flush_input_without_replacing_sibling_channels() {
    for (ty, old, key, expected) in [
        (
            PinType::Number,
            AuthorValue::Number(1.5),
            "member-number-0",
            AuthorValue::Number(-2.75),
        ),
        (
            PinType::Vector,
            AuthorValue::Vector([1., 2., 3.]),
            "member-number-1",
            AuthorValue::Vector([1., -2.75, 3.]),
        ),
        (
            PinType::Color,
            AuthorValue::Color([0., 1., 0.25, 0.5]),
            "member-number-3",
            AuthorValue::Color([0., 1., 0.25, 0.75]),
        ),
    ] {
        let (mut panel, mut ui, mut author) = fixture();
        let variable = &mut Arc::make_mut(&mut author.definition).variables[0];
        variable.data_type = ty;
        variable.default = old;
        let member = MemberKey::Instance(variable.id);
        advance(&mut author);
        panel.set_author(&mut ui, Some(author)).unwrap();
        let mut input = UiInputCollector::default();
        open(&mut panel, &mut ui, &mut input, member);
        let target = panel.control_id(key).unwrap();
        assert_eq!(
            ui.runtime().scene().focused_widget(),
            panel.control_id("member-number-0")
        );
        ui.runtime_mut().focus_widget(target);
        dispatch(&mut panel, &mut ui, &mut input);
        input.command(input::UiInputCommand::SelectAll);
        input.insert_text(if ty == PinType::Color {
            "0.75"
        } else {
            "-2.75"
        });
        assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
        assert!(panel.has_draft(ui.runtime().scene()));
        if ty == PinType::Vector {
            press(&mut input, UiInputKey::Enter);
        } else {
            let button = panel.control_id("member-apply").unwrap();
            let bounds = ui
                .runtime()
                .scene()
                .with_widget(button, |w| w.bounds())
                .unwrap();
            input.pointer_moved((bounds.min + bounds.max) * 0.5);
            input.primary_pressed();
            input.primary_released();
        }
        let results = dispatch(&mut panel, &mut ui, &mut input);
        assert_eq!(results.len(), 1, "{ty:?}");
        check_value(&results[0], member, "Speed", expected);
    }
}

#[test]
fn bool_checkbox_commits_to_local_only() {
    let (mut panel, mut ui, mut author) = fixture();
    let graph = &mut Arc::make_mut(&mut author.definition).graphs[0];
    let id = SystemIdGenerator.generate();
    graph.locals.push(LocalVariableDeclaration {
        id,
        name: "Enabled".into(),
        data_type: PinType::Boolean,
        default: AuthorValue::Boolean(false),
    });
    let member = MemberKey::Local(graph.id, id);
    author.availability.operations.insert(
        LOCAL_SET.into(),
        author.availability.operations[VARIABLE_SET].clone(),
    );
    advance(&mut author);
    panel.set_author(&mut ui, Some(author)).unwrap();
    let mut input = UiInputCollector::default();
    open(&mut panel, &mut ui, &mut input, member);
    assert_eq!(
        ui.runtime().scene().focused_widget(),
        panel.control_id("member-bool")
    );
    pointer_click(&mut panel, &mut ui, VIEWPORT, "member-bool");
    let MemberVariablesEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
    else {
        panic!("changed bool")
    };
    check_value(&submission, member, "Enabled", AuthorValue::Boolean(true));
}

#[test]
fn text_esc_readonly_and_runtime_mode_do_not_submit() {
    let (mut panel, mut ui, mut author) = fixture();
    let variable = &mut Arc::make_mut(&mut author.definition).variables[0];
    variable.data_type = PinType::Text;
    variable.default = AuthorValue::Text("初始值".into());
    let member = MemberKey::Instance(variable.id);
    advance(&mut author);
    author.availability.blocked_reason = Some("只读".into());
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let mut input = UiInputCollector::default();
    open(&mut panel, &mut ui, &mut input, member);
    assert!(panel.dialog.is_none());
    author.availability.blocked_reason = None;
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    panel.set_default_editing_enabled(&mut ui, false);
    open(&mut panel, &mut ui, &mut input, member);
    assert!(panel.dialog.is_none());
    panel.set_default_editing_enabled(&mut ui, true);
    for clear in ["esc", "run", "submit"] {
        open(&mut panel, &mut ui, &mut input, member);
        assert!(panel.dialog.is_some());
        input.insert_text("修改");
        assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
        match clear {
            "esc" => {
                press(&mut input, UiInputKey::Escape);
                assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
            }
            "run" => {
                let late = UiAction::new(
                    panel.control_id("member-apply").unwrap(),
                    UiActionKind::Activated,
                );
                panel.set_default_editing_enabled(&mut ui, false);
                assert!(matches!(
                    panel.action(&mut ui, &late),
                    MemberVariablesEvent::Ignored
                ));
                panel.set_default_editing_enabled(&mut ui, true);
            }
            _ => {
                press(&mut input, UiInputKey::Enter);
                let results = dispatch(&mut panel, &mut ui, &mut input);
                assert_eq!(results.len(), 1);
                check_value(
                    &results[0],
                    member,
                    "Speed",
                    AuthorValue::Text("修改".into()),
                );
                break;
            }
        }
        assert!(panel.dialog.is_none() && panel.pending.is_none());
    }
}

#[test]
fn create_in_tree_keeps_invalid_name_in_draft_and_enter_submits_once() {
    let (mut panel, mut ui, mut author) = fixture();
    let document = crate::test_support::MemberDocument::new();
    author.context = document.context;
    author.definition = document.definition.clone();
    author.availability.context = document.context.graph_context();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let mut input = UiInputCollector::default();
    dispatch(&mut panel, &mut ui, &mut input);
    let add = ui
        .runtime()
        .scene()
        .with_widget(panel.id("member-add"), |w| {
            (w.bounds().min + w.bounds().max) * 0.5
        })
        .unwrap();
    tap(&mut panel, &mut ui, &mut input, add);
    dispatch(&mut panel, &mut ui, &mut input);
    let name = panel.control_id("member-name").unwrap();
    let scene = ui.runtime().scene();
    assert_eq!(scene.navigation_modal_scope(), None);
    assert_eq!(scene.focused_widget(), Some(name));
    let bounds = scene.with_widget(name, |w| w.bounds()).unwrap();
    let top =
        projection::read::<TreeGrid, _>(scene, panel.id("member-grid"), |g| g.body_bounds().min.y)
            .unwrap();
    assert!((bounds.min.y - top).abs() < 6. && bounds.width() > 0.);
    press(&mut input, UiInputKey::Enter);
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
    assert_eq!(panel.control_id("member-name"), Some(name));
    assert!(
        projection::read::<Typography, _>(
            ui.runtime().scene(),
            panel.control_id("member-status").unwrap(),
            |w| w.text_content().contains("名称")
        )
        .unwrap()
    );
    input.insert_text("draft");
    dispatch(&mut panel, &mut ui, &mut input);
    press(&mut input, UiInputKey::Escape);
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
    assert!(panel.dialog.is_none() && panel.pending.is_none());
    dispatch(&mut panel, &mut ui, &mut input);
    tap(&mut panel, &mut ui, &mut input, add);
    dispatch(&mut panel, &mut ui, &mut input);
    input.insert_text("NewSpeed");
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
    press(&mut input, UiInputKey::Enter);
    let submitted = dispatch(&mut panel, &mut ui, &mut input);
    assert_eq!(submitted.len(), 1);
    assert_eq!(submitted[0].request.operation.as_str(), VARIABLE_CREATE);
    assert_eq!(
        submitted[0].request.arguments.get("behavior.name"),
        Some(&SemanticValue::Text("NewSpeed".into()))
    );
    assert_eq!(submitted[0].context, author.context);
    assert_eq!(panel.visible.len(), document.definition.variables.len());
    let reopened = document.apply_and_decode(&submitted[0].request);
    let created = reopened
        .variables
        .iter()
        .find(|v| v.name == "NewSpeed")
        .unwrap();
    assert_eq!(created.default, AuthorValue::Integer(0));
    press(&mut input, UiInputKey::Enter);
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
}

#[test]
fn rename_with_enter_preserves_original_id_type_and_default() {
    let (mut panel, mut ui, author) = fixture();
    let mut input = UiInputCollector::default();
    dispatch(&mut panel, &mut ui, &mut input);
    let member = MemberKey::Instance(author.definition.variables[0].id);
    let point = cell(&panel, &ui, member.row(author.context), 0);
    for _ in 0..2 {
        tap(&mut panel, &mut ui, &mut input, point);
    }
    dispatch(&mut panel, &mut ui, &mut input);
    input.insert_text("Velocity");
    assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
    press(&mut input, UiInputKey::Enter);
    let submitted = dispatch(&mut panel, &mut ui, &mut input);
    assert_eq!(submitted.len(), 1);
    check_value(&submitted[0], member, "Velocity", AuthorValue::Integer(12));
}

#[test]
fn inline_type_picker_keeps_the_old_value_or_rejects_a_lossy_change() {
    for original in [12_i64, 9_007_199_254_740_993] {
        let (mut panel, mut ui, mut author) = fixture();
        let variable = &mut Arc::make_mut(&mut author.definition).variables[0];
        variable.default = AuthorValue::Integer(original);
        let member = MemberKey::Instance(variable.id);
        advance(&mut author);
        panel.set_author(&mut ui, Some(author.clone())).unwrap();
        let mut input = UiInputCollector::default();
        dispatch(&mut panel, &mut ui, &mut input);
        let point = cell(&panel, &ui, member.row(author.context), 1);
        for _ in 0..2 {
            tap(&mut panel, &mut ui, &mut input, point);
        }
        dispatch(&mut panel, &mut ui, &mut input);
        let field = panel.control_id("member-type").unwrap();
        // Int → Float. The first Enter accepts only the draft's type.
        for key in [UiInputKey::ArrowDown, UiInputKey::Enter] {
            press(&mut input, key);
            assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
        }
        dispatch(&mut panel, &mut ui, &mut input);
        let selected =
            projection::read::<eui::Select, _>(ui.runtime().scene(), field, eui::Select::selected)
                .unwrap()
                .unwrap();
        if original == 12 {
            assert_eq!(PANEL_TYPES[selected].1, PinType::Number);
            press(&mut input, UiInputKey::Enter);
            let submitted = dispatch(&mut panel, &mut ui, &mut input);
            assert_eq!(submitted.len(), 1);
            check_value(&submitted[0], member, "Speed", AuthorValue::Number(12.));
        } else {
            assert_eq!(PANEL_TYPES[selected].1, PinType::Integer);
            let status = panel.control_id("member-status").unwrap();
            assert!(
                projection::read::<Typography, _>(ui.runtime().scene(), status, |w| w
                    .text_content()
                    .contains("安全转换"))
                .unwrap()
            );
            press(&mut input, UiInputKey::Escape);
            assert!(dispatch(&mut panel, &mut ui, &mut input).is_empty());
            assert!(panel.pending.is_none() && panel.dialog.is_none());
        }
        assert_eq!(
            author.definition.variables[0].default,
            AuthorValue::Integer(original)
        );
    }
}
