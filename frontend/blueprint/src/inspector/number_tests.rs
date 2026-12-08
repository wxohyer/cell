use super::*;
use crate::blueprint_actions::BlueprintEditAction;
use crate::blueprint_availability::{BlueprintAvailability, BlueprintOperationState};
use blueprint_editor::{BlueprintEditKind, BlueprintEditor, NodeId, NodeTemplate};
use cell_id::IdGeneratorExt;
use cell_semantics::SemanticValue;
use input::{UiInputCollector, UiInputCommand, UiInputKey};
use math::Vec2;
use std::sync::Arc;

const INPUT: &str = "blueprint-row-number";

struct Fixture {
    views: BlueprintViews,
    ui: DeclarativeUi,
    rows: BlueprintNodeInspector,
    graph: Arc<BlueprintEditor>,
    node: NodeId,
    context: BlueprintEditContext,
    id: WidgetId,
    input: UiInputCollector,
}

impl Fixture {
    fn new() -> Self {
        let (views, ui, mut rows, graph, node, context) =
            crate::inspector::tests::fixture_for(NodeTemplate::PrintString);
        let id = crate::inspector::tests::control(&mut rows, "print.duration", INPUT);
        Self {
            views,
            ui,
            rows,
            graph,
            node,
            context,
            id,
            input: Default::default(),
        }
    }

    fn frame(&mut self) {
        let frame = self.ui.runtime_mut().update_with_input(
            Vec2::new(400., 600.),
            &self.input.next_frame_with_delta(None, 0.),
        );
        for action in &frame.actions {
            self.rows.handle_action(action, &self.views, &mut self.ui);
        }
    }

    fn text(&mut self, text: &str) {
        self.ui.runtime_mut().focus_widget(self.id);
        self.frame();
        self.replace_text(text);
    }

    fn replace_text(&mut self, text: &str) {
        self.input.command(UiInputCommand::SelectAll);
        self.input.insert_text(text);
        self.frame();
    }

    fn number_field_point(&self) -> Vec2 {
        self.ui
            .runtime()
            .scene()
            .with_widget(self.id, |widget| {
                let bounds = widget.bounds();
                Vec2::new(bounds.min.x + 8., (bounds.min.y + bounds.max.y) * 0.5)
            })
            .unwrap()
    }

    fn click_number_field(&mut self) {
        self.input.pointer_moved(self.number_field_point());
        self.input.primary_pressed();
        self.frame();
        self.input.primary_released();
        self.frame();
        assert_eq!(self.ui.runtime().scene().focused_widget(), Some(self.id));
    }

    fn key(&mut self, key: UiInputKey) {
        self.input.key_input(key.clone(), true, false);
        self.frame();
        self.input.key_input(key, false, false);
        self.frame();
    }

    fn widget<T>(&self, read: impl FnOnce(&eui::InputNumber) -> T) -> T {
        self.ui
            .runtime()
            .scene()
            .with_widget(self.id, |w| read(w.as_any().downcast_ref().unwrap()))
            .unwrap()
    }

    fn draft(&self) -> bool {
        self.rows.has_unconfirmed_draft(self.ui.runtime().scene())
    }

    fn sync(&mut self) {
        self.rows.sync(&mut self.ui, &self.views).unwrap();
    }

    fn show_advanced(&mut self) {
        self.rows.handle_action(
            &crate::inspector::tests::group_action(&self.rows, ADVANCED_GROUP, true),
            &self.views,
            &mut self.ui,
        );
        crate::inspector::tests::settle_group_motion(&mut self.ui);
    }

    fn control(&mut self, field: Field) -> WidgetId {
        crate::inspector::tests::control(&mut self.rows, &field.key(), INPUT)
    }

    fn allow(&self, move_nodes: bool, set_property: bool) {
        self.views
            .set_operation_availability(BlueprintAvailability {
                context: Some(self.context),
                operations: [
                    ("blueprint.nodes_move", move_nodes),
                    ("blueprint.property_set", set_property),
                ]
                .into_iter()
                .map(|(operation, enabled)| {
                    (
                        operation.into(),
                        BlueprintOperationState {
                            enabled,
                            reason: Some(format!("denied {operation}")),
                        },
                    )
                })
                .collect(),
                ..Default::default()
            });
    }

    fn assert_command(&self, context: BlueprintEditContext, value: f64) -> BlueprintEditAction {
        let edits = self.views.take_edit_actions();
        assert!(
            matches!(edits.as_slice(), [edit] if edit.context == context
            && matches!(&edit.kind, BlueprintEditKind::SetProperty {
                node, name, value: SemanticValue::Number(actual),
            } if *node == self.node && name == "blueprint.duration" && actual.to_bits() == value.to_bits())),
            "{edits:?}"
        );
        edits.into_iter().next().unwrap()
    }
}

#[test]
fn inspector_geometry_pairs_remain_distinct_and_accessible_at_narrow_width() {
    let mut f = Fixture::new();
    let before = f.rows.work();
    f.show_advanced();
    // Print String also has a diagnostic field in Advanced.
    assert_eq!(f.rows.work().rows_created - before.rows_created, 3);
    let ids = [Field::X, Field::Y, Field::Width, Field::Height].map(|field| f.control(field));
    let scene = f.ui.runtime_mut().scene_mut();
    let width = 220.;
    scene.update(Vec2::new(width, 600.), Default::default());
    let bounds = ids.map(|id| scene.with_widget(id, |widget| widget.bounds()).unwrap());
    for (first, second) in [(bounds[0], bounds[1]), (bounds[2], bounds[3])] {
        assert_eq!(first.min.y, second.min.y);
        assert!(
            first.max.x <= second.min.x && second.max.x <= width,
            "{bounds:?}"
        );
        assert!(first.width() > 40. && second.width() > 40., "{bounds:?}");
    }
    assert!(bounds[0].min.y < bounds[2].min.y);
    for ((id, prefix), label) in ids
        .into_iter()
        .zip(["x", "y", "w", "h"])
        .zip(["位置 x", "位置 y", "尺寸 w", "尺寸 h"])
    {
        scene
            .with_widget(id, |widget| {
                let number = widget.as_any().downcast_ref::<eui::InputNumber>().unwrap();
                assert_eq!(number.prefix(), prefix);
                assert_eq!(number.format(), Some("%.0f"));
                assert!(number.drag_to_adjust());
            })
            .unwrap();
        let snapshot = scene
            .semantics_subtree_bounded(id, Default::default())
            .unwrap();
        assert_eq!(snapshot.nodes[0].semantics.label.as_deref(), Some(label));
    }
}

#[test]
fn inspector_secondary_geometry_drag_preserves_precision_and_confirms_or_cancels_once() {
    let mut f = Fixture::new();
    let original = Vec2::new(-19.75, 10.25);
    Arc::make_mut(&mut f.graph)
        .node_mut(f.node)
        .unwrap()
        .position = original;
    f.context.document_revision += 1;
    f.views.set_edit_context(Some(f.context), false, false);
    f.views
        .sync_author_snapshot(f.graph.clone(), f.context, Some(f.node), String::new());
    f.sync();
    f.show_advanced();
    f.id = f.control(Field::Y);

    f.click_number_field();
    f.key(UiInputKey::Enter);
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.widget(eui::InputNumber::value), f64::from(original.y));
    let other = f.control(Field::PrintDuration);
    f.ui.runtime_mut().focus_widget(other);
    f.frame();

    for confirm in [false, true] {
        let origin = f.number_field_point();
        assert_eq!(
            f.ui.runtime().scene().hit_test_widget(origin),
            Some(f.id),
            "geometry drag origin {origin:?}, confirm={confirm}"
        );
        f.input.pointer_moved(origin);
        f.input.primary_pressed();
        f.frame();
        for offset in [Vec2::new(8., 0.), Vec2::new(24., -40.)] {
            f.input.pointer_moved(origin + offset);
            f.frame();
            f.sync();
            assert!(
                f.draft(),
                "geometry drag offset {offset:?}, confirm={confirm}"
            );
            assert!(f.views.take_edit_actions().is_empty());
            assert_eq!(
                f.views.node_inspector_field(Field::Y).unwrap().value,
                "10.25"
            );
        }
        assert_eq!(f.widget(eui::InputNumber::value), 34.);
        if !confirm {
            f.key(UiInputKey::Escape);
        }
        f.input.primary_released();
        f.frame();
        let actions = f.views.take_edit_actions();
        if confirm {
            assert!(
                matches!(actions.as_slice(), [action]
                    if action.context == f.context
                    && action.kind == BlueprintEditKind::Move { node: f.node, position: Vec2::new(original.x, 34.) }
                ),
                "{actions:?}"
            );
        } else {
            assert!(actions.is_empty());
            assert_eq!(f.widget(eui::InputNumber::value), f64::from(original.y));
            assert!(!f.draft());
        }
    }
}

#[test]
fn inspector_geometry_rows_follow_their_own_capabilities_and_confirm_once() {
    for (field, move_nodes, set_property) in [
        (Field::X, true, false),
        (Field::Y, true, false),
        (Field::Width, false, true),
        (Field::Height, false, true),
    ] {
        let mut f = Fixture::new();
        f.show_advanced();
        let controls = [Field::X, Field::Y, Field::Width, Field::Height]
            .map(|field| (field, f.control(field)));
        let assert_editability = |f: &mut Fixture| {
            for (row_field, widget) in controls {
                assert_eq!(f.control(row_field), widget);
                assert_eq!(
                    f.ui.runtime().scene().with_widget(widget, |w| {
                        w.as_any()
                            .downcast_ref::<eui::InputNumber>()
                            .unwrap()
                            .is_read_only()
                    }),
                    Some(if matches!(row_field, Field::X | Field::Y) {
                        !move_nodes
                    } else {
                        !set_property
                    }),
                );
            }
        };
        let work = f.rows.work();
        // 在同一项目与文档修订上切换两种操作的准入。
        f.allow(!move_nodes, !set_property);
        f.sync();
        f.id = f.control(field);
        assert!(f.widget(eui::InputNumber::is_read_only));
        f.click_number_field();
        f.replace_text("125.5");
        assert!(!f.draft());
        assert!(f.rows.draft_leases.is_empty());
        f.key(UiInputKey::Enter);
        assert!(f.views.take_edit_actions().is_empty());

        f.allow(move_nodes, set_property);
        f.sync();
        assert_eq!(f.rows.work(), work);
        assert_editability(&mut f);
        let snapshot = f.views.inspector_snapshot().unwrap();
        assert_eq!(snapshot.position_editable, move_nodes);
        assert_eq!(snapshot.editable, set_property);
        let before = f.graph.node(f.node).unwrap().position;
        f.click_number_field();
        f.replace_text("125.5");
        assert!(f.draft());
        f.views.set_operation_availability(BlueprintAvailability {
            context: Some(f.context),
            pending: true,
            ..Default::default()
        });
        f.sync();
        assert_editability(&mut f);
        assert_eq!(f.rows.work(), work);
        assert!(f.draft());
        let snapshot = f.views.inspector_snapshot().unwrap();
        assert!(!snapshot.position_editable && !snapshot.editable);
        assert_eq!(
            f.rows.draft_leases.values().copied().collect::<Vec<_>>(),
            vec![f.context]
        );
        assert!(f.views.take_edit_actions().is_empty());
        f.allow(move_nodes, set_property);
        f.key(UiInputKey::Enter);
        let actions = f.views.take_edit_actions();
        let [action] = actions.as_slice() else {
            panic!("{field:?}: {actions:?}")
        };
        assert_eq!(action.context, f.context);
        match (field, &action.kind) {
            (Field::X, BlueprintEditKind::Move { node, position }) => {
                assert_eq!((*node, *position), (f.node, Vec2::new(125.5, before.y)));
            }
            (Field::Y, BlueprintEditKind::Move { node, position }) => {
                assert_eq!((*node, *position), (f.node, Vec2::new(before.x, 125.5)));
            }
            (
                Field::Width | Field::Height,
                BlueprintEditKind::SetProperty { node, name, value },
            ) => {
                assert_eq!(*node, f.node);
                let expected = if field == Field::Width {
                    "blueprint.width"
                } else {
                    "blueprint.height"
                };
                assert_eq!(name, expected);
                assert_eq!(*value, SemanticValue::Number(125.5));
            }
            _ => panic!("{field:?}: {action:?}"),
        }
        f.key(UiInputKey::Enter);
        assert!(f.views.take_edit_actions().is_empty());
    }
}

#[test]
fn inspector_geometry_rechecks_same_context_capabilities_at_confirm_and_dispatch() {
    for (field, move_nodes, set_property) in [(Field::X, true, false), (Field::Width, false, true)]
    {
        let mut f = Fixture::new();
        f.show_advanced();
        f.allow(move_nodes, set_property);
        f.sync();
        f.id = f.control(field);
        let before = f.widget(eui::InputNumber::value);

        f.click_number_field();
        f.replace_text("125.5");
        assert!(f.draft());
        // 操作准入可在上一帧绘制完成后变化。
        f.allow(!move_nodes, !set_property);
        f.key(UiInputKey::Enter);
        assert!(f.views.take_edit_actions().is_empty());
        assert!(f.views.inspector_snapshot().unwrap().pending.is_none());
        assert_eq!(f.widget(eui::InputNumber::value), before);

        f.allow(move_nodes, set_property);
        f.sync();
        f.click_number_field();
        f.replace_text("125.5");
        f.key(UiInputKey::Enter);
        assert!(f.views.inspector_snapshot().unwrap().pending.is_some());
        f.allow(!move_nodes, !set_property);
        assert!(f.views.take_edit_actions().is_empty());
        assert!(f.views.inspector_snapshot().unwrap().pending.is_none());
        f.sync();
        assert!(f.widget(eui::InputNumber::is_read_only));
        assert_eq!(f.widget(eui::InputNumber::value), before);
    }
}

#[test]
fn input_number_keyboard_validates_and_confirms_exact_decimal_once() {
    let mut f = Fixture::new();
    let before = f.widget(eui::InputNumber::value);
    assert!(f.widget(|w| w.format() == Some("roundtrip")));
    f.text("7.875");
    assert!(f.draft());
    assert!(f.views.take_edit_actions().is_empty());
    f.key(UiInputKey::Escape);
    assert!(!f.draft());
    assert_eq!(f.widget(eui::InputNumber::value), before);
    assert!(f.views.take_edit_actions().is_empty());

    f.text("-3.125");
    f.key(UiInputKey::Enter);
    assert!(f.widget(|w| w.error().is_some()));
    assert_eq!(f.widget(eui::InputNumber::value), before);
    assert!(f.views.take_edit_actions().is_empty());
    f.text("1e999");
    f.key(UiInputKey::Enter);
    assert_eq!(f.widget(eui::InputNumber::value), before);
    assert!(f.views.take_edit_actions().is_empty());

    f.text("1.2345678901234567");
    assert!(f.draft());
    assert!(f.views.take_edit_actions().is_empty());
    f.key(UiInputKey::Enter);
    f.assert_command(f.context, 1.2345678901234567);
    assert!(!f.draft());
    assert_eq!(f.widget(eui::InputNumber::value), 1.2345678901234567);
    f.key(UiInputKey::Enter);
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(
        f.views
            .node_inspector_field(Field::PrintDuration)
            .unwrap()
            .value,
        before.to_string(),
    );
}

#[test]
fn input_number_drag_and_steps_end_once_and_rejected_feedback_restores_authority() {
    let mut f = Fixture::new();
    let before = f.widget(eui::InputNumber::value);
    let spinner =
        f.ui.runtime()
            .scene()
            .with_widget(f.id, |w| {
                Vec2::new(w.bounds().max.x - 10., w.bounds().min.y + 8.)
            })
            .unwrap();
    f.input.pointer_moved(spinner);
    f.input.primary_pressed();
    f.frame();
    for distance in [8., 17., 25.] {
        f.input.pointer_moved(spinner - Vec2::new(0., distance));
        f.frame();
        f.sync();
        assert!(f.views.take_edit_actions().is_empty());
    }
    assert!(f.draft());
    f.input.primary_released();
    f.frame();
    let preview = f.widget(eui::InputNumber::value);
    assert!(preview > before);
    let edit = f.assert_command(f.context, preview);
    let mut ids = cell_id::SequenceIdGenerator::new(870_100);
    let request = ids.generate();
    f.views.bind_field_submission(&edit, request, 7, 11);
    f.sync();
    assert_eq!(f.widget(eui::InputNumber::value), preview);
    f.views.field_submission_result(request, 7, 12, false);
    f.sync();
    assert_eq!(f.widget(eui::InputNumber::value), preview);
    f.views.field_submission_result(request, 7, 11, false);
    f.sync();
    assert_eq!(f.widget(eui::InputNumber::value), before);
    assert!(f.views.take_edit_actions().is_empty());

    f.ui.runtime_mut().focus_widget(f.id);
    f.frame();
    f.key(UiInputKey::ArrowUp);
    f.assert_command(f.context, before + 1.);
}

#[test]
fn input_number_ack_preserves_new_draft_and_blur_confirms_on_acknowledged_successor() {
    let mut f = Fixture::new();
    f.text("10.1");
    f.key(UiInputKey::Enter);
    let edit = f.assert_command(f.context, 10.1);
    let mut ids = cell_id::SequenceIdGenerator::new(870_200);
    let request = ids.generate();
    f.views.bind_field_submission(&edit, request, 7, 11);
    f.sync();
    f.text("20.2");
    assert!(f.draft());
    assert!(f.views.take_edit_actions().is_empty());

    let next = BlueprintEditContext {
        project_revision: cell_project::ProjectRevision::new(2),
        document_revision: 2,
        ..f.context
    };
    let mut graph = (*f.graph).clone();
    let blueprint_editor::NodeProperty::PrintString(print) =
        &mut graph.node_mut(f.node).unwrap().property
    else {
        panic!("Print String fixture");
    };
    print.duration = 10.1;
    f.views.field_submission_result(request, 7, 11, true);
    f.views
        .set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
            before: f.context,
            after: next,
        }));
    f.views.set_edit_context(Some(next), false, false);
    f.views
        .sync_author_snapshot(Arc::new(graph), next, Some(f.node), "accepted".into());
    f.sync();
    assert!(f.draft());
    let other = crate::inspector::tests::control(&mut f.rows, "print.text", "blueprint-row-text");
    f.ui.runtime_mut().focus_widget(other);
    f.frame();
    f.assert_command(next, 20.2);
    assert!(!f.draft());
}
