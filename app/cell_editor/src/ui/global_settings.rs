use super::*;
use crate::global_preferences::GlobalPreferences;

impl CellEditor {
    pub(super) fn open_global_settings(&mut self) {
        match GlobalPreferences::load() {
            Ok(preferences) => {
                self.set_accessibility_checkbox(preferences.native_accessibility);
                self.set_global_settings_message("更改会自动保存，重启编辑器后生效。");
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
        if action.source != self.ids.global_settings_accessibility
            || action.kind != UiActionKind::ValueChanged
        {
            return false;
        }
        let UiActionValue::Bool(native_accessibility) = action.value else {
            return false;
        };
        match (GlobalPreferences {
            native_accessibility,
        })
        .save()
        {
            Ok(()) => self.set_global_settings_message("已保存，重启编辑器后生效。"),
            Err(error) => {
                self.set_accessibility_checkbox(!native_accessibility);
                self.set_global_settings_message(&format!("保存失败：{error}"));
            }
        }
        true
    }

    fn set_accessibility_checkbox(&mut self, checked: bool) {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(
                self.ids.global_settings_accessibility,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Checkbox>()
                        .unwrap()
                        .set_checked(checked)
                },
            );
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
