use eui::*;
use input::{UiInputCollector, UiInputCommand, UiInputKey};
use math::Vec2;

const SIZE: Vec2 = Vec2::new(500.0, 220.0);

fn setup(value: f64) -> (UiRuntime, WidgetId, WidgetId) {
    let mut number = InputNumber::new();
    number.set_value(value);
    let mut root = VBox::new();
    let id = root.push(number);
    let other = root.push(TextInput::new());
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    let position = runtime
        .scene()
        .with_widget(id, |w| w.bounds().min + Vec2::splat(15.0))
        .unwrap();
    runtime.pointer_moved(position);
    runtime.pointer_pressed();
    runtime.pointer_released();
    runtime.update(SIZE);
    assert_eq!(runtime.scene().focused_widget(), Some(id));
    // 下方键盘用例从文本末尾开始；指针点击会定位真实光标。
    let mut collector = UiInputCollector::default();
    collector.key_input(UiInputKey::End, true, false);
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0));
    (runtime, id, other)
}
fn inspect<T>(runtime: &UiRuntime, id: WidgetId, f: impl FnOnce(&InputNumber) -> T) -> T {
    runtime
        .scene()
        .with_widget(id, |w| f(w.as_any().downcast_ref::<InputNumber>().unwrap()))
        .unwrap()
}
fn mutate(runtime: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut InputNumber)) {
    runtime.scene_mut().with_widget_mut(id, |w| {
        f(w.as_any_mut().downcast_mut::<InputNumber>().unwrap())
    });
}
fn selected(runtime: &UiRuntime, id: WidgetId) -> Option<String> {
    inspect(runtime, id, |w| {
        w.clipboard_snapshot().unwrap().selected_text
    })
}
fn flush(runtime: &mut UiRuntime, collector: &mut UiInputCollector) -> UiFrame {
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0))
}
fn command(runtime: &mut UiRuntime, command: UiInputCommand) -> UiFrame {
    let mut collector = UiInputCollector::default();
    collector.command(command);
    flush(runtime, &mut collector)
}
fn changed(frame: &UiFrame, id: WidgetId) -> Vec<f64> {
    frame
        .actions
        .iter()
        .filter_map(|a| match (a.source == id, a.kind, &a.value) {
            (true, UiActionKind::ValueChanged, UiActionValue::Number(value)) => Some(*value),
            _ => None,
        })
        .collect()
}

#[test]
fn platform_select_all_replaces_negative_decimal_across_frame_partitions() {
    for split in [false, true] {
        let (mut runtime, id, _) = setup(-1.7);
        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::SelectAll);
        if split {
            flush(&mut runtime, &mut collector);
            assert_eq!(selected(&runtime, id).as_deref(), Some("-1.7"));
        }
        collector.insert_text("-3.25");
        if split {
            flush(&mut runtime, &mut collector);
        }
        collector.key_input(UiInputKey::Enter, true, false);
        let frame = flush(&mut runtime, &mut collector);
        assert_eq!(inspect(&runtime, id, InputNumber::value), -3.25);
        assert_eq!(changed(&frame, id), vec![-3.25]);
        assert_eq!(selected(&runtime, id), None);
        assert!(flush(&mut runtime, &mut collector).actions.is_empty());
    }
}

#[test]
fn backspace_and_delete_remove_selection_before_new_input() {
    for key in [UiInputKey::Backspace, UiInputKey::Delete] {
        for split in [false, true] {
            let (mut runtime, id, _) = setup(-12.75);
            let mut collector = UiInputCollector::default();
            collector.command(UiInputCommand::SelectAll);
            if split {
                flush(&mut runtime, &mut collector);
            }
            collector.key_input(key.clone(), true, false);
            if split {
                flush(&mut runtime, &mut collector);
                assert_eq!(selected(&runtime, id), None);
                assert_eq!(
                    inspect(&runtime, id, InputNumber::value),
                    -12.75,
                    "deleting a draft does not commit zero"
                );
            }
            collector.insert_text("4.5");
            collector.key_input(UiInputKey::Enter, true, false);
            let frame = flush(&mut runtime, &mut collector);
            assert_eq!(inspect(&runtime, id, InputNumber::value), 4.5);
            assert_eq!(changed(&frame, id), vec![4.5]);
        }
    }
}

#[test]
fn confirmed_paste_replaces_selection_and_late_paste_cannot_replace_newer_edit() {
    let (mut runtime, id, _) = setup(-1.7);
    // 同帧的两个命令均沿既有有序剪贴板事务路径执行。
    let mut collector = UiInputCollector::default();
    collector.command(UiInputCommand::SelectAll);
    collector.command(UiInputCommand::Paste);
    let request = flush(&mut runtime, &mut collector)
        .clipboard_requests
        .remove(0);
    assert_eq!(selected(&runtime, id).as_deref(), Some("-1.7"));
    runtime
        .scene_mut()
        .complete_clipboard(request.completion(Ok(Some("-3.5".into()))));
    let frame = runtime.update(SIZE);
    assert_eq!(frame.clipboard_reports[0].status, ClipboardStatus::Applied);
    assert_eq!(inspect(&runtime, id, InputNumber::value), -1.7);
    runtime.submit_text();
    assert_eq!(changed(&runtime.update(SIZE), id), vec![-3.5]);

    command(&mut runtime, UiInputCommand::SelectAll);
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    runtime.move_left();
    runtime.update(SIZE);
    runtime
        .scene_mut()
        .complete_clipboard(request.completion(Ok(Some("999".into()))));
    let frame = runtime.update(SIZE);
    assert_eq!(
        frame.clipboard_reports[0].status,
        ClipboardStatus::Rejected(ClipboardRejection::StaleTarget)
    );
    runtime.submit_text();
    runtime.update(SIZE);
    assert_eq!(inspect(&runtime, id, InputNumber::value), -3.5);
}

#[test]
fn invalid_paste_preserves_selection_and_cut_waits_for_confirmation() {
    let (mut runtime, id, _) = setup(-1.7);
    command(&mut runtime, UiInputCommand::SelectAll);
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    runtime
        .scene_mut()
        .complete_clipboard(request.completion(Ok(Some("letters".into()))));
    runtime.update(SIZE);
    assert_eq!(selected(&runtime, id).as_deref(), Some("-1.7"));
    let request = command(&mut runtime, UiInputCommand::Cut)
        .clipboard_requests
        .remove(0);
    assert_eq!(request.text.as_deref(), Some("-1.7"));
    assert_eq!(selected(&runtime, id).as_deref(), Some("-1.7"));
    runtime
        .scene_mut()
        .complete_clipboard(request.completion(Ok(None)));
    runtime.update(SIZE);
    assert_eq!(selected(&runtime, id), None);
    runtime.insert_text("8");
    runtime.submit_text();
    assert_eq!(changed(&runtime.update(SIZE), id), vec![8.0]);
}

#[test]
fn authoritative_update_discards_focused_draft_and_blur_cannot_overwrite_it() {
    let (mut runtime, id, other) = setup(-1.7);
    runtime.select_all();
    runtime.insert_text("-3");
    runtime.update(SIZE);
    // 重复视图刷新必须保留未确认草稿。
    mutate(&mut runtime, id, |w| w.set_value(-1.7));
    runtime.submit_text();
    assert_eq!(changed(&runtime.update(SIZE), id), vec![-3.0]);
    // 等价于字段仍聚焦时，ProjectSession 已完成一次 Undo。
    mutate(&mut runtime, id, |w| w.set_value(-1.7));
    runtime.focus_widget(other);
    let frame = runtime.update(SIZE);
    assert!(changed(&frame, id).is_empty());
    assert_eq!(inspect(&runtime, id, InputNumber::value), -1.7);

    runtime.focus_widget(id);
    runtime.select_all();
    runtime.insert_text("99");
    runtime.update(SIZE);
    mutate(&mut runtime, id, |w| w.set_value(7.0));
    runtime.focus_widget(other);
    assert!(changed(&runtime.update(SIZE), id).is_empty());
    assert_eq!(inspect(&runtime, id, InputNumber::value), 7.0);
    assert_eq!(selected(&runtime, id), None);
}

#[test]
fn stepping_dragging_and_blur_clear_selection_and_readonly_prevents_writes() {
    for read_only in [false, true] {
        let (mut runtime, id, other) = setup(12.0);
        mutate(&mut runtime, id, |w| w.set_read_only(read_only));
        command(&mut runtime, UiInputCommand::SelectAll);
        assert_eq!(selected(&runtime, id).as_deref(), Some("12"));
        if read_only {
            runtime.insert_text("9");
            runtime.backspace();
            runtime.delete();
            runtime.submit_text();
            assert!(changed(&runtime.update(SIZE), id).is_empty());
            assert_eq!(selected(&runtime, id).as_deref(), Some("12"));
            assert!(
                command(&mut runtime, UiInputCommand::Paste)
                    .clipboard_requests
                    .is_empty()
            );
            let copy = command(&mut runtime, UiInputCommand::Cut)
                .clipboard_requests
                .remove(0);
            assert_eq!(copy.operation, ClipboardOperation::Copy);
        }
        let position = runtime
            .scene()
            .with_widget(id, |w| {
                Vec2::new(w.bounds().max.x - 10.0, w.bounds().min.y + 8.0)
            })
            .unwrap();
        runtime.pointer_moved(position);
        runtime.pointer_pressed();
        runtime.pointer_released();
        runtime.update(SIZE);
        assert_eq!(
            inspect(&runtime, id, InputNumber::value),
            if read_only { 12.0 } else { 13.0 }
        );
        assert_eq!(
            selected(&runtime, id).as_deref(),
            if read_only { Some("12") } else { None }
        );
        command(&mut runtime, UiInputCommand::SelectAll);
        let position = runtime
            .scene()
            .with_widget(id, |w| w.bounds().min + Vec2::splat(15.0))
            .unwrap();
        runtime.pointer_moved(position);
        runtime.pointer_pressed();
        runtime.pointer_moved(position + Vec2::new(16.0, 0.0));
        runtime.pointer_released();
        runtime.update(SIZE);
        assert_eq!(
            inspect(&runtime, id, InputNumber::value),
            if read_only { 12.0 } else { 13.0 }
        );
        command(&mut runtime, UiInputCommand::SelectAll);
        runtime.focus_widget(other);
        runtime.update(SIZE);
        assert_eq!(selected(&runtime, id), None);
    }
}

#[test]
fn disabling_or_making_readonly_discards_draft_and_pending_selection() {
    for disabled in [false, true] {
        let (mut runtime, id, other) = setup(12.0);
        runtime.select_all();
        runtime.insert_text("99");
        runtime.select_all();
        runtime.update(SIZE);
        mutate(&mut runtime, id, |w| {
            if disabled {
                w.set_enabled(false)
            } else {
                w.set_read_only(true)
            }
        });
        runtime.focus_widget(other);
        assert!(changed(&runtime.update(SIZE), id).is_empty());
        assert_eq!(inspect(&runtime, id, InputNumber::value), 12.0);
        assert_eq!(selected(&runtime, id), None);
    }
}

#[test]
fn shift_navigation_selects_a_range_and_plain_arrows_collapse_it() {
    let mut number = InputNumber::new();
    // 此用例测试两位数字的选择；显式固定显示精度，
    // 避免默认格式的舍入影响选择位置。
    number.set_format("0.00");
    number.set_value(-12.75);
    number.update_interaction(EventState {
        focus: true,
        ..Default::default()
    });
    let edit = |number: &mut InputNumber, text_edit| {
        number.update_interaction(EventState {
            focus: true,
            text_edit: Some(text_edit),
            ..Default::default()
        })
    };
    edit(
        &mut number,
        TextEditState {
            move_left: 2,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(
        number
            .clipboard_snapshot()
            .unwrap()
            .selected_text
            .as_deref(),
        Some("75")
    );
    edit(
        &mut number,
        TextEditState {
            insert: Some("5".into()),
            submit: true,
            ..Default::default()
        },
    );
    assert_eq!(number.value(), -12.5);
    edit(
        &mut number,
        TextEditState {
            select_all: true,
            ..Default::default()
        },
    );
    edit(
        &mut number,
        TextEditState {
            move_left: 1,
            ..Default::default()
        },
    );
    assert_eq!(number.selection_range(), None);
    edit(
        &mut number,
        TextEditState {
            move_right: 1,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(
        number
            .clipboard_snapshot()
            .unwrap()
            .selected_text
            .as_deref(),
        Some("-")
    );
    edit(
        &mut number,
        TextEditState {
            delete: 1,
            submit: true,
            ..Default::default()
        },
    );
    assert_eq!(number.value(), 12.5);
    number.set_format("");
    edit(
        &mut number,
        TextEditState {
            select_all: true,
            ..Default::default()
        },
    );
    edit(
        &mut number,
        TextEditState {
            move_right: 1,
            ..Default::default()
        },
    );
    edit(
        &mut number,
        TextEditState {
            insert: Some("5".into()),
            submit: true,
            ..Default::default()
        },
    );
    assert_eq!(number.value(), 12.55);
}

#[test]
fn shift_round_trip_then_plain_deletion_or_insertion_has_no_stale_selection() {
    for operation in 0..4 {
        let (mut runtime, id, _) = setup(12.0);
        if operation == 1 || operation == 3 {
            runtime.move_to_start();
            runtime.move_right();
            runtime.update(SIZE);
        }
        // 使用场景共享的语义按键路由并携带 Shift 修饰状态，
        // 不直接调用控件编辑辅助函数或构造扩展选择。
        for move_left in [true, false] {
            runtime.scene_mut().update(
                SIZE,
                UiInput {
                    modifiers: UiModifiers {
                        shift: true,
                        ..Default::default()
                    },
                    text_edit: Some(TextEditState {
                        move_left: usize::from(move_left),
                        move_right: usize::from(!move_left),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(
                selected(&runtime, id).as_deref(),
                if move_left {
                    Some(if operation == 1 || operation == 3 {
                        "1"
                    } else {
                        "2"
                    })
                } else {
                    None
                }
            );
        }
        match operation {
            0 | 3 => runtime.backspace(),
            1 => runtime.delete(),
            _ => runtime.insert_text("4"),
        }
        runtime.update(SIZE);
        assert_eq!(selected(&runtime, id), None);
        // 光标无选择范围时，复制不能越界切片，也不能复制不存在的范围。
        assert!(
            command(&mut runtime, UiInputCommand::Copy)
                .clipboard_requests
                .is_empty()
        );
        runtime.insert_text("3");
        runtime.submit_text();
        let frame = runtime.update(SIZE);
        let expected = [13.0, 13.0, 1243.0, 32.0][operation];
        assert_eq!(changed(&frame, id), vec![expected]);
        assert_eq!(inspect(&runtime, id, InputNumber::value), expected);
    }
}

#[test]
fn ordered_drag_callbacks_do_not_cancel_the_next_frame_of_the_gesture() {
    let (mut runtime, id, _) = setup(12.0);
    let position = runtime
        .scene()
        .with_widget(id, |w| {
            Vec2::new(
                w.bounds().max.x - 10.0,
                (w.bounds().min.y + w.bounds().max.y) * 0.5,
            )
        })
        .unwrap();
    runtime.pointer_moved(position);
    runtime.pointer_pressed();
    runtime.pointer_moved(position + Vec2::new(0.0, -8.0));
    runtime.pointer_moved(position + Vec2::new(0.0, -16.0));
    let frame = runtime.update(SIZE);
    assert_eq!(changed(&frame, id), vec![13.0, 14.0]);
    assert_eq!(inspect(&runtime, id, InputNumber::value), 14.0);
    // 宿主处理有序动作时，运行时已消费所有移动输入；
    // 回放较早回调中的值时，它会暂时不同于控件本帧最终值。
    for value in changed(&frame, id) {
        mutate(&mut runtime, id, |w| w.set_value(value));
    }
    runtime.pointer_moved(position + Vec2::new(0.0, -24.0));
    let frame = runtime.update(SIZE);
    assert_eq!(changed(&frame, id), vec![15.0]);
    assert_eq!(inspect(&runtime, id, InputNumber::value), 15.0);
    runtime.pointer_released();
    assert!(changed(&runtime.update(SIZE), id).is_empty());
}

fn lifecycle_count(frame: &UiFrame, id: WidgetId, kind: UiActionKind) -> usize {
    frame
        .actions
        .iter()
        .filter(|a| a.source == id && a.kind == kind)
        .count()
}

#[test]
fn pointer_text_selection_and_navigation_never_start_a_numeric_edit() {
    for split in [false, true] {
        let (mut runtime, id, _) = setup(-12345.0);
        let bounds = runtime.scene().with_widget(id, |w| w.bounds()).unwrap();
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(Vec2::new(
            bounds.min.x + 8.0,
            (bounds.min.y + bounds.max.y) * 0.5,
        ));
        collector.primary_pressed();
        if split {
            let down = flush(&mut runtime, &mut collector);
            assert!(down.actions.iter().all(|a| a.source != id));
        }
        collector.pointer_moved(Vec2::new(
            bounds.max.x - 40.0,
            (bounds.min.y + bounds.max.y) * 0.5,
        ));
        collector.primary_released();
        let frame = flush(&mut runtime, &mut collector);
        assert!(frame.actions.iter().all(|a| a.source != id));
        assert_eq!(inspect(&runtime, id, InputNumber::value), -12345.0);
        assert_eq!(selected(&runtime, id).as_deref(), Some("-12345"));
        let copy = command(&mut runtime, UiInputCommand::Copy);
        assert_eq!(copy.clipboard_requests.len(), 1);
        let select = command(&mut runtime, UiInputCommand::SelectAll);
        assert_eq!(lifecycle_count(&select, id, UiActionKind::EditStarted), 0);
        collector.key_input(UiInputKey::ArrowLeft, true, false);
        assert!(changed(&flush(&mut runtime, &mut collector), id).is_empty());
    }
}

#[test]
fn spinner_decimal_click_and_vertical_drag_have_one_confirmation_without_release_step() {
    for drag in [false, true] {
        let (mut runtime, id, _) = setup(12.25);
        mutate(&mut runtime, id, |w| w.set_step(0.1));
        let origin = runtime
            .scene()
            .with_widget(id, |w| {
                Vec2::new(w.bounds().max.x - 10.0, w.bounds().min.y + 8.0)
            })
            .unwrap();
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(origin);
        collector.primary_pressed();
        if drag {
            collector.pointer_moved(origin + Vec2::new(80.0, 0.0));
            let horizontal = flush(&mut runtime, &mut collector);
            assert!(changed(&horizontal, id).is_empty());
            assert_eq!(
                lifecycle_count(&horizontal, id, UiActionKind::EditStarted),
                1
            );
            collector.pointer_moved(origin + Vec2::new(80.0, -16.0));
        }
        collector.primary_released();
        let frame = flush(&mut runtime, &mut collector);
        assert_eq!(
            inspect(&runtime, id, InputNumber::value),
            if drag { 12.45 } else { 12.35 }
        );
        assert_eq!(lifecycle_count(&frame, id, UiActionKind::EditConfirmed), 1);
        assert_eq!(
            lifecycle_count(&frame, id, UiActionKind::EditStarted),
            usize::from(!drag)
        );
        assert!(flush(&mut runtime, &mut collector).actions.is_empty());
    }
}

#[test]
fn spinner_drag_owns_edit_until_release_or_escape_despite_enter_and_arrows() {
    for cancel in [false, true] {
        let (mut runtime, id, _) = setup(12.25);
        let bounds = runtime.scene().with_widget(id, Widget::bounds).unwrap();
        let origin = Vec2::new(bounds.max.x - 10.0, bounds.min.y + 8.0);
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(origin);
        collector.primary_pressed();
        collector.pointer_moved(origin + Vec2::new(0.0, -16.0));
        let start = flush(&mut runtime, &mut collector);
        assert_eq!(lifecycle_count(&start, id, UiActionKind::EditStarted), 1);
        assert_eq!(inspect(&runtime, id, InputNumber::value), 14.25);
        mutate(&mut runtime, id, |number| {
            assert!(
                number
                    .perform_semantics_action(id, &SemanticsAction::SetValue("90".into()))
                    .is_none()
            );
        });
        for key in [UiInputKey::Enter, UiInputKey::ArrowUp] {
            collector.key_input(key.clone(), true, false);
            collector.key_input(key, false, false);
            let middle = flush(&mut runtime, &mut collector);
            assert!(
                middle.actions.iter().all(|a| a.source != id),
                "{:?}",
                middle.actions
            );
        }
        collector.pointer_moved(origin + Vec2::new(0.0, -24.0));
        if cancel {
            collector.key_input(UiInputKey::Escape, true, false);
        }
        collector.primary_released();
        let end = flush(&mut runtime, &mut collector);
        assert_eq!(lifecycle_count(&end, id, UiActionKind::EditStarted), 0);
        assert_eq!(
            lifecycle_count(&end, id, UiActionKind::EditConfirmed),
            usize::from(!cancel)
        );
        assert_eq!(
            lifecycle_count(&end, id, UiActionKind::EditCancelled),
            usize::from(cancel)
        );
        assert_eq!(
            inspect(&runtime, id, InputNumber::value),
            if cancel { 12.25 } else { 15.25 }
        );
    }
}

#[test]
fn spinner_escape_restores_fractional_baseline_and_held_motion_cannot_restart() {
    let (mut runtime, id, _) = setup(12.25);
    let origin = runtime
        .scene()
        .with_widget(id, |w| {
            Vec2::new(w.bounds().max.x - 10.0, w.bounds().min.y + 8.0)
        })
        .unwrap();
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(origin);
    collector.primary_pressed();
    collector.pointer_moved(origin + Vec2::new(0.0, -16.0));
    flush(&mut runtime, &mut collector);
    assert_eq!(inspect(&runtime, id, InputNumber::value), 14.25);
    collector.key_input(UiInputKey::Escape, true, false);
    let cancelled = flush(&mut runtime, &mut collector);
    assert_eq!(
        lifecycle_count(&cancelled, id, UiActionKind::EditCancelled),
        1
    );
    assert_eq!(
        lifecycle_count(&cancelled, id, UiActionKind::EditConfirmed),
        0
    );
    assert_eq!(inspect(&runtime, id, InputNumber::value), 12.25);
    collector.pointer_moved(origin + Vec2::new(0.0, -40.0));
    collector.primary_released();
    let held = flush(&mut runtime, &mut collector);
    assert!(changed(&held, id).is_empty());
    assert_eq!(lifecycle_count(&held, id, UiActionKind::EditConfirmed), 0);
    assert_eq!(inspect(&runtime, id, InputNumber::value), 12.25);
}

#[test]
fn pointer_caret_change_rejects_a_late_paste_without_starting_an_edit() {
    let (mut runtime, id, _) = setup(-12345.0);
    command(&mut runtime, UiInputCommand::SelectAll);
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    let point = runtime
        .scene()
        .with_widget(id, |w| w.bounds().min + Vec2::new(8.0, 12.0))
        .unwrap();
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(point);
    collector.primary_pressed();
    collector.primary_released();
    let caret = flush(&mut runtime, &mut collector);
    assert_eq!(lifecycle_count(&caret, id, UiActionKind::EditStarted), 0);
    assert_eq!(selected(&runtime, id), None);
    runtime
        .scene_mut()
        .complete_clipboard(request.completion(Ok(Some("999".into()))));
    let late = runtime.update(SIZE);
    assert_eq!(
        late.clipboard_reports[0].status,
        ClipboardStatus::Rejected(ClipboardRejection::StaleTarget)
    );
    assert_eq!(inspect(&runtime, id, InputNumber::value), -12345.0);
    assert_eq!(lifecycle_count(&late, id, UiActionKind::EditStarted), 0);
}

#[test]
fn untouched_formatted_enter_submits_exact_author_value_without_an_edit_lease() {
    let value = 1.23456789012345_f64;
    let (mut runtime, id, _) = setup(value);
    mutate(&mut runtime, id, |w| w.set_format("0.00"));
    let mut collector = UiInputCollector::default();
    collector.key_input(UiInputKey::Enter, true, false);
    let frame = flush(&mut runtime, &mut collector);
    assert_eq!(
        inspect(&runtime, id, InputNumber::value).to_bits(),
        value.to_bits()
    );
    assert_eq!(lifecycle_count(&frame, id, UiActionKind::EditStarted), 0);
    assert_eq!(lifecycle_count(&frame, id, UiActionKind::EditConfirmed), 0);
    assert!(changed(&frame, id).is_empty());
    assert!(frame.actions.iter().any(|a| a.source == id
        && a.kind == UiActionKind::Submitted
        && a.value == UiActionValue::Number(value)));
}

#[test]
fn arrow_decimal_steps_confirm_each_discrete_step_without_enter_reconfirmation() {
    let (mut runtime, id, _) = setup(0.2);
    mutate(&mut runtime, id, |w| w.set_step(0.1));
    let mut collector = UiInputCollector::default();
    collector.key_input(UiInputKey::ArrowUp, true, false);
    let up = flush(&mut runtime, &mut collector);
    assert_eq!(inspect(&runtime, id, InputNumber::value), 0.3);
    assert_eq!(lifecycle_count(&up, id, UiActionKind::EditStarted), 1);
    assert_eq!(lifecycle_count(&up, id, UiActionKind::EditConfirmed), 1);
    collector.key_input(UiInputKey::ArrowDown, true, false);
    let down = flush(&mut runtime, &mut collector);
    assert_eq!(inspect(&runtime, id, InputNumber::value), 0.2);
    assert_eq!(lifecycle_count(&down, id, UiActionKind::EditStarted), 1);
    assert_eq!(lifecycle_count(&down, id, UiActionKind::EditConfirmed), 1);
    collector.key_input(UiInputKey::ArrowUp, true, false);
    collector.key_input(UiInputKey::Enter, true, false);
    let confirmed = flush(&mut runtime, &mut collector);
    assert_eq!(inspect(&runtime, id, InputNumber::value), 0.3);
    assert_eq!(
        lifecycle_count(&confirmed, id, UiActionKind::EditConfirmed),
        1
    );
}

#[test]
fn spinner_cursor_waits_for_vertical_step_then_stays_active_until_release_or_escape() {
    for (sensitivity, direction, cancel) in [
        (8.0, -1.0, false),
        (8.0, 1.0, true),
        (12.0, -1.0, true),
        (12.0, 1.0, false),
    ] {
        let (mut runtime, id, _) = setup(12.0);
        mutate(&mut runtime, id, |w| {
            w.style_mut().drag_sensitivity = sensitivity
        });
        let bounds = runtime.scene().with_widget(id, |w| w.bounds()).unwrap();
        let origin = Vec2::new(bounds.max.x - 10.0, bounds.min.y + 8.0);
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(origin);
        collector.primary_pressed();
        let down = flush(&mut runtime, &mut collector);
        assert_eq!(down.cursor_icon, Some(CursorIcon::Default));
        assert_eq!(lifecycle_count(&down, id, UiActionKind::EditStarted), 1);
        for offset in [
            Vec2::new(0.0, direction * (sensitivity - 1.0)),
            Vec2::new(100.0, 0.0),
        ] {
            collector.pointer_moved(origin + offset);
            let pending = flush(&mut runtime, &mut collector);
            assert_eq!(pending.cursor_icon, Some(CursorIcon::Default));
            assert!(changed(&pending, id).is_empty());
        }
        collector.pointer_moved(origin + Vec2::new(100.0, direction * sensitivity));
        let dragged = flush(&mut runtime, &mut collector);
        assert_eq!(dragged.cursor_icon, Some(CursorIcon::NsResize));
        assert_eq!(
            inspect(&runtime, id, InputNumber::value),
            12.0 - f64::from(direction)
        );
        collector.pointer_moved(origin);
        assert_eq!(
            flush(&mut runtime, &mut collector).cursor_icon,
            Some(CursorIcon::NsResize)
        );
        assert_eq!(inspect(&runtime, id, InputNumber::value), 12.0);
        if cancel {
            collector.key_input(UiInputKey::Escape, true, false);
        } else {
            collector.primary_released();
        }
        let finished = flush(&mut runtime, &mut collector);
        assert_eq!(finished.cursor_icon, Some(CursorIcon::Default));
        assert_eq!(
            inspect(&runtime, id, InputNumber::value),
            12.0,
            "drag release must not add a click step"
        );
        assert_eq!(
            lifecycle_count(
                &finished,
                id,
                if cancel {
                    UiActionKind::EditCancelled
                } else {
                    UiActionKind::EditConfirmed
                }
            ),
            1
        );
        if cancel {
            collector.primary_released();
            assert!(changed(&flush(&mut runtime, &mut collector), id).is_empty());
        }
    }
}

#[test]
fn spinner_subthreshold_jitter_releases_as_one_click_with_default_cursor() {
    for direction in [-1.0, 1.0] {
        let (mut runtime, id, _) = setup(12.0);
        let bounds = runtime.scene().with_widget(id, |w| w.bounds()).unwrap();
        let origin = Vec2::new(bounds.max.x - 10.0, bounds.min.y + 8.0);
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(origin);
        collector.primary_pressed();
        assert_eq!(
            flush(&mut runtime, &mut collector).cursor_icon,
            Some(CursorIcon::Default)
        );
        collector.pointer_moved(origin + Vec2::new(0.0, direction * 3.0));
        assert_eq!(
            flush(&mut runtime, &mut collector).cursor_icon,
            Some(CursorIcon::Default)
        );
        collector.pointer_moved(origin);
        collector.primary_released();
        let released = flush(&mut runtime, &mut collector);
        assert_eq!(released.cursor_icon, Some(CursorIcon::Default));
        assert_eq!(inspect(&runtime, id, InputNumber::value), 13.0);
        assert_eq!(
            lifecycle_count(&released, id, UiActionKind::EditConfirmed),
            1
        );
        assert!(flush(&mut runtime, &mut collector).actions.is_empty());
    }
}

#[test]
fn retyping_a_rounded_display_starts_one_edit_only_when_the_author_value_changes() {
    for split in [false, true] {
        for original in [42.125_f64, 42.0_f64] {
            let (mut runtime, id, _) = setup(original);
            mutate(&mut runtime, id, |w| w.set_format("#"));
            let mut collector = UiInputCollector::default();
            collector.command(UiInputCommand::SelectAll);
            collector.insert_text("42");
            let mut actions = Vec::new();
            if split {
                actions.extend(flush(&mut runtime, &mut collector).actions);
                assert_eq!(inspect(&runtime, id, InputNumber::value), original);
            }
            collector.key_input(UiInputKey::Enter, true, false);
            actions.extend(flush(&mut runtime, &mut collector).actions);
            assert_eq!(inspect(&runtime, id, InputNumber::value), 42.0);
            let count = |kind| {
                actions
                    .iter()
                    .filter(|a| a.source == id && a.kind == kind)
                    .count()
            };
            let actual_edit = usize::from(original != 42.0);
            assert_eq!(
                count(UiActionKind::EditStarted),
                actual_edit,
                "split={split}, original={original}"
            );
            assert_eq!(
                count(UiActionKind::EditConfirmed),
                actual_edit,
                "split={split}, original={original}"
            );
            if actual_edit != 0 {
                let started = actions
                    .iter()
                    .position(|a| a.source == id && a.kind == UiActionKind::EditStarted)
                    .unwrap();
                let confirmed = actions
                    .iter()
                    .position(|a| a.source == id && a.kind == UiActionKind::EditConfirmed)
                    .unwrap();
                assert!(started < confirmed);
                assert_eq!(actions[confirmed].value, UiActionValue::Number(42.0));
            }
            assert!(flush(&mut runtime, &mut collector).actions.is_empty());
        }
    }
}

#[test]
fn confirmed_paste_of_a_rounded_display_starts_only_a_real_author_value_change() {
    for original in [42.125_f64, 42.0_f64] {
        let (mut runtime, id, _) = setup(original);
        mutate(&mut runtime, id, |w| w.set_format("#"));
        command(&mut runtime, UiInputCommand::SelectAll);
        let mut requested = command(&mut runtime, UiInputCommand::Paste);
        assert_eq!(
            lifecycle_count(&requested, id, UiActionKind::EditStarted),
            0
        );
        let request = requested.clipboard_requests.remove(0);
        runtime
            .scene_mut()
            .complete_clipboard(request.completion(Ok(Some("42".into()))));
        let delivered = runtime.update(SIZE);
        assert_eq!(
            delivered.clipboard_reports[0].status,
            ClipboardStatus::Applied
        );
        let actual_edit = usize::from(original != 42.0);
        assert_eq!(
            lifecycle_count(&delivered, id, UiActionKind::EditStarted),
            actual_edit
        );
        assert_eq!(
            lifecycle_count(&delivered, id, UiActionKind::EditConfirmed),
            0
        );
        assert_eq!(inspect(&runtime, id, InputNumber::value), original);
        let mut collector = UiInputCollector::default();
        collector.key_input(UiInputKey::Enter, true, false);
        let confirmed = flush(&mut runtime, &mut collector);
        assert_eq!(
            lifecycle_count(&confirmed, id, UiActionKind::EditStarted),
            0
        );
        assert_eq!(
            lifecycle_count(&confirmed, id, UiActionKind::EditConfirmed),
            actual_edit
        );
        assert_eq!(inspect(&runtime, id, InputNumber::value), 42.0);
        assert_eq!(
            changed(&confirmed, id),
            if actual_edit != 0 { vec![42.0] } else { vec![] }
        );
        assert!(flush(&mut runtime, &mut collector).actions.is_empty());
    }
}
