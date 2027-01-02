use super::*;
use eui::{SemanticsAction, SemanticsActionRequest, UiActionKind, UiRuntime, UiScene};

const SIZE: Vec2 = Vec2::new(200., 40.);

#[test]
fn newly_mounted_alignment_uses_the_live_inspector_theme() {
    use crate::inspector::{InspectorPanel, InspectorRow};

    let group = eui::VBox::new();
    let mut rows = InspectorPanel::new(group.id());
    let mut scene = UiScene::new(group);
    let theme = Theme::light();
    scene.set_theme(theme).unwrap();
    rows.reconcile(&mut scene, &[0], |_| {
        let mut strip = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
        strip.set_selected(Some(AlignmentChoice::Start));
        let id = strip.id();
        Ok(InspectorRow::new(Box::new(strip), vec![], id))
    })
    .unwrap();
    let id = *rows.row(&0).unwrap();
    scene
        .with_widget(id, |widget| {
            let strip = widget
                .as_any()
                .downcast_ref::<AlignmentStripWidget>()
                .unwrap();
            assert_eq!(strip.control.style().background, theme.palette.elevated);
            assert_eq!(
                strip.control.style().visuals.selected.text,
                theme.palette.accent
            );
            assert_eq!(strip.selected(), Some(AlignmentChoice::Start));
        })
        .unwrap();
}

#[test]
fn adapter_keeps_one_retained_identity_four_options_and_original_text_protocol() {
    let widget = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
    let id = widget.id();
    let mut runtime = UiRuntime::new(UiScene::new(widget));
    runtime.update(SIZE);
    let tree = runtime.scene().semantics_tree().unwrap();
    let group = tree.find(id).unwrap();
    assert_eq!(group.children.len(), 4);
    let target = group.children[2].id;
    assert_ne!(target, id);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target,
        action: SemanticsAction::Activate,
    });
    let frame = runtime.update(SIZE);
    let actions: Vec<_> = frame
        .actions
        .iter()
        .filter(|a| a.kind == UiActionKind::SelectionChanged)
        .collect();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].source, id);
    assert_eq!(actions[0].value, UiActionValue::Text("End".into()));
    runtime
        .scene()
        .with_widget(id, |w| {
            assert_eq!(
                w.as_any()
                    .downcast_ref::<AlignmentStripWidget>()
                    .unwrap()
                    .selected(),
                None
            );
        })
        .unwrap();
}

#[test]
fn axis_projection_uses_physical_icons_or_neutral_labels_and_preserves_item_identity() {
    let mut widget = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
    widget.layout(Vec2::ZERO, SIZE);
    let ids: Vec<_> = widget
        .control
        .segments()
        .iter()
        .map(|item| item.id)
        .collect();
    widget.set_selected(Some(AlignmentChoice::Center));
    widget.mark_clean();
    widget.set_selected(Some(AlignmentChoice::Center));
    assert_eq!(widget.invalidation(), WidgetInvalidation::Clean);
    for (axis, expected, needs_layout) in [
        (
            AlignmentAxis::Vertical,
            Some([
                "align-top",
                "align-center-y",
                "align-bottom",
                "align-stretch-y",
            ]),
            false,
        ),
        (AlignmentAxis::Cross, None, true),
        (
            AlignmentAxis::Horizontal,
            Some([
                "align-left",
                "align-center-x",
                "align-right",
                "align-stretch-x",
            ]),
            true,
        ),
    ] {
        widget.mark_clean();
        widget.set_axis(axis);
        assert_eq!(widget.invalidation().needs_layout(), needs_layout);
        assert_eq!(
            widget
                .control
                .segments()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            ids
        );
        for (i, item) in widget.control.segments().iter().enumerate() {
            if let Some(names) = expected {
                assert_eq!(
                    item.icon.as_ref().map(|icon| icon.as_str()),
                    Some(format!("cell/editor/{}", names[i]).as_str())
                );
                assert!(item.label.is_empty());
            } else {
                assert!(item.icon.is_none());
                assert_eq!(item.label, ["起点", "居中", "终点", "拉伸"][i]);
            }
        }
        assert_eq!(widget.selected(), Some(AlignmentChoice::Center));
    }
    widget.set_selected(None);
    assert_eq!(widget.control.selected_index(), None);
    let dark = *widget.control.style();
    let light = Theme::light();
    widget.apply_theme(&light);
    let style = widget.control.style();
    assert_eq!(style.background, light.palette.elevated);
    assert_eq!(style.visuals.selected.fill, light.palette.surface);
    assert_eq!(style.visuals.selected.text, light.palette.accent);
    assert_eq!(style.visuals.selected.border, Some(light.palette.accent));
    assert_eq!(style.icon_size, 18.);
    assert_eq!(widget.selected(), None);
    widget.apply_theme(&Theme::dark());
    assert_eq!(widget.control.style(), &dark);
}

#[test]
fn axis_change_and_disable_retire_pointer_candidate() {
    for disable in [false, true] {
        let mut widget = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
        widget.set_selected(Some(AlignmentChoice::Start));
        let id = widget.id();
        let mut scene = UiScene::new(widget);
        scene.update(SIZE, eui::UiInput::default());
        let point = scene
            .with_widget(id, |w| {
                let widget = w.as_any().downcast_ref::<AlignmentStripWidget>().unwrap();
                let b = widget
                    .control
                    .segment_bounds(widget.control.segments()[2].id)
                    .unwrap();
                (b.min + b.max) * 0.5
            })
            .unwrap();
        let input = |pressed, released| eui::UiInput {
            pointer: Some(eui::PointerState {
                position: point,
                pressed,
                released,
            }),
            pointer_pressed: pressed,
            ..Default::default()
        };
        scene.update(SIZE, input(true, false));
        scene.with_widget_mut_preserving_structure(id, |w| {
            let widget = w.as_any_mut().downcast_mut::<AlignmentStripWidget>().unwrap();
            if disable {
                widget.set_enabled(false);
            } else {
                widget.set_axis(AlignmentAxis::Vertical);
            }
        });
        let frame = scene.update(SIZE, input(false, true));
        assert!(frame.actions.is_empty());
        assert_eq!(
            scene.with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<AlignmentStripWidget>()
                    .unwrap()
                    .selected()
            }),
            Some(Some(AlignmentChoice::Start))
        );
    }
}

#[test]
fn declarative_alignment_keeps_vertical_center_disabled_and_unspecified_mixed() {
    let mut factories = eui::WidgetFactoryRegistry::new();
    crate::register_declarative_factories(&mut factories).unwrap();
    for (attributes, expected, enabled) in [
        (
            "axis=\"vertical\" selected=\"Center\" disabled=\"true\"",
            Some(AlignmentChoice::Center),
            false,
        ),
        ("axis=\"horizontal\"", None, true),
    ] {
        let document =
            eui::UiDocument::parse(&format!("<AlignmentStrip id=\"a\" {attributes}/>")).unwrap();
        let mut output = document
            .build(&eui::StyleSheet::parse("").unwrap(), &factories)
            .unwrap();
        let id = output.id("a").unwrap();
        let scene = UiScene::from_boxed(output.take_root());
        scene
            .with_widget(id, |w| {
                let widget = w.as_any().downcast_ref::<AlignmentStripWidget>().unwrap();
                assert_eq!(widget.selected(), expected);
                assert_eq!(widget.is_enabled(), enabled);
                if expected.is_some() {
                    assert_eq!(widget.axis, AlignmentAxis::Vertical);
                }
            })
            .unwrap();
    }
}

#[test]
fn settled_same_host_projection_reuses_mesh_without_layout() {
    let mut widget = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
    widget.set_selected(Some(AlignmentChoice::Center));
    let id = widget.id();
    let mut runtime = UiRuntime::new(UiScene::new(widget));
    runtime.update(SIZE);
    runtime.advance_time(1.);
    let settled = runtime.update(SIZE);
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<AlignmentStripWidget>()
            .unwrap()
            .set_selected(Some(AlignmentChoice::Center));
    });
    let next = runtime.update(SIZE);
    assert_eq!(next.timings.layout_passes, 0);
    assert!(std::sync::Arc::ptr_eq(&settled.mesh, &next.mesh));
    runtime
        .scene()
        .with_widget(id, |w| assert!(!w.needs_frame()))
        .unwrap();
}

#[test]
fn real_scene_keyboard_choice_and_escape_cancel_share_controlled_path() {
    use input::{UiInputCollector, UiInputKey};
    let mut widget = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
    widget.set_selected(Some(AlignmentChoice::Start));
    let id = widget.id();
    let mut runtime = UiRuntime::new(UiScene::new(widget));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.key_input(UiInputKey::ArrowRight, true, false);
    let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    let actions: Vec<_> = frame
        .actions
        .iter()
        .filter(|a| a.source == id && a.kind == UiActionKind::SelectionChanged)
        .collect();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].value, UiActionValue::Text("Center".into()));
    input.key_input(UiInputKey::ArrowRight, false, false);
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    let point = runtime
        .scene()
        .with_widget(id, |w| {
            let w = w.as_any().downcast_ref::<AlignmentStripWidget>().unwrap();
            let b = w
                .control
                .segment_bounds(w.control.segments()[2].id)
                .unwrap();
            (b.min + b.max) * 0.5
        })
        .unwrap();
    input.pointer_moved(point);
    input.primary_pressed();
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    input.key_input(UiInputKey::Escape, true, false);
    let escape = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    assert!(
        escape
            .actions
            .iter()
            .all(|a| a.kind != UiActionKind::SelectionChanged)
    );
    input.primary_released();
    let released = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    assert!(
        released
            .actions
            .iter()
            .all(|a| a.kind != UiActionKind::SelectionChanged)
    );
    runtime
        .scene()
        .with_widget(id, |w| {
            assert_eq!(
                w.as_any()
                    .downcast_ref::<AlignmentStripWidget>()
                    .unwrap()
                    .selected(),
                Some(AlignmentChoice::Start)
            )
        })
        .unwrap();
}
