use super::*;
use crate::widgets::widget::{BoundedSemanticsWidget, OverlayWidget, WidgetExt};
use crate::{UiKey, UiRuntime, UiScene};
use input::{UiInputCollector, UiInputCommand, UiInputKey};
const SIZE: Vec2 = Vec2::new(600., 500.);
fn date(day: u8) -> DateValue {
    DateValue::from_ymd(2026, 10, day).unwrap()
}
fn picker() -> DatePicker {
    let mut picker = DatePicker::new();
    picker.set_value(Some(date(24)));
    picker.layout(Vec2::ZERO, SIZE);
    picker
}
fn pointer(picker: &mut DatePicker, position: Vec2, down: bool) -> DatePickerEvent {
    picker.update_interaction(EventState {
        pointer: Some(crate::PointerState {
            position,
            pressed: down,
            released: !down,
        }),
        ..Default::default()
    })
}
fn click(picker: &mut DatePicker, position: Vec2) -> DatePickerEvent {
    pointer(picker, position, true);
    pointer(picker, position, false)
}
fn frame(runtime: &mut UiRuntime, input: &mut UiInputCollector) -> crate::UiFrame {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
fn state(runtime: &UiRuntime, id: WidgetId) -> (Option<DateValue>, bool, String) {
    runtime
        .scene()
        .with_widget(id, |w| {
            let p = w.as_any().downcast_ref::<DatePicker>().unwrap();
            (p.value, p.open, p.input.text().into())
        })
        .unwrap()
}
fn key(runtime: &mut UiRuntime, input: &mut UiInputCollector, k: UiInputKey) -> crate::UiFrame {
    input.key_input(k.clone(), true, false);
    let output = frame(runtime, input);
    input.key_input(k, false, false);
    frame(runtime, input);
    output
}
#[test]
fn format_parser_rejects_noise_and_roundtrips_all_supported_separators() {
    for format in ["YYYY-MM-DD", "DD/MM/YYYY", "YYYY年M月D日", "M.D.YYYY"] {
        for d in [
            date(24),
            DateValue::from_ymd(2000, 2, 29).unwrap(),
            DateValue::from_ymd(1, 1, 1).unwrap(),
            DateValue::from_ymd(65535, 12, 31).unwrap(),
        ] {
            assert_eq!(parse_date(&format_date(d, format), format), Some(d));
        }
    }
    for text in [
        "-2024-02-29",
        "abc2024x2x29",
        "2024-02-29tail",
        "2024--02-29",
        "2023-02-29",
        "2024-13-01",
    ] {
        assert_eq!(DateValue::parse(text), None, "{text}");
    }
}
#[test]
fn confirmation_draft_cancel_and_single_commit() {
    let mut p = picker();
    p.set_need_confirm(true);
    p.set_open(true);
    assert_eq!(p.choose_date(date(25)), DatePickerEvent::None);
    assert_eq!(p.value(), Some(date(24)));
    p.dismiss_overlay(super::super::overlay::OverlayDismissReason::Escape);
    assert_eq!(p.value(), Some(date(24)));
    assert_eq!(p.input.text(), "2026-10-24");
    p.set_open(true);
    p.choose_date(date(26));
    assert_eq!(p.confirm(), DatePickerEvent::Changed(date(26)));
    assert!(!p.open);
    assert_eq!(p.confirm(), DatePickerEvent::Closed);
}
#[test]
fn cell_selection_requires_matching_down_and_up_and_hover_invalidates_paint() {
    let mut p = picker();
    p.set_open(true);
    let first = p.grid_bounds().min + Vec2::new(p.cell_width() * 2.5, p.style.cell_height * 2.5);
    assert_eq!(pointer(&mut p, first, false), DatePickerEvent::None);
    assert_eq!(p.value(), Some(date(24)));
    p.hovered = None;
    p.mark_clean();
    p.update_interaction(EventState {
        pointer: Some(crate::PointerState {
            position: first,
            pressed: false,
            released: false,
        }),
        ..Default::default()
    });
    assert!(p.is_dirty());
    pointer(&mut p, first, true);
    let second = first + Vec2::new(p.cell_width(), 0.);
    assert_eq!(pointer(&mut p, second, false), DatePickerEvent::None);
    assert!(p.open);
    assert!(matches!(click(&mut p, first), DatePickerEvent::Changed(_)));
}
#[test]
fn month_and_year_drill_down_do_not_commit_and_respect_range() {
    let mut p = picker();
    p.set_min_date(Some(date(10)));
    p.set_max_date(Some(date(28)));
    p.set_open(true);
    p.panel_mode = DatePanelMode::Year;
    assert!(!p.panel_cell_enabled(0));
    let index = (2026 - (p.panel_year / 10 * 10 - 1)) as usize;
    assert!(matches!(
        p.choose_cell(index),
        DatePickerEvent::PanelChanged { .. }
    ));
    assert_eq!(p.panel_mode, DatePanelMode::Month);
    assert!(!p.panel_cell_enabled(0));
    assert!(p.panel_cell_enabled(9));
    p.choose_cell(9);
    assert_eq!(p.panel_mode, DatePanelMode::Date);
    assert_eq!(p.value(), Some(date(24)));
    p.navigate_panel(12);
    assert_eq!(p.panel_date(), (2026, 10));
    for _ in 0..30 {
        p.key(UiKey::ArrowRight, false);
    }
    assert_eq!(p.cursor, date(28));
}
#[test]
fn calendar_edges_are_blank_instead_of_duplicate_dates() {
    let mut p = picker();
    p.panel_year = 65535;
    p.panel_month = 12;
    assert_eq!(p.date_for_cell(41), None);
    p.panel_year = 1;
    p.panel_month = 1;
    assert_eq!(p.date_for_cell(0), DateValue::from_ymd(1, 1, 1));
    p.cursor = DateValue::from_ymd(2024, 1, 31).unwrap();
    p.set_open(true);
    p.cursor = DateValue::from_ymd(2024, 1, 31).unwrap();
    p.key(UiKey::PageDown, false);
    assert_eq!(p.cursor, DateValue::from_ymd(2024, 2, 29).unwrap());
}
#[test]
fn routed_keyboard_opens_navigates_and_commits_once() {
    let p = picker();
    let id = p.id();
    let mut runtime = UiRuntime::new(UiScene::new(p));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    assert!(
        key(&mut runtime, &mut input, UiInputKey::Enter)
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::Opened)
    );
    let browsed = key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    assert!(
        !browsed
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::ValueChanged)
    );
    let output = key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(state(&runtime, id).0, Some(date(25)));
    assert_eq!(
        output
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::ValueChanged)
            .count(),
        1
    );
    assert!(!state(&runtime, id).1);
}
#[test]
fn routed_text_edit_is_temporary_invalid_submit_preserves_value_and_escape_restores() {
    let mut p = picker();
    p.set_format("DD/MM/YYYY");
    let id = p.id();
    let mut runtime = UiRuntime::new(UiScene::new(p));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.command(UiInputCommand::SelectAll);
    input.insert_text("29/02/2023");
    frame(&mut runtime, &mut input);
    let invalid = key(&mut runtime, &mut input, UiInputKey::Enter);
    assert!(
        !invalid
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::ValueChanged)
    );
    assert_eq!(state(&runtime, id).0, Some(date(24)));
    key(&mut runtime, &mut input, UiInputKey::Escape);
    assert_eq!(state(&runtime, id).2, "24/10/2026");
    input.command(UiInputCommand::SelectAll);
    input.insert_text("25/10/2026");
    frame(&mut runtime, &mut input);
    assert_eq!(state(&runtime, id).0, Some(date(24)));
    key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(state(&runtime, id).0, Some(date(25)));
}
#[test]
fn bounded_semantics_share_validation_and_disabled_guards() {
    let mut p = picker();
    let id = p.id();
    assert_eq!(p.bounded_semantics_child_count(), Some(0));
    assert_eq!(p.semantics().expanded, Some(false));
    assert!(
        p.perform_semantics_action(id, &crate::SemanticsAction::SetValue("nonsense".into()))
            .is_none()
    );
    assert_eq!(p.value, Some(date(24)));
    p.perform_semantics_action(id, &crate::SemanticsAction::Expand);
    assert!(p.open);
    p.set_enabled(false);
    p.perform_semantics_action(id, &crate::SemanticsAction::SetValue("2026-10-25".into()));
    assert_eq!(p.value, Some(date(24)));
    assert!(!p.open);
}

#[test]
fn disabling_retires_pending_text_and_calendar_drafts() {
    let mut p = picker();
    p.set_need_confirm(true);
    p.set_open(true);
    p.choose_date(date(25));
    p.set_enabled(false);
    p.set_enabled(true);
    assert_eq!(p.input.text(), "2026-10-24");
    assert_eq!(p.draft, p.value);
    p.input.set_text("2026-10-26");
    p.input_dirty = true;
    p.set_enabled(false);
    p.set_enabled(true);
    assert!(!p.input_dirty);
    assert_eq!(p.input.text(), "2026-10-24");
    assert_eq!(p.confirm(), DatePickerEvent::Closed);
    assert_eq!(p.value, Some(date(24)));
}
#[test]
fn ime_preedit_never_confirms_the_previous_valid_text() {
    let mut p = picker();
    p.input_dirty = true;
    p.input.set_text("2026-10-25");
    p.input_update(
        EventState {
            focus: true,
            text_edit: Some(crate::TextEditState {
                preedit: Some("二".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        MotionTheme::default(),
    );
    assert_eq!(p.confirm(), DatePickerEvent::None);
    assert_eq!(p.value, Some(date(24)));
}
#[test]
fn closed_field_arrows_and_selection_are_forwarded_to_text_input() {
    let p = picker();
    let id = p.id();
    let mut runtime = UiRuntime::new(UiScene::new(p));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut runtime, &mut input, UiInputKey::Home);
    input.insert_text("X");
    frame(&mut runtime, &mut input);
    assert_eq!(state(&runtime, id).2, "X2026-10-24");
    assert_eq!(state(&runtime, id).0, Some(date(24)));
}
#[test]
fn captured_text_drag_delivers_outside_release_and_cancel_to_inner_input() {
    let p = picker();
    let id = p.id();
    let mut runtime = UiRuntime::new(UiScene::new(p));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.pointer_moved(Vec2::new(25., 15.));
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    input.pointer_moved(Vec2::new(260., 15.));
    input.primary_released();
    frame(&mut runtime, &mut input);
    runtime
        .scene()
        .with_widget(id, |w| {
            let p = w.as_any().downcast_ref::<DatePicker>().unwrap();
            assert!(!p.input_pointer_capture);
        })
        .unwrap();
    // 在外部释放后重新按下，必须开始一次新的文本选择。
    input.pointer_moved(Vec2::new(40., 15.));
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert_eq!(state(&runtime, id).0, Some(date(24)));
}

#[test]
fn scene_focus_loss_cancels_composition_without_accepting_typed_date() {
    let p = picker();
    let id = p.id();
    let mut runtime = UiRuntime::new(UiScene::new(p));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.command(UiInputCommand::SelectAll);
    input.insert_text("2026-10-25");
    frame(&mut runtime, &mut input);
    input.preedit_text("二", None);
    frame(&mut runtime, &mut input);
    input.focus_lost();
    let output = frame(&mut runtime, &mut input);
    assert!(
        !output
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::ValueChanged)
    );
    assert_eq!(
        state(&runtime, id),
        (Some(date(24)), false, "2026-10-24".into())
    );
}

#[test]
fn context_menu_select_all_copy_cut_paste_and_read_only_in_runtime() {
    let p = picker();
    let id = p.id();
    let mut runtime = UiRuntime::new(UiScene::new(p));
    runtime.update(SIZE);

    let menu_item_center = |runtime: &UiRuntime, key: &str| {
        runtime
            .scene()
            .with_widget(id, |w| {
                let p = w.as_any().downcast_ref::<DatePicker>().unwrap();
                let menu = p.context_menu().expect("context menu created");
                assert!(menu.is_visible());
                let idx = menu
                    .items()
                    .iter()
                    .position(|item| item.key.as_deref() == Some(key))
                    .expect("menu item exists");
                let rect = menu.item_bounds(idx).expect("menu item bounds");
                (rect.min + rect.max) * 0.5
            })
            .unwrap()
    };

    // 右键 -> 全选（不应同时打开日历弹层）
    let mut input = UiInputCollector::default();
    input.pointer_moved(Vec2::new(40.0, 16.0));
    input.secondary_pressed();
    input.secondary_released();
    frame(&mut runtime, &mut input);
    assert!(!state(&runtime, id).1);
    let pos = menu_item_center(&runtime, "select_all");
    input.pointer_moved(pos);
    input.primary_pressed();
    input.primary_released();
    frame(&mut runtime, &mut input);

    // 右键 -> 复制
    input.pointer_moved(Vec2::new(40.0, 16.0));
    input.secondary_pressed();
    input.secondary_released();
    frame(&mut runtime, &mut input);
    let pos = menu_item_center(&runtime, "copy");
    input.pointer_moved(pos);
    input.primary_pressed();
    input.primary_released();
    let out = frame(&mut runtime, &mut input);
    assert_eq!(out.clipboard_requests.len(), 1);
    assert_eq!(
        out.clipboard_requests[0].operation,
        crate::ClipboardOperation::Copy
    );
    assert_eq!(
        out.clipboard_requests[0].text.as_deref(),
        Some("2026-10-24")
    );

    // 右键 -> 剪切 -> 确认
    input.pointer_moved(Vec2::new(40.0, 16.0));
    input.secondary_pressed();
    input.secondary_released();
    frame(&mut runtime, &mut input);
    let pos = menu_item_center(&runtime, "cut");
    input.pointer_moved(pos);
    input.primary_pressed();
    input.primary_released();
    let out = frame(&mut runtime, &mut input);
    assert_eq!(
        out.clipboard_requests[0].operation,
        crate::ClipboardOperation::Cut
    );
    runtime
        .scene_mut()
        .complete_clipboard(out.clipboard_requests[0].completion(Ok(None)));
    runtime.update(SIZE);
    assert_eq!(state(&runtime, id).2, "");

    // 右键 -> 粘贴新日期 -> Enter 提交
    input.pointer_moved(Vec2::new(40.0, 16.0));
    input.secondary_pressed();
    input.secondary_released();
    frame(&mut runtime, &mut input);
    let pos = menu_item_center(&runtime, "paste");
    input.pointer_moved(pos);
    input.primary_pressed();
    input.primary_released();
    let out = frame(&mut runtime, &mut input);
    assert_eq!(
        out.clipboard_requests[0].operation,
        crate::ClipboardOperation::Paste
    );
    runtime
        .scene_mut()
        .complete_clipboard(out.clipboard_requests[0].completion(Ok(Some("2026-10-28".into()))));
    runtime.update(SIZE);
    key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(state(&runtime, id).0, Some(date(28)));

    // 只读模式：禁用剪切与粘贴
    runtime.scene_mut().with_widget_mut(id, |w| {
        let p = w.as_any_mut().downcast_mut::<DatePicker>().unwrap();
        p.set_input_read_only(true);
        p.input.select_all();
    });
    input.pointer_moved(Vec2::new(40.0, 16.0));
    input.secondary_pressed();
    input.secondary_released();
    frame(&mut runtime, &mut input);
    runtime.scene().with_widget(id, |w| {
        let p = w.as_any().downcast_ref::<DatePicker>().unwrap();
        let menu = p.context_menu().unwrap();
        let enabled_of = |key: &str| {
            menu.items()
                .iter()
                .find(|i| i.key.as_deref() == Some(key))
                .unwrap()
                .enabled
        };
        assert!(!enabled_of("cut"));
        assert!(enabled_of("copy"));
        assert!(!enabled_of("paste"));
        assert!(enabled_of("select_all"));
    });
}
