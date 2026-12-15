use super::*;
use crate::{
    blueprint_actions::BlueprintVariableDropMode,
    blueprint_availability::{BlueprintOperationState, NODE_CREATE},
};
use eui::{OverlayKind, OverlayPointerPolicy, UiFrame, UiInputKey, UiModifiers};
use input::UiInputCollector;
use math::Rect;

const VIEWPORT: Vec2 = Vec2::new(328.0, 320.0);
const RELEASE: Vec2 = Vec2::new(410.0, 140.0);

fn geometry(author: &MemberVariablesAuthor) -> CanvasGeometry {
    CanvasGeometry {
        widget: WidgetId::new_v4(),
        bounds: Rect::from_min_max(Vec2::new(328.0, 0.0), Vec2::new(700.0, 320.0)),
        origin: Vec2::new(340.0, 30.0),
        scale: 2.0,
        lease: 1,
        context: author.context.graph_context().unwrap(),
    }
}

fn allow_drag(
    panel: &mut MemberVariablesPanel,
    ui: &mut DeclarativeUi,
    author: &mut MemberVariablesAuthor,
) -> CanvasGeometry {
    author.availability.operations.insert(
        NODE_CREATE.into(),
        BlueprintOperationState {
            enabled: true,
            reason: None,
        },
    );
    panel.set_author(ui, Some(author.clone())).unwrap();
    let target = geometry(author);
    panel.set_drop_geometry(ui, Some(target));
    target
}

fn tick(ui: &mut DeclarativeUi, input: &mut UiInputCollector) -> UiFrame {
    ui.runtime_mut()
        .update_with_input(VIEWPORT, &input.next_frame_with_delta(None, 0.0))
}

fn grid<R>(
    panel: &MemberVariablesPanel,
    ui: &DeclarativeUi,
    read: impl FnOnce(&TreeGrid) -> R,
) -> R {
    ui.runtime()
        .scene()
        .with_widget(panel.id("member-grid"), |widget| {
            read(widget.as_any().downcast_ref::<TreeGrid>().unwrap())
        })
        .unwrap()
}

fn row_bounds(panel: &MemberVariablesPanel, ui: &DeclarativeUi, id: TreeGridRowId) -> Rect {
    grid(panel, ui, |grid| grid.row_bounds(id).unwrap())
}

fn center(rect: Rect) -> Vec2 {
    (rect.min + rect.max) * 0.5
}

fn begin(input: &mut UiInputCollector, at: Vec2) {
    input.pointer_moved(at);
    input.primary_pressed();
}

fn preview(panel: &MemberVariablesPanel, ui: &DeclarativeUi) -> Option<Rect> {
    ui.runtime()
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| {
            entry.owner == panel.id("member-grid") && entry.kind == OverlayKind::DragPreview
        })
        .map(|entry| {
            assert_eq!(entry.pointer_policy, OverlayPointerPolicy::PassThrough);
            entry.bounds
        })
}

#[test]
fn real_drag_freezes_member_source_and_resolves_modifiers_only_at_release() {
    let (mut panel, mut ui, mut author) = fixture();
    let target = allow_drag(&mut panel, &mut ui, &mut author);
    let member = author.definition.variables[0].id;
    let row = panel.row_id(member).unwrap();
    let mut input = UiInputCollector::default();
    tick(&mut ui, &mut input);
    let start = center(row_bounds(&panel, &ui, row));

    for (modifiers, mode) in [
        (UiModifiers::default(), BlueprintVariableDropMode::Choose),
        (
            UiModifiers {
                command: true,
                ..Default::default()
            },
            BlueprintVariableDropMode::Get,
        ),
        (
            UiModifiers {
                control: true,
                ..Default::default()
            },
            BlueprintVariableDropMode::Get,
        ),
        (
            UiModifiers {
                alt: true,
                ..Default::default()
            },
            BlueprintVariableDropMode::Set,
        ),
        (
            UiModifiers {
                command: true,
                alt: true,
                ..Default::default()
            },
            BlueprintVariableDropMode::Choose,
        ),
    ] {
        input.modifiers_input(UiModifiers::default());
        begin(&mut input, start);
        input.pointer_moved(start + Vec2::new(3.0, 0.0));
        tick(&mut ui, &mut input);
        assert!(panel.take_variable_drops().is_empty());
        assert!(preview(&panel, &ui).is_none());

        let pointer = RELEASE - Vec2::new(15.0, 0.0);
        input.pointer_moved(pointer);
        tick(&mut ui, &mut input);
        let drag_preview = preview(&panel, &ui).expect("label follows the captured pointer");
        assert_eq!(Vec2::new(drag_preview.max.x, drag_preview.min.y), pointer);
        assert!(drag_preview.width() < 192.);
        assert!(panel.take_variable_drops().is_empty());

        input.modifiers_input(modifiers);
        input.pointer_moved(RELEASE);
        input.primary_released();
        let frame = tick(&mut ui, &mut input);
        assert!(!frame.actions.iter().any(|action| matches!(
            action.kind,
            UiActionKind::SelectionChanged | UiActionKind::Activated
        )));
        assert!(preview(&panel, &ui).is_none());
        assert_eq!(
            panel.take_variable_drops(),
            [BlueprintVariableDrop {
                context: target.context,
                geometry: target,
                variable: variable_ref(author.context, member),
                label: "Speed".into(),
                point: RELEASE,
                mode,
            }]
        );
        assert!(panel.take_variable_drops().is_empty());
    }

    input.modifiers_input(UiModifiers::default());
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    input.primary_released();
    tick(&mut ui, &mut input);
    assert_eq!(panel.take_variable_drops().len(), 1);

    // Movement below the threshold keeps the ordinary tree click and keyboard activation.
    begin(&mut input, start);
    input.pointer_moved(start + Vec2::new(3.0, 0.0));
    input.primary_released();
    for action in tick(&mut ui, &mut input).actions {
        panel.action(&mut ui, &action);
    }
    assert_eq!(panel.selected, Some(MemberKey::Instance(member)));
    input.key_input(UiInputKey::Enter, true, false);
    input.key_input(UiInputKey::Enter, false, false);
    for action in tick(&mut ui, &mut input).actions {
        panel.action(&mut ui, &action);
    }
    assert!(panel.control_id("member-name").is_some());
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    input.primary_released();
    tick(&mut ui, &mut input);
    assert!(panel.take_variable_drops().is_empty());
}

#[test]
fn source_and_geometry_changes_retire_capture_preview_and_queued_intents() {
    let (mut panel, mut ui, mut author) = fixture();
    let initial = allow_drag(&mut panel, &mut ui, &mut author);
    let row = panel.row_id(author.definition.variables[0].id).unwrap();
    let mut input = UiInputCollector::default();
    tick(&mut ui, &mut input);
    let start = center(row_bounds(&panel, &ui, row));

    // A changed camera invalidates the old lease even when it is restored before release.
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_some());
    panel.set_drop_geometry(
        &mut ui,
        Some(CanvasGeometry {
            lease: initial.lease + 1,
            ..initial
        }),
    );
    panel.set_drop_geometry(&mut ui, Some(initial));
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_none());
    input.primary_released();
    tick(&mut ui, &mut input);
    assert!(panel.take_variable_drops().is_empty());

    // Escape cancels the gesture even while the captured pointer is outside the panel.
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    tick(&mut ui, &mut input);
    input.key_input(UiInputKey::Escape, true, false);
    input.key_input(UiInputKey::Escape, false, false);
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_none());
    input.primary_released();
    tick(&mut ui, &mut input);
    assert!(panel.take_variable_drops().is_empty());

    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_some());
    input.focus_lost();
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_none());
    assert!(panel.take_variable_drops().is_empty());
    input.focus_gained();
    tick(&mut ui, &mut input);

    // Busy retires a complete old release and forbids new ones until a fresh projection.
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    input.primary_released();
    tick(&mut ui, &mut input);
    panel.suspend(&mut ui);
    assert!(panel.take_variable_drops().is_empty());
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_none());
    input.primary_released();
    tick(&mut ui, &mut input);
    assert!(panel.take_variable_drops().is_empty());

    // A newer author revision prevents a release armed under the old version.
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_some());
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    panel.set_drop_geometry(&mut ui, Some(geometry(&author)));
    input.primary_released();
    tick(&mut ui, &mut input);
    assert!(panel.take_variable_drops().is_empty());

    author
        .availability
        .operations
        .get_mut(NODE_CREATE)
        .unwrap()
        .enabled = false;
    panel.set_author(&mut ui, Some(author)).unwrap();
    begin(&mut input, start);
    input.pointer_moved(RELEASE);
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_none());
    input.primary_released();
    tick(&mut ui, &mut input);
    assert!(panel.take_variable_drops().is_empty());
}

#[test]
fn components_disclosure_and_scrollbar_preserve_tree_input() {
    let (mut panel, mut ui, mut author) = fixture();
    let definition = Arc::make_mut(&mut author.definition);
    let member = &mut definition.variables[0];
    let id = member.id;
    member.data_type = PinType::Vector;
    member.default = AuthorValue::Vector([1.0, 2.0, 3.0]);
    definition
        .variables
        .extend((0..40).map(|index| VariableDeclaration {
            id: SystemIdGenerator.generate(),
            name: format!("Variable{index}"),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(0),
        }));
    advance(&mut author);
    allow_drag(&mut panel, &mut ui, &mut author);
    let mut input = UiInputCollector::default();
    tick(&mut ui, &mut input);

    let row = panel.row_id(id).unwrap();
    let parent = row_bounds(&panel, &ui, row);
    let disclosure = Vec2::new(parent.min.x + 12.0, center(parent).y);
    begin(&mut input, disclosure);
    input.primary_released();
    tick(&mut ui, &mut input);
    assert_eq!(grid(&panel, &ui, |grid| grid.is_expanded(row)), Some(true));

    let component = TreeGridRowId::new_v5(&row, b"X");
    for source in [disclosure, center(row_bounds(&panel, &ui, component))] {
        begin(&mut input, source);
        input.pointer_moved(RELEASE);
        tick(&mut ui, &mut input);
        assert!(preview(&panel, &ui).is_none());
        input.primary_released();
        tick(&mut ui, &mut input);
        assert!(panel.take_variable_drops().is_empty());
    }

    let body = grid(&panel, &ui, TreeGrid::body_bounds);
    input.pointer_moved(center(parent));
    input.scroll(Vec2::new(0.0, parent.height()));
    assert!(tick(&mut ui, &mut input).wheel_consumed);
    let offset = grid(&panel, &ui, TreeGrid::scroll_offset);
    assert!(offset > 0.0);
    begin(&mut input, Vec2::new(body.max.x - 1.0, body.min.y + 10.0));
    input.pointer_moved(Vec2::new(RELEASE.x, body.min.y + 100.0));
    tick(&mut ui, &mut input);
    assert!(preview(&panel, &ui).is_none());
    input.primary_released();
    tick(&mut ui, &mut input);
    assert!(grid(&panel, &ui, TreeGrid::scroll_offset) > offset);
    assert!(panel.take_variable_drops().is_empty());
}
