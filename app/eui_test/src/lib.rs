pub mod antd;
pub mod dock;
pub mod grid_canvas;
pub mod runtime;
pub mod ui;
#[cfg(target_arch = "wasm32")]
pub mod web_runtime;

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default)]

    use eui::{
        ColorPicker, InputNumber, InputNumberEvent, Message, MessageEvent, MessageKind,
        MessageStyle, Popover, PopoverEvent, Select, SelectEvent, Switch, SwitchEvent, Widget,
        WidgetInteraction,
    };
    use math::{Color32, Vec2};

    #[test]
    fn switch_toggles_with_pointer() {
        let mut toggle = Switch::new();
        toggle.layout(Vec2::ZERO, Vec2::new(120.0, 40.0));

        let mut press = WidgetInteraction::default();
        press.pointer = Some(eui::PointerState {
            position: Vec2::new(24.0, 18.0),
            pressed: true,
            released: false,
        });
        toggle.update_interaction(press);

        let mut release = WidgetInteraction::default();
        release.pointer = Some(eui::PointerState {
            position: Vec2::new(24.0, 18.0),
            pressed: false,
            released: true,
        });
        let event = toggle.update_interaction(release);
        assert_eq!(event, SwitchEvent::Toggled(true));
        assert!(toggle.checked());
    }

    #[test]
    fn input_number_increments_on_plus_click() {
        let mut input = InputNumber::new();
        input.layout(Vec2::ZERO, Vec2::new(160.0, 40.0));
        let mut focus = WidgetInteraction::default();
        focus.focus = true;
        input.update_interaction(focus);
        input.layout(Vec2::ZERO, Vec2::new(160.0, 40.0));
        let bounds = input.bounds();
        let style = *input.style();
        let plus_x = bounds.max.x - style.spinner_width * 0.5;
        let y = bounds.min.y + bounds.height() * 0.25;

        let mut press = WidgetInteraction::default();
        press.focus = true;
        press.pointer = Some(eui::PointerState {
            position: Vec2::new(plus_x, y),
            pressed: true,
            released: false,
        });
        input.update_interaction(press);

        let mut release = WidgetInteraction::default();
        release.focus = true;
        release.pointer = Some(eui::PointerState {
            position: Vec2::new(plus_x, y),
            pressed: false,
            released: true,
        });
        let event = input.update_interaction(release);
        assert!(
            matches!(event, InputNumberEvent::Incremented(value) if (value - 1.0).abs() < f64::EPSILON)
        );
    }

    #[test]
    fn select_changes_selected_option() {
        let mut select = Select::new(vec!["A".into(), "B".into(), "C".into()]);
        let style = select.style().clone();
        select.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        let bounds = select.bounds();

        let center_y = (bounds.min.y + bounds.max.y) * 0.5;
        let mut press = WidgetInteraction::default();
        press.pointer = Some(eui::PointerState {
            position: Vec2::new(bounds.min.x + 8.0, center_y),
            pressed: true,
            released: false,
        });
        let open_event = select.update_interaction(press);
        assert!(matches!(open_event, SelectEvent::Opened));

        let option_y = bounds.max.y + style.dropdown_offset + style.option_height * 0.5;
        let mut release = WidgetInteraction::default();
        release.pointer = Some(eui::PointerState {
            position: Vec2::new(bounds.min.x + 8.0, option_y),
            pressed: false,
            released: true,
        });
        let event = select.update_interaction(release);
        assert_eq!(event, SelectEvent::Changed(0));
        assert_eq!(select.selected(), Some(0));
    }

    #[test]
    fn popover_closes_when_clicking_outside() {
        let mut popover = Popover::new("info");
        popover.layout(Vec2::ZERO, Vec2::new(160.0, 120.0));
        assert_eq!(popover.set_visible(true), PopoverEvent::Opened);

        let mut interaction = WidgetInteraction::default();
        interaction.pointer = Some(eui::PointerState {
            position: Vec2::new(popover.bounds().max.x + 20.0, popover.bounds().max.y + 20.0),
            pressed: true,
            released: false,
        });
        let event = popover.update_interaction(interaction);
        assert_eq!(event, PopoverEvent::Closed);
        assert!(!popover.is_visible());
    }

    #[test]
    fn color_picker_tracks_preset_selection() {
        let mut picker = ColorPicker::new();
        picker.set_presets(vec![
            Color32::from_rgb(255, 0, 0),
            Color32::from_rgb(0, 0, 255),
        ]);
        picker.set_color(Color32::from_rgb(255, 0, 0));
        assert_eq!(picker.selected_preset(), Some(0));
        picker.set_color(Color32::from_rgb(12, 34, 56));
        assert_eq!(picker.selected_preset(), None);
    }

    #[test]
    fn color_picker_toggles_popover_visibility() {
        let mut picker = ColorPicker::new();
        picker.layout(Vec2::ZERO, Vec2::new(200.0, 60.0));
        assert!(!picker.is_popup_visible());

        let bounds = picker.bounds();
        let center = Vec2::new(
            (bounds.min.x + bounds.max.x) * 0.5,
            (bounds.min.y + bounds.max.y) * 0.5,
        );

        let mut press = WidgetInteraction::default();
        press.pointer = Some(eui::PointerState {
            position: center,
            pressed: true,
            released: false,
        });
        picker.update_interaction(press);

        let mut release = WidgetInteraction::default();
        release.pointer = Some(eui::PointerState {
            position: center,
            pressed: false,
            released: true,
        });
        picker.update_interaction(release);
        assert!(picker.is_popup_visible());

        let mut close = WidgetInteraction::default();
        close.pointer = Some(eui::PointerState {
            position: Vec2::new(bounds.min.x - 200.0, bounds.min.y - 200.0),
            pressed: true,
            released: false,
        });
        picker.update_interaction(close);
        assert!(!picker.is_popup_visible());
    }

    #[test]
    fn message_auto_closes_after_duration() {
        let mut message =
            Message::with_style("loading", MessageKind::Info, MessageStyle::default());
        message.set_duration(Some(0.1));
        assert!(message.tick(0.05).is_none());
        let event = message.tick(0.1).unwrap();
        assert_eq!(event, MessageEvent::Closed);
    }
}
