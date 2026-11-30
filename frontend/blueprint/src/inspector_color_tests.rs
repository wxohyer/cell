use super::tests::{control, fixture_for};
use super::*;
use blueprint_editor::NodeTemplate;
use math::Vec2;

fn click_at(scene: &mut eui::UiScene, viewport: Vec2, point: Vec2) -> Vec<UiAction> {
    let mut actions = Vec::new();
    for down in [true, false] {
        actions.extend(
            scene
                .update(
                    viewport,
                    eui::UiInput {
                        pointer: Some(eui::PointerState {
                            position: point,
                            pressed: down,
                            released: !down,
                        }),
                        pointer_pressed: down,
                        ..Default::default()
                    },
                )
                .actions,
        );
    }
    actions
}

fn color_action(widget: WidgetId, kind: UiActionKind, rgba: [u8; 4]) -> UiAction {
    UiAction::new(widget, kind).with_value(UiActionValue::Color { rgba, source: None })
}

fn assert_color_edit(
    edits: &[crate::blueprint_actions::BlueprintEditAction],
    target: blueprint_editor::NodeId,
    property: &str,
    expected: [u8; 4],
) {
    let [edit] = edits else {
        panic!("expected one color edit, got {edits:?}")
    };
    let blueprint_editor::BlueprintEditKind::SetProperty {
        node,
        name,
        value: cell_semantics::SemanticValue::List(channels),
    } = &edit.kind
    else {
        panic!("expected an RGBA property edit: {edit:?}")
    };
    assert_eq!(*node, target);
    assert_eq!(name, property);
    assert_eq!(channels.len(), 4);
    for (channel, byte) in channels.iter().zip(expected) {
        let cell_semantics::SemanticValue::Number(value) = channel else {
            panic!("expected a numeric color component")
        };
        assert_eq!(*value as f32, f32::from(byte) / 255.);
    }
}

#[test]
fn print_color_popup_anchors_to_the_field_and_a_click_selects_its_preset() {
    let (views, mut ui, mut rows, _, node, _) = fixture_for(NodeTemplate::PrintString);
    let id = control(&mut rows, "print.color", "blueprint-row-color");
    let viewport = Vec2::new(570., 870.);
    let scene = ui.runtime_mut().scene_mut();
    scene.update(viewport, Default::default());
    let field = scene.with_widget(id, |w| w.bounds()).unwrap();
    for action in click_at(scene, viewport, (field.min + field.max) * 0.5) {
        rows.handle_action(&action, &views, &mut ui);
    }
    let scene = ui.runtime_mut().scene_mut();
    scene.update(viewport, Default::default());
    scene.render(viewport);
    let overlay = scene
        .overlay_manager()
        .entries()
        .iter()
        .find(|o| o.owner == id)
        .unwrap();
    assert_eq!(overlay.kind, eui::OverlayKind::ColorPicker);
    let popup = overlay.bounds;
    let (point, rgba) = scene
        .with_widget(id, |w| {
            let picker = w.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
            let group = &picker.preset_groups()[0];
            assert_eq!(group.label, "常用颜色");
            assert!(group.default_open);
            let style = picker.style();
            assert_eq!(group.colors.len(), 8);
            assert_eq!(style.preset_columns, 8);
            assert!((popup.max.x - field.max.x).abs() < 1.);
            assert!((popup.min.y - field.max.y - style.popup_gap).abs() < 1.);
            let green = 4;
            let x = popup.min.x
                + style.popup_padding.x
                + (style.preset_size + style.preset_gap) * green as f32
                + style.preset_size / 2.;
            let y = popup.max.y - style.popup_padding.y - style.preset_gap + style.section_gap
                - style.preset_size / 2.;
            (Vec2::new(x, y), group.colors[green].to_rgba())
        })
        .unwrap();
    let actions = click_at(scene, viewport, point);
    assert!(
        actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::EditConfirmed
            && matches!(a.value,UiActionValue::Color{rgba: v,..} if v==rgba)),
        "{actions:?}"
    );
    for action in actions {
        rows.handle_action(&action, &views, &mut ui);
    }
    let edits = views.take_edit_actions();
    assert_color_edit(&edits, node, "blueprint.text_color", rgba);
}

#[test]
fn color_cancel_or_late_confirmation_does_not_write_and_alpha_confirms_once() {
    let (views, mut ui, mut rows, graph, node, context) = fixture_for(NodeTemplate::Color);
    let picker = control(&mut rows, "value", "blueprint-row-color");
    let rgba = [17, 24, 39, 91];
    for kind in [
        UiActionKind::EditStarted,
        UiActionKind::ValueChanged,
        UiActionKind::EditCancelled,
        UiActionKind::EditConfirmed,
    ] {
        rows.handle_action(&color_action(picker, kind, rgba), &views, &mut ui);
    }
    assert!(views.take_edit_actions().is_empty());
    rows.handle_action(
        &color_action(picker, UiActionKind::EditStarted, rgba),
        &views,
        &mut ui,
    );
    let later = BlueprintEditContext {
        document_revision: 2,
        project_revision: cell_project::ProjectRevision::new(2),
        ..context
    };
    views.set_edit_context(Some(later), false, false);
    views.sync_author_snapshot(graph.clone(), later, Some(node), "later".into());
    rows.sync(&mut ui, &views).unwrap();
    rows.handle_action(
        &color_action(picker, UiActionKind::EditConfirmed, rgba),
        &views,
        &mut ui,
    );
    assert!(views.take_edit_actions().is_empty());
    for kind in [
        UiActionKind::EditStarted,
        UiActionKind::ValueChanged,
        UiActionKind::Completed,
    ] {
        rows.handle_action(&color_action(picker, kind, rgba), &views, &mut ui);
    }
    assert!(views.take_edit_actions().is_empty());
    for _ in 0..2 {
        rows.handle_action(
            &color_action(picker, UiActionKind::EditConfirmed, rgba),
            &views,
            &mut ui,
        );
    }
    let edits = views.take_edit_actions();
    assert_color_edit(&edits, node, "blueprint.value", rgba);
}

#[test]
fn confirming_the_displayed_swatch_preserves_legacy_named_color() {
    let (views, mut ui, mut rows, _, _, _) = fixture_for(NodeTemplate::PrintString);
    let picker = control(&mut rows, "print.color", "blueprint-row-color");
    for kind in [UiActionKind::EditStarted, UiActionKind::EditConfirmed] {
        rows.handle_action(
            &color_action(picker, kind, [0, 168, 255, 255]),
            &views,
            &mut ui,
        );
    }
    assert!(views.take_edit_actions().is_empty());
}
