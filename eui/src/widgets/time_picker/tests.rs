use crate::widgets::widget::{BoundedSemanticsWidget, ClipboardWidget};
use super::*;
use crate::widgets::{PointerState, UiInput, UiScene};

#[test]
fn strict_time_grammar_and_canonical_precision() {
    for bad in [
        "-1:05",
        "13:30:56:99",
        "13 AM",
        "0:15PM",
        "13:00am",
        "1/2/3",
        "1::2",
        "12:10:00junk",
        "1",
        "00:00:00 am",
    ] {
        assert_eq!(TimeValue::parse(bad), None, "{bad}");
    }
    assert_eq!(TimeValue::parse("12:05 AM"), TimeValue::from_hms(0, 5, 0));
    assert_eq!(
        TimeValue::parse("1:05:09 pm"),
        TimeValue::from_hms(13, 5, 9)
    );
    assert_eq!(
        TimeValue::parse("23:59").unwrap().canonical_string(),
        "23:59:00"
    );
}
#[test]
fn format_is_atomic_and_preserves_hidden_units() {
    let mut p = TimePicker::new();
    p.set_value(TimeValue::from_hms(13, 24, 37));
    p.try_set_format("HH:mm").unwrap();
    assert_eq!(p.formatted_value(), "13:24");
    assert_eq!(p.canonical_value(), "13:24:37");
    let before = p.format().to_owned();
    assert!(p.try_set_format("HH:xx").is_err());
    assert_eq!(p.format(), before);
    p.input.set_text("14:25");
    p.sync_edited_text();
    let out = p.commit_current().unwrap();
    assert_eq!(p.value(), TimeValue::from_hms(14, 25, 37));
    assert_eq!(out.actions.len(), 1);
    p.try_set_format("mm:ss").unwrap();
    assert_eq!(
        p.visible_columns(),
        vec![TimeColumn::Minute, TimeColumn::Second]
    );
    p.try_set_format("h:mm [at] a").unwrap();
    assert_eq!(p.formatted_value(), "2:25 at pm");
}
#[test]
fn default_confirmation_and_explicit_twelve_hour_format() {
    let mut p = TimePicker::new();
    assert!(p.need_confirm());
    p.set_use12_hours(true);
    assert_eq!(p.format(), "h:mm:ss a");
    p.try_set_format("HH:mm").unwrap();
    p.set_use12_hours(false);
    p.set_use12_hours(true);
    assert_eq!(p.format(), "HH:mm");
    assert!(!p.parsed_format.twelve());
}
#[test]
fn sparse_rules_reject_all_admission_paths_and_invalid_now() {
    let mut p = TimePicker::new();
    let mut rules = TimePickerDisabledRules::default();
    rules.hours = vec![2];
    rules.minutes_by_hour.insert(3, vec![4]);
    rules.seconds_by_hour_minute.insert((3, 5), vec![6]);
    p.try_set_disabled_rules(rules).unwrap();
    for value in [(2, 0, 0), (3, 4, 0), (3, 5, 6)] {
        let v = TimeValue::from_hms(value.0, value.1, value.2).unwrap();
        assert!(!p.select_now_value(v));
        p.input.set_text(v.canonical_string());
        p.sync_edited_text();
        assert!(p.commit_current().is_none());
    }
    p.set_value(TimeValue::from_hms(2, 0, 0));
    assert_eq!(p.formatted_value(), "02:00:00");
    p.set_minute_step(15);
    assert!(p.select_now_value(TimeValue::from_hms(1, 13, 0).unwrap()));
    assert!(p.select_now_value(TimeValue::from_hms(1, 15, 0).unwrap()));
    assert_eq!(p.draft_value(), TimeValue::from_hms(1, 15, 0).unwrap());
    assert!(p.set_disabled_hours(vec![24]).is_err());
}
#[test]
fn draft_cancel_controlled_echo_and_commit_actions() {
    let mut p = TimePicker::new();
    p.set_value(TimeValue::from_hms(8, 15, 37));
    p.set_open(true);
    p.activate_press(PressTarget::Item(TimeItem {
        column: TimeColumn::Minute,
        value: 20,
    }));
    assert_eq!(p.value(), TimeValue::from_hms(8, 15, 37));
    let draft = p.draft;
    p.set_value(p.value());
    assert_eq!(p.draft, draft);
    let out = p.activate_press(PressTarget::Confirm);
    assert_eq!(
        out.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
        vec![UiActionKind::ValueChanged, UiActionKind::Closed]
    );
    assert!(!p.open);
    p.set_open(true);
    p.activate_press(PressTarget::Item(TimeItem {
        column: TimeColumn::Second,
        value: 42,
    }));
    let out = p.close_with(false);
    assert_eq!(out.actions.len(), 1);
    assert_eq!(p.value(), TimeValue::from_hms(8, 20, 37));
    assert_eq!(p.text(), "08:20:37");
    p.set_need_confirm(false);
    p.set_open(true);
    let out = p.activate_press(PressTarget::Item(TimeItem {
        column: TimeColumn::Minute,
        value: 23,
    }));
    assert_eq!(out.actions.len(), 1);
    assert!(p.open);
}
#[test]
fn all_columns_scroll_without_implicit_selection_and_small_viewport_clamps() {
    let mut p = TimePicker::new();
    p.layout(Vec2::new(290., 170.), Vec2::new(190., 32.));
    p.set_open(true);
    p.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(320., 200.)));
    let popup = p.popup_bounds().unwrap();
    assert!(popup.min.x >= 0. && popup.min.y >= 0. && popup.max.x <= 320. && popup.max.y <= 200.);
    let r = p.column_rect(1);
    let draft = p.draft;
    let out = p
        .scroll_at(r.min + Vec2::splat(2.), Vec2::new(0., -10000.))
        .unwrap();
    assert!(out.actions.is_empty());
    assert_eq!(p.draft, draft);
    assert_eq!(
        p.hit_item(Vec2::new(r.min.x + 2., r.max.y - 1.))
            .unwrap()
            .value,
        59
    );
}
fn click(scene: &mut UiScene, p: Vec2) -> Vec<UiAction> {
    let size = Vec2::new(500., 500.);
    let mut actions = scene
        .update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: p,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        )
        .actions;
    actions.extend(
        scene
            .update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: p,
                        pressed: false,
                        released: true,
                    }),
                    ..Default::default()
                },
            )
            .actions,
    );
    actions
}
#[test]
fn real_scene_draft_commit_and_outside_cancel() {
    let mut picker = TimePicker::new();
    picker.set_value(TimeValue::from_hms(8, 15, 37));
    let id = picker.id();
    let input_id = picker.input_id();
    let mut scene = UiScene::new(picker);
    scene.set_root_slot_layout(false);
    scene.update(Vec2::new(500., 500.), UiInput::default());
    let actions = click(&mut scene, Vec2::new(20., 15.));
    assert_eq!(
        actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::Opened)
            .count(),
        1
    );
    assert_eq!(scene.focused_widget(), Some(input_id));
    let (item, confirm) = {
        let p = scene.root().as_any().downcast_ref::<TimePicker>().unwrap();
        (
            p.column_rect(1).min + Vec2::new(15., 3. * 28. + 10.),
            p.confirm_bounds().min + Vec2::splat(5.),
        )
    };
    assert!(
        click(&mut scene, item)
            .iter()
            .all(|a| a.source != id || a.kind != UiActionKind::ValueChanged)
    );
    let actions = click(&mut scene, confirm);
    assert_eq!(
        actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::ValueChanged)
            .count(),
        1
    );
    assert_eq!(
        actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::Closed)
            .count(),
        1
    );
    click(&mut scene, Vec2::new(20., 15.));
    click(&mut scene, item);
    let actions = click(&mut scene, Vec2::new(450., 450.));
    assert_eq!(
        actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::ValueChanged)
            .count(),
        0
    );
}

struct Fixture {
    runtime: crate::UiRuntime,
    collector: input::UiInputCollector,
    id: WidgetId,
    input: WidgetId,
}
impl Fixture {
    fn new(mut picker: TimePicker) -> Self {
        picker.set_value(TimeValue::from_hms(8, 15, 37));
        let id = picker.id();
        let input = picker.input_id();
        let mut scene = UiScene::new(picker);
        scene.set_root_slot_layout(false);
        let mut result = Self {
            runtime: crate::UiRuntime::new(scene),
            collector: Default::default(),
            id,
            input,
        };
        result.frame();
        result
    }
    fn frame(&mut self) -> crate::UiFrame {
        self.runtime.update_with_input(
            Vec2::new(500., 500.),
            &self.collector.next_frame_with_delta(None, 0.),
        )
    }
    fn read<T>(&self, f: impl FnOnce(&TimePicker) -> T) -> T {
        self.runtime
            .scene()
            .with_widget(self.id, |w| {
                f(w.as_any().downcast_ref::<TimePicker>().unwrap())
            })
            .unwrap()
    }
    fn edit<T>(&mut self, f: impl FnOnce(&mut TimePicker) -> T) -> T {
        self.runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(self.id, |w| {
                f(w.as_any_mut().downcast_mut::<TimePicker>().unwrap())
            })
            .unwrap()
    }
    fn click(&mut self, p: Vec2) -> crate::UiFrame {
        self.collector.pointer_moved(p);
        self.collector.primary_pressed();
        let mut out = self.frame();
        self.collector.primary_released();
        out.actions.extend(self.frame().actions);
        out
    }
    fn key(&mut self, key: input::UiInputKey) -> crate::UiFrame {
        self.collector.key_input(key.clone(), true, false);
        let out = self.frame();
        self.collector.key_input(key, false, false);
        self.frame();
        out
    }
    fn replace(&mut self, text: &str) -> crate::UiFrame {
        self.collector.command(input::UiInputCommand::SelectAll);
        self.frame();
        self.collector.insert_text(text);
        self.frame()
    }
    fn own_kinds(&self, frame: &crate::UiFrame) -> Vec<UiActionKind> {
        frame
            .actions
            .iter()
            .filter(|a| a.source == self.id)
            .map(|a| a.kind)
            .collect()
    }
    fn clear_point(&self) -> Vec2 {
        self.read(|p| {
            let b = p.input.bounds();
            Vec2::new(
                b.max.x - p.style.padding.x - p.style.font_size * 0.5,
                b.min.y + b.height() * 0.5,
            )
        })
    }
}
#[test]
fn collector_typing_enter_error_cancel_and_real_focus() {
    let mut f = Fixture::new(TimePicker::new());
    f.click(Vec2::new(25., 15.));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    let frame = f.replace("14:23:45");
    assert!(f.own_kinds(&frame).is_empty());
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    let frame = f.key(input::UiInputKey::Enter);
    assert_eq!(
        f.own_kinds(&frame),
        vec![UiActionKind::ValueChanged, UiActionKind::Closed]
    );
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(14, 23, 45));
    f.click(Vec2::new(25., 15.));
    f.replace("99:77:88");
    let frame = f.key(input::UiInputKey::Enter);
    assert!(f.own_kinds(&frame).is_empty());
    assert!(f.read(|p| p.has_text_error()));
    assert_eq!(f.read(|p| p.text().to_owned()), "99:77:88");
    let frame = f.key(input::UiInputKey::Escape);
    assert_eq!(f.own_kinds(&frame), vec![UiActionKind::Closed]);
    assert_eq!(f.read(|p| p.text().to_owned()), "14:23:45");
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
}
#[test]
fn collector_clear_requires_matching_release_and_keeps_real_focus() {
    let mut f = Fixture::new(TimePicker::new());
    let clear = f.clear_point();
    f.collector.pointer_moved(clear);
    f.collector.primary_pressed();
    let down = f.frame();
    assert!(f.own_kinds(&down).is_empty());
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    f.collector.pointer_moved(Vec2::new(250., 15.));
    f.collector.primary_released();
    let drag = f.frame();
    assert!(f.own_kinds(&drag).is_empty());
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    let frame = f.click(clear);
    assert_eq!(
        f.own_kinds(&frame),
        vec![UiActionKind::ValueChanged, UiActionKind::Cleared]
    );
    assert_eq!(f.read(|p| p.value()), None);
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
}
#[test]
fn collector_fresh_closed_clear_waits_for_matching_release_without_opening() {
    let mut f = Fixture::new(TimePicker::new());
    let clear = f.clear_point();
    f.collector.pointer_moved(clear);
    f.collector.primary_pressed();
    let down = f.frame();
    assert!(f.own_kinds(&down).is_empty());
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    f.collector.primary_released();
    let up = f.frame();
    assert_eq!(
        f.own_kinds(&up),
        vec![UiActionKind::ValueChanged, UiActionKind::Cleared]
    );
    assert_eq!(f.read(|p| p.value()), None);
    assert_eq!(f.read(|p| p.text().to_owned()), "");
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
}
#[test]
fn collector_clear_focus_cancel_does_not_open_or_clear() {
    let mut f = Fixture::new(TimePicker::new());
    let clear = f.clear_point();
    f.collector.pointer_moved(clear);
    f.collector.primary_pressed();
    let down = f.frame();
    assert!(f.own_kinds(&down).is_empty());
    f.collector.focus_lost();
    let cancel = f.frame();
    assert!(f.own_kinds(&cancel).is_empty());
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    f.collector.focus_gained();
    f.collector.primary_released();
    let late_up = f.frame();
    assert!(f.own_kinds(&late_up).is_empty());
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
}
#[test]
fn collector_open_clear_closes_once_without_committing_pending_text() {
    for need_confirm in [true, false] {
        let mut picker = TimePicker::new();
        picker.set_need_confirm(need_confirm);
        let mut f = Fixture::new(picker);
        let opened = f.click(Vec2::new(25., 15.));
        assert_eq!(f.own_kinds(&opened), vec![UiActionKind::Opened]);
        f.replace("12:34:56");
        let clear = f.clear_point();
        f.collector.pointer_moved(clear);
        f.collector.primary_pressed();
        let down = f.frame();
        assert!(f.own_kinds(&down).is_empty());
        assert!(f.read(|p| p.is_open()));
        assert_eq!(f.read(|p| p.text().to_owned()), "12:34:56");
        assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
        f.collector.primary_released();
        let up = f.frame();
        assert_eq!(
            f.own_kinds(&up),
            vec![
                UiActionKind::ValueChanged,
                UiActionKind::Cleared,
                UiActionKind::Closed,
            ]
        );
        assert_eq!(f.read(|p| p.value()), None);
        assert_eq!(f.read(|p| p.text().to_owned()), "");
        assert!(!f.read(|p| p.is_open()));
        assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    }
}
#[test]
fn collector_host_update_retires_clear_before_late_release() {
    for open in [false, true] {
        let mut f = Fixture::new(TimePicker::new());
        if open {
            f.click(Vec2::new(25., 15.));
        }
        let clear = f.clear_point();
        f.collector.pointer_moved(clear);
        f.collector.primary_pressed();
        let down = f.frame();
        assert!(f.own_kinds(&down).is_empty());
        assert_eq!(f.read(|p| p.is_open()), open);
        let replacement = TimeValue::from_hms(9, 20, 45);
        f.edit(|p| p.set_value(replacement));
        let host = f.frame();
        assert!(f.own_kinds(&host).is_empty());
        f.collector.primary_released();
        let up = f.frame();
        assert!(f.own_kinds(&up).is_empty());
        assert_eq!(f.read(|p| p.value()), replacement);
        assert_eq!(f.read(|p| p.text().to_owned()), "09:20:45");
        assert_eq!(f.read(|p| p.is_open()), open);
    }
}
#[test]
fn collector_open_empty_enter_closes_once_after_clear() {
    for need_confirm in [true, false] {
        let mut picker = TimePicker::new();
        picker.set_need_confirm(need_confirm);
        let mut f = Fixture::new(picker);
        f.click(Vec2::new(25., 15.));
        f.collector.command(input::UiInputCommand::SelectAll);
        f.frame();
        let edited = f.key(input::UiInputKey::Backspace);
        assert!(f.own_kinds(&edited).is_empty());
        assert_eq!(f.read(|p| p.text().to_owned()), "");
        assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
        let out = f.key(input::UiInputKey::Enter);
        assert_eq!(
            f.own_kinds(&out),
            vec![
                UiActionKind::ValueChanged,
                UiActionKind::Cleared,
                UiActionKind::Closed,
            ]
        );
        assert_eq!(f.read(|p| p.value()), None);
        assert!(!f.read(|p| p.is_open()));
        assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    }
}
#[test]
fn collector_composition_binding_echo_and_host_change_retirement() {
    let mut f = Fixture::new(TimePicker::new());
    f.click(Vec2::new(25., 15.));
    f.collector.command(input::UiInputCommand::SelectAll);
    f.frame();
    f.collector.preedit_text("候选", Some((0, 6)));
    f.frame();
    let revision = f.read(|p| p.input.clipboard_snapshot().unwrap().edit_revision);
    let original = f.read(|p| p.value());
    f.edit(|p| p.set_value(original));
    assert_eq!(f.read(|p| p.input.preedit().to_owned()), "候选");
    assert_eq!(
        f.read(|p| p.input.clipboard_snapshot().unwrap().edit_revision),
        revision
    );
    f.edit(|p| p.set_value(TimeValue::from_hms(9, 20, 45)));
    assert_eq!(f.read(|p| p.input.preedit().to_owned()), "");
    assert!(f.read(|p| p.input.clipboard_snapshot().unwrap().edit_revision) > revision);
    assert_eq!(f.read(|p| p.text().to_owned()), "09:20:45");
}
#[test]
fn collector_false_confirm_blur_commits_once_and_escape_cancels() {
    let mut p = TimePicker::new();
    p.set_need_confirm(false);
    let mut f = Fixture::new(p);
    f.click(Vec2::new(25., 15.));
    f.replace("10:21:43");
    let out = f.click(Vec2::new(450., 450.));
    assert_eq!(
        f.own_kinds(&out),
        vec![UiActionKind::ValueChanged, UiActionKind::Closed]
    );
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(10, 21, 43));
    f.click(Vec2::new(25., 15.));
    f.replace("11:22:44");
    let out = f.key(input::UiInputKey::Escape);
    assert_eq!(f.own_kinds(&out), vec![UiActionKind::Closed]);
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(10, 21, 43));
    // 字段已关闭或为空时，后续失焦不能凭空生成午夜值。
    f.edit(|p| p.set_value(None));
    let out = f.click(Vec2::new(450., 450.));
    assert!(!f.own_kinds(&out).contains(&UiActionKind::ValueChanged));
    assert_eq!(f.read(|p| p.value()), None);
}
#[test]
fn collector_keyboard_mode_does_not_take_ordinary_caret_navigation() {
    let mut f = Fixture::new(TimePicker::new());
    f.click(Vec2::new(25., 15.));
    f.key(input::UiInputKey::End);
    let end = f.read(|p| p.input.cursor());
    f.key(input::UiInputKey::ArrowLeft);
    assert_eq!(f.read(|p| p.input.cursor()), end - 1);
    let old = f.read(|p| p.draft);
    f.key(input::UiInputKey::ArrowDown);
    f.key(input::UiInputKey::ArrowRight);
    f.key(input::UiInputKey::ArrowDown);
    assert_ne!(f.read(|p| p.draft), old);
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
}

#[test]
fn twelve_hour_noon_midnight_literals_and_now_sample_are_exact() {
    let mut p = TimePicker::new();
    p.set_use12_hours(true);
    p.set_value(TimeValue::from_hms(0, 5, 37));
    p.set_open(true);
    p.activate_press(PressTarget::Item(TimeItem {
        column: TimeColumn::Meridiem,
        value: 1,
    }));
    assert_eq!(p.draft.hour(), 12);
    assert_eq!(p.text(), "12:05:37 pm");
    p.activate_press(PressTarget::Item(TimeItem {
        column: TimeColumn::Meridiem,
        value: 0,
    }));
    assert_eq!(p.draft.hour(), 0);
    let now = TimeValue::from_hms(23, 59, 58).unwrap();
    assert!(p.select_now_value(now));
    assert_eq!(p.value(), TimeValue::from_hms(0, 5, 37));
    p.activate_press(PressTarget::Confirm);
    assert_eq!(p.value(), Some(now));
    for bad in [
        "",
        "HHH:mm",
        "hh:mm",
        "HH:mm a",
        "HH:mm:ssss",
        "HH [unfinished",
        "HH xx",
        "HH hh",
    ] {
        assert!(TimePicker::validate_format(bad).is_err(), "{bad}");
    }
    for valid in [
        "H:m:s",
        "HHmmss",
        "hh:mm A",
        "mm:ss",
        "HH[时]mm[分]ss[秒]",
        "HH 'hour' mm",
    ] {
        assert!(TimePicker::validate_format(valid).is_ok(), "{valid}");
    }
}
#[test]
fn readonly_keeps_panel_selection_and_disable_retires_pointer_and_composition() {
    let mut p = TimePicker::new();
    p.set_input_read_only(true);
    let mut f = Fixture::new(p);
    f.click(Vec2::new(25., 15.));
    let out = f.replace("19:20:21");
    assert!(f.own_kinds(&out).is_empty());
    assert_eq!(f.read(|p| p.text().to_owned()), "08:15:37");
    f.key(input::UiInputKey::ArrowDown);
    f.key(input::UiInputKey::Enter);
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(9, 15, 37));
    f.edit(|p| {
        p.set_input_read_only(false);
        p.set_open(true);
    });
    let clear = f.clear_point();
    f.collector.pointer_moved(clear);
    f.collector.primary_pressed();
    f.frame();
    f.edit(|p| p.set_enabled(false));
    f.collector.primary_released();
    let out = f.frame();
    assert!(f.own_kinds(&out).is_empty());
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(9, 15, 37));
    assert!(!f.read(|p| p.open));
}
#[test]
fn four_placements_clamp_and_three_sizes_preserve_input_geometry() {
    for placement in [
        TimePickerPlacement::BottomLeft,
        TimePickerPlacement::BottomRight,
        TimePickerPlacement::TopLeft,
        TimePickerPlacement::TopRight,
    ] {
        let mut p = TimePicker::new();
        p.set_placement(placement);
        p.layout(Vec2::new(300., 190.), Vec2::new(190., 32.));
        p.set_open(true);
        p.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(320., 200.)));
        let b = p.popup_bounds().unwrap();
        assert!(b.min.x >= 0. && b.min.y >= 0. && b.max.x <= 320. && b.max.y <= 200.);
    }
}

#[test]
fn three_sizes_and_four_variants_resolve_without_losing_author_status() {
    for (size, height) in [
        (TimePickerSize::Small, 24.),
        (TimePickerSize::Medium, 32.),
        (TimePickerSize::Large, 40.),
    ] {
        for variant in [
            TimePickerVariant::Outlined,
            TimePickerVariant::Filled,
            TimePickerVariant::Borderless,
            TimePickerVariant::Underlined,
        ] {
            let mut p = TimePicker::new();
            p.set_size(size);
            p.set_variant(variant);
            p.set_status(TimePickerStatus::Warning);
            p.layout(Vec2::ZERO, Vec2::new(240., 80.));
            assert_eq!(p.bounds().height(), height);
            assert_eq!(p.input.variant(), variant);
            assert_eq!(p.input.status(), TimePickerStatus::Warning);
        }
    }
}

#[test]
fn collector_clipboard_paste_remains_draft_and_preserves_hidden_seconds() {
    let mut picker = TimePicker::new();
    picker.try_set_format("HH:mm").unwrap();
    let mut f = Fixture::new(picker);
    f.click(Vec2::new(25., 15.));
    f.collector.command(input::UiInputCommand::SelectAll);
    f.frame();
    f.collector
        .clipboard_command(input::UiInputCommand::Paste, Some("18:42".into()));
    let paste = f.frame();
    assert!(f.own_kinds(&paste).is_empty());
    assert_eq!(f.read(|p| p.text().to_owned()), "18:42");
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    let out = f.key(input::UiInputKey::Enter);
    assert_eq!(
        f.own_kinds(&out),
        vec![UiActionKind::ValueChanged, UiActionKind::Closed]
    );
    assert_eq!(f.read(|p| p.canonical_value()), "18:42:37");
}

#[test]
fn closed_panel_escape_cancels_typed_and_composition_before_false_confirm_blur() {
    let mut picker = TimePicker::new();
    picker.set_need_confirm(false);
    let mut f = Fixture::new(picker);
    f.runtime.focus_widget(f.input);
    f.frame();
    assert!(!f.read(|p| p.is_open()));
    f.replace("19:20:21");
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    let out = f.key(input::UiInputKey::Escape);
    assert!(f.own_kinds(&out).is_empty());
    assert_eq!(f.read(|p| p.text().to_owned()), "08:15:37");
    let out = f.click(Vec2::new(450., 450.));
    assert!(!f.own_kinds(&out).contains(&UiActionKind::ValueChanged));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    f.runtime.focus_widget(f.input);
    f.frame();
    f.collector.preedit_text("候选", Some((0, 6)));
    f.frame();
    assert!(f.read(|p| p.input.has_pending_composition()));
    let out = f.key(input::UiInputKey::Escape);
    assert!(f.own_kinds(&out).is_empty());
    assert!(!f.read(|p| p.input.has_pending_composition()));
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
}
#[test]
fn accepted_formats_roundtrip_all_visible_units_and_reject_ambiguous_boundaries() {
    for bad in ["Hmm", "mss", "H[]mm", "hmm a", "H[1]mm"] {
        assert!(TimePicker::validate_format(bad).is_err(), "{bad}");
    }
    for pattern in [
        "HH:mm:ss",
        "H:m:s",
        "HHmmss",
        "HHm",
        "hhmmA",
        "h:mm:ss a",
        "mm:ss",
        "ss",
        "HH.mm.ss",
        "HH时mm分ss秒",
        "H[时]m[分]s[秒]",
        "HH 'hour' mm",
        "[ ]HHmm[ ]",
        "HH[1]mm",
    ] {
        let format = TimeFormat::parse(pattern).unwrap();
        for hour in 0..24 {
            for minute in [0, 1, 9, 10, 24, 59] {
                for second in [0, 1, 9, 10, 37, 59] {
                    let value = TimeValue::from_hms(hour, minute, second).unwrap();
                    let text = format.format(value);
                    assert_eq!(
                        format.parse_value(&text, value),
                        Some(value),
                        "{pattern}: {text}"
                    );
                }
            }
        }
    }
}
#[test]
fn host_binding_parser_prefers_canonical_and_accepts_current_legacy_display() {
    let mut p = TimePicker::new();
    p.set_value(TimeValue::from_hms(8, 15, 37));
    for (pattern, text) in [("HH.mm.ss", "13.24.56"), ("HH时mm分ss秒", "13时24分56秒")] {
        p.try_set_format(pattern).unwrap();
        assert_eq!(
            p.parse_value_for_binding(text),
            TimeValue::from_hms(13, 24, 56)
        );
        assert_eq!(
            TimePicker::parse_value_with_format(text, pattern, TimeValue::MIDNIGHT),
            TimeValue::from_hms(13, 24, 56)
        );
        assert_eq!(
            p.parse_value_for_binding("13:24:56"),
            TimeValue::from_hms(13, 24, 56)
        );
    }
    p.try_set_format("HH.mm").unwrap();
    assert_eq!(
        p.parse_value_for_binding("13.24"),
        TimeValue::from_hms(13, 24, 37)
    );
    assert_eq!(p.parse_value_for_binding("bad"), None);
}
#[test]
fn actual_semantics_clear_publishes_parent_clear_but_empty_setvalue_remains_draft() {
    let mut f = Fixture::new(TimePicker::new());
    let clear = f.read(|p| p.input.semantics_children()[0].id);
    assert!(
        f.runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(clear)
            .is_some()
    );
    f.runtime
        .perform_semantics_action(crate::SemanticsActionRequest {
            target: clear,
            action: crate::SemanticsAction::Activate,
        });
    let out = f.frame();
    assert_eq!(
        f.own_kinds(&out),
        vec![UiActionKind::ValueChanged, UiActionKind::Cleared]
    );
    assert_eq!(f.read(|p| p.value()), None);
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    f.edit(|p| p.set_value(TimeValue::from_hms(8, 15, 37)));
    f.frame();
    f.runtime
        .perform_semantics_action(crate::SemanticsActionRequest {
            target: f.input,
            action: crate::SemanticsAction::SetValue(String::new()),
        });
    let out = f.frame();
    assert!(f.own_kinds(&out).is_empty());
    assert_eq!(f.read(|p| p.text().to_owned()), "");
    assert_eq!(f.read(|p| p.value()), TimeValue::from_hms(8, 15, 37));
    let out = f.key(input::UiInputKey::Enter);
    assert_eq!(
        f.own_kinds(&out),
        vec![UiActionKind::ValueChanged, UiActionKind::Cleared]
    );
    assert_eq!(f.read(|p| p.value()), None);
}
#[test]
fn actual_semantics_open_clear_closes_once_and_keeps_real_focus() {
    for need_confirm in [true, false] {
        let mut picker = TimePicker::new();
        picker.set_need_confirm(need_confirm);
        let mut f = Fixture::new(picker);
        f.click(Vec2::new(25., 15.));
        f.replace("12:34:56");
        let clear = f.read(|p| p.input.semantics_children()[0].id);
        f.runtime
            .perform_semantics_action(crate::SemanticsActionRequest {
                target: clear,
                action: crate::SemanticsAction::Activate,
            });
        let out = f.frame();
        assert_eq!(
            f.own_kinds(&out),
            vec![
                UiActionKind::ValueChanged,
                UiActionKind::Cleared,
                UiActionKind::Closed,
            ]
        );
        assert_eq!(f.read(|p| p.value()), None);
        assert_eq!(f.read(|p| p.text().to_owned()), "");
        assert!(!f.read(|p| p.is_open()));
        assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    }
}
#[test]
fn readonly_picker_keeps_pointer_and_semantics_clear_while_ordinary_input_does_not() {
    let mut p = TimePicker::new();
    p.set_input_read_only(true);
    let mut f = Fixture::new(p);
    let point = f.read(|p| {
        let r = p.input.composite_clear_bounds().unwrap();
        (r.min + r.max) * 0.5
    });
    let out = f.click(point);
    assert_eq!(
        f.own_kinds(&out),
        vec![UiActionKind::ValueChanged, UiActionKind::Cleared]
    );
    assert_eq!(f.read(|p| p.value()), None);
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    f.edit(|p| p.set_value(TimeValue::from_hms(8, 15, 37)));
    f.frame();
    let clear = f.read(|p| p.input.semantics_children()[0].id);
    f.runtime
        .perform_semantics_action(crate::SemanticsActionRequest {
            target: clear,
            action: crate::SemanticsAction::Activate,
        });
    let out = f.frame();
    assert_eq!(
        f.own_kinds(&out),
        vec![UiActionKind::ValueChanged, UiActionKind::Cleared]
    );
    assert_eq!(f.read(|p| p.value()), None);
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.runtime.scene().focused_widget(), Some(f.input));
    let mut plain = TextInput::new();
    plain.set_allow_clear(true);
    plain.set_text("ordinary");
    plain.set_read_only(true);
    plain.layout(Vec2::ZERO, Vec2::new(220., 32.));
    assert!(plain.composite_clear_bounds().is_none());
    assert!(plain.semantics_children().is_empty());
}
#[test]
#[allow(deprecated)]
fn legacy_aggregate_clear_drag_cancel_and_outside_share_authoritative_helpers() {
    fn pointer(p: Vec2, pressed: bool, released: bool) -> EventState {
        EventState {
            focus: true,
            pointer: Some(PointerState {
                position: p,
                pressed,
                released,
            }),
            ..Default::default()
        }
    }
    let mut p = TimePicker::new();
    p.set_value(TimeValue::from_hms(8, 15, 37));
    p.layout(Vec2::ZERO, Vec2::new(220., 40.));
    let clear = p.input.composite_clear_bounds().unwrap();
    let center = (clear.min + clear.max) * 0.5;
    assert_eq!(
        p.update_interaction(pointer(center, true, false)),
        TimePickerEvent::None
    );
    assert!(!p.is_open());
    assert_eq!(
        p.update_interaction(pointer(Vec2::new(250., 15.), false, true)),
        TimePickerEvent::None
    );
    assert!(p.value().is_some());
    assert!(!p.is_open());
    p.update_interaction(pointer(center, true, false));
    p.update_interaction(EventState::default());
    assert_eq!(
        p.update_interaction(pointer(center, false, true)),
        TimePickerEvent::None
    );
    assert!(p.value().is_some());
    p.update_interaction(pointer(center, true, false));
    assert_eq!(
        p.update_interaction(pointer(center, false, true)),
        TimePickerEvent::Cleared
    );
    assert_eq!(p.value(), None);
    assert!(!p.is_open());
    p.set_value(TimeValue::from_hms(8, 15, 37));
    assert_eq!(
        p.update_interaction(pointer(Vec2::new(20., 15.), true, false)),
        TimePickerEvent::Opened
    );
    p.update_interaction(pointer(Vec2::new(20., 15.), false, true));
    p.activate_press(PressTarget::Item(TimeItem {
        column: TimeColumn::Minute,
        value: 20,
    }));
    assert_eq!(
        p.update_interaction(pointer(Vec2::new(400., 400.), true, false)),
        TimePickerEvent::Closed
    );
    assert_eq!(p.value(), TimeValue::from_hms(8, 15, 37));
    p.update_interaction(EventState::default());
    p.set_open(true);
    p.update_interaction(pointer(center, true, false));
    assert!(p.is_open());
    assert_eq!(
        p.update_interaction(pointer(center, false, true)),
        TimePickerEvent::Cleared
    );
    assert_eq!(p.value(), None);
    assert!(!p.is_open());
}
#[test]
fn real_paint_projects_icon_clear_and_placeholder_colors_independently() {
    fn paint(p: &TimePicker) -> cell_graphics::UiMesh {
        let mut font = crate::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        p.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            font.last_error().is_none(),
            "the paint fixture must have healthy font resources"
        );
        assert!(
            !mesh.vertices.is_empty(),
            "the real input must paint its shape decorations"
        );
        assert!(
            !mesh.glyphs.is_empty(),
            "the real input must paint text glyphs"
        );
        mesh
    }
    let icon = Color32::from_rgb(251, 11, 23);
    let clear = Color32::from_rgb(7, 239, 37);
    let placeholder = Color32::from_rgb(31, 41, 241);
    let text = Color32::from_rgb(231, 187, 13);
    let mut p = TimePicker::new();
    p.set_value(TimeValue::from_hms(8, 15, 37));
    {
        let s = p.style_mut();
        s.icon_color = icon;
        s.clear_color = clear;
        s.placeholder_color = placeholder;
        s.text_color = text;
    }
    p.set_prefix_icon(Some(crate::IconRef::from_static("cell/widgets/clock")));
    p.layout(Vec2::ZERO, Vec2::new(240., 40.));
    let painted = paint(&p);
    assert!(painted.vertices.iter().any(|v| v.color == icon));
    assert!(painted.vertices.iter().any(|v| v.color == clear));
    assert!(
        painted
            .vertices
            .iter()
            .all(|v| v.color != text && v.color != placeholder)
    );
    assert!(painted.glyphs.iter().any(|g| g.color == text));
    assert!(
        painted
            .glyphs
            .iter()
            .all(|g| g.color != placeholder && g.color != icon && g.color != clear)
    );
    p.set_value(None);
    let painted = paint(&p);
    assert!(painted.vertices.iter().any(|v| v.color == icon));
    assert!(
        painted
            .vertices
            .iter()
            .all(|v| v.color != clear && v.color != text && v.color != placeholder)
    );
    assert!(painted.glyphs.iter().any(|g| g.color == placeholder));
    assert!(
        painted
            .glyphs
            .iter()
            .all(|g| g.color != text && g.color != icon && g.color != clear)
    );
}
#[test]
fn theme_application_installs_only_the_final_parent_resolved_input_style() {
    let mut p = TimePicker::new();
    p.set_value(TimeValue::from_hms(8, 15, 37));
    p.layout(Vec2::ZERO, Vec2::new(240., 40.));
    p.mark_clean();
    let before = p.input.invalidation();
    assert_eq!(before, WidgetInvalidation::Clean);
    p.apply_theme(&Theme::light());
    assert_eq!(p.input.style().background, p.style.background);
    assert_eq!(p.input.style().placeholder_color, p.style.placeholder_color);
    assert_eq!(p.input.style().min_size, p.style.size);
}

#[test]
fn right_click_opens_input_context_menu_without_opening_time_popup() {
    let mut f = Fixture::new(TimePicker::new());
    let point = Vec2::new(25., 15.);
    f.collector.pointer_moved(point);
    f.collector.secondary_pressed();
    f.collector.secondary_released();
    let out = f.frame();
    assert!(!f.read(|p| p.is_open()));
    assert!(!f.own_kinds(&out).contains(&UiActionKind::Opened));
    assert!(f.read(|p| p.input.context_menu().is_some_and(|m| m.is_visible())));

    // 点击“全选”后应选中时间文本且仍不展开时间弹层
    let select_all_pos = f.read(|p| {
        let menu = p.input.context_menu().unwrap();
        let idx = menu
            .items()
            .iter()
            .position(|i| i.key.as_deref() == Some("select_all"))
            .unwrap();
        let rect = menu.item_bounds(idx).unwrap();
        (rect.min + rect.max) * 0.5
    });
    f.click(select_all_pos);
    assert!(!f.read(|p| p.is_open()));
    assert_eq!(f.read(|p| p.input.selection_range()), Some(0..8));
}
