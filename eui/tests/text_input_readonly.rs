use eui::*;
use math::Vec2;

#[test]
fn editability_changes_break_typing_groups_without_discarding_history() {
    for disable in [false, true] {
        let mut input = TextInput::new();
        let insert = |input: &mut TextInput, text: &str| {
            input.update_interaction(EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some(text.into()),
                    ..Default::default()
                }),
                ..Default::default()
            });
        };
        insert(&mut input, "a");
        if disable {
            input.set_enabled(false);
        } else {
            input.set_read_only(true);
        }
        assert!(!input.undo());
        assert_eq!(input.is_focused(), !disable);
        input.set_enabled(true);
        input.set_read_only(false);
        insert(&mut input, "b");
        assert_eq!(input.text(), "ab");
        assert!(input.undo());
        assert_eq!(input.text(), "a", "disable={disable}");
        assert!(input.undo());
        assert_eq!(input.text(), "");
    }
}

#[test]
fn readonly_navigation_and_copy_keep_text_intact() {
    let mut input = TextInput::new();
    input.set_text("a中b");
    input.set_read_only(true);
    let id = input.id();
    let mut runtime = UiRuntime::new(UiScene::new(input));
    runtime.focus_widget(id);
    let size = Vec2::new(500.0, 200.0);
    runtime.update(size);
    let cursor = |runtime: &UiRuntime| {
        runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<TextInput>().unwrap().cursor()
            })
            .unwrap()
    };
    runtime.move_to_end();
    runtime.update(size);
    assert_eq!(cursor(&runtime), 5);
    runtime.move_left();
    runtime.update(size);
    assert_eq!(cursor(&runtime), 4);
    runtime.move_left();
    runtime.update(size);
    assert_eq!(cursor(&runtime), 1);
    runtime.move_right();
    runtime.update(size);
    assert_eq!(cursor(&runtime), 4);
    runtime.move_to_start();
    runtime.update(size);
    assert_eq!(cursor(&runtime), 0);
    runtime.select_all();
    runtime.update(size);
    runtime
        .scene_mut()
        .with_widget_mut(id, |w| {
            let input = w.as_any_mut().downcast_mut::<TextInput>().unwrap();
            let event = input.update_interaction(EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    copy: true,
                    ..Default::default()
                }),
                ..Default::default()
            });
            assert_eq!(event.clipboard_text.as_deref(), Some("a中b"));
            assert!(!event.changed);
        })
        .unwrap();
}

#[test]
fn readonly_rejects_each_text_mutation() {
    for multiline in [false, true] {
        for edit in [
            TextEditState {
                insert: Some("new".into()),
                ..Default::default()
            },
            TextEditState {
                backspace: 1,
                ..Default::default()
            },
            TextEditState {
                delete: 1,
                ..Default::default()
            },
            TextEditState {
                cut: true,
                ..Default::default()
            },
            TextEditState {
                submit: true,
                ..Default::default()
            },
        ] {
            let mut input = TextInput::new();
            input.set_text("a中b");
            input.set_multiline(multiline);
            input.set_read_only(true);
            input.select_all();
            let event = input.update_interaction(EventState {
                focus: true,
                text_edit: Some(edit),
                ..Default::default()
            });
            assert_eq!(input.text(), "a中b");
            assert!(!event.changed);
            assert!(!event.submitted);
        }
    }
}
