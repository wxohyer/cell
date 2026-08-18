//! Deprecated typed-event adapters for the unified widget Action stream.

use super::scene::UiFrame;
use super::{
    ButtonEvent, CheckboxEvent, CollapseEvent, ColorPickerEvent, ColorPickerPart, ContextMenuEvent,
    DatePickerEvent, DateValue, DropdownEvent, DropdownOpenSource, InputNumberEvent,
    InspectorEvent, InspectorResponse, InspectorValue, ListViewEvent, MenuEvent,
    MessageCloseReason, MessageEvent, MessageId, ModalEvent, PopconfirmEvent, PopoverEvent,
    RadioButtonEvent, SegmentId, SegmentedEvent, SelectEvent, SliderResponse, SwitchEvent,
    TabEvent, TabId, TextInputEvent, TimePickerEvent, TimeValue, TreeViewEvent, UiAction,
    UiActionKind, UiActionValue, UiCloseReason, UiColorSource, UiOpenSource, UiPropertyValue,
    UiSelectionKey, WidgetId, WidgetRole, WidgetUpdate, WindowEvent,
};

/// Mirrors unified widget output into the deprecated typed event arrays.
///
/// Compatibility lives at this boundary so migrated widgets and the main scene
/// traversal stay independent from concrete Rust widget types.
fn menu_event_from_actions(actions: &[UiAction]) -> MenuEvent {
    let mut event = MenuEvent::default();
    for action in actions {
        match action.kind {
            UiActionKind::Activated => {
                if let UiActionValue::Text(key) = &action.value {
                    event.clicked = Some(key.clone());
                }
            }
            UiActionKind::SelectionChanged => {
                if let UiActionValue::Text(key) = &action.value {
                    event.selected = Some(key.clone());
                    event.selection_changed = true;
                }
            }
            UiActionKind::Expanded | UiActionKind::Collapsed => {
                if let UiActionValue::Text(key) = &action.value {
                    event.open_changed = Some((key.clone(), action.kind == UiActionKind::Expanded));
                }
            }
            _ => {}
        }
    }
    event
}

fn stable_id_from_action(action: &UiAction) -> Option<uuid::Uuid> {
    match &action.value {
        UiActionValue::Selection {
            key: Some(UiSelectionKey::StableId(id)),
            ..
        }
        | UiActionValue::Item { id, .. } => Some(*id),
        _ => None,
    }
}

pub(super) fn append_compat_widget_events(
    role: WidgetRole,
    widget_id: WidgetId,
    output: &WidgetUpdate,
    frame: &mut UiFrame,
) {
    match role {
        WidgetRole::Button => {
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::Pressed => ButtonEvent::Pressed,
                    UiActionKind::Released => ButtonEvent::Released,
                    UiActionKind::Activated => ButtonEvent::Clicked,
                    _ => continue,
                };
                frame.button_events.push((widget_id, event));
            }
        }
        WidgetRole::TextInput => {
            let event = TextInputEvent {
                changed: output
                    .actions
                    .iter()
                    .any(|action| action.kind == UiActionKind::ValueChanged),
                submitted: output
                    .actions
                    .iter()
                    .any(|action| action.kind == UiActionKind::Submitted),
                focus_requested: output.focus_requested,
                clipboard_text: output.clipboard_text.clone(),
            };
            if event.changed
                || event.submitted
                || event.focus_requested
                || event.clipboard_text.is_some()
            {
                frame.text_input_events.push((widget_id, event));
            }
        }
        WidgetRole::Checkbox => {
            for action in &output.actions {
                if action.kind == UiActionKind::ValueChanged
                    && let UiActionValue::Bool(value) = &action.value
                {
                    frame
                        .checkbox_events
                        .push((widget_id, CheckboxEvent::Changed(*value)));
                }
            }
        }
        WidgetRole::RadioButton => {
            if output
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::SelectionChanged)
            {
                frame
                    .radio_button_events
                    .push((widget_id, RadioButtonEvent::Selected));
            }
        }
        WidgetRole::Switch => {
            for action in &output.actions {
                if action.kind == UiActionKind::ValueChanged
                    && let UiActionValue::Bool(value) = &action.value
                {
                    frame
                        .switch_events
                        .push((widget_id, SwitchEvent::Toggled(*value)));
                }
            }
        }
        WidgetRole::Slider => {
            let mut response = SliderResponse::default();
            for action in &output.actions {
                if let UiActionValue::Number(value) = &action.value {
                    response.value = *value as f32;
                }
                match action.kind {
                    UiActionKind::Pressed => response.drag_started = true,
                    UiActionKind::ValueChanged => response.changed = true,
                    UiActionKind::Released => response.drag_ended = true,
                    _ => {}
                }
            }
            if response.changed || response.drag_started || response.drag_ended {
                frame.slider_events.push((widget_id, response));
            }
        }
        WidgetRole::InputNumber => {
            for action in &output.actions {
                let UiActionValue::Number(value) = &action.value else {
                    continue;
                };
                let event = match action.kind {
                    UiActionKind::ValueChanged => InputNumberEvent::Changed(*value),
                    UiActionKind::Incremented => InputNumberEvent::Incremented(*value),
                    UiActionKind::Decremented => InputNumberEvent::Decremented(*value),
                    _ => continue,
                };
                frame.input_number_events.push((widget_id, event));
            }
        }
        WidgetRole::TimePicker => {
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::Opened => TimePickerEvent::Opened,
                    UiActionKind::Closed => TimePickerEvent::Closed,
                    UiActionKind::Cleared => TimePickerEvent::Cleared,
                    UiActionKind::ValueChanged => {
                        let UiActionValue::Time {
                            hour,
                            minute,
                            second,
                        } = &action.value
                        else {
                            continue;
                        };
                        let Some(value) = TimeValue::from_hms(*hour, *minute, *second) else {
                            continue;
                        };
                        TimePickerEvent::Changed(value)
                    }
                    _ => continue,
                };
                frame.time_picker_events.push((widget_id, event));
            }
        }
        WidgetRole::DatePicker => {
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::Opened => DatePickerEvent::Opened,
                    UiActionKind::Closed => DatePickerEvent::Closed,
                    UiActionKind::Cleared => DatePickerEvent::Cleared,
                    UiActionKind::ValueChanged => {
                        let UiActionValue::Date { year, month, day } = &action.value else {
                            continue;
                        };
                        let Some(value) = DateValue::from_ymd(*year, *month, *day) else {
                            continue;
                        };
                        DatePickerEvent::Changed(value)
                    }
                    UiActionKind::ViewChanged => {
                        let UiActionValue::CalendarPanel { year, month } = &action.value else {
                            continue;
                        };
                        DatePickerEvent::PanelChanged {
                            year: *year,
                            month: *month,
                        }
                    }
                    _ => continue,
                };
                frame.date_picker_events.push((widget_id, event));
            }
        }
        WidgetRole::Select => {
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::Opened => SelectEvent::Opened,
                    UiActionKind::Closed => SelectEvent::Closed,
                    UiActionKind::Cleared => SelectEvent::Cleared,
                    UiActionKind::SelectionChanged => {
                        let index = match &action.value {
                            UiActionValue::Selection { index, .. }
                            | UiActionValue::Index(index) => *index,
                            _ => continue,
                        };
                        SelectEvent::Changed(index)
                    }
                    _ => continue,
                };
                frame.select_events.push((widget_id, event));
            }
        }
        WidgetRole::SegmentedControl => {
            for action in &output.actions {
                if action.kind != UiActionKind::SelectionChanged {
                    continue;
                }
                let UiActionValue::Selection {
                    index,
                    key: Some(UiSelectionKey::StableId(id)),
                } = &action.value
                else {
                    continue;
                };
                frame.segmented_events.push((
                    widget_id,
                    SegmentedEvent::SelectionChanged {
                        id: SegmentId::from_uuid(*id),
                        index: *index,
                    },
                ));
            }
        }
        WidgetRole::Popover => {
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::Opened => PopoverEvent::Opened,
                    UiActionKind::Closed => PopoverEvent::Closed,
                    _ => continue,
                };
                frame.popover_events.push((widget_id, event));
            }
        }
        WidgetRole::Popconfirm => {
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::Opened => PopconfirmEvent::Opened,
                    UiActionKind::Confirmed => PopconfirmEvent::Confirmed,
                    UiActionKind::Cancelled => PopconfirmEvent::Cancelled,
                    UiActionKind::Closed => PopconfirmEvent::Closed,
                    _ => continue,
                };
                frame.popconfirm_events.push((widget_id, event));
            }
        }
        WidgetRole::Dropdown => {
            let mut event = DropdownEvent {
                menu: menu_event_from_actions(&output.actions),
                ..DropdownEvent::default()
            };
            for action in &output.actions {
                match action.kind {
                    UiActionKind::Opened | UiActionKind::Closed => {
                        let UiActionValue::OpenSource(source) = &action.value else {
                            continue;
                        };
                        event.open_changed = Some((
                            action.kind == UiActionKind::Opened,
                            match source {
                                UiOpenSource::Trigger => DropdownOpenSource::Trigger,
                                UiOpenSource::Content => DropdownOpenSource::Menu,
                                UiOpenSource::Outside => DropdownOpenSource::Outside,
                                UiOpenSource::Programmatic => DropdownOpenSource::Programmatic,
                            },
                        ));
                    }
                    _ => {}
                }
            }
            if !event.is_empty() {
                frame.dropdown_events.push((widget_id, event));
            }
        }
        WidgetRole::ContextMenu => {
            let mut event = ContextMenuEvent::default();
            for action in &output.actions {
                let stable_id = match &action.value {
                    UiActionValue::Selection {
                        key: Some(UiSelectionKey::StableId(id)),
                        ..
                    } => Some(*id),
                    _ => None,
                };
                match action.kind {
                    UiActionKind::Highlighted => event.highlighted = stable_id,
                    UiActionKind::SelectionChanged => event.selected = stable_id,
                    UiActionKind::Dismissed => event.dismissed = true,
                    _ => {}
                }
            }
            if event.highlighted.is_some() || event.selected.is_some() || event.dismissed {
                frame.context_menu_events.push((widget_id, event));
            }
        }
        WidgetRole::ColorPicker => {
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::Opened => ColorPickerEvent::Opened,
                    UiActionKind::Closed => ColorPickerEvent::Closed,
                    UiActionKind::Cleared => ColorPickerEvent::Cleared,
                    UiActionKind::ValueChanged => {
                        let UiActionValue::Color {
                            rgba,
                            source: Some(source),
                        } = &action.value
                        else {
                            continue;
                        };
                        ColorPickerEvent::Changed {
                            color: math::Color32::from_rgba_unmultiplied(
                                rgba[0], rgba[1], rgba[2], rgba[3],
                            ),
                            part: match source {
                                UiColorSource::Palette => ColorPickerPart::Palette,
                                UiColorSource::Hue => ColorPickerPart::Hue,
                                UiColorSource::Alpha => ColorPickerPart::Alpha,
                                UiColorSource::Format => ColorPickerPart::Format,
                                UiColorSource::Preset(index) => ColorPickerPart::Preset(*index),
                                UiColorSource::Clear => ColorPickerPart::Clear,
                            },
                        }
                    }
                    UiActionKind::Completed => {
                        let UiActionValue::Color { rgba, .. } = &action.value else {
                            continue;
                        };
                        ColorPickerEvent::Completed(math::Color32::from_rgba_unmultiplied(
                            rgba[0], rgba[1], rgba[2], rgba[3],
                        ))
                    }
                    _ => continue,
                };
                frame.color_picker_events.push((widget_id, event));
            }
        }
        WidgetRole::Menu => {
            let event = menu_event_from_actions(&output.actions);
            if !event.is_empty() {
                frame.menu_events.push((widget_id, event));
            }
        }
        WidgetRole::TabView => {
            for action in &output.actions {
                let Some(id) = stable_id_from_action(action).map(TabId::from_uuid) else {
                    continue;
                };
                let event = match action.kind {
                    UiActionKind::SelectionChanged => TabEvent::Selected(id),
                    UiActionKind::CloseRequested => TabEvent::CloseRequested(id),
                    _ => continue,
                };
                frame.tab_events.push((widget_id, event));
            }
        }
        WidgetRole::ListView => {
            let mut event = ListViewEvent::default();
            for action in &output.actions {
                match action.kind {
                    UiActionKind::Highlighted => {
                        event.hovered = stable_id_from_action(action);
                        event.hover_changed = true;
                    }
                    UiActionKind::SelectionChanged => {
                        event.selected = stable_id_from_action(action);
                        event.selection_changed = true;
                    }
                    _ => {}
                }
            }
            if event.selection_changed || event.hover_changed {
                frame.list_events.push((widget_id, event));
            }
        }
        WidgetRole::TreeView => {
            let mut event = TreeViewEvent::default();
            for action in &output.actions {
                match action.kind {
                    UiActionKind::Highlighted => {
                        event.hovered = stable_id_from_action(action);
                        event.hover_changed = true;
                    }
                    UiActionKind::SelectionChanged => {
                        event.selected = stable_id_from_action(action);
                        event.selection_changed = true;
                    }
                    UiActionKind::Expanded | UiActionKind::Collapsed => {
                        if let Some(id) = stable_id_from_action(action) {
                            event.toggled = Some((id, action.kind == UiActionKind::Expanded));
                        }
                    }
                    _ => {}
                }
            }
            if event.selection_changed || event.hover_changed || event.toggled.is_some() {
                frame.tree_events.push((widget_id, event));
            }
        }
        WidgetRole::Message => {
            for action in &output.actions {
                let UiActionValue::Message { id, key, reason } = &action.value else {
                    continue;
                };
                let id = MessageId::from_raw(*id);
                let event = match action.kind {
                    UiActionKind::Opened => MessageEvent::Opened {
                        id,
                        key: key.clone(),
                    },
                    UiActionKind::Activated => MessageEvent::Clicked {
                        id,
                        key: key.clone(),
                    },
                    UiActionKind::Closed => {
                        let Some(reason) = reason else {
                            continue;
                        };
                        MessageEvent::Closed {
                            id,
                            key: key.clone(),
                            reason: match reason {
                                UiCloseReason::Expired => MessageCloseReason::Expired,
                                UiCloseReason::Dismissed => MessageCloseReason::Dismissed,
                                UiCloseReason::Evicted => MessageCloseReason::Evicted,
                                UiCloseReason::Destroyed => MessageCloseReason::Destroyed,
                            },
                        }
                    }
                    _ => continue,
                };
                frame.message_events.push((widget_id, event));
            }
        }
        WidgetRole::Inspector => {
            let mut response = InspectorResponse::default();
            for action in &output.actions {
                let event = match action.kind {
                    UiActionKind::ValueChanged => {
                        let UiActionValue::Property { key, value } = &action.value else {
                            continue;
                        };
                        InspectorEvent::ValueChanged {
                            key: key.clone(),
                            value: match value {
                                UiPropertyValue::Text(value) => InspectorValue::Text(value.clone()),
                                UiPropertyValue::Number(value) => InspectorValue::Number(*value),
                                UiPropertyValue::Boolean(value) => InspectorValue::Boolean(*value),
                                UiPropertyValue::Vector2(value) => InspectorValue::Vector2(*value),
                                UiPropertyValue::Vector3(value) => InspectorValue::Vector3(*value),
                                UiPropertyValue::Choice { selected, options } => {
                                    InspectorValue::Choice {
                                        selected: *selected,
                                        options: options.clone(),
                                    }
                                }
                                UiPropertyValue::ReadOnly(value) => {
                                    InspectorValue::ReadOnly(value.clone())
                                }
                            },
                        }
                    }
                    UiActionKind::Expanded | UiActionKind::Collapsed => {
                        let UiActionValue::Expansion { key, .. } = &action.value else {
                            continue;
                        };
                        InspectorEvent::CategoryToggled {
                            key: key.clone(),
                            expanded: action.kind == UiActionKind::Expanded,
                        }
                    }
                    UiActionKind::Submitted => {
                        let UiActionValue::Text(key) = &action.value else {
                            continue;
                        };
                        InspectorEvent::Submitted { key: key.clone() }
                    }
                    _ => continue,
                };
                response.events.push(event);
            }
            if !response.is_empty() {
                frame.inspector_events.push((widget_id, response));
            }
        }
        WidgetRole::DockPanel => {}
        WidgetRole::Collapse => {
            for action in &output.actions {
                let expanded = match action.kind {
                    UiActionKind::Expanded => true,
                    UiActionKind::Collapsed => false,
                    _ => continue,
                };
                let UiActionValue::Expansion { key, active_keys } = &action.value else {
                    continue;
                };
                frame.collapse_events.push((
                    widget_id,
                    CollapseEvent {
                        key: key.clone(),
                        expanded,
                        active_keys: active_keys.clone(),
                    },
                ));
            }
        }
        WidgetRole::Window => {
            let mut event = WindowEvent::default();
            for action in &output.actions {
                match action.kind {
                    UiActionKind::Moved => event.moved = true,
                    UiActionKind::Resized => event.resized = true,
                    UiActionKind::Collapsed => event.collapsed = Some(true),
                    UiActionKind::Expanded => event.collapsed = Some(false),
                    UiActionKind::Closed => event.closed = true,
                    _ => {}
                }
            }
            if !event.is_empty() {
                frame.window_events.push((widget_id, event));
            }
        }
        WidgetRole::Modal => {
            if output
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Dismissed)
            {
                frame.modal_events.push((widget_id, ModalEvent::Dismissed));
            }
        }
        WidgetRole::Generic | WidgetRole::ScrollView => {}
    }
}
