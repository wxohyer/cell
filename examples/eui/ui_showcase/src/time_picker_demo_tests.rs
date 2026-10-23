use super::*;
use eui::{TimePicker, TimePickerPlacement, TimePickerVariant};

fn picker<T>(app: &UiShowcase, name: &str, f: impl FnOnce(&TimePicker) -> T) -> T {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.declarative.output().id(name).unwrap(), |widget| {
            f(widget.as_any().downcast_ref::<TimePicker>().unwrap())
        })
        .unwrap()
}

#[test]
fn time_picker_matrix_uses_real_widgets_and_theme_round_trip_preserves_metadata_and_seconds() {
    let mut app = UiShowcase::build();
    app.navigate(4, "Data Entry");
    for (mode, density) in [
        (ThemeMode::Light, ThemeDensity::Comfortable),
        (ThemeMode::Dark, ThemeDensity::Compact),
        (ThemeMode::Light, ThemeDensity::Comfortable),
    ] {
        app.set_appearance(mode, density);
        for (name, height) in [("small", 24.), ("medium", 32.), ("large", 40.)] {
            picker(&app, &format!("time-picker-demo-{name}"), |picker| {
                assert_eq!(picker.style().size.y, height);
                assert_eq!(picker.canonical_value(), "12:08:23");
            });
        }
        for (name, variant) in [
            ("outlined", TimePickerVariant::Outlined),
            ("filled", TimePickerVariant::Filled),
            ("borderless", TimePickerVariant::Borderless),
            ("underlined", TimePickerVariant::Underlined),
        ] {
            assert_eq!(
                picker(
                    &app,
                    &format!("time-picker-demo-{name}"),
                    TimePicker::variant
                ),
                variant
            );
        }
        for (name, placement) in [
            ("bottom-left", TimePickerPlacement::BottomLeft),
            ("bottom-right", TimePickerPlacement::BottomRight),
            ("top-left", TimePickerPlacement::TopLeft),
            ("top-right", TimePickerPlacement::TopRight),
        ] {
            assert_eq!(
                picker(
                    &app,
                    &format!("time-picker-demo-{name}"),
                    TimePicker::placement
                ),
                placement
            );
        }
        picker(&app, "time-picker-demo-controlled", |picker| {
            assert!(picker.need_confirm());
            assert_eq!(picker.canonical_value(), "13:30:56");
        });
        picker(&app, "time-picker-demo-minute-mirror", |picker| {
            assert_eq!(picker.formatted_value(), "13:30");
            assert_eq!(picker.canonical_value(), "13:30:56");
        });
        picker(&app, "time-picker-demo-midnight", |picker| {
            assert_eq!(picker.canonical_value(), "00:00:00");
            assert_eq!(picker.formatted_value(), "12:00:00 am");
        });
        picker(&app, "time-picker-demo-noon", |picker| {
            assert_eq!(picker.canonical_value(), "12:00:00");
            assert_eq!(picker.formatted_value(), "12:00:00 pm");
        });
        assert!(!picker(
            &app,
            "time-picker-demo-immediate",
            TimePicker::need_confirm
        ));
        assert!(picker(
            &app,
            "time-picker-demo-scroll-change",
            TimePicker::change_on_scroll
        ));
        assert!(!picker(
            &app,
            "time-picker-demo-scroll-browse",
            TimePicker::change_on_scroll
        ));
        assert!(picker(
            &app,
            "time-picker-demo-readonly",
            TimePicker::input_read_only
        ));
        assert!(picker(
            &app,
            "time-picker-demo-hide-disabled",
            TimePicker::hide_disabled_options
        ));
    }
    for name in ["host", "invalid-host", "reset"] {
        let id = app
            .declarative
            .output()
            .id(&format!("time-picker-demo-{name}"))
            .unwrap();
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| widget.activation_focus_policy()),
            Some(eui::ActivationFocusPolicy::Preserve)
        );
    }
}
