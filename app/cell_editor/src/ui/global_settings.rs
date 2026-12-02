use super::*;
use crate::global_preferences::GlobalPreferences;

impl CellEditor {
    pub(super) fn open_global_settings(&mut self) {
        match GlobalPreferences::load() {
            Ok(preferences) => {
                self.set_global_checkbox(
                    self.ids.global_settings_accessibility,
                    preferences.native_accessibility,
                );
                self.set_global_checkbox(self.ids.global_settings_fps, preferences.show_status_fps);
                self.set_global_settings_message("更改会自动保存。");
                self.set_global_settings_visible(true);
            }
            Err(error) => {
                self.set_status_left(format!("无法读取全局设置：{error}"));
            }
        }
    }

    pub(super) fn handle_global_settings_action(&mut self, action: &eui::UiAction) -> bool {
        if action.source == self.ids.global_settings_close && action.kind == UiActionKind::Activated
        {
            self.set_global_settings_visible(false);
            return true;
        }
        let fps = action.source == self.ids.global_settings_fps;
        if action.kind != UiActionKind::ValueChanged
            || (!fps && action.source != self.ids.global_settings_accessibility)
        {
            return false;
        }
        let UiActionValue::Bool(checked) = action.value else {
            return false;
        };
        let result = GlobalPreferences::load().and_then(|mut preferences| {
            if fps {
                preferences.show_status_fps = checked;
            } else {
                preferences.native_accessibility = checked;
            }
            preferences.save()
        });
        match result {
            Ok(()) if fps => {
                self.set_status_fps_visible(checked);
                self.set_global_settings_message("已保存，帧率显示设置已生效。");
            }
            Ok(()) => self.set_global_settings_message("已保存，重启编辑器后生效。"),
            Err(error) => {
                self.set_global_checkbox(action.source, !checked);
                self.set_global_settings_message(&format!("保存失败：{error}"));
            }
        }
        true
    }

    fn set_global_checkbox(&mut self, id: WidgetId, checked: bool) {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Checkbox>()
                    .unwrap()
                    .set_checked(checked)
            });
    }

    fn set_global_settings_message(&mut self, message: &str) {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.global_settings_message, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(message)
            });
    }

    fn set_global_settings_visible(&mut self, visible: bool) {
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.global_settings_modal,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .unwrap()
                    .set_visible(visible)
            },
        );
    }
}
