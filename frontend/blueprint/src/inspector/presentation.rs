use super::*;
use blueprint_editor::BlueprintInput;
use cell_semantics::SemanticValue;
use eui::Widget;
use eui::WidgetExt;

/// 先比较控件当前值，因为即使没有改动，可变访问也会请求新一帧。
pub(super) struct Updates {
    trace: bool,
    pub(super) layouts: u64,
    pub(super) widget_writes: u64,
    pub(super) writes: Vec<String>,
}
impl Updates {
    pub(super) fn new(trace: bool) -> Self {
        Self {
            trace,
            layouts: 0,
            widget_writes: 0,
            writes: Vec::new(),
        }
    }
    pub(super) fn changed(&self) -> bool {
        self.layouts != 0 || self.widget_writes != 0
    }
    fn patch<W: Widget + 'static>(
        &mut self,
        scene: &mut eui::UiScene,
        id: WidgetId,
        key: &str,
        needed: impl FnOnce(&W) -> bool,
        apply: impl FnOnce(&mut W),
    ) {
        if !scene
            .with_widget(id, |w| w.as_any().downcast_ref::<W>().is_some_and(needed))
            .unwrap_or(false)
        {
            return;
        }
        scene.with_widget_mut_preserving_structure(id, |w| {
            let widget = w.as_any_mut().downcast_mut::<W>().unwrap();
            apply(widget);
            self.widget_writes += 1;
            self.layouts += u64::from(widget.invalidation().needs_layout());
            if self.trace {
                self.writes.push(key.to_owned());
            }
        });
    }
    pub(super) fn label(&mut self, ui: &mut DeclarativeUi, id: WidgetId, value: &str, key: &str) {
        self.patch::<eui::Label>(
            ui.runtime_mut().scene_mut(),
            id,
            key,
            |w| w.text() != value,
            |w| w.set_text(value),
        );
    }
    pub(super) fn icon(
        &mut self,
        ui: &mut DeclarativeUi,
        id: WidgetId,
        icon: Option<&eui::IconRef>,
    ) {
        self.patch::<eui::Icon>(
            ui.runtime_mut().scene_mut(),
            id,
            "header",
            |w| w.icon_ref() != icon,
            |w| w.set_ref(icon.cloned()),
        );
    }
    pub(super) fn visible(&mut self, ui: &mut DeclarativeUi, id: WidgetId, show: bool) {
        let state = if show {
            eui::WidgetVisibility::Visible
        } else {
            eui::WidgetVisibility::Collapsed
        };
        self.patch::<eui::layout::Visibility>(
            ui.runtime_mut().scene_mut(),
            id,
            "sections",
            |w| w.visibility() != state,
            |w| w.set_visibility(state),
        );
    }
    pub(super) fn collapse(
        &mut self,
        scene: &mut eui::UiScene,
        id: WidgetId,
        key: &str,
        expanded: Option<bool>,
        enabled: bool,
    ) {
        let trigger = if enabled {
            eui::CollapseTrigger::Header
        } else {
            eui::CollapseTrigger::Disabled
        };
        self.patch::<eui::Collapse>(
            scene,
            id,
            key,
            |group| {
                group.item(key).is_some_and(|item| {
                    expanded.is_some_and(|value| item.is_expanded() != value)
                        || item.trigger() != trigger
                })
            },
            |group| {
                if let Some(expanded) = expanded {
                    group.set_expanded(key, expanded);
                }
                if group
                    .item(key)
                    .is_some_and(|item| item.trigger() != trigger)
                    && let Some(item) = group.item_mut(key)
                {
                    item.set_trigger(trigger);
                }
            },
        );
    }
    pub(super) fn toggle(
        &mut self,
        ui: &mut DeclarativeUi,
        id: WidgetId,
        checked: bool,
        enabled: bool,
        key: &str,
    ) {
        self.patch::<eui::Checkbox>(
            ui.runtime_mut().scene_mut(),
            id,
            key,
            |w| w.is_checked() != checked || w.is_enabled() != enabled,
            |w| {
                w.set_checked(checked);
                w.set_enabled(enabled);
            },
        );
    }
}
impl BlueprintNodeInspector {
    pub(super) fn present(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
        field: Field,
        structure: bool,
        updates: &mut Updates,
    ) {
        let Some(binding) = self.bindings.get(&field) else {
            return;
        };
        let key = binding.key.clone();
        let Some(frame) = &self.frame else { return };
        let spec = &binding.spec;
        let pending = frame.pending.as_ref().filter(|(f, _)| *f == field);
        let value = pending.map_or(spec.value.as_str(), |(_, v)| v);
        let old_baseline = self.baseline_values.insert(key.clone(), value.to_owned());
        let own = self.submitted.as_ref() == Some(&key);
        let confirmed = own
            && pending.is_none()
            && self.submitted_generation == views.inspector_draft_generation();
        if own && pending.is_none() {
            self.submitted = None;
        }
        let editable = self.draft_editability.allows(field);
        let is_second = self.rows.second_numbers.contains_key(&key);
        let number = self.rows.number(&key);
        let row = self.rows.row(&key).expect("mounted field");
        if !is_second {
            let label = match field {
                Field::X => "位置",
                Field::Width => "尺寸",
                _ => &spec.label,
            };
            let label = if self.show_permission_labels && !editable {
                format!("{label} · 只读")
            } else {
                label.to_owned()
            };
            updates.label(
                ui,
                row.id("blueprint-row-label").unwrap(),
                &label,
                &key.field,
            );
        }
        if field == Field::LibraryErrorMode {
            let snapshot = self.field_snapshot(views, &key);
            let spec = snapshot.as_ref().and_then(|s| s.fields.first());
            self.sync_error_mode_row(ui, &key, spec, snapshot.as_ref());
            return;
        }
        if let Some(id) = row.id("blueprint-row-reset") {
            let enabled = editable
                && spec.editor != FieldEditorKind::ReadOnly
                && views.inspector_field_has_override(frame.context, frame.node, field);
            updates.patch::<eui::Button>(
                ui.runtime_mut().scene_mut(),
                id,
                &key.field,
                |w| {
                    w.is_enabled() != enabled
                        || eui::WidgetExt::activation_focus_policy(w)
                            != eui::ActivationFocusPolicy::Preserve
                },
                |w| {
                    // 重置按钮在激活前保留输入焦点，避免按下时失焦提交文字草稿。
                    w.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                    w.set_enabled(enabled);
                },
            );
        }
        if let Some(id) = number {
            if !editable {
                self.draft_leases.remove(&key);
            }
            let value = value.parse::<f64>().ok();
            let preserve_draft = editable && self.draft_leases.contains_key(&key);
            let needs_value = |w: &eui::InputNumber| {
                !preserve_draft
                    && (!editable || !w.has_unconfirmed_edit())
                    && value.is_some_and(|value| w.value() != value)
            };
            updates.patch::<eui::InputNumber>(
                ui.runtime_mut().scene_mut(),
                id,
                &key.field,
                |w| w.is_read_only() == editable || needs_value(w),
                |w| {
                    w.set_read_only(!editable);
                    if let Some(value) = value.filter(|_| needs_value(w)) {
                        w.set_value(value);
                    }
                },
            );
            return;
        }
        match spec.editor {
            FieldEditorKind::Boolean => updates.toggle(
                ui,
                row.id("blueprint-row-boolean").unwrap(),
                value == "true",
                editable,
                &key.field,
            ),
            FieldEditorKind::Choice | FieldEditorKind::Reference => {
                let id = row.id("blueprint-row-choice").unwrap();
                let input_key = field == Field::InputKey;
                if structure {
                    let groups = if input_key {
                        vec![
                            eui::SelectGroup::new("mouse", "鼠标")
                                .with_icon_ref(cell_icons::builtin::editor::INPUT_MOUSE),
                            eui::SelectGroup::new("gesture", "手势")
                                .with_icon_ref(cell_icons::builtin::editor::INPUT_GESTURE),
                            eui::SelectGroup::new("keyboard", "键盘")
                                .with_icon_ref(cell_icons::builtin::editor::INPUT_KEYBOARD),
                        ]
                    } else {
                        Vec::new()
                    };
                    let options: Vec<_> = binding
                        .choices
                        .iter()
                        .map(|choice| {
                            let option = eui::SelectOption::new(&choice.key, &choice.label);
                            if input_key && let SemanticValue::Text(input) = &choice.value {
                                return match BlueprintInput::from_id(input) {
                                    Some(BlueprintInput::Keyboard(_)) => {
                                        option.with_group("keyboard")
                                    }
                                    Some(BlueprintInput::Mouse(_)) => option.with_group("mouse"),
                                    Some(BlueprintInput::Gesture(_)) => {
                                        option.with_group("gesture")
                                    }
                                    None => option,
                                };
                            }
                            option
                        })
                        .collect();
                    let differs = ui
                        .runtime()
                        .scene()
                        .with_widget(id, |w| {
                            let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                            select.options() != options.as_slice()
                                || select.option_groups() != groups.as_slice()
                        })
                        .unwrap_or(false);
                    if differs {
                        updates.patch::<eui::Select>(
                            ui.runtime_mut().scene_mut(),
                            id,
                            &key.field,
                            |_| true,
                            |w| {
                                w.set_show_selected_group_icon(input_key);
                                w.set_option_groups(groups);
                                w.set_option_items(options);
                            },
                        );
                    }
                }
                let enabled = editable
                    && (spec.editor != FieldEditorKind::Reference || !binding.choices.is_empty());
                let popup_row_limit = input_key.then_some(8);
                updates.patch::<eui::Select>(
                    ui.runtime_mut().scene_mut(),
                    id,
                    &key.field,
                    |w| {
                        w.value() != Some(value)
                            || w.is_enabled() != enabled
                            || w.show_search() != input_key
                            || w.popup_row_limit() != popup_row_limit
                    },
                    |w| {
                        w.set_value(Some(value));
                        w.set_enabled(enabled);
                        w.set_show_search(input_key);
                        w.set_popup_row_limit(popup_row_limit);
                    },
                );
            }
            FieldEditorKind::Color => {
                use editor_ui_shared::color_editor::{
                    normalized_to_color32, parse_normalized_rgba,
                };
                let swatch = parse_normalized_rgba(value).ok().map(normalized_to_color32);
                let editing = self
                    .color_draft
                    .as_ref()
                    .is_some_and(|d| d.key == key && d.editing);
                updates.patch::<eui::ColorPicker>(
                    ui.runtime_mut().scene_mut(),
                    row.id("blueprint-row-color").unwrap(),
                    &key.field,
                    |picker| {
                        (!editing && picker.value() != swatch) || picker.is_enabled() != editable
                    },
                    |picker| {
                        if !editing {
                            picker.set_value(swatch);
                        }
                        picker.set_enabled(editable);
                    },
                );
            }
            FieldEditorKind::Action => {
                let label = match field {
                    Field::FlowAdd => "添加引脚",
                    Field::Timeline => "打开时间轴编辑器",
                    _ => "移除引脚",
                };
                let enabled = if field == Field::Timeline {
                    true
                } else {
                    editable
                };
                updates.patch::<eui::Button>(
                    ui.runtime_mut().scene_mut(),
                    row.id("blueprint-row-action").unwrap(),
                    &key.field,
                    |w| w.label() != label || w.is_enabled() != enabled,
                    |w| {
                        w.set_label(label);
                        w.set_enabled(enabled);
                    },
                );
            }
            FieldEditorKind::AuthorValue => {
                let error = self
                    .library_value_errors
                    .get(&key)
                    .map_or("", String::as_str);
                updates.label(
                    ui,
                    row.id("blueprint-value-error").unwrap(),
                    error,
                    &key.field,
                );
                updates.patch::<eui::Button>(
                    ui.runtime_mut().scene_mut(),
                    row.id("blueprint-row-value").unwrap(),
                    &key.field,
                    |w| w.label() != value || w.is_enabled() != editable,
                    |w| {
                        w.set_label(value);
                        w.set_enabled(editable);
                    },
                );
            }
            _ => {
                let id = row.id("blueprint-row-text").unwrap();
                let focused = ui.runtime().scene().focused_widget() == Some(id);
                let own_draft = self.draft_leases.contains_key(&key);
                if !own_draft && let Some(hint) = row.id("blueprint-formula-hint") {
                    updates.label(ui, hint, FORMULA_HINT, &key.field);
                }
                let accepts_value = |w: &eui::TextInput| {
                    !own_draft
                        && !w.has_pending_composition()
                        && (pending.is_none() || old_baseline.is_none())
                        && (!focused
                            || confirmed
                            || old_baseline.as_deref().is_none_or(|old| old == w.text()))
                };
                let readonly = !editable || spec.editor == FieldEditorKind::ReadOnly;
                updates.patch::<eui::TextInput>(
                    ui.runtime_mut().scene_mut(),
                    id,
                    &key.field,
                    |w| w.is_read_only() != readonly || accepts_value(w) && w.text() != value,
                    |w| {
                        if accepts_value(w) && w.text() != value {
                            w.set_text(value);
                        }
                        w.set_read_only(readonly);
                    },
                );
            }
        }
    }
}
