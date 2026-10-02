use super::tests::{control, fixture_for};
use super::*;
use blueprint_editor::NodeTemplate;

fn click_at(scene: &mut eui::UiScene, viewport: math::Vec2, point: math::Vec2) -> Vec<UiAction> {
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

fn assert_modal_channel_layout(
    scene: &mut eui::UiScene,
    viewport: math::Vec2,
    modal: WidgetId,
    fields: [WidgetId; 4],
    expected_width: f32,
) {
    scene.update(viewport, Default::default());
    let content = scene
        .with_widget(modal, |widget| {
            let modal = widget.as_any().downcast_ref::<eui::Modal>().unwrap();
            assert!(modal.is_visible());
            modal.content_bounds()
        })
        .unwrap();
    assert!(
        scene
            .overlay_manager()
            .entries()
            .iter()
            .any(|entry| entry.owner == modal && entry.kind == eui::OverlayKind::Modal)
    );
    let geometry: Vec<_> = fields
        .into_iter()
        .map(|id| {
            let (bounds, preferred) = scene
                .with_widget(id, |widget| {
                    assert!(widget.as_any().is::<eui::TextInput>());
                    (widget.bounds(), widget.preferred_size())
                })
                .unwrap();
            eprintln!(
                "color channel id={id} preferred={preferred:?} bounds={bounds:?} modal={content:?}"
            );
            (id, bounds)
        })
        .collect();
    for (id, bounds) in geometry {
        assert!(
            bounds.width() >= expected_width,
            "channel width: {bounds:?}"
        );
        assert!(bounds.height() >= 24., "channel height: {bounds:?}");
        assert!(
            bounds.min.x >= content.min.x
                && bounds.min.y >= content.min.y
                && bounds.max.x <= content.max.x
                && bounds.max.y <= content.max.y,
            "channel outside Modal content: {bounds:?}, {content:?}"
        );
        let center = (bounds.min + bounds.max) * 0.5;
        assert_eq!(scene.hit_test_widget(center), Some(id));
        click_at(scene, viewport, center);
        assert_eq!(scene.focused_widget(), Some(id));
    }
}

#[test]
fn color_modal_channels_have_visible_bounds_and_accept_routed_pointer_focus() {
    let (views, mut ui, mut rows, graph, node, _) = fixture_for(NodeTemplate::Color);
    let viewport = math::Vec2::new(1280., 900.);
    ui.runtime_mut()
        .scene_mut()
        .update(viewport, Default::default());
    let swatch = control(&mut rows, "value", "blueprint-row-color");
    let center = ui
        .runtime()
        .scene()
        .with_widget(swatch, |widget| {
            (widget.bounds().min + widget.bounds().max) * 0.5
        })
        .unwrap();
    assert_eq!(ui.runtime().scene().hit_test_widget(center), Some(swatch));
    let actions = click_at(ui.runtime_mut().scene_mut(), viewport, center);
    assert!(
        actions
            .iter()
            .any(|action| action.source == swatch && action.kind == UiActionKind::Opened)
    );
    for action in actions {
        rows.handle_action(&action, &views, &mut ui);
    }
    let modal = control(&mut rows, "value", "blueprint-color-modal");
    let fields = [
        "blueprint-color-r",
        "blueprint-color-g",
        "blueprint-color-b",
        "blueprint-color-a",
    ]
    .map(|name| control(&mut rows, "value", name));
    assert_modal_channel_layout(ui.runtime_mut().scene_mut(), viewport, modal, fields, 70.);
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(
        graph.node(node).unwrap().property,
        blueprint_editor::NodeProperty::Color([1.; 4])
    );
}

#[test]
fn ui_color_modal_channels_have_visible_bounds_and_accept_routed_pointer_focus() {
    let styles = format!(
        "{}\n{}",
        include_str!("../../ui/ui/inspector_row.eui.css"),
        include_str!("../../ui/ui/inspector_color.eui.css")
    );
    let mut ui = eui::DeclarativeUi::new_with_theme(
        include_str!("../../ui/ui/inspector_color_row.eui.xml"),
        &styles,
        &eui::WidgetFactoryRegistry::new(),
        std::collections::BTreeMap::new(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let modal = ui.output().id("ui-color-modal").unwrap();
    let fields = ["ui-color-r", "ui-color-g", "ui-color-b", "ui-color-a"]
        .map(|name| ui.output().id(name).unwrap());
    let palette = ui.output().id("ui-color-palette").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(palette, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::ColorPicker>()
                .unwrap()
                .set_inline_palette(true);
        });
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(modal, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Modal>()
                .unwrap()
                .set_visible(true);
        });
    assert_modal_channel_layout(
        ui.runtime_mut().scene_mut(),
        math::Vec2::new(1280., 900.),
        modal,
        fields,
        48.,
    );
}

#[test]
fn color_picker_drag_and_release_are_only_drafts_confirm_is_one_original_command() {
    let (views, mut ui, mut rows, graph, node, context) = fixture_for(NodeTemplate::Color);
    let swatch = control(&mut rows, "value", "blueprint-row-color");
    rows.handle_action(
        &UiAction::new(swatch, UiActionKind::Opened),
        &views,
        &mut ui,
    );
    let palette = control(&mut rows, "value", "blueprint-color-palette");
    for kind in [UiActionKind::ValueChanged, UiActionKind::Completed] {
        rows.handle_action(
            &UiAction::new(palette, kind).with_value(UiActionValue::Color {
                rgba: [17, 24, 39, 128],
                source: None,
            }),
            &views,
            &mut ui,
        );
    }
    assert!(views.take_edit_actions().is_empty());
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert_eq!(
        graph.node(node).unwrap().property,
        blueprint_editor::NodeProperty::Color([1.; 4])
    );
    let source = control(&mut rows, "value", "blueprint-color-source");
    rows.handle_action(
        &UiAction::new(source, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("0.12345679, 0.2, 0.3, 0.5".into())),
        &views,
        &mut ui,
    );
    let confirm = control(&mut rows, "value", "blueprint-color-confirm");
    for _ in 0..2 {
        rows.handle_action(
            &UiAction::new(confirm, UiActionKind::Activated),
            &views,
            &mut ui,
        );
    }
    let actions = views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].context, context);
    assert!(
        matches!(&actions[0].kind, blueprint_editor::BlueprintEditKind::SetProperty { node: target, name, value: cell_semantics::SemanticValue::List(value) } if *target == node && name == "blueprint.value" && value[3] == cell_semantics::SemanticValue::Number(0.5))
    );
}
#[test]
fn color_cancel_invalid_value_and_revision_change_never_change_author_data() {
    let (views, mut ui, mut rows, graph, node, context) = fixture_for(NodeTemplate::Color);
    for dismissed in [false, true] {
        let swatch = control(&mut rows, "value", "blueprint-row-color");
        rows.handle_action(
            &UiAction::new(swatch, UiActionKind::Opened),
            &views,
            &mut ui,
        );
        let source = control(&mut rows, "value", "blueprint-color-source");
        rows.handle_action(
            &UiAction::new(source, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("0, 0, 0, NaN".into())),
            &views,
            &mut ui,
        );
        let confirm = control(&mut rows, "value", "blueprint-color-confirm");
        rows.handle_action(
            &UiAction::new(confirm, UiActionKind::Activated),
            &views,
            &mut ui,
        );
        assert!(views.take_edit_actions().is_empty());
        let (name, kind) = if dismissed {
            ("blueprint-color-modal", UiActionKind::Dismissed)
        } else {
            ("blueprint-color-cancel", UiActionKind::Activated)
        };
        let cancel = control(&mut rows, "value", name);
        rows.handle_action(&UiAction::new(cancel, kind), &views, &mut ui);
        assert!(rows.color_draft.is_none());
    }
    let swatch = control(&mut rows, "value", "blueprint-row-color");
    rows.handle_action(
        &UiAction::new(swatch, UiActionKind::Opened),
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
    assert!(rows.color_draft.is_none());
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(
        graph.node(node).unwrap().property,
        blueprint_editor::NodeProperty::Color([1.; 4])
    );
}

#[test]
fn unchanged_float_color_source_closes_without_formatting_author_values() {
    let (views, mut ui, mut rows, _, _, _) = fixture_for(NodeTemplate::Color);
    let swatch = control(&mut rows, "value", "blueprint-row-color");
    rows.handle_action(
        &UiAction::new(swatch, UiActionKind::Opened),
        &views,
        &mut ui,
    );
    let source = control(&mut rows, "value", "blueprint-color-source");
    rows.handle_action(
        &UiAction::new(source, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("1.0, 1.0, 1.0, 1.0".into())),
        &views,
        &mut ui,
    );
    let confirm = control(&mut rows, "value", "blueprint-color-confirm");
    rows.handle_action(
        &UiAction::new(confirm, UiActionKind::Activated),
        &views,
        &mut ui,
    );
    assert!(views.take_edit_actions().is_empty());
    assert!(rows.color_draft.is_none());
}
